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
