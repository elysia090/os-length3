//! A code candidate becomes a cut only after checking its actual executable
//! bytes, normalized effects, exact starts, and the owner's subscriptions.
use crate::{
    cache::{CodeIndexOwner, SpanHandle, SpanIndex},
    compiler::affine_cut::{Countdown, Translation, WitnessedRun, prefix_domain},
    cpu::Cpu,
    inline::InlineBuf,
    memory::{CodeOwner, Memory},
    rule::EntryDecode,
    x86::Instruction,
};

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

struct Run {
    ordinal: u32,
    offset: u32,
    length: u8,
    translation: Translation,
    prefix: u64,
}

struct Body {
    runs: InlineBuf<Run, 1>,
    count: u32,
    delta: u64,
}

impl Body {
    fn at(&self, ordinal: u32) -> &Run {
        &self.runs[self.runs.partition_point(|run| run.ordinal <= ordinal) - 1]
    }

    fn prefix(&self, ordinal: u32) -> u64 {
        debug_assert!(ordinal <= self.count);
        if ordinal == self.count { return self.delta; }
        let run = self.at(ordinal);
        run.prefix.wrapping_add(run.translation.delta(u64::from(ordinal - run.ordinal)))
    }
}

struct Layout {
    head: u64,
    body: Body,
    dec: u64,
    clock: Countdown,
    branch: u64,
    exit: u64,
}

pub(crate) struct CheckedCut {
    layout: Layout,
    bytes: Vec<u8>,
    owner: CodeOwner,
    index_owner: CodeIndexOwner,
    live: InlineBuf<SpanHandle, 2>,
}

/// The borrowed authority excludes mutation of the owner and index until
/// evaluation finishes. The continuation identifies a real instruction.
pub(crate) struct Authorized<'a> {
    cut: &'a CheckedCut,
    pub position: u32,
    _memory: &'a Memory,
    _index: &'a SpanIndex,
}

/// The exact decoder witnesses determine the meaning. The compiler does
/// not submit an independent opcode, register, width or branch claim.
pub(crate) struct CutMeaning<'a> {
    layout: Layout,
    source: &'a [WitnessedRun],
    tail: [&'a [u8]; 2],
}

impl<'a> CutMeaning<'a> {
    pub(crate) fn from_decoded(source: &'a [WitnessedRun], [latch, jump]: [&'a EntryDecode; 2])
        -> Result<Option<Self>, Refusal>
    {
        let Some(first) = source.first() else { return Ok(None); };
        let tail = [latch, jump].map(|w| w.record().bytes.as_slice());
        if !tail.into_iter().all(prefix_domain) { return Ok(None); }
        let Some(clock) = Countdown::from_decoded(latch.record().rule.instruction) else { return Ok(None); };
        let Instruction::Branch(5, displacement) = jump.record().rule.instruction else { return Ok(None); };
        let Some(word) = Translation::from_decoded(first.first.record().rule.instruction) else { return Ok(None); };
        if word.register.index == clock.register.index { return Ok(None); }

        let head = first.first.pc();
        let mut runs = InlineBuf::default();
        let (mut offset, mut count, mut delta) = (0u32, 0u32, 0u64);
        for witness in source {
            let record = witness.first.record();
            let Some(translation) = Translation::from_decoded(record.rule.instruction) else { return Ok(None); };
            if (translation.register, translation.width) != (word.register, word.width)
                || !prefix_domain(record.bytes.as_slice())
            {
                return Ok(None);
            }
            // The proposed counts must account for each real start, without
            // a gap before the next decoded run or the first control effect.
            if witness.count == 0 || head.checked_add(u64::from(offset)) != Some(witness.first.pc()) {
                return Err(Refusal::Meaning);
            }
            let length = record.rule.length;
            let bytes = u32::from(length).checked_mul(witness.count).ok_or(Refusal::Meaning)?;
            runs.push(Run { ordinal: count, offset, length, translation, prefix: delta });
            offset = offset.checked_add(bytes).ok_or(Refusal::Meaning)?;
            count = count.checked_add(witness.count).ok_or(Refusal::Meaning)?;
            delta = delta.wrapping_add(translation.delta(u64::from(witness.count)));
        }
        let dec = head.checked_add(u64::from(offset)).ok_or(Refusal::Meaning)?;
        let branch = dec.checked_add(tail[0].len() as u64).ok_or(Refusal::Meaning)?;
        let exit = branch.checked_add(tail[1].len() as u64).ok_or(Refusal::Meaning)?;
        if count > u32::MAX - 2 || dec != latch.pc() || branch != jump.pc()
            || exit.wrapping_add_signed(displacement) != head
        {
            return Err(Refusal::Meaning);
        }
        let body = Body { runs, count, delta };
        Ok(Some(Self { layout: Layout { head, body, dec, clock, branch, exit }, source, tail }))
    }

    pub(crate) fn head(&self) -> u64 { self.layout.head }
    pub(crate) fn exit(&self) -> u64 { self.layout.exit }

    pub(crate) fn bind(self, mut body_bytes: Vec<u8>, memory: &Memory, index: &mut SpanIndex) -> Result<CheckedCut, Refusal> {
        if u64::try_from(body_bytes.len()).ok() != Some(self.layout.dec - self.layout.head) {
            return Err(Refusal::Meaning);
        }
        let runs = &self.layout.body.runs;
        for (i, (run, witness)) in runs.iter().zip(self.source).enumerate() {
            let end = runs.get(i + 1).map_or(body_bytes.len(), |next| next.offset as usize);
            let bytes = &body_bytes[run.offset as usize..end];
            let token = witness.first.record().bytes.as_slice();
            let period = token.len();
            // Exact equality at one shift ties every represented start
            // to this run's decoder witness, not just the endpoints.
            if !bytes.starts_with(token) || bytes[period..] != bytes[..bytes.len() - period] {
                return Err(Refusal::Meaning);
            }
        }
        for tail in self.tail { body_bytes.extend_from_slice(tail); }
        CheckedCut::lease(self.layout, body_bytes, memory, index)
    }
}

impl CheckedCut {
    #[cfg(test)]
    pub(crate) fn admit(mut interval: CutInterval, source: [EntryDecode; 3], memory: &Memory, index: &mut SpanIndex)
        -> Result<Self, Refusal>
    {
        if memory.is_external() { return Err(Refusal::Owner); }
        let [body, latch, jump] = source;
        let runs = [WitnessedRun { first: body, count: interval.body_count }];
        let meaning = CutMeaning::from_decoded(&runs, [&latch, &jump])?.ok_or(Refusal::Meaning)?;
        let layout = &meaning.layout;
        let first = &layout.body.runs[0];
        if interval.head != layout.head || interval.branch != layout.branch || interval.exit != layout.exit
            || interval.body_len != first.length || interval.body != first.translation || interval.clock != layout.clock
        { return Err(Refusal::Meaning); }
        // The test adapter also rejects independently claimed tail bytes.
        let branch = (layout.branch - layout.head) as usize;
        let dec = (layout.dec - layout.head) as usize;
        if interval.bytes.get(dec..branch) != Some(meaning.tail[0])
            || interval.bytes.get(branch..) != Some(meaning.tail[1])
        { return Err(Refusal::Meaning); }
        interval.bytes.truncate(dec);
        meaning.bind(interval.bytes, memory, index)
    }

    fn lease(layout: Layout, bytes: Vec<u8>, memory: &Memory, index: &mut SpanIndex) -> Result<Self, Refusal> {
        if memory.is_external() { return Err(Refusal::Owner); }
        // Attest every byte and all source permissions, then acquire the
        // owner's generation leases. Nothing is executable beforehand.
        let mut pieces = InlineBuf::<_, 2>::default();
        Self::walk(layout.head, &bytes, memory, |pc, source| { pieces.push((pc, source)); })?;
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
        Ok(Self { layout, bytes, owner: memory.code_owner(), index_owner: index.code_owner(), live })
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

    pub(crate) fn head(&self) -> u64 { self.layout.head }
    pub(crate) fn end(&self) -> u64 { self.layout.exit }
    pub(crate) fn contains_start(&self, pc: u64) -> bool { self.position(pc).is_some() }

    /// First exact start shared with an ordinary uniform-stride run.
    /// Intersect each relevant encoded run, not its individual operations.
    pub(crate) fn first_on(&self, first: u64, last: u64, stride: u64) -> Option<u64> {
        debug_assert!(first <= last && stride > 0);
        let head = self.head();
        let runs = &self.layout.body.runs;
        let from = runs.partition_point(|run| head + u64::from(run.offset) <= first).saturating_sub(1);
        for (i, run) in runs.iter().enumerate().skip(from) {
            let begin = head + u64::from(run.offset);
            if begin > last { break; }
            let length = u64::from(run.length);
            let end = runs.get(i + 1).map_or(self.layout.dec, |next| head + u64::from(next.offset));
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
        [self.layout.dec, self.layout.branch].into_iter()
            .find(|&pc| first <= pc && pc <= last && (pc - first) % stride == 0)
    }

    fn position(&self, pc: u64) -> Option<u32> {
        let body = &self.layout.body;
        if pc == self.layout.dec { return Some(body.count); }
        if pc == self.layout.branch { return Some(body.count + 1); }
        if pc >= self.layout.dec { return None; }
        let offset = u32::try_from(pc.checked_sub(self.head())?).ok()?;
        let run = &body.runs[body.runs.partition_point(|run| run.offset <= offset) - 1];
        let difference = offset - run.offset;
        let length = u32::from(run.length);
        (difference % length == 0).then_some(run.ordinal + difference / length)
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
        let position = self.position(cpu.pc).ok_or(Refusal::Entry)?;
        if cpu.flags & (1 << 8) != 0 {
            return Err(Refusal::Trap);
        }
        if self.live.iter().any(|&h| index.get(h).is_none()) {
            return Err(Refusal::Generation);
        }
        // The raw Wasm host can write its exported memory. A live internal
        // subscription alone does not attest bytes against such a write.
        Self::walk(self.head(), &self.bytes, memory, |_, _| {})?;
        Ok(Authorized { cut: self, position, _memory: memory, _index: index })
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
    pub(crate) fn producer(&self, ordinal: u32) -> Translation {
        debug_assert!(ordinal < self.body_count());
        self.cut.layout.body.at(ordinal).translation
    }
    pub(crate) fn prefix_delta(&self, ordinal: u32) -> u64 { self.cut.layout.body.prefix(ordinal) }
    pub(crate) fn clock(&self) -> Countdown { self.cut.layout.clock }
    pub(crate) fn body_count(&self) -> u32 { self.cut.layout.body.count }
    pub(crate) fn exit(&self) -> u64 { self.cut.end() }

    pub(crate) fn pc(&self, position: u32) -> u64 {
        if position == self.body_count() + 1 { return self.cut.layout.branch; }
        if position == self.body_count() { return self.cut.layout.dec; }
        let run = self.cut.layout.body.at(position);
        self.cut.head() + u64::from(run.offset) + u64::from(position - run.ordinal) * u64::from(run.length)
    }
}
