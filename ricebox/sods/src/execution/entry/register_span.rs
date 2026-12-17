//! An owner-local register computation with exact guest instruction cuts.
//! Never lower a covered PC into a second entry or compile an indirect
//! arrival as a separate prefix. A real taken edge can continue in place.
use super::{*, carry::{CarrySource, CarryWord}};
use crate::hot::HotLoops;
#[cfg(any(target_arch = "wasm32", test))]
use crate::{
    cache::{CodeIndexOwner, SpanIndex},
    compiler::affine_cut::{Countdown, Translation, WitnessedRun},
    inline::InlineBuf,
    memory::CodeOwner,
    rule::EntryDecode,
    runtime::CutRefusal,
    verifieder::cut::{CheckedCut, CutMeaning},
};
#[cfg(target_arch = "wasm32")]
use crate::{
    cpu::effect::RegisterEffect,
    verifieder::{cut::PolynomialMeaning, polynomial::{MAX_TRACE, normalize}},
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

pub(super) struct Draft {
    span: Span,
    body: Option<InlineBuf<WitnessedRun, 1>>,
    tail: Option<Tail>,
}

struct Tail {
    source: [EntryDecode; 2],
    indirect: Option<(u64, RuleRecord)>,
    clock: Countdown,
    backedge: Backedge,
    exit: u64,
}

impl Tail {
    fn records(&self) -> impl Iterator<Item = (u64, &RuleRecord)> {
        self.source.iter().map(|decoded| (decoded.pc(), decoded.record()))
            .chain(self.indirect.iter().map(|(pc, jump)| (*pc, jump)))
    }

    fn permits(&self, memory: &Memory) -> bool {
        let address = memory.address_view();
        let first = self.source[0].pc();
        let (last, record) = self.indirect.as_ref().map_or_else(
            || (self.source[1].pc(), self.source[1].record()), |(pc, record)| (*pc, record),
        );
        let len = last - first + u64::from(record.rule.length);
        address.resolve(first, len, crate::memory::EXECUTE).is_some() || self.records().all(|(pc, record)| {
            let length = u64::from(record.rule.length);
            // Same per-byte authority in a fragmented logical mapping,
            // but ordinary contiguous instructions need only one lookup.
            address.resolve(pc, length, crate::memory::EXECUTE).is_some()
                || (0..length).all(|n| address.resolve(pc + n, 1, crate::memory::EXECUTE).is_some())
        })
    }
}

pub(super) struct Span {
    head: u64,
    register: Register,
    width: Width,
    bytes: Vec<u8>,
    cuts: InlineBuf<Cut, 2>,
    starts: u32,
    runs: InlineBuf<Run, 1>,
    reads_carry: bool,
    latch: Option<Latch>,
}

// A run of equal-width instructions needs just one affine PC map, even
// across pages. The opcode and the width of an instruction may change
// independently, so cuts and arithmetic runs do not share an index.
struct Cut {
    byte: u32,
    ordinal: u32,
    width: u32,
}

struct Run {
    end: u32,
    op: Alu,
    source: Operand,
    next_reads_carry: bool,
}

struct Latch {
    counter: Register,
    width: Width,
    backedge: Backedge,
    exit: u64,
    payload: Option<LapEffect>,
    fold_carry: bool,
}

#[derive(Clone, Copy)]
enum Backedge {
    Direct,
    Register(Register),
}

fn shape(instruction: Instruction) -> Option<(Alu, Width, Register, Operand)> {
    let Instruction::Alu(
        op @ (Alu::Add | Alu::Sub | Alu::Xor | Alu::Or | Alu::And | Alu::Compare | Alu::Test | Alu::Adc | Alu::Sbb),
        width @ (Width::Dword | Width::Qword),
        Operand::Register(dst),
        src,
    ) = instruction else { return None };
    if dst.high { return None; }
    if !matches!(src, Operand::Immediate(_)) && src != Operand::Register(dst)
        && !(matches!(op, Alu::Adc | Alu::Sbb) && matches!(src, Operand::Register(r) if !r.high))
    {
        return None;
    }
    Some((op, width, dst, src))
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
    pub(super) fn admit(&mut self, draft: Draft, memory: &Memory, index: &mut SpanIndex) -> Result<(), CutRefusal> {
        self.admit_mode(draft, memory, index, true)
    }

    pub(super) fn admit_mode(&mut self, mut draft: Draft, memory: &Memory, index: &mut SpanIndex, checked: bool)
        -> Result<(), CutRefusal>
    {
        if !self.owns_authority(memory, index) { return Err(CutRefusal::Owner); }
        let pc = draft.span.head;
        if let Some(&reason) = self.refused.get(&pc) { return Err(reason); }
        let tail = draft.tail.take().filter(|tail| tail.permits(memory));
        if checked && let Some(body) = draft.body.as_ref()
            && let Some(tail) = tail.as_ref().filter(|tail| matches!(tail.backedge, Backedge::Direct))
        {
            let meaning = match CutMeaning::from_decoded(body, tail.source.each_ref()) {
                Ok(meaning) => meaning,
                Err(reason) => return Err(self.refuse(pc, reason, memory, index)),
            };
            if let Some(meaning) = meaning {
                if meaning.head() != pc {
                    return Err(self.refuse(pc, CutRefusal::Meaning, memory, index));
                }
                return self.insert_checked(pc, meaning.exit(), memory, index,
                    |index| meaning.bind(draft.span.bytes, memory, index));
            }
        }
        let mut span = draft.span;
        if let Some(tail) = &tail { span.append_latch(tail); }
        let at = self.other.partition_point(|prior| prior.head < pc);
        if self.other.get(at).is_some_and(|prior| prior.head == pc) { self.other[at] = span; }
        else if self.other.is_empty() { self.other = vec![span]; }
        else { self.other.insert(at, span); }
        Ok(())
    }

    fn insert_checked(
        &mut self, pc: u64, end: u64, memory: &Memory, index: &mut SpanIndex,
        bind: impl FnOnce(&mut SpanIndex) -> Result<CheckedCut, CutRefusal>,
    ) -> Result<(), CutRefusal> {
        if !self.owns_authority(memory, index) { return Err(CutRefusal::Owner); }
        if let Some(&reason) = self.refused.get(&pc) { return Err(reason); }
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
        if self.checked.is_empty() { self.checked = vec![cut]; }
        else { self.checked.insert(at, cut); }
        Ok(())
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn admit_polynomial(&mut self, meaning: PolynomialMeaning, memory: &Memory, index: &mut SpanIndex)
        -> Result<(), CutRefusal>
    {
        self.insert_checked(meaning.head(), meaning.exit(), memory, index, |index| meaning.bind(memory, index))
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
        if first > last { return None; }
        let i = self.checked.partition_point(|cut| cut.end() <= first);
        let checked = self.checked[i..].iter().take_while(|cut| cut.head() <= last)
            .find_map(|cut| cut.first_on(first, last, step));
        let refused = self.refused.range(first..=last).map(|(&pc, _)| pc)
            .find(|pc| (pc - first) % step == 0);
        checked.into_iter().chain(refused).min()
    }

    pub(super) fn run_other(&self, span: &Span, cpu: &mut Cpu, memory: &Memory, budget: u32, hot: &mut HotLoops)
        -> Result<Option<u32>, CutRefusal>
    {
        if budget == 0 { return Ok(None); }
        let mut funded = budget;
        if self.has_protected() {
            let Some(at) = span.ordinal(cpu.pc) else { return Ok(None); };
            if let Some(cut) = span.first_protected_from(self, at) {
                if cut == at { return Err(CutRefusal::Entry); }
                funded = funded.min(cut - at);
            } else if span.latch.is_some() && at != 0 && span.first_protected_from(self, 0).is_some() {
                // This suffix has no boundary, but a taken backedge may
                // reach one in the next lap. Pay only the actual first suffix
                // and let the dispatcher handle exit versus return.
                funded = funded.min(span.starts - at);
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
        if let Some(cut) = self.checked_at(pc) { return Some(Reached::Checked(cut)); }
        if let Some(&reason) = self.refused.get(&pc) { return Some(Reached::Refused(reason)); }
        let i = self.other.partition_point(|span| span.head <= pc).checked_sub(1)?;
        let span = &self.other[i];
        span.end().is_some_and(|end| pc < end).then_some(Reached::Other(span))
    }
}

/// Collect a bounded quiet trace from the same owner-local decoder. A
/// structural miss does not confer authority or displace another route.
#[cfg(target_arch = "wasm32")]
pub(super) fn discover_polynomial(memory: &Memory, head: u64, instruction: Instruction, work: &mut Work,
    known: Option<(&RuleStore, u32)>,
) -> Option<PolynomialMeaning> {
    if matches!(normalize(instruction)?, RegisterEffect::Branch { .. }) { return None; }
    let mut seed = known.and_then(|(rules,id)| {
        let proof = rules.local_decode(head, id)?;
        memory.fetch_slice(head).ok()??.0.starts_with(proof.record().bytes.as_slice()).then_some(proof)
    });
    let mut at = head;
    let mut trace = Vec::new();
    for _ in 0..MAX_TRACE {
        let witness = match seed.take() {
            Some(proof) => proof,
            None => EntryDecode::read(memory, at, work).ok()?,
        };
        let rule = witness.record().rule;
        let next = at.checked_add(u64::from(rule.length))?;
        let effect = normalize(rule.instruction)?;
        trace.push(witness);
        if matches!(effect, RegisterEffect::Branch { displacement, .. }
            if crate::cpu::Cpu::branch_destination(next, displacement) == head)
        {
            return PolynomialMeaning::from_decoded(&trace);
        }
        at = next;
    }
    None
}

impl Draft {
    #[cfg(target_arch = "wasm32")]
    pub(super) fn direct_translation(&self) -> bool {
        self.body.is_some() && self.tail.as_ref().is_some_and(|t| matches!(t.backedge, Backedge::Direct))
    }

    #[cfg(test)]
    fn legacy(mut self, memory: &Memory) -> Span {
        if let Some(tail) = self.tail.filter(|tail| tail.permits(memory)) {
            self.span.append_latch(&tail);
        }
        self.span
    }
}

impl Span {
    fn end(&self) -> Option<u64> {
        self.head.checked_add(self.bytes.len() as u64)
    }

    fn record(&mut self, record: &RuleRecord, bytes: &[u8]) {
        // Each graph vertex owns at most one page or one x86 instruction.
        let width = u32::from(record.rule.length);
        if self.cuts.last().is_none_or(|cut| cut.width != width) {
            self.cuts.push(Cut { byte: self.bytes.len() as u32, ordinal: self.starts, width });
        }
        self.bytes.extend_from_slice(bytes);
        self.starts += bytes.len() as u32 / width;
    }

    fn ordinal(&self, pc: u64) -> Option<u32> {
        let byte = u32::try_from(pc.checked_sub(self.head)?).ok()?;
        if byte as usize >= self.bytes.len() { return None; }
        let cut = &self.cuts[self.cuts.partition_point(|c| c.byte <= byte) - 1];
        let delta = byte - cut.byte;
        (delta % cut.width == 0).then_some(cut.ordinal + delta / cut.width)
    }

    fn pc(&self, ordinal: u32) -> u64 {
        let cut = &self.cuts[self.cuts.partition_point(|c| c.ordinal <= ordinal) - 1];
        self.head + u64::from(cut.byte + (ordinal - cut.ordinal) * cut.width)
    }

    fn first_protected_from(&self, directory: &RegisterSpans, begin: u32) -> Option<u32> {
        for (i, run) in self.cuts.iter().enumerate() {
            let until = self.cuts.get(i + 1).map_or(self.starts, |next| next.ordinal);
            let at = begin.max(run.ordinal);
            if at >= until { continue; }
            let step = u64::from(run.width);
            let base = self.head + u64::from(run.byte);
            let first = base + u64::from(at - run.ordinal) * step;
            let last = base + u64::from(until - run.ordinal - 1) * step;
            if let Some(pc) = directory.first_protected_on(first, last, step) {
                return Some(at + ((pc - first) / step) as u32);
            }
        }
        None
    }

    fn push(&mut self, record: &RuleRecord, op: Alu, source: Operand, bytes: Option<&[u8]>) {
        self.record(record, bytes.unwrap_or(record.bytes.as_slice()));
        let end = self.starts;
        let reads_carry = matches!(op, Alu::Adc | Alu::Sbb);
        self.reads_carry |= reads_carry;
        if let Some(last) = self.runs.last_mut() {
            if last.op == op && last.source == source {
                last.end = end;
                return;
            }
            // This producer's flags are needed before the new run, not
            // just at grant exit. Record the dependency at discovery.
            last.next_reads_carry = reads_carry;
        }
        self.runs.push(Run { end, op, source, next_reads_carry: false });
    }

    fn observe_latch(
        &self, memory: &Memory, dec_proof: EntryDecode, work: &mut Work,
    ) -> Option<Tail> {
        let dec_pc = dec_proof.pc();
        let dec = dec_proof.record();
        let clock = Countdown::from_decoded(dec.rule.instruction)?;
        let counter = clock.register;
        if self.register.index == counter.index { return None; }

        let branch_pc = dec_pc.checked_add(u64::from(dec.rule.length))?;
        let branch_proof = EntryDecode::read(memory, branch_pc, work).ok()?;
        let branch = branch_proof.record();
        let next = branch_pc.checked_add(u64::from(branch.rule.length))?;
        let (backedge, exit, end, indirect) = match branch.rule.instruction {
            Instruction::Branch(5, displacement)
                if next.wrapping_add_signed(displacement) == self.head =>
            {
                (Backedge::Direct, next, next, None)
            }
            Instruction::Branch(4, displacement) => {
                let jump = crate::rule::decode_for_entry(memory, next, work).ok()?;
                let Instruction::Indirect(false, Operand::Register(target)) = jump.rule.instruction else { return None };
                if target.high || target.index == counter.index || target.index == self.register.index {
                    return None;
                }
                let end = next.checked_add(u64::from(jump.rule.length))?;
                (Backedge::Register(target), next.wrapping_add_signed(displacement), end, Some((next, jump)))
            }
            _ => return None,
        };
        u32::try_from(end.checked_sub(self.head)?).ok()?;
        Some(Tail {
            source: [dec_proof, branch_proof], indirect, clock,
            backedge, exit,
        })
    }

    fn append_latch(&mut self, tail: &Tail) {
        for (_, record) in tail.records() {
            self.record(record, record.bytes.as_slice());
        }
        let counter = tail.clock.register;
        let width = tail.clock.width;
        let payload = (!self.reads_carry)
            .then(|| LapEffect::compose(&self.runs, self.width)).flatten();
        // DEC preserves CF. A single stable arithmetic run can therefore
        // advance the same (word, CF) across completed laps.
        let fold_carry = self.reads_carry && matches!(
            self.runs.as_slice(), [run] if run.source != Operand::Register(counter));
        self.latch = Some(Latch { counter, width, backedge: tail.backedge, exit: tail.exit, payload, fold_carry });
    }

    /// The owner reached this exact PC. Equal instruction bytes can prove a
    /// real contiguous arithmetic run without building an entry graph. Never
    /// infer the next operation from a label or an unchecked executable page.
    #[cfg(test)]
    pub(super) fn discover_reached(memory: &Memory, head: u64, instruction: Instruction, work: &mut Work) -> Option<Self> {
        Self::discover(memory, head, instruction, work, None).map(|draft| draft.legacy(memory))
    }

    #[cold]
    #[inline(never)]
    pub(super) fn discover(
        memory: &Memory, head: u64, instruction: Instruction, work: &mut Work,
        known: Option<(&RuleStore, u32)>,
    ) -> Option<Draft> {
        let (_, width, register, _) = shape(instruction)?;
        // Reuse the exact local decode just performed by the common root.
        // The token is a statement about bytes; its current source and
        // permissions must still match and the verifier will attest all pages.
        let mut head_decode = known.and_then(|(store, id)| {
            let witness = store.local_decode(head, id)?;
            let (page, _) = memory.fetch_slice(head).ok()??;
            page.starts_with(witness.record().bytes.as_slice()).then_some((witness, page))
        });
        let mut span = Self {
            head, register, width, bytes: Vec::new(), cuts: InlineBuf::default(), starts: 0,
            runs: InlineBuf::default(), reads_carry: false, latch: None,
        };
        let address = memory.address_view();
        let mut pc = head;
        let mut tail = None;
        let mut body = Some(InlineBuf::<WitnessedRun, 1>::default());
        loop {
            let (decoded, first_page) = if let Some((witness, page)) = head_decode.take() {
                (witness, Some(page))
            } else {
                let Ok(decoded) = EntryDecode::read(memory, pc, work) else { break; };
                (decoded, None)
            };
            let record = decoded.record();
            let Some((op, w, dst, src)) = shape(record.rule.instruction) else {
                tail = Some(decoded);
                break;
            };
            if w != width || dst != register {
                break;
            }
            let len = usize::from(record.rule.length);
            let page = if let Some(page) = first_page { page } else { memory.fetch_slice(pc).ok()??.0 };
            let mut count = 1;
            if page.get(len..).is_some_and(|rest| rest.starts_with(record.bytes.as_slice())) {
                count = resident::repeat_count(page, len);
            } else if pc == head {
                // A single observed operation is not a repeated run.
                return None;
            }
            let size = count * len;
            if u32::try_from(span.bytes.len().checked_add(size)?).is_err()
                || address.resolve(pc, size as u64, crate::memory::EXECUTE).is_none()
            {
                break;
            }
            work.fetched += (size - len) as u64;
            work.rule_hits += (count - 1) as u64;
            if pc == head {
                // This exact run needs its bytes once, followed by the
                // short control tail. Avoid copying the whole run to grow.
                span.bytes.reserve_exact(size + 3 * 15);
            }
            span.push(record, op, src, (count > 1).then(|| &page[..size]));
            if let Some(runs) = &mut body {
                if Translation::from_decoded(record.rule.instruction).is_none() {
                    body = None;
                } else if let Some(prior) = runs.last_mut().filter(|prior| prior.first.record().bytes == record.bytes) {
                    // The scanner advances contiguously. One identical
                    // representative can describe both sides of a page seam.
                    prior.count = prior.count.checked_add(count as u32)?;
                } else {
                    runs.push(WitnessedRun { first: decoded, count: count as u32 });
                }
            }
            pc = pc.checked_add(size as u64)?;
        }
        if span.starts == 0 { return None; }
        let tail = tail.and_then(|tail| span.observe_latch(memory, tail, work));
        Some(Draft { span, body, tail })
    }

    // Sources other than the destination are unchanged inside one payload.
    // A DEC register can be read here before or after its locally held update.
    fn carry_source(&self, cpu: &Cpu, run: &Run, counter: CounterAtLap) -> CarrySource {
        match run.source {
            Operand::Immediate(v) => CarrySource::Invariant(v),
            Operand::Register(r) if r == self.register => CarrySource::Destination,
            Operand::Register(r) => {
                let value = if let Some(latch) = &self.latch && r == latch.counter {
                    counter.read(latch.width)
                } else {
                    cpu.read(r, self.width)
                };
                CarrySource::Invariant(value)
            },
            Operand::Memory(_) => unreachable!(),
        }
    }

    fn advance_carry(&self, state: &mut State, cpu: &mut Cpu, run: &Run, counter: CounterAtLap, count: u32) -> CarrySource {
        state.publish_flags(cpu, self.width);
        let source = self.carry_source(cpu, run, counter);
        let word = CarryWord::read(state.value, cpu.flags).advance(run.op, self.width, source, count);
        state.value = word.value;
        cpu.flags = word.flags(cpu.flags);
        source
    }

    // Normally only the final producer contributes flags. An ADC/SBB also
    // needs the exact CF established by the immediately preceding producer.
    fn payload<const READS_CARRY: bool>(
        &self, state: &mut State, cpu: &mut Cpu, counter: CounterAtLap, mut at: u32, end: u32,
    ) {
        let first = if at == 0 { 0 } else { self.runs.partition_point(|run| run.end <= at) };
        for run in &self.runs[first..] {
            let next = run.end.min(end);
            let count = next - at;
            let mask = self.width.mask();
            if READS_CARRY && run.takes_carry() {
                let source = self.advance_carry(state, cpu, run, counter, count - 1);
                state.value = cpu.arithmetic(run.op, self.width, state.value, source.operand(state.value));
                state.dec = None;
            } else {
                if next == end || (READS_CARRY && run.next_reads_carry) {
                    let before = run.advance(state.value, count - 1, mask);
                    let src = if let Operand::Immediate(v) = run.source { v } else { before };
                    state.flags = Some((run.op, before, src));
                    state.dec = None;
                }
                state.value = run.advance(state.value, count, mask);
            }
            if next == end { break; }
            at = next;
        }
    }

    pub(super) fn run(&self, cpu: &mut Cpu, memory: &Memory, budget: u32, hot: &mut HotLoops) -> Option<u32> {
        // The admitted payload determines this once per grant. A producer with
        // no CF consumer has no carry tests or flag materialization per lap.
        if self.reads_carry {
            self.run_grant::<true>(cpu, memory, budget, hot)
        } else {
            self.run_grant::<false>(cpu, memory, budget, hot)
        }
    }

    #[inline(never)]
    fn run_grant<const READS_CARRY: bool>(
        &self, cpu: &mut Cpu, memory: &Memory, budget: u32, hot: &mut HotLoops,
    ) -> Option<u32> {
        if budget == 0 || cpu.flags & (1 << 8) != 0 { return None; }
        let mut at = self.ordinal(cpu.pc)?;
        executable_bytes(memory, self.head, &self.bytes)?;
        let size = self.runs.last()?.end;
        let mut state = State {
            value: cpu.registers[self.register.index as usize],
            flags: None, dec: None,
        };
        let mut left = budget;
        let mut next = None;
        // Before the first DEC, a wider source operand can still see the
        // counter's original high bits. DEC clears them only when it writes.
        let mut counter = self.latch.as_ref().map_or(0, |l|
            cpu.read(l.counter, if READS_CARRY { Width::Qword } else { l.width }));
        let mut wrote_counter = false;
        // Execute the actual first transfer, including any interior entry.
        // Only a taken, unchanged register target proves another lap.
        while left != 0 {
            if at < size {
                let count = left.min(size - at);
                self.payload::<READS_CARRY>(&mut state, cpu, CounterAtLap::first(counter), at, at + count);
                left -= count;
                at += count;
            }
            let Some(latch) = &self.latch else { break };
            if left != 0 && at == size {
                state.dec = Some(counter);
                counter = counter.wrapping_sub(1) & latch.width.mask();
                wrote_counter = true;
                at += 1;
                left -= 1;
            }
            if left == 0 { break; }
            if at == size + 1 {
                let zero = if state.dec.is_some() { counter == 0 } else { cpu.condition(4) };
                left -= 1;
                if zero {
                    next = Some(latch.exit);
                    break;
                }
                at += 1;
            }
            let terminal_discount = match latch.backedge {
                Backedge::Direct => 0,
                Backedge::Register(target) => {
                    // An unclosed edge remains exactly at JMP for target resolution.
                    if left == 0 || cpu.read(target, Width::Qword) != self.head { break; }
                    left -= 1;
                    1
                }
            };
            hot.leave();
            at = 0;

            // DEC and its branch retire in all laps. A separate indirect
            // jump is taken in nonterminal laps only. A zero counter wraps
            // too late to terminate in a u32-sized grant.
            let cost = u64::from(size) + 2 + terminal_discount;
            // A taken branch follows a locally performed DEC, or resumes
            // its already-published result at an interior instruction.
            let remaining = if READS_CARRY { counter & latch.width.mask() } else { counter };
            let terminal = remaining != 0 && remaining <= (u64::from(left) + terminal_discount) / cost;
            let laps = if terminal { remaining } else { u64::from(left) / cost };
            if laps != 0 {
                let first = CounterAtLap::first(counter);
                let prefix = laps - 1;
                if READS_CARRY && latch.fold_carry {
                    // The skipped payload work is bounded by this grant.
                    self.advance_carry(&mut state, cpu, &self.runs[0], first,
                        (prefix * u64::from(size)) as u32);
                    self.payload::<READS_CARRY>(&mut state, cpu, first, 0, size);
                } else if let Some(effect) = latch.payload {
                    // Materialize only the final payload before publishing
                    // its flags through DEC at the observable exit.
                    state.value = effect.repeat(state.value, prefix as u32, self.width.mask());
                    self.payload::<READS_CARRY>(&mut state, cpu, first, 0, size);
                } else {
                    for elapsed in 0..laps {
                        self.payload::<READS_CARRY>(&mut state, cpu, CounterAtLap { value: counter, elapsed }, 0, size);
                    }
                }
                state.dec = Some(remaining.wrapping_sub(prefix));
                counter = remaining.wrapping_sub(laps) & latch.width.mask();
                wrote_counter = true;
                left -= (laps * cost - u64::from(terminal) * terminal_discount) as u32;
                if terminal {
                    next = Some(latch.exit);
                    break;
                }
            }
        }
        if left == budget { return None; }
        cpu.registers[self.register.index as usize] = state.value;
        if let Some((op, a, b)) = state.flags {
            cpu.arithmetic(op, self.width, a, b);
        }
        if let Some(latch) = &self.latch && wrote_counter {
            cpu.write(latch.counter, latch.width, counter);
            if let Some(before) = state.dec {
                cpu.arithmetic(Alu::Dec, latch.width, before, 1);
            }
        }
        cpu.pc = next.unwrap_or_else(|| self.pc(at));
        Some(budget - left)
    }
}

// Flag-independent payloads can compose a single operation family across
// laps. CMP and TEST do not write the register, even in a dword body.
#[derive(Clone, Copy)]
enum LapEffect {
    Observe,
    Add(u64),
    Scale { shift: u32, fixed: u64 },
    Bits { keep: u64, flip: u64 },
}

impl LapEffect {
    fn compose(runs: &[Run], width: Width) -> Option<Self> {
        let bits = width.bits();
        let mask = width.mask();
        let mut affine = None::<(u32, u64)>;
        let mut bitwise = None::<(u64, u64)>;
        let mut at = 0;

        for run in runs {
            let count = run.end - at;
            at = run.end;
            match run.op {
                Alu::Adc | Alu::Sbb => return None,
                Alu::Compare | Alu::Test => {}
                Alu::Add | Alu::Sub => {
                    if bitwise.is_some() { return None; }
                    let (shift, offset) = affine.get_or_insert((0, 0));
                    let step = match (run.op, run.source) {
                        (Alu::Add, Operand::Register(_)) => count.min(bits),
                        (Alu::Sub, Operand::Register(_)) => bits,
                        _ => 0,
                    };
                    let origin = run.advance(0, count, mask);
                    *offset = offset.checked_shl(step).unwrap_or(0).wrapping_add(origin) & mask;
                    *shift = (*shift + step).min(bits);
                }
                Alu::And | Alu::Or | Alu::Xor => {
                    if affine.is_some() { return None; }
                    let (keep, flip) = bitwise.get_or_insert((mask, 0));
                    let next_flip = run.advance(0, count, mask);
                    let next_keep = run.advance(mask, count, mask) ^ next_flip;
                    *keep &= next_keep;
                    *flip = (*flip & next_keep) ^ next_flip;
                }
                _ => unreachable!(),
            }
        }

        if let Some((shift, offset)) = affine {
            if shift == 0 { return Some(Self::Add(offset)); }
            // For a = 2^shift, (1-a) is invertible in the guest word ring.
            // Multiply (1+a)(1+a²)... until the remaining power vanishes.
            let mut inverse = 1u64;
            let mut power = shift;
            while power < bits {
                inverse = inverse.wrapping_add(inverse << power);
                power *= 2;
            }
            let fixed = offset.wrapping_mul(inverse) & mask;
            return Some(Self::Scale { shift, fixed });
        }

        Some(match bitwise {
            Some((keep, flip)) => Self::Bits { keep, flip },
            None => Self::Observe,
        })
    }

    fn repeat(self, value: u64, laps: u32, mask: u64) -> u64 {
        if laps == 0 { return value; }
        match self {
            Self::Observe => value,
            Self::Add(delta) => value.wrapping_add(delta.wrapping_mul(u64::from(laps))) & mask,
            Self::Scale { shift, fixed } => {
                let shift = (u64::from(shift) * u64::from(laps)).min(u64::from(u64::BITS)) as u32;
                // F(x) = fixed + a(x-fixed); when a^laps vanishes only
                // the fixed point remains, including a reset (a = 0).
                let delta = value.wrapping_sub(fixed).checked_shl(shift).unwrap_or(0);
                fixed.wrapping_add(delta) & mask
            }
            Self::Bits { keep, flip } => {
                let flip = if laps & 1 == 0 { flip & !keep } else { flip };
                (value & keep) ^ flip
            }
        }
    }
}

// Counted laps need the countdown value only if an ADC/SBB reads it.
#[derive(Clone, Copy)]
struct CounterAtLap {
    value: u64,
    elapsed: u64,
}

impl CounterAtLap {
    fn first(value: u64) -> Self {
        Self { value, elapsed: 0 }
    }

    fn read(self, width: Width) -> u64 {
        if self.elapsed == 0 { self.value }
        else { self.value.wrapping_sub(self.elapsed) & width.mask() }
    }
}

struct State {
    value: u64,
    flags: Option<(Alu, u64, u64)>,
    dec: Option<u64>,
}

impl State {
    fn publish_flags(&mut self, cpu: &mut Cpu, width: Width) {
        if let Some((op, a, b)) = self.flags.take() {
            cpu.arithmetic(op, width, a, b);
        }
    }
}

impl Run {
    fn takes_carry(&self) -> bool {
        matches!(self.op, Alu::Adc | Alu::Sbb)
    }

    // Repeated immediate or self operations compose in the guest word
    // ring. CMP and TEST retain even the unused high half of a dword.
    fn advance(&self, value: u64, count: u32, mask: u64) -> u64 {
        if count == 0 { return value; }
        let v = match (self.op, self.source) {
            (Alu::Compare | Alu::Test, _) => return value,
            (Alu::Add, Operand::Immediate(n)) => value.wrapping_add(n.wrapping_mul(u64::from(count))),
            (Alu::Sub, Operand::Immediate(n)) => value.wrapping_sub(n.wrapping_mul(u64::from(count))),
            (Alu::Add, _) => value.checked_shl(count).unwrap_or(0),
            (Alu::Xor, Operand::Immediate(n)) => if count & 1 == 0 { value } else { value ^ n },
            (Alu::Sub | Alu::Xor, _) => 0,
            (Alu::And, Operand::Immediate(n)) => value & n,
            (Alu::Or, Operand::Immediate(n)) => value | n,
            (Alu::And | Alu::Or, _) => value,
            _ => unreachable!(),
        };
        v & mask
    }
}

#[cfg(test)]
#[path = "../../../test/unit/execution/entry/register_span.rs"]
mod tests;
