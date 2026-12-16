use super::*;
use crate::cache::ByteSource;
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
fn inadmissible_pc_does_not_create_or_consume_boundaries() {
    let base = 0x100;
    let mut graph = Graph::new(base, 4096);
    let mut index = SpanIndex::new(8);
    let rule = Rule::new(Instruction::Nop, 1);
    let h = dependency(&mut index, base, 1);
    assert_eq!(graph.admit(base, rule, h), Some(0));
    graph.retired(0, base + 1);
    for _ in 0..(INLINE_BOUNDARIES + 2) {
        for invalid in [base - 1, base + 4096, u64::MAX] {
            assert_eq!(graph.admit(invalid, rule, h), None);
        }
    }
    assert_eq!(graph.blocks.len(), 1);
    let h = dependency(&mut index, base + 1, 1);
    assert_eq!(graph.admit(base + 1, rule, h), Some(1));
    assert_eq!(graph.block_at(1), 0);
}
#[test]
fn inline_boundaries_match_tree_across_out_of_order_promotion() {
    let mut index = BlockBoundaries::default();
    let mut expected = BTreeMap::new();
    for (i, key) in [50, 0, 30, 100, 4, 11, 53, 88, 2, 50_000, 27].into_iter().enumerate() {
        index.insert(key, i as u32);
        expected.insert(key, i as u32);
        for at in 0..110 {
            assert_eq!(index.preceding(at), expected.range(..=at).next_back().map(|(_, &v)| v));
        }
        assert_eq!(index.tree.is_some(), i >= INLINE_BOUNDARIES);
    }
}
#[test]
fn descending_splits_do_not_shift_an_unbounded_primary_log(){
    let mut b=BlockBoundaries::default();let mut oracle=BTreeMap::new();
    for i in 0..1024 {b.append(2*i,i);oracle.insert(2*i,i);}
    let ptr=b.inline.as_ptr();
    for i in (0..1023).rev(){b.insert(2*i+1,4096+i);oracle.insert(2*i+1,4096+i);}
    assert_eq!(b.inline.len(),1024);assert_eq!(b.inline.as_ptr(),ptr);
    assert_eq!(b.tree.as_ref().unwrap().len(),1023);
    for k in 0..2048{assert_eq!(b.preceding(k),oracle.range(..=k).next_back().map(|(_,v)|*v));}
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
    for (id, e) in g.nodes.iter().flat_map(|n| n.edges.iter()).enumerate() {
        if e.target != NONE {
            let mut cursor = g.nodes[e.target as usize].incoming;
            let mut found = false;
            let mut previous = NONE;
            while cursor != NONE {
                let edge = *g.edge(cursor);
                assert_eq!(edge.previous, previous);
                if cursor == id as u32 {
                    found = true;
                }
                previous = cursor;
                cursor = edge.next;
            }
            assert!(found);
        }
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
    assert_ne!(g.block_at(0), g.block_at(1));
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
    assert_eq!(g.blocks.len(), 3000);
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
fn a_closed_local_loop_needs_no_new_starts_when_the_graph_is_full() {
    let mut graph = Graph::new(0, 6 * 1024 * 1024);
    let mut index = SpanIndex::new(8);
    let nop = Rule::new(Instruction::Nop, 1);
    for pc in 16..(16 + LIMIT as u64 - 2) {
        let frame = (pc / 4096) as u32;
        let byte = ByteSource { frame, offset: (pc % 4096) as u16, mapping: frame };
        let h = index.insert(pc, 0, &[byte]).unwrap();
        let id = graph.admit(pc, nop, h).unwrap();
        graph.retired(id, pc + 1);
    }
    let shuffle = Rule::new(Instruction::VectorShuffle(0, 2, 2, 0x39), 5);
    let branch = Rule::new(Instruction::Branch(5, -7), 2);
    let head = dependency(&mut index, 0, 5);
    let tail = dependency(&mut index, 5, 2);
    let first = graph.admit(0, shuffle, head).unwrap();
    graph.retired(first, 5);
    let last = graph.admit(5, branch, tail).unwrap();
    graph.retired(last, 0);

    assert_eq!(graph.work.admitted, LIMIT as u64);
    let outside = dependency(&mut index, 7, 1);
    assert_eq!(graph.admit(7, nop, outside), None);
    assert_eq!(graph.admit(0, shuffle, head), Some(first));
    assert!(graph.plan(0, &index, |_| false).is_none());
    assert!(graph.plan_with_local(0, &index, true, |pc| pc == 5).is_none());
    let plan = graph.plan_with_local(0, &index, true, |_| false).unwrap();
    assert!(plan.owner_local());
    assert_eq!(plan.dependencies, [head, tail]);
    assert_eq!(graph.work.admitted, LIMIT as u64);

    index.invalidate(tail);
    assert!(graph.plan_with_local(0, &index, true, |_| false).is_none());
}
