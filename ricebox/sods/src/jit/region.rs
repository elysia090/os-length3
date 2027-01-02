//! Observed control flow and immutable compilation plans.
//!
//! Each observed start stores its own boundary bit and up to two static
//! successors. An edge exists exactly when its target has been observed.
//! Only the placement handle and the memory owner confer execution rights.
use crate::{
    mem::index::{IdImage, SpanHandle, SpanIndex},
    arch::x86::step::Step,
    exec::rules::Rule,
    arch::x86::decode::Instruction,
};

pub type NodeId = u32;
const NONE: u32 = u32::MAX;
use crate::support::limits::START_LIMIT;
// Limit the walk for open regions. Paged code has extra grant checks
// and larger emitted bodies, so give it half the local start budget.
pub(crate) const OBSERVED_LIMIT: usize = 512;
const PAGED_OPEN_LIMIT: usize = OBSERVED_LIMIT / 2;
// Leave the less travelled branch outside a paged trace only at
// four-to-one odds, giving the candidate arm one extra observation.
const ARM_BIAS: u16 = 4;
// Scheduling policy for exits from generated code. A terminal has no
// scalar continuation, so offer it sooner. Saturation still earns a
// separate review after a fragment was declined.
const TERMINAL_EXITS: u8 = 128;
const CHAINABLE_EXITS: u8 = 224;
const _: () = assert!(TERMINAL_EXITS < CHAINABLE_EXITS && CHAINABLE_EXITS < u8::MAX);
/// Destinations remembered for one indirect jump beyond its two newest.
const TABLE: usize = 8;
// Earn work in groups, with no credit for instructions outside the grant.
const WORK_CHUNK: u32 = 4;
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
    // A grant can arrive here from another instruction.
    reachable: bool,
    dependency: SpanHandle,
    stamp: Stamp,
    stream_bytes: u8,
    block_start: bool,
    // Chainable with no binding at this address. A fresh graph must
    // discover any existing binding on the first attempted transfer.
    open: bool,
    edges: [NodeId; 2],
    arms: [u8; 2],
    // A dynamic target is an observation, never a static successor.
    dynamic_to: NodeId,
    alternate: NodeId,
    repeated_target: bool,
    // A call through a slot has held back one plan to observe its callee.
    waited: bool,
    // Saturation above the largest threshold cannot change an admission.
    entry_work: u16,
    exits: u8,
    // A scheduling hint only. Control edges and executable grants must
    // always be rediscovered after the placement changes.
    published: bool,
    owner: u64,
    request: Request,
    watched: bool,
    // Declined once as a short fragment. Another full count of exits
    // through the host-stepped path is sustained demand for it.
    declined: bool,
    // The replay whose observations reached the threshold but wait for a
    // review. 0 means none.
    held: u32,
    mark: u64,
    position: u16,
}
// The queue visits each start at most once. Even an uncapped closed
// walk fits because its largest zero-based index is START_LIMIT - 1.
const _: () = assert!(START_LIMIT - 1 <= u16::MAX as usize);
const _: () = assert!(crate::exec::profile::COLD_WORK <= u16::MAX as u64);

impl Node {
    // Frequencies only choose layout. An unrecorded arm still executes
    // the guest condition and leaves with the exact successor and cost.
    #[inline]
    fn record_arm(&mut self, arm: usize) {
        if self.arms[arm] == u8::MAX { self.arms = self.arms.map(|count| count >> 1); }
        self.arms[arm] += 1;
    }

    // A declined fragment waits for a new edge, but sustained traffic
    // through the host-stepped path must also earn another review.
    fn review_exit(&self, exits: u8) -> bool {
        match self.request {
            Request::Open => exits >= if self.chainable { CHAINABLE_EXITS } else { TERMINAL_EXITS },
            Request::Waiting => exits == u8::MAX,
            Request::Offered => false,
        }
    }

    // Two successive runs can return to different callers. Keep only a
    // recurring destination or recurring pair, with the newest first.
    fn observe(&mut self, to: NodeId) {
        let same = self.dynamic_to == to;
        self.repeated_target = same || self.alternate == to;
        self.alternate = if same { NONE } else { self.dynamic_to };
        self.dynamic_to = to;
    }

    // First consider a bounded open region. If the observed fragment was
    // too short, only a new edge or sustained traffic can justify retrying.
    fn entry_cost(&self) -> u16 {
        if self.published { OBSERVED_LIMIT as u16 } else { crate::exec::profile::COLD_WORK as u16 }
    }
    fn entry_threshold(&self) -> u16 {
        self.entry_cost() * if self.request == Request::Waiting { 2 } else { 1 }
    }

    #[inline]
    fn enter(&mut self) -> Option<()> {
        let review = self.request == Request::Open
            || self.request == Request::Waiting && !self.linear;
        if self.entry_work == 0 || review && self.entry_work >= self.entry_threshold() - 1 {
            return None;
        }
        self.entry_work = self.entry_work.saturating_add(1);
        Some(())
    }
}

/// A checked slice borrows immutable instructions and mutable entry counts.
/// An interior branch pays the same visit as a separately followed edge.
pub(crate) struct Entries<'a>(&'a mut [Node]);

impl Entries<'_> {
    #[inline]
    pub(crate) fn enter_next(&mut self, from: NodeId) -> bool {
        let owner = self.0[from as usize].owner;
        let target = &mut self.0[from as usize + 1];
        debug_assert!(target.open && target.stream_bytes == 0);
        let follow = owner != 0 && target.owner == owner || target.enter().is_some();
        if follow {
            let node = &mut self.0[from as usize];
            node.record_arm(usize::from(node.edges[1] == from + 1));
        }
        follow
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
/// One callable label of a bound region. The operation ordinal identifies
/// machine state, the layout offset accounts for skipped instructions.
#[derive(Clone, Copy, Debug)]
pub struct Head {
    pub ordinal: u16,
    pub offset: u16,
    /// Whether control may enter here from outside the function. The
    /// other heads only name where a grant was cut.
    pub open: bool,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub entry: u64,
    pub operations: Vec<Operation>,
    pub dependencies: Vec<SpanHandle>,
    pub handoffs: usize,
    /// Further observed targets of an indirect jump inside this plan, as
    /// (jump, target) operation indices. Its two arms hold the first two.
    pub fanout: Vec<(u32, u32)>,
    /// A fused tree. Control enters it at its root only; the regions it
    /// was made of keep serving arrivals in the middle.
    pub tree: bool,
}
impl Plan {
    pub(crate) fn returns_to_entry(&self) -> bool {
        self.operations.iter().any(|op| {
            matches!(op.taken, Target::Inside(0)) || matches!(op.fallthrough, Target::Inside(0))
        }) || self.fanout.iter().any(|f| f.1 == 0)
    }

    /// An internal edge can cross the current instruction ordinal. A
    /// straight prefix has at most operations.len() retirements per call.
    pub(crate) fn has_backedge(&self) -> bool {
        self.operations.iter().enumerate().any(|(i, op)| {
            [op.taken, op.fallthrough].iter()
                .any(|edge| matches!(edge, Target::Inside(j) if *j as usize <= i))
        }) || self.fanout.iter().any(|f| f.1 <= f.0)
    }

    /// The in-plan targets of operation i beyond its two arms.
    /// An address that fits a signed 32-bit immediate costs less as a
    /// constant than as an offset, which V8 computes for every exit when
    /// the region starts. Such a body only runs where it was planned.
    pub(crate) fn absolute(entry: u64) -> bool {
        let entry = entry as i64;
        (0..0x7000_0000).contains(&entry) || (-0x8000_0000..-0x1000_0000).contains(&entry)
    }

    /// Every operation inside the plan that can follow one.
    pub(crate) fn inside(&self, i: usize) -> impl Iterator<Item = u32> + '_ {
        self.operations[i].inside().chain(self.fanout(i))
    }

    pub(crate) fn fanout(&self, i: usize) -> impl Iterator<Item = u32> + '_ {
        self.fanout.iter().filter(move |f| f.0 as usize == i).map(|f| f.1)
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
impl Reached {
    /// Whether the graph knew the start this transfer reached.
    pub(crate) fn known(&self) -> bool { self.target.is_some() }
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
    pub(crate) fn current(memory: &crate::mem::Memory, index: &SpanIndex, pc: u64) -> Self {
        Self { epoch: memory.fetch_epoch(pc), revision: index.revision() }
    }
}

/// Each link mask has one bit per observed start.
pub(crate) const STARTS_PER_WORD: u32 = u64::BITS;

/// Bit i joins i to i+1. Only an actual, admitted edge sets a bit.
/// A forward branch still has to select the next row at execution time.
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
    fn index(id: NodeId) -> usize { (id / STARTS_PER_WORD) as usize }

    #[inline]
    fn bit(id: NodeId) -> u32 { id % STARTS_PER_WORD }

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
    pub length: u8,
    pub flags: u8,
    pub step: Step,
}

impl Row {
    pub(crate) fn next(&self) -> u64 { self.pc.wrapping_add(self.length.into()) }

    pub(crate) fn rule(&self) -> Rule {
        Rule { instruction: self.step.instruction(self.next()), length: self.length, flags: self.flags }
    }

    pub(crate) fn new(pc: u64, rule: Rule) -> Self {
        Self { pc, length: rule.length, flags: rule.flags, step: Step::new(pc, &rule) }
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
    // Destinations of indirect jumps that cycle among more than two
    // targets, as a jump table does: (target, arrivals), at most TABLE.
    tables: std::collections::HashMap<NodeId, [(NodeId, u8); TABLE]>,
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
            tables: Default::default(),
            generation: 0,
            work: Work::default(),
        }
    }
    pub(crate) fn reserve_starts(&mut self, count: usize) {
        let extra = count.saturating_sub(self.nodes.len());
        let _ = self.nodes.try_reserve_exact(extra);
        let _ = self.rows.try_reserve_exact(extra);
    }

    /// Observed edges and past promotion attempts describe this address
    /// range. Only the pending transition belongs to a continuous run.
    /// No execution or compilation rights are stored in this history.
    /// Retain capacity, never an instruction or a proof, across ASLR windows.
    pub(crate) fn recycle(&mut self, base: u64) {
        self.base = base;
        self.by_pc.recycle();
        self.nodes.clear();
        self.rows.clear();
        self.links.clear();
        self.previous = None;
        self.waiting.clear();
        self.tables.clear();
        self.generation = 0;
    }

    pub(crate) fn leave(&mut self) {
        self.previous = None;
    }

    /// The edge and the address table name the same node. Neither grants
    /// access to the bytes. Resolve once and keep the identity for admission.
    #[inline]
    pub(crate) fn locate(&self, pc: u64, offset: u32) -> Option<NodeId> {
        // A missed transfer already looked up this PC. Admission consumes
        // the transfer before inserting, and renewal clears it before remapping.
        match self.previous {
            Some(e) if e.pc == pc => e.target,
            _ => self.by_pc.get(offset),
        }
    }

    /// Reuse the installed rule only while the same fetch and index
    /// revision cover it. An incoming edge still needs normal admission.
    #[inline]
    pub(crate) fn resume(&mut self, id: NodeId, now: Stamp, index: &SpanIndex) -> Option<Rule> {
        let n = &mut self.nodes[id as usize];
        if self.previous.is_some() || n.stamp != now { return None; }
        index.hit(n.dependency)?;
        let word = &mut self.links[Links::index(id)];
        word.visits = word.visits.saturating_add(1);
        n.entry_work = n.entry_work.saturating_add(1);
        self.split(id);
        Some(self.rows[id as usize].rule())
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
        // The execution row already carries the absolute branch destination.
        // Only direct calls still need a displacement. A changing return
        // address is evidence for dispatch, never a static edge.
        let slot = match &self.rows[from as usize].step {
            Step::Decoded(_, Instruction::Return(_) | Instruction::Indirect(..)) => {
                let node = &mut self.nodes[from as usize];
                // Arrivals at the newest target never reach this point.
                if matches!(self.rows[from as usize].step, Step::Decoded(_, Instruction::Indirect(false, _)))
                    && node.dynamic_to != NONE && node.alternate != NONE && node.alternate != to
                {
                    self.tables.entry(from).or_insert([(NONE, 0); TABLE]);
                }
                node.observe(to);
                if let Some(table) = self.tables.get_mut(&from) {
                    // Keep counted targets; replace the least seen one.
                    let slot = table.iter().position(|e| e.0 == to)
                        .unwrap_or_else(|| (0..TABLE).min_by_key(|&k| table[k].1).unwrap());
                    if table[slot].0 != to { table[slot] = (to, 0); }
                    table[slot].1 = table[slot].1.saturating_add(1);
                }
                return;
            }
            Step::Branch { target, .. } if pc == *target => 0,
            Step::Branch { cc: Some(_), .. } if pc == next => 1,
            Step::Decoded(_, Instruction::Call(d)) if pc == next.wrapping_add_signed(*d) => 0,
            // Only completion reaches fallthrough. A REP cut at the
            // same PC must never replace this edge with a self-loop.
            Step::Decoded(_, Instruction::String { repeat: 1.., .. }) if pc == next => 0,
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
    /// reindexing and repairing all its rows. Only a surviving start
    /// with the same dependency keeps its credit.
    #[cold]
    pub(crate) fn renew(&mut self) {
        const WIDTH: usize = STARTS_PER_WORD as usize;
        // Retention policy: keep at least 15/16 of the graph free for
        // new starts, even when every old word has saturated its counter.
        const RETAINED_STARTS: usize = START_LIMIT / 16;
        let mut base = vec![NONE; self.links.len()];
        let mut kept = 0;
        self.previous = None;
        self.waiting.clear();
        let tables = std::mem::take(&mut self.tables);
        self.by_pc = IdImage::new(self.by_pc.extent());
        for (i, slot) in base.iter_mut().enumerate() {
            let mut word = self.links[i];
            if word.visits != u8::MAX || (i + 1) * WIDTH > self.nodes.len() { continue; }
            word.visits = 0;
            word.cut(STARTS_PER_WORD - 1);
            self.links[kept / WIDTH] = word;
            self.nodes.copy_within(i * WIDTH..(i + 1) * WIDTH, kept);
            self.rows.copy_within(i * WIDTH..(i + 1) * WIDTH, kept);
            *slot = kept as u32;
            kept += WIDTH;
            if kept >= RETAINED_STARTS { break; }
        }
        self.nodes.truncate(kept);
        self.rows.truncate(kept);
        self.links.truncate(kept / WIDTH);
        let remap = |id: NodeId| {
            if id == NONE { return NONE; }
            let start = base[Links::index(id)];
            if start == NONE { NONE } else { start + Links::bit(id) }
        };
        for (i, node) in self.nodes.iter_mut().enumerate() {
            self.by_pc.set((node.pc - self.base) as u32, i as u32);
            node.block_start |= i.is_multiple_of(WIDTH);
            // Watches refer to the previous graph. Preserve measured
            // demand but never retry a declined offer on renewal alone.
            if node.request == Request::Waiting { node.request = Request::Open; }
            node.watched = false;
            node.edges = node.edges.map(remap);
            node.dynamic_to = remap(node.dynamic_to);
            node.alternate = remap(node.alternate);
            node.repeated_target &= node.dynamic_to != NONE;
        }
        for (from, mut table) in tables {
            let from = remap(from);
            if from == NONE { continue; }
            for e in &mut table { e.0 = remap(e.0); if e.0 == NONE { e.1 = 0; } }
            self.tables.insert(from, table);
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
            let word = &mut self.links[Links::index(id)];
            word.visits = word.visits.saturating_add(1);
            self.admit_existing(id, rule, dependency, natural);
            self.nodes[id as usize].stamp = stamp;
            id
        } else {
            let append = natural && previous == (self.nodes.len() as u32).checked_sub(1);
            self.append(pc, offset, rule, dependency, stamp, append)?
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

    fn append(
        &mut self, pc: u64, offset: u32, rule: Rule, dependency: SpanHandle, stamp: Stamp, append: bool,
    ) -> Option<NodeId> {
        if self.nodes.len() == START_LIMIT {
            return None;
        }
        let id = self.nodes.len() as u32;
        if !self.by_pc.set(offset, id) {
            return None;
        }
        if id.is_multiple_of(STARTS_PER_WORD) {
            // Hinted capacities are whole words. If the next doubling
            // would exceed a graph, grow only to the last usable row.
            let len = self.nodes.len();
            if 2 * len > START_LIMIT && (len == self.nodes.capacity() || len == self.rows.capacity()) {
                self.reserve_starts(START_LIMIT);
            }
            self.links.push(Links::default());
        }
        self.rows.push(Row::new(pc, rule));
        self.nodes.push(Node {
            pc,
            linear: rule.flags & crate::arch::x86::decode::RULE_SEQ != 0,
            chainable: rule.can_chain(),
            reachable: rule.can_end(),
            dependency,
            stamp,
            stream_bytes: 0,
            block_start: !append,
            open: false,
            edges: [NONE; 2],
            arms: [0; 2],
            dynamic_to: NONE,
            alternate: NONE,
            repeated_target: false,
            waited: false,
            entry_work: 0,
            exits: 0,
            published: false,
            owner: 0,
            request: Request::Open,
            watched: false,
            declined: false,
            held: 0,
            mark: 0,
            position: 0,
        });
        self.work.admitted += 1;
        Some(id)
    }

    /// Install a straight successor in the same execution column. No
    /// branch observation, entry credit or retired work is fabricated.
    pub(crate) fn extend_linear(
        &mut self, from: NodeId, pc: u64, offset: u32, rule: Rule, dependency: SpanHandle, stamp: Stamp,
    ) -> Option<NodeId> {
        if from as usize + 1 != self.nodes.len() || self.by_pc.get(offset).is_some() { return None; }
        let source = &self.nodes[from as usize];
        // A call's continuation gets its own selector. It is never a
        // scalar fallthrough and only the real return PC may select it.
        let straight = source.linear && source.chainable;
        debug_assert!(straight || matches!(self.rows[from as usize].rule().instruction, Instruction::Syscall));
        debug_assert_eq!(self.rows[from as usize].next(), pc);
        let shared = source.dependency.shares_grant(dependency);
        let id = self.append(pc, offset, rule, dependency, stamp, straight)?;
        self.nodes[id as usize].open = true;
        self.nodes[from as usize].edges[0] = id;
        if straight && rule.can_chain() {
            self.links[Links::index(from)].join(Links::bit(from), stamp, shared);
        }
        self.work.edge_updates += 1;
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
            n.linear = rule.flags & crate::arch::x86::decode::RULE_SEQ != 0;
            n.chainable = rule.can_chain();
            n.reachable = rule.can_end();
            let same_rule = self.rows[id as usize].rule() == rule;
            self.rows[id as usize] = Row::new(n.pc, rule);
            n.stream_bytes = 0;
            n.open = false;
            n.dependency = dependency;
            n.edges = [NONE; 2];
            n.arms = [0; 2];
            n.dynamic_to = NONE;
            n.alternate = NONE;
            n.repeated_target = false;
            self.tables.remove(&id);
            n.request = Request::Open;
            n.owner = 0;
            if !same_rule {
                n.entry_work = 0;
                n.published = false;
                n.exits = 0;
                n.declined = false;
            }
        } else if !natural {
            self.split(id);
        }
    }

    #[inline]
    pub(crate) fn dependency_at(&self, id: NodeId, pc: u64) -> Option<SpanHandle> {
        let node = self.nodes.get(id as usize)?;
        (node.pc == pc).then_some(node.dependency)
    }

    pub fn retired(&mut self, from: NodeId, to: u64) {
        self.previous = Some(self.reach(from, to, &mut None));
    }

    // A completed group can suggest an earlier check on the next entry.
    // The length is only a hint. Neither addresses nor grants are cached.
    pub(crate) fn remember_stream(&mut self, first: u64, last: u64, paid: u32) -> bool {
        #[cfg(test)]
        { self.work.groups += 1; }
        if let Some(id) = self.lookup(first) {
            if id != 0 { self.cut(id - 1); }
            // The transfer entered before scalar admission. Its actual
            // paid prefix earns the same bounded review as a scalar slice.
            let n = &mut self.nodes[id as usize];
            n.entry_work = n.entry_work.saturating_add(1);
            self.completed_grant(id, paid);
            // Let the next real arrival review an earned entry. A hint
            // that has never paid for a group must not force a dispatch.
            if !self.bridge_due(id) {
                self.nodes[id as usize].stream_bytes = u8::try_from(last-first).unwrap_or(0);
                return true;
            }
        }
        false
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
        let node = &mut self.nodes[from as usize];
        if matches!(self.rows[from as usize].step, Step::Branch { cc: Some(_), .. }) {
            node.record_arm(usize::from(fallthrough));
        }
        let id = node.edges[usize::from(fallthrough)];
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
            nodes[from as usize].observe(id);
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
            let shift = Links::bit(at);
            let bits = self.links[Links::index(at)].mask(now);
            let count = (bits >> shift).trailing_ones();
            at += count;
            if at >= limit || count != STARTS_PER_WORD - shift {
                return at.min(limit);
            }
        }
    }

    fn cut(&mut self, from: NodeId) {
        self.links[Links::index(from)].cut(Links::bit(from));
    }

    /// Resolve a previously unseen or expired destination. A failed
    /// permission check never fetches the next instruction speculatively.
    #[inline(never)]
    fn open(
        target: &mut Node, now: Stamp, index: &SpanIndex,
        fetched: impl FnOnce(SpanHandle, u64) -> bool, compiled: impl FnOnce() -> bool,
    ) -> Option<()> {
        if !target.reachable {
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

    /// The placement to fetch again before this edge can be followed in
    /// the current generation.
    #[inline]
    pub(crate) fn expired(&self, edge: Reached, now: Stamp) -> Option<SpanHandle> {
        let target = &self.nodes[edge.target? as usize];
        (target.stamp.epoch != now.epoch && target.reachable).then_some(target.dependency)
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
        // A joined run holds no system instruction: it needs exact time.
        let adjacent = id == edge.from + 1 && source.chainable && target.chainable && (linear && source.edges[0] == id
            || matches!(self.rows[edge.from as usize].step, Step::Branch { target, .. } if target > source.pc)
                && source.edges.contains(&id));
        let entering = !linear && (source.owner == 0 || source.owner != target.owner);
        let shared = source.dependency.shares_grant(target.dependency);
        let target = &mut nodes[id as usize];
        if !target.open || (target.stamp != now && !(shared && active == now)) {
            Self::open(target, now, index, fetched, compiled)?;
        }
        if entering { target.enter()?; }
        if adjacent {
            self.links[Links::index(edge.from)].join(Links::bit(edge.from), now, shared);
        }
        Some(id)
    }


    #[inline(always)]
    pub(crate) fn execution(&mut self) -> (&[Row], Entries<'_>) {
        (&self.rows, Entries(&mut self.nodes))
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
    pub fn compiled(&mut self, artifact: u64, plan: &Plan, mut heads: &[Head]) {
        // Both lists use operation order. Close each newly callable
        // block to incoming scalar links in the same linear pass.
        for (i, op) in plan.operations.iter().enumerate() {
            let head = heads.first().is_some_and(|h| usize::from(h.ordinal) == i);
            let open = head && heads[0].open;
            if head { heads = &heads[1..]; }
            if let Some(id) = self.lookup(op.pc) {
                if (open || op.pc == plan.entry) && id != 0 { self.cut(id - 1); }
                let n = &mut self.nodes[id as usize];
                // A bound entry runs before admission. Only real arrivals
                // after losing the binding can pay for another open plan.
                if open || op.pc == plan.entry { n.open = false; }
                if op.pc == plan.entry {
                    n.exits = 0;
                    n.request = Request::Open;
                    n.entry_work = 0;
                }
                n.published = true;
                if n.owner == 0 {
                    n.owner = artifact;
                    n.entry_work = 0;
                }
            }
        }
    }

    /// Amortize a new root over the scalar work it could replace. The
    /// arrival already paid one unit. Cap the extra work at one plan,
    /// so even a full grant needs 32 visits to earn a new root.
    /// Zero still means no non-sequential admission at this address.
    #[inline]
    pub(crate) fn completed_grant(&mut self, first: NodeId, retired: u32) {
        if retired <= WORK_CHUNK {
            return;
        }
        let n = &mut self.nodes[first as usize];
        if n.entry_work != 0 && n.owner == 0 && n.request != Request::Offered {
            let extra = (retired.min(OBSERVED_LIMIT as u32) - 1) / WORK_CHUNK;
            n.entry_work = n.entry_work.saturating_add(extra as u16);
        }
    }

    // Count actual misses separately from retired work. Retry an image
    // binding at powers of two as new pages become executable. A
    // terminal with no scalar continuation pays for a shorter prefix.
    pub(crate) fn observe_exit(&mut self, id: NodeId) -> (bool, bool) {
        let n = &mut self.nodes[id as usize];
        n.exits = n.exits.saturating_add(1);
        (n.exits.is_power_of_two(), n.review_exit(n.exits))
    }

    /// Borrow one already admitted slice. Only the owner can renew a
    /// placement, observe a loop, or publish a new start. Leave it the
    /// image binding reviews and stream candidates.
    pub(crate) fn prepared(
        &mut self, pc: u64, index: &SpanIndex, memory: &crate::mem::Memory,
        board: &crate::system::pc::Board, left: u32,
    ) -> Option<&[Row]> {
        let id = self.lookup(pc)?;
        let now = Stamp::current(memory, index, pc);
        let node = &mut self.nodes[id as usize];
        let exits = node.exits.saturating_add(1);
        if !node.chainable || node.stream_bytes != 0
            || exits.is_power_of_two() && board.image_start(pc, node.dependency, index).is_some()
            || node.review_exit(exits)
            || (!node.open || node.stamp != now) && !index.fetched(node.dependency, now.epoch, memory)
        {
            return None;
        }
        if node.entry_work != 0 { node.enter()?; }
        node.exits = exits;
        node.stamp = now;
        let end = self.end(id, now, left);
        Some(&self.rows[id as usize..=end as usize])
    }

    pub(crate) fn promote(&mut self, id: NodeId) {
        let node = &mut self.nodes[id as usize];
        if node.request == Request::Open {
            node.entry_work = node.entry_threshold();
        }
    }

    /// Hold a due start until the next review, unless this replay alone
    /// has paid for it since it was first held.
    pub(crate) fn hold(&mut self, id: NodeId, replay: u32, review: bool) -> bool {
        let n = &mut self.nodes[id as usize];
        if review || std::mem::replace(&mut n.held, replay) == replay { return false; }
        n.entry_work = n.entry_work.min(1);
        n.exits = 0;
        true
    }

    /// At a review, make due what was held and what repeated requests
    /// visited `earned` times. Only the first pays for a module of its own,
    /// however short.
    pub(crate) fn redeem(&mut self, earned: u16) {
        for n in &mut self.nodes {
            if n.request == Request::Offered { continue; }
            if std::mem::take(&mut n.held) != 0 {
                n.entry_work = 2 * n.entry_cost();
                n.exits = u8::MAX;
            } else if n.request == Request::Open && n.entry_work >= earned {
                n.entry_work = n.entry_work.max(n.entry_threshold());
            }
        }
    }

    /// Start over with an empty graph. Regions keep their own plans, so
    /// this loses only what has not repaid a translation yet.
    pub(crate) fn forget_evidence(&mut self) {
        *self = Self {
            generation: self.generation.wrapping_add(1), work: self.work,
            ..Self::new(self.base, self.by_pc.extent())
        };
    }

    pub fn bridge_due(&self, id: NodeId) -> bool {
        let n = &self.nodes[id as usize];
        n.request != Request::Offered && n.entry_work >= n.entry_threshold()
    }
    pub(crate) fn sustained(&self, entry: u64) -> bool {
        self.lookup(entry).is_some_and(|id| {
            let n = &self.nodes[id as usize];
            n.entry_work >= 2 * n.entry_cost() || n.declined && n.exits == u8::MAX
        })
    }

    /// An offer that produced no plan leaves the node open to a later
    /// review, so a failed walk never marks the node as offered forever.
    pub(crate) fn declined(&mut self, id: NodeId) {
        let n = &mut self.nodes[id as usize];
        if n.request == Request::Offered {
            n.request = Request::Open;
            n.exits = 0;
        }
    }
    pub fn requested(&mut self, id: NodeId) {
        self.nodes[id as usize].request = Request::Offered;
    }
    /// A short prefix can become worthwhile when a missing static
    /// edge arrives. Watch only the missing arms of that prefix. An
    /// actual offer, including a declined one, cannot be rearmed here.
    pub(crate) fn wait_for_edges(&mut self, plan: &Plan) {
        let Some(root) = self.lookup(plan.entry) else { return };
        self.nodes[root as usize].request = Request::Waiting;
        self.nodes[root as usize].exits = 0;
        self.nodes[root as usize].declined = true;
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
                }
            }
        }
    }
    /// An actual first return supplies a possible decrement and its width.
    /// This bound earns a proof attempt only, not any right to compile.
    pub(crate) fn returned_countdown(&self, head: u64, branch: u64, cpu: &crate::arch::x86::Cpu) -> Option<u64> {
        use crate::arch::x86::decode::{Alu, Operand};
        let first = self.lookup(head)?;
        let last = self.lookup(branch)?;
        if first >= last || !matches!(self.rows[last as usize].rule().instruction, Instruction::Branch(5, _)) {
            return None;
        }
        let dec = &self.rows[last as usize - 1];
        if self.nodes[last as usize - 1].edges[0] != last || dec.pc.checked_add(u64::from(dec.length))? != branch {
            return None;
        }
        let (width, register) = match dec.rule().instruction {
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
        cpu: &crate::arch::x86::Cpu,
    ) -> Option<(u64, bool)> {
        use crate::arch::x86::decode::{Alu, Operand};
        let first = self.lookup(head)?;
        let last = self.lookup(branch)?;
        if self.nodes.len() > u64::BITS as usize || first >= last
            || !matches!(self.rows[last as usize].rule().instruction, Instruction::Branch(5, _))
        {
            return None;
        }
        let dec = &self.rows[last as usize - 1];
        if self.nodes[last as usize - 1].edges[0] != last || dec.pc + u64::from(dec.length) != branch {
            return None;
        }
        let (width, reg) = match dec.rule().instruction {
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
                match n.rule().instruction {
                    // Keep an explicit independent placement boundary.
                    Instruction::Jump(0) => return None,
                    Instruction::Branch(_, d) | Instruction::Jump(d) => {
                        edge(next.wrapping_add(d as u64))?;
                        if matches!(n.rule().instruction, Instruction::Jump(_)) {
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
        sustained: Option<&dyn Fn(crate::jit::word_loop::WordLoop) -> bool>,
    ) -> Option<Plan> {
        use crate::arch::x86::decode::{Alu, Operand, Width};
        let mut id = first;
        let entry = self.nodes[id as usize].pc;
        let word = match self.rows[id as usize].rule().instruction {
            Instruction::Alu(Alu::Add, Width::Qword, Operand::Register(_), Operand::Immediate(1))
                if sustained.is_none() => false,
            Instruction::Mov(Width::Qword, Operand::Register(_), Operand::Memory(_)) if allow_local => true,
            _ => return None,
        };
        let first_node = self.nodes[id as usize];
        let mut ops = [Operation {
            pc: entry,
            rule: self.rows[id as usize].rule(),
            taken: Target::Inside(0),
            fallthrough: Target::Inside(0),
        }; 6];
        let mut deps = [first_node.dependency; 6];
        for i in 0..6 {
            let n = self.nodes[id as usize];
            if index.get(n.dependency).is_none() {
                return None;
            }
            let rule = self.rows[id as usize].rule();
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
            let shape = crate::jit::word_loop::WordLoop::copy(&ops)?;
            if sustained.is_some_and(|admit| !admit(shape) || ready(entry)) {
                return None;
            }
        } else {
            crate::jit::byte_copy::ByteCopy::from_operations(&ops)?;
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
            handoffs, fanout: Vec::new(), tree: false,
        })
    }

    pub(crate) fn observed_word_copy(
        &mut self,
        entry: u64,
        index: &SpanIndex,
        mut ready: impl FnMut(u64) -> bool,
        sustained: impl Fn(crate::jit::word_loop::WordLoop) -> bool,
    ) -> Option<Plan> {
        self.copy_plan(self.lookup(entry)?, index, &mut ready, true, Some(&sustained))
    }

    /// Follow only observed, admitted, supported edges. Existing entry slots are
    /// symbolic boundaries, never copied function pointers. Work is proportional
    /// to the bounded reached subgraph, not all previous instructions or regions.
    /// Build a portable plan from observed edges. An unobserved entry has no plan.
    ///
    /// ```
    /// use sods::{mem::index::SpanIndex, jit::region::Graph};
    /// let mut graph = Graph::new(0, 1);
    /// assert!(graph.plan(0, &SpanIndex::new(1), |_| false).is_none());
    /// ```
    pub fn plan(
        &mut self,
        entry: u64,
        index: &SpanIndex,
        entry_ready: impl FnMut(u64) -> bool,
    ) -> Option<Plan> {
        self.plan_with_local(entry, index, false, None, entry_ready)
    }

    #[inline(never)]
    pub(crate) fn plan_with_local(
        &mut self,
        entry: u64,
        index: &SpanIndex,
        allow_local: bool,
        memory: Option<&crate::mem::Memory>,
        entry_ready: impl FnMut(u64) -> bool,
    ) -> Option<Plan> {
        self.walk_seen_edges(entry, index, allow_local, None, None, memory, entry_ready)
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
        self.walk_seen_edges(entry, index, allow_local, Some(backedge), None, None, entry_ready)
    }

    // A compiler may lay a straight returning arm outside the numeric
    // loop interval. Follow only observed, single-successor edges. All
    // such probes share a single walk budget, including failed probes.
    fn rejoins(&self, mut id: NodeId, entry: u64, end: u64, remaining: &mut usize) -> bool {
        while id != NONE && *remaining != 0 {
            *remaining -= 1;
            let node = &self.nodes[id as usize];
            if !node.linear && !matches!(self.rows[id as usize].step, Step::Branch { cc: None, .. }) {
                return false;
            }
            id = node.edges[0];
            if id != NONE && (entry..=end).contains(&self.nodes[id as usize].pc) {
                return true;
            }
        }
        false
    }

    /// A head with a vector kernel first asks for one. If its loop has no
    /// such shape, the ordinary plan takes the same instructions.
    pub(crate) fn walk_seen_edges(
        &mut self,
        entry: u64,
        index: &SpanIndex,
        allow_local: bool,
        closing: Option<u64>,
        extent: Option<u64>,
        memory: Option<&crate::mem::Memory>,
        mut entry_ready: impl FnMut(u64) -> bool,
    ) -> Option<Plan> {
        let kernel = allow_local && closing.is_none() && self.lookup(entry)
            .is_some_and(|id| crate::jit::owner_local_instruction(self.rows[id as usize].rule().instruction));
        self.walk_edges(entry, index, allow_local, closing, extent, memory, &mut entry_ready)
            .or_else(|| if kernel { self.walk_edges(entry, index, false, closing, extent, memory, &mut entry_ready) } else { None })
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn walk_edges(
        &mut self,
        entry: u64,
        index: &SpanIndex,
        allow_local: bool,
        closing: Option<u64>,
        extent: Option<u64>,
        memory: Option<&crate::mem::Memory>,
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
        let paged = memory.is_some_and(|m| m.has_word_pages());
        let admitted = |ins| crate::jit::region_instruction(ins)
            && (!matches!(ins, Instruction::Syscall) || paged);
        let head = self.rows[first as usize].rule().instruction;
        let mut local = allow_local && crate::jit::owner_local_instruction(head);
        // A return pays the same dispatch cost as any other checked transfer.
        if !local && !admitted(head) {
            return None;
        }
        self.generation = self.generation.checked_add(1)?;
        let generation = self.generation;
        self.nodes[first as usize].mark = generation;
        self.nodes[first as usize].position = 0;
        let mut queue = vec![first];
        let mut arm_budget = OBSERVED_LIMIT;
        let open_limit = if paged { PAGED_OPEN_LIMIT } else { OBSERVED_LIMIT };
        let mut operations = Vec::new();
        let mut dependencies = Vec::new();
        let mut handoffs = 0;
        // Continuations of calls in this plan. A return reached through a
        // callee in the plan first tries the continuation of that call,
        // then observed targets; the generated code still compares the
        // actual return address and leaves on any other.
        let mut continuations: Vec<NodeId> = Vec::new();
        // For each queued node, the continuation of the innermost call
        // through which the walk reached it.
        let mut contexts: Vec<NodeId> = vec![NONE];
        let mut fanout = Vec::new();
        let mut at = 0;
        while at < queue.len() {
            let id = queue[at];
            let node = self.nodes[id as usize];
            let rule = self.rows[id as usize].rule();
            if index.get(node.dependency).is_none() {
                return None;
            }
            self.work.build_nodes += 1;
            if let Some(end) = closing
                && (index.pc(node.dependency) != Some(node.pc)
                    || !(crate::jit::register_only(rule.instruction)
                        || local && crate::jit::owner_local_instruction(rule.instruction))
                    || node.pc > end
                    || (node.pc == end) != matches!(rule.instruction, Instruction::Branch(..)))
            {
                return None;
            }
            let next = node.pc.wrapping_add(rule.length as u64);
            let mut targets = [Target::Outside(Exit {
                pc: next,
                kind: ExitKind::Cold,
            }); 2 + TABLE];
            let mut dynamic = [NONE; 2 + TABLE];
            dynamic[..2].copy_from_slice(&[node.dynamic_to, node.alternate]);
            let mut picked = None;
            // A jump cycling among more than two destinations keeps every
            // recurring one, most frequent first. Each still compares.
            if closing.is_none() && matches!(rule.instruction, Instruction::Indirect(false, _))
                && let Some(table) = self.tables.get(&id)
            {
                let mut seen: Vec<_> = table.iter().filter(|e| e.0 != NONE && e.1 >= 2).copied().collect();
                if seen.len() > 2 {
                    seen.sort_by_key(|e| std::cmp::Reverse(e.1));
                    for (d, e) in dynamic.iter_mut().zip(&seen) { *d = e.0; }
                    picked = Some(seen.len());
                }
            }
            if paged && closing.is_none() && matches!(rule.instruction, Instruction::Return(_)) {
                let mut picks = [NONE; 2];
                let mut k = 0;
                let observed = if node.repeated_target { &dynamic[..] } else { &[] };
                let own = [contexts[at]];
                for &d in own.iter().chain(observed).chain(continuations.iter().rev()) {
                    if k == 2 { break; }
                    if d != NONE && self.nodes[d as usize].mark == generation && !picks[..k].contains(&d) {
                        picks[k] = d;
                        k += 1;
                    }
                }
                dynamic[..2].copy_from_slice(&picks);
                picked = Some(k);
            }
            let count = if let Some(k) = picked { k } else { match rule.instruction {
                // A SYSCALL may own a separately callable continuation.
                // Returns supply their actual target at execution time.
                Instruction::System(crate::arch::x86::decode::System::Sysret
                    | crate::arch::x86::decode::System::InterruptReturn) => 0,
                // Pending siblings do not change an observed target.
                // As for static edges, the mark and the plan limit bound work.
                Instruction::Call(_) | Instruction::Indirect(true, _) if paged => 2,
                // A call through a slot keeps its one observed callee:
                // the generated code compares the target on every call.
                Instruction::Indirect(true, _) if !node.repeated_target && node.dynamic_to != NONE => 1,
                Instruction::Return(_) | Instruction::Indirect(..) =>
                    if node.repeated_target { 1 + usize::from(node.alternate != NONE) } else { 0 },
                Instruction::Branch(..) => 2,
                _ => 1,
            } };
            // A call through a slot not yet seen holds back one plan: the
            // interpreter steps it, and the next plan keeps the callee.
            if !paged && closing.is_none() && node.dynamic_to == NONE && !node.waited
                && matches!(rule.instruction, Instruction::Indirect(true, _))
            {
                self.nodes[id as usize].waited = true;
                return None;
            }
            for (side, target) in targets.iter_mut().enumerate().take(count) {
                // For a call leaving the plan, the second arm can be
                // the next instruction. It is only entered by the real RIP.
                let resume = side == 1 && matches!(rule.instruction,
                    Instruction::Call(_) | Instruction::Indirect(true, _))
                    && (!node.repeated_target || node.alternate == NONE);
                let pc = match (rule.instruction, side) {
                    _ if resume => next,
                    (Instruction::Indirect(true, _), 0) if node.dynamic_to == NONE => continue,
                    (Instruction::Return(_) | Instruction::Indirect(..), _) => self.nodes[dynamic[side] as usize].pc,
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
                // Restrict observed machine traces to a frequent successor.
                // Closed proofs and unprofiled branches retain both arms.
                if closing.is_none() && paged
                    && matches!(rule.instruction, Instruction::Branch(..))
                    && u16::from(node.arms[1 - side]) >= ARM_BIAS * (1 + u16::from(node.arms[side]))
                { continue; }
                // Exclude the caller. A detached arm still has to pass
                // every normal permission, target and operation check.
                if let Some(end) = extent
                    && (entry..=end).contains(&node.pc) && !(entry..=end).contains(&pc)
                    && (node.pc == end || !matches!(rule.instruction, Instruction::Branch(..))
                        || !self.rejoins(node.edges[side], entry, end, &mut arm_budget))
                { continue; }
                let edge = match rule.instruction {
                    Instruction::Syscall | Instruction::System(crate::arch::x86::decode::System::Breakpoint) => self.lookup(next).unwrap_or(NONE),
                    _ if resume => self.lookup(next).unwrap_or(NONE),
                    Instruction::Return(_) | Instruction::Indirect(..) => dynamic[side],
                    _ => node.edges[side],
                };
                // Keep a live observed edge local, even across pages. New
                // grants still pass the executable-range check below.
                let successor = (edge != NONE).then(|| self.nodes[edge as usize])
                    .filter(|n| n.pc == pc && index.get(n.dependency).is_some());
                // Bound the duplication of previously published code.
                // A label already in this plan costs no additional body.
                const INLINE_PREFIX: usize = 1;
                // A recurring indirect call and its return stay in the plan
                // too, so a loop through a slot closes in one region.
                let recurring = !paged && node.alternate == NONE && match rule.instruction {
                    Instruction::Indirect(true, _) => node.dynamic_to != NONE,
                    Instruction::Return(_) => node.repeated_target,
                    _ => false,
                };
                let internal = closing.is_none() && successor.is_some_and(|n| {
                    recurring || paged && (n.mark == generation || !n.published
                        || matches!(rule.instruction, Instruction::Syscall
                            | Instruction::System(crate::arch::x86::decode::System::Breakpoint)))
                });
                if pc != entry && !internal && entry_ready(pc) {
                    if closing.is_some() {
                        return None;
                    }
                    // Further table targets have no arm to hand off from.
                    if side >= 2 { continue; }
                    *target = Target::Outside(Exit {
                        pc,
                        kind: ExitKind::Handoff,
                    });
                    handoffs += 1;
                    continue;
                }
                let Some(target_node) = successor else { continue };
                let insn = self.rows[edge as usize].rule().instruction;
                // A proved local lap may start with padding. Classify its
                // first packed operation even when an open plan can emit it.
                if (local || closing.is_some() && allow_local)
                    && crate::jit::owner_local_instruction(insn)
                {
                    local = true;
                } else if !admitted(insn) {
                    *target = Target::Outside(Exit { pc, kind: ExitKind::SideEffect });
                    continue;
                }
                if target_node.mark != generation {
                    // A return can close a local call. Do not pull an
                    // unrelated caller and all of its successors into it.
                    if closing.is_none() && paged && matches!(rule.instruction, Instruction::Return(_))
                        && queue.len() > INLINE_PREFIX { continue; }
                    if closing.is_none() && queue.len() == open_limit {
                        continue;
                    }
                    // A stale arm stays outside. Check a new grant once on
                    // discovery, leaving validation of the finished plan intact.
                    if let Some(memory) = memory
                        && !node.dependency.shares_grant(target_node.dependency)
                        && index.runs(target_node.dependency, |a, s, n| {
                            memory.authorized_run(a, s, n)
                        }).is_none()
                    {
                        continue;
                    }
                    let n = &mut self.nodes[edge as usize];
                    n.mark = generation;
                    n.position = queue.len() as u16;
                    queue.push(edge);
                    let call = side == 0 && matches!(rule.instruction, Instruction::Call(_));
                    contexts.push(if call { self.lookup(next).unwrap_or(NONE) } else { contexts[at] });
                }
                *target = Target::Inside(u32::from(self.nodes[edge as usize].position));
                if side >= 2 { fanout.push((operations.len() as u32, u32::from(self.nodes[edge as usize].position))); }
                if resume { continuations.push(edge); }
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
        if local && (closing.is_some() || !crate::jit::xmm_loop::closed(&operations))
            && crate::jit::fp_tape::Shape::recognize(&operations).is_none() {
            return None;
        }
        self.work.plans += 1;
        self.work.emitted_nodes += operations.len() as u64;
        self.work.handoffs += handoffs as u64;
        Some(Plan {
            entry,
            operations,
            dependencies,
            handoffs, fanout, tree: false,
        })
    }
}

#[cfg(test)]
#[path = "../../test/unit/jit/region.rs"]
mod tests;
