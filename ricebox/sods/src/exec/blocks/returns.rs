//! Periodically feed actual transfers back to the same observed graph.
//! Samples persist across grants. No sample is ever replayed or executed.
use super::{Code, Memory, SpanIndex};
use crate::jit::region::Plan;
use crate::jit::region::Graph;
use crate::jit::region::{OBSERVED_LIMIT, Target, Exit, ExitKind};
use crate::arch::x86::decode::Instruction;
use std::cell::RefCell;

type Edge = (u64, u64);
// Keep two observations of up to 32 successive transfers.
const WINDOW: usize = 64;
// Pay for a bounded collection of graph walks from completed work.
const PERIOD: u32 = (crate::exec::profile::COLD_WORK as u32) * OBSERVED_LIMIT as u32;
pub(super) const SAMPLE: u64 = 1;
/// What one more operation of a tree costs, in transfers the guest could
/// have made instead: its code is written and compiled again, and starts
/// over in the engine's slowest tier.
pub(super) const FUSED: u64 = 4096;

pub(super) struct History {
    remaining: u32,
    // All instructions run so far, and those run while samples were taken.
    // One observed transfer stands for `total / sampled` real ones.
    total: u64,
    sampled: std::cell::Cell<u64>,
    opened: std::cell::Cell<u64>,
    edges: RefCell<Vec<Edge>>,
    // The running request, while this window is the active one.
    pub(super) replay: u32,
    prior: Option<u64>,
    tried: Vec<u64>,
    profile: RefCell<Profile>,
}

impl Default for History {
    fn default() -> Self {
        Self { remaining: PERIOD, total: 0, sampled: Default::default(), opened: Default::default(), edges: RefCell::default(), replay: 0, prior: None, tried: Vec::new(), profile: Default::default() }
    }
}

impl History {
    pub(super) fn observe(&self, entry: u64, from: u64, to: u64, replay: u32) {
        self.profile.borrow_mut().observe(entry, from, to, replay);
    }

    pub(super) fn due(&self) -> bool { self.remaining == 0 }
    pub(super) fn charge(&mut self, transferred: u32, paid: u32) {
        // Include progress beyond the last transfer and short calls which
        // return to the owner. A single long body earns at most one review.
        self.remaining = self.remaining.saturating_sub(transferred + (paid - transferred).min(OBSERVED_LIMIT as u32));
        self.total += u64::from(paid);
    }
    /// Whether transfers seen `samples` times were as dear as this many
    /// operations. A tree waits until it would have paid for itself, so all
    /// trees together cost no more than the transfers they could have saved.
    pub(super) fn affords(&self, samples: u64, operations: usize) -> bool {
        let price = operations as u128 * u128::from(FUSED * self.sampled.get().max(1));
        self.sampled.get() != 0 && u128::from(samples) * u128::from(self.total) >= price
    }
    /// `paid` instructions of the current run came before this edge.
    pub(super) fn push(&self, edge: Edge, paid: u32) -> bool {
        let mut edges = self.edges.borrow_mut();
        if edges.len() < WINDOW {
            let now = self.total + u64::from(paid);
            if edges.is_empty() { self.opened.set(now); }
            edges.push(edge);
            if edges.len() == WINDOW {
                self.sampled.set(self.sampled.get() + now.saturating_sub(self.opened.get()).max(1));
            }
        }
        edges.len() == WINDOW
    }
}

// Only sampled edges pay for profiling. A collision forgets evidence;
// it cannot authorize a transfer. Size is independent of address span.
#[derive(Default)]
struct Profile(Vec<Heat>);

/// How often one edge left the plan of `entry`, how much of that an earlier
/// tree has already used, and the count at the last attempt. `before` is
/// the count when the request `replay` first took the edge.
#[derive(Default, Clone, Copy)]
struct Heat { edge: Edge, entry: u64, count: u32, spent: u32, tried: u32, replay: u32, before: u32 }

impl Profile {
    const HOT: u32 = 32;
    const SLOTS: usize = 4096;
    fn slot((from, to): Edge) -> usize {
        (from ^ to.rotate_left(7) ^ (to >> 12)) as usize & (Self::SLOTS - 1)
    }

    fn observe(&mut self, entry: u64, from: u64, to: u64, replay: u32) {
        if self.0.is_empty() { self.0.resize(Self::SLOTS, Heat::default()); }
        let edge = (from, to);
        let heat = &mut self.0[Self::slot(edge)];
        if heat.edge != edge { *heat = Heat { edge, ..Heat::default() }; }
        if heat.replay != replay { (heat.replay, heat.before) = (replay, heat.count); }
        heat.entry = entry;
        heat.count = heat.count.saturating_add(1);
    }

    fn count(&self, edge: Edge) -> u32 {
        self.0.get(Self::slot(edge)).filter(|h| h.edge == edge).map_or(0, |h| h.count)
    }

    /// How many of the observed transfers stay inside `plan`, and how many
    /// of those no earlier tree was built from.
    fn kept(&self, plan: &Plan) -> (u64, u64) {
        let ops = &plan.operations;
        let edges: std::collections::HashSet<Edge> = ops.iter().flat_map(|op| {
            [op.taken, op.fallthrough].into_iter().filter_map(|edge| match edge {
                Target::Inside(j) => Some((op.pc, ops[j as usize].pc)),
                _ => None,
            })
        }).collect();
        edges.into_iter().filter_map(|edge| self.0.get(Self::slot(edge)).filter(|h| h.edge == edge))
            .fold((0, 0), |(all, fresh), h| (all + u64::from(h.count), fresh + u64::from(h.count - h.spent)))
    }

    /// Where each dynamic transfer went most, if at least `least` times.
    fn successors(&self, least: u32) -> std::collections::HashMap<u64, (u32, u64)> {
        let mut to = std::collections::HashMap::new();
        for h in self.0.iter().filter(|h| h.count >= least) {
            let best = to.entry(h.edge.0).or_insert((0, 0));
            *best = (*best).max((h.count, h.edge.1));
        }
        to
    }

    /// The hottest edge no tree has used yet. A used or attempted edge
    /// returns only with twice the evidence.
    /// Evidence of the request `alone` does not wait for a review.
    fn take(&mut self, alone: Option<u32>) -> Option<u64> {
        let heat = self.0.iter_mut().filter(|h| {
            let before = if alone.is_some_and(|replay| replay != h.replay) { h.count }
                else { alone.map_or(0, |_| h.before.max(h.tried)) };
            h.count >= Self::HOT.max(2 * h.tried) && h.count - before >= Self::HOT
        }).max_by_key(|h| h.count)?;
        heat.tried = heat.count;
        Some(heat.entry)
    }

    /// Keep what trees were built from: those edges still need twice that.
    fn forget(&mut self) {
        for h in &mut self.0 { (h.count, h.before, h.tried, h.replay) = (h.spent, h.spent, h.spent, 0); }
    }

    fn spend(&mut self, edges: &[Edge]) {
        for &edge in edges {
            let heat = &mut self.0[Self::slot(edge)];
            if heat.edge == edge { (heat.spent, heat.tried) = (heat.count, heat.count); }
        }
    }
}

/// One operation of a source plan, under the calls that lead to it.
type Place<'a> = (&'a Plan, usize, usize);

/// Walk the source plans once from `start`, an entry of `root`, and follow
/// the edges seen at least `least` times out of them, hottest first, while
/// the body has room. An edge that no longer fits leaves the tree and
/// enters one of its own, so a cold edge never displaces a hotter one.
/// A location is an ordinal in a source plan under the calls that lead to
/// it, so a shared suffix, a loop and two occurrences of the same RIP
/// retain the same meaning as before fusion. A return continues behind its
/// own call. A return out of the tree or an indirect transfer continues
/// where it went most often. Both are guesses: the generated code compares
/// the actual address, which is all `Execution.tree_eq` needs. Page
/// boundaries only enter the receipts collected by the ordinary binder.
fn fuse<'a>((root, start): (&'a Plan, usize), profile: &Profile, least: u32, used: &mut Vec<Edge>,
    target: impl Fn(u64) -> Option<(&'a Plan, usize)>) -> Option<Plan> {
    use Target::{Inside, Outside};
    let mut queue: Vec<Place<'a>> = vec![(root, start, 0)];
    let mut seen = std::collections::HashMap::from([((root.entry, start, 0usize), 0u32)]);
    // Calls on the way to a place: the call and where it returns to.
    let mut calls: Vec<Option<(Place<'a>, Place<'a>)>> = vec![None];
    let mut known = std::collections::HashMap::new();
    let mut out = Plan {
        entry: root.operations.get(start)?.pc, operations: vec![], dependencies: vec![], handoffs: 0, fanout: Vec::new(), tree: true,
    };
    let successors = profile.successors(least);
    let find = |pc| target(pc).filter(|(p, i)| p.operations.get(*i).is_some_and(|op| op.pc == pc));
    used.clear();
    // Edges that may join: how often each was taken, the operation and arm
    // it leaves, and where it goes. Equal ones join in the order found.
    let mut open = std::collections::BinaryHeap::new();
    let mut ends: Vec<(usize, bool, Place<'a>, Option<Edge>)> = Vec::new();
    // The edge being joined, and where everything stood before it.
    let mut joined: Option<(usize, bool, Target, [usize; 4])> = None;
    loop {
        while out.operations.len() < queue.len() && queue.len() <= OBSERVED_LIMIT {
            let at = out.operations.len();
            let (source, ordinal, call) = queue[at];
            let mut op = *source.operations.get(ordinal)?;
            let next = op.pc.wrapping_add(u64::from(op.rule.length));
            let calling = matches!(op.rule.instruction, Instruction::Call(_) | Instruction::Indirect(true, _));
            // A call that is already on the way starts a recursion. Its
            // levels share one body, whose returns leave the known calls.
            let nested = std::iter::successors(calls[call], |&((.., outer), _)| calls[outer])
                .any(|((p, i, _), _)| (p.entry, i) == (source.entry, ordinal));
            let inner = if calling && !nested {
                let behind = match op.fallthrough {
                    Inside(i) if source.operations[i as usize].pc == next => Some((source, i as usize)),
                    _ => find(next),
                };
                behind.map(|(p, i)| *known.entry((source.entry, ordinal, call)).or_insert_with(|| {
                    calls.push(Some(((source, ordinal, call), (p, i, call))));
                    calls.len() - 1
                })).unwrap_or(0)
            } else { 0 };
            let returns = matches!(op.rule.instruction, Instruction::Return(_)).then(|| calls[call]).flatten().map(|(_, back)| back);
            let mut label = |place: Place<'a>| {
                *seen.entry((place.0.entry, place.1, place.2)).or_insert_with(|| {
                    queue.push(place);
                    (queue.len() - 1) as u32
                })
            };
            let mut join = |heat: u32, taken, place: Place<'a>, edge| {
                open.push((heat, std::cmp::Reverse(ends.len())));
                ends.push((at, taken, place, edge));
            };
            if let Some(place) = returns {
                // The way back belongs to the call that led here.
                op.fallthrough = Outside(Exit { pc: next, kind: ExitKind::Cold });
                // A place of its own region is none of this tree's. The
                // return stays outside if the way back does not fit.
                if let Inside(_) = op.taken { op.taken = op.fallthrough; }
                join(u32::MAX, true, place, None);
            } else {
                for (taken, edge) in [(true, &mut op.taken), (false, &mut op.fallthrough)] {
                    let below = if calling && taken { inner } else { call };
                    match *edge {
                        Inside(i) => *edge = Inside(label((source, i as usize, below))),
                        Outside(_) if taken && matches!(op.rule.instruction, Instruction::Return(_) | Instruction::Indirect(..)) => {
                            if let Some(&(heat, pc)) = successors.get(&op.pc) && let Some((p, i)) = find(pc) {
                                join(heat, taken, (p, i, below), Some((op.pc, pc)));
                            }
                        }
                        Outside(exit) => {
                            // Only a real control successor can replace a side exit.
                            let direct = match op.rule.instruction {
                                Instruction::Branch(..) => true,
                                Instruction::Jump(_) | Instruction::Call(_) | Instruction::String { .. } => taken,
                                _ => taken && op.rule.flags & crate::arch::x86::decode::RULE_SEQ != 0,
                            };
                            let heat = profile.count((op.pc, exit.pc));
                            if direct && heat >= least && let Some((p, i)) = find(exit.pc) {
                                join(heat, taken, (p, i, below), Some((op.pc, exit.pc)));
                            }
                        }
                    }
                }
                for j in source.fanout(ordinal) { let j = label((source, j as usize, call)); out.fanout.push((at as u32, j)); }
            }
            out.operations.push(op);
            out.dependencies.push(*source.dependencies.get(ordinal)?);
        }
        if queue.len() > OBSERVED_LIMIT {
            // Too large with this edge: the tree goes on without it.
            let (from, taken, target, [places, fans, edges, uses]) = joined?;
            for (p, i, call) in queue.drain(places..) { seen.remove(&(p.entry, i, call)); }
            out.operations.truncate(places);
            out.dependencies.truncate(places);
            out.fanout.truncate(fans);
            ends.truncate(edges);
            open.retain(|&(_, std::cmp::Reverse(i))| i < edges);
            let op = &mut out.operations[from];
            *(if taken { &mut op.taken } else { &mut op.fallthrough }) = target;
            used.truncate(uses);
        }
        let Some((_, std::cmp::Reverse(i))) = open.pop() else { break };
        let (at, taken, place, edge) = ends[i];
        let op = &mut out.operations[at];
        let arm = if taken { &mut op.taken } else { &mut op.fallthrough };
        joined = Some((at, taken, *arm, [queue.len(), out.fanout.len(), ends.len(), used.len()]));
        *arm = Inside(*seen.entry((place.0.entry, place.1, place.2)).or_insert_with(|| {
            queue.push(place);
            queue.len() as u32 - 1
        }));
        used.extend(edge);
    }
    out.handoffs = out.operations.iter().flat_map(|op| [op.taken, op.fallthrough])
        .filter(|edge| matches!(edge, Outside(exit) if exit.kind == ExitKind::Handoff)).count();
    (!used.is_empty()).then_some(out)
}

// Compare actual destinations. Different arms can leave through different
// instructions and still reach the same next entry.
// The repeated suffix is evidence for planning, never a branch predicate.
fn period(edges: &[Edge]) -> Option<usize> {
    // Prefix function on the reversed observations. The same return
    // address can occur several times within one period.
    let mut common = [0; WINDOW];
    let at = |i: usize| edges[edges.len() - 1 - i].1;
    for i in 1..edges.len() {
        let mut n = common[i - 1];
        while n != 0 && at(i) != at(n) { n = common[n - 1]; }
        n += usize::from(at(i) == at(n));
        common[i] = n;
        if n > 1 && n * 2 == i + 1 { return Some(n); }
    }
    None
}

impl Code {
    /// A grant ends where the next sample is due. Were it to start with the
    /// next grant that happens to begin, a loop that runs on inside one
    /// grant would never be seen, however hot: grants begin behind faults
    /// and interrupts, not in loops.
    #[inline]
    pub(crate) fn until_sample(&self) -> u32 {
        // A lone region has no other to transfer to.
        if self.returns.due() || self.live_entries < 2 { u32::MAX } else { self.returns.remaining }
    }

    #[inline]
    pub(crate) fn close_returns(&mut self, graph: &mut Graph, index: &SpanIndex, memory: &Memory,
        parked: &[Box<crate::exec::Window>], replay: u32, review: bool) -> Option<Plan> {
        self.returns.replay = replay;
        if !self.returns.due() || self.returns.edges.get_mut().len() < WINDOW { return None; }
        self.returns.remaining = PERIOD;
        let alone = (!review).then_some(replay);
        while let Some(entry) = self.returns.profile.get_mut().take(alone) {
            if let Some(tree) = self.tree(entry, parked) {
                self.returns.edges.get_mut().clear();
                return Some(tree);
            }
        }
        if !review {
            self.returns.edges.get_mut().clear();
            return None;
        }
        self.review_returns(graph, index, memory, parked)
    }

    pub(crate) fn forget_evidence(&mut self) {
        self.returns.edges.get_mut().clear();
        self.returns.profile.get_mut().forget();
        self.returns.prior = None;
    }

    #[cold]
    fn tree(&self, entry: u64, parked: &[Box<crate::exec::Window>]) -> Option<Plan> {
        let mut profile = self.returns.profile.borrow_mut();
        let mut used = Vec::new();
        let find = |pc| {
            let code = self.owner(pc, parked)?;
            let (id, start) = code.target(pc)?;
            let v = code.entries[id as usize].version.as_ref()?;
            if v.kernel.is_some() { return None; }
            let at = if start == 0 { 0 } else { usize::from(v.heads.get(start as u16 as usize)?.ordinal) };
            Some((&v.plan, at))
        };
        // Transfers into the middle of a region never reach the tree of its
        // entry. The place they arrive at becomes a root of its own.
        let root = find(entry)?;
        let plan = fuse(root, &profile, Profile::HOT / 2, &mut used, find)?;
        // Of two trees with one root, the better one keeps more of the
        // observed transfers inside. Its size says nothing about that.
        let old = self.root(entry).and_then(|id| self.entries[id as usize].trace.as_ref()).filter(|t| !t.retired.get());
        let (all, fresh) = profile.kept(&plan);
        if old.is_some_and(|t| profile.kept(&t.span.plan).0 >= all) || !self.returns.affords(fresh, plan.operations.len()) {
            return None;
        }
        profile.spend(&used);
        Some(plan)
    }

    #[cold]
    fn review_returns(&mut self, graph: &mut Graph, index: &SpanIndex, memory: &Memory,
        parked: &[Box<crate::exec::Window>]) -> Option<Plan> {
        let edges = self.returns.edges.get_mut();
        let n = period(edges).unwrap_or(0);
        let mut lap = edges[WINDOW-n..].to_vec();
        edges.clear();
        let anchor = lap.iter().map(|e| e.1).filter(|&pc| self.offset(pc).is_some()).min();
        let previous = std::mem::replace(&mut self.returns.prior, anchor);
        let entry = anchor?;
        if previous != anchor { return None; }
        if self.root(entry).is_some_and(|id| self.entries[id as usize].trace.as_ref().is_some_and(|t| !t.retired.get())) { return None; }
        let first = lap.iter().position(|e| e.1 == entry)?;
        lap.rotate_left(first);
        let heads = lap.iter().map(|e| e.1);
        if self.returns.tried.iter().copied().eq(heads.clone()) { return None; }
        self.returns.tried.clear();
        self.returns.tried.extend(heads);

        // Rotate to the same head on every observation. The next actual
        // departure ends this occurrence, even for a shared call target.
        let mut plan = Plan { entry, operations: Vec::new(), dependencies: Vec::new(), handoffs: 0, fanout: Vec::new(), tree: false };
        let mut owner = None;
        let mut crossed = false;
        for i in 0..n {
            let pc = lap[i].1;
            let (last, to) = lap[(i + 1) % n];
            let code = self.owner(pc, parked)?;
            if let Some((id, start)) = code.target(pc) {
                let key = (code.base, id);
                crossed |= owner.replace(key).is_some_and(|prior| prior != key);
                let v = code.entries[id as usize].version.as_ref()?;
                if v.kernel.is_some() { return None; }
                let ordinal = if start == 0 { 0 } else { v.heads.get(start as u16 as usize)?.ordinal as usize };
                if v.plan.operations.get(ordinal)?.pc != pc { return None; }
                append(&mut plan, &v.plan, ordinal, last, to, i+1 == n)?;
            } else {
                // A real grant may have left generated code in the middle
                // of the cycle. Use only observed starts for that interval.
                if code.base != self.base { return None; }
                let fragment = graph.plan_with_local(pc, index, false, Some(memory), |_| false)?;
                append(&mut plan, &fragment, 0, last, to, i+1 == n)?;
                crossed = true;
            }
        }
        crossed.then_some(plan)
    }
}

/// Retain all paths between an actual entry and its observed departure.
/// Ordinals, not PCs, identify the occurrences of a shared instruction.
/// Alternate exits still materialize their true PC and all live state.
fn append(
    out: &mut Plan, source: &Plan, start: usize, last: u64, next: u64, close: bool,
) -> Option<()> {
    use Target::{Inside, Outside};
    let ops = &source.operations;
    if ops.len() > OBSERVED_LIMIT || ops.len() != source.dependencies.len() { return None; }
    let mut queue = vec![start];
    let mut seen = vec![false; ops.len()];
    seen[start] = true;
    let mut incoming = vec![Vec::new(); ops.len()];
    let mut exits = Vec::new();
    let mut observed = false;
    // A direct edge has a statically checked destination. Retain every
    // such arm leading to this occurrence, including untaken alternatives.
    // An indirect departure must still compare its runtime target.
    let joins = |op: &crate::jit::region::Operation| {
        let after = op.pc.wrapping_add(u64::from(op.rule.length));
        match op.rule.instruction {
            Instruction::Branch(_, d) | Instruction::Jump(d) | Instruction::Call(d)
                if after.wrapping_add_signed(d) == next => Some(true),
            Instruction::Branch(..) if after == next => Some(false),
            Instruction::Return(_) | Instruction::Indirect(..) if op.pc == last => Some(true),
            _ if op.pc == last && op.rule.flags & crate::arch::x86::decode::RULE_SEQ != 0 && after == next => Some(true),
            _ => None,
        }
    };
    let mut at = 0;
    while at < queue.len() {
        let i = queue[at];
        at += 1;
        let op = ops[i];
        let join = joins(&op);
        if join.is_some() {
            observed |= op.pc == last;
            exits.push(i);
        }
        for (taken, edge) in [(true, op.taken), (false, op.fallthrough)] {
            if join == Some(taken) { continue; }
            if let Inside(j) = edge {
                let j = j as usize;
                incoming[j].push(i);
                if !std::mem::replace(&mut seen[j], true) { queue.push(j); }
            }
        }
    }
    if !observed { return None; }
    seen.fill(false);
    let mut stack = exits;
    for &i in &stack { seen[i] = true; }
    while let Some(j) = stack.pop() {
        for &i in &incoming[j] {
            if !std::mem::replace(&mut seen[i], true) { stack.push(i); }
        }
    }
    queue.retain(|&i| seen[i]);
    let end = out.operations.len() + queue.len();
    if end > OBSERVED_LIMIT { return None; }
    let mut rank = vec![0; ops.len()];
    for (i, &id) in queue.iter().enumerate() { rank[id] = (out.operations.len() + i) as u32; }
    let boundary = |pc| Outside(Exit { pc, kind: ExitKind::Handoff });
    let remap = |edge| match edge {
        Inside(j) if seen[j as usize] => Inside(rank[j as usize]),
        Inside(j) => boundary(ops[j as usize].pc),
        other => other,
    };
    for i in queue {
        let mut op = ops[i];
        op.taken = remap(op.taken);
        op.fallthrough = remap(op.fallthrough);
        if let Some(taken) = joins(&op) {
            let dest = Inside(if close { 0 } else { end as u32 });
            if taken { op.taken = dest; } else { op.fallthrough = dest; }
            if matches!(op.rule.instruction, Instruction::Return(_) | Instruction::Indirect(..)) {
                op.fallthrough = boundary(op.pc.wrapping_add(u64::from(op.rule.length)));
            }
        }
        out.handoffs += usize::from(matches!(op.taken, Outside(e) if matches!(e.kind, ExitKind::Handoff)));
        out.operations.push(op);
        out.dependencies.push(source.dependencies[i]);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{mem::index::{ByteSource, SpanIndex}, jit::region::Operation, exec::rules::Rule};
    use Target::{Inside, Outside};

    #[test]
    fn recurring_edges_can_span_grants_and_repeat_within_the_period() {
        let mut history = History::default();
        history.charge(PERIOD - 1, PERIOD - 1);
        assert!(!history.due());
        history.charge(0, 1);
        assert!(history.due());
        let lap = [(1, 2), (2, 3), (1, 2), (2, 4), (1, 2)];
        for edge in lap.into_iter().chain(lap) { assert!(!history.push(edge, 0)); }
        let mut edges = history.edges.borrow_mut();
        assert_eq!(period(&edges), Some(lap.len()));
        edges[1].0 = 6;
        assert_eq!(period(&edges), Some(lap.len()));
        edges[1].1 = 5;
        assert_eq!(period(&edges), None);
    }

    #[test]
    fn a_tree_returns_behind_the_call_it_followed_and_keeps_the_hottest_edges() {
        let mut index = SpanIndex::new(64);
        let cold = |pc| Outside(Exit { pc, kind: ExitKind::Cold });
        let mut plan = |ops: Vec<(u64, Instruction, Target, Target)>| {
            let operations: Vec<_> = ops.into_iter().map(|(pc, ins, taken, fallthrough)|
                Operation { pc, rule: Rule::new(ins, 1), taken, fallthrough }).collect();
            let dependencies = operations.iter().map(|op| {
                index.insert(op.pc, 0, &[ByteSource { frame: 0, offset: op.pc as u16, mapping: 0 }]).unwrap()
            }).collect();
            Plan { entry: operations[0].pc, operations, dependencies, handoffs: 0, fanout: Vec::new(), tree: false }
        };
        // Two calls of one callee, then a branch to a rare place.
        let root = plan(vec![
            (1, Instruction::Call(18), cold(20), Inside(1)),
            (2, Instruction::Call(17), cold(20), Inside(2)),
            (3, Instruction::Branch(4, 26), cold(30), cold(4)),
        ]);
        let callee = plan(vec![(20, Instruction::Nop, Inside(1), cold(21)), (21, Instruction::Return(0), cold(2), cold(3))]);
        let rare = plan(vec![(30, Instruction::Nop, cold(31), cold(31))]);
        let mut profile = Profile::default();
        for (edge, count) in [((1, 20), 64), ((2, 20), 64), ((3, 30), 16)] {
            for _ in 0..count { profile.observe(1, edge.0, edge.1, 1); }
        }
        let find = |pc| [&root, &callee, &rare].into_iter().find(|p| p.entry == pc).map(|p| (p, 0));
        let mut used = Vec::new();
        let tree = fuse((&root, 0), &profile, 32, &mut used, find).unwrap();
        let at = |edge| if let Inside(i) = edge { i as usize } else { panic!() };
        let ops = &tree.operations;
        // Each copy of the callee returns to its own caller.
        for call in 0..2u64 {
            let i = ops.iter().position(|op| op.pc == 1 + call).unwrap();
            let ret = at(ops[at(ops[i].taken)].taken);
            assert_eq!((ops[ret].pc, ops[at(ops[ret].taken)].pc), (21, 2 + call));
        }
        assert_eq!((ops.len(), &used[..]), (7, &[(1, 20), (2, 20)][..]));
        assert_eq!(fuse((&root, 0), &profile, 16, &mut used, find).unwrap().operations.len(), 8);
        // A spent edge needs twice the evidence.
        profile.spend(&used);
        assert_eq!(profile.take(None), None);
        for _ in 0..64 { profile.observe(1, 2, 20, 1); }
        assert_eq!(profile.take(None), Some(1));
        assert_eq!(profile.take(None), None);

        // One request earns a tree alone only by its own evidence.
        for _ in 0..200 { profile.observe(1, 2, 20, 2); }
        assert_eq!(profile.take(Some(3)), None);
        assert_eq!(profile.take(Some(2)), Some(1));
        for (replay, n) in [(2, 328), (3, 31)] { for _ in 0..n { profile.observe(1, 2, 20, replay); } }
        assert_eq!(profile.take(Some(3)), None);
        profile.observe(1, 2, 20, 3);
        assert_eq!(profile.take(Some(3)), Some(1));
    }

    #[test]
    fn a_function_that_calls_itself_inside_its_region_still_gets_a_tree() {
        let mut index = SpanIndex::new(64);
        let cold = |pc| Outside(Exit { pc, kind: ExitKind::Cold });
        let mut plan = |ops: Vec<(u64, Instruction, Target, Target)>| {
            let operations: Vec<_> = ops.into_iter().map(|(pc, ins, taken, fallthrough)|
                Operation { pc, rule: Rule::new(ins, 1), taken, fallthrough }).collect();
            let dependencies = operations.iter().map(|op| {
                index.insert(op.pc, 0, &[ByteSource { frame: 0, offset: op.pc as u16, mapping: 0 }]).unwrap()
            }).collect();
            Plan { entry: operations[0].pc, operations, dependencies, handoffs: 0, fanout: Vec::new(), tree: false }
        };
        // Two calls of itself, as in a walk over a binary tree.
        let walk = plan(vec![
            (1, Instruction::Branch(4, 9), cold(10), Inside(1)),
            (2, Instruction::Call(-2), Inside(0), Inside(2)),
            (3, Instruction::Call(-3), Inside(0), Inside(3)),
            (4, Instruction::Return(0), cold(3), cold(4)),
        ]);
        let leaf = plan(vec![(10, Instruction::Nop, Inside(1), cold(11)), (11, Instruction::Return(0), cold(3), cold(4))]);
        let mut profile = Profile::default();
        for _ in 0..64 { profile.observe(1, 1, 10, 1); }
        let find = |pc| [&walk, &leaf].into_iter().find(|p| p.entry == pc).map(|p| (p, 0));
        let mut used = Vec::new();
        let tree = fuse((&walk, 0), &profile, 32, &mut used, find).unwrap();
        let ops = &tree.operations;
        let at = |edge| if let Inside(i) = edge { i as usize } else { panic!() };
        // The first level of either call returns behind that call, and a
        // call that is already on the way enters the outermost level again.
        let first = at(ops[0].fallthrough);
        let body = at(ops[first].taken);
        assert_eq!(at(ops[at(ops[at(ops[body].taken)].taken)].taken), at(ops[first].fallthrough));
        assert_eq!(at(ops[at(ops[body].fallthrough)].taken), 0);
        assert_eq!(ops.iter().filter(|op| op.pc == 1).count(), 5);
    }

    #[test]
    fn a_tree_starts_inside_a_region_guesses_dynamic_targets_and_leaves_out_what_does_not_fit() {
        use crate::arch::x86::decode::{Operand, Register, Segment, StringOp, Width};
        let mut index = SpanIndex::new(1 << 12);
        let cold = |pc| Outside(Exit { pc, kind: ExitKind::Cold });
        let mut plan = |ops: Vec<(u64, Instruction, Target, Target)>| {
            let operations: Vec<_> = ops.into_iter().map(|(pc, ins, taken, fallthrough)|
                Operation { pc, rule: Rule::new(ins, 1), taken, fallthrough }).collect();
            let dependencies = operations.iter().map(|op| {
                index.insert(op.pc, 0, &[ByteSource { frame: 0, offset: op.pc as u16, mapping: 0 }]).unwrap()
            }).collect();
            Plan { entry: operations[0].pc, operations, dependencies, handoffs: 0, fanout: Vec::new(), tree: false }
        };
        let fill = Instruction::String {
            op: StringOp::Store, width: Width::Qword, repeat: 0xf3, narrow: false, segment: Segment::Flat,
        };
        let through = Instruction::Indirect(true, Operand::Register(Register { index: 0, high: false }));
        let root = plan(vec![
            (1, Instruction::Nop, Inside(1), cold(2)),
            (2, through, cold(0), Inside(2)),
            (3, fill, cold(4), cold(4)),
        ]);
        let behind = plan(vec![(4, Instruction::Return(0), cold(0), cold(5))]);
        let [one, two] = [20, 30].map(|pc| plan(vec![(pc, Instruction::Return(0), cold(0), cold(pc + 1))]));
        let long = plan((0..OBSERVED_LIMIT as u64).map(|i|
            (1000 + i, Instruction::Nop, if i + 1 < OBSERVED_LIMIT as u64 { Inside(i as u32 + 1) } else { cold(9) }, cold(9))).collect());
        let mut profile = Profile::default();
        for (edge, count) in [((2, 20), 40), ((2, 30), 64), ((3, 4), 64), ((4, 1000), 64)] {
            for _ in 0..count { profile.observe(2, edge.0, edge.1, 1); }
        }
        let find = |pc| [&root, &behind, &one, &two, &long].into_iter().find(|p| p.entry == pc).map(|p| (p, 0));
        let mut used = Vec::new();
        // Everything together exceeds one body.
        let tree = fuse((&root, 1), &profile, 32, &mut used, find).unwrap();
        let pcs: Vec<_> = tree.operations.iter().map(|op| op.pc).collect();
        assert_eq!((tree.entry, &pcs[..]), (2, &[2, 3, 30, 4][..]));
        let edges: Vec<_> = tree.operations.iter().map(|op| [op.taken, op.fallthrough].map(|edge| match edge {
            Inside(i) => Some(i),
            Outside(_) => None,
        })).collect();
        // The call goes where it went most and its return comes back here.
        assert_eq!((edges[0], edges[2][0]), ([Some(2), Some(1)], Some(1)));
        // The string continues behind its last element.
        assert_eq!((edges[1][0], edges[3][0]), (Some(3), None));
        assert_eq!(used, [(2, 30), (3, 4)]);
    }

    #[test]
    fn a_colder_edge_met_first_never_displaces_a_hotter_one() {
        let mut index = SpanIndex::new(1 << 12);
        let cold = |pc| Outside(Exit { pc, kind: ExitKind::Cold });
        let mut line = |pc: u64, n: u64, end: Instruction| {
            let operations: Vec<_> = (0..n).map(|i| Operation {
                pc: pc + i, rule: Rule::new(if i + 1 < n { Instruction::Nop } else { end }, 1),
                taken: if i + 1 < n { Inside(i as u32 + 1) } else { cold(pc + n + 7) }, fallthrough: cold(pc + n),
            }).collect();
            let dependencies = operations.iter().map(|op| {
                index.insert(op.pc, 0, &[ByteSource { frame: 0, offset: op.pc as u16, mapping: 0 }]).unwrap()
            }).collect();
            Plan { entry: pc, operations, dependencies, handoffs: 0, fanout: Vec::new(), tree: false }
        };
        let mut root = line(1, 2, Instruction::Branch(4, 997));
        root.operations[1].taken = cold(1000);
        let half = OBSERVED_LIMIT as u64 / 2;
        let plans = [root, line(1000, half, Instruction::Branch(4, 1000)), line(3, half, Instruction::Jump(0))];
        let mut profile = Profile::default();
        for (edge, count) in [((2, 1000), 40), ((2, 3), 400)] {
            for _ in 0..count { profile.observe(1, edge.0, edge.1, 1); }
        }
        let find = |pc| plans.iter().find(|p| p.entry == pc).map(|p| (p, 0));
        let mut used = Vec::new();
        let tree = fuse((&plans[0], 0), &profile, 32, &mut used, find).unwrap();
        assert_eq!((&used[..], tree.operations.len()), (&[(2, 3)][..], half as usize + 2));
        // A larger tree with colder edges does not replace it.
        assert_eq!((profile.kept(&tree), profile.kept(&plans[1])), ((400, 400), (0, 0)));
        profile.spend(&used);
        assert_eq!(profile.kept(&tree), (400, 0));
    }

    #[test]
    fn a_return_whose_way_back_does_not_fit_leaves_the_tree() {
        let mut index = SpanIndex::new(1 << 12);
        let cold = |pc| Outside(Exit { pc, kind: ExitKind::Cold });
        let mut plan = |ops: Vec<(u64, Instruction, Target, Target)>| {
            let operations: Vec<_> = ops.into_iter().map(|(pc, ins, taken, fallthrough)|
                Operation { pc, rule: Rule::new(ins, 1), taken, fallthrough }).collect();
            let dependencies = operations.iter().map(|op| {
                index.insert(op.pc, 0, &[ByteSource { frame: 0, offset: op.pc as u16, mapping: 0 }]).unwrap()
            }).collect();
            Plan { entry: operations[0].pc, operations, dependencies, handoffs: 0, fanout: Vec::new(), tree: false }
        };
        // The region had already predicted where its return goes.
        let mut ops = vec![
            (1, Instruction::Branch(4, 18), cold(20), Inside(1)),
            (2, Instruction::Call(47), Inside(9), cold(3)),
        ];
        ops.extend((2..9).map(|i| (100 + i, Instruction::Nop, cold(9), cold(9))));
        ops.push((50, Instruction::Return(0), Inside(8), cold(51)));
        let root = plan(ops);
        let arm = plan(vec![(20, Instruction::Nop, cold(21), cold(21))]);
        let long = plan((0..OBSERVED_LIMIT as u64).map(|i|
            (3 + 1000 * i.min(1) + i, Instruction::Nop, if i + 1 < OBSERVED_LIMIT as u64 { Inside(i as u32 + 1) } else { cold(9) }, cold(9))).collect());
        let mut profile = Profile::default();
        for _ in 0..64 { profile.observe(1, 1, 20, 1); }
        let find = |pc| [&root, &arm, &long].into_iter().find(|p| p.entry == pc).map(|p| (p, 0));
        let tree = fuse((&root, 0), &profile, 32, &mut Vec::new(), find).unwrap();
        assert_eq!(tree.operations.iter().map(|op| op.pc).collect::<Vec<_>>(), [1, 2, 50, 20]);
        assert!(tree.operations.iter().flat_map(|op| [op.taken, op.fallthrough])
            .all(|edge| !matches!(edge, Inside(i) if i >= 4)));
        assert!(matches!(tree.operations[2].taken, Outside(_)));
    }

    #[test]
    fn a_shared_return_keeps_each_actual_successor_and_a_join_keeps_both_arms() {
        let mut index = SpanIndex::new(16);
        let boundary = |pc| Outside(Exit { pc, kind: ExitKind::Cold });
        let fragment = |pc, ins, taken, fallthrough| Operation {
            pc, rule: Rule::new(ins, 1), taken, fallthrough,
        };
        let operations = vec![
            fragment(1, Instruction::Branch(4, 1), Inside(2), Inside(1)),
            fragment(2, Instruction::Nop, Inside(2), boundary(3)),
            fragment(3, Instruction::Return(0), boundary(4), boundary(4)),
            fragment(4, Instruction::Jump(-2), boundary(3), boundary(5)),
        ];
        let dependencies = operations.iter().map(|op| {
            index.insert(op.pc, 0, &[ByteSource { frame: 0, offset: op.pc as u16, mapping: 0 }]).unwrap()
        }).collect();
        let source = Plan { entry: 1, operations, dependencies, handoffs: 0, fanout: Vec::new(), tree: false };
        let mut out = Plan { entry: 1, operations: vec![], dependencies: vec![], handoffs: 0, fanout: Vec::new(), tree: false };
        append(&mut out, &source, 0, 3, 4, false).unwrap();
        append(&mut out, &source, 3, 4, 3, false).unwrap();
        append(&mut out, &source, 2, 3, 1, true).unwrap();
        let ops = &out.operations;
        let (Inside(taken), Inside(other)) = (ops[0].taken, ops[0].fallthrough) else { panic!() };
        assert_eq!(ops[taken as usize].pc, 3);
        assert_eq!(ops[other as usize].pc, 2);
        assert!(matches!(ops[other as usize].taken, Inside(j) if j == taken));
        assert!(matches!((ops[taken as usize].taken, ops[4].taken), (Inside(3), Inside(0))));
        assert_eq!(out.dependencies[taken as usize], out.dependencies[4]);
        assert_eq!(out.operations.len(), out.dependencies.len());
        assert!(append(&mut out, &source, 3, 4, 2, true).is_none());

        // Two different direct departures reach the same header. Observing
        // just one must suffice to retain both returning arms.
        let mut source = source;
        source.operations[1] = fragment(2, Instruction::Jump(-2), boundary(1), boundary(3));
        source.operations[2] = fragment(3, Instruction::Jump(-3), boundary(1), boundary(4));
        let mut joined = Plan { entry: 1, operations: vec![], dependencies: vec![], handoffs: 0, fanout: Vec::new(), tree: false };
        append(&mut joined, &source, 0, 3, 1, true).unwrap();
        assert_eq!(joined.operations.len(), 3);
        assert!(joined.operations[1..].iter().all(|op| matches!(op.taken, Inside(0))));
    }
}
