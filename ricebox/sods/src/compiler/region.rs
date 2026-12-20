//! Observed control flow and immutable compilation plans.
//!
//! Each observed start stores its own boundary bit and up to two static
//! successors. An edge exists exactly when its target has been observed.
//! Only the placement handle and the memory owner confer execution rights.
use crate::{
    cache::{IdImage, SpanHandle, SpanIndex},
    cpu::step::Step,
    rule::Rule,
    x86::Instruction,
};

pub type NodeId = u32;
const NONE: u32 = u32::MAX;
use crate::limits::START_LIMIT;
// Keep the portable format bounded independently of local observation.
// An owner-proved linear lap is neither: every live start has its own
// dependency, and no cold successor is explored to form it.
pub(crate) const REGION_LIMIT: usize = 128;
pub(crate) const OBSERVED_LIMIT: usize = 512;
// Earn work in groups, with no credit for instructions outside the grant.
pub(crate) const WORK_CHUNK: u32 = 16;
#[derive(Default, Clone, Copy, Debug)]
pub struct Work {
    #[cfg(test)]
    pub(crate) followed: u64,
    #[cfg(test)]
    pub(crate) groups: u64,
    #[cfg(test)]
    pub(crate) stream_lookups: u64,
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
#[derive(Clone, Copy, PartialEq, Eq)]
enum Request {
    Open,
    Waiting,
    Offered,
}

#[derive(Clone, Copy)]
struct Node {
    pc: u64,
    linear: bool,
    chainable: bool,
    dependency: SpanHandle,
    stamp: Stamp,
    stream_bytes: u8,
    block_start: bool,
    // Chainable with no binding at this address. A fresh graph must
    // discover any existing binding on the first attempted transfer.
    open: bool,
    edges: [NodeId; 2],
    // A dynamic target is an observation, never a static successor.
    dynamic_to: NodeId,
    repeated_target: bool,
    // Saturation above the largest threshold cannot change an admission.
    entry_work: u16,
    owner: u64,
    request: Request,
    watched: bool,
    mark: u64,
    position: u16,
}
// The queue visits each start at most once. Even an uncapped closed
// walk fits because its largest zero-based index is START_LIMIT - 1.
const _: () = assert!(START_LIMIT - 1 <= u16::MAX as usize);
const _: () = assert!(crate::hot::COLD_WORK <= u16::MAX as u64);

impl Node {
    // A known interior entry can reuse its owner. A new root pays for
    // planning with the same work threshold as ordinary loop observation.
    fn entry_threshold(&self) -> u16 {
        if self.owner != 0 { 512 } else { crate::hot::COLD_WORK as u16 }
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
impl Plan {
    pub(crate) fn returns_to_entry(&self) -> bool {
        self.operations.iter().any(|op| {
            matches!(op.taken, Target::Inside(0)) || matches!(op.fallthrough, Target::Inside(0))
        })
    }

    /// An internal edge can cross the current instruction ordinal. A
    /// straight prefix has at most operations.len() retirements per call.
    pub(crate) fn has_backedge(&self) -> bool {
        self.operations.iter().enumerate().any(|(i, op)| {
            [op.taken, op.fallthrough].iter()
                .any(|edge| matches!(edge, Target::Inside(j) if *j as usize <= i))
        })
    }
}

/// The actual edge is local to one retirement. Only a dispatch boundary
/// needs to save it for the next admission. An ID never grants execution.
#[derive(Clone, Copy)]
pub(crate) struct Reached {
    from: NodeId,
    pc: u64,
    target: Option<NodeId>,
}

/// An active execution grant is valid until either owner changes. A fetch
/// carries the epoch from *before* the fetch and the resulting placement
/// revision. The fetch itself may have changed the epoch.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    pub(crate) epoch: u64,
    pub(crate) revision: u64,
}

impl Stamp {
    #[inline]
    pub(crate) fn current(memory: &crate::memory::Memory, index: &SpanIndex) -> Self {
        Self { epoch: memory.code_epoch(), revision: index.revision() }
    }
}

/// Bit i joins i to i+1. Only an actual, admitted fallthrough sets a bit.
/// When both decodes live in one placement, granting the first grants both.
/// Otherwise the join expires with either owner. A new entry or replacement
/// cuts the exact link, including one crossing a word boundary.
#[derive(Default, Clone, Copy)]
struct Links {
    visits: u8,
    shared: u64,
    checked: u64,
    stamp: Stamp,
}

impl Links {
    #[inline]
    fn mask(&self, now: Stamp) -> u64 {
        self.shared | if self.stamp == now { self.checked } else { 0 }
    }

    fn cut(&mut self, bit: u32) {
        let keep = !(1u64 << bit);
        self.shared &= keep;
        self.checked &= keep;
    }

    #[inline]
    fn join(&mut self, bit: u32, now: Stamp, shared: bool) {
        if shared {
            self.shared |= 1u64 << bit;
        } else {
            if self.stamp != now {
                self.checked = 0;
                self.stamp = now;
            }
            self.checked |= 1u64 << bit;
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Row {
    pub pc: u64,
    pub rule: Rule,
    pub step: Step,
}

impl Row {
    fn next(&self) -> u64 { self.pc.wrapping_add(self.rule.length.into()) }

    pub(crate) fn new(pc: u64, rule: Rule) -> Self {
        Self { pc, rule, step: Step::new(pc, &rule) }
    }
}

/// IDs are stable until the next observation cycle. No operation needs the head of
/// a block or a list of its predecessors.
pub struct Graph {
    base: u64,
    by_pc: IdImage,
    // A window switch moves only a vector header. Edges keep integer
    // indices across growth, including the first sixteen observations.
    nodes: Vec<Node>,
    // The executable column has exactly the same lifetime and indices as nodes.
    // It carries no authority to execute a successor.
    rows: Vec<Row>,
    links: Vec<Links>,
    previous: Option<Reached>,
    waiting: std::collections::BTreeMap<(NodeId, usize), std::collections::BTreeSet<NodeId>>,
    generation: u64,
    pub work: Work,
}
impl Graph {
    pub fn new(base: u64, length: u32) -> Self {
        Self {
            base,
            by_pc: IdImage::new(length),
            nodes: Default::default(),
            rows: Default::default(),
            links: Vec::new(),
            previous: None,
            waiting: Default::default(),
            generation: 0,
            work: Work::default(),
        }
    }
    /// Observed edges and past promotion attempts describe this address
    /// range. Only the pending transition belongs to a continuous run.
    /// No execution or compilation rights are stored in this history.
    pub(crate) fn leave(&mut self) {
        self.previous = None;
    }

    /// The edge and the address table name the same node. Neither grants
    /// access to the bytes. Resolve once and keep the identity for admission.
    #[inline]
    pub(crate) fn locate(&self, pc: u64, offset: u32) -> Option<NodeId> {
        self.previous.filter(|e| e.pc == pc).and_then(|e| e.target)
            .or_else(|| self.by_pc.get(offset))
    }

    #[inline]
    pub(crate) fn observed(&self, id: NodeId) -> (Rule, SpanHandle) {
        let n = &self.nodes[id as usize];
        (self.rows[id as usize].rule, n.dependency)
    }

    fn lookup(&self, pc: u64) -> Option<NodeId> {
        self.by_pc
            .get(u32::try_from(pc.checked_sub(self.base)?).ok()?)
    }

    #[inline]
    /// Blocks only split. Setting a bit preserves every other identity
    /// and the dependencies already captured by compiled plans.
    fn split(&mut self, id: NodeId) {
        if let Some(node) = self.nodes.get_mut(id as usize) && !node.block_start {
            node.block_start = true;
            self.work.splits += 1;
        }
    }

    /// Keep dynamic predictions separate from proved, static successors.
    #[inline(never)]
    fn connect(&mut self, from: NodeId, to: NodeId) {
        let node = &self.nodes[from as usize];
        let next = self.rows[from as usize].next();
        let pc = self.nodes[to as usize].pc;
        let slot = match self.rows[from as usize].rule.instruction {
            Instruction::Return(_) | Instruction::Indirect(..) => {
                let source = &mut self.nodes[from as usize];
                source.repeated_target = source.dynamic_to == to;
                source.dynamic_to = to;
                return;
            }
            Instruction::Branch(_, d) | Instruction::Jump(d) | Instruction::Call(d)
                if pc == next.wrapping_add(d as u64) => 0,
            Instruction::Branch(..) if pc == next => 1,
            _ if node.linear && pc == next => 0,
            _ => return,
        };
        let edge = &mut self.nodes[from as usize].edges[slot];
        if *edge != to {
            *edge = to;
            self.work.edge_updates += 1;
            if self.nodes[from as usize].watched && let Some(roots) = self.waiting.remove(&(from, slot)) {
                for root in roots {
                    let node = &mut self.nodes[root as usize];
                    if node.request == Request::Waiting {
                        node.request = Request::Open;
                    }
                }
            }
        }
    }

    /// A word survives only if repeated admissions paid for copying,
    /// reindexing and repairing its 64 rows. Limit this to one word in
    /// sixteen. Keep allocations, but never transfer promotion credit.
    #[cold]
    pub(crate) fn renew(&mut self) {
        let mut base = vec![NONE; self.links.len()];
        let mut kept = 0;
        self.previous = None;
        self.waiting.clear();
        self.by_pc = IdImage::new(self.by_pc.extent());
        for (i, slot) in base.iter_mut().enumerate() {
            let mut word = self.links[i];
            if word.visits != u8::MAX || (i + 1) * 64 > self.nodes.len() { continue; }
            word.visits = 0;
            word.cut(63);
            self.links[kept / 64] = word;
            self.nodes.copy_within(i * 64..(i + 1) * 64, kept);
            self.rows.copy_within(i * 64..(i + 1) * 64, kept);
            *slot = kept as u32;
            kept += 64;
            if kept >= START_LIMIT / 16 { break; }
        }
        self.nodes.truncate(kept);
        self.rows.truncate(kept);
        self.links.truncate(kept / 64);
        let remap = |id: NodeId| {
            if id == NONE { return NONE; }
            let start = base[id as usize / 64];
            if start == NONE { NONE } else { start + id % 64 }
        };
        for (i, node) in self.nodes.iter_mut().enumerate() {
            self.by_pc.set((node.pc - self.base) as u32, i as u32);
            node.block_start |= i % 64 == 0;
            node.entry_work = 0;
            node.request = Request::Open;
            node.watched = false;
            node.edges = node.edges.map(remap);
            node.dynamic_to = remap(node.dynamic_to);
            node.repeated_target &= node.dynamic_to != NONE;
        }
    }

    pub fn admit(&mut self, pc: u64, rule: Rule, dependency: SpanHandle) -> Option<NodeId> {
        let offset = u32::try_from(pc.checked_sub(self.base)?).ok()?;
        self.admit_at(pc, offset, rule, dependency, Stamp::default())
    }

    pub(crate) fn admit_at(
        &mut self, pc: u64, offset: u32, rule: Rule, dependency: SpanHandle, stamp: Stamp,
    ) -> Option<NodeId> {
        let found = self.locate(pc, offset);
        self.admit_located(pc, offset, found, rule, dependency, stamp)
    }

    #[inline(never)]
    pub(crate) fn admit_located(
        &mut self, pc: u64, offset: u32, found: Option<NodeId>,
        rule: Rule, dependency: SpanHandle, stamp: Stamp,
    ) -> Option<NodeId> {
        if !self.by_pc.contains_offset(offset) {
            return None;
        }
        debug_assert_eq!(found, self.by_pc.get(offset));
        let edge = self.previous.take().filter(|e| e.pc == pc);
        let known = edge.and_then(|e| e.target);
        let previous = edge.map(|e| e.from);
        let natural = previous.is_some_and(|id| {
            let n = &self.nodes[id as usize];
            // An instruction that ends its grant always hands off. Even
            // its fallthrough must earn entry work and start a new block.
            n.linear && n.chainable && self.rows[id as usize].next() == pc
        });
        // A deferred transfer can still identify the reached address. Always
        // install the dependency returned by the current fetch.
        let id = if let Some(id) = found {
            let word = &mut self.links[id as usize / 64];
            word.visits = word.visits.saturating_add(1);
            self.admit_existing(id, rule, dependency, natural);
            self.nodes[id as usize].stamp = stamp;
            id
        } else {
            if self.nodes.len() == START_LIMIT {
                return None;
            }
            let id = self.nodes.len() as u32;
            let append = natural && previous == id.checked_sub(1);
            if !self.by_pc.set(offset, id) {
                return None;
            }
            if id.is_multiple_of(64) {
                self.links.push(Links::default());
            }
            self.rows.push(Row::new(pc, rule));
            self.nodes.push(Node {
                pc,
                linear: rule.flags & crate::x86::RULE_SEQ != 0,
                chainable: rule.can_chain(),
                dependency,
                stamp,
                stream_bytes: 0,
                block_start: !append,
                open: false,
                edges: [NONE; 2],
                dynamic_to: NONE,
                repeated_target: false,
                entry_work: 0,
                owner: 0,
                request: Request::Open,
                watched: false,
                mark: 0,
                position: 0,
            });
            self.work.admitted += 1;
            id
        };
        if let Some(from) = previous.filter(|_| known.is_none()) {
            self.connect(from, id);
        }
        let same_region = previous.is_some_and(|p| {
            self.nodes[p as usize].owner != 0
                && self.nodes[p as usize].owner == self.nodes[id as usize].owner
        });
        if !natural && !same_region {
            self.nodes[id as usize].entry_work =
                self.nodes[id as usize].entry_work.saturating_add(1);
        }
        Some(id)
    }

    fn admit_existing(&mut self, id: NodeId, rule: Rule, dependency: SpanHandle, natural: bool) {
        if self.nodes[id as usize].dependency != dependency {
            // Isolate a replaced instruction. Incoming edges still name
            // this address, but its old successors are no longer evidence.
            self.split(id);
            self.split(id + 1);
            if id != 0 { self.cut(id - 1); }
            self.cut(id);
            let n = &mut self.nodes[id as usize];
            n.linear = rule.flags & crate::x86::RULE_SEQ != 0;
            n.chainable = rule.can_chain();
            self.rows[id as usize] = Row::new(n.pc, rule);
            n.stream_bytes = 0;
            n.open = false;
            n.dependency = dependency;
            n.edges = [NONE; 2];
            n.dynamic_to = NONE;
            n.repeated_target = false;
            n.request = Request::Open;
            n.owner = 0;
            n.entry_work = 0;
        } else if !natural {
            self.split(id);
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn dependency_at(&self, id: NodeId, pc: u64) -> Option<SpanHandle> {
        let node = self.nodes.get(id as usize)?;
        (node.pc == pc).then_some(node.dependency)
    }

    pub fn retired(&mut self, from: NodeId, to: u64) {
        self.previous = Some(self.reach(from, to, &mut None));
    }

    // A completed group can suggest an earlier check on the next entry.
    // The length is only a hint. Neither addresses nor grants are cached.
    pub(crate) fn remember_stream(&mut self, first: u64, last: u64) {
        #[cfg(test)]
        { self.work.groups += 1; }
        if let Some(id) = self.lookup(first) {
            if id != 0 { self.cut(id - 1); }
            self.nodes[id as usize].stream_bytes = u8::try_from(last-first).unwrap_or(0);
        }
    }

    /// Generated exits and system operations report only the actual PC.
    #[inline]
    pub(crate) fn reach(
        &mut self, from: NodeId, pc: u64, stream: &mut Option<(u64, u64)>,
    ) -> Reached {
        let arms = self.nodes[from as usize].edges;
        let id = arms.into_iter().find(|&id| id != NONE && self.nodes[id as usize].pc == pc);
        self.select(from, pc, id.unwrap_or(NONE), stream)
    }

    /// An ordinary step already selected its static arm. The PC still
    /// has to match any predicted indirect destination.
    #[inline(always)]
    pub(crate) fn reach_arm(
        &mut self, from: NodeId, pc: u64, fallthrough: bool, stream: &mut Option<(u64, u64)>,
    ) -> Reached {
        let id = self.nodes[from as usize].edges[usize::from(fallthrough)];
        self.select(from, pc, id, stream)
    }

    #[inline(always)]
    fn select(
        &mut self, from: NodeId, pc: u64, id: NodeId, stream: &mut Option<(u64, u64)>,
    ) -> Reached {
        let nodes = self.nodes.as_mut_slice();
        if id != NONE {
            let target = &mut nodes[id as usize];
            debug_assert_eq!(target.pc, pc);
            if target.stream_bytes != 0 {
                let len = std::mem::take(&mut target.stream_bytes);
                *stream = Some((pc, pc + u64::from(len)));
            }
            return Reached { from, pc, target: Some(id) };
        }
        // Repeated dynamic transfers still compare the actual destination.
        // They never create a static edge or grant execution permission.
        let id = nodes[from as usize].dynamic_to;
        if id != NONE && nodes[id as usize].pc == pc {
            nodes[from as usize].repeated_target = true;
            return Reached { from, pc, target: Some(id) };
        }
        self.connect_reached(from, pc)
    }

    #[inline(never)]
    fn connect_reached(&mut self, from: NodeId, pc: u64) -> Reached {
        let target = self.lookup(pc);
        if let Some(id) = target {
            self.connect(from, id);
        }
        Reached { from, pc, target }
    }

    pub(crate) fn defer(&mut self, edge: Reached) {
        self.previous = Some(edge);
    }

    /// The first start was fetched by the caller. Reuse its stamp only
    /// when the fetch and any preparation left both owners unchanged.
    #[inline]
    pub(crate) fn stamp(&self, at: NodeId) -> Stamp {
        self.nodes[at as usize].stamp
    }

    /// The caller has already earned the first start. Find the first
    /// unjoined edge with a word operation. Never look ahead past the
    /// deadline or more than one planning window, even on an early fault.
    #[inline]
    pub(crate) fn end(&self, start: NodeId, now: Stamp, remaining: u32) -> NodeId {
        let limit = start + (remaining - 1).min(OBSERVED_LIMIT as u32);
        let mut at = start;
        loop {
            let shift = at % 64;
            let bits = self.links[at as usize / 64].mask(now);
            let count = (bits >> shift).trailing_ones();
            at += count;
            if at >= limit || count != 64 - shift {
                return at.min(limit);
            }
        }
    }

    fn cut(&mut self, from: NodeId) {
        self.links[from as usize / 64].cut(from % 64);
    }

    /// Resolve a previously unseen or expired destination. A failed
    /// permission check never fetches the next instruction speculatively.
    #[inline(never)]
    fn open(
        target: &mut Node, now: Stamp, index: &SpanIndex,
        fetched: impl FnOnce(SpanHandle, u64) -> bool, compiled: impl FnOnce() -> bool,
    ) -> Option<()> {
        if !target.chainable {
            return None;
        }
        if target.stamp.epoch == now.epoch {
            index.hit(target.dependency)?;
        } else if !fetched(target.dependency, now.epoch) {
            return None;
        }
        target.stamp = now;
        if !target.open {
            if compiled() { return None; }
            target.open = true;
        }
        Some(())
    }

    /// Branches choose an observed start inside the current grant. Only a
    /// closed entry or a change of authority needs a placement lookup.
    #[inline(always)]
    pub(crate) fn arrive(
        &mut self, edge: Reached, active: Stamp, now: Stamp, index: &SpanIndex,
        fetched: impl FnOnce(SpanHandle, u64) -> bool, compiled: impl FnOnce() -> bool,
    ) -> Option<NodeId> {
        let id = edge.target?;
        let nodes = self.nodes.as_mut_slice();
        let source = &nodes[edge.from as usize];
        let target = &nodes[id as usize];
        let linear = source.linear;
        let adjacent = linear && id == edge.from + 1 && source.edges[0] == id;
        let entering = !linear && (source.owner == 0 || source.owner != target.owner);
        let shared = source.dependency.shares_grant(target.dependency);
        let target = &mut nodes[id as usize];
        if !target.open || (target.stamp != now && !(shared && active == now)) {
            Self::open(target, now, index, fetched, compiled)?;
        }
        if entering {
            // A real arrival, including one within a page, still earns work.
            if target.entry_work == 0 || target.request == Request::Open && target.entry_work >= target.entry_threshold() - 1 {
                return None;
            }
            target.entry_work = target.entry_work.saturating_add(1);
        }
        if adjacent {
            self.links[edge.from as usize / 64].join(edge.from % 64, now, shared);
        }
        Some(id)
    }


    #[inline(always)]
    pub(crate) fn rows(&self, first: NodeId, end: NodeId) -> &[Row] {
        &self.rows[first as usize..=end as usize]
    }

    pub fn compiled_exit(&mut self, from: u64, to: u64) {
        if let Some(id) = self.lookup(from) {
            self.retired(id, to);
            // An actual generated exit is an entry observation even if
            // the two starts once belonged to the same, now obsolete plan.
            // Other control edges are already counted at admission.
            if let Some(next) = self.previous.and_then(|e| e.target) {
                let source = &self.nodes[id as usize];
                let owner = source.owner;
                if source.linear || owner != 0 && self.nodes[next as usize].owner == owner {
                    let work = &mut self.nodes[next as usize].entry_work;
                    *work = work.saturating_add(1);
                }
            }
        } else {
            self.previous = None;
        }
    }
    pub fn compiled(&mut self, artifact: u64, plan: &Plan, mut heads: &[u16]) {
        // Both lists use operation order. Close each newly callable
        // block to incoming scalar links in the same linear pass.
        for (i, op) in plan.operations.iter().enumerate() {
            let head = heads.first().is_some_and(|&j| usize::from(j) == i);
            if head { heads = &heads[1..]; }
            if let Some(id) = self.lookup(op.pc) {
                if (head || op.pc == plan.entry) && id != 0 { self.cut(id - 1); }
                let n = &mut self.nodes[id as usize];
                // A bound entry runs before admission. Only real arrivals
                // after losing the binding can pay for another open plan.
                if head || op.pc == plan.entry { n.open = false; }
                if op.pc == plan.entry {
                    n.request = Request::Open;
                    n.entry_work = 0;
                }
                if n.owner == 0 {
                    n.owner = artifact;
                    n.entry_work = 0;
                }
            }
        }
    }

    /// Amortize a new root over the scalar work it could replace. The
    /// arrival already paid one unit. Cap the extra work at one plan,
    /// so even a full grant needs 128 visits to earn a new root.
    /// Zero still means no non-sequential admission at this address.
    #[inline]
    pub(crate) fn completed_grant(&mut self, first: NodeId, retired: u32) {
        if retired <= WORK_CHUNK {
            return;
        }
        let n = &mut self.nodes[first as usize];
        if n.entry_work != 0 && n.owner == 0 && n.request == Request::Open {
            let extra = (retired.min(OBSERVED_LIMIT as u32) - 1) / WORK_CHUNK;
            n.entry_work = n.entry_work.saturating_add(extra as u16);
        }
    }

    pub fn bridge_due(&self, id: NodeId) -> bool {
        let n = &self.nodes[id as usize];
        n.entry_work >= n.entry_threshold() && n.request == Request::Open
    }
    pub fn requested(&mut self, id: NodeId) {
        self.nodes[id as usize].request = Request::Offered;
    }
    /// A short prefix can become worthwhile when a missing static
    /// edge arrives. Watch only the missing arms of that prefix. An
    /// actual offer, including a declined one, cannot be rearmed here.
    pub(crate) fn wait_for_edges(&mut self, plan: &Plan) {
        let Some(root) = self.lookup(plan.entry) else { return };
        for op in &plan.operations {
            let Some(from) = self.lookup(op.pc) else { continue };
            let n = self.nodes[from as usize];
            let arms = match op.rule.instruction {
                Instruction::Branch(..) => 2,
                Instruction::Call(_) | Instruction::Jump(_) => 1,
                _ => usize::from(n.linear),
            };
            for (side, target) in [op.taken, op.fallthrough].into_iter().take(arms).enumerate() {
                if n.edges[side] == NONE && matches!(target, Target::Outside(Exit {kind: ExitKind::Cold, ..})) {
                    self.nodes[from as usize].watched = true;
                    self.waiting.entry((from, side)).or_default().insert(root);
                    self.nodes[root as usize].request = Request::Waiting;
                }
            }
        }
    }
    /// An actual first return supplies a possible decrement and its width.
    /// This bound earns a proof attempt only, not any right to compile.
    pub(crate) fn returned_countdown(&self, head: u64, branch: u64, cpu: &crate::cpu::Cpu) -> Option<u64> {
        use crate::x86::{Alu, Operand};
        let first = self.lookup(head)?;
        let last = self.lookup(branch)?;
        if first >= last || !matches!(self.rows[last as usize].rule.instruction, Instruction::Branch(5, _)) {
            return None;
        }
        let dec = &self.rows[last as usize - 1];
        if self.nodes[last as usize - 1].edges[0] != last || dec.pc.checked_add(u64::from(dec.rule.length))? != branch {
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
            || !matches!(self.rows[last as usize].rule.instruction, Instruction::Branch(5, _))
        {
            return None;
        }
        let dec = &self.rows[last as usize - 1];
        if self.nodes[last as usize - 1].edges[0] != last || dec.pc + u64::from(dec.rule.length) != branch {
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
                let n = &self.rows[id as usize];
                let next = n.next();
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
        let word = match self.rows[id as usize].rule.instruction {
            Instruction::Alu(Alu::Add, Width::Qword, Operand::Register(_), Operand::Immediate(1))
                if sustained.is_none() => false,
            Instruction::Mov(Width::Qword, Operand::Register(_), Operand::Memory(_)) if allow_local => true,
            _ => return None,
        };
        let first_node = self.nodes[id as usize];
        let mut ops = [Operation {
            pc: entry,
            rule: self.rows[id as usize].rule,
            taken: Target::Inside(0),
            fallthrough: Target::Inside(0),
        }; 6];
        let mut deps = [first_node.dependency; 6];
        for i in 0..6 {
            let n = self.nodes[id as usize];
            if index.get(n.dependency).is_none() {
                return None;
            }
            let rule = self.rows[id as usize].rule;
            let next = n.pc.checked_add(u64::from(rule.length))?;
            let edge = self.nodes[id as usize].edges[0];
            if edge == NONE {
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
            if i < 5 && self.nodes[edge as usize].pc != next
                || i == 5 && edge != first
            {
                return None;
            }
            ops[i as usize] = Operation {
                pc: n.pc,
                rule,
                taken,
                fallthrough,
            };
            deps[i as usize] = n.dependency;
            id = edge;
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
        let head = self.rows[first as usize].rule.instruction;
        let mut local = allow_local && crate::tier::owner_local_instruction(head);
        // A standalone RET has no static work before the stack guard.
        if matches!(head, Instruction::Return(_)) || !local && !crate::tier::region_instruction(head) {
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
            let rule = self.rows[id as usize].rule;
            if index.get(node.dependency).is_none() {
                return None;
            }
            self.work.build_nodes += 1;
            if let Some(end) = closing
                && (index.pc(node.dependency) != Some(node.pc)
                    || !(crate::tier::register_only(rule.instruction)
                        || local && crate::tier::owner_local_instruction(rule.instruction))
                    || node.pc > end
                    || (node.pc == end) != matches!(rule.instruction, Instruction::Branch(..)))
            {
                return None;
            }
            let next = node.pc.wrapping_add(rule.length as u64);
            let mut targets = [Target::Outside(Exit {
                pc: next,
                kind: ExitKind::Cold,
            }); 2];
            let count = match rule.instruction {
                // Pending siblings do not change an observed target.
                // As for static edges, the mark and the plan limit bound work.
                Instruction::Return(_) | Instruction::Indirect(..) =>
                    usize::from(node.repeated_target),
                Instruction::Branch(..) => 2,
                _ => 1,
            };
            for (side, target) in targets.iter_mut().enumerate().take(count) {
                let pc = match (rule.instruction, side) {
                    (Instruction::Return(_) | Instruction::Indirect(..), _) => self.nodes[node.dynamic_to as usize].pc,
                    (Instruction::Branch(_, d) | Instruction::Jump(d) | Instruction::Call(d), 0) => {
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
                let edge = match rule.instruction {
                    Instruction::Return(_) | Instruction::Indirect(..) => node.dynamic_to,
                    _ => node.edges[side],
                };
                if edge == NONE {
                    continue;
                }
                let target_node = self.nodes[edge as usize];
                if target_node.pc != pc || index.get(target_node.dependency).is_none() {
                    continue;
                }
                let insn = self.rows[edge as usize].rule.instruction;
                if !crate::tier::region_instruction(insn) {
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
                    if closing.is_none() && queue.len() == OBSERVED_LIMIT {
                        continue;
                    }
                    let n = &mut self.nodes[edge as usize];
                    n.mark = generation;
                    n.position = queue.len() as u16;
                    queue.push(edge);
                }
                *target = Target::Inside(u32::from(self.nodes[edge as usize].position));
            }
            if closing.is_some() && !matches!(targets[0], Target::Inside(_)) {
                return None;
            }
            operations.push(Operation {
                pc: node.pc,
                rule,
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
