use super::*;
use crate::{
    cache::ByteSource,
    region::{Exit, ExitKind, Operation, Target},
    rule::Rule,
    x86::Instruction,
};
#[test]
fn content_recipes_replace_without_leaks_and_survive_successful_lookups() {
    let record = |entry, length| crate::learning::PlanRecord {
        entry,
        operations: vec![(
            Operation {
                pc: entry,
                rule: Rule::new(Instruction::Nop, length),
                taken: Target::Outside(Exit {
                    pc: entry + u64::from(length),
                    kind: ExitKind::Cold,
                }),
                fallthrough: Target::Outside(Exit {
                    pc: entry + u64::from(length),
                    kind: ExitKind::Cold,
                }),
            },
            crate::learning::RuleRecord {
                bytes: crate::learning::RuleBytes::from_slice(if length == 1 {
                    &[0x90]
                } else {
                    &[0x66, 0x90]
                }),
                rule: Rule::new(Instruction::Nop, length),
            },
        )],
        handoffs: 0,
    };
    let mut code = Code::new(0, 4096);
    assert!(code.learn(1, record(0, 1)));
    assert!(code.learn(1, record(0, 1)));
    assert_eq!((code.learned.len(), code.retained_preparations), (1, 1));
    assert!(code.learn(2, record(0, 2)));
    assert!(code.learn(3, record(16, 1)));
    let (artifact, selected) = code.learned(0).unwrap();
    assert_eq!(artifact, 2);
    assert_eq!(selected.operations[0].1.bytes.as_slice(), [0x66, 0x90]);
    assert_eq!((code.learned.len(), code.retained_preparations), (2, 2));
    assert_eq!(code.learned(0).unwrap().0, 2);
    assert_eq!(code.forget_learned(0).unwrap().0, 2);
    assert_eq!((code.learned.len(), code.retained_preparations), (2, 1));
    // Reuse an explicitly rejected entry while another candidate remains live.
    assert!(code.learn(4, record(0, 1)));
    assert_eq!((code.learned.len(), code.retained_preparations), (2, 2));
    assert_eq!(code.forget_learned(0).unwrap().0, 4);
    assert_eq!(code.forget_learned(16).unwrap().0, 3);
    assert!(code.learned.is_empty());
    assert!(code.learned_addresses.is_none());
    assert_eq!(code.retained_preparations, 0);
    assert!(code.forget_learned(0).is_none());
}
#[test]
fn one_shot_publication_is_bound_to_the_captured_authorization() {
    let mut index = SpanIndex::new(4);
    let guard = index
        .insert(
            0,
            0,
            &[ByteSource {
                frame: 0,
                offset: 0,
                mapping: 0,
            }],
        )
        .unwrap();
    let plan = Plan {
        entry: 0,
        operations: vec![Operation {
            pc: 0,
            rule: Rule::new(Instruction::Nop, 1),
            taken: Target::Outside(Exit {
                pc: 1,
                kind: ExitKind::Cold,
            }),
            fallthrough: Target::Outside(Exit {
                pc: 1,
                kind: ExitKind::Cold,
            }),
        }],
        dependencies: vec![guard],
        handoffs: 0,
    };
    let mut code = Code::new(0, 4096);
    assert!(!code.has_entries());
    assert!(code.prepare(plan.clone()));
    let token = code.request();
    assert!(!code.bind(token + 1, 1, &index, &Memory::default()));
    assert_eq!(code.request(), token);
    assert!(!code.has_entries());
    assert!(code.bind(token, 1, &index, &Memory::default()));
    assert!(code.has_entries());
    assert!(!code.bind(token, 1, &index, &Memory::default()));

    // Replacing the same active entry cannot double-count it.
    assert!(code.prepare(plan.clone()));
    assert!(code.bind(code.request(), 2, &index, &Memory::default()));
    assert_eq!(code.live_entries, 1);
    assert_eq!(code.released(), Some(1));

    assert!(code.prepare(plan));
    let token = code.request();
    index.invalidate(guard);
    assert!(!code.bind(token, 1, &index, &Memory::default()));
    assert_eq!(code.request(), 0);
    assert!(!code.ready(0, &index, &Memory::default()));
    assert!(!code.has_entries());
    assert_eq!(code.released(), Some(2));
    assert!(!code.ready(0, &index, &Memory::default()));
    assert_eq!(code.live_entries, 0);
}

#[test]
fn closed_handoff_ticket_preserves_source_authority_until_install() {
    use crate::x86::{Alu, Operand, Register, Width};
    let mut index = SpanIndex::new(32);
    let guard = |index: &mut SpanIndex, pc| {
        index.insert(pc, 0, &[ByteSource { frame: 0, mapping: 0, offset: pc as u16 }]).unwrap()
    };
    let outside = |pc, kind| Target::Outside(Exit { pc, kind });
    let op = |pc, length, ins, taken| Operation {
        pc,
        rule: Rule::new(ins, length),
        taken,
        fallthrough: outside(pc + u64::from(length), ExitKind::Cold),
    };
    let reg = |index| Operand::Register(Register { index, high: false });
    let mut code = Code::new(0, 4096);
    let memory = Memory::default();
    let first = Plan {
        entry: 0x20,
        operations: vec![
            op(0x20, 3, Instruction::Alu(Alu::Add, Width::Qword, reg(0), reg(3)), Target::Inside(1)),
            op(0x23, 2, Instruction::Jump(11), outside(0x30, ExitKind::Handoff)),
        ],
        dependencies: vec![guard(&mut index, 0x20), guard(&mut index, 0x23)],
        handoffs: 1,
    };
    let second = Plan {
        entry: 0x30,
        operations: vec![
            op(0x30, 2, Instruction::Alu(Alu::Dec, Width::Dword, reg(1), Operand::Immediate(1)), Target::Inside(1)),
            op(0x32, 2, Instruction::Branch(5, -20), outside(0x20, ExitKind::Handoff)),
        ],
        dependencies: vec![guard(&mut index, 0x30), guard(&mut index, 0x32)],
        handoffs: 1,
    };
    assert!(code.reuse(first.clone(), 1));
    assert!(code.bind(code.request(), 1, &index, &memory));
    assert!(!code.prepare_joined_lap(0x20, None, &index, &memory, None, None));
    assert!(code.reuse(second.clone(), 2));
    assert!(code.bind(code.request(), 2, &index, &memory));

    let source = code.addresses.get(0x30).unwrap();
    let edge = code.completed_return(source, code.entries[source as usize].generation, 0x32, 0x20).unwrap();
    assert_eq!(edge.backedge, 0x32);
    assert!(code.revalidate_return(edge, &index, &memory));
    let unrelated = guard(&mut index, 0x180);
    index.invalidate(unrelated);
    assert!(code.revalidate_return(edge, &index, &memory));
    // A newly bound target at the same PC is not the captured continuation.
    assert!(code.reuse(first.clone(), 1));
    assert!(code.bind(code.request(), 5, &index, &memory));
    assert!(!code.revalidate_return(edge, &index, &memory));
    let edge = code.completed_return(source, edge.generation, 0x32, 0x20).unwrap();
    assert!(code.revalidate_return(edge, &index, &memory));

    let mut cpu = Cpu::default();
    cpu.registers[1] = 8;
    assert!(!code.prepare_joined_lap(0x20, None, &index, &memory, Some(&cpu), None));
    assert!(code.prepare_joined_lap(0x20, None, &index, &memory, None, None));
    let id = code.addresses.get(0x30).unwrap() as usize;
    code.entries[id].generation += 1;
    assert!(!code.revalidate_return(edge, &index, &memory));
    assert!(!code.bind(code.request(), 3, &index, &memory));
    assert_eq!(code.plan(0x20).unwrap().operations.len(), 2);
    assert!(code.prepare_joined_lap(0x20, None, &index, &memory, None, None));
    assert!(code.bind(code.request(), 4, &index, &memory));
    assert_eq!(code.plan(0x20).unwrap().operations.len(), 4);
    assert_eq!(code.plan(0x30).unwrap().operations.len(), 2);
    let edge = code.completed_return(source, code.entries[id].generation, 0x32, 0x20).unwrap();
    index.invalidate(second.dependencies[0]);
    assert!(!code.revalidate_return(edge, &index, &memory));
    assert!(!code.ready(0x20, &index, &memory));
    assert!(!code.ready(0x30, &index, &memory));
}

#[test]
fn a_compiled_footprint_checks_nonmonotone_member_starts_not_external_targets() {
    let outside = Target::Outside(Exit { pc: 0x18, kind: ExitKind::Cold });
    let plan = Plan {
        entry: 0x40,
        operations: vec![
            Operation { pc: 0x40, rule: Rule::new(Instruction::Jump(-34), 2),
                taken: Target::Inside(1), fallthrough: outside },
            Operation { pc: 0x20, rule: Rule::new(Instruction::Nop, 1),
                taken: Target::Inside(2), fallthrough: Target::Inside(2) },
            Operation { pc: 0x21, rule: Rule::new(Instruction::Jump(-11), 2),
                taken: outside, fallthrough: outside },
        ],
        dependencies: Vec::new(),
        handoffs: 0,
    };
    assert!(!crosses_protected_start(&plan, None));
    assert!(crosses_protected_start(&plan, Some(&|pc| pc == 0x20)));
    assert!(!crosses_protected_start(&plan, Some(&|pc| matches!(pc, 0x18 | 0x22))));
}
