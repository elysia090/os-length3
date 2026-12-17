//! A code candidate becomes a cut only after checking its actual executable
//! bytes, normalized effects, exact starts, and the owner's subscriptions.
use crate::{
    cache::{CodeIndexOwner, SpanHandle, SpanIndex},
    compiler::affine_cut::{Countdown, Translation},
    cpu::Cpu,
    inline::InlineBuf,
    memory::{CodeOwner, Memory},
    rule::EntryDecode,
    x86::{Instruction, Operand},
};

use super::CutRefusal as Refusal;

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

pub(crate) struct CheckedCut {
    interval: CutInterval,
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
    head: u64,
    dec: u64,
    branch: u64,
    exit: u64,
    body: Translation,
    clock: Countdown,
    body_count: u32,
    encoded: [&'a [u8]; 3],
}

impl<'a> CutMeaning<'a> {
    pub(crate) fn from_decoded(body_count: u32, source: [&'a EntryDecode; 3]) -> Result<Option<Self>, Refusal> {
        let [first, latch, jump] = source;
        let [body, clock, edge] = source.map(EntryDecode::record);
        let encoded = [body.bytes.as_slice(), clock.bytes.as_slice(), edge.bytes.as_slice()];
        if !encoded.into_iter().all(crate::compiler::affine_cut::prefix_domain) {
            return Ok(None);
        }
        let Instruction::Alu(op, width, Operand::Register(reg), operand) = body.rule.instruction else { return Ok(None); };
        let Some(body) = Translation::from_meaning(op, width, reg, operand) else { return Ok(None); };
        let Some(clock) = Countdown::from_decoded(clock.rule.instruction) else { return Ok(None); };
        if body.register.index >= 16 || body.register.index == clock.register.index {
            return Ok(None);
        }
        let Instruction::Branch(5, displacement) = edge.rule.instruction else { return Ok(None); };
        if body_count == 0 || body_count > u32::MAX - 2 { return Err(Refusal::Meaning); }
        let head = first.pc();
        let dec = head.checked_add(encoded[0].len() as u64 * u64::from(body_count)).ok_or(Refusal::Meaning)?;
        let branch = dec.checked_add(encoded[1].len() as u64).ok_or(Refusal::Meaning)?;
        let exit = branch.checked_add(encoded[2].len() as u64).ok_or(Refusal::Meaning)?;
        if dec != latch.pc() || branch != jump.pc() || exit.wrapping_add_signed(displacement) != head {
            return Err(Refusal::Meaning);
        }
        Ok(Some(Self { head, dec, branch, exit, body, clock, body_count, encoded }))
    }

    pub(crate) fn head(&self) -> u64 { self.head }
    pub(crate) fn exit(&self) -> u64 { self.exit }

    pub(crate) fn bind(self, mut body_bytes: Vec<u8>, memory: &Memory, index: &mut SpanIndex) -> Result<CheckedCut, Refusal> {
        let [token, dec, jump] = self.encoded;
        let period = token.len();
        // Exact equality at one shift proves all internal starts against
        // the one decoder token, not just the first and final instructions.
        let len = body_bytes.len();
        if u64::try_from(len).ok() != Some(self.dec - self.head)
            || !body_bytes.starts_with(token) || body_bytes[period..] != body_bytes[..len - period]
        { return Err(Refusal::Meaning); }
        body_bytes.extend_from_slice(dec);
        body_bytes.extend_from_slice(jump);
        let interval = CutInterval {
            head: self.head, body: self.body, body_count: self.body_count, body_len: period as u8,
            clock: self.clock, branch: self.branch, exit: self.exit, bytes: body_bytes,
        };
        CheckedCut::lease(interval, memory, index)
    }
}

impl CheckedCut {
    #[cfg(test)]
    pub(crate) fn admit(mut interval: CutInterval, source: [EntryDecode; 3], memory: &Memory, index: &mut SpanIndex)
        -> Result<Self, Refusal>
    {
        if memory.is_external() { return Err(Refusal::Owner); }
        let meaning = CutMeaning::from_decoded(interval.body_count, source.each_ref())?.ok_or(Refusal::Meaning)?;
        if interval.head != meaning.head || interval.branch != meaning.branch || interval.exit != meaning.exit
            || interval.body_len as usize != meaning.encoded[0].len() || interval.body != meaning.body
            || interval.clock != meaning.clock
        { return Err(Refusal::Meaning); }
        // The test adapter also rejects independently claimed tail bytes.
        let branch = (meaning.branch - meaning.head) as usize;
        let dec = (meaning.dec - meaning.head) as usize;
        if interval.bytes.get(dec..branch) != Some(meaning.encoded[1])
            || interval.bytes.get(branch..) != Some(meaning.encoded[2])
        { return Err(Refusal::Meaning); }
        interval.bytes.truncate(dec);
        meaning.bind(interval.bytes, memory, index)
    }

    fn lease(interval: CutInterval, memory: &Memory, index: &mut SpanIndex) -> Result<Self, Refusal> {
        if memory.is_external() { return Err(Refusal::Owner); }
        // Attest every byte and all source permissions, then acquire the
        // owner's generation leases. Nothing is executable beforehand.
        let mut pieces = InlineBuf::<_, 2>::default();
        Self::walk(&interval, memory, |pc, source| { pieces.push((pc, source)); })?;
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
        Ok(Self { interval, owner: memory.code_owner(), index_owner: index.code_owner(), live })
    }

    fn walk(interval: &CutInterval, memory: &Memory, mut record: impl FnMut(u64, crate::cache::ByteSource))
        -> Result<(), Refusal>
    {
        let mut offset = 0;
        while offset < interval.bytes.len() {
            let pc = interval.head.checked_add(offset as u64).ok_or(Refusal::Meaning)?;
            let (page, source) = memory.fetch_slice(pc).map_err(|_| Refusal::Bytes)?.ok_or(Refusal::Owner)?;
            let n = page.len().min(interval.bytes.len() - offset);
            if n == 0 || page[..n] != interval.bytes[offset..offset + n] {
                return Err(Refusal::Bytes);
            }
            record(pc, source);
            offset += n;
        }
        Ok(())
    }

    pub(crate) fn head(&self) -> u64 { self.interval.head }
    pub(crate) fn end(&self) -> u64 { self.interval.exit }
    pub(crate) fn contains_start(&self, pc: u64) -> bool { self.position(pc).is_some() }

    /// First common start of this cut and an ordered run with uniform stride.
    /// Body and DEC start on one progression; the closing branch is exact.
    pub(crate) fn first_on(&self, first: u64, last: u64, stride: u64) -> Option<u64> {
        debug_assert!(first <= last && stride > 0);
        let branch = self.interval.branch;
        let branch = (first <= branch && branch <= last && (branch - first) % stride == 0)
            .then_some(branch);
        let step = u64::from(self.interval.body_len);
        let last_body = self.head() + step * u64::from(self.interval.body_count);
        let min = first.max(self.head());
        let max = last.min(last_body);
        if min <= max {
            let offset = (min - first) % stride;
            if let Some(mut pc) = min.checked_add(if offset == 0 { 0 } else { stride - offset }) {
                // The residue of this run repeats within one instruction
                // width of the verified cut. Do not enumerate guest starts.
                for _ in 0..step {
                    if pc > max { break; }
                    if (pc - self.head()) % step == 0 { return Some(pc); }
                    let Some(next) = pc.checked_add(stride) else { break; };
                    pc = next;
                }
            }
        }
        branch
    }

    fn position(&self, pc: u64) -> Option<u32> {
        if pc == self.interval.branch {
            return Some(self.interval.body_count + 1);
        }
        let offset = pc.checked_sub(self.head())?;
        let len = u64::from(self.interval.body_len);
        let ordinal = u32::try_from(offset / len).ok()?;
        (offset % len == 0 && ordinal <= self.interval.body_count).then_some(ordinal)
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
        Self::walk(&self.interval, memory, |_, _| {})?;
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
    pub(crate) fn body(&self) -> Translation { self.cut.interval.body }
    pub(crate) fn clock(&self) -> Countdown { self.cut.interval.clock }
    pub(crate) fn body_count(&self) -> u32 { self.cut.interval.body_count }
    pub(crate) fn exit(&self) -> u64 { self.cut.end() }

    pub(crate) fn pc(&self, position: u32) -> u64 {
        if position == self.body_count() + 1 {
            self.cut.interval.branch
        } else {
            self.cut.head() + u64::from(position) * u64::from(self.cut.interval.body_len)
        }
    }
}
