//! Refill only when a rule or decoder requests the next byte. The owner
//! chooses the contiguous prefix. Only consumed bytes enter a placement.
use crate::{
    mem::index::ByteSource,
    support::inline_storage::InlineBuf,
    cache::preparation_records::{RuleBytes, RuleRecord},
    mem::Memory,
    arch::x86::{decode::{self, Instruction}, fetch::MAX_INSTRUCTION},
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rule {
    pub instruction: Instruction,
    pub length: u8,
    pub flags: u8,
}
impl Rule {
    /// Host, repeat and system operations require a fresh dispatch boundary.
    #[inline]
    pub(crate) fn can_chain(&self) -> bool {
        !matches!(self.instruction, Instruction::System(_) | Instruction::Syscall | Instruction::String { .. })
    }

    /// A system instruction may be the last of a grant that began earlier.
    /// The grant itself ends before any device edge.
    pub(crate) fn can_end(&self) -> bool {
        self.can_chain() || matches!(self.instruction, Instruction::System(_))
    }

    /// Does the grant outlive this instruction? These system instructions
    /// change CPU state only: no translation, no device and, except STI, no
    /// interrupt that could be delivered now. After STI the board decides.
    pub(crate) fn can_continue(&self) -> bool {
        use crate::arch::x86::decode::System::*;
        self.can_chain() || matches!(self.instruction, Instruction::System(
            Interrupt(_) | SwapGs | ReadSegment(..) | VerifySegment(..) | Segment(..) | CpuId | Tsc
            | FxState(..) | LoadMxcsr(_) | FlushLine(_)))
    }

    /// The dispatch hints always follow from the instruction.
    pub fn new(instruction: Instruction, length: u8) -> Self {
        Self { instruction, length, flags: instruction.rule_flags() }
    }
}
pub use crate::arch::x86::fetch::DecodeError;
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Work {
    pub fetched: u64,
    pub decoded: u64,
    pub rule_hits: u64,
    pub placement_hits: u64,
    pub unique_starts: u64,
    pub retired: u64,
    /// Completed dispatch work, including REP elements and attempted faults.
    pub units: u64,
    pub promoted: u64,
    pub compiled_entries: u64,
    /// Retired by generated code or by a proved lap, wherever the lap was
    /// found: everything but single steps.
    pub compiled_retired: u64,
}
/// Edges borrow bytes from immutable rules. A node represents the
/// entire prefix through end. Only a real fork needs a byte-indexed row.
/// Rows and nodes start at one. Zero denotes the root row or an empty arm.
#[derive(Clone, Copy)]
struct Node {
    rule: u32,
    row: u32,
    end: u8,
}
const _: () = assert!(core::mem::size_of::<Node>() == 12);

enum Search {
    Hit(u32),
    Miss { row: u32, byte: u8, common: usize },
}

/// One linear instruction read with a 15-byte architectural bound. Memory
/// permission faults retain the exact byte address, including second pages.
pub struct Fetch<'a> {
    // None when the bytes were copied out before: there is no more to fetch.
    memory: Option<&'a Memory>,
    pub(crate) mode: decode::Mode,
    // Bytes available from the owner vs. bytes consumed by the decoder.
    available: usize,
    // A bit marks the start of each owner-supplied contiguous prefix.
    starts: u16,
    pc: u64,
    bytes: [u8; MAX_INSTRUCTION],
    sources: [ByteSource; MAX_INSTRUCTION],
    length: usize,
    cursor: usize,
    work: &'a mut Work,
}
impl<'a> Fetch<'a> {
    fn new(memory: Option<&'a Memory>, pc: u64, work: &'a mut Work) -> Self {
        Self {
            memory,
            mode: decode::Mode::User,
            available: 0,
            starts: 0,
            pc,
            bytes: [0; MAX_INSTRUCTION],
            sources: [ByteSource {
                frame: 0,
                offset: 0,
                mapping: 0,
            }; MAX_INSTRUCTION],
            length: 0,
            cursor: 0,
            work,
        }
    }
    #[inline]
    pub fn byte(&mut self) -> Result<u8, DecodeError> {
        if self.cursor == MAX_INSTRUCTION {
            return Err(DecodeError::TooLong);
        }
        if self.cursor == self.length {
            if self.length == self.available {
                self.refill()?;
            }
            self.length += 1;
            self.work.fetched += 1;
        }
        let value = self.bytes[self.cursor];
        self.cursor += 1;
        Ok(value)
    }
    #[inline(never)]
    fn refill(&mut self) -> Result<(), DecodeError> {
        let address = self.pc.checked_add(self.length as u64).ok_or(DecodeError::Unsupported)?;
        let dst = &mut self.bytes[self.length..];
        let memory = self.memory.ok_or(DecodeError::Unsupported)?;
        let (src, n) = memory.fetch_prefix(address, dst).map_err(DecodeError::Fault)?;
        if n == 0 || n > dst.len() || usize::from(src.offset) + n > crate::mem::PAGE
            || address.checked_add(n as u64 - 1).is_none()
        {
            return Err(DecodeError::Unsupported);
        }
        self.starts |= 1 << self.length;
        self.sources[self.length] = src;
        self.available += n;
        Ok(())
    }
    #[inline]
    pub(crate) fn u32_le(&mut self) -> Result<u32, DecodeError> {
        Ok(u32::from_le_bytes([self.byte()?, self.byte()?, self.byte()?, self.byte()?]))
    }
    pub fn immediate(&mut self, count: usize) -> Result<u64, DecodeError> {
        crate::arch::x86::fetch::InstructionBytes::immediate(self, count)
    }
    pub fn consumed(&self) -> u8 {
        self.cursor as u8
    }
}
/// Decode an owner-local entry once, without publishing a trie or placement.
pub(crate) fn decode_for_entry(
    memory: &Memory, pc: u64, work: &mut Work,
) -> Result<RuleRecord, DecodeError> {
    let mut fetch = Fetch::new(Some(memory), pc, work);
    let (instruction, flags) = decode::decode_fast(&mut fetch)?;
    let length = fetch.consumed();
    fetch.work.decoded += 1;
    Ok(RuleRecord {
        rule: Rule { instruction, length, flags },
        bytes: RuleBytes::from_slice(&fetch.bytes[..usize::from(length)]),
    })
}

/// Decode an instruction from exactly its own bytes.
pub(crate) fn decode_bytes(bytes: &[u8]) -> Option<RuleRecord> {
    if bytes.len() > MAX_INSTRUCTION {
        return None;
    }
    let mut work = Work::default();
    let mut fetch = Fetch::new(None, 0, &mut work);
    fetch.bytes[..bytes.len()].copy_from_slice(bytes);
    fetch.available = bytes.len();
    let (instruction, flags) = decode::decode_fast(&mut fetch).ok()?;
    let length = fetch.consumed();
    (usize::from(length) == bytes.len()).then_some(RuleRecord {
        rule: Rule { instruction, length, flags },
        bytes: RuleBytes::from_slice(bytes),
    })
}

/// A read-only statement from the ordinary decoder about the exact
/// instruction bytes it consumed. It grants no owner or mapping authority.
pub(crate) struct EntryDecode {
    pc: u64,
    record: RuleRecord,
}

impl EntryDecode {
    pub(crate) fn read(memory: &Memory, pc: u64, work: &mut Work) -> Result<Self, DecodeError> {
        Ok(Self { pc, record: decode_for_entry(memory, pc, work)? })
    }

    pub(crate) fn pc(&self) -> u64 { self.pc }
    pub(crate) fn record(&self) -> &RuleRecord { &self.record }
}

pub struct Resolved {
    pub id: u32,
    pub sources: [ByteSource; MAX_INSTRUCTION],
    pub length: u8,
    // Placement needs only sources[0] and length on a single prefix.
    // The public resolve method expands every consumed byte.
    pub(crate) contiguous: bool,
}
impl Fetch<'_> {
    #[inline]
    fn resolved(self, id: u32, length: u8) -> Resolved {
        let starts = self.starts & ((1 << length) - 1);
        let mut record = Resolved { id, sources: self.sources, length, contiguous: starts == 1 };
        if !record.contiguous { record.expand(starts); }
        record
    }
}
impl Resolved {
    // A prefix ends exactly at the next owner grant. No expansion reads
    // memory or extends the instruction past the consumed length.
    fn expand(&mut self, starts: u16) {
        for i in 1..usize::from(self.length) {
            if starts & (1 << i) == 0 {
                let previous = self.sources[i - 1];
                self.sources[i] = ByteSource { offset: previous.offset + 1, ..previous };
            }
        }
    }
}

pub struct RuleStore {
    pub(crate) mode: decode::Mode,
    // Immutable image offsets survive address-space changes. Rule IDs
    // live exactly as long as this decoder mode and this physical image.
    pub(crate) image: crate::mem::index::IdImage,
    pub(crate) image_entries: crate::mem::index::IdImage,
    // Scalar work paid at an immutable start survives its virtual placement.
    pub(crate) image_work: crate::mem::index::IdImage,
    root: [u32; 256],
    nodes: InlineBuf<Node, 64>,
    forks: Vec<[u32; 256]>,
    rules: InlineBuf<RuleRecord, 16>,
    locally_decoded: InlineBuf<u64, 1>,
}
impl Default for RuleStore {
    fn default() -> Self {
        Self {
            mode: decode::Mode::User,
            image: crate::mem::index::IdImage::new(1 << 30),
            image_entries: crate::mem::index::IdImage::new(1 << 30),
            image_work: crate::mem::index::IdImage::new(1 << 30),
            root: [0; 256], nodes: Default::default(), forks: Vec::new(), rules: Default::default(),
            locally_decoded: Default::default(),
        }
    }
}
impl RuleStore {
    pub fn rule(&self, id: u32) -> Rule {
        self.rules[id as usize].rule
    }
    pub(crate) fn record_copy(&self, id: u32) -> RuleRecord {
        self.rules[id as usize]
    }
    /// A shared hint, even on a successful input match, is not an actual
    /// decoder witness. Only the local decoder sets the provenance bit.
    pub(crate) fn local_decode(&self, pc: u64, id: u32) -> Option<EntryDecode> {
        let mask = 1u64 << (id % u64::BITS);
        let seen = self.locally_decoded.get((id / u64::BITS) as usize)?;
        if seen & mask == 0 { return None; }
        Some(EntryDecode { pc, record: *self.rules.get(id as usize)? })
    }

    fn mark_decoded(&mut self, id: u32) {
        let word = (id / u64::BITS) as usize;
        while self.locally_decoded.len() <= word {
            self.locally_decoded.push(0);
        }
        self.locally_decoded[word] |= 1u64 << (id % u64::BITS);
    }

    #[inline]
    fn arm(&self, row: u32, byte: u8) -> u32 {
        let table = if row == 0 { &self.root } else { &self.forks[row as usize - 1] };
        table[usize::from(byte)]
    }

    // Both imports and execution traverse the same compressed path. The
    // reader decides how much is available. Stop at the very first mismatch.
    #[inline(always)]
    fn search<E>(&self, mut next: impl FnMut(usize) -> Result<u8, E>) -> Result<Search, E> {
        let mut row = 0;
        let mut at = 0;
        loop {
            let byte = next(at)?;
            let child = self.arm(row, byte);
            if child == 0 {
                return Ok(Search::Miss { row, byte, common: at });
            }
            let node = self.nodes[child as usize - 1];
            at += 1;
            let end = usize::from(node.end);
            if at < end {
                let key = self.rules[node.rule as usize].bytes.as_slice();
                for &expected in &key[at..end] {
                    if next(at)? != expected {
                        return Ok(Search::Miss { row, byte, common: at });
                    }
                    at += 1;
                }
            }
            if node.row == 0 { return Ok(Search::Hit(node.rule)); }
            row = node.row;
        }
    }

    #[cold]
    fn insert(&mut self, rule: u32, row: u32, byte: u8, common: usize) {
        let record = &self.rules[rule as usize];
        let bytes = record.bytes.as_slice();
        let leaf = Node { rule, row: 0, end: record.rule.length };
        if bytes.len() <= common {
            // A real decode may end inside a longer imported hint. Replace
            // the first edge covering that endpoint. No stale suffix survives.
            let mut row = 0;
            let mut at = 0;
            loop {
                let child = self.arm(row, bytes[at]);
                let node = &mut self.nodes[child as usize - 1];
                at = usize::from(node.end);
                if at >= bytes.len() {
                    *node = leaf;
                    return;
                }
                row = node.row;
            }
        }
        let slot = if row == 0 { &mut self.root } else { &mut self.forks[row as usize - 1] };
        let edge = &mut slot[usize::from(byte)];
        let id = self.nodes.push(leaf) as u32 + 1;
        if *edge == 0 {
            *edge = id;
            return;
        }
        let prev = self.nodes[*edge as usize - 1];
        let old = self.rules[prev.rule as usize].bytes.as_slice()[common];
        let mut fork = [0; 256];
        fork[usize::from(old)] = *edge;
        fork[usize::from(bytes[common])] = id;
        self.forks.push(fork);
        let fork = Node { rule, row: self.forks.len() as u32, end: common as u8 };
        let id = self.nodes.push(fork) as u32 + 1;
        // Growing the fork arena can move the original row.
        let slot = if row == 0 { &mut self.root } else { &mut self.forks[row as usize - 1] };
        slot[usize::from(byte)] = id;
    }

    pub(crate) fn learn(&mut self, record: RuleRecord) -> bool {
        self.learn_id(record).is_some()
    }
    pub(crate) fn learn_id(&mut self, record: RuleRecord) -> Option<u32> {
        let bytes = record.bytes.as_slice();
        if bytes.len() != usize::from(record.rule.length) { return None; }
        // Exhausting a shorter incoming key cannot hide an existing rule.
        match self.search(|i| bytes.get(i).copied().ok_or(())).ok()? {
            Search::Hit(id) => (self.rules[id as usize] == record).then_some(id),
            Search::Miss { row, byte, common } => {
                if self.rules.len() >= crate::cache::preparation_records::MAX_RULES { return None; }
                let id = self.rules.push(record) as u32;
                self.insert(id, row, byte, common);
                Some(id)
            }
        }
    }
    pub fn resolve(
        &mut self, memory: &Memory, pc: u64, work: &mut Work,
    ) -> Result<Resolved, DecodeError> {
        let mut record = self.resolve_for_placement(memory, pc, work)?;
        if record.contiguous { record.expand(1); }
        Ok(record)
    }

    #[inline(never)]
    pub(crate) fn resolve_for_placement(
        &mut self,
        memory: &Memory,
        pc: u64,
        work: &mut Work,
    ) -> Result<Resolved, DecodeError> {
        let mut read = Fetch::new(Some(memory), pc, work);
        read.mode = self.mode;
        let (row, byte, common) = match self.search(|_| read.byte())? {
            Search::Hit(rule) => {
                read.work.rule_hits += 1;
                let length = read.consumed();
                return Ok(read.resolved(rule, length));
            }
            Search::Miss { row, byte, common } => (row, byte, common),
        };
        // Replay the prefix without repeating physical fetches. No record or
        // trie node is published on Unsupported/TooLong/a precise byte fault.
        read.cursor = 0;
        let (instruction, flags) = decode::decode_fast(&mut read)?;
        let length = read.consumed();
        let bytes = &read.bytes[..usize::from(length)];
        read.work.decoded += 1;
        let id = self.rules.push(RuleRecord {
            rule: Rule { instruction, length, flags },
            bytes: RuleBytes::from_slice(bytes),
        }) as u32;
        self.mark_decoded(id);
        self.insert(id, row, byte, common);
        Ok(read.resolved(id, length))
    }
}

#[cfg(test)]
#[path = "../../test/unit/exec/rules.rs"]
mod tests;
