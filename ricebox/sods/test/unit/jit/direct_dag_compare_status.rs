use super::*;
use crate::jit::region::{Exit, ExitKind};
use crate::exec::rules::Rule;
use crate::arch::x86::decode::Address;

fn reg() -> Operand {
    Operand::Register(Register { index: 0, high: false })
}
fn alu(op: Alu) -> Instruction {
    Instruction::Alu(op, Width::Dword, reg(), Operand::Immediate(1))
}
fn memory() -> Operand {
    Operand::Memory(Address {
        base: Some(1), index: None, scale: 0, displacement: 0,
        rip: false, segment: crate::arch::x86::decode::Segment::Flat, narrow: false,
    })
}
fn outside() -> Target {
    Target::Outside(Exit { pc: 123, kind: ExitKind::Cold })
}
fn diamond(cc: u8) -> Plan {
    use Target::Inside;
    let instructions = [
        (alu(Alu::Test), Inside(1), Inside(1)),
        (Instruction::Branch(cc, 0), Inside(2), Inside(3)),
        (alu(Alu::Add), Inside(4), Inside(4)),
        (alu(Alu::Sub), Inside(4), Inside(4)),
        (alu(Alu::Dec), Inside(5), Inside(5)),
        (Instruction::Branch(5, 0), Inside(0), outside()),
    ];
    let operations = instructions.into_iter().enumerate().map(|(i, (insn, taken, fallthrough))| {
        Operation { pc: i as u64, rule: Rule::new(insn, 1), taken, fallthrough }
    }).collect();
    Plan { entry: 0, dependencies: vec![], handoffs: 0, fanout: Vec::new(), tree: false, operations }
}

#[test]
fn every_condition_retains_its_exact_lanes_and_both_arms_supply_carry() {
    let wanted = [OF, CF, ZF, CF | ZF, SF, PF, SF | OF, SF | OF | ZF];
    for producer in [Alu::Compare, Alu::Test] {
        for cc in 0..16 {
            let mut p = diamond(cc);
            p.operations[0].rule.instruction = alu(producer);
            let dag = Dag::recognize(&p).unwrap();
            let live = |i: usize| flags_after(&dag.incoming_flags, &p.operations[i]);
            assert_eq!(live(0), wanted[(cc / 2) as usize]);
            assert_eq!((live(2), live(3)), (CF, CF));
            assert_eq!(dag.continuation(&p.operations[5], ARITHMETIC & !CF), Some((0, false)));
        }
    }
}

#[test]
fn a_guard_or_exit_observes_flags_and_last_before_any_overwrite() {
    for arm in [2, 3] {
        for insn in [
            Instruction::Mov(Width::Qword, reg(), memory()),
            Instruction::Alu(Alu::Add, Width::Qword, reg(), memory()),
        ] {
            let mut p = diamond(4);
            p.operations[arm].rule.instruction = insn;
            let dag = Dag::recognize(&p).unwrap();
            assert_eq!(dag.incoming_flags[1], ARITHMETIC);
            assert!(needs_last(&p, &p.operations[1]));
        }
    }
    let mut p = diamond(4);
    p.operations[0].rule.instruction = Instruction::Mov(Width::Qword, reg(), memory());
    let dag = Dag::recognize(&p).unwrap();
    assert_eq!(dag.continuation(&p.operations[5], ARITHMETIC & !CF), None);
    assert!(needs_last(&p, &p.operations[5]));
}

#[test]
fn carry_consumers_partial_writes_and_reentry_are_not_kills() {
    for arm in [2, 3] {
        for op in [Alu::Adc, Alu::Sbb, Alu::Inc, Alu::Dec] {
            let mut p = diamond(4);
            p.operations[arm].rule.instruction = alu(op);
            let dag = Dag::recognize(&p).unwrap();
            assert_eq!(dag.incoming_flags[1], CF | ZF);
        }
    }
    for exit in [outside(), Target::Inside(0), Target::Inside(u32::MAX)] {
        let mut p = diamond(4);
        p.operations[1].taken = exit;
        assert!(Dag::recognize(&p).is_none(), "an arm became unreachable or invalid");
    }
}

#[test]
fn a_single_side_exit_cannot_hide_flags_from_its_continuation() {
    let mut p = diamond(4);
    p.operations[1].taken = outside();
    p.operations[3].taken = Target::Inside(2);
    for (op, target) in [(Alu::Add, Some((3, false))), (Alu::Adc, None)] {
        p.operations[3].rule.instruction = alu(op);
        let dag = Dag::recognize(&p).unwrap();
        assert_eq!(dag.incoming_flags[1], ARITHMETIC);
        assert_eq!(dag.continuation(&p.operations[1], ARITHMETIC), target);
    }
}

#[test]
fn only_an_independent_countdown_can_prepay_the_branching_body() {
    let mut plan = diamond(4);
    let counter = Register { index: 1, high: false };
    let batch = |p: &Plan| Dag::recognize(p).and_then(|dag| dag.countdown(p));
    for width in [Width::Dword, Width::Qword] {
        plan.operations[4].rule.instruction = Instruction::Alu(
            Alu::Dec, width, Operand::Register(counter), Operand::Immediate(1),
        );
        assert_eq!(batch(&plan), Some((counter, width)));
    }
    let mut changed = plan.clone();
    for insn in [
        Instruction::Mov(Width::Dword, reg(), memory()),
        Instruction::Mov(Width::Qword, Operand::Register(counter), reg()),
        Instruction::Alu(Alu::Add, Width::Dword, reg(), Operand::Register(counter)),
        Instruction::Alu(Alu::Adc, Width::Dword, reg(), Operand::Immediate(1)),
    ] {
        changed.operations[0].rule.instruction = insn;
        assert_eq!(batch(&changed), None);
    }
    for target in [Target::Inside(0), Target::Inside(5), outside()] {
        changed.operations[0] = plan.operations[0];
        changed.operations[2].taken = target;
        assert_eq!(batch(&changed), None, "an arm bypassed DEC");
    }
}
