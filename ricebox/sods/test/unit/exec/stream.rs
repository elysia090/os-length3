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
    use crate::arch::x86::decode::Instruction::{Branch, Jump};
    let end = CODE + code.len() as u64;
    let mut rules = Vec::new();
    let mut pc = CODE;
    while pc < end {
        let rule = crate::exec::rules::decode_for_entry(&e.memory, pc, &mut Default::default()).unwrap().rule;
        rules.push((pc, rule));
        pc += u64::from(rule.length);
    }
    let at = |pc: u64| match rules.iter().position(|r| r.0 == pc) {
        Some(i) => Inside(i as u32),
        None => Outside(Exit { pc, kind: ExitKind::Cold }),
    };
    let operations = rules.iter().map(|&(pc, rule)| {
        let next = pc + u64::from(rule.length);
        let (taken, fallthrough) = match rule.instruction {
            Branch(_, d) | Jump(d) | crate::arch::x86::decode::Instruction::Call(d) => {
                let target = next.wrapping_add_signed(d as i64);
                (at(target), at(next))
            }
            _ => (if next == end { Inside(0) } else { at(next) }, Outside(Exit { pc: next, kind: ExitKind::Cold })),
        };
        Operation { pc, rule, taken, fallthrough }
    }).collect();
    Plan { entry: CODE, operations, dependencies: vec![], handoffs: 0, fanout: Vec::new(), tree: false }
}

/// Apply a lap as a generated latch does: it hands over only the registers
/// of the offer's input and takes back only those of its output.
#[allow(clippy::too_many_arguments)]
fn latch(
    lap: &Lap, plan: &Plan, tail: usize, cpu: &mut crate::arch::x86::Cpu, memory: &mut crate::mem::Memory, index: &mut crate::mem::index::SpanIndex,
    static_process: bool, left: u32, previous: u64,
) -> Option<(u32, u64, u64)> {
    let live = cpu.registers;
    let (input, output) = lap.offer(true).map_or((u16::MAX, u16::MAX), |o| (o.input, o.output));
    for r in (0..16).filter(|r| input >> r & 1 == 0) { cpu.registers[r] = 0xdead_beef_dead_0000 + r as u64; }
    let done = lap.apply(plan, tail, cpu, memory, index, static_process, left, previous);
    for r in (0..16).filter(|r| done.is_none() || output >> r & 1 == 0) { cpu.registers[r] = live[r]; }
    done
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
    e.run(1, &mut NoProcessIo);
    while e.cpu.pc != CODE { e.run(1, &mut NoProcessIo); }
    let start = (e.cpu.clone(), e.work.retired);
    let refused = std::cell::Cell::new(0);
    for budget in [cost, 2 * cost, 7 * cost, 100 * cost, 1000 * cost, 5000 * cost] {
        let mut oracle = engine(code, data);
        oracle.cpu = start.0.clone();
        let mut cpu = start.0.clone();
        let Some((paid, _, next)) = latch(&lap, &p, tail, &mut cpu, &mut e.memory, &mut e.index, false, budget, 0)
            else { refused.set(refused.get() + 1); continue };
        // Generated code resumes at the head or the exit, or has no grant left.
        assert!(paid == budget || next == CODE || next == CODE + code.len() as u64, "budget {budget} paid {paid}");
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

/// The word loop proof of a lap whose middle branch is changed by `edges`.
fn words(code: &[u8], edges: impl Fn(&mut Plan)) -> Option<super::Repeat> {
    let e = engine(code, &[0; 8192]);
    let mut p = plan(&e, code);
    edges(&mut p);
    super::Repeat::at(&p, p.operations.len() - 1)
}

#[test]
fn a_branch_taken_to_stay_in_the_loop_is_no_exit() {
    // Skip blanks backwards: movzbl -1(%rsi),%eax; cmp $32,%al; je on; on: sub $1,%rsi; jmp
    let code = [0x0f, 0xb6, 0x46, 0xff, 0x3c, 0x20, 0x74, 0x00, 0x48, 0x83, 0xee, 0x01, 0xeb, 0xf2];
    assert!(words(&code, |p| middle(p, 2)).is_some());
    let stay = |p: &mut Plan| {
        let op = &mut p.operations[2];
        (op.taken, op.fallthrough) = (Inside(3), Outside(Exit { pc: 0, kind: ExitKind::Cold }));
    };
    assert!(words(&code, stay).is_none());
}

#[test]
fn a_word_compared_before_its_load_is_the_one_of_the_lap_before() {
    // cmp $9,%al; je out; movzbl (%rsi),%eax; inc %rsi; jmp
    let late = [0x3c, 0x09, 0x74, 0x08, 0x0f, 0xb6, 0x06, 0x48, 0xff, 0xc6, 0xeb, 0xf4];
    // movzbl (%rsi),%eax; cmp $9,%al; je out; inc %rsi; jmp
    let first = [0x0f, 0xb6, 0x06, 0x3c, 0x09, 0x74, 0x05, 0x48, 0xff, 0xc6, 0xeb, 0xf4];
    assert!(words(&late, |p| middle(p, 1)).is_none());
    assert!(words(&first, |p| middle(p, 2)).is_some());
}
fn middle(p: &mut Plan, at: usize) {
    p.operations[at].taken = Outside(Exit { pc: 0, kind: ExitKind::Cold });
    p.operations[at].fallthrough = Inside(at as u32 + 1);
}

#[test]
fn a_search_keeps_the_carry_of_its_comparison() {
    // movzbl -1(%rsi),%eax; add $1,%rsi; cmp $9,%al; je out; dec %ecx; jnz
    let code = [0x0f, 0xb6, 0x46, 0xff, 0x48, 0x83, 0xc6, 0x01, 0x3c, 0x09, 0x74, 0x04, 0xff, 0xc9, 0x75, 0xf0];
    for byte in [3, 200] {
        agree_on(&code, &[byte; 8192], |e| {
            e.cpu.registers[6] = DATA + 1;
            e.cpu.registers[1] = 3000;
        });
    }
}

#[test]
fn a_run_ends_where_its_bytes_stop_repeating() {
    // movzbl 1(%rsi),%eax; cmp DISP(%rsi),%al; jne out; inc %rsi; dec %ecx; jnz
    for distance in [64u8, 20, 1] {
        let code = [0x0f, 0xb6, 0x46, 0x01, 0x3a, 0x46, distance, 0x75, 0x07, 0x48, 0xff, 0xc6, 0xff, 0xc9, 0x75, 0xf0];
        let mut data = vec![32u8; 8192];
        data[..500].fill(65);
        for left in [100, 1000] {
            agree_on(&code, &data, |e| {
                e.cpu.registers[6] = DATA + 400;
                e.cpu.registers[1] = left;
            });
        }
    }
}

#[test]
fn a_rotated_string_length_runs_to_the_byte_before_its_end() {
    // h: cmpb $0,(%rdi); je out; inc %rdi; jmp h
    let code = [0x80, 0x3f, 0x00, 0x74, 0x05, 0x48, 0xff, 0xc7, 0xeb, 0xf6];
    let mut data = vec![1u8; 8192];
    data[1500] = 0;
    agree_on(&code, &data, |e| e.cpu.registers[7] = DATA);
}

#[test]
fn a_nonlinear_arm_every_sixteen_laps_is_an_exit_of_the_short_lap() {
    // h: add $7,%rax; test $15,%ecx; jnz s; imul %rax,%rbx; s: dec %rcx; jnz h
    let code = [0x48, 0x83, 0xc0, 0x07, 0xf7, 0xc1, 0x0f, 0x00, 0x00, 0x00, 0x75, 0x04,
        0x48, 0x0f, 0xaf, 0xd8, 0x48, 0xff, 0xc9, 0x75, 0xeb];
    agree(&code, |e| {
        e.cpu.registers[1] = 1000;
        e.cpu.registers[3] = 3;
    });
}

#[test]
fn a_system_call_every_sixteen_laps_is_an_exit_of_the_short_lap() {
    // h: add $5,%rax; test $15,%ecx; jnz s; syscall; s: dec %rcx; jnz h
    let code = [0x48, 0x83, 0xc0, 0x05, 0xf7, 0xc1, 0x0f, 0x00, 0x00, 0x00, 0x75, 0x02,
        0x0f, 0x05, 0x48, 0xff, 0xc9, 0x75, 0xed];
    agree(&code, |e| e.cpu.registers[1] = 1000);
}

#[test]
fn a_register_dead_after_the_exit_need_not_close() {
    // h: imul %rbx,%rbx; inc %rbx; add $2,%rax; dec %rcx; jnz h; xor %ebx,%ebx; xor %edx,%edx
    let code = [0x48, 0x0f, 0xaf, 0xdb, 0x48, 0xff, 0xc3, 0x48, 0x83, 0xc0, 0x02, 0x48, 0xff, 0xc9, 0x75, 0xf0,
        0x31, 0xdb, 0x31, 0xd2];
    agree_exit(&code, 4, |e| {
        e.cpu.registers[1] = 3000;
        e.cpu.registers[3] = 3;
    });
}

#[test]
fn a_difference_closes_while_its_terms_do_not() {
    // h: add %rsi,%rax; add %rsi,%rbx; imul %rsi,%rsi; inc %rsi; inc %rdi;
    //    mov %rbx,%rdx; sub %rax,%rdx; add %rdi,%rdx; cmp $4000,%rdx; jb h;
    //    xor %eax,%eax; xor %ebx,%ebx; xor %esi,%esi
    let code = [0x48, 0x01, 0xf0, 0x48, 0x01, 0xf3, 0x48, 0x0f, 0xaf, 0xf6, 0x48, 0xff, 0xc6, 0x48, 0xff, 0xc7,
        0x48, 0x89, 0xda, 0x48, 0x29, 0xc2, 0x48, 0x01, 0xfa, 0x48, 0x81, 0xfa, 0xa0, 0x0f, 0x00, 0x00, 0x72, 0xde,
        0x31, 0xc0, 0x31, 0xdb, 0x31, 0xf6];
    agree_exit(&code, 9, |e| {
        e.cpu.registers[3] = 9;
        e.cpu.registers[6] = 3;
    });
}

/// A loop followed by its exit block: only a grant that reaches the exit,
/// past the instructions that overwrite the dead registers, is offered.
fn agree_exit(code: &[u8], tail: usize, setup: impl Fn(&mut Engine)) {
    let data = vec![0u8; 8192];
    let mut e = engine(code, &data);
    let mut p = plan(&e, code);
    let end = CODE + code.len() as u64;
    let last = p.operations.len() - 1;
    p.operations[last].taken = Outside(Exit { pc: end, kind: ExitKind::Cold });
    let lap = Lap::at(&p, tail).expect("a proved lap");
    let exit = p.operations[tail].pc + u64::from(p.operations[tail].rule.length);
    e.cpu.pc = CODE;
    setup(&mut e);
    e.run(1, &mut NoProcessIo);
    while e.cpu.pc != CODE { e.run(1, &mut NoProcessIo); }
    let start = e.cpu.clone();
    let mut reached = false;
    for budget in [3, 48, 49, 50, 51, 52, 1000, 1001, 1002, 1003, 100_000, 10_000_000] {
        let mut cpu = start.clone();
        let Some((paid, _, next)) = latch(&lap, &p, tail, &mut cpu, &mut e.memory, &mut e.index, false, budget, 0)
            else { continue };
        assert!(paid == budget || next == CODE || next == exit, "budget {budget} paid {paid}");
        let mut oracle = engine(code, &data);
        oracle.cpu = start.clone();
        let step = |e: &mut Engine| match e.run(1, &mut NoProcessIo) {
            Stop::Budget | Stop::PreparationRequested { .. } => {}
            stop => panic!("{stop:?} at budget {budget}"),
        };
        while oracle.work.retired < u64::from(paid) { step(&mut oracle); }
        assert_eq!(next, oracle.cpu.pc, "budget {budget}");
        // A grant that reaches the exit leaves room for the exit block,
        // which overwrites every register the lap did not restore.
        let mut lapped = engine(code, &data);
        lapped.cpu = cpu.clone();
        lapped.cpu.pc = next;
        if next == exit {
            assert!(budget > paid + 1, "budget {budget}");
            while lapped.cpu.pc < end { step(&mut lapped); }
            while oracle.cpu.pc < end { step(&mut oracle); }
            reached = true;
        }
        assert_eq!(lapped.cpu.registers, oracle.cpu.registers, "budget {budget}");
        assert_eq!(lapped.cpu.flags & 0x8d5, oracle.cpu.flags & 0x8d5, "budget {budget}");
    }
    assert!(reached, "no grant reached the exit");
}

#[test]
fn an_xorshift_feedback_advances_as_one_bit_matrix() {
    // h: mov %rax,%rdx; shl $13,%rdx; xor %rdx,%rax; mov %rax,%rdx; shr $7,%rdx;
    //    xor %rdx,%rax; rol $9,%eax; dec %rcx; jnz h
    let code = [0x48, 0x89, 0xc2, 0x48, 0xc1, 0xe2, 0x0d, 0x48, 0x31, 0xd0, 0x48, 0x89, 0xc2, 0x48, 0xc1, 0xea, 0x07,
        0x48, 0x31, 0xd0, 0xc1, 0xc0, 0x09, 0x48, 0xff, 0xc9, 0x75, 0xe4];
    agree(&code, |e| {
        e.cpu.registers[0] = 88172645463325252;
        e.cpu.registers[1] = 5000;
    });
}

#[test]
fn a_contracting_square_settles_into_its_cycle() {
    // h: imul %rax,%rax; add $7,%rax; dec %rcx; jnz h
    let code = [0x48, 0x0f, 0xaf, 0xc0, 0x48, 0x83, 0xc0, 0x07, 0x48, 0xff, 0xc9, 0x75, 0xf3];
    agree(&code, |e| {
        e.cpu.registers[0] = 3;
        e.cpu.registers[1] = 100_000;
    });
}

fn nodes(next: impl Fn(u64) -> u64, stride: u64, field: u64, count: u64) -> Vec<u8> {
    let mut data = vec![0u8; 8192];
    for k in 0..count {
        let at = (k * stride + field) as usize;
        data[at..at + 8].copy_from_slice(&next(k).to_le_bytes());
    }
    data
}

#[test]
fn a_pointer_chase_into_a_cycle_skips_whole_periods() {
    // h: mov (%rdi),%rdi; dec %ecx; jnz h. A tail of 10 nodes enters a ring of 40.
    let data = nodes(|k| DATA + 8 * if k < 49 { k + 1 } else { 10 }, 8, 0, 50);
    for n in [3u64, 45, 4000] {
        agree_on(&[0x48, 0x8b, 0x3f, 0x48, 0xff, 0xc9, 0x75, 0xf8], &data, |e| {
            e.cpu.registers[7] = DATA;
            e.cpu.registers[1] = n;
        });
    }
}

#[test]
fn a_list_walk_stops_at_its_null_link() {
    // h: mov 8(%rdi),%rdi; inc %rax; test %rdi,%rdi; jnz h
    let data = nodes(|k| if k < 299 { DATA + 16 * (k + 1) } else { 0 }, 16, 8, 300);
    agree_on(&[0x48, 0x8b, 0x7f, 0x08, 0x48, 0xff, 0xc0, 0x48, 0x85, 0xff, 0x75, 0xf4], &data, |e| {
        e.cpu.registers[7] = DATA;
    });
}

/// A lap on fixed cells: registers, flags, the next instruction and
/// every data byte agree with the interpreter at each budget.
fn agree_cells(code: &[u8], setup: impl Fn(&mut Engine)) -> u32 {
    agree_cells_at(code, code.len(), |_| {}, setup)
}

/// The same for a loop that ends at `end`, with the plan's dynamic
/// edges set by `edges`.
fn agree_cells_at(code: &[u8], end: usize, edges: impl Fn(&mut Plan), setup: impl Fn(&mut Engine)) -> u32 {
    let data = vec![0u8; 8192];
    let mut p = plan(&engine(code, &data), code);
    edges(&mut p);
    let tail = p.operations.iter().position(|op| op.pc + u64::from(op.rule.length) == CODE + end as u64).unwrap();
    let Some(lap) = Lap::at(&p, tail) else { return 0 };
    assert!(matches!(lap, Lap::Cells(_) | Lap::Composed(..) | Lap::Rotated(_)), "a lap on cells");
    let cost = p.operations.len() as u32;
    let mut proved = 0;
    for budget in [cost, 2 * cost, 7 * cost, 100 * cost, 1000 * cost, 5000 * cost, 5000 * cost + 2] {
        let start = |e: &mut Engine| {
            e.cpu.pc = CODE;
            setup(e);
            e.run(1, &mut NoProcessIo);
            while e.cpu.pc != CODE { e.run(1, &mut NoProcessIo); }
        };
        let (mut e, mut oracle) = (engine(code, &data), engine(code, &data));
        start(&mut e);
        start(&mut oracle);
        let mut cpu = e.cpu.clone();
        let Some((paid, _, next)) = latch(&lap, &p, tail, &mut cpu, &mut e.memory, &mut e.index, false, budget, 0)
            else { continue };
        proved += 1;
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
        for a in (DATA..DATA + 8192).step_by(8) {
            assert_eq!(e.memory.read(a, 8).unwrap(), oracle.memory.read(a, 8).unwrap(), "budget {budget} at {a:#x}");
        }
    }
    proved
}

#[test]
fn a_stack_counter_advances_in_place() {
    // addq $3,-8(%rbp); dec %rcx; jnz
    let proved = agree_cells(&[0x48, 0x83, 0x45, 0xf8, 0x03, 0x48, 0xff, 0xc9, 0x75, 0xf6], |e| {
        e.cpu.registers[5] = DATA + 64;
        e.cpu.registers[1] = 3000;
    });
    assert!(proved > 3);
}

#[test]
fn spilled_locals_advance_in_place() {
    // addl $3,-8(%rbp); addl $1,-16(%rbp); movl -16(%rbp),%edx; cmpl -12(%rbp),%edx; jl
    let proved = agree_cells(&[0x83, 0x45, 0xf8, 0x03, 0x83, 0x45, 0xf0, 0x01, 0x8b, 0x55, 0xf0, 0x3b, 0x55, 0xf4, 0x7c, 0xf0], |e| {
        e.cpu.registers[5] = DATA + 64;
        e.write_memory(DATA + 64 - 12, 4, 2500).unwrap();
    });
    assert!(proved > 3);
}

#[test]
fn a_cell_located_by_another_advances() {
    // mov -40(%rbp),%rdx; addq $3,8(%rdx); dec %rcx; jnz
    let code = [0x48, 0x8b, 0x55, 0xd8, 0x48, 0x83, 0x42, 0x08, 0x03, 0x48, 0xff, 0xc9, 0x75, 0xf2];
    let proved = agree_cells(&code, |e| {
        e.cpu.registers[5] = DATA + 256;
        e.cpu.registers[1] = 3000;
        e.write_memory(DATA + 256 - 40, 8, DATA + 1024).unwrap();
    });
    assert!(proved > 3);
    // The located cell is the pointer itself: the lap changes its own origin.
    let proved = agree_cells(&code, |e| {
        e.cpu.registers[5] = DATA + 256;
        e.cpu.registers[1] = 3000;
        e.write_memory(DATA + 256 - 40, 8, DATA + 256 - 48).unwrap();
    });
    assert_eq!(proved, 0);
}

#[test]
fn an_invariant_slice_runs_once() {
    // mov %r9,%r10; popcnt %r9,%r11; imul %r11,%r10; movzbl %r10b,%r8d; add %r8,%rax; dec %rcx; jnz
    let proved = agree_cells(&[0x4d, 0x89, 0xca, 0xf3, 0x4d, 0x0f, 0xb8, 0xd9, 0x4d, 0x0f, 0xaf, 0xd3, 0x45, 0x0f,
        0xb6, 0xc2, 0x4c, 0x01, 0xc0, 0x48, 0xff, 0xc9, 0x75, 0xe8], |e| {
        e.cpu.registers[9] = 12345;
        e.cpu.registers[1] = 3000;
    });
    assert!(proved > 3);
}

#[test]
fn a_called_leaf_advances_with_its_return_address() {
    // call f; dec %rcx; jnz; f: add $3,%rax; ret
    let code = [0xe8, 5, 0, 0, 0, 0x48, 0xff, 0xc9, 0x75, 0xf6, 0x48, 0x83, 0xc0, 0x03, 0xc3];
    let proved = agree_cells_at(&code, 10, |p| p.operations[4].taken = Inside(1), |e| {
        e.cpu.registers[4] = DATA + 4096;
        e.cpu.registers[1] = 3000;
    });
    assert!(proved > 3);
}

#[test]
fn a_callee_saved_register_advances_through_its_stack_slot() {
    // call f; dec %rcx; jnz; f: push %rbx; mov %rcx,%rbx; add %rbx,%rax; pop %rbx; ret
    let code = [0xe8, 5, 0, 0, 0, 0x48, 0xff, 0xc9, 0x75, 0xf6, 0x53, 0x48, 0x89, 0xcb, 0x48, 0x01, 0xd8, 0x5b, 0xc3];
    let proved = agree_cells_at(&code, 10, |p| p.operations[7].taken = Inside(1), |e| {
        e.cpu.registers[4] = DATA + 4096;
        e.cpu.registers[3] = 77;
        e.cpu.registers[1] = 3000;
    });
    assert!(proved > 3);
}

#[test]
fn a_framed_callee_advances_through_its_frame_pointer() {
    // call g; dec %rcx; jnz; g: push %rbp; mov %rsp,%rbp; mov %rdi,-8(%rbp);
    // addq $3,-8(%rbp); mov -8(%rbp),%rdi; pop %rbp; addq $1,-8(%rbp); ret
    let code = [0xe8, 5, 0, 0, 0, 0x48, 0xff, 0xc9, 0x75, 0xf6, 0x55, 0x48, 0x89, 0xe5, 0x48, 0x89, 0x7d, 0xf8,
        0x48, 0x83, 0x45, 0xf8, 0x03, 0x48, 0x8b, 0x7d, 0xf8, 0x5d, 0x48, 0x83, 0x45, 0xf8, 0x01, 0xc3];
    let proved = agree_cells_at(&code, 10, |p| p.operations[10].taken = Inside(1), |e| {
        e.cpu.registers[4] = DATA + 4096;
        e.cpu.registers[5] = DATA + 2048;
        e.cpu.registers[7] = 5;
        e.cpu.registers[1] = 3000;
    });
    assert!(proved > 3);
    // The same frame left by LEAVE.
    let code = [0xe8, 5, 0, 0, 0, 0x48, 0xff, 0xc9, 0x75, 0xf6, 0x55, 0x48, 0x89, 0xe5, 0x48, 0x89, 0x7d, 0xf8,
        0x48, 0x83, 0x45, 0xf8, 0x03, 0x48, 0x8b, 0x7d, 0xf8, 0xc9, 0xc3];
    let proved = agree_cells_at(&code, 10, |p| p.operations[9].taken = Inside(1), |e| {
        e.cpu.registers[4] = DATA + 4096;
        e.cpu.registers[5] = DATA + 2048;
        e.cpu.registers[7] = 5;
        e.cpu.registers[1] = 3000;
    });
    assert!(proved > 3);
}

#[test]
fn arms_with_periods_three_and_two_compose_into_six_laps() {
    // inc %edx; cmp $3,%edx; jne 1f; xor %edx,%edx; add $5,%rax
    // 1: test $1,%ecx; jz 2f; add $7,%rax; 2: add $1,%rax; dec %rcx; jnz
    let code = [0xff, 0xc2, 0x83, 0xfa, 0x03, 0x75, 0x06, 0x31, 0xd2, 0x48, 0x83, 0xc0, 0x05, 0xf7, 0xc1, 0x01,
        0x00, 0x00, 0x00, 0x74, 0x04, 0x48, 0x83, 0xc0, 0x07, 0x48, 0x83, 0xc0, 0x01, 0x48, 0xff, 0xc9, 0x75, 0xde];
    let proved = agree_cells(&code, |e| { e.cpu.registers[1] = 30000; });
    assert!(proved > 3);
}

#[test]
fn a_byte_test_composes_as_its_doubleword() {
    // The same loop with test $1,%cl.
    let code = [0xff, 0xc2, 0x83, 0xfa, 0x03, 0x75, 0x06, 0x31, 0xd2, 0x48, 0x83, 0xc0, 0x05, 0xf6, 0xc1, 0x01,
        0x74, 0x04, 0x48, 0x83, 0xc0, 0x07, 0x48, 0x83, 0xc0, 0x01, 0x48, 0xff, 0xc9, 0x75, 0xe1];
    let proved = agree_cells(&code, |e| { e.cpu.registers[1] = 30000; });
    assert!(proved > 3);
}

#[test]
fn an_indirect_call_through_an_unchanged_slot_advances() {
    // call *-48(%rbp); dec %rcx; jnz; f: add $3,%rax; ret
    let code = [0xff, 0x55, 0xd0, 0x48, 0xff, 0xc9, 0x75, 0xf8, 0x48, 0x83, 0xc0, 0x03, 0xc3];
    let edges = |p: &mut Plan| {
        p.operations[0].taken = Inside(3);
        p.operations[4].taken = Inside(1);
    };
    let setup = |target: u64| move |e: &mut Engine| {
        e.cpu.registers[4] = DATA + 4096;
        e.cpu.registers[5] = DATA + 256;
        e.cpu.registers[1] = 3000;
        e.write_memory(DATA + 256 - 48, 8, target).unwrap();
    };
    assert!(agree_cells_at(&code, 8, edges, setup(CODE + 8)) > 3);
    // The slot names another function: the lap is not this one.
    assert_eq!(agree_cells_at(&code, 8, edges, setup(CODE + 9)), 0);
}

#[test]
fn a_byte_cell_advances_in_the_top_byte_of_its_register() {
    // addb $3,-1(%rbp); addq $1,-16(%rbp); dec %rcx; jnz
    let code = [0x80, 0x45, 0xff, 0x03, 0x48, 0x83, 0x45, 0xf0, 0x01, 0x48, 0xff, 0xc9, 0x75, 0xf2];
    let proved = agree_cells(&code, |e| {
        e.cpu.registers[5] = DATA + 256;
        e.cpu.registers[1] = 3000;
        e.write_memory(DATA + 255, 1, 0xfe).unwrap();
    });
    assert!(proved > 3);
    // Its sign is the byte's: the loop leaves when the byte reaches 0x80.
    // 1: addb $1,-1(%rbp); js 2f; dec %rcx; jnz 1b; 2:
    let code = [0x80, 0x45, 0xff, 0x01, 0x78, 0x05, 0x48, 0xff, 0xc9, 0x75, 0xf5];
    let proved = agree_cells(&code, |e| {
        e.cpu.registers[5] = DATA + 256;
        e.cpu.registers[1] = 3000;
    });
    assert!(proved > 3);
}

#[test]
fn a_division_of_invariants_runs_once_in_the_slice() {
    // mov $1000003,%eax; xor %edx,%edx; div %r9; add %rax,%r11; dec %rcx; jnz
    let code = [0xb8, 0x43, 0x42, 0x0f, 0x00, 0x31, 0xd2, 0x49, 0xf7, 0xf1, 0x49, 0x01, 0xc3, 0x48, 0xff, 0xc9, 0x75, 0xee];
    let proved = agree_cells(&code, |e| {
        e.cpu.registers[9] = 7;
        e.cpu.registers[1] = 3000;
    });
    assert!(proved > 3);
}

#[test]
fn a_conditional_move_claims_its_condition() {
    // A saturating add: add $3,%rax; cmp %r9,%rax; cmova %r9,%rax; dec %rcx; jnz
    let code = [0x48, 0x83, 0xc0, 0x03, 0x4c, 0x39, 0xc8, 0x49, 0x0f, 0x47, 0xc1, 0x48, 0xff, 0xc9, 0x75, 0xf0];
    for start in [0, 900, 5000] {
        let proved = agree_cells(&code, |e| {
            e.cpu.registers[0] = start;
            e.cpu.registers[9] = 4000;
            e.cpu.registers[1] = 3000;
        });
        assert!(proved > 3, "from {start}");
    }
    // Alternating: mov %r11,%r10; test $1,%cl; cmovz %r9,%r10; add %r10,%rax; dec %rcx; jnz
    let code = [0x4d, 0x89, 0xda, 0xf6, 0xc1, 0x01, 0x4d, 0x0f, 0x44, 0xd1, 0x4c, 0x01, 0xd0, 0x48, 0xff, 0xc9, 0x75, 0xee];
    let proved = agree_cells(&code, |e| {
        e.cpu.registers[9] = 5;
        e.cpu.registers[11] = 9;
        e.cpu.registers[1] = 3000;
    });
    assert!(proved > 3);
}

#[test]
fn cells_that_move_with_a_period_advance_as_fixed_cells() {
    // A ring of four: mov %edx,%r8d; and $3,%r8d; addq $3,-64(%rbp,%r8,8); inc %edx; dec %rcx; jnz
    let ring = [0x41, 0x89, 0xd0, 0x41, 0x83, 0xe0, 0x03, 0x4a, 0x83, 0x44, 0xc5, 0xc0, 0x03, 0xff, 0xc2, 0x48, 0xff, 0xc9, 0x75, 0xec];
    for start in [0, 1, 6] {
        let proved = agree_cells(&ring, |e| {
            e.cpu.registers[5] = DATA + 256;
            e.cpu.registers[2] = start;
            e.cpu.registers[1] = 3000;
        });
        assert!(proved > 3, "from {start}");
    }
    // Two cells: addq $3,(%rdx); xor $8,%rdx; dec %rcx; jnz
    let two = [0x48, 0x83, 0x02, 0x03, 0x48, 0x83, 0xf2, 0x08, 0x48, 0xff, 0xc9, 0x75, 0xf3];
    let proved = agree_cells(&two, |e| {
        e.cpu.registers[2] = DATA + 64;
        e.cpu.registers[1] = 3000;
    });
    assert!(proved > 3);
}

#[test]
fn a_jump_table_whose_index_comes_back_advances_as_one_lap() {
    // 0: jmp *(%r8,%rdx,8); t0: add $1,%rax; mov $1,%edx; jmp s
    // t1: add $2,%rax; mov $2,%edx; jmp s; t2: add $4,%rax; xor %edx,%edx
    // s: dec %rcx; jnz 0
    let code = [0x41, 0xff, 0x24, 0xd0, 0x48, 0x83, 0xc0, 0x01, 0xba, 0x01, 0x00, 0x00, 0x00, 0xeb, 0x11, 0x48,
        0x83, 0xc0, 0x02, 0xba, 0x02, 0x00, 0x00, 0x00, 0xeb, 0x06, 0x48, 0x83, 0xc0, 0x04, 0x31, 0xd2,
        0x48, 0xff, 0xc9, 0x75, 0xdb];
    let edges = |p: &mut Plan| {
        p.operations[0].taken = Inside(1);
        p.operations[0].fallthrough = Inside(4);
        p.fanout.push((0, 7));
    };
    for index in [0u64, 2] {
        let proved = agree_cells_at(&code, code.len(), edges, |e| {
            e.cpu.registers[8] = DATA;
            e.cpu.registers[2] = index;
            e.cpu.registers[1] = 3000;
            for (k, t) in [4u64, 0xf, 0x1a].into_iter().enumerate() {
                e.write_memory(DATA + 8 * k as u64, 8, CODE + t).unwrap();
            }
        });
        assert!(proved > 3, "from {index}");
    }
}

/// Complete laps from the loop's head against the interpreter, at every
/// budget. The laps that stay behind run before the states are compared,
/// since they restore the flags and the registers a system call clobbers.
fn agree_whole(code: &[u8], setup: impl Fn(&mut Engine)) -> u32 {
    let data: Vec<u8> = (0..8192u32).map(|k| (k * 37 % 251) as u8).collect();
    let answer = |n| crate::system::linux::syscalls::LinuxProcessState::constant(n);
    let mut proved = 0;
    for budget in [100u32, 1000, 20_000, 60_000, 60_001] {
        let (mut e, mut oracle) = (engine(code, &data), engine(code, &data));
        for e in [&mut e, &mut oracle] { e.cpu.pc = CODE; setup(e); }
        let whole = super::cells::Whole::new(CODE, 1 << 15);
        let Some((paid, _)) = whole.apply(&mut e.cpu, &mut e.memory, &mut e.index, &answer, budget) else { continue };
        assert!(paid < budget);
        proved += 1;
        let run = |e: &mut Engine, n: u64| {
            let goal = e.work.retired + n;
            while e.work.retired < goal {
                match e.run((goal - e.work.retired) as u32, &mut NoProcessIo) {
                    Stop::Budget | Stop::PreparationRequested { .. } => {}
                    stop => panic!("{stop:?} at budget {budget}"),
                }
            }
        };
        run(&mut e, u64::from(budget - paid));
        run(&mut oracle, u64::from(budget));
        assert_eq!(e.cpu.registers, oracle.cpu.registers, "budget {budget}");
        assert_eq!(e.cpu.vectors, oracle.cpu.vectors, "budget {budget}");
        assert_eq!(e.cpu.flags & 0x8d5, oracle.cpu.flags & 0x8d5, "budget {budget}");
        assert_eq!(e.cpu.pc, oracle.cpu.pc, "budget {budget}");
        for a in (DATA..DATA + 8192).step_by(8) {
            assert_eq!(e.memory.read(a, 8).unwrap(), oracle.memory.read(a, 8).unwrap(), "budget {budget} at {a:#x}");
        }
    }
    proved
}

const FOREVER: [u8; 2] = [0xeb, 0xfe];

#[test]
fn a_loop_around_a_counted_loop_advances_as_one_lap() {
    // mov $1024,%ecx; h: add %rcx,%rax; dec %ecx; jnz h; add $5,%rax; dec %r8; jnz
    let code = [&[0xb9, 0, 4, 0, 0, 0x48, 0x01, 0xc8, 0xff, 0xc9, 0x75, 0xf9, 0x48, 0x83, 0xc0, 0x05,
        0x49, 0xff, 0xc8, 0x75, 0xeb][..], &FOREVER].concat();
    assert!(agree_whole(&code, |e| { e.cpu.registers[8] = 200; e.cpu.registers[0] = 7; }) >= 3);
}

#[test]
fn a_loop_around_a_loop_with_free_registers_advances_as_one_lap() {
    // mov $100,%ecx; h: lea (%rax,%rbx,2),%rax; add %edx,%esi; dec %ecx; jnz h; add $3,%rbx; dec %r8; jnz
    let code = [&[0xb9, 100, 0, 0, 0, 0x48, 0x8d, 0x04, 0x58, 0x01, 0xd6, 0xff, 0xc9, 0x75, 0xf6,
        0x48, 0x83, 0xc3, 0x03, 0x49, 0xff, 0xc8, 0x75, 0xe8][..], &FOREVER].concat();
    assert!(agree_whole(&code, |e| {
        e.cpu.registers[8] = 1500;
        e.cpu.registers[3] = 11;
        e.cpu.registers[2] = 0xdead_beef;
        e.cpu.registers[6] = 0x1234_5678_9abc_def0;
    }) >= 3);
}

#[test]
fn vector_lanes_advance_like_registers() {
    // paddq %xmm1,%xmm0; paddd... one width at a time; dec %rcx; jnz
    for op in [0xd4u8, 0xfe, 0xfb, 0xfa] {
        let code = [&[0x66, 0x0f, op, 0xc1, 0x48, 0xff, 0xc9, 0x75, 0xf7][..], &FOREVER].concat();
        assert!(agree_whole(&code, |e| {
            e.cpu.registers[1] = 3000;
            e.cpu.flags |= 1;
            for k in 0..16 { e.cpu.vectors[0][k] = 0xf0 ^ k as u8; e.cpu.vectors[1][k] = 0x91 + 7 * k as u8; }
        }) >= 4, "{op:#x}");
    }
}

#[test]
fn a_system_call_that_only_answers_is_a_word() {
    // push %rcx; mov $39,%eax; syscall; pop %rcx; add %rax,%rbx; dec %rcx; jnz
    let code = [&[0x51, 0xb8, 39, 0, 0, 0, 0x0f, 0x05, 0x59, 0x48, 0x01, 0xc3, 0x48, 0xff, 0xc9, 0x75, 0xef][..], &FOREVER].concat();
    assert!(agree_whole(&code, |e| { e.cpu.registers[4] = DATA + 256; e.cpu.registers[1] = 3000; }) >= 4);
    // The same call, whose clobbered RCX the lap reads.
    let code = [&[0xb8, 39, 0, 0, 0, 0x0f, 0x05, 0x48, 0x01, 0xcb, 0x49, 0xff, 0xc8, 0x75, 0xf1][..], &FOREVER].concat();
    assert_eq!(agree_whole(&code, |e| e.cpu.registers[8] = 3000), 0);
}

#[test]
fn a_jump_table_advances_without_a_region() {
    // lea tbl(%rip),%r8; jmp *(%r8,%rdx,8); three arms; dec %rcx; jnz
    let code: Vec<u8> = [&[0x4c, 0x8d, 0x05, 0xf9, 0x0f, 0, 0, 0x41, 0xff, 0x24, 0xd0][..],
        &[0x48, 0x83, 0xc0, 1, 0xba, 1, 0, 0, 0, 0xeb, 17],
        &[0x48, 0x83, 0xc0, 2, 0xba, 2, 0, 0, 0, 0xeb, 6],
        &[0x48, 0x83, 0xc0, 4, 0x31, 0xd2],
        &[0x48, 0xff, 0xc9, 0x75, 0xd4], &FOREVER].concat();
    for first in 0..3 {
        assert!(agree_whole(&code, |e| {
            for (k, at) in [11u64, 22, 33].into_iter().enumerate() { e.write_memory(DATA + 8 * k as u64, 8, CODE + at).unwrap(); }
            e.cpu.registers[2] = first;
            e.cpu.registers[1] = 3000;
        }) >= 3, "from {first}");
    }
}

#[test]
fn an_inner_loop_bounded_by_a_register_advances_as_one_lap() {
    // xor %ecx,%ecx; h: add %rcx,%rax; inc %ecx; cmp %r9d,%ecx; jl h; add $5,%rax; dec %r8; jnz
    let code = [&[0x31, 0xc9, 0x48, 0x01, 0xc8, 0xff, 0xc1, 0x44, 0x39, 0xc9, 0x7c, 0xf6, 0x48, 0x83, 0xc0, 0x05,
        0x49, 0xff, 0xc8, 0x75, 0xeb][..], &FOREVER].concat();
    assert!(agree_whole(&code, |e| { e.cpu.registers[8] = 200; e.cpu.registers[9] = 100; }) >= 3);
}

#[test]
fn three_nested_loops_advance_as_one_lap() {
    // mov $16,%edx; m: mov $16,%ecx; h: add %rdx,%rax; dec %ecx; jnz h; dec %edx; jnz m; dec %r8; jnz
    let code = [&[0xba, 16, 0, 0, 0, 0xb9, 16, 0, 0, 0, 0x48, 0x01, 0xd0, 0xff, 0xc9, 0x75, 0xf9,
        0xff, 0xca, 0x75, 0xf0, 0x49, 0xff, 0xc8, 0x75, 0xe6][..], &FOREVER].concat();
    assert!(agree_whole(&code, |e| e.cpu.registers[8] = 200) >= 3);
}

#[test]
fn a_vector_word_in_memory_is_four_lanes() {
    // paddd (%rsi),%xmm0; dec %rcx; jnz
    let code = [&[0x66, 0x0f, 0xfe, 0x06, 0x48, 0xff, 0xc9, 0x75, 0xf7][..], &FOREVER].concat();
    assert!(agree_whole(&code, |e| { e.cpu.registers[6] = DATA + 32; e.cpu.registers[1] = 3000; }) >= 4);
}

#[test]
fn a_buffer_each_lap_replaces_is_not_state() {
    // o: mov %rsi,%rdi; mov $64,%ecx; h: mov %rax,(%rdi); add $8,%rdi; dec %ecx; jnz h; inc %rax; dec %r8; jnz
    let code = [&[0x48, 0x89, 0xf7, 0xb9, 64, 0, 0, 0, 0x48, 0x89, 0x07, 0x48, 0x83, 0xc7, 0x08, 0xff, 0xc9, 0x75, 0xf5,
        0x48, 0xff, 0xc0, 0x49, 0xff, 0xc8, 0x75, 0xe5][..], &FOREVER].concat();
    assert!(agree_whole(&code, |e| { e.cpu.registers[6] = DATA + 64; e.cpu.registers[8] = 200; }) >= 3);
}

#[test]
fn the_sum_of_a_table_no_lap_changes_is_a_word() {
    // o: xor %ecx,%ecx; h: add (%rsi,%rcx,8),%rax; inc %ecx; cmp $64,%ecx; jne h; dec %r8; jnz
    let code = [&[0x31, 0xc9, 0x48, 0x03, 0x04, 0xce, 0xff, 0xc1, 0x83, 0xf9, 0x40, 0x75, 0xf5, 0x49, 0xff, 0xc8, 0x75, 0xee][..], &FOREVER].concat();
    assert!(agree_whole(&code, |e| { e.cpu.registers[6] = DATA + 64; e.cpu.registers[8] = 200; }) >= 3);
    // The same loop, whose sum goes back into the table, still agrees.
    let code = [&[0x31, 0xc9, 0x48, 0x03, 0x04, 0xce, 0xff, 0xc1, 0x83, 0xf9, 0x40, 0x75, 0xf5, 0x48, 0x89, 0x46, 0x08, 0x49, 0xff, 0xc8, 0x75, 0xea][..], &FOREVER].concat();
    agree_whole(&code, |e| { e.cpu.registers[6] = DATA + 64; e.cpu.registers[8] = 200; });
}

#[test]
fn a_store_of_an_advancing_word_is_one_transfer() {
    // h: mov %rax,(%rdi); add $8,%rdi; add $3,%rax; dec %ecx; jnz. Then the
    // same with the store after the addition, and with doublewords.
    let set = |e: &mut Engine| {
        e.cpu.registers[7] = DATA + 8;
        e.cpu.registers[0] = 0xffff_fff0;
        e.cpu.registers[1] = 900;
    };
    agree(&[0x48, 0x89, 0x07, 0x48, 0x83, 0xc7, 0x08, 0x48, 0x83, 0xc0, 0x03, 0xff, 0xc9, 0x75, 0xf1], set);
    agree(&[0x48, 0x83, 0xc0, 0x03, 0x48, 0x89, 0x07, 0x48, 0x83, 0xc7, 0x08, 0xff, 0xc9, 0x75, 0xf1], set);
    // mov %rax,(%rdi); add $8,%rdi; add $3,%eax; dec %ecx; jnz
    agree(&[0x48, 0x89, 0x07, 0x48, 0x83, 0xc7, 0x08, 0x83, 0xc0, 0x03, 0xff, 0xc9, 0x75, 0xf2], set);
    // mov %eax,(%rdi); add $4,%rdi; add $3,%eax; dec %ecx; jnz
    agree(&[0x89, 0x07, 0x48, 0x83, 0xc7, 0x04, 0x83, 0xc0, 0x03, 0xff, 0xc9, 0x75, 0xf3], set);
}

#[test]
fn a_whole_lap_leaves_flags_under_which_its_branch_was_taken() {
    // xor %ecx,%ecx; h: add (%rsi,%rcx,8),%rax; inc %ecx; cmp $64,%ecx; jne h;
    // dec %r8; then a branch back under several conditions. The flags that
    // arrive may be stale: generated code publishes only those it needs.
    for (cc, name) in [(0x75u8, "jnz"), (0x7f, "jg"), (0x79, "jns")] {
        let code = [0x31, 0xc9, 0x48, 0x03, 0x04, 0xce, 0xff, 0xc1, 0x83, 0xf9, 0x40, 0x75, 0xf5, 0x49, 0xff, 0xc8, cc, 0xee];
        for stale in [0, 0x44, 0x80, 0x800, 0x8d5] {
            let data = vec![3u8; 8192];
            let mut e = engine(&code, &data);
            let p = plan(&e, &code);
            let tail = p.operations.len() - 1;
            let lap = Lap::at(&p, tail).expect("a proved lap");
            assert!(matches!(lap, Lap::Whole(_)));
            (e.cpu.registers[6], e.cpu.registers[8]) = (DATA, 200);
            e.cpu.flags = 0x202 | stale;
            let mut cpu = e.cpu.clone();
            assert!(latch(&lap, &p, tail, &mut cpu, &mut e.memory, &mut e.index, false, 10_000, 0).is_some());
            assert!(cpu.condition(cc & 15), "{name} with {stale:#x}");
            assert_eq!(cpu.flags & 0x202, 0x202);
        }
    }
}

#[test]
fn every_condition_can_be_satisfied() {
    for cc in 0..16 {
        for flags in 0..1 << 12 {
            let mut cpu = crate::arch::x86::Cpu { flags, ..Default::default() };
            cpu.satisfy(cc);
            assert!(cpu.condition(cc));
            assert_eq!(cpu.flags & !0x8c5, flags & !0x8c5);
        }
    }
}

#[test]
fn a_vector_sum_beside_an_inner_loop_reads_no_placeholder() {
    // movdqu %xmm0,16(%rdi); paddd %xmm0,%xmm2; mov $13,%ecx;
    // h: add (%rsi,%rcx,8),%r9; dec %rcx; jnz h; dec %r8; jnz
    let code = [&[0xf3, 0x0f, 0x7f, 0x47, 0x10, 0x66, 0x0f, 0xfe, 0xd0, 0xb9, 13, 0, 0, 0,
        0x4c, 0x03, 0x0c, 0xce, 0x48, 0xff, 0xc9, 0x75, 0xf7, 0x49, 0xff, 0xc8, 0x75, 0xe4][..], &FOREVER].concat();
    agree_whole(&code, |e| {
        (e.cpu.registers[6], e.cpu.registers[7], e.cpu.registers[8]) = (DATA, DATA + 4096, 400);
        e.cpu.vectors[0] = [7; 16];
    });
}

#[test]
fn a_dead_counter_still_decides_the_exit_and_its_flags() {
    // h: shr $2,%rax; add $57,%r10; inc %ecx; cmp $1300,%ecx; jb h; mov $9,%ecx
    let code = [0x48, 0xc1, 0xe8, 0x02, 0x49, 0x83, 0xc2, 0x39, 0xff, 0xc1, 0x81, 0xf9, 0x14, 0x05, 0, 0, 0x72, 0xee, 0xb9, 9, 0, 0, 0];
    agree_exit(&code, 4, |e| {
        e.cpu.registers[0] = 0xffff_ffff_ff1d_67ed;
        e.cpu.registers[1] = 0;
    });
    // h: add $3,%rcx; mov %rcx,%rdx; dec %rsi; jnz h; mov $9,%ecx: a live
    // register takes its word from the dead one.
    let code = [0x48, 0x83, 0xc1, 0x03, 0x48, 0x89, 0xca, 0x48, 0xff, 0xce, 0x75, 0xf4, 0xb9, 9, 0, 0, 0];
    agree_exit(&code, 3, |e| {
        e.cpu.registers[1] = 5;
        e.cpu.registers[6] = 3000;
    });
    // h: add %rsi,%rax; add %rsi,%rbx; inc %rbx; mov %rbx,%rdx; sub %rax,%rdx;
    // cmp $3000,%rdx; jb h; xor %eax,%eax; xor %ebx,%ebx: a difference of two
    // dead registers that moves.
    let code = [0x48, 0x01, 0xf0, 0x48, 0x01, 0xf3, 0x48, 0xff, 0xc3, 0x48, 0x89, 0xda, 0x48, 0x29, 0xc2,
        0x48, 0x81, 0xfa, 0xb8, 0x0b, 0, 0, 0x72, 0xe8, 0x31, 0xc0, 0x31, 0xdb];
    agree_exit(&code, 6, |e| {
        e.cpu.registers[0] = 5;
        e.cpu.registers[3] = 5;
        e.cpu.registers[6] = 77;
    });
}

#[test]
fn an_inner_loop_closed_by_a_jump_advances_as_one_lap() {
    // o: xor %ecx,%ecx; h: cmpb $0,(%rsi,%rcx); je e; inc %rcx; jmp h; e: add %rcx,%rax; dec %r8; jnz o
    let code = [0x31, 0xc9, 0x80, 0x3c, 0x0e, 0, 0x74, 5, 0x48, 0xff, 0xc1, 0xeb, 0xf5, 0x48, 0x01, 0xc8, 0x49, 0xff, 0xc8, 0x75, 0xeb];
    let mut data = vec![7u8; 8192];
    data[63] = 0;
    let mut e = engine(&code, &data);
    let p = plan(&e, &code);
    let tail = p.operations.len() - 1;
    let lap = Lap::at(&p, tail).expect("a proved lap");
    assert!(matches!(lap, Lap::Whole(_)));
    (e.cpu.registers[6], e.cpu.registers[8]) = (DATA, 400);
    let mut cpu = e.cpu.clone();
    let (paid, _, next) = latch(&lap, &p, tail, &mut cpu, &mut e.memory, &mut e.index, false, 1_000_000, 0).unwrap();
    let laps = 400 - cpu.registers[8];
    assert!(laps > 390 && next == CODE);
    assert_eq!((cpu.registers[0], u64::from(paid)), (63 * laps, laps * (1 + 63 * 4 + 2 + 3)));
}

#[test]
fn a_fold_before_a_counter_that_keeps_the_carry_leaves_its_own() {
    // h: movzbl (%rsi),%eax; add %rax,%rdx; inc %rsi; dec %ecx; jnz h
    let code = [0x0f, 0xb6, 0x06, 0x48, 0x01, 0xc2, 0x48, 0xff, 0xc6, 0xff, 0xc9, 0x75, 0xf3];
    for start in [0u64, 5u64.wrapping_neg(), 40_000u64.wrapping_neg(), 12_000u64.wrapping_neg()] {
        agree(&code, |e| {
            e.cpu.registers[1] = 900;
            e.cpu.registers[2] = start;
            e.cpu.registers[6] = DATA + 16;
        });
    }
    // The same with the bytes high, so that the last addition carries.
    // mov (%rsi),%eax; add %eax,%edx; lea 4(%rsi),%rsi; dec %ecx; jnz h
    let words = [0x8b, 0x06, 0x01, 0xc2, 0x48, 0x8d, 0x76, 0x04, 0xff, 0xc9, 0x75, 0xf4];
    let data = vec![0xffu8; 8192];
    agree_on(&words, &data, |e| {
        e.cpu.registers[1] = 900;
        e.cpu.registers[2] = 0;
        e.cpu.registers[6] = DATA + 16;
    });
}

#[test]
fn vector_shifts_and_products_advance_by_lanes() {
    let seed = |e: &mut Engine| {
        e.cpu.registers[1] = 3000;
        for k in 0..16 { e.cpu.vectors[0][k] = 0xf0 ^ k as u8; e.cpu.vectors[1][k] = 0x91 + 7 * k as u8; }
    };
    // movdqa %xmm0,%xmm1; psllq $13,%xmm1; pxor %xmm1,%xmm0; dec %rcx; jnz
    let code = [&[0x66, 0x0f, 0x6f, 0xc8, 0x66, 0x0f, 0x73, 0xf1, 13, 0x66, 0x0f, 0xef, 0xc1, 0x48, 0xff, 0xc9, 0x75, 0xee][..], &FOREVER].concat();
    assert!(agree_whole(&code, seed) >= 4);
    // The same in doublewords: movdqa; psrld $5,%xmm1; pxor
    let code = [&[0x66, 0x0f, 0x6f, 0xc8, 0x66, 0x0f, 0x72, 0xd1, 5, 0x66, 0x0f, 0xef, 0xc1, 0x48, 0xff, 0xc9, 0x75, 0xee][..], &FOREVER].concat();
    assert!(agree_whole(&code, seed) >= 4);
    // A count past the lane clears it: psrlq $64,%xmm0; dec %rcx; jnz
    let code = [&[0x66, 0x0f, 0x73, 0xd0, 64, 0x48, 0xff, 0xc9, 0x75, 0xf6][..], &FOREVER].concat();
    agree_whole(&code, seed);
    // pmuludq %xmm1,%xmm0; dec %rcx; jnz
    let code = [&[0x66, 0x0f, 0xf4, 0xc1, 0x48, 0xff, 0xc9, 0x75, 0xf7][..], &FOREVER].concat();
    assert!(agree_whole(&code, seed) >= 4);
    // The high halves are read: paddd %xmm0,%xmm2 after the product.
    let code = [&[0x66, 0x0f, 0xf4, 0xc1, 0x66, 0x0f, 0xfe, 0xd0, 0x48, 0xff, 0xc9, 0x75, 0xf3][..], &FOREVER].concat();
    agree_whole(&code, seed);
}

#[test]
fn looks_that_gain_little_never_cost_more_than_the_loop_itself() {
    // h: add $3,%rax; dec %rcx; jnz h
    let code = [0x48, 0x83, 0xc0, 3, 0x48, 0xff, 0xc9, 0x75, 0xf7];
    let e = engine(&code, &[0; 8192]);
    let (p, index) = (plan(&e, &code), super::Index::default());
    // An offer asks only after the price of a look in laps.
    let price = index.get(&p, 2).unwrap().price();
    let offer = index.get(&p, 2).unwrap().offer(true).unwrap();
    assert!(offer.laps * 3 >= price && (offer.laps - 1) * 3 < price);
    // Every arrival stands for that much work of the loop.
    let mut looks = 0;
    for arrivals in 1..=10_000 {
        if !index.owes(2) {
            looks += 1;
            assert!(!index.settle(2, 96));
        }
        assert!(looks <= arrivals);
    }
    assert!(looks <= 14, "{looks} looks for nothing");
    // One look that pays for itself and the latch may ask at every arrival.
    while index.owes(2) {}
    assert!(index.settle(2, price));
    assert!(!index.owes(2) && index.settle(2, price) && !index.owes(2));
}

#[test]
fn a_callee_that_writes_through_a_copied_argument_returns() {
    // call g; dec %r12; jnz; g: mov %rdi,%rbx; addq $1,(%rbx); ret
    let code = [0xe8, 5, 0, 0, 0, 0x49, 0xff, 0xcc, 0x75, 0xf6, 0x48, 0x89, 0xfb, 0x48, 0x83, 0x03, 0x01, 0xc3];
    let proved = agree_cells_at(&code, 10, |p| p.operations[5].taken = Inside(1), |e| {
        e.cpu.registers[4] = DATA + 4096;
        e.cpu.registers[7] = DATA + 256;
        e.cpu.registers[12] = 3000;
    });
    assert!(proved > 3);
}

#[test]
fn a_step_no_path_closes_is_not_offered() {
    // A shift register plus a constant, in line and through a call.
    let step: &[u8] = &[
        0x48, 0x89, 0xfa, 0x48, 0xc1, 0xe2, 0x0d, 0x48, 0x31, 0xfa, 0x48, 0x89, 0xd0, 0x48, 0xc1, 0xe8, 0x07, 0x48, 0x31, 0xc2,
        0x48, 0x89, 0xd0, 0x48, 0xc1, 0xe0, 0x11, 0x48, 0x31, 0xd0, 0x48, 0x8d, 0x48, 0x03, 0x48, 0x83, 0xe8, 0x01,
        0x83, 0xe2, 0x40, 0x48, 0x0f, 0x45, 0xc1,
    ];
    // inc %rsi; mov %rax,%rdi; cmp %rbx,%rsi
    let count: &[u8] = &[0x48, 0x83, 0xc6, 0x01, 0x48, 0x89, 0xc7, 0x48, 0x39, 0xde];
    let mut inline = [step, count].concat();
    inline.extend([0x7c, (inline.len() as u8 + 2).wrapping_neg()]);
    let called = [&[0xe8, 12, 0, 0, 0], count, &[0x7c, 0xef], step, &[0xc3]].concat();
    for (code, end) in [(&inline, inline.len()), (&called, 17)] {
        let mut p = plan(&engine(code, &[0; 8192]), code);
        if end == 17 { p.operations.last_mut().unwrap().taken = Inside(1); }
        let tail = p.operations.iter().position(|op| op.pc + u64::from(op.rule.length) == CODE + end as u64).unwrap();
        assert!(matches!(p.operations[tail].taken, Inside(_)));
        assert!(Lap::at(&p, tail).is_none());
    }
}

#[test]
fn an_inner_count_that_moves_with_the_outer_lap() {
    type Case = (&'static [u8], fn(&mut [u64; 16]));
    let cases: [Case; 10] = [
        // o: mov %r8,%rcx; h: add $3,%rax; dec %rcx; jnz h; dec %r8; jnz o
        (&[0x4c, 0x89, 0xc1, 0x48, 0x83, 0xc0, 0x03, 0x48, 0xff, 0xc9, 0x75, 0xf7, 0x49, 0xff, 0xc8, 0x75, 0xef], |r| { r[8] = 300; }),
        // o: xor %ecx,%ecx; h: add %rcx,%rax; inc %rcx; cmp %rdx,%rcx; jb h; inc %rdx; cmp %r8,%rdx; jne o
        (&[0x31, 0xc9, 0x48, 0x01, 0xc8, 0x48, 0xff, 0xc1, 0x48, 0x39, 0xd1, 0x72, 0xf5, 0x48, 0xff, 0xc2, 0x4c, 0x39, 0xc2, 0x75, 0xeb], |r| { r[2] = 5; r[8] = 300; }),
        // o: xor %ecx,%ecx; h: add %ecx,%eax; add %esi,%ebx; lea 5(%rcx,%rcx,2),%edi; inc %ecx; cmp %edx,%ecx; jl h; inc %edx; cmp %r8d,%edx; jne o
        (&[0x31, 0xc9, 0x01, 0xc8, 0x01, 0xf3, 0x8d, 0x7c, 0x49, 0x05, 0xff, 0xc1, 0x39, 0xd1, 0x7c, 0xf2, 0xff, 0xc2, 0x44, 0x39, 0xc2, 0x75, 0xe9], |r| { r[2] = 5; r[8] = 300; r[0] = 0xffff_0000; r[6] = 77777; }),
        // o: xor %ecx,%ecx; h: add %rsi,%rax; add %rax,%rbx; add $1,%rcx; cmp %rcx,%rdx; jg h; add $5,%rdx; dec %r8; jne o
        (&[0x31, 0xc9, 0x48, 0x01, 0xf0, 0x48, 0x01, 0xc3, 0x48, 0x83, 0xc1, 0x01, 0x48, 0x39, 0xca, 0x7f, 0xf1, 0x48, 0x83, 0xc2, 0x05, 0x49, 0xff, 0xc8, 0x75, 0xe6], |r| { r[2] = 5; r[8] = 250; r[6] = 9; }),
        // o: mov %rdx,%rcx; h: lea (%rax,%rcx,4),%rax; inc %rcx; cmp %r8,%rcx; jne h; inc %rdx; cmp %r8,%rdx; jne o
        (&[0x48, 0x89, 0xd1, 0x48, 0x8d, 0x04, 0x88, 0x48, 0xff, 0xc1, 0x4c, 0x39, 0xc1, 0x75, 0xf4, 0x48, 0xff, 0xc2, 0x4c, 0x39, 0xc2, 0x75, 0xe9], |r| { r[8] = 300; }),
        // o: mov %r8,%rcx; h: add $3,%rax; dec %rcx; jnz h; mov %r8,%rcx; i: add %rcx,%rbx; sub $1,%rcx; jne i; dec %r8; jnz o
        (&[0x4c, 0x89, 0xc1, 0x48, 0x83, 0xc0, 0x03, 0x48, 0xff, 0xc9, 0x75, 0xf7, 0x4c, 0x89, 0xc1, 0x48, 0x01, 0xcb, 0x48, 0x83, 0xe9, 0x01, 0x75, 0xf7, 0x49, 0xff, 0xc8, 0x75, 0xe3], |r| { r[8] = 300; }),
        // o: mov %edx,%ecx; h: lea (%rax,%rcx,4),%eax; inc %ecx; cmp %r8d,%ecx; jl h; inc %edx; cmp %r8d,%edx; jne o
        (&[0x89, 0xd1, 0x8d, 0x04, 0x88, 0xff, 0xc1, 0x44, 0x39, 0xc1, 0x7c, 0xf6, 0xff, 0xc2, 0x44, 0x39, 0xc2, 0x75, 0xed], |r| { r[8] = 300; }),
        // o: lea 1(%r8),%rcx; h: add %ecx,%r9d; dec %rcx; jnz h; dec %r8; jnz o
        (&[0x49, 0x8d, 0x48, 0x01, 0x41, 0x01, 0xc9, 0x48, 0xff, 0xc9, 0x75, 0xf8, 0x49, 0xff, 0xc8, 0x75, 0xef], |r| { r[8] = 300; r[9] = 0xffff_fff0; }),
        // o: lea 1(%r8),%ecx; h: add %rax,%r9; add %ecx,%r11d; add %ecx,%edx; dec %ecx; jnz h; inc %r8d; cmp $300,%r8d; jne o
        (&[0x41, 0x8d, 0x48, 0x01, 0x49, 0x01, 0xc1, 0x41, 0x01, 0xcb, 0x01, 0xca, 0xff, 0xc9, 0x75, 0xf4, 0x41, 0xff, 0xc0, 0x41, 0x81, 0xf8, 0x2c, 0x01, 0x00, 0x00, 0x75, 0xe4], |r| { r[8] = 3; r[9] = 1 << 40; r[0] = 77; r[2] = 0xffff_ff00; }),
        // o: movdqu %xmm0,16(%rdi); push %rdx; pop %rdx; lea 1(%r8),%rcx; h: add %ecx,%r9d; dec %rcx; jnz h; mov 48(%rsp),%rbx; dec %r8; jnz o
        (&[0xf3, 0x0f, 0x7f, 0x47, 0x10, 0x52, 0x5a, 0x49, 0x8d, 0x48, 0x01, 0x41, 0x01, 0xc9, 0x48, 0xff, 0xc9, 0x75, 0xf8, 0x48, 0x8b, 0x5c, 0x24, 0x30, 0x49, 0xff, 0xc8, 0x75, 0xe3], |r| { r[8] = 150; r[9] = 0xffff_fff0; r[7] = 0x2000; r[4] = 0x2800; }),
    ];
    for (k, (code, set)) in cases.into_iter().enumerate() {
        let code = [code, &FOREVER].concat();
        assert!(agree_whole(&code, |e| set(&mut e.cpu.registers)) >= 3, "case {k}");
    }
}

#[test]
fn a_doubleword_below_zero_adds_no_carry_to_a_whole_word() {
    let loops: [&[u8]; 3] = [
        // h: add %ecx,%eax; mov %rax,%rax; dec %ecx; cmp $-3,%ecx; jg h
        &[0x01, 0xc8, 0x48, 0x89, 0xc0, 0xff, 0xc9, 0x83, 0xf9, 0xfd, 0x7f, 0xf4],
        // h: add %ecx,%r9d; add %rdx,%r9; dec %ecx; cmp $-3,%ecx; jg h
        &[0x41, 0x01, 0xc9, 0x49, 0x01, 0xd1, 0xff, 0xc9, 0x83, 0xf9, 0xfd, 0x7f, 0xf3],
        // h: lea (%rax,%rcx,4),%eax; add %rdx,%rax; sub $1,%ecx; cmp $-90,%ecx; jne h
        &[0x8d, 0x04, 0x88, 0x48, 0x01, 0xd0, 0x83, 0xe9, 0x01, 0x83, 0xf9, 0xa6, 0x75, 0xf2],
    ];
    for code in loops {
        agree(code, |e| {
            (e.cpu.registers[0], e.cpu.registers[1], e.cpu.registers[2], e.cpu.registers[9]) = (0x50, 60, 7, 0x1234_5678);
        });
    }
}
