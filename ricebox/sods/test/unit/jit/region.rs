use super::*;
use crate::mem::index::ByteSource;

fn stamp(index: &SpanIndex, epoch: u64) -> Stamp {
    Stamp { epoch, revision: index.revision() }
}

fn dependency(index: &mut SpanIndex, pc: u64, length: u8) -> SpanHandle {
    let bytes: Vec<_> = (0..length)
        .map(|i| ByteSource {
            frame: 0,
            offset: pc as u16 + i as u16,
            mapping: 0,
        })
        .collect();
    index.insert(pc, 0, &bytes).unwrap()
}
#[test]
fn a_dynamic_successor_is_reached_once_without_becoming_a_static_edge() {
    let mut graph = Graph::new(0, 4096);
    let mut index = SpanIndex::new(4);
    let ret = Rule::new(Instruction::Return(0), 1);
    let nop = Rule::new(Instruction::Nop, 1);
    let from = graph.admit(0, ret, dependency(&mut index, 0, 1)).unwrap();
    let a = graph.admit(8, nop, dependency(&mut index, 8, 1)).unwrap();
    let h = dependency(&mut index, 9, 1);
    let b = graph.admit(9, nop, h).unwrap();
    for (pc, target) in [(8, a), (9, b), (8, a)] {
        let edge = graph.reach(from, pc, &mut None);
        assert_eq!(graph.arrive(edge, Stamp::default(), stamp(&index, 0), &index, |_, _| false, || false), Some(target));
        assert!(graph.previous.is_none());
    }
    assert_eq!(graph.work.edge_updates, 0);
    assert!(graph.nodes[from as usize].edges == [NONE; 2]);
    let repeated = graph.reach(from, 8, &mut None);
    assert_eq!(repeated.target, Some(a));
    assert!(graph.nodes[from as usize].repeated_target);
    graph.defer(repeated);
    assert_eq!(graph.locate(8, 8), Some(a));
    assert_eq!(graph.locate(9, 9), Some(b));
    graph.leave();
    assert!(graph.previous.is_none());
    assert_eq!(graph.locate(8, 8), Some(a));

    let edge = graph.reach(from, 9, &mut None);
    index.invalidate(h);
    assert!(graph.arrive(edge, Stamp::default(), stamp(&index, 0), &index, |_, _| false, || false).is_none());
}

#[test]
fn a_new_binding_expires_only_its_own_negative_entry_hint() {
    let mut graph = Graph::new(0, 4096);
    let mut index = SpanIndex::new(4);
    let rule = Rule::new(Instruction::Nop, 1);
    let from = graph.admit(0, rule, dependency(&mut index, 0, 1)).unwrap();
    let to = graph.admit(1, rule, dependency(&mut index, 1, 1)).unwrap();
    let edge = graph.reach(from, 1, &mut None);
    assert_eq!(graph.arrive(edge, Stamp::default(), stamp(&index, 0), &index, |_, _| false, || false), Some(to));
    let plan = |entry| {
        let exit = Target::Outside(Exit { pc: entry + 1, kind: ExitKind::Cold });
        Plan {
            entry, handoffs: 0, fanout: Vec::new(), tree: false, dependencies: vec![],
            operations: vec![Operation { pc: entry, rule, taken: exit, fallthrough: exit }],
        }
    };
    for i in 1..=1024 {
        graph.compiled(i, &plan(0), &[]);
        let edge = graph.reach(from, 1, &mut None);
        assert_eq!(graph.arrive(edge, Stamp::default(), stamp(&index, 0), &index, |_, _| false, || panic!("repeated lookup")), Some(to));
    }
    graph.compiled(1025, &plan(1), &[]);
    let edge = graph.reach(from, 1, &mut None);
    assert!(graph.arrive(edge, Stamp::default(), stamp(&index, 0), &index, |_, _| false, || true).is_none());
    assert!(graph.arrive(edge, Stamp::default(), stamp(&index, 0), &index, |_, _| false, || true).is_none());
    assert!(graph.arrive(edge, Stamp::default(), stamp(&index, 1), &index, |_, _| false, || false).is_none());
    assert_eq!(graph.arrive(edge, Stamp::default(), stamp(&index, 0), &index, |_, _| false, || false), Some(to));
    // The observation graph may be discarded before the installed entry.
    graph.renew();
    let from = graph.admit(0, rule, dependency(&mut index, 0, 1)).unwrap();
    graph.admit(1, rule, dependency(&mut index, 1, 1)).unwrap();
    let edge = graph.reach(from, 1, &mut None);
    assert!(graph.arrive(edge, Stamp::default(), stamp(&index, 0), &index, |_, _| false, || true).is_none());
}

#[test]
fn inadmissible_pc_does_not_create_or_consume_boundaries() {
    let base = 0x100;
    let mut graph = Graph::new(base, 4096);
    let mut index = SpanIndex::new(8);
    let rule = Rule::new(Instruction::Nop, 1);
    let h = dependency(&mut index, base, 1);
    assert_eq!(graph.admit(base, rule, h), Some(0));
    graph.retired(0, base + 1);
    for _ in 0..32 {
        for invalid in [base - 1, base + 4096, u64::MAX] {
            assert_eq!(graph.admit(invalid, rule, h), None);
        }
    }
    assert_eq!(graph.nodes.len(), 1);
    let h = dependency(&mut index, base + 1, 1);
    assert_eq!(graph.admit(base + 1, rule, h), Some(1));
    assert!(!graph.nodes[1].block_start);
}
#[test]
fn only_an_active_grant_can_cover_another_start() {
    let mut g = Graph::new(0, 4096);
    let mut index = SpanIndex::new(8);
    let nop = Rule::new(Instruction::Nop, 1);
    let h = dependency(&mut index, 0, 2);
    let before = stamp(&index, 7);
    let after = stamp(&index, 8);
    for id in 0..2 {
        g.admit_at(id, id as u32, nop, h, before).unwrap();
    }
    let edge = g.reach(0, 1, &mut None);
    assert_eq!(g.arrive(edge, before, before, &index, |_, _| panic!(), || false), Some(1));
    // An owner callback may revoke the entire placement. The target alone
    // cannot carry a grant across that change.
    assert!(g.arrive(edge, before, after, &index, |_, _| false, || panic!()).is_none());
    // After a new fetch grants the first start, its live slot covers both.
    g.admit_at(0, 0, nop, h, after).unwrap();
    assert_eq!(g.arrive(edge, after, after, &index, |_, _| panic!(), || panic!()), Some(1));
    index.invalidate(h);
    assert!(g.arrive(edge, after, stamp(&index, 8), &index, |_, _| false, || panic!()).is_none());
}

#[test]
fn a_replacement_isolates_just_its_own_outgoing_edges() {
    let mut g = Graph::new(0, 4096);
    let mut index = SpanIndex::new(8);
    let nop = Rule::new(Instruction::Nop, 1);
    for pc in 0..4 {
        let id = g.admit(pc, nop, dependency(&mut index, pc, 1)).unwrap();
        g.retired(id, pc + 1);
    }
    assert_eq!(g.nodes[1].edges, [2, NONE]);
    let new = Rule::new(Instruction::Jump(1), 1);
    g.admit(1, new, dependency(&mut index, 1, 1)).unwrap();
    assert_eq!(g.nodes[0].edges, [1, NONE]);
    assert_eq!(g.nodes[1].edges, [NONE; 2]);
    assert_eq!(g.nodes[2].edges, [3, NONE]);
    assert_eq!(g.work.splits, 2);
    assert!(matches!(g.rows[1].step, Step::Branch { cc: None, target: 3, .. }));
    g.retired(1, 3);
    assert_eq!(g.nodes[1].edges, [3, NONE]);
}

#[test]
fn out_of_order_splits_only_mark_the_reached_start() {
    let mut g = Graph::new(0, 4096);
    let mut index = SpanIndex::new(2048);
    let nop = Rule::new(Instruction::Nop, 1);
    for pc in 0..2048 {
        let id = g.admit(pc, nop, dependency(&mut index, pc, 1)).unwrap();
        g.retired(id, pc + 1);
    }
    let base = g.nodes.as_ptr();
    for id in (1..2048).step_by(2).rev() {
        g.split(id);
        g.split(id);
    }
    assert_eq!(base, g.nodes.as_ptr());
    assert_eq!(g.work.splits, 1024);
    for (i, node) in g.nodes.iter().enumerate() {
        assert_eq!(node.block_start, i == 0 || i % 2 == 1);
        assert_eq!(node.pc, i as u64);
    }
}

#[test]
fn splitting_a_view_preserves_the_compiled_dependency_and_bytes() {
    let mut g = Graph::new(0, 4096);
    let mut index = SpanIndex::new(32);
    let rule = Rule::new(Instruction::Nop, 1);
    let mut guards = Vec::new();
    for pc in 0..5 {
        let h = dependency(&mut index, pc, 1);
        guards.push(h);
        let id = g.admit(pc, rule, h).unwrap();
        g.retired(id, pc + 1);
    }
    let plan = g.plan(0, &index, |_| false).unwrap();
    let bytes = plan.compile().unwrap();
    let before = g.work;
    g.compiled_exit(u64::MAX, 2);
    g.admit(2, rule, guards[2]).unwrap();
    assert_eq!(g.work.splits - before.splits, 1);
    assert_eq!(g.work.split_nodes - before.split_nodes, 0);
    let after = g.plan(0, &index, |_| false).unwrap();
    assert_eq!(plan.dependencies, after.dependencies);
    assert_eq!(bytes, after.compile().unwrap());
    for (i, n) in g.nodes.iter().enumerate() {
        assert_eq!(n.block_start, i == 0 || i == 2);
        assert_eq!(n.edges, [if i == 4 { NONE } else { i as u32 + 1 }, NONE]);
    }
}
#[test]
fn overlapping_decode_is_not_an_instruction_boundary_split() {
    let mut g = Graph::new(0, 4096);
    let mut index = SpanIndex::new(8);
    let a = dependency(&mut index, 0, 3);
    let b = dependency(&mut index, 1, 1);
    g.admit(
        0,
        Rule::new(Instruction::Nop, 3),
        a,
    )
    .unwrap();
    g.admit(
        1,
        Rule::new(Instruction::Nop, 1),
        b,
    )
    .unwrap();
    assert_eq!(g.work.splits, 0);
    assert_eq!(g.nodes.len(), 2);
    assert!(g.nodes.iter().all(|n| n.block_start));
}
#[test]
fn successive_middle_entries_never_relabel_an_existing_tail() {
    let mut g = Graph::new(0, 4096);
    let mut index = SpanIndex::new(4096);
    let rule = Rule::new(Instruction::Nop, 1);
    let mut guards = Vec::new();
    for pc in 0..3000 {
        let h = dependency(&mut index, pc, 1);
        guards.push(h);
        let id = g.admit(pc, rule, h).unwrap();
        g.retired(id, pc + 1);
    }
    for pc in 1..3000 {
        g.compiled_exit(u64::MAX, pc);
        g.admit(pc, rule, guards[pc as usize]).unwrap();
    }
    assert_eq!(g.work.splits, 2999);
    assert_eq!(g.work.split_nodes, 0);
    assert!(g.nodes.iter().all(|n| n.block_start));
}
#[test]
fn a_local_region_build_does_not_visit_unrelated_admitted_code() {
    let mut g = Graph::new(0, 4096);
    let mut index = SpanIndex::new(4096);
    let rule = Rule::new(Instruction::Nop, 1);
    for pc in 0..3000 {
        let h = dependency(&mut index, pc, 1);
        g.admit(pc, rule, h).unwrap();
    }
    let before = g.work;
    let p = g.plan(17, &index, |_| false).unwrap();
    assert_eq!(p.operations.len(), 1);
    assert_eq!(g.work.build_nodes - before.build_nodes, 1);
    assert_eq!(g.work.build_edges - before.build_edges, 1);
}

#[test]
fn outgrowing_a_word_aligned_hint_stops_at_one_graph() {
    let mut graph = Graph::new(0, START_LIMIT as u32);
    let mut index = SpanIndex::new(1);
    let h = dependency(&mut index, 0, 1);
    let nop = Rule::new(Instruction::Nop, 1);
    let hinted = START_LIMIT - STARTS_PER_WORD as usize;
    graph.reserve_starts(hinted);
    for offset in 0..=hinted as u32 {
        assert_eq!(graph.append(u64::from(offset), offset, nop, h, Stamp::default(), false), Some(offset));
    }
    assert_eq!(graph.rows.capacity(), START_LIMIT);
    assert_eq!(graph.nodes.capacity(), START_LIMIT);
}

#[test]
fn a_closed_local_loop_needs_no_new_starts_when_the_graph_is_full() {
    let mut graph = Graph::new(0, 6 * 1024 * 1024);
    let mut index = SpanIndex::new(8);
    let nop = Rule::new(Instruction::Nop, 1);
    for pc in 16..(16 + START_LIMIT as u64 - 2) {
        let frame = (pc / 4096) as u32;
        let byte = ByteSource { frame, offset: (pc % 4096) as u16, mapping: frame };
        let h = index.insert(pc, 0, &[byte]).unwrap();
        let id = graph.admit(pc, nop, h).unwrap();
        graph.retired(id, pc + 1);
    }
    // The head of a kernel that needs a closed, owner-local tape. Without
    // the loop an ordinary plan takes the same instruction.
    use crate::arch::x86::decode::{Operand, Register, Width};
    let source = Operand::Register(Register { index: 8, high: false });
    let convert = Rule::new(Instruction::SignedIntToDouble(Width::Dword, 2, source), 5);
    let branch = Rule::new(Instruction::Branch(5, -7), 2);
    let head = dependency(&mut index, 0, 5);
    let tail = dependency(&mut index, 5, 2);
    let first = graph.admit(0, convert, head).unwrap();
    graph.retired(first, 5);
    let last = graph.admit(5, branch, tail).unwrap();
    graph.retired(last, 0);

    assert_eq!(graph.work.admitted, START_LIMIT as u64);
    let outside = dependency(&mut index, 7, 1);
    assert_eq!(graph.admit(7, nop, outside), None);
    assert_eq!(graph.admit(0, convert, head), Some(first));
    let open = graph.plan_with_local(0, &index, true, None, |pc| pc == 5).unwrap();
    assert_eq!((open.owner_local(), open.handoffs), (false, 1));
    assert_eq!(open.dependencies, [head]);
    let plan = graph.plan_with_local(0, &index, true, None, |_| false).unwrap();
    assert!(plan.owner_local());
    assert_eq!(plan.dependencies, [head, tail]);
    assert_eq!(graph.work.admitted, START_LIMIT as u64);

    index.invalidate(tail);
    let open = graph.plan_with_local(0, &index, true, None, |_| false).unwrap();
    assert!(!open.owner_local());
    assert_eq!(open.dependencies, [head]);
}

#[test]
fn an_open_shuffle_enters_a_region_after_a_live_observation() {
    let mut graph = Graph::new(0, 4096);
    let mut index = SpanIndex::new(8);
    let shuffle = Rule::new(Instruction::VectorShuffle(0, 2, 2, 0x39), 5);
    let head = dependency(&mut index, 0, 5);
    graph.admit(0, shuffle, head).unwrap();
    let plan = graph.plan(0, &index, |_| false).unwrap();
    assert_eq!(plan.dependencies, [head]);
    assert!(!plan.owner_local());
    index.invalidate(head);
    assert!(graph.plan(0, &index, |_| false).is_none());
}

#[test]
fn one_local_edge_survives_a_yield_but_cannot_authorize_its_replacement() {
    let mut graph = Graph::new(0, 4096);
    let mut index = SpanIndex::new(4);
    let nop = Rule::new(Instruction::Nop, 1);
    let from = graph.admit(0, nop, dependency(&mut index, 0, 1)).unwrap();
    let first = dependency(&mut index, 1, 1);
    let id = graph.admit(1, nop, first).unwrap();
    let edge = graph.reach(from, 1, &mut None);
    assert!(graph.previous.is_none());
    let hit = graph.arrive(edge, Stamp::default(), stamp(&index, 9), &index, |h, now| h == first && now == 9, || false);
    assert_eq!(hit, Some(id));
    index.invalidate(first);
    assert!(graph.arrive(edge, Stamp::default(), stamp(&index, 9), &index, |_, _| unreachable!(), || false).is_none());
    graph.defer(edge);
    let second = dependency(&mut index, 1, 1);
    let new = Rule::new(Instruction::Return(0), 1);
    assert_eq!(graph.admit_at(1, 1, new, second, stamp(&index, 9)), Some(id));
    assert!(graph.previous.is_none());
    assert_eq!(graph.nodes[id as usize].dependency, second);
    assert_eq!(graph.rows[id as usize].rule(), new);
}

#[test]
fn generated_exits_pay_once_even_inside_an_old_plan() {
    let mut g = Graph::new(0, 4096);
    let mut index = SpanIndex::new(4);
    let nop = Rule::new(Instruction::Nop, 1);
    let h = dependency(&mut index, 1, 1);
    g.admit(0, nop, dependency(&mut index, 0, 1)).unwrap();
    let next = g.admit(1, nop, h).unwrap();
    g.admit(2, Rule::new(Instruction::Jump(-2), 1), dependency(&mut index, 2, 1)).unwrap();
    // Check both the natural edge and the back edge before and after
    // the starts have belonged to a single compiled region.
    for owner in [0, 7] {
        for n in g.nodes.as_mut_slice() { n.owner = owner; }
        for from in [0, 2] {
            let n = &mut g.nodes[next as usize];
            n.entry_work = n.entry_threshold() - 1;
            assert!(!g.bridge_due(next));
            g.compiled_exit(from, 1);
            assert_eq!(g.admit(1, nop, h), Some(next));
            assert!(g.bridge_due(next));
            let n = &g.nodes[next as usize];
            assert_eq!(n.entry_work, n.entry_threshold());
        }
    }
    g.requested(next);
    g.compiled_exit(0, 1);
    g.admit(1, nop, h).unwrap();
    assert!(!g.bridge_due(next));
}

#[test]
fn reached_fallthroughs_compose_from_every_interior_start_and_across_words() {
    let mut graph = Graph::new(0, 4096);
    let mut index = SpanIndex::new(256);
    let mut starts = Vec::new();
    let nop = Rule::new(Instruction::Nop, 1);
    for pc in 0..132 {
        let h = dependency(&mut index, pc, 1);
        starts.push(h);
        graph.admit(pc, nop, h).unwrap();
    }
    let now = stamp(&index, 0);
    // Traverse the two pieces in reverse order. A missing link, even at
    // the last bit of a word, must stop the run.
    for i in (0..131).rev().filter(|&i| i != 63) {
        let edge = graph.reach(i, u64::from(i+1), &mut None);
        assert_eq!(graph.arrive(edge, now, now, &index, |_, _| panic!(), || false), Some(i+1));
    }
    assert_eq!(graph.end(0, now, 132), 63);
    assert_eq!(graph.end(64, now, 132), 131);
    let edge = graph.reach(63, 64, &mut None);
    assert_eq!(graph.arrive(edge, now, now, &index, |_, _| panic!(), || false), Some(64));
    for start in 0..132 {
        for budget in 1..=133 {
            assert_eq!(graph.end(start, now, budget), 131.min(start+budget-1));
        }
    }
    assert_eq!(graph.end(0, stamp(&index, 1), 132), 0);
    index.invalidate(starts[4]);
    assert_eq!(graph.end(0, stamp(&index, 0), 132), 0);
}

#[test]
fn publication_and_replacement_cut_only_the_affected_links() {
    let mut graph = Graph::new(0, 4096);
    let mut index = SpanIndex::new(16);
    let h = dependency(&mut index, 0, 6);
    let now = stamp(&index, 0);
    let nop = Rule::new(Instruction::Nop, 1);
    for pc in 0..6 {
        graph.admit(pc, nop, h).unwrap();
    }
    for from in 0..5 {
        let edge = graph.reach(from, u64::from(from+1), &mut None);
        graph.arrive(edge, now, now, &index, |_, _| panic!(), || false).unwrap();
    }
    let exit = Target::Outside(Exit { pc: 4, kind: ExitKind::Cold });
    graph.compiled(1, &Plan { entry: 3, dependencies: vec![h], handoffs: 0, fanout: Vec::new(), tree: false,
        operations: vec![Operation { pc: 3, rule: nop, taken: exit, fallthrough: exit }] }, &[]);
    assert_eq!(graph.end(0, now, 6), 2);
    assert_eq!(graph.end(3, now, 6), 5);
    let edge = graph.reach(2, 3, &mut None);
    assert!(graph.arrive(edge, now, now, &index, |_, _| panic!(), || true).is_none());
    let new = dependency(&mut index, 1, 1);
    graph.admit(1, Rule::new(Instruction::Jump(2), 1), new).unwrap();
    assert_eq!(graph.end(0, now, 6), 0);
    assert_eq!(graph.end(1, now, 6), 1);
    assert_eq!(graph.end(3, now, 6), 5);
}

#[test]
fn a_grant_boundary_pays_for_its_fallthrough_only_once() {
    let mut g = Graph::new(0, 4096);
    let mut index = SpanIndex::new(4);
    let end = Rule::new(Instruction::System(crate::arch::x86::decode::System::Halt), 1);
    assert!(end.flags & crate::arch::x86::decode::RULE_SEQ != 0 && !end.can_chain());
    let nop = Rule::new(Instruction::Nop, 1);
    let from = g.admit(0, end, dependency(&mut index, 0, 1)).unwrap();
    let h = dependency(&mut index, 1, 1);
    for visit in 1..=3 {
        g.retired(from, 1);
        let next = g.admit(1, nop, h).unwrap();
        let n = &g.nodes[next as usize];
        assert!(n.block_start);
        assert_eq!(n.entry_work, visit);
    }
}

#[test]
fn paid_work_advances_only_the_open_root_and_is_capped_per_grant() {
    let mut g = Graph::new(0, 4096);
    let mut index = SpanIndex::new(4);
    let nop = Rule::new(Instruction::Nop, 1);
    let root = g.admit(0, nop, dependency(&mut index, 0, 1)).unwrap();
    g.retired(root, 1);
    let tail = g.admit(1, nop, dependency(&mut index, 1, 1)).unwrap();
    g.completed_grant(tail, u32::MAX);
    assert_eq!(g.nodes[tail as usize].entry_work, 0);
    for n in [1, 64, 65, 512, u32::MAX] {
        let before = g.nodes[root as usize].entry_work;
        g.completed_grant(root, n);
        let steps = n.min(OBSERVED_LIMIT as u32);
        assert_eq!(u32::from(g.nodes[root as usize].entry_work - before), steps.div_ceil(WORK_CHUNK) - 1);
    }
    let before = g.nodes[root as usize].entry_work;
    g.nodes[root as usize].owner = 1;
    g.completed_grant(root, 512);
    g.nodes[root as usize].owner = 0;
    g.requested(root);
    g.completed_grant(root, 512);
    assert_eq!(g.nodes[root as usize].entry_work, before);
    assert_eq!(g.nodes[tail as usize].entry_work, 0);
}

#[test]
fn predicted_transfers_share_the_walk_limit_and_require_fresh_evidence() {
    let mut g = Graph::new(0, 4096);
    let mut index = SpanIndex::new(OBSERVED_LIMIT * 2);
    let mut path = Vec::new();
    for pc in 0..=OBSERVED_LIMIT as u64 {
        let op = if pc == 0 { Instruction::Nop } else { Instruction::Return(0) };
        let id = g.admit(pc, Rule::new(op, 1), dependency(&mut index, pc, 1)).unwrap();
        if let Some(&previous) = path.last() {
            for _ in 0..2 {
                assert_eq!(g.reach(previous, pc, &mut None).target, Some(id));
            }
        }
        path.push(id);
    }
    let plan = g.plan(0, &index, |_| false).unwrap();
    assert_eq!(plan.operations.len(), OBSERVED_LIMIT);
    assert_eq!(plan.dependencies.len(), OBSERVED_LIMIT);
    assert!(matches!(plan.operations.last().unwrap().taken, Target::Outside(_)));
    assert_eq!(g.work.build_nodes, OBSERVED_LIMIT as u64);
    assert_eq!(g.nodes[path[2] as usize].edges, [NONE; 2]);
    // One changed destination ends the new plan there. Once observed
    // twice it can close the chain, without a second visit to the root.
    g.reach(path[2], 0, &mut None);
    let short = g.plan(0, &index, |_| false).unwrap();
    assert_eq!(short.operations.len(), 3);
    assert!(matches!(short.operations[2].taken, Target::Outside(_)));
    g.reach(path[2], 0, &mut None);
    let cycle = g.plan(0, &index, |_| false).unwrap();
    assert_eq!(cycle.operations.len(), 3);
    assert!(matches!(cycle.operations[2].taken, Target::Inside(0)));
    index.invalidate(cycle.dependencies[2]);
    let cut = g.plan(0, &index, |_| false).unwrap();
    assert_eq!(cut.operations.len(), 2);
    assert!(matches!(cut.operations[1].taken, Target::Outside(_)));
}

#[test]
fn a_repeated_return_can_share_a_plan_with_the_other_branch_arm() {
    let mut graph = Graph::new(0, 4096);
    let mut index = SpanIndex::new(8);
    let mut add = |pc, ins| {
        graph.admit(pc, Rule::new(ins, 1), dependency(&mut index, pc, 1)).unwrap()
    };
    let branch = add(0, Instruction::Branch(4, 7));
    let ret = add(8, Instruction::Return(0));
    let other = add(1, Instruction::Nop);
    let dest = add(16, Instruction::Nop);
    graph.connect(branch, ret);
    graph.connect(branch, other);
    graph.connect(ret, dest);
    let first = graph.plan(0, &index, |_| false).unwrap();
    assert_eq!(first.operations.len(), 3);
    assert!(matches!(first.operations[1].taken, Target::Outside(_)));
    graph.connect(ret, dest);
    let repeated = graph.plan(0, &index, |_| false).unwrap();
    assert_eq!(repeated.operations[2].pc, 1);
    assert_eq!(repeated.operations[3].pc, 16);
    assert!(matches!(repeated.operations[1].taken, Target::Inside(3)));
    assert_eq!(graph.nodes[ret as usize].edges, [NONE; 2]);
    graph.connect(ret, other);
    let changed = graph.plan(0, &index, |_| false).unwrap();
    assert!(matches!(changed.operations[1].taken, Target::Outside(_)));
}

#[test]
fn renewal_preserves_paid_words_and_remaps_only_live_successors() {
    let mut graph = Graph::new(0, 4096);
    let mut index = SpanIndex::new(256);
    let nop = Rule::new(Instruction::Nop, 1);
    for pc in 0..192 {
        let rule = if pc == 66 { Rule::new(Instruction::Return(0), 1) } else { nop };
        graph.admit(pc, rule, dependency(&mut index, pc, 1)).unwrap();
    }
    for _ in 0..255 {
        graph.admit(64, nop, graph.nodes[64].dependency).unwrap();
    }
    let now = stamp(&index, 0);
    for i in [64, 65, 127] {
        let edge = graph.reach(i, u64::from(i+1), &mut None);
        assert_eq!(graph.arrive(edge, now, now, &index, |_, _| panic!(), || false), Some(i+1));
    }
    graph.reach(66, 190, &mut None);
    graph.reach(66, 190, &mut None);
    assert!(graph.nodes[66].repeated_target);
    let count = graph.work.admitted;
    let credit = graph.nodes[64].entry_work;
    assert!(credit > 0);
    graph.renew();
    assert_eq!(graph.work.admitted, count);
    assert_eq!(graph.nodes.len(), 64);
    assert_eq!(graph.rows.len(), 64);
    assert_eq!(graph.lookup(64), Some(0));
    assert_eq!(graph.lookup(63), None);
    assert_eq!(graph.rows[0].pc, 64);
    assert_eq!(graph.nodes[0].edges[0], 1);
    assert_eq!(graph.end(0, now, 32), 2);
    assert_eq!(graph.nodes[0].entry_work, credit);
    assert_eq!(graph.nodes[63].edges[0], NONE);
    assert_eq!(graph.nodes[2].dynamic_to, NONE);
    assert!(!graph.nodes[2].repeated_target);
    let id = graph.admit(200, nop, dependency(&mut index, 200, 1)).unwrap();
    assert_eq!(id, 64);
    assert_eq!(graph.end(63, now, 2), 63);
    assert_eq!(graph.reach(63, 128, &mut None).target, None);
    graph.renew();
    assert!(graph.nodes.is_empty());
}

#[test]
fn a_missing_arm_can_reopen_a_short_prefix_but_not_a_real_offer() {
    let mut graph = Graph::new(0, 4096);
    let mut index = SpanIndex::new(16);
    let nop = Rule::new(Instruction::Nop, 1);
    let root = graph.admit(0, nop, dependency(&mut index, 0, 1)).unwrap();
    graph.retired(root, 1);
    let from = graph.admit(1, Rule::new(Instruction::Branch(4, 3), 1), dependency(&mut index, 1, 1)).unwrap();
    graph.admit(2, nop, dependency(&mut index, 2, 1)).unwrap();
    graph.admit(5, nop, dependency(&mut index, 5, 1)).unwrap();
    graph.nodes[root as usize].entry_work = graph.nodes[root as usize].entry_threshold();
    graph.requested(root);
    let plan = graph.plan(0, &index, |_| false).unwrap();
    assert!(!plan.worth_dispatch());
    graph.wait_for_edges(&plan);
    assert!(!graph.bridge_due(root));
    graph.reach(root, 1, &mut None);
    assert!(!graph.bridge_due(root));
    graph.reach(from, 5, &mut None);
    assert!(graph.bridge_due(root));
    graph.requested(root);
    graph.reach(from, 2, &mut None);
    assert!(!graph.bridge_due(root));
    assert!(graph.waiting.is_empty());
}

#[test]
fn a_short_plan_keeps_counting_completed_work_until_its_one_retry() {
    let mut g = Graph::new(0, 4096);
    let mut index = SpanIndex::new(4);
    let root = g.admit(0, Rule::new(Instruction::Return(0), 1),
        dependency(&mut index, 0, 1)).unwrap();
    let plan = g.plan(0, &index, |_| false).unwrap();
    g.requested(root);
    g.wait_for_edges(&plan);
    let target = g.nodes[root as usize].entry_threshold();
    g.nodes[root as usize].entry_work = target - 1;
    g.completed_grant(root, WORK_CHUNK);
    assert!(!g.bridge_due(root));
    g.completed_grant(root, WORK_CHUNK + 1);
    assert!(g.bridge_due(root) && g.sustained(0));
    g.requested(root);
    g.completed_grant(root, u32::MAX);
    assert!(!g.bridge_due(root));
    assert_eq!(g.nodes[root as usize].entry_work, target);
}

#[test]
fn a_stable_short_fragment_gets_one_more_chance_but_never_reoffers_a_decline() {
    let mut graph = Graph::new(0, 4096);
    let mut index = SpanIndex::new(4);
    let ret = Rule::new(Instruction::Return(0), 1);
    let h = dependency(&mut index, 0, 1);
    let root = graph.admit(0, ret, h).unwrap();
    graph.nodes[root as usize].entry_work = graph.nodes[root as usize].entry_threshold();
    assert!(graph.bridge_due(root));
    graph.requested(root);
    let plan = graph.plan(0, &index, |_| false).unwrap();
    assert_eq!(plan.operations.len(), 1);
    assert!(!plan.worth_dispatch());
    graph.wait_for_edges(&plan);
    assert!(!graph.bridge_due(root));
    while !graph.sustained(0) {
        assert!(!graph.bridge_due(root));
        graph.admit(0, ret, h).unwrap();
    }
    assert!(graph.bridge_due(root));
    graph.requested(root);
    graph.admit(0, ret, h).unwrap();
    assert!(!graph.bridge_due(root));
}

#[test]
fn exit_review_distinguishes_chainable_rows_terminals_and_declined_fragments() {
    let mut graph = Graph::new(0, 4096);
    let mut index = SpanIndex::new(1);
    let h = dependency(&mut index, 0, 1);
    for (pc, op, threshold) in [(0, Instruction::Nop, 224), (1, Instruction::Syscall, 128)] {
        let id = graph.admit(pc, Rule::new(op, 1), h).unwrap();
        let row = &mut graph.nodes[id as usize];
        for exits in 1..=u8::MAX {
            row.request = Request::Open;
            assert_eq!(row.review_exit(exits), exits >= threshold);
            row.request = Request::Waiting;
            assert_eq!(row.review_exit(exits), exits == u8::MAX);
            row.request = Request::Offered;
            assert!(!row.review_exit(exits));
        }
    }
}

#[test]
fn dispatch_score_counts_a_control_transfer_and_the_short_prefix_once() {
    let mut graph = Graph::new(0, 4096);
    let mut index = SpanIndex::new(1);
    let h = dependency(&mut index, 0, 1);
    for pc in 0..11 {
        let id = graph.admit(pc, Rule::new(Instruction::Nop, 1), h).unwrap();
        graph.retired(id, pc + 1);
    }
    let mut plan = graph.plan(0, &index, |_| false).unwrap();
    assert_eq!(plan.operations.len(), 11);
    assert!(plan.worth_dispatch());
    plan.operations.pop();
    assert!(!plan.worth_dispatch());
    plan.operations[0].rule = Rule::new(Instruction::Return(0), 1);
    plan.operations.truncate(8);
    assert!(plan.worth_dispatch());
    plan.operations.pop();
    assert!(!plan.worth_dispatch());
}

#[test]
fn host_stepped_exits_review_a_declined_fragment_and_a_failed_offer_reopens() {
    let mut graph = Graph::new(0, 4096);
    let mut index = SpanIndex::new(4);
    let ret = Rule::new(Instruction::Return(0), 1);
    let root = graph.admit(0, ret, dependency(&mut index, 0, 1)).unwrap();
    graph.requested(root);
    let plan = graph.plan(0, &index, |_| false).unwrap();
    assert!(!plan.worth_dispatch());
    graph.wait_for_edges(&plan);
    // Exits through prepared rows are the only arrivals of a target that
    // generated code reaches. A full count of them earns another review,
    // and only that review may offer the short fragment.
    for _ in 1..u8::MAX {
        assert_eq!(graph.observe_exit(root).1, false);
        assert!(!graph.sustained(0));
    }
    assert!(graph.observe_exit(root).1);
    assert!(graph.sustained(0));
    // An offer that finds no plan leaves the node open, never offered.
    graph.requested(root);
    graph.declined(root);
    assert!(!graph.observe_exit(root).1);
    assert!(!graph.sustained(0));
    for _ in 2..CHAINABLE_EXITS { graph.observe_exit(root); }
    assert!(graph.observe_exit(root).1);
}

#[test]
fn remapping_identical_code_keeps_only_scheduling_history() {
    let mut graph = Graph::new(0, 4096);
    let mut index = SpanIndex::new(16);
    let ret = Rule::new(Instruction::Return(0), 1);
    let id = graph.admit(0, ret, dependency(&mut index, 0, 1)).unwrap();
    let node = &mut graph.nodes[id as usize];
    node.owner = 7;
    node.published = true;
    node.entry_work = 27;
    let previous = node.entry_threshold();
    graph.admit(0, ret, dependency(&mut index, 0, 1)).unwrap();
    let node = &graph.nodes[id as usize];
    assert_eq!(node.owner, 0);
    assert_eq!(node.entry_work, 28);
    assert_eq!(node.entry_threshold(), previous);
    graph.admit(0, Rule::new(Instruction::Nop, 1), dependency(&mut index, 0, 1)).unwrap();
    assert_eq!(graph.nodes[id as usize].entry_work, 1);
    assert!(!graph.nodes[id as usize].published);
}

#[test]
fn execution_rows_reconstruct_the_exact_rule_even_at_wrapped_targets() {
    use crate::arch::x86::decode::{Address, Alu, Operand, Register, Segment, Width};
    let r = Register { index: 2, high: false };
    let a = Address { base: Some(1), index: None, scale: 0, displacement: -33,
        rip: false, segment: Segment::Flat, narrow: false };
    let instructions = [
        Instruction::Nop, Instruction::Carry(true), Instruction::ByteSwap(Width::Qword, r),
        Instruction::Lea(Width::Dword, r, a), Instruction::Branch(9, i64::MIN),
        Instruction::Jump(i64::MAX), Instruction::Jump(-10), Instruction::Syscall,
        Instruction::Alu(Alu::Adc, Width::Qword, Operand::Register(r), Operand::Immediate(u64::MAX)),
        Instruction::Mov(Width::Byte, Operand::Register(r), Operand::Register(r)),
        Instruction::Mov(Width::Word, Operand::Register(r), Operand::Memory(a)),
    ];
    for pc in [0, 1 << 63, u64::MAX] {
        for ins in instructions {
            let rule = Rule::new(ins, 6);
            assert_eq!(Row::new(pc, rule).rule(), rule);
        }
    }
    assert!(size_of::<Row>() <= 64);
}

#[test]
fn forward_edges_share_a_grant_until_review_or_replacement() {
    for dest in [2, 6] {
        let mut g = Graph::new(0, 4096);
        let mut index = SpanIndex::new(16);
        let h = dependency(&mut index, 0, 8);
        let now = stamp(&index, 0);
        let branch = Rule::new(Instruction::Branch(4, 4), 2);
        let nop = Rule::new(Instruction::Nop, 1);
        assert_eq!(g.admit(0, branch, h), Some(0));
        g.retired(0, dest);
        assert_eq!(g.locate(dest, dest as u32), None);
        assert_eq!(g.admit(dest, nop, h), Some(1));
        assert_eq!(g.locate(dest, dest as u32), Some(1));
        let edge = g.reach_arm(0, dest, dest == 2, &mut None);
        assert_eq!(g.arrive(edge, now, now, &index, |_, _| panic!(), || false), Some(1));
        assert_eq!(g.end(0, now, 1), 0);
        assert_eq!(g.end(0, now, 2), 1);
        let threshold = g.nodes[1].entry_threshold();
        g.nodes[1].entry_work = threshold - 2;
        assert!(g.execution().1.enter_next(0));
        assert!(!g.execution().1.enter_next(0));
        assert_eq!(g.nodes[1].entry_work, threshold - 1);
        let new = dependency(&mut index, dest, 1);
        assert_eq!(g.admit(dest, nop, new), Some(1));
        assert_eq!(g.end(0, now, 2), 0);
    }
}

#[test]
fn an_adjacent_backedge_still_reaches_loop_observation() {
    let mut g = Graph::new(0, 4096);
    let mut index = SpanIndex::new(4);
    let h = dependency(&mut index, 0, 8);
    let now = stamp(&index, 0);
    g.admit(4, Rule::new(Instruction::Jump(-6), 2), h).unwrap();
    g.retired(0, 0);
    g.admit(0, Rule::new(Instruction::Nop, 1), h).unwrap();
    let edge = g.reach_arm(0, 0, false, &mut None);
    assert_eq!(g.arrive(edge, now, now, &index, |_, _| panic!(), || false), Some(1));
    assert_eq!(g.end(0, now, 2), 0);
}

#[test]
fn a_stale_observed_arm_does_not_block_the_other_arm() {
    use crate::mem::{ExternalMemory, Fault, Memory};
    struct Owner;
    impl ExternalMemory for Owner {
        fn epoch(&self) -> u64 { 1 }
        fn authorized(&self, pc: u64, _: ByteSource) -> bool { pc != 7 }
        fn fetch(&self, _: u64) -> Result<(u8, ByteSource), Fault> { panic!("unexpected fetch") }
        fn read(&self, _: u64, _: &mut [u8]) -> Result<(), Fault> { unreachable!() }
        fn write(&self, _: u64, _: &[u8]) -> Result<(), Fault> { unreachable!() }
        fn permits(&self, _: u64, _: usize, _: u8) -> bool { unreachable!() }
    }
    let memory = Memory::external(Box::new(Owner));
    let mut g = Graph::new(0, 4096);
    let mut index = SpanIndex::with_watches(16, false);
    let branch = Rule::new(Instruction::Branch(4, 6), 1);
    let root = g.admit(0, branch, dependency(&mut index, 0, 1)).unwrap();
    for pc in [7, 1] {
        g.retired(root, pc);
        g.admit(pc, Rule::new(Instruction::Nop, 1), dependency(&mut index, pc, 1)).unwrap();
    }
    let plan = g.plan_with_local(0, &index, false, Some(&memory), |_| false).unwrap();
    assert_eq!(plan.operations.len(), 2);
    assert!(matches!(plan.operations[0].taken, Target::Outside(Exit { pc: 7, kind: ExitKind::Cold })));
    assert!(matches!(plan.operations[0].fallthrough, Target::Inside(1)));
    assert_eq!(plan.operations[1].pc, 1);
    // Filtering one plan leaves the observations intact.
    assert_eq!(g.plan(0, &index, |_| false).unwrap().operations.len(), 3);
}

#[test]
fn direct_transfers_use_the_bound_destination_relative_to_the_next_pc() {
    for (instruction, target) in [
        (Instruction::Branch(5, -12), 5),
        (Instruction::Jump(-12), 5),
        (Instruction::Call(-12), 5),
    ] {
        let mut graph = Graph::new(0, 4096);
        let mut index = SpanIndex::new(4);
        let from = graph.admit(16, Rule::new(instruction, 1), dependency(&mut index, 16, 1)).unwrap();
        graph.retired(from, target);
        let to = graph.admit(target, Rule::new(Instruction::Nop, 1),
            dependency(&mut index, target, 1)).unwrap();
        assert_eq!(graph.nodes[from as usize].edges, [to, NONE]);
        assert_eq!(graph.rows[from as usize].rule().instruction, instruction);
    }
}

#[test]
fn only_a_completed_repeat_supplies_a_fallthrough_edge() {
    use crate::arch::x86::decode::{Segment, StringOp, Width};

    let mut graph = Graph::new(0, 4096);
    let mut index = SpanIndex::new(4);
    let ins = Instruction::String {
        op: StringOp::Move, width: Width::Byte, repeat: 0xf3, narrow: false, segment: Segment::Flat,
    };
    let copy = graph.admit(0, Rule::new(ins, 2), dependency(&mut index, 0, 2)).unwrap();
    let next = graph.admit(2, Rule::new(Instruction::Nop, 1), dependency(&mut index, 2, 1)).unwrap();
    graph.retired(copy, 0);
    assert_eq!(graph.nodes[copy as usize].edges, [NONE; 2]);
    graph.retired(copy, 2);
    graph.retired(copy, 0);
    assert_eq!(graph.nodes[copy as usize].edges, [next, NONE]);
    let plan = graph.plan(0, &index, |_| false).unwrap();
    assert!(matches!(plan.operations[0].taken, Target::Inside(1)));
    assert!(plan.compile().is_none());
}

#[test]
fn recurring_lap_keeps_the_detached_return_arm_and_excludes_the_caller() {
    let mut g = Graph::new(0, 4096);
    let mut index = SpanIndex::new(8);
    let mut add = |pc, ins| {
        g.admit(pc, Rule::new(ins, 1), dependency(&mut index, pc, 1)).unwrap()
    };
    let first = add(0, Instruction::Branch(4, 9));
    let body = add(1, Instruction::Nop);
    let end = add(2, Instruction::Branch(5, -3));
    let exit = add(3, Instruction::Nop);
    let side = add(10, Instruction::Nop);
    let jump = add(11, Instruction::Jump(-12));
    for (from, to) in [(first, body), (body, end), (end, first), (end, exit),
                       (first, side), (side, jump)] {
        g.connect(from, to);
    }
    let plan = |g: &mut Graph, index: &SpanIndex| {
        g.walk_seen_edges(0, index, false, None, Some(2), None, |_| false).unwrap()
    };
    assert_eq!(plan(&mut g, &index).operations.len(), 3);
    g.connect(jump, first);
    let lap = plan(&mut g, &index);
    assert_eq!(lap.operations.len(), 5);
    assert!(lap.operations.iter().all(|op| op.pc != 3));
    assert!(lap.operations.iter().any(|op| op.pc == 11 && matches!(op.taken, Target::Inside(0))));
    let mut limit = 1;
    assert!(!g.rejoins(side, 0, 2, &mut limit));
    assert_eq!(limit, 0);
    index.invalidate(g.nodes[side as usize].dependency);
    assert_eq!(plan(&mut g, &index).operations.len(), 3);
}

#[test]
fn a_jump_cycling_among_four_targets_keeps_every_recurring_one() {
    use crate::arch::x86::decode::{Operand, Register};
    let mut graph = Graph::new(0, 4096);
    let mut index = SpanIndex::new(8);
    let rax = Operand::Register(Register { index: 0, high: false });
    let jump = graph.admit(0, Rule::new(Instruction::Indirect(false, rax), 2), dependency(&mut index, 0, 2)).unwrap();
    let targets: Vec<_> = (0..4u64).map(|k| {
        graph.admit(8 + k, Rule::new(Instruction::Nop, 1), dependency(&mut index, 8 + k, 1)).unwrap()
    }).collect();
    // No destination follows itself, so no pair ever repeats in order.
    for _ in 0..3 {
        for &t in &targets { graph.reach(jump, graph.nodes[t as usize].pc, &mut None); }
    }
    assert!(!graph.nodes[jump as usize].repeated_target);
    let plan = graph.plan(0, &index, |_| false).unwrap();
    assert_eq!(plan.operations.len(), 5);
    assert!(matches!(plan.operations[0].taken, Target::Inside(_)));
    assert!(matches!(plan.operations[0].fallthrough, Target::Inside(_)));
    let mut reached: Vec<_> = [plan.operations[0].taken, plan.operations[0].fallthrough].iter()
        .map(|t| if let Target::Inside(j) = t { plan.operations[*j as usize].pc } else { 0 })
        .chain(plan.fanout(0).map(|j| plan.operations[j as usize].pc)).collect();
    reached.sort();
    assert_eq!(reached, [8, 9, 10, 11]);
    // A destination seen only once is no evidence.
    let rare = graph.admit(16, Rule::new(Instruction::Nop, 1), dependency(&mut index, 16, 1)).unwrap();
    graph.reach(jump, 16, &mut None);
    let plan = graph.plan(0, &index, |_| false).unwrap();
    assert!(plan.operations.iter().all(|o| o.pc != 16));
    assert_eq!(graph.nodes[rare as usize].pc, 16);
}

#[test]
fn a_start_repeated_by_requests_waits_for_a_review() {
    let mut index = SpanIndex::new(4);
    let mut graph = Graph::new(0, 16);
    let node = graph.admit(0, Rule::new(Instruction::Nop, 1), dependency(&mut index, 0, 1)).unwrap();
    let due = |graph: &mut Graph| graph.nodes[node as usize].entry_work = 2 * graph.nodes[node as usize].entry_cost();
    due(&mut graph);
    assert!(graph.bridge_due(node) && graph.hold(node, 5, false) && !graph.bridge_due(node));
    due(&mut graph);
    assert!(graph.hold(node, 6, false), "another request");
    // One request that reaches the threshold again does not wait.
    due(&mut graph);
    assert!(!graph.hold(node, 6, false));
    graph.nodes[node as usize].entry_work = 1;
    graph.redeem(crate::exec::replay::EARNED);
    assert!(graph.bridge_due(node) && graph.sustained(0) && !graph.hold(node, 8, true));
    // A copy pays only for what it sees itself.
    due(&mut graph);
    assert!(graph.hold(node, 9, false));
    graph.forget_evidence();
    assert_eq!(graph.lookup(0), None);
    let node = graph.admit(0, Rule::new(Instruction::Nop, 1), dependency(&mut index, 0, 1)).unwrap();
    graph.redeem(crate::exec::replay::EARNED);
    assert!(!graph.bridge_due(node));
}

#[test]
fn a_review_takes_a_start_for_the_visits_of_all_requests() {
    let mut index = SpanIndex::new(4);
    let mut graph = Graph::new(0, 16);
    let node = graph.admit(0, Rule::new(Instruction::Nop, 1), dependency(&mut index, 0, 1)).unwrap();
    graph.nodes[node as usize].entry_work = crate::exec::replay::EARNED - 1;
    graph.redeem(crate::exec::replay::EARNED);
    assert!(!graph.bridge_due(node));
    graph.nodes[node as usize].entry_work = crate::exec::replay::EARNED;
    graph.redeem(crate::exec::replay::EARNED);
    assert!(graph.bridge_due(node) && !graph.sustained(0));
}
