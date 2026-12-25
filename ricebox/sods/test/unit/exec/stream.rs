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
        let Some((paid, _, next)) = lap.apply(&p, tail, &mut cpu, &mut e.memory, &mut e.index, false, budget, 0)
            else { refused.set(refused.get() + 1); continue };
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
    for budget in [3, 50, 1000, 100_000, 10_000_000] {
        let mut cpu = start.clone();
        let Some((paid, _, next)) = lap.apply(&p, tail, &mut cpu, &mut e.memory, &mut e.index, false, budget, 0)
            else { continue };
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
        let Some((paid, _, next)) = lap.apply(&p, tail, &mut cpu, &mut e.memory, &mut e.index, false, budget, 0)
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
