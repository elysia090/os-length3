//! Proved memory laps on a process's memory: one bulk transfer at every
//! budget against the interpreter run one instruction at a time.
use super::Lap;
use crate::{
    exec::{Engine, Io, Stop},
    jit::region::{Exit, ExitKind, Operation, Plan, Target::{Inside, Outside}},
    mem::{EXECUTE, READ, WRITE},
};

struct NoProcessIo;
impl Io for NoProcessIo {
    fn write(&mut self, _: u32, _: &[u8]) -> i64 { unreachable!() }
}

const CODE: u64 = 0x1000;
const DATA: u64 = 0x2000;

fn engine(code: &[u8], data: &[u8]) -> Engine {
    let mut e = Engine::new(CODE, 3 * 4096);
    let f = e.new_frame(code);
    e.map(CODE, f, READ | EXECUTE).unwrap();
    for page in 0..2 {
        let f = e.new_frame(&data[page * 4096..(page + 1) * 4096]);
        e.map(DATA + page as u64 * 4096, f, READ | WRITE).unwrap();
    }
    e
}

/// The plan of a loop whose last instruction branches back to the first.
fn plan(e: &Engine, code: &[u8]) -> Plan {
    let mut operations = Vec::new();
    let mut pc = CODE;
    let end = CODE + code.len() as u64;
    while pc < end {
        let rule = crate::exec::rules::decode_for_entry(&e.memory, pc, &mut Default::default()).unwrap().rule;
        let next = pc + u64::from(rule.length);
        let i = operations.len() as u32;
        let exit = Outside(Exit { pc: next, kind: ExitKind::Cold });
        let taken = if next == end { Inside(0) } else { Inside(i + 1) };
        operations.push(Operation { pc, rule, taken, fallthrough: exit });
        pc = next;
    }
    Plan { entry: CODE, operations, dependencies: vec![], handoffs: 0 }
}

fn agree(code: &[u8], setup: impl Fn(&mut Engine)) {
    let mut data = vec![0u8; 8192];
    for (i, b) in data.iter_mut().enumerate() { *b = (i * 37 % 251) as u8 ^ 0x5a; }
    agree_on(code, &data, setup);
}

fn agree_on(code: &[u8], data: &[u8], setup: impl Fn(&mut Engine)) {
    let mut e = engine(code, data);
    let p = plan(&e, code);
    let tail = p.operations.len() - 1;
    let lap = Lap::at(&p, tail).expect("a proved lap");
    let cost = p.operations.len() as u32;
    e.cpu.pc = CODE;
    setup(&mut e);
    // One lap by the interpreter: the latch offers only after a taken edge.
    while e.work.retired < u64::from(cost) { e.run(1, &mut NoProcessIo); }
    let start = (e.cpu.clone(), e.work.retired);
    let refused = std::cell::Cell::new(0);
    for budget in [cost, 2 * cost, 7 * cost, 100 * cost, 1000 * cost, 5000 * cost] {
        let mut oracle = engine(code, data);
        oracle.cpu = start.0.clone();
        let mut cpu = start.0.clone();
        let Some((paid, _, next)) = lap.apply(&p, tail, &mut cpu, &mut e.memory, &mut e.index, false, budget, 0)
            else { refused.set(refused.get() + 1); continue };
        assert_eq!(paid % cost, 0, "budget {budget}");
        let goal = oracle.work.retired + u64::from(paid);
        while oracle.work.retired < goal {
            match oracle.run(1, &mut NoProcessIo) {
                Stop::Budget | Stop::PreparationRequested { .. } => {}
                stop => panic!("{stop:?} at budget {budget}"),
            }
        }
        assert_eq!(cpu.registers, oracle.cpu.registers, "budget {budget}");
        assert_eq!(cpu.flags & 0x8d5, oracle.cpu.flags & 0x8d5, "budget {budget}");
        assert_eq!(next, oracle.cpu.pc, "budget {budget}");
    }
    assert!(refused.get() < 6, "every budget refused");
}

#[test]
fn a_byte_sum_folds_in_one_transfer() {
    // movzbl (%rsi),%eax; add %rax,%rdx; inc %rsi; dec %ecx; jnz
    agree(&[0x0f, 0xb6, 0x06, 0x48, 0x01, 0xc2, 0x48, 0xff, 0xc6, 0xff, 0xc9, 0x75, 0xf3], |e| {
        e.cpu.registers[6] = DATA;
        e.cpu.registers[1] = 3000;
        e.cpu.registers[2] = u64::MAX - 1000;
    });
}

#[test]
fn a_horner_hash_folds_in_one_transfer() {
    // movzbl (%rsi),%eax; imul $31,%rdx,%rdx; add %rax,%rdx; inc %rsi; dec %ecx; jnz
    agree(&[0x0f, 0xb6, 0x06, 0x48, 0x6b, 0xd2, 0x1f, 0x48, 0x01, 0xc2, 0x48, 0xff, 0xc6, 0xff, 0xc9, 0x75, 0xef], |e| {
        e.cpu.registers[6] = DATA + 5;
        e.cpu.registers[1] = 2500;
        e.cpu.registers[2] = 77;
    });
}

#[test]
fn a_signed_dword_sum_folds_in_one_transfer() {
    // movsbl (%rsi),%eax; add %eax,%edx; inc %rsi; dec %ecx; jnz
    agree(&[0x0f, 0xbe, 0x06, 0x01, 0xc2, 0x48, 0xff, 0xc6, 0xff, 0xc9, 0x75, 0xf4], |e| {
        e.cpu.registers[6] = DATA;
        e.cpu.registers[1] = 3000;
        e.cpu.registers[2] = 0xffff_ffff_0000_0010;
    });
}

#[test]
fn a_byte_compare_runs_the_equal_prefix_in_one_transfer() {
    // movzbl (%rsi),%eax; cmp (%rdi),%al; jne out; inc %rsi; inc %rdi; dec %ecx; jnz
    let code = [0x0f, 0xb6, 0x06, 0x3a, 0x07, 0x75, 0x0a, 0x48, 0xff, 0xc6, 0x48, 0xff, 0xc7, 0xff, 0xc9, 0x75, 0xef];
    let mut data = vec![7u8; 8192];
    data[4096 + 300] = 8;
    for (n, differ) in [(250u64, false), (2000, true)] {
        agree_on(&code, &data, |e| {
            e.cpu.registers[6] = DATA;
            e.cpu.registers[7] = DATA + 4096;
            e.cpu.registers[1] = n;
        });
        let _ = differ;
    }
}

#[test]
fn a_byte_search_stops_before_the_match() {
    // movzbl (%rsi),%eax; cmp $9,%al; je out; inc %rsi; dec %ecx; jnz
    let code = [0x0f, 0xb6, 0x06, 0x3c, 0x09, 0x74, 0x07, 0x48, 0xff, 0xc6, 0xff, 0xc9, 0x75, 0xf2];
    let mut data = vec![3u8; 8192];
    data[777] = 9;
    agree_on(&code, &data, |e| {
        e.cpu.registers[6] = DATA;
        e.cpu.registers[1] = 5000;
    });
}

#[test]
fn a_rotated_string_length_runs_to_the_byte_before_its_end() {
    // h: cmpb $0,(%rdi); je out; inc %rdi; jmp h
    let code = [0x80, 0x3f, 0x00, 0x74, 0x05, 0x48, 0xff, 0xc7, 0xeb, 0xf6];
    let mut data = vec![1u8; 8192];
    data[1500] = 0;
    agree_on(&code, &data, |e| e.cpu.registers[7] = DATA);
}
