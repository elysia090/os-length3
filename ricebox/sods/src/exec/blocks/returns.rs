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

pub(super) struct History {
    remaining: u32,
    edges: RefCell<Vec<Edge>>,
    prior: Option<u64>,
    tried: Vec<u64>,
    profile: RefCell<Profile>,
}

impl Default for History {
    fn default() -> Self {
        Self { remaining: PERIOD, edges: RefCell::default(), prior: None, tried: Vec::new(), profile: Default::default() }
    }
}

impl History {
    pub(super) fn observe(&self, entry: u64, from: u64, to: u64) {
        self.profile.borrow_mut().observe(entry, from, to);
    }

    pub(super) fn due(&self) -> bool { self.remaining == 0 }
    pub(super) fn charge(&mut self, transferred: u32, paid: u32) {
        // Include progress beyond the last transfer and short calls which
        // return to the owner. A single long body earns at most one review.
        self.remaining = self.remaining.saturating_sub(transferred + (paid - transferred).min(OBSERVED_LIMIT as u32));
    }
    pub(super) fn push(&self, edge: Edge) -> bool {
        let mut edges = self.edges.borrow_mut();
        if edges.len() < WINDOW { edges.push(edge); }
        edges.len() == WINDOW
    }
}

// Only sampled edges pay for profiling. A collision forgets evidence;
// it cannot authorize a transfer. Size is independent of address span.
#[derive(Default)]
struct Profile {
    counts: Vec<(Edge, u16)>,
    best: Option<(u64, u16)>,
}

impl Profile {
    const HOT: u16 = 32;
    fn slot((from, to): Edge) -> usize {
        (from ^ to.rotate_left(7) ^ (to >> 12)) as usize & 1023
    }

    fn observe(&mut self, entry: u64, from: u64, to: u64) {
        if self.counts.is_empty() { self.counts.resize(1024, Default::default()); }
        let edge = (from, to);
        let (key, count) = &mut self.counts[Self::slot(edge)];
        if *key != edge { *key = edge; *count = 0; }
        *count = count.saturating_add(1);
        // Failed attempts require exponentially more new evidence.
        if *count >= Self::HOT && count.is_power_of_two() && self.best.is_none_or(|(_, n)| *count > n) {
            self.best = Some((entry, *count));
        }
    }

    fn hot(&self, edge: Edge) -> bool {
        self.counts.get(Self::slot(edge)).is_some_and(|&(e, count)| e == edge && count >= Self::HOT / 2)
    }
}

/// Walk the selected graph once. A location is an ordinal in a source
/// plan, so a shared suffix, a loop and two occurrences of the same RIP
/// retain the same meaning as before fusion. Page boundaries only enter
/// the executable receipts collected by the ordinary binder.
fn fuse<'a>(root: &'a Plan, profile: &Profile,
    target: impl Fn(u64) -> Option<(&'a Plan, usize)>) -> Option<Plan> {
    use Target::{Inside, Outside};
    let mut queue = vec![(root, 0usize)];
    let mut seen = std::collections::HashMap::from([((root.entry, 0usize), 0u32)]);
    let mut out = Plan { entry: root.entry, operations: vec![], dependencies: vec![], handoffs: 0, fanout: Vec::new() };
    let mut crossed = false;
    while out.operations.len() < queue.len() {
        let (source, ordinal) = queue[out.operations.len()];
        let mut op = *source.operations.get(ordinal)?;
        for (taken, edge) in [(true, &mut op.taken), (false, &mut op.fallthrough)] {
            let next = match *edge {
                Inside(i) => Some((source, i as usize)),
                Outside(exit) => {
                    // Only a real control successor can replace a side exit.
                    // Keep return predictions and call continuations intact.
                    let direct = match op.rule.instruction {
                        Instruction::Branch(..) => true,
                        Instruction::Jump(_) | Instruction::Call(_) => taken,
                        _ => taken && op.rule.flags & crate::arch::x86::decode::RULE_SEQ != 0,
                    };
                    let dst = (direct && profile.hot((op.pc, exit.pc)))
                        .then(|| target(exit.pc)).flatten()
                        .filter(|(p, i)| p.operations.get(*i).is_some_and(|op| op.pc == exit.pc));
                    crossed |= dst.is_some_and(|(p, _)| p.entry != source.entry);
                    if dst.is_none() && exit.kind == ExitKind::Handoff { out.handoffs += 1; }
                    dst
                }
            };
            if let Some((plan, i)) = next {
                let label = seen.entry((plan.entry, i)).or_insert_with(|| {
                    queue.push((plan, i));
                    (queue.len() - 1) as u32
                });
                if queue.len() > OBSERVED_LIMIT / 2 { return None; }
                *edge = Inside(*label);
            }
        }
        out.operations.push(op);
        out.dependencies.push(*source.dependencies.get(ordinal)?);
    }
    crossed.then_some(out)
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
    #[inline]
    pub(crate) fn close_returns(&mut self, graph: &mut Graph, index: &SpanIndex, memory: &Memory,
        parked: &[Box<crate::exec::Window>], review: bool) -> Option<Plan> {
        if !self.returns.due() || self.returns.edges.get_mut().len() < WINDOW { return None; }
        self.returns.remaining = if memory.has_word_pages() { PERIOD / 4 } else { PERIOD };
        if !review {
            self.returns.edges.get_mut().clear();
            return None;
        }
        let candidate = self.returns.profile.get_mut().best.take();
        if memory.has_word_pages() && let Some((entry, _)) = candidate
            && let Some(tree) = self.tree(entry, parked)
        {
            self.returns.edges.get_mut().clear();
            return Some(tree);
        }
        self.review_returns(graph, index, memory, parked)
    }

    #[cold]
    fn tree(&self, entry: u64, parked: &[Box<crate::exec::Window>]) -> Option<Plan> {
        let root = &self.entries[self.root(entry)? as usize];
        if root.trace.as_ref().is_some_and(|t| !t.retired.get()) { return None; }
        let v = root.version.as_ref()?;
        if v.kernel.is_some() { return None; }
        let profile = self.returns.profile.borrow();
        fuse(&v.plan, &profile, |pc| {
            let code = self.owner(pc, parked)?;
            let (id, start) = code.target(pc)?;
            let v = code.entries[id as usize].version.as_ref()?;
            if v.kernel.is_some() { return None; }
            let at = if start == 0 { 0 } else { usize::from(v.heads.get(start as u16 as usize)?.ordinal) };
            Some((&v.plan, at))
        })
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
        let mut plan = Plan { entry, operations: Vec::new(), dependencies: Vec::new(), handoffs: 0, fanout: Vec::new() };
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
        for edge in lap.into_iter().chain(lap) { assert!(!history.push(edge)); }
        let mut edges = history.edges.borrow_mut();
        assert_eq!(period(&edges), Some(lap.len()));
        edges[1].0 = 6;
        assert_eq!(period(&edges), Some(lap.len()));
        edges[1].1 = 5;
        assert_eq!(period(&edges), None);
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
        let source = Plan { entry: 1, operations, dependencies, handoffs: 0, fanout: Vec::new() };
        let mut out = Plan { entry: 1, operations: vec![], dependencies: vec![], handoffs: 0, fanout: Vec::new() };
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
        let mut joined = Plan { entry: 1, operations: vec![], dependencies: vec![], handoffs: 0, fanout: Vec::new() };
        append(&mut joined, &source, 0, 3, 1, true).unwrap();
        assert_eq!(joined.operations.len(), 3);
        assert!(joined.operations[1..].iter().all(|op| matches!(op.taken, Inside(0))));
    }
}
