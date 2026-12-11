use super::*;
use crate::region::{Exit, ExitKind};
use crate::rule::Rule;
use crate::x86::Address;

fn reg() -> Operand { Operand::Register(Register { index: 0, high: false }) }
fn alu(op: Alu) -> Instruction {
    Instruction::Alu(op, Width::Dword, reg(), Operand::Immediate(1))
}
fn memory() -> Operand {
    Operand::Memory(Address { base: Some(1), index: None, scale: 0,
        displacement: 0, rip: false, fs: false, narrow: false })
}
fn plan(cc: u8) -> Plan {
    let insns = [Instruction::Nop, alu(Alu::Test), Instruction::Branch(cc, 0),
                 alu(Alu::Add), alu(Alu::Sub)];
    let mut p = Plan { entry: 0, dependencies: vec![], handoffs: 0,
        operations: insns.into_iter().enumerate().map(|(i, insn)| {
            let t = Target::Inside((i + 1) as u32);
            Operation { pc: i as u64, rule: Rule::new(insn, 1), taken: t, fallthrough: t }
        }).collect() };
    p.operations[2].fallthrough = Target::Inside(4);
    p
}

#[test]
fn every_condition_retains_its_exact_lanes() {
    let wanted = [OF, CF, ZF, CF | ZF, SF, PF, SF | OF, SF | OF | ZF];
    for producer in [Alu::Compare, Alu::Test] {
        for cc in 0..16 {
            let mut p = plan(cc);
            p.operations[1].rule.instruction = alu(producer);
            assert_eq!(fast_compare_lanes(&p, &p.operations[1]), Some(wanted[(cc / 2) as usize]));
        }
    }
}

#[test]
fn either_guard_exit_header_or_partial_writer_prevents_the_cut() {
    let mut p = plan(4);
    let outside = Target::Outside(Exit { pc: 123, kind: ExitKind::Cold });
    for edge in [outside, Target::Inside(0), Target::Inside(u32::MAX)] {
        for loc in [0, 1, 2] {
            let mut q = plan(4);
            match loc {
                0 => q.operations[1].taken = edge,
                1 => q.operations[2].taken = edge,
                _ => q.operations[2].fallthrough = edge,
            }
            assert_eq!(fast_compare_lanes(&q, &q.operations[1]), None);
        }
    }
    for kind in [Instruction::Mov(Width::Qword, reg(), memory()), alu(Alu::Adc),
        alu(Alu::Sbb), alu(Alu::Inc), alu(Alu::Dec), alu(Alu::And),
        Instruction::Alu(Alu::Add, Width::Qword, reg(), memory()), Instruction::Nop] {
        for arm in [3, 4] {
            let mut q = plan(4);
            q.operations[arm].rule.instruction = kind;
            assert_eq!(fast_compare_lanes(&q, &q.operations[1]), None);
        }
    }
    p.operations[1].rule.instruction = Instruction::Alu(Alu::Compare, Width::Qword, reg(), memory());
    assert_eq!(fast_compare_lanes(&p, &p.operations[1]), None);
}
