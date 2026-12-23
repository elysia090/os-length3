use super::*;
use crate::{
    memory::index::SpanIndex,
    memory::{Memory, READ, WRITE},
};
fn backing() -> (Memory, SpanIndex) {
    let mut m = Memory::default();
    let mut ix = SpanIndex::new(8);
    let mut source = vec![0xa9; 4096];
    source[210..218].copy_from_slice(&[0x81, 0x5a, 0xfe, 7, 0, 0x69, 8, 9]);
    let a = m.new_frame(&source);
    let b = m.new_frame(&vec![0x7b; 4096]);
    m.map(0x1000, a, READ, &mut ix).unwrap();
    m.map(0x5000, a, READ, &mut ix).unwrap();
    m.map(0x2000, b, READ | WRITE, &mut ix).unwrap();
    (m, ix)
}
fn shape() -> ByteCopy {
    use crate::{
        memory::EXECUTE,
        compiler::region::{Exit, ExitKind, Operation, Target},
        execution::instruction_rules::{RuleStore, Work},
    };
    let mut memory = Memory::default();
    let bytes = [
        0x48, 0x83, 0xc6, 1, 0x48, 0x83, 0xc0, 1, 0x0f, 0xb6, 0x16, 0x88, 0x10, 0x84, 0xd2,
        0x75, 0xef,
    ];
    let frame = memory.new_frame(&bytes);
    let start = 0x7000;
    memory
        .map(start, frame, EXECUTE, &mut SpanIndex::new(8))
        .unwrap();
    let (mut rules, mut work) = (RuleStore::default(), Work::default());
    let mut pc = start;
    let ops = std::array::from_fn::<_, 6, _>(|i| {
        let r = rules.resolve(&memory, pc, &mut work).unwrap();
        let taken = Target::Inside(((i + 1) % 6) as u32);
        let fallthrough = if i == 5 {
            Target::Outside(Exit {
                pc: start + bytes.len() as u64,
                kind: ExitKind::Cold,
            })
        } else {
            taken
        };
        let operation = Operation {
            pc,
            rule: rules.rule(r.id),
            taken,
            fallthrough,
        };
        pc += u64::from(r.length);
        operation
    });
    assert_eq!(pc, start + bytes.len() as u64);
    let shape = ByteCopy::from_operations(&ops).unwrap();
    assert_eq!([shape.source, shape.destination, shape.byte], [6, 0, 2]);
    assert_eq!(shape.offsets, [0, 4, 8, 11, 13, 15, 17]);
    shape
}
// Independent one-instruction transfer. The reference touches memory in
// guest order, using ordinary resident checks, not a copy specialization.
fn scalar(
    cpu: &mut Cpu,
    mem: &mut Memory,
    idx: &mut SpanIndex,
    limit: u32,
    base: u64,
) -> (u32, u64, Option<Fault>) {
    let mut done = 0;
    let mut last = 0;
    while done < limit {
        let old = cpu.pc;
        match old - base {
            0 | 4 => {
                let r = if old == base { 6 } else { 0 };
                cpu.registers[r] = cpu.arithmetic(Alu::Add, Width::Qword, cpu.registers[r], 1);
                cpu.pc += 4;
            }
            8 => {
                match mem.read(cpu.registers[6], 1) {
                    Ok(v) => cpu.registers[2] = v,
                    Err(f) => return (done, last, Some(f)),
                };
                cpu.pc += 3;
            }
            11 => {
                if let Err(f) = mem.write(cpu.registers[0], 1, cpu.registers[2], idx) {
                    return (done, last, Some(f));
                }
                cpu.pc += 2;
            }
            13 => {
                let v = cpu.registers[2];
                cpu.arithmetic(Alu::Test, Width::Byte, v, v);
                cpu.pc += 2;
            }
            15 => {
                cpu.pc = if cpu.condition(5) { base } else { base + 17 };
            }
            17 => break,
            _ => panic!("unexpected guest PC"),
        }
        done += 1;
        last = old;
    }
    (done, last, None)
}
#[test]
fn whole_cpu_and_every_guest_data_byte_match_at_all_boundaries() {
    let base = 0x12345678;
    let desc = shape();
    for fault_side in 0..3 {
        for limit in 1..=51 {
            let (mut a, mut ia) = backing();
            let (mut b, mut ib) = backing();
            let mut ca = Cpu::default();
            ca.pc = base;
            ca.flags = 0xad7;
            ca.registers = [0x1122334455667788; 16];
            ca.registers[0] = if fault_side == 2 { 0x2ffd } else { 0x207c };
            ca.registers[6] = if fault_side == 1 {
                0x5ffd
            } else {
                0x1000 + 209
            };
            if fault_side == 2 {
                let ro = a.new_frame(&[0; 50]);
                a.map(0x3000, ro, READ, &mut ia).unwrap();
                let ro = b.new_frame(&[0; 50]);
                b.map(0x3000, ro, READ, &mut ib).unwrap();
            }
            let mut cb = ca.clone();
            let mut run = Run {
                cpu: &mut ca,
                shape: desc,
                entry: base,
                left: limit,
                last: 0,
            };
            let ef = run.run(&mut a.byte_streams(&ia, false).unwrap());
            let actual = (limit - run.left, run.last, ef);
            let expected = scalar(&mut cb, &mut b, &mut ib, limit, base);
            assert_eq!(actual, expected, "{fault_side}/{limit}");
            if limit >= 16 && fault_side != 0 {
                let f = ef.expect("after two complete bytes the next access must fail");
                assert_eq!(
                    (f.address, f.present, f.access),
                    if fault_side == 1 {
                        (0x6000, false, READ)
                    } else {
                        (0x3000, true, WRITE)
                    }
                );
            }
            assert_eq!(ca, cb);
            for page in [0x1000, 0x2000] {
                for offset in (0..4096).step_by(8) {
                    assert_eq!(
                        a.read(page + offset, 8),
                        b.read(page + offset, 8),
                        "{fault_side}/{limit} @ {offset}"
                    );
                }
            }
        }
    }
}
