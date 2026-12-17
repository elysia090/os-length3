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
// The open graph walk and its portable reader share a work budget.
// An owner-proved linear lap is neither: every live start has its own
// dependency, and no cold successor is explored to form it.
pub(crate) const REGION_LIMIT: usize = 128;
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
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn dependency_at(&self, id: NodeId, pc: u64) -> Option<SpanHandle> {
        let node = self.nodes.get(id as usize)?;
        (node.pc == pc).then_some(node.dependency)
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
    /// An actual first return supplies a possible decrement and its width.
    /// This bound earns a proof attempt only, not any right to compile.
    pub(crate) fn returned_countdown(&self, head: u64, branch: u64, cpu: &crate::cpu::Cpu) -> Option<u64> {
        use crate::x86::{Alu, Operand};
        let first = self.lookup(head)?;
        let last = self.lookup(branch)?;
        if first >= last || !matches!(self.nodes[last as usize].rule.instruction, Instruction::Branch(5, _)) {
            return None;
        }
        let dec = &self.nodes[last as usize - 1];
        if dec.edges[0].target != last || dec.pc.checked_add(u64::from(dec.rule.length))? != branch {
            return None;
        }
        let (width, register) = match dec.rule.instruction {
            Instruction::Alu(Alu::Dec, w, Operand::Register(r), _)
            | Instruction::Alu(Alu::Sub, w, Operand::Register(r), Operand::Immediate(1)) => (w, r),
            _ => return None,
        };
        // DEC and its branch lie on every returning path if the later proof
        // succeeds. A side exit or bypass may still defeat that proof.
        Some(cpu.read(register, width).saturating_sub(1).saturating_mul(2))
    }

    /// A complete countdown has a single decrement and no early exits.
    /// The graph is only a scheduling hint: preparation still resolves and
    /// authorizes each exact start in the current owner.
    pub(crate) fn countdown_work(
        &self,
        head: u64,
        branch: u64,
        cpu: &crate::cpu::Cpu,
    ) -> Option<(u64, bool)> {
        use crate::x86::{Alu, Operand};
        let first = self.lookup(head)?;
        let last = self.lookup(branch)?;
        if self.nodes.len() > u64::BITS as usize || first >= last
            || !matches!(self.nodes[last as usize].rule.instruction, Instruction::Branch(5, _))
        {
            return None;
        }
        let dec = &self.nodes[last as usize - 1];
        if dec.edges[0].target != last || dec.pc + u64::from(dec.rule.length) != branch {
            return None;
        }
        let (width, reg) = match dec.rule.instruction {
            Instruction::Alu(Alu::Dec, w, Operand::Register(r), _)
            | Instruction::Alu(Alu::Sub, w, Operand::Register(r), Operand::Immediate(1)) => (w, r),
            _ => return None,
        };
        // The first lap can be much longer than every later lap. Charge
        // only the shortest path to the decrement, including DEC and JNZ.
        // Visit each observed start once, including longer alternate arms:
        // every edge must advance to the same decrement, with no rewrite
        // of even a subregister of the counter along the way.
        let mut frontier = 1u64 << first;
        let mut seen = 0u64;
        let mut distance = 2u64;
        let mut complete = true;
        let mut shortest = 0u64;
        while frontier != 0 {
            let mut layer = frontier;
            seen |= layer;
            frontier = 0;
            while layer != 0 {
                let id = layer.trailing_zeros();
                layer &= layer - 1;
                if id == last - 1 {
                    shortest = distance;
                    continue;
                }
                let n = &self.nodes[id as usize];
                let next = n.pc.wrapping_add(u64::from(n.rule.length));
                let mut edge = |pc| {
                    if pc <= n.pc || pc > dec.pc {
                        return None;
                    }
                    if let Some(target) = self.lookup(pc) {
                        frontier |= 1u64 << target;
                    } else {
                        complete = false;
                    }
                    Some(())
                };
                match n.rule.instruction {
                    // Keep an explicit independent placement boundary.
                    Instruction::Jump(0) => return None,
                    Instruction::Branch(_, d) | Instruction::Jump(d) => {
                        edge(next.wrapping_add(d as u64))?;
                        if matches!(n.rule.instruction, Instruction::Jump(_)) {
                            continue;
                        }
                    }
                    Instruction::Alu(Alu::Compare | Alu::Test, ..) => {}
                    Instruction::Mov(_, Operand::Register(r), _) | Instruction::Lea(_, r, _)
                    | Instruction::Alu(_, _, Operand::Register(r), _) if r.index == reg.index => {
                        return None;
                    }
                    _ => {}
                }
                edge(next)?;
            }
            frontier &= !seen;
            distance += 1;
        }
        // The exiting lap contributes no return to the ordinary hot counter.
        let returns = cpu.read(reg, width).saturating_sub(1);
        Some((returns.saturating_mul(shortest), complete))
    }
    pub fn node_at(&self, pc: u64) -> Option<NodeId> {
        self.lookup(pc)
    }
    // Candidate recognition is bounded to six already executed, connected,
    // still authorized instructions. A forecast only advances the existing
    // copy promotion; it never admits an unseen instruction.
    #[inline(never)]
    fn copy_plan(
        &mut self,
        first: NodeId,
        index: &SpanIndex,
        ready: &mut dyn FnMut(u64) -> bool,
        allow_local: bool,
        sustained: Option<&dyn Fn(crate::tier::word_copy::WordCopy) -> bool>,
    ) -> Option<Plan> {
        use crate::x86::{Alu, Operand, Width};
        let mut id = first;
        let entry = self.nodes[id as usize].pc;
        let word = match self.nodes[id as usize].rule.instruction {
            Instruction::Alu(Alu::Add, Width::Qword, Operand::Register(_), Operand::Immediate(1))
                if sustained.is_none() => false,
            Instruction::Mov(Width::Qword, Operand::Register(_), Operand::Memory(_)) if allow_local => true,
            _ => return None,
        };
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
        if word {
            let shape = crate::tier::word_copy::WordCopy::recognize(&ops)?;
            if sustained.is_some_and(|admit| !admit(shape) || ready(entry)) {
                return None;
            }
        } else {
            crate::tier::byte_copy::ByteCopy::from_operations(&ops)?;
        }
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
        self.work.build_nodes += 6;
        self.work.build_edges += 7;
        self.work.plans += 1;
        self.work.emitted_nodes += 6;
        self.work.handoffs += handoffs as u64;
        Some(Plan {
            entry,
            operations: ops.to_vec(),
            dependencies: deps.to_vec(),
            handoffs,
        })
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn observed_word_copy(
        &mut self,
        entry: u64,
        index: &SpanIndex,
        mut ready: impl FnMut(u64) -> bool,
        sustained: impl Fn(crate::tier::word_copy::WordCopy) -> bool,
    ) -> Option<Plan> {
        self.copy_plan(self.lookup(entry)?, index, &mut ready, true, Some(&sustained))
    }

    /// Follow only observed, admitted, supported edges. Existing entry slots are
    /// symbolic boundaries, never copied function pointers. Work is proportional
    /// to the bounded reached subgraph, not all previous instructions or regions.
    /// Build a portable plan from observed edges. An unobserved entry has no plan.
    ///
    /// ```
    /// use sods::{cache::SpanIndex, region::Graph};
    /// let mut graph = Graph::new(0, 1);
    /// assert!(graph.plan(0, &SpanIndex::new(1), |_| false).is_none());
    /// ```
    pub fn plan(
        &mut self,
        entry: u64,
        index: &SpanIndex,
        entry_ready: impl FnMut(u64) -> bool,
    ) -> Option<Plan> {
        self.plan_with_local(entry, index, false, entry_ready)
    }

    #[inline(never)]
    pub(crate) fn plan_with_local(
        &mut self,
        entry: u64,
        index: &SpanIndex,
        allow_local: bool,
        entry_ready: impl FnMut(u64) -> bool,
    ) -> Option<Plan> {
        self.walk_seen_edges(entry, index, allow_local, None, entry_ready)
    }

    // An actually observed register lap is a single chain, not an open BFS.
    // Strictly increasing PCs and live, unique graph nodes bound its length.
    // A handoff, unresolved edge, or different closing branch invalidates the
    // entire certificate. The untaken exit grants no authority for its target.
    pub(crate) fn observed_register_lap(
        &mut self,
        entry: u64,
        backedge: u64,
        index: &SpanIndex,
        allow_local: bool,
        entry_ready: impl FnMut(u64) -> bool,
    ) -> Option<Plan> {
        self.walk_seen_edges(entry, index, allow_local, Some(backedge), entry_ready)
    }

    #[inline(never)]
    fn walk_seen_edges(
        &mut self,
        entry: u64,
        index: &SpanIndex,
        allow_local: bool,
        closing: Option<u64>,
        mut entry_ready: impl FnMut(u64) -> bool,
    ) -> Option<Plan> {
        let first = self.lookup(entry)?;
        if closing.is_none()
            && let Some(copy) = self.copy_plan(first, index, &mut entry_ready, allow_local, None)
        {
            return Some(copy);
        }
        // Owner-local plans only reuse admitted starts. Every reached
        // dependency is checked below and the resulting loop must close.
        let head = self.nodes[first as usize].rule.instruction;
        let mut local = allow_local && crate::tier::owner_local_instruction(head);
        if !local && !crate::tier::supported(head) {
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
            if let Some(end) = closing
                && (index.pc(node.dependency) != Some(node.pc)
                    || !(crate::tier::register_only(node.rule.instruction)
                        || local && crate::tier::owner_local_instruction(node.rule.instruction))
                    || node.pc > end
                    || (node.pc == end) != matches!(node.rule.instruction, Instruction::Branch(..)))
            {
                return None;
            }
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
                if let Some(end) = closing {
                    if side != 0 {
                        continue;
                    }
                    if node.pc == end {
                        if pc != entry {
                            return None;
                        }
                    } else if next <= node.pc || pc < next || pc > end {
                        return None;
                    }
                }
                if pc != entry && entry_ready(pc) {
                    if closing.is_some() {
                        return None;
                    }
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
                let insn = target_node.rule.instruction;
                if !crate::tier::supported(insn) {
                    // A closed chain may start with padding. A later vector
                    // operation still needs a proof over the entire chain.
                    if (local || closing.is_some() && allow_local)
                        && crate::tier::owner_local_instruction(insn)
                    {
                        local = true;
                    } else {
                        *target = Target::Outside(Exit { pc, kind: ExitKind::SideEffect });
                        continue;
                    }
                }
                if target_node.mark != generation {
                    if closing.is_none() && queue.len() == REGION_LIMIT {
                        continue;
                    }
                    let n = &mut self.nodes[edge.target as usize];
                    n.mark = generation;
                    n.position = queue.len() as u32;
                    queue.push(edge.target);
                }
                *target = Target::Inside(self.nodes[edge.target as usize].position);
            }
            if closing.is_some() && !matches!(targets[0], Target::Inside(_)) {
                return None;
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
        // Only a proved FP/packed countdown can use a local closed walk.
        // General vector control flow retains the open graph's work bound.
        if local && (closing.is_some() || !crate::tier::xmm_loop::closed(&operations))
            && crate::tier::fp_tape::Shape::recognize(&operations).is_none() {
            return None;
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
#[path = "../../test/unit/compiler/region.rs"]
mod tests;
