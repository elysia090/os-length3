use super::*;
use crate::{
    mem::index::ByteSource,
    jit::region::{Exit, ExitKind, Operation, Target},
    exec::rules::Rule,
    arch::x86::decode::Instruction,
};
#[test]
fn content_recipes_replace_without_leaks_and_survive_successful_lookups() {
    let record = |entry, length| crate::cache::preparation_records::PlanRecord {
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
            crate::cache::preparation_records::RuleRecord {
                bytes: crate::cache::preparation_records::RuleBytes::from_slice(if length == 1 {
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
    let (artifact, selected) = code.learned_plan(0).unwrap();
    assert_eq!(artifact, 2);
    assert_eq!(selected.operations[0].1.bytes.as_slice(), [0x66, 0x90]);
    assert_eq!((code.learned.len(), code.retained_preparations), (2, 2));
    assert_eq!(code.learned_plan(0).unwrap().0, 2);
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
        handoffs: 0, fanout: Vec::new(), tree: false,
    };
    let mut code = Code::new(0, 4096);
    assert!(!code.has_entries());
    assert!(code.prepare(plan.clone()));
    let token = code.request();
    assert!(!code.bind(token + 1, 1, &mut index, &Memory::default(), false));
    assert_eq!(code.request(), token);
    assert!(!code.has_entries());
    assert!(code.bind(token, 1, &mut index, &Memory::default(), false));
    assert!(code.has_entries());
    assert!(!code.bind(token, 1, &mut index, &Memory::default(), false));

    // Cycling unrelated placements cannot force a scan of this plan.
    for pc in 1..=1024 {
        let source = ByteSource { frame: 1, offset: pc as u16, mapping: 1 };
        let other = index.insert(pc, 0, &[source]).unwrap();
        index.invalidate(other);
        assert!(code.ready(0, &index, &Memory::default()));
    }
    assert_eq!(code.work.dependency_checks, 0);
    assert!(!code.take_revocation(0));

    // Replacing the same active entry cannot double-count it.
    assert!(code.prepare(plan.clone()));
    assert!(code.bind(code.request(), 2, &mut index, &Memory::default(), false));
    assert_eq!(code.live_entries, 1);
    assert_eq!(code.released(), Some(1));
    assert!(!code.take_revocation(0));

    assert!(code.prepare(plan));
    let token = code.request();
    index.invalidate(guard);
    assert!(!code.bind(token, 1, &mut index, &Memory::default(), false));
    assert_eq!(code.request(), 0);
    assert!(!code.ready(0, &index, &Memory::default()));
    assert!(!code.has_entries());
    assert_eq!(code.released(), Some(2));
    assert_eq!(code.work.dependency_checks, 1);
    assert!(!code.take_revocation(1));
    assert!(code.take_revocation(0));
    assert!(!code.ready(0, &index, &Memory::default()));
    assert!(!code.take_revocation(0));
    assert_eq!(code.live_entries, 0);
}

#[test]
fn closed_handoff_ticket_preserves_source_authority_until_install() {
    use crate::arch::x86::decode::{Alu, Operand, Register, Width};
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
        handoffs: 1, fanout: Vec::new(), tree: false,
    };
    let second = Plan {
        entry: 0x30,
        operations: vec![
            op(0x30, 2, Instruction::Alu(Alu::Dec, Width::Dword, reg(1), Operand::Immediate(1)), Target::Inside(1)),
            op(0x32, 2, Instruction::Branch(5, -20), outside(0x20, ExitKind::Handoff)),
        ],
        dependencies: vec![guard(&mut index, 0x30), guard(&mut index, 0x32)],
        handoffs: 1, fanout: Vec::new(), tree: false,
    };
    assert!(code.reuse(first.clone(), 1));
    assert!(code.bind(code.request(), 1, &mut index, &memory, false));
    assert!(!code.prepare_joined_lap(0x20, None, &index, &memory, None, None));
    assert!(code.reuse(second.clone(), 2));
    assert!(code.bind(code.request(), 2, &mut index, &memory, false));

    let source = code.root(0x30).unwrap();
    let edge = code.completed_return(source, code.entries[source as usize].generation, 0x32, 0x20).unwrap();
    assert_eq!(edge.backedge, 0x32);
    assert!(code.revalidate_return(edge, &index, &memory));
    let unrelated = guard(&mut index, 0x180);
    index.invalidate(unrelated);
    assert!(code.revalidate_return(edge, &index, &memory));
    // A newly bound target at the same PC is not the captured continuation.
    assert!(code.reuse(first.clone(), 1));
    assert!(code.bind(code.request(), 5, &mut index, &memory, false));
    assert!(!code.revalidate_return(edge, &index, &memory));
    let edge = code.completed_return(source, edge.generation, 0x32, 0x20).unwrap();
    assert!(code.revalidate_return(edge, &index, &memory));

    let mut cpu = Cpu::default();
    cpu.registers[1] = 8;
    assert!(!code.prepare_joined_lap(0x20, None, &index, &memory, Some(&cpu), None));
    assert!(code.prepare_joined_lap(0x20, None, &index, &memory, None, None));
    let id = code.root(0x30).unwrap() as usize;
    code.entries[id].generation += 1;
    assert!(!code.revalidate_return(edge, &index, &memory));
    assert!(!code.bind(code.request(), 3, &mut index, &memory, false));
    assert_eq!(code.plan(0x20).unwrap().operations.len(), 2);
    assert!(code.prepare_joined_lap(0x20, None, &index, &memory, None, None));
    assert!(code.bind(code.request(), 4, &mut index, &memory, false));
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
        handoffs: 0, fanout: Vec::new(), tree: false,
    };
    assert!(!crosses_protected_start(&plan, None));
    assert!(crosses_protected_start(&plan, Some(&|pc| pc == 0x20)));
    assert!(!crosses_protected_start(&plan, Some(&|pc| matches!(pc, 0x18 | 0x22))));
}

#[test]
fn parked_entries_revalidate_on_return_and_release_once_on_eviction() {
    let mut index = SpanIndex::new(8);
    let memory = Memory::default();
    let mut code = Box::new(Code::new(0, 4096));
    let other = 1u64 << 32;
    let install = |code: &mut Code, index: &mut SpanIndex, slot| {
        let guard = index.insert(0, 0, &[ByteSource { frame: 0, mapping: 0, offset: 0 }]).unwrap();
        let exit = Target::Outside(Exit { pc: 1, kind: ExitKind::Cold });
        assert!(code.prepare(Plan {
            entry: 0, handoffs: 0, fanout: Vec::new(), tree: false, dependencies: vec![guard],
            operations: vec![Operation {
                pc: 0, rule: Rule::new(Instruction::Nop, 1), taken: exit, fallthrough: exit,
            }],
        }));
        assert!(code.bind(code.request(), slot, index, &memory, false));
        guard
    };
    let guard = install(&mut code, &mut index, 7);
    let first = code.switch(other, None);
    assert!(!code.ready(other, &index, &memory));
    assert_eq!(code.released(), None);
    let second = code.switch(0, Some(first));
    assert!(code.ready(0, &index, &memory));
    assert_eq!((code.work.bindings, code.work.dependency_checks), (1, 0));
    let first = code.switch(other, Some(second));
    index.invalidate(guard);
    let second = code.switch(0, Some(first));
    assert!(!code.ready(0, &index, &memory));
    assert_eq!(code.released(), Some(7));
    assert_eq!(code.work.dependency_checks, 1);
    install(&mut code, &mut index, 9);
    let first = code.switch(other, Some(second));
    code.retire(first);
    assert_eq!(code.released(), Some(9));
    assert_eq!(code.released(), None);
    assert_eq!(code.work.bindings, 2);
}

#[test]
fn publication_and_renewal_probe_each_uniform_page_once_and_preserve_device_order() {
    use crate::mem::{ExternalMemory, Fault};
    use std::{cell::{Cell, RefCell}, rc::Rc};
    #[derive(Default)]
    struct State {
        epoch: Cell<u64>,
        refused: Cell<Option<u64>>,
        probes: RefCell<Vec<u64>>,
    }
    struct Owner(Rc<State>, bool);
    impl ExternalMemory for Owner {
        fn epoch(&self) -> u64 { self.0.epoch.get() }
        fn uniform_fetch_page(&self) -> bool { self.1 }
        fn authorized(&self, a: u64, _: ByteSource) -> bool {
            self.0.probes.borrow_mut().push(a);
            self.0.refused.get() != Some(a)
        }
        fn fetch(&self, _: u64) -> Result<(u8, ByteSource), Fault> { panic!("probe committed a fetch") }
        fn read(&self, _: u64, _: &mut [u8]) -> Result<(), Fault> { unreachable!() }
        fn write(&self, _: u64, _: &[u8]) -> Result<(), Fault> { unreachable!() }
        fn permits(&self, _: u64, _: usize, _: u8) -> bool { unreachable!() }
    }
    for uniform in [false, true] {
        let state = Rc::new(State::default());
        let memory = Memory::external(Box::new(Owner(state.clone(), uniform)));
        let mut index = SpanIndex::with_watches(128, false);
        let mut plan = Plan { entry: 0, operations: vec![], dependencies: vec![], handoffs: 0, fanout: Vec::new(), tree: false };
        for i in 0..128u32 {
            let pc = 2 * u64::from(i);
            let src = |a: u64| ByteSource { frame: 3, offset: a as u16, mapping: 19 };
            plan.dependencies.push(index.insert(pc, 0, &[src(pc), src(pc + 1)]).unwrap());
            let next = if i == 127 {
                Target::Outside(Exit { pc: pc + 2, kind: ExitKind::Cold })
            } else {
                Target::Inside(i + 1)
            };
            plan.operations.push(Operation {
                pc, rule: Rule::new(Instruction::Nop, 2), taken: next, fallthrough: next,
            });
        }
        let mut code = Code::new(0, 4096);
        assert!(code.prepare(plan.clone()));
        assert!(code.bind(code.request(), 1, &mut index, &memory, false));
        let expected: Vec<_> = if uniform { vec![0] } else { (0..256).collect() };
        assert_eq!(state.probes.take(), expected);
        assert!(code.ready(0, &index, &memory));
        assert!(state.probes.take().is_empty());
        state.epoch.set(1);
        assert!(code.ready(0, &index, &memory));
        assert_eq!(state.probes.take(), expected);
        assert_eq!(code.work.dependency_checks, if uniform { 1 } else { 128 });
        // The host can return from compilation after a permission change.
        // Keep the preflight cover, including its original callback order.
        assert!(code.prepare_observed(plan, &index, &memory));
        assert_eq!(state.probes.take(), expected);
        state.epoch.set(2);
        let last = if uniform { 0 } else { 73 };
        state.refused.set(Some(last));
        assert!(!code.bind(code.request(), 2, &mut index, &memory, false));
        assert_eq!(state.probes.take(), (0..=last).collect::<Vec<_>>());
        assert!(!code.ready(0, &index, &memory));
        assert_eq!(state.probes.take(), (0..=last).collect::<Vec<_>>());
        assert_eq!(code.released(), Some(1));
        assert_eq!(code.released(), None);
    }
}

#[test]
fn many_incoming_branches_share_one_bound_suffix_and_one_revocation() {
    // Every branch address is a possible entry. A fallthrough continues
    // to the next branch and the taken arm joins the one return.
    for count in [2u32, 16, 128, 511] {
        let mut index = SpanIndex::new(1024);
        let memory = Memory::default();
        let mut code = Code::new(0, 4096);
        let exit = Target::Outside(Exit { pc: 0, kind: ExitKind::Cold });
        let ops: Vec<_> = (0..=count).map(|i| {
            let pc = u64::from(i * 6);
            if i == count {
                Operation { pc, rule: Rule::new(Instruction::Return(0), 1), taken: exit, fallthrough: exit }
            } else {
                let displacement = i64::from(6 * (count - i - 1));
                Operation {
                    pc,
                    rule: Rule::new(Instruction::Branch(4, displacement), 6),
                    taken: Target::Inside(count),
                    fallthrough: Target::Inside(i + 1),
                }
            }
        }).collect();
        let deps: Vec<_> = ops.iter().map(|op| {
            let source = ByteSource { frame: 0, offset: op.pc as u16, mapping: 0 };
            index.insert(op.pc, 0, &[source]).unwrap()
        }).collect();
        let last = *deps.last().unwrap();
        let plan = Plan { entry: 0, operations: ops, dependencies: deps, handoffs: 0, fanout: Vec::new(), tree: false };
        assert!(code.prepare_observed(plan, &index, &memory));
        assert!(code.bind(code.request(), 7, &mut index, &memory, false));
        for i in (0..=count).rev() {
            let pc = u64::from(i * 6);
            // Each block contains exactly one instruction in layout
            // order. Both the offset and the selector must survive caching.
            let start = u64::from(i) << 16 | u64::from(i);
            assert_eq!(code.target(pc), Some((0, start)));
            assert_eq!(code.resolve(pc), code.target(pc));
            assert_eq!(code.resolve(pc), code.target(pc));
            assert!(code.ready(pc, &index, &memory));
            assert!(code.covers(pc, 0, pc));
            assert!(!code.ready(pc + 1, &index, &memory));
        }
        assert_eq!(code.work.emitted, u64::from(count + 1));
        assert_eq!((code.live_entries, code.work.builds), (1, 1));
        index.invalidate(last);
        assert!(!code.ready(2, &index, &memory));
        assert!(!code.ready(0, &index, &memory));
        assert_eq!(code.released(), Some(7));
        assert_eq!(code.released(), None);
        assert_eq!(code.live_entries, 0);
    }
}

#[test]
fn a_reused_selector_cannot_enter_a_different_block_after_rebinding() {
    let mut index = SpanIndex::new(16);
    let memory = Memory::default();
    let mut code = Code::new(0, 4096);
    let root = index.insert(0, 0, &[ByteSource { frame: 0, offset: 0, mapping: 0 }]).unwrap();
    for (function, target) in [(1, 12u16), (2, 24u16)] {
        let tail = index.insert(u64::from(target), 0, &[
            ByteSource { frame: 0, offset: target, mapping: 0 },
        ]).unwrap();
        let outside = Target::Outside(Exit { pc: 6, kind: ExitKind::Cold });
        let plan = Plan {
            entry: 0,
            operations: vec![
                Operation {
                    pc: 0,
                    rule: Rule::new(Instruction::Branch(4, i64::from(target) - 6), 6),
                    taken: Target::Inside(1),
                    fallthrough: outside,
                },
                Operation {
                    pc: u64::from(target),
                    rule: Rule::new(Instruction::Return(0), 1),
                    taken: outside,
                    fallthrough: outside,
                },
            ],
            dependencies: vec![root, tail],
            handoffs: 0, fanout: Vec::new(), tree: false,
        };
        assert!(code.prepare_observed(plan, &index, &memory));
        assert!(code.bind(code.request(), function, &mut index, &memory, false));
        let start = (1 << 16) | 1; // displacement one, selector one
        assert_eq!(code.target(u64::from(target)), Some((0, start)));
        assert_eq!(code.resolve(u64::from(target)), Some((0, start)));
        if function == 1 {
            assert_eq!(code.resolve(24), None);
            assert_eq!(code.resolve(24), None);
        }
    }
    assert_eq!(code.released(), Some(1));
    assert_eq!(code.resolve(12), None);
    assert!(!code.ready(12, &index, &memory));
    assert!(!code.covers(12, 0, 12));
    assert!(code.ready(24, &index, &memory));
    assert_eq!(code.live_entries, 1);
}

#[test]
fn all_trees_but_the_last_cost_no_more_than_the_guest_ran() {
    use super::returns::{FUSED, History};
    for (grant, sizes) in [(1, [1, 2, 3]), (5_000_000, [512, 7, 128]), (90_000, [40, 512, 1])] {
        let (mut history, mut ran, mut spent, mut built) = (History::default(), 0, 0, 0);
        assert!(history.affords()); // the first one is free
        while built < 6 {
            if history.affords() {
                assert!(spent <= ran);
                let size = sizes[built % 3];
                history.built(size);
                spent += size as u64 * FUSED;
                built += 1;
            }
            history.charge(0, grant);
            ran += u64::from(grant);
        }
    }
}
