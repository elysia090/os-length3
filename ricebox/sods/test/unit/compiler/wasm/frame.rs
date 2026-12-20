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
    frame::emit(&mut header, &mut body);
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
    frame::emit(&mut header, &mut body);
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
    use crate::{region::Operation, rule::Rule};
    let op = |pc, ins, taken, other| Operation {
        pc, rule: Rule::new(ins, 1), taken: Target::Inside(taken), fallthrough: Target::Inside(other),
    };
    // The observed queue alternates between the two arms, then joins.
    let plan = Plan {
        entry: 0, dependencies: vec![], handoffs: 0,
        operations: vec![
            op(0, Instruction::Branch(4, 7), 1, 2),
            op(8, Instruction::Nop, 3, 3),
            op(1, Instruction::Nop, 4, 4),
            op(9, Instruction::Jump(6), 5, 5),
            op(2, Instruction::Jump(13), 5, 5),
            op(16, Instruction::Jump(-17), 0, 0),
        ],
    };
    let layout = Labels::new(&plan, false, None);
    assert_eq!(layout.order, [0, 2, 4, 1, 3, 5]);
    assert_eq!(layout.starts, [0, 1, 3, 5, 6]);
    assert_eq!(layout.rank, [0, 2, 1, 2, 1, 3]);
    assert_eq!(layout.table_len, 0);
    let mut heads = Vec::new();
    let shared = Labels::new(&plan, false, Some(&mut heads));
    assert_eq!(shared.order, layout.order);
    assert_eq!(shared.starts, layout.starts);
    assert_eq!(heads, [0, 1, 2, 5]);
    assert_eq!(shared.selectors, [0, 1, 2, u32::MAX, u32::MAX, 3]);
    let cursor = Labels::new(&plan, true, None);
    for (id, &rank) in cursor.rank.iter().enumerate() {
        assert_eq!(cursor.order[rank as usize], id);
        assert_eq!(cursor.selectors[id], id as u32);
    }
}

#[test]
fn a_long_fallthrough_only_encodes_one_budget_test() {
    use super::{Exit, ExitKind, Instruction, Labels, Plan, Target};
    use crate::{region::{Operation, OBSERVED_LIMIT}, rule::Rule};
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
        let plan = Plan { entry: 0, operations, dependencies: vec![], handoffs: 0 };
        assert_eq!(Labels::new(&plan, false, None).starts, [0, n]);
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
