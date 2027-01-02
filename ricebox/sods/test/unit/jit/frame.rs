use super::{frame, Bytes, FLAGS, MEMORY, REGS, SCRATCH};

#[test]
fn frame_code_matches_the_region_abi() {
    // Pin the wire encoding independently of emitter constants and Rust layout.
    let mut head = vec![
        0x20, 0, 0x28, 2, 0, 0x21, 28, 0x20, 0, 0x28, 2, 4, 0x21, 29, 0x20, 0, 0x41, 8, 0x6a, 0x21,
        30,
    ];
    let mut tail = Vec::new();
    for i in 0..16u8 {
        head.extend([0x20, 28, 0x29, 3, i * 8, 0x21, 2 + i]);
        tail.extend([0x20, 28, 0x20, 2 + i, 0x37, 3, i * 8]);
    }
    head.extend([
        0x20, 28, 0x29, 3, 0x88, 1, 0x21, 18, 0x20, 28, 0x29, 3, 0x80, 1, 0x21, 24, 0x20, 24, 0x21,
        25, 0x20, 1, 0x21, 19,
    ]);
    tail.extend([
        0x20, 28, 0x20, 18, 0x37, 3, 0x88, 1, 0x20, 28, 0x20, 25, 0x37, 3, 0x80, 1, 0x20, 0, 0x20,
        31, 0x37, 3, 16, 0x20, 1, 0x20, 19, 0x6b, 0x0b,
    ]);
    let mut header = Bytes::default();
    let mut body = Bytes::default();
    body.local(MEMORY);
    body.local(SCRATCH);
    for r in REGS..=FLAGS { body.set(r); }
    let end = body.0.len();
    frame::emit(&mut header, &mut body, 0);
    assert_eq!(header.0, head);
    assert_eq!(body.0[end..], tail);
}

#[test]
fn a_read_only_source_never_spills_and_a_write_only_destination_survives_a_cut() {
    let mut header = Bytes::default();
    let mut body = Bytes::default();
    body.local(REGS + 1);
    body.set(REGS + 9);
    let end = body.0.len();
    frame::emit(&mut header, &mut body, 0);
    assert_eq!(header.0, [
        0x20, 0, 0x28, 2, 0, 0x21, 28,
        0x20, 28, 0x29, 3, 8, 0x21, 3,
        0x20, 28, 0x29, 3, 72, 0x21, 11,
        0x20, 28, 0x29, 3, 0x80, 1, 0x21, 24,
        0x20, 24, 0x21, 25, 0x20, 1, 0x21, 19,
    ]);
    assert_eq!(body.0[end..], [
        0x20, 28, 0x20, 11, 0x37, 3, 72,
        0x20, 28, 0x20, 25, 0x37, 3, 0x80, 1,
        0x20, 0, 0x20, 31, 0x37, 3, 16,
        0x20, 1, 0x20, 19, 0x6b, 0x0b,
    ]);
}

#[test]
fn layout_groups_linear_arms_and_preserves_resume_ordinals() {
    use super::{Instruction, Labels, Plan, Target};
    use crate::{jit::region::Operation, exec::rules::Rule};
    let op = |pc, ins, taken, other| Operation {
        pc, rule: Rule::new(ins, 1), taken: Target::Inside(taken), fallthrough: Target::Inside(other),
    };
    // The observed queue alternates between the two arms, then joins.
    let plan = Plan {
        entry: 0, dependencies: vec![], handoffs: 0, fanout: Vec::new(), tree: false,
        operations: vec![
            op(0, Instruction::Branch(4, 7), 1, 2),
            op(8, Instruction::Nop, 3, 3),
            op(1, Instruction::Nop, 4, 4),
            op(9, Instruction::Jump(6), 5, 5),
            op(2, Instruction::Jump(13), 5, 5),
            op(16, Instruction::Jump(-17), 0, 0),
        ],
    };
    let layout = Labels::new(&plan, false, None, false);
    // Reverse postorder keeps both arms ahead of their shared join.
    assert_eq!(layout.order, [0, 1, 3, 2, 4, 5]);
    assert_eq!(layout.starts, [0, 1, 3, 5, 6]);
    assert_eq!(layout.rank, [0, 1, 2, 1, 2, 3]);
    assert_eq!(layout.table_len, 0);
    let mut heads = Vec::new();
    let shared = Labels::new(&plan, false, Some(&mut heads), false);
    assert_eq!(shared.order, layout.order);
    assert_eq!(shared.starts, layout.starts);
    assert_eq!(heads.iter().map(|h| h.ordinal).collect::<Vec<_>>(), [0, 1, 2, 5]);
    assert_eq!(heads.iter().map(|h| h.offset).collect::<Vec<_>>(), [0, 1, 3, 5]);
    assert_eq!(shared.stride, 6);
    assert_eq!(shared.reserve, 4); // branch + one arm + the join
    assert_eq!(layout.reserve, 0);
    assert_eq!(shared.selectors, [0, 1, 2, u32::MAX, u32::MAX, 3]);
    let cursor = Labels::new(&plan, true, None, false);
    for (id, &rank) in cursor.rank.iter().enumerate() {
        assert_eq!(cursor.order[rank as usize], id);
        assert_eq!(cursor.selectors[id], id as u32);
    }
}

#[test]
fn a_single_return_prepays_complete_laps() {
    use super::{Instruction, Labels, Plan, Target};
    use crate::{jit::region::Operation, exec::rules::Rule};
    let operations = [Instruction::Nop, Instruction::Jump(-2)].into_iter().enumerate()
        .map(|(i, ins)| Operation {
            pc: i as u64, rule: Rule::new(ins, 1),
            taken: Target::Inside(1 - i as u32), fallthrough: Target::Inside(0),
        }).collect();
    let plan = Plan { entry: 0, operations, dependencies: vec![], handoffs: 0, fanout: Vec::new(), tree: false };
    let layout = Labels::new(&plan, false, Some(&mut vec![]), false);
    assert_eq!(layout.starts, [0, 2]);
    assert_eq!((layout.reserve, layout.stride), (2, 2));
    assert_eq!(layout.longest, [2]);
    assert_eq!(Labels::new(&plan, false, Some(&mut vec![]), true).reserve, 0);
}

#[test]
fn nothing_known_before_a_call_holds_behind_it() {
    use super::{shared::Shared, stack_address, Exit, ExitKind, Instruction, Labels, Operand, Plan, Target, Width};
    use crate::{jit::region::Operation, exec::rules::Rule};
    // A lap calls out of the region and then writes two words of its frame.
    let write = |at| Instruction::Mov(Width::Byte, Operand::Memory(stack_address(at)), Operand::Immediate(0));
    let outside = Target::Outside(Exit { pc: 90, kind: ExitKind::Cold });
    let op = |pc, ins, taken, other| Operation { pc, rule: Rule::new(ins, 1), taken, fallthrough: other };
    let plan = Plan {
        entry: 0, dependencies: vec![], handoffs: 0, fanout: Vec::new(), tree: true,
        operations: vec![
            op(0, Instruction::Call(89), outside, Target::Inside(1)),
            op(1, write(28), Target::Inside(2), outside),
            op(2, write(20), Target::Inside(3), outside),
            op(3, Instruction::Jump(-4), Target::Inside(0), outside),
        ],
    };
    let layout = Labels::new(&plan, false, Some(&mut vec![]), false);
    assert!(!layout.enters[1], "the region goes on in place, without a dispatch");
    let shared = Shared::analyze(&plan, &layout, |_| false);
    assert!(shared.sites[0].is_none(), "the return address is checked on its own");
    let (first, second) = (shared.sites[1].unwrap(), shared.sites[2].unwrap());
    assert_eq!((first.range, first.offset), (Some(9), 8));
    assert_eq!((second.range, second.offset, second.slot), (None, 0, first.slot));
}

#[test]
fn a_long_fallthrough_only_encodes_one_budget_test() {
    use super::{Exit, ExitKind, Instruction, Labels, Plan, Target};
    use crate::{jit::region::{Operation, OBSERVED_LIMIT}, exec::rules::Rule};
    // NOPs contribute no body bytes. Only the LEBs for the length and
    // exit locations may grow, even when the short grant ends anywhere.
    let bytes = |n: usize| {
        let exit = Target::Outside(Exit { pc: n as u64, kind: ExitKind::Cold });
        let operations = (0..n).map(|i| Operation {
            pc: i as u64,
            rule: Rule::new(Instruction::Nop, 1),
            taken: if i + 1 == n { exit } else { Target::Inside(i as u32 + 1) },
            fallthrough: exit,
        }).collect();
        let plan = Plan { entry: 0, operations, dependencies: vec![], handoffs: 0, fanout: Vec::new(), tree: false };
        assert_eq!(Labels::new(&plan, false, None, false).starts, [0, n]);
        plan.compile_for(false, false, true, Some(&mut vec![])).unwrap().len()
    };
    let small = bytes(2);
    for n in [4, 16, 63, 64, 128, 256, OBSERVED_LIMIT] {
        assert!(bytes(n) <= small + 8, "budget code grew with block length {n}");
    }
}

#[test]
fn demand_crosses_only_unobserved_writes() {
    use super::{ARITHMETIC, CF, OF, ZF, Alu, Instruction, Operand, Register, Width, flags_before};
    let r = Register { index: 1, high: false };
    let dst = Operand::Register(r);
    let alu = |op| Instruction::Alu(op, Width::Qword, dst, Operand::Immediate(1));
    assert_eq!(flags_before(alu(Alu::Inc), ARITHMETIC), CF);
    assert_eq!(flags_before(alu(Alu::Not), ZF), ZF);
    assert_eq!(flags_before(alu(Alu::Sbb), ZF), CF);
    assert_eq!(flags_before(Instruction::Set(4, dst), OF), OF | ZF);
    assert_eq!(flags_before(Instruction::Multiply(Width::Qword, r, dst, dst), ZF | CF | OF), ZF);
    assert_eq!(flags_before(Instruction::Pop(Width::Qword, dst), 0), ARITHMETIC);
}

#[test]
fn result_only_alu_and_lane_moves_skip_unused_temporaries() {
    use super::{A, B, Alu, Instruction, Operand, Register, Target, Width, arithmetic, emit_value};
    use crate::{jit::region::Operation, exec::rules::Rule};
    let reg = |index| Operand::Register(Register { index, high: false });
    let emit = |instruction| {
        let mut b = Bytes::default();
        let op = Operation {
            pc: 0, rule: Rule::new(instruction, 1),
            taken: Target::Inside(0), fallthrough: Target::Inside(0),
        };
        emit_value(&mut b, &op, 0, 0);
        b.0
    };
    // A single dword mask. A dead flag result stays on the operand stack.
    assert_eq!(emit(Instruction::Mov(Width::Dword, reg(0), reg(1))),
        [0x20, 3, 0xa7, 0xad, 0x21, 2]);
    assert_eq!(emit(Instruction::Alu(Alu::Add, Width::Qword, reg(0), reg(1))),
        [0x20, 2, 0x20, 3, 0x7c, 0x21, 2]);
    // Delayed publication also uses live=0. A comparison still needs
    // both original inputs, whereas a logical test only needs its result.
    for (op, needs_inputs) in [(Alu::Compare, true), (Alu::Test, false)] {
        let mut b = Bytes::default();
        arithmetic(&mut b, op, Width::Qword, reg(0), reg(1), 0);
        for slot in [A, B] {
            assert_eq!(b.0.windows(2).any(|w| w == [0x22, slot as u8]), needs_inputs);
        }
    }
}

#[test]
fn a_backward_edge_stays_in_its_loop_unless_something_else_enters_it() {
    use crate::jit::emit::Loops;
    let find = |edges: &[(usize, usize)], entered: &[usize]| {
        let mut enters = vec![false; 6];
        for &k in entered { enters[k] = true; }
        Loops::find(edges, enters).ends
    };
    // 1..=4 around 2..=3, and the last block alone.
    let nest = [(0, 1), (1, 2), (2, 3), (3, 2), (3, 4), (4, 1), (4, 5), (5, 5)];
    assert_eq!(find(&nest, &[0, 1]), [0, 5, 4, 0, 0, 6]);
    // An entry into the outer loop leaves the inner one alone.
    assert_eq!(find(&nest, &[0, 4]), [0, 0, 4, 0, 0, 6]);
    // One into the inner loop makes its head an entry within the outer.
    assert_eq!(find(&nest, &[0, 3]), [0, 0, 0, 0, 0, 6]);
    // A branch from before a loop into its middle is such an entry.
    assert_eq!(find(&[(0, 3), (1, 2), (2, 3), (3, 1)], &[0]), [0, 0, 0, 0, 0, 0]);
    // Two loops that overlap nest: the outer one takes the end of both.
    assert_eq!(find(&[(1, 2), (2, 3), (3, 1), (3, 4), (4, 2)], &[0]), [0, 5, 5, 0, 0, 0]);
}
