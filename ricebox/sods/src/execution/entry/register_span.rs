//! An owner-local register computation with exact guest instruction cuts.
//! Never lower a covered PC into a second entry or compile an indirect
//! arrival as a separate prefix. A real taken edge can continue in place.
use super::*;
use crate::hot::HotLoops;
#[cfg(any(target_arch = "wasm32", test))]
use crate::{
    cache::{CodeIndexOwner, SpanIndex},
    compiler::witness::WitnessedRun,
    memory::CodeOwner,
    rule::EntryDecode,
    runtime::CutRefusal,
    verifieder::cut::{CheckedCut, Trace},
};
use crate::{
    cpu::effect::RegisterEffect,
    verifieder::polynomial::{Polynomial, normalize},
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
    checked: Vec<CheckedCut>,
    refused: BTreeMap<u64, CutRefusal>,
    refused_owner: Option<(CodeOwner, CodeIndexOwner)>,
    other: Vec<Span>,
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
}

impl RegisterSpans {
    pub(super) fn owns_authority(&self, memory: &Memory, index: &SpanIndex) -> bool {
        if let Some(cut) = self.checked.first() {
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
        let at = self.other.partition_point(|prior| prior.head < pc);
        if self.other.get(at).is_some_and(|prior| prior.head == pc) {
            self.other[at] = span;
        } else if self.other.is_empty() {
            self.other = vec![span];
        } else {
            self.other.insert(at, span);
        }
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
        let at = self.checked.partition_point(|cut| cut.head() < pc);
        if at.checked_sub(1).is_some_and(|prior| self.checked[prior].end() > pc)
            || self.checked.get(at).is_some_and(|next| next.head() < end)
            || !self.refused.is_empty() && self.refused.range(pc..end).next().is_some()
        {
            return Err(self.refuse(pc, CutRefusal::Overlap, memory, index));
        }
        let cut = bind(index).map_err(|reason| self.refuse(pc, reason, memory, index))?;
        if self.checked.is_empty() {
            self.checked = vec![cut];
        } else {
            self.checked.insert(at, cut);
        }
        Ok(())
    }

    fn refuse(&mut self, pc: u64, reason: CutRefusal, memory: &Memory, index: &mut SpanIndex) -> CutRefusal {
        // An already selected checked start is not a second admission.
        if self.checked_at(pc).is_none() {
            if self.checked.is_empty() && self.refused_owner.is_none() {
                self.refused_owner = Some((memory.code_owner(), index.code_owner()));
            }
            self.refused.insert(pc, reason);
        }
        reason
    }

    pub(super) fn has_protected(&self) -> bool {
        !self.checked.is_empty() || !self.refused.is_empty()
    }

    pub(super) fn first_protected_on(&self, first: u64, last: u64, step: u64) -> Option<u64> {
        if first > last {
            return None;
        }
        let i = self.checked.partition_point(|cut| cut.end() <= first);
        let checked = self.checked[i..]
            .iter()
            .take_while(|cut| cut.head() <= last)
            .find_map(|cut| cut.first_on(first, last, step));
        let refused = self.refused.range(first..=last).map(|(&pc, _)| pc).find(|pc| (pc - first) % step == 0);
        checked.into_iter().chain(refused).min()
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
        let i = self.checked.partition_point(|cut| cut.head() <= pc).checked_sub(1)?;
        let cut = &self.checked[i];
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
        let i = self.other.partition_point(|span| span.head <= pc).checked_sub(1)?;
        let span = &self.other[i];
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
        let first = normalize(instruction)?;
        if matches!(first, RegisterEffect::Branch { .. } | RegisterEffect::Jump(_)) {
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
            let Some(effect) = normalize(record.rule.instruction) else { break };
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
                    && let RegisterEffect::Arithmetic(_, w, dst, _) = effect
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
            if matches!(effect, RegisterEffect::Arithmetic(_,w,dst,_) if destination == Some((w,dst))) {
                prefix = (trace.body.len(), trace.bytes.len());
            } else {
                destination = None;
            }
            match effect {
                RegisterEffect::Branch { cc, displacement } => {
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
                RegisterEffect::Jump(_) => {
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
        Some(Self { head, bytes: trace.bytes, plan: Polynomial::ordinary(steps, cyclic) })
    }

    fn end(&self) -> Option<u64> {
        self.head.checked_add(self.bytes.len() as u64)
    }

    fn ordinal(&self, pc: u64) -> Option<u32> {
        self.plan.locate(pc).map(|(_, ordinal)| ordinal)
    }

    fn first_protected_from(&self, directory: &RegisterSpans, begin: u32) -> Option<u32> {
        for step in &self.plan.steps {
            let at = begin.max(step.ordinal);
            if at >= step.ordinal + step.count {
                continue;
            }
            let width = u64::from(step.length);
            let first = step.pc + u64::from(at - step.ordinal) * width;
            if let Some(pc) = directory.first_protected_on(first, step.end() - width, width) {
                return Some(at + ((pc - first) / width) as u32);
            }
        }
        None
    }

    fn run(&self, cpu: &mut Cpu, memory: &Memory, budget: u32, hot: &mut HotLoops) -> Option<u32> {
        if budget == 0 || cpu.flags & (1 << 8) != 0 {
            return None;
        }
        let position = self.plan.locate(cpu.pc)?;
        executable_bytes(memory, self.head, &self.bytes)?;
        let applied = crate::runtime::checked_cut::execute(&self.plan, position, cpu, budget).ok()?;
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
#[path = "../../../test/unit/execution/entry/register_span.rs"]
mod tests;
