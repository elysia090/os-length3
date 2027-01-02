//! An owner-local register computation with exact guest instruction cuts.
//! Never lower a covered PC into a second entry or compile an indirect
//! arrival as a separate prefix. A real taken edge can continue in place.
use super::*;
use crate::exec::profile::HotLoops;
use crate::{
    mem::index::{CodeIndexOwner, SpanIndex},
    jit::witness::WitnessedRun,
    mem::CodeOwner,
    exec::rules::EntryDecode,
    exec::CutRefusal,
    solver::cut::{CheckedCut, Trace},
};
use crate::{
    ir::Op,
    solver::polynomial::{Polynomial, normalize},
};

pub(super) enum Reached<'a> {
    Checked(&'a CheckedCut),
    Refused(CutRefusal),
    Other(&'a Span),
}

#[derive(Default)]
pub(super) struct RegisterSpans {
    // Half-open intervals are disjoint. Keep refused exact PCs separate;
    // a refusal in the middle of an instruction must not spoil a floor lookup.
    checked: BTreeMap<u64, Box<CheckedCut>>,
    starts: Starts,
    pub(super) revision: u64,
    refused: BTreeMap<u64, CutRefusal>,
    // Loops left to translation, as half-open intervals, and what the
    // checked ones have cost beyond what they gained.
    released: Vec<(u64, u64)>,
    losses: BTreeMap<u64, u32>,
    refused_owner: Option<(CodeOwner, CodeIndexOwner)>,
    other: BTreeMap<u64, Box<Span>>,
}

/// Exact instruction starts, indexed by the width and phase of a caller's
/// run. Refused starts may be inside the bytes of a checked instruction,
/// so isolated points must not hide a long progression when seeking by end.
#[derive(Default)]
struct Starts {
    points: BTreeSet<(u8, u64)>,
    runs: BTreeMap<(u8, u64), (u64, u8)>,
}

impl Starts {
    const MAX_WIDTH: u64 = 15;

    fn phase(pc: u64, stride: u64) -> u8 {
        debug_assert!((1..=Self::MAX_WIDTH).contains(&stride));
        (stride * (stride - 1) / 2 + pc % stride) as u8
    }

    fn insert(&mut self, pc: u64, width: u64, count: u32) {
        // The first period visits each attainable phase once. Even a
        // billion starts occupy at most 1+...+15 records per encoded run.
        let n = u64::from(count);
        for stride in 1..=Self::MAX_WIDTH {
            let mut period = 1;
            while period < n && period * width % stride != 0 { period += 1; }
            for i in 0..period {
                let begin = pc + i * width;
                let phase = Self::phase(begin, stride);
                let cycles = (n - 1 - i) / period;
                if cycles == 0 {
                    self.points.insert((phase, begin));
                } else {
                    let delta = period * width;
                    self.runs.insert((phase, begin + cycles * delta), (begin, delta as u8));
                }
            }
        }
    }

    fn first_on(&self, first: u64, last: u64, stride: u64) -> Option<u64> {
        if first > last { return None; }
        let phase = Self::phase(first, stride);
        let lo = (phase, first);
        let point = self.points.range(lo..=(phase, last)).next().map(|&(_, pc)| pc);
        // Within one phase the runs are disjoint and sorted by both
        // endpoints. The ceiling is bounded by the selected end.
        let Some((_, &(begin, delta))) = self.runs.range(lo..=(phase, u64::MAX)).next() else {
            return point;
        };
        let delta = u64::from(delta);
        let pc = begin + first.saturating_sub(begin).div_ceil(delta) * delta;
        if pc <= last { Some(point.map_or(pc, |p| pc.min(p))) } else { point }
    }
}

pub(super) enum Draft {
    Loop(Trace),
    Other(Span),
}

/// Ordinary starts have no lease. The same tape may be used after
/// checking the current executable bytes and clipping at the next owner.
pub(super) struct Span {
    head: u64,
    bytes: Vec<u8>,
    plan: Polynomial,
    gaps: std::cell::RefCell<Gaps>,
}

// A single interval covers every resume through the next protected
// ordinal. The plan length is the sentinel for an unprotected suffix.
#[derive(Default)]
struct Gaps {
    revision: u64,
    from: BTreeMap<u32, u32>,
}

impl RegisterSpans {
    // A replacement directory must never reuse a revision held by a live
    // plan. Only an insertion changing the set of protected PCs advances it.
    fn changed(&mut self) {
        thread_local! { static LAST: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }
        self.revision = LAST.with(|last| {
            let next = last.get().checked_add(1).expect("exhausted protection revisions");
            last.set(next);
            next
        });
    }

    pub(super) fn owns_authority(&self, memory: &Memory, index: &SpanIndex) -> bool {
        if let Some((_, cut)) = self.checked.first_key_value() {
            cut.belongs_to(memory, index)
        } else {
            self.refused_owner.as_ref().is_none_or(|(owner, receipt)| owner.matches(memory) && receipt.matches(index))
        }
    }

    #[cfg(test)]
    fn admit(&mut self, draft: Draft, memory: &Memory, index: &mut SpanIndex) -> Result<bool, CutRefusal> {
        self.admit_at(draft, memory, index, &[0; 16])
    }

    pub(super) fn admit_at(
        &mut self,
        draft: Draft,
        memory: &Memory,
        index: &mut SpanIndex,
        state: &[u64; 16],
    ) -> Result<bool, CutRefusal> {
        if !self.owns_authority(memory, index) {
            return Err(CutRefusal::Owner);
        }
        let span = match draft {
            Draft::Loop(mut trace) => {
                let pc = trace.body[0].first.pc();
                if let Some(cut) = trace.take_verified(state).map_err(|r| self.refuse(pc, r, memory, index))? {
                    self.insert_checked(cut.head(), cut.exit(), memory, index, |ix| cut.bind(memory, ix))?;
                    return Ok(true);
                }
                // An unproved update can still group a real repeated
                // instruction. No checked authority was installed.
                if trace.body[0].count < 2 {
                    return Ok(false);
                }
                let Some(span) = Span::new(trace, true) else {
                    return Ok(false);
                };
                span
            }
            Draft::Other(span) => span,
        };
        let pc = span.head;
        if let Some(&reason) = self.refused.get(&pc) {
            return Err(reason);
        }
        self.other.insert(pc, Box::new(span));
        Ok(true)
    }

    fn insert_checked(
        &mut self,
        pc: u64,
        end: u64,
        memory: &Memory,
        index: &mut SpanIndex,
        bind: impl FnOnce(&mut SpanIndex) -> Result<CheckedCut, CutRefusal>,
    ) -> Result<(), CutRefusal> {
        if !self.owns_authority(memory, index) {
            return Err(CutRefusal::Owner);
        }
        if let Some(&reason) = self.refused.get(&pc) {
            return Err(reason);
        }
        // Neighboring intervals are sufficient because published cuts are
        // disjoint. Failed placement does not acquire an owner lease.
        if self.checked.range(..pc).next_back().is_some_and(|(_, prior)| prior.end() > pc)
            || self.checked.range(pc..end).next().is_some()
            || self.refused.range(pc..end).next().is_some()
        {
            return Err(self.refuse(pc, CutRefusal::Overlap, memory, index));
        }
        let cut = bind(index).map_err(|reason| self.refuse(pc, reason, memory, index))?;
        for (base, width, count) in cut.starts() {
            self.starts.insert(base, width, count);
        }
        self.checked.insert(pc, Box::new(cut));
        self.changed();
        Ok(())
    }

    /// One visit of a checked loop cost about `PROOF` instructions of
    /// translated code and ran `paid`. A loop inside another one may end
    /// each time before it gained that. Once the losses would have paid for
    /// a translation, the loop is left to it. True if it was.
    pub(super) fn settle(&mut self, pc: u64, paid: u32) -> bool {
        use crate::exec::{profile::COLD_WORK, stream::{LOOK, PROOF}};
        let Some((&head, cut)) = self.checked.range(..=pc).next_back() else { return false };
        let loss = self.losses.entry(head).or_default();
        *loss = (*loss + PROOF).saturating_sub(paid);
        if *loss < COLD_WORK as u32 * LOOK { return false; }
        self.released.push((head, cut.end()));
        self.checked.remove(&head);
        self.starts = Starts::default();
        for cut in self.checked.values() {
            for (base, width, count) in cut.starts() { self.starts.insert(base, width, count); }
        }
        for &pc in self.refused.keys() { self.starts.insert(pc, 1, 1); }
        self.changed();
        true
    }

    /// May a start here be grouped or checked?
    pub(super) fn open(&self, pc: u64) -> bool {
        !self.released.iter().any(|&(head, end)| head <= pc && pc < end)
    }

    fn refuse(&mut self, pc: u64, reason: CutRefusal, memory: &Memory, index: &mut SpanIndex) -> CutRefusal {
        // An already selected checked start is not a second admission.
        if self.checked_at(pc).is_none() {
            if self.checked.is_empty() && self.refused_owner.is_none() {
                self.refused_owner = Some((memory.code_owner(), index.code_owner()));
            }
            if self.refused.insert(pc, reason).is_none() {
                self.starts.insert(pc, 1, 1);
                self.changed();
            }
        }
        reason
    }

    pub(super) fn has_protected(&self) -> bool {
        !self.checked.is_empty() || !self.refused.is_empty()
    }

    pub(super) fn first_protected_on(&self, first: u64, last: u64, step: u64) -> Option<u64> {
        self.starts.first_on(first, last, step)
    }

    pub(super) fn run_other(
        &self,
        span: &Span,
        cpu: &mut Cpu,
        memory: &Memory,
        budget: u32,
        hot: &mut HotLoops,
    ) -> Result<Option<u32>, CutRefusal> {
        if budget == 0 {
            return Ok(None);
        }
        let mut funded = budget;
        if self.has_protected() {
            let Some(at) = span.ordinal(cpu.pc) else {
                return Ok(None);
            };
            if let Some(cut) = span.first_protected_from(self, at) {
                if cut == at {
                    return Err(CutRefusal::Entry);
                }
                funded = funded.min(cut - at);
            } else if span.plan.cyclic && at != 0 && span.first_protected_from(self, 0).is_some() {
                // This suffix has no boundary, but a taken backedge may
                // reach one in the next lap. Pay only the actual first suffix
                // and let the dispatcher handle exit versus return.
                funded = funded.min(span.plan.length - at);
            }
        }
        Ok(span.run(cpu, memory, funded, hot))
    }

    fn checked_at(&self, pc: u64) -> Option<&CheckedCut> {
        let (_, cut) = self.checked.range(..=pc).next_back()?;
        cut.contains_start(pc).then_some(cut)
    }

    pub(super) fn protects(&self, pc: u64) -> bool {
        self.checked_at(pc).is_some() || self.refused.contains_key(&pc)
    }

    pub(super) fn at(&self, pc: u64) -> Option<Reached<'_>> {
        if let Some(cut) = self.checked_at(pc) {
            return Some(Reached::Checked(cut));
        }
        if let Some(&reason) = self.refused.get(&pc) {
            return Some(Reached::Refused(reason));
        }
        let (_, span) = self.other.range(..=pc).next_back()?;
        span.end().is_some_and(|end| pc < end).then_some(Reached::Other(span))
    }
}

impl Draft {
    /// Decode once. A homogeneous prefix remains useful even when the
    /// following instructions do not form a closed lap. An indirect edge
    /// is owned only up to the live jump and never installs a static lease.
    pub(super) fn discover(
        memory: &Memory,
        head: u64,
        instruction: Instruction,
        work: &mut Work,
        known: Option<(&RuleStore, u32)>,
        checked: bool,
    ) -> Option<Self> {
        // A shift closes only in a GF(2) group, which the compiled lap
        // owns; a span holding one would keep its loop interpreted.
        let first = normalize(instruction).filter(|e| !matches!(e, Op::Shift(..)))?;
        if matches!(first, Op::Branch { .. } | Op::Jump(_)) {
            return None;
        }
        if !checked && !first.repeatable() {
            return None;
        }
        let mut seed = known.and_then(|(rules, id)| {
            let proof = rules.local_decode(head, id)?;
            memory.fetch_slice(head).ok()??.0.starts_with(proof.record().bytes.as_slice()).then_some(proof)
        });
        let mut trace = Trace { body: Vec::new(), bytes: Vec::new() };
        let mut at = head;
        let mut prefix = (0, 0);
        let mut destination = None;
        let mut branch = false;
        let mut closed = None;
        const MAX_RUNS: usize = 128;
        while trace.body.len() < MAX_RUNS {
            let Some(witness) = seed.take().or_else(|| EntryDecode::read(memory, at, work).ok()) else { break };
            let record = witness.record();
            let Some(effect) = normalize(record.rule.instruction).filter(|e| !matches!(e, Op::Shift(..))) else { break };
            let token = record.bytes.as_slice();
            let mut count = 1;
            let mut bytes = token;
            if effect.repeatable()
                && let Ok(Some((page, _))) = memory.fetch_slice(at)
                && page.starts_with(token)
                && page[token.len()..].starts_with(token)
            {
                count = resident::repeat_count(page, token.len());
                bytes = &page[..count * token.len()];
                work.fetched += (bytes.len() - token.len()) as u64;
                work.rule_hits += (count - 1) as u64;
            }
            if at == head {
                if count > 1
                    && let Op::Arithmetic(_, w, dst, _) = effect
                {
                    destination = Some((w, dst));
                }
                // Linked code alone does not activate the verifier.
                if !checked && destination.is_none() {
                    return None;
                }
            }
            at = at.checked_add(bytes.len() as u64)?;
            trace.bytes.extend_from_slice(bytes);
            if effect.repeatable()
                && let Some(last) = trace.body.last_mut().filter(|last| last.first.record().bytes == record.bytes)
            {
                last.count = last.count.checked_add(count as u32)?;
            } else {
                trace.body.push(WitnessedRun { first: witness, count: count as u32 });
            }
            if matches!(effect, Op::Arithmetic(_,w,dst,_) if destination == Some((w,dst))) {
                prefix = (trace.body.len(), trace.bytes.len());
            } else {
                destination = None;
            }
            match effect {
                Op::Branch { cc, displacement } => {
                    let target = Cpu::branch_destination(at, displacement);
                    if target == head {
                        if !checked {
                            return Span::new(trace, true).map(Self::Other);
                        }
                        // Another forward edge may enter a second contiguous
                        // arm. Keep the first complete lap if it doesn't close.
                        if closed.is_none() && cc.is_none() && trace.body.iter().any(|run| {
                            let rule = run.first.record().rule;
                            matches!(rule.instruction, Instruction::Branch(_, d)
                                if Cpu::branch_destination(run.first.pc() + u64::from(rule.length), d) == at)
                        }) {
                            closed = Some((trace.body.len(), trace.bytes.len()));
                            continue;
                        }
                        return Some(Self::Loop(trace));
                    }
                    // A return to a later start closes an inner loop.
                    // Leave it available to its own entry and keep only
                    // the straight prefix, clipped at any protected start.
                    if cc.is_none() || head < target && target < at {
                        break;
                    }
                    branch = true;
                }
                Op::Jump(_) => {
                    if closed.is_none() && branch && prefix.0 != 0 {
                        return Span::new(trace, true).map(Self::Other);
                    }
                    break;
                }
                _ => {}
            }
        }
        if let Some((runs, bytes)) = closed {
            trace.body.truncate(runs);
            trace.bytes.truncate(bytes);
            return Some(Self::Loop(trace));
        }
        if prefix.0 == 0 {
            return None;
        }
        trace.body.truncate(prefix.0);
        trace.bytes.truncate(prefix.1);
        Span::new(trace, false).map(Self::Other)
    }
}

impl Span {
    fn new(trace: Trace, cyclic: bool) -> Option<Self> {
        let (head, steps) = trace.decode().ok()??;
        Some(Self { head, bytes: trace.bytes, gaps: Default::default(), plan: Polynomial::ordinary(steps, cyclic) })
    }

    fn end(&self) -> Option<u64> {
        self.head.checked_add(self.bytes.len() as u64)
    }

    fn ordinal(&self, pc: u64) -> Option<u32> {
        self.plan.locate(pc).map(|(_, ordinal)| ordinal)
    }

    fn first_protected_from(&self, directory: &RegisterSpans, begin: u32) -> Option<u32> {
        let mut gaps = self.gaps.borrow_mut();
        if gaps.revision != directory.revision {
            gaps.from.clear();
            gaps.revision = directory.revision;
        }
        let next = gaps.from.range(begin..).next().map(|(&stop, &from)| (stop, from));
        if let Some((stop, from)) = next && from <= begin {
            return (stop < self.plan.length).then_some(stop);
        }
        // Extend only the unknown prefix. A hit farther along this
        // same run has already been checked against this revision.
        let (mut stop, limit) = next.unwrap_or((self.plan.length, self.plan.length));
        let i = self.plan.steps.partition_point(|s| s.ordinal + s.count <= begin);
        for step in &self.plan.steps[i..] {
            let at = begin.max(step.ordinal);
            if at >= limit { break; }
            let end = (step.ordinal + step.count).min(limit);
            let width = u64::from(step.length);
            let first = step.pc + u64::from(at - step.ordinal) * width;
            let last = first + u64::from(end - at - 1) * width;
            if let Some(pc) = directory.first_protected_on(first, last, width) {
                stop = at + ((pc - first) / width) as u32;
                break;
            }
        }
        gaps.from.insert(stop, begin);
        (stop < self.plan.length).then_some(stop)
    }

    fn run(&self, cpu: &mut Cpu, memory: &Memory, budget: u32, hot: &mut HotLoops) -> Option<u32> {
        if budget == 0 || cpu.flags & (1 << 8) != 0 {
            return None;
        }
        let position = self.plan.locate(cpu.pc)?;
        executable_bytes(memory, self.head, &self.bytes)?;
        let applied = crate::exec::checked_cut::execute(&self.plan, position, cpu, budget).ok()?;
        if applied.returned {
            hot.leave();
        }
        (applied.paid != 0).then_some(applied.paid)
    }

    #[cfg(test)]
    fn discover_reached(memory: &Memory, head: u64, instruction: Instruction, work: &mut Work) -> Option<Self> {
        match Draft::discover(memory, head, instruction, work, None, false)? {
            Draft::Other(span) => Some(span),
            Draft::Loop(_) => unreachable!(),
        }
    }

    #[cfg(test)]
    fn pc(&self, ordinal: u32) -> u64 {
        let i = self.plan.steps.partition_point(|s| s.ordinal <= ordinal) - 1;
        let step = &self.plan.steps[i];
        step.pc + u64::from(ordinal - step.ordinal) * u64::from(step.length)
    }
}

#[cfg(test)]
#[path = "../../../test/unit/jit/entry/register_span.rs"]
mod tests;
