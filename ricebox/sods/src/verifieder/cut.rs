//! A code candidate becomes a cut only after checking its actual executable
//! bytes, normalized effects, exact starts, and the owner's subscriptions.
use crate::{
    cache::{CodeIndexOwner, SpanHandle, SpanIndex},
    compiler::witness::{WitnessedRun, prefix_domain},
    cpu::Cpu,
    inline::InlineBuf,
    memory::{CodeOwner, Memory},
    verifieder::polynomial::{Polynomial, Step},
};

#[cfg(test)]
use crate::{compiler::witness::{Translation, Countdown}, rule::EntryDecode, x86::Instruction};

use super::CutRefusal as Refusal;

// Only the test adapter can propose independent claims about the body.
#[cfg(test)]
pub(crate) struct CutInterval {
    pub head: u64,
    pub body: Translation,
    pub body_len: u8,
    pub body_count: u32,
    pub clock: Countdown,
    pub branch: u64,
    pub exit: u64,
    pub bytes: Vec<u8>,
}

/// The scanner proposes a tape of contiguous runs. It owns no authority.
pub(crate) struct Trace {
    pub body: Vec<WitnessedRun>,
    pub bytes: Vec<u8>,
}

pub(crate) struct CutMeaning {
    head: u64,
    plan: Polynomial,
    bytes: Vec<u8>,
}

pub(crate) struct CheckedCut {
    meaning: CutMeaning,
    owner: CodeOwner,
    index_owner: CodeIndexOwner,
    live: InlineBuf<SpanHandle, 2>,
}

/// The borrowed authority excludes mutation of the owner and index until
/// evaluation finishes. The continuation identifies a real instruction.
pub(crate) struct Authorized<'a> {
    cut: &'a CheckedCut,
    pub position: u32,
    pub step: usize,
    _memory: &'a Memory,
    _index: &'a SpanIndex,
}

impl Trace {
    /// Move the bytes only on success. An ordinary caller may still use
    /// the original trace if its recurrence does not close.
    pub(crate) fn take_verified(&mut self, state: &[u64; 16]) -> Result<Option<CutMeaning>, Refusal> {
        let Some((head, steps)) = self.decode()? else { return Ok(None) };
        if steps.last().is_some_and(|s| s.indirect().is_some()) { return Ok(None); }
        Ok(Polynomial::verify(steps, state).map(|plan| {
            let end = plan.steps.last().unwrap().end();
            self.bytes.truncate((end - head) as usize);
            CutMeaning { head, plan, bytes: std::mem::take(&mut self.bytes) }
        }))
    }

    pub(crate) fn decode(&self) -> Result<Option<(u64, Vec<Step>)>, Refusal> {
        let head = self.body.first().ok_or(Refusal::Meaning)?.first.pc();
        head.checked_add(self.bytes.len() as u64).ok_or(Refusal::Meaning)?;
        let mut steps = Vec::with_capacity(self.body.len());
        let mut ordinal = 0u32;
        let mut offset = 0usize;
        for run in &self.body {
            let w = &run.first;
            let token = w.record().bytes.as_slice();
            if !prefix_domain(token) { return Ok(None); }
            let n = token.len().checked_mul(run.count as usize).ok_or(Refusal::Meaning)?;
            let next = offset.checked_add(n).ok_or(Refusal::Meaning)?;
            let bytes = self.bytes.get(offset..next).ok_or(Refusal::Meaning)?;
            // Equality at one shift ties every represented start to this
            // exact encoding, including runs split across page boundaries.
            if run.count == 0 || head + offset as u64 != w.pc() || !bytes.starts_with(token)
                || bytes[token.len()..] != bytes[..n-token.len()] {
                return Err(Refusal::Meaning);
            }
            let Some(step) = Step::decode(w, ordinal, run.count) else { return Ok(None); };
            steps.push(step);
            ordinal = ordinal.checked_add(run.count).ok_or(Refusal::Meaning)?;
            offset = next;
        }
        if offset != self.bytes.len() { return Err(Refusal::Meaning); }
        Ok(Some((head, steps)))
    }
}

impl CutMeaning {
    pub(crate) fn head(&self) -> u64 { self.head }
    pub(crate) fn exit(&self) -> u64 { self.head + self.bytes.len() as u64 }

    pub(crate) fn bind(self, memory: &Memory, index: &mut SpanIndex) -> Result<CheckedCut, Refusal> {
        CheckedCut::lease(self, memory, index)
    }
}

impl CheckedCut {
    #[cfg(test)]
    pub(crate) fn admit(interval: CutInterval, source: [EntryDecode; 3], memory: &Memory, index: &mut SpanIndex)
        -> Result<Self, Refusal>
    {
        if memory.is_external() { return Err(Refusal::Owner); }
        let [body, latch, jump] = source;
        if Translation::from_decoded(body.record().rule.instruction) != Some(interval.body)
            || Countdown::from_decoded(latch.record().rule.instruction) != Some(interval.clock)
            || !matches!(jump.record().rule.instruction, Instruction::Branch(5,_))
            || interval.clock.register.index == interval.body.register.index
            || interval.head != body.pc() || interval.branch != jump.pc()
            || interval.body_len != body.record().rule.length
            || interval.head.checked_add(interval.bytes.len() as u64) != Some(interval.exit)
        { return Err(Refusal::Meaning); }
        let mut trace = Trace { bytes: interval.bytes, body: vec![
            WitnessedRun { first: body, count: interval.body_count },
            WitnessedRun { first: latch, count: 1 }, WitnessedRun { first: jump, count: 1 },
        ] };
        trace.take_verified(&[0;16])?.ok_or(Refusal::Meaning)?.bind(memory, index)
    }

    fn lease(meaning: CutMeaning, memory: &Memory, index: &mut SpanIndex) -> Result<Self, Refusal> {
        if memory.is_external() { return Err(Refusal::Owner); }
        // Attest every byte and all source permissions, then acquire the
        // owner's generation leases. Nothing is executable beforehand.
        let mut pieces = InlineBuf::<_, 2>::default();
        Self::walk(meaning.head, &meaning.bytes, memory, |pc, source| { pieces.push((pc, source)); })?;
        let mut live = InlineBuf::default();
        for &(pc, source) in pieces.iter() {
            if let Some(h) = index.insert_code_page(pc, source) {
                live.push(h);
            } else {
                for &h in live.iter() {
                    index.invalidate(h);
                }
                return Err(Refusal::Capacity);
            }
        }
        Ok(Self { meaning, owner: memory.code_owner(), index_owner: index.code_owner(), live })
    }

    fn walk(head: u64, bytes: &[u8], memory: &Memory, mut record: impl FnMut(u64, crate::cache::ByteSource))
        -> Result<(), Refusal>
    {
        let mut offset = 0;
        while offset < bytes.len() {
            let pc = head.checked_add(offset as u64).ok_or(Refusal::Meaning)?;
            let (page, source) = memory.fetch_slice(pc).map_err(|_| Refusal::Bytes)?.ok_or(Refusal::Owner)?;
            let n = page.len().min(bytes.len() - offset);
            if n == 0 || page[..n] != bytes[offset..offset + n] {
                return Err(Refusal::Bytes);
            }
            record(pc, source);
            offset += n;
        }
        Ok(())
    }

    pub(crate) fn head(&self) -> u64 { self.meaning.head() }
    pub(crate) fn end(&self) -> u64 { self.meaning.exit() }
    pub(crate) fn contains_start(&self, pc: u64) -> bool { self.position(pc).is_some() }

    /// First exact start shared with an ordinary uniform-stride run.
    /// Intersect each relevant encoded run, not its individual operations.
    pub(crate) fn first_on(&self, first: u64, last: u64, stride: u64) -> Option<u64> {
        debug_assert!(first <= last && stride > 0);
        let runs = &self.meaning.plan.steps;
        let from = runs.partition_point(|run| run.pc <= first).saturating_sub(1);
        for run in &runs[from..] {
            let begin = run.pc;
            if begin > last { break; }
            let length = u64::from(run.length);
            let end = run.end();
            let min = first.max(begin);
            let max = last.min(end - length);
            if min > max { continue; }
            let offset = (min - first) % stride;
            let Some(mut pc) = min.checked_add(if offset == 0 { 0 } else { stride - offset }) else { continue };
            // The congruence repeats within one instruction length.
            for _ in 0..length {
                if pc > max { break; }
                if (pc - begin) % length == 0 { return Some(pc); }
                let Some(next) = pc.checked_add(stride) else { break; };
                pc = next;
            }
        }
        None
    }

    fn position(&self, pc: u64) -> Option<u32> {
        self.meaning.plan.locate(pc).map(|(_, at)| at)
    }

    pub(crate) fn belongs_to(&self, memory: &Memory, index: &SpanIndex) -> bool {
        self.owner.matches(memory) && self.index_owner.matches(index) && !memory.is_external()
    }

    pub(crate) fn authorize<'a>(&'a self, memory: &'a Memory, index: &'a SpanIndex, cpu: &Cpu)
        -> Result<Authorized<'a>, Refusal>
    {
        if !self.belongs_to(memory, index) {
            return Err(Refusal::Owner);
        }
        let (step, position) = self.meaning.plan.locate(cpu.pc).ok_or(Refusal::Entry)?;
        if cpu.flags & (1 << 8) != 0 {
            return Err(Refusal::Trap);
        }
        if self.live.iter().any(|&h| index.get(h).is_none()) {
            return Err(Refusal::Generation);
        }
        // The raw Wasm host can write its exported memory. A live internal
        // subscription alone does not attest bytes against such a write.
        Self::walk(self.head(), &self.meaning.bytes, memory, |_, _| {})?;
        Ok(Authorized { cut: self, position, step, _memory: memory, _index: index })
    }

    #[cfg(test)]
    pub(crate) fn release(self, index: &mut SpanIndex) {
        if !self.index_owner.matches(index) {
            return;
        }
        for &h in self.live.iter() {
            index.invalidate(h);
        }
    }
}

impl Authorized<'_> {
    pub(crate) fn plan(&self) -> &Polynomial { &self.cut.meaning.plan }
}
