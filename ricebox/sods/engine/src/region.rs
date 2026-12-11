//! Observed control flow and immutable compilation plans.
//!
//! Instruction identities own executable dependencies. Basic blocks are merely
//! editable views of adjacent identities: splitting a view does not revoke code.
//! Block boundaries use an ordered start-index: a split never relabels a tail.
//! Reverse edges are intrusive and live, so replacing one edge touches its two
//! endpoints rather than rescanning the graph or leaving tombstones.
use crate::{
    cache::{RelImage, SpanHandle, SpanIndex},
    rule::Rule,
    x86::Instruction,
};

use std::collections::BTreeMap;
pub type NodeId = u32;
const NONE: u32 = u32::MAX;
const LIMIT: usize = 65536;
const REGION_LIMIT: usize = 128;
#[derive(Default, Clone, Copy, Debug)]
pub struct Work {
    pub admitted: u64,
    pub splits: u64,
    pub split_nodes: u64,
    pub edge_updates: u64,
    pub build_nodes: u64,
    pub build_edges: u64,
    pub plans: u64,
    pub emitted_nodes: u64,
    pub handoffs: u64,
}
#[derive(Clone, Copy)]
struct Node {
    pc: u64,
    rule: Rule,
    dependency: SpanHandle,
    edges: [Edge;2],
    incoming: u32,
    entry_hits: u64,
    owner: u64,
    requested: bool,
    mark: u64,
    position: u32,
}
#[derive(Clone, Copy)]
struct Block {
    first: u32,
    end: u32,
}
#[derive(Clone, Copy)]
struct Edge {
    target: u32,
    previous: u32,
    next: u32,
    count: u64,
}
impl Default for Edge {
    fn default() -> Self {
        Self {
            target: NONE,
            previous: NONE,
            next: NONE,
            count: 0,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitKind {
    Cold,
    Handoff,
    SideEffect,
    ReadGuard,
    Budget,
}
/// All observable exits materialize the same complete architectural state. The
/// retired count is dynamic; no static block length is substituted at an exit.
#[derive(Clone, Copy, Debug)]
pub struct Exit {
    pub pc: u64,
    pub kind: ExitKind,
}
#[derive(Clone, Copy, Debug)]
pub enum Target {
    Inside(u32),
    Outside(Exit),
}
#[derive(Clone, Copy, Debug)]
pub struct Operation {
    pub pc: u64,
    pub rule: Rule,
    pub taken: Target,
    pub fallthrough: Target,
}
#[derive(Clone, Debug)]
pub struct Plan {
    pub entry: u64,
    pub operations: Vec<Operation>,
    pub dependencies: Vec<SpanHandle>,
    pub handoffs: usize,
}
// One-block and small graphs use an inline predecessor set. In particular
// the first executed instruction does not invoke B-tree allocation or code.
const INLINE_BOUNDARIES: usize = 16;
#[derive(Default)]
struct BlockBoundaries {
    // Admissions append increasing IDs. Middle splits never move that log.
    inline: crate::inline::InlineBuf<(u32,u32),INLINE_BOUNDARIES>,
    tree: Option<BTreeMap<u32,u32>>,
}
impl BlockBoundaries {
    #[inline]
    fn append(&mut self,node:u32,block:u32) {
        debug_assert!(self.inline.last().is_none_or(|&(k,_)| k<node));
        self.inline.push((node,block));
    }
    fn insert(&mut self,node:u32,block:u32) {
        if self.inline.last().is_none_or(|&(k,_)|k<node) {self.append(node,block);return;}
        if self.inline.len()<INLINE_BOUNDARIES {
            let i=self.inline.partition_point(|&(k,_)| k<node);
            self.inline.insert(i,(node,block));
        } else {
            self.insert_middle(node,block)
        }
    }
    #[cold] #[inline(never)]
    fn insert_middle(&mut self,node:u32,block:u32) {
        let old=self.tree.get_or_insert_with(BTreeMap::new).insert(node,block);
        debug_assert!(old.is_none());
    }
    fn preceding(&self,node:u32)->Option<u32> {
        let end=self.inline.partition_point(|&(k,_)| k<=node);
        let linear=end.checked_sub(1).map(|i|self.inline[i]);
        let other=self.tree.as_ref().and_then(|t|Self::preceding_middle(t,node));
        linear.into_iter().chain(other).max_by_key(|&(k,_)|k).map(|(_,b)|b)
    }
    #[inline(never)]
    fn preceding_middle(tree:&BTreeMap<u32,u32>,node:u32)->Option<(u32,u32)> {
        tree.range(..=node).next_back().map(|(&k,&v)|(k,v))
    }
}
/// Dense instruction/block/edge arenas; the address index allocates only used
/// pages. There is no whole-image walk on admission, splitting or region build.
pub struct Graph {
    base: u64,
    by_pc: RelImage<u32>,
    nodes: crate::inline::InlineBuf<Node,16>,
    blocks: crate::inline::InlineBuf<Block,16>,
    boundaries: BlockBoundaries,
    rightmost: u32,
    previous: Option<(NodeId, u64, bool)>,
    generation: u64,
    pub work: Work,
}
impl Graph {
    pub fn new(base: u64, length: u32) -> Self {
        Self {
            base,
            by_pc: RelImage::new_adaptive(length),
            nodes: Default::default(),
            blocks: Default::default(),
            boundaries: BlockBoundaries::default(),
            rightmost: 0,
            previous: None,
            generation: 0,
            work: Work::default(),
        }
    }
    fn lookup(&self, pc: u64) -> Option<NodeId> {
        self.by_pc
            .get(u32::try_from(pc.checked_sub(self.base)?).ok()?)
    }
    #[inline]
    fn sequential(n: &Node) -> bool { n.rule.flags & crate::x86::RULE_SEQ != 0 }
    #[inline]
    fn edge(&self,i:u32)->&Edge{&self.nodes[(i>>1) as usize].edges[(i&1) as usize]}
    #[inline]
    fn edge_mut(&mut self,i:u32)->&mut Edge{&mut self.nodes[(i>>1) as usize].edges[(i&1) as usize]}
    /// Only an already-decoded instruction start can split a block. A new start
    /// inside another instruction has a distinct identity and its own block.
    /// Splitting only the graph view leaves captured byte dependencies and
    /// compiled code unchanged; a changed dependency is handled separately.
    fn split(&mut self, id: NodeId) {
        let b = self.block_at(id) as usize;
        let old = self.blocks[b];
        if id == old.first {
            return;
        }
        let tail = self.blocks.len() as u32;
        self.blocks.push(Block {
            first: id,
            end: old.end,
        });
        self.blocks[b].end = id;
        self.boundaries.insert(id, tail);
        if self.rightmost == b as u32 {
            self.rightmost = tail;
        }
        self.work.splits += 1;
    }
    fn block_at(&self, id: NodeId) -> u32 {
        self.boundaries
            .preceding(id)
            .expect("admitted instruction has a block")
    }
    #[cold] #[inline(never)]
    fn unlink(&mut self, edge: u32) {
        let old = *self.edge(edge);
        if old.target != NONE {
            if old.previous == NONE {
                self.nodes[old.target as usize].incoming = old.next;
            } else {
                self.edge_mut(old.previous).next = old.next;
            }
            if old.next != NONE {
                self.edge_mut(old.next).previous = old.previous;
            }
        }
        *self.edge_mut(edge) = Edge::default();
    }
    #[cold] #[inline(never)]
    fn branch_slot(ins:&Instruction,next:u64,pc:u64)->Option<u32>{
        match *ins {
            Instruction::Branch(_,d)|Instruction::Jump(d) if pc==next.wrapping_add(d as u64)=>Some(0),
            Instruction::Branch(..) if pc==next =>Some(1),
            _=>None
        }
    }
    #[inline(never)]
    fn connect(&mut self, from:NodeId,to:NodeId) {
        let n=&self.nodes[from as usize];
        let next=n.pc.wrapping_add(n.rule.length as u64);
        let pc=self.nodes[to as usize].pc;
        let slot=if Self::sequential(n)&&pc==next {0}
                 else {let Some(s)=Self::branch_slot(&n.rule.instruction,next,pc) else {return;};s};
        let id=2*from+slot;
        let target=self.edge(id).target;
        if target==to {
            let e=self.edge_mut(id); e.count=e.count.saturating_add(1);return;
        }
        if target!=NONE {self.unlink(id);}
        let head=self.nodes[to as usize].incoming;
        *self.edge_mut(id)=Edge{target:to,previous:NONE,next:head,count:1};
        if head!=NONE {self.edge_mut(head).previous=id;}
        self.nodes[to as usize].incoming=id;
        self.work.edge_updates+=1;
    }
    pub fn admit(&mut self,pc:u64,rule:Rule,dependency:SpanHandle)->Option<NodeId>{
        let offset=u32::try_from(pc.checked_sub(self.base)?).ok()?;
        self.admit_at(pc,offset,rule,dependency)
    }
    #[inline(never)]
    pub(crate) fn admit_at(&mut self,pc:u64,offset:u32,rule:Rule,dependency:SpanHandle)->Option<NodeId> {
        if !self.by_pc.contains_offset(offset){return None;}
        let previous = self.previous.take().filter(|(_, target, _)| *target == pc);
        let connected = previous.is_some_and(|(_, _, connected)| connected);
        let previous = previous.map(|(id, _, _)| id);
        let natural = previous.is_some_and(|id| {
            let n = &self.nodes[id as usize];
            Self::sequential(n) && n.pc.wrapping_add(n.rule.length as u64) == pc
        });
        let id = if let Some(id) = self.by_pc.get(offset) {
            self.admit_existing(id,rule,dependency,natural);
            id
        } else {
            if self.nodes.len() == LIMIT {
                return None;
            }
            let id = self.nodes.len() as u32;
            let append = previous.filter(|&prev| {
                natural && self.blocks[self.rightmost as usize].end == id && prev + 1 == id
            });
            let block = if let Some(prev) = append {
                let _ = prev;
                let b = self.rightmost;
                self.blocks[b as usize].end = id + 1;
                b
            } else {
                let b = self.blocks.len() as u32;
                self.blocks.push(Block {
                    first: id,
                    end: id + 1,
                });
                self.boundaries.append(id,b);
                self.rightmost = b;
                b
            };
            let _ = block;
            if !self.by_pc.set(offset, id) {
                return None;
            }
            self.nodes.push(Node {
                pc,
                rule,
                dependency,
                edges:[Edge::default();2],
                incoming: NONE,
                entry_hits: 0,
                owner: 0,
                requested: false,
                mark: 0,
                position: 0,
            });
            self.work.admitted += 1;
            id
        };
        if let Some(from) = previous.filter(|_| !connected) {
            self.connect(from, id);
        }
        let same_region = previous.is_some_and(|p| {
            self.nodes[p as usize].owner != 0
                && self.nodes[p as usize].owner == self.nodes[id as usize].owner
        });
        if !natural && !same_region {
            self.nodes[id as usize].entry_hits =
                self.nodes[id as usize].entry_hits.saturating_add(1);
        }
        Some(id)
    }
    #[cold] #[inline(never)]
    fn admit_existing(&mut self,id:u32,rule:Rule,dependency:SpanHandle,natural:bool){
            if self.nodes[id as usize].dependency != dependency {
                self.split(id);
                let block = self.block_at(id) as usize;
                if self.blocks[block].end > id + 1 {
                    self.split(id + 1);
                }
                self.unlink(id * 2);
                self.unlink(id * 2 + 1);
                let n = &mut self.nodes[id as usize];
                n.rule = rule;
                n.dependency = dependency;
                n.requested = false;
                n.owner = 0;
                n.entry_hits = 0;
            }
            if !natural {
                self.split(id);
            }
    }
    pub fn retired(&mut self, from: NodeId, to: u64) {
        let target = self.lookup(to);
        self.previous = Some((from, to, target.is_some()));
        if let Some(target) = target {
            self.connect(from, target);
        }
    }
    pub fn compiled_exit(&mut self, from: u64, to: u64) {
        if let Some(id) = self.lookup(from) {
            self.retired(id, to);
        } else {
            self.previous = None;
        }
    }
    pub fn compiled(&mut self, artifact: u64, plan: &Plan) {
        for op in &plan.operations {
            if let Some(id) = self.lookup(op.pc) {
                let n = &mut self.nodes[id as usize];
                if n.owner == 0 {
                    n.owner = artifact;
                    n.entry_hits = 0;
                }
            }
        }
    }
    pub fn bridge_due(&self, id: NodeId) -> bool {
        let n = &self.nodes[id as usize];
        n.entry_hits >= 512 && !n.requested
    }
    pub fn requested(&mut self, id: NodeId) {
        self.nodes[id as usize].requested = true;
    }
    pub fn node_at(&self, pc: u64) -> Option<NodeId> {
        self.lookup(pc)
    }
    // Candidate recognition is bounded to six already executed, connected,
    // still authorized instructions. In particular it does not fetch code past
    // a branch or introduce new promotion events into the resident hot path.
    fn byte_copy_plan(
        &self,
        first: NodeId,
        index: &SpanIndex,
        ready: &mut impl FnMut(u64) -> bool,
    ) -> Option<Plan> {
        use crate::x86::{Alu, Operand, Width};
        let mut id = first;
        let entry = self.nodes[id as usize].pc;
        if !matches!(
            self.nodes[id as usize].rule.instruction,
            Instruction::Alu(
                Alu::Add,
                Width::Qword,
                Operand::Register(_),
                Operand::Immediate(1)
            )
        ) {
            return None;
        }
        let first_node = self.nodes[id as usize];
        let mut ops = [Operation {
            pc: entry,
            rule: first_node.rule,
            taken: Target::Inside(0),
            fallthrough: Target::Inside(0),
        }; 6];
        let mut deps = [first_node.dependency; 6];
        for i in 0..6 {
            let n = self.nodes[id as usize];
            if index.get(n.dependency).is_none() {
                return None;
            }
            let next = n.pc.checked_add(u64::from(n.rule.length))?;
            let edge = self.nodes[id as usize].edges[0];
            if edge.target == NONE || edge.count == 0 {
                return None;
            }
            let taken = if i < 5 {
                Target::Inside(i + 1)
            } else {
                Target::Inside(0)
            };
            let fallthrough = if i < 5 {
                taken
            } else {
                Target::Outside(Exit {
                    pc: next,
                    kind: ExitKind::Cold,
                })
            };
            if i < 5 && self.nodes[edge.target as usize].pc != next
                || i == 5 && edge.target != first
            {
                return None;
            }
            ops[i as usize] = Operation {
                pc: n.pc,
                rule: n.rule,
                taken,
                fallthrough,
            };
            deps[i as usize] = n.dependency;
            id = edge.target;
        }
        crate::tier::byte_copy::ByteCopy::from_operations(&ops)?;
        if ops[1..].iter().any(|op| ready(op.pc)) {
            return None;
        }
        let Target::Outside(ref mut exit) = ops[5].fallthrough else {
            unreachable!()
        };
        let handoffs = usize::from(ready(exit.pc));
        if handoffs != 0 {
            exit.kind = ExitKind::Handoff;
        }
        Some(Plan {
            entry,
            operations: ops.to_vec(),
            dependencies: deps.to_vec(),
            handoffs,
        })
    }
    /// Follow only observed, admitted, supported edges. Existing entry slots are
    /// symbolic boundaries, never copied function pointers. Work is proportional
    /// to the bounded reached subgraph, not all previous instructions or regions.
    pub fn plan(
        &mut self,
        entry: u64,
        index: &SpanIndex,
        mut entry_ready: impl FnMut(u64) -> bool,
    ) -> Option<Plan> {
        let first = self.lookup(entry)?;
        if let Some(copy) = self.byte_copy_plan(first, index, &mut entry_ready) {
            self.work.build_nodes += 6;
            self.work.build_edges += 7;
            self.work.plans += 1;
            self.work.emitted_nodes += 6;
            self.work.handoffs += copy.handoffs as u64;
            return Some(copy);
        }
        if !crate::tier::supported(self.nodes[first as usize].rule.instruction) {
            return None;
        }
        self.generation = self.generation.checked_add(1)?;
        let generation = self.generation;
        self.nodes[first as usize].mark = generation;
        self.nodes[first as usize].position = 0;
        let mut queue = vec![first];
        let mut operations = Vec::new();
        let mut dependencies = Vec::new();
        let mut handoffs = 0;
        let mut at = 0;
        while at < queue.len() {
            let id = queue[at];
            let node = self.nodes[id as usize];
            if index.get(node.dependency).is_none() {
                return None;
            }
            self.work.build_nodes += 1;
            let next = node.pc.wrapping_add(node.rule.length as u64);
            let mut targets = [Target::Outside(Exit {
                pc: next,
                kind: ExitKind::Cold,
            }); 2];
            let count = if matches!(node.rule.instruction, Instruction::Branch(_, _)) {
                2
            } else {
                1
            };
            for (side, target) in targets.iter_mut().enumerate().take(count) {
                let pc = match (node.rule.instruction, side) {
                    (Instruction::Branch(_, d) | Instruction::Jump(d), 0) => {
                        next.wrapping_add(d as u64)
                    }
                    _ => next,
                };
                self.work.build_edges += 1;
                *target = Target::Outside(Exit {
                    pc,
                    kind: ExitKind::Cold,
                });
                if pc != entry && entry_ready(pc) {
                    *target = Target::Outside(Exit {
                        pc,
                        kind: ExitKind::Handoff,
                    });
                    handoffs += 1;
                    continue;
                }
                let edge = self.nodes[id as usize].edges[side];
                if edge.target == NONE || edge.count == 0 {
                    continue;
                }
                let target_node = self.nodes[edge.target as usize];
                if target_node.pc != pc || index.get(target_node.dependency).is_none() {
                    continue;
                }
                if !crate::tier::supported(target_node.rule.instruction) {
                    *target = Target::Outside(Exit {
                        pc,
                        kind: ExitKind::SideEffect,
                    });
                    continue;
                }
                if target_node.mark != generation {
                    if queue.len() == REGION_LIMIT {
                        continue;
                    }
                    let n = &mut self.nodes[edge.target as usize];
                    n.mark = generation;
                    n.position = queue.len() as u32;
                    queue.push(edge.target);
                }
                *target = Target::Inside(self.nodes[edge.target as usize].position);
            }
            operations.push(Operation {
                pc: node.pc,
                rule: node.rule,
                taken: targets[0],
                fallthrough: targets[1],
            });
            dependencies.push(node.dependency);
            at += 1;
        }
        self.work.plans += 1;
        self.work.emitted_nodes += operations.len() as u64;
        self.work.handoffs += handoffs as u64;
        Some(Plan {
            entry,
            operations,
            dependencies,
            handoffs,
        })
    }
}

#[cfg(test)]
mod tests {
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
}
