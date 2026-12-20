//! Refill only when a rule or decoder requests the next byte. The owner
//! chooses the contiguous prefix. Only consumed bytes enter a placement.
use crate::{
    cache::ByteSource,
    inline::InlineBuf,
    learning::{RuleBytes, RuleRecord},
    memory::Memory,
    x86::{self, Instruction},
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

    /// Imported rules derive dispatch hints from the checked semantic record,
    /// never from external flag bits. The private byte format is unchanged.
    pub fn new(instruction: Instruction, length: u8) -> Self {
        Self { instruction, length, flags: instruction.rule_flags() }
    }
}
pub use crate::fetch::DecodeError;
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
    pub tier1_entries: u64,
    pub tier1_retired: u64,
}
const NODE_NONE: u32 = u32::MAX;
const EDGE_EMPTY: u8 = 0;
const EDGE_ONE: u8 = 1;
const EDGE_MANY: u8 = 2;

/// A zero-based rule slot is distinct from a one-based child or a zero-based
/// branch arena slot. A root byte of zero means no node, not instruction #0.
#[derive(Clone, Copy)]
struct Node {
    rule: u32,
    child_or_many: u32,
    byte: u8,
    kind: u8,
}
const _: () = assert!(core::mem::size_of::<Node>() == 12);
#[derive(Default)]
struct BranchEdges {
    present: [u64; 4],
    children: Vec<u32>,
}
impl BranchEdges {
    fn rank(&self, byte: u8) -> usize {
        let word = usize::from(byte / 64);
        self.present[..word].iter().map(|w| w.count_ones() as usize).sum::<usize>()
            + (self.present[word] & ((1u64 << (byte % 64)) - 1)).count_ones() as usize
    }
    fn insert(&mut self, byte: u8, child: u32) {
        self.children.insert(self.rank(byte), child);
        self.present[usize::from(byte / 64)] |= 1u64 << (byte % 64);
    }
}
/// One linear instruction read with a 15-byte architectural bound. Memory
/// permission faults retain the exact byte address, including second pages.
pub struct Fetch<'a> {
    memory: &'a Memory,
    pub(crate) mode: x86::Mode,
    // Bytes available from the owner vs. bytes consumed by the decoder.
    available: usize,
    first_window: usize,
    pc: u64,
    bytes: [u8; 15],
    sources: [ByteSource; 15],
    length: usize,
    cursor: usize,
    work: &'a mut Work,
}
impl<'a> Fetch<'a> {
    fn new(memory: &'a Memory, pc: u64, work: &'a mut Work) -> Self {
        Self {
            memory,
            mode: x86::Mode::User,
            available: 0,
            first_window: 0,
            pc,
            bytes: [0; 15],
            sources: [ByteSource {
                frame: 0,
                offset: 0,
                mapping: 0,
            }; 15],
            length: 0,
            cursor: 0,
            work,
        }
    }
    #[inline]
    pub fn byte(&mut self) -> Result<u8, DecodeError> {
        if self.cursor == 15 {
            return Err(DecodeError::TooLong);
        }
        if self.cursor == self.length {
            if self.length == self.available {
                self.refill()?;
            } else {
                let src = self.sources[self.length - 1];
                self.sources[self.length] = ByteSource { offset: src.offset + 1, ..src };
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
        let (src, n) = self.memory.fetch_prefix(address, dst).map_err(DecodeError::Fault)?;
        if n == 0 || n > dst.len() || usize::from(src.offset) + n > crate::memory::PAGE
            || address.checked_add(n as u64 - 1).is_none()
        {
            return Err(DecodeError::Unsupported);
        }
        if self.length == 0 {
            self.first_window = n;
        }
        self.sources[self.length] = src;
        self.available += n;
        Ok(())
    }
    #[inline]
    pub(crate) fn u32_le(&mut self) -> Result<u32, DecodeError> {
        Ok(u32::from_le_bytes([self.byte()?, self.byte()?, self.byte()?, self.byte()?]))
    }
    pub fn immediate(&mut self, count: usize) -> Result<u64, DecodeError> {
        crate::fetch::InstructionBytes::immediate(self, count)
    }
    pub fn consumed(&self) -> u8 {
        self.cursor as u8
    }
}
/// Decode an owner-local entry once, without publishing a trie or placement.
pub(crate) fn decode_for_entry(
    memory: &Memory, pc: u64, work: &mut Work,
) -> Result<RuleRecord, DecodeError> {
    let mut fetch = Fetch::new(memory, pc, work);
    let (instruction, flags) = x86::decode_fast(&mut fetch)?;
    let length = fetch.consumed();
    fetch.work.decoded += 1;
    Ok(RuleRecord {
        rule: Rule { instruction, length, flags },
        bytes: RuleBytes::from_slice(&fetch.bytes[..usize::from(length)]),
    })
}

/// A read-only statement from the ordinary decoder about the exact
/// instruction bytes it consumed. It grants no owner or mapping authority.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) struct EntryDecode {
    pc: u64,
    record: RuleRecord,
}

#[cfg(any(target_arch = "wasm32", test))]
impl EntryDecode {
    pub(crate) fn read(memory: &Memory, pc: u64, work: &mut Work) -> Result<Self, DecodeError> {
        Ok(Self { pc, record: decode_for_entry(memory, pc, work)? })
    }

    pub(crate) fn pc(&self) -> u64 { self.pc }
    pub(crate) fn record(&self) -> &RuleRecord { &self.record }
}

pub struct Resolved {
    pub id: u32,
    pub sources: [ByteSource; 15],
    pub length: u8,
    pub(crate) contiguous: bool,
}
impl Fetch<'_> {
    #[inline]
    fn resolved(self, id: u32, length: u8) -> Resolved {
        Resolved {
            id,
            sources: self.sources,
            length,
            contiguous: usize::from(length) <= self.first_window,
        }
    }
}
pub struct RuleStore {
    pub(crate) mode: x86::Mode,
    root: [u32; 256],
    nodes: InlineBuf<Node, 64>,
    many_edges: Vec<BranchEdges>,
    rules: InlineBuf<RuleRecord, 16>,
    #[cfg(any(target_arch = "wasm32", test))]
    locally_decoded: InlineBuf<u64, 1>,
}
impl Default for RuleStore {
    fn default() -> Self {
        Self {
            mode: x86::Mode::User,
            root: [0; 256], nodes: Default::default(), many_edges: Vec::new(), rules: Default::default(),
            #[cfg(any(target_arch = "wasm32", test))]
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
    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn local_decode(&self, pc: u64, id: u32) -> Option<EntryDecode> {
        let mask = 1u64 << (id % u64::BITS);
        let seen = self.locally_decoded.get((id / u64::BITS) as usize)?;
        if seen & mask == 0 { return None; }
        Some(EntryDecode { pc, record: *self.rules.get(id as usize)? })
    }

    #[cfg(any(target_arch = "wasm32", test))]
    fn mark_decoded(&mut self, id: u32) {
        let word = (id / u64::BITS) as usize;
        while self.locally_decoded.len() <= word {
            self.locally_decoded.push(0);
        }
        self.locally_decoded[word] |= 1u64 << (id % u64::BITS);
    }

    #[inline]
    fn child(&self, node: Node, byte: u8) -> u32 {
        match node.kind {
            EDGE_ONE if node.byte == byte => node.child_or_many,
            EDGE_MANY => self.lookup_many_cold(node.child_or_many, byte),
            _ => 0,
        }
    }
    #[cold]
    #[inline(never)]
    fn lookup_many_cold(&self, many: u32, byte: u8) -> u32 {
        let edges = &self.many_edges[many as usize];
        if edges.present[usize::from(byte / 64)] & (1u64 << (byte % 64)) == 0 {
            0
        } else {
            edges.children[edges.rank(byte)]
        }
    }
    // Only an actual collision enters the rank/arena path. Every absent
    // suffix uses exactly one previous parent write and no repeated lookup.
    #[cold]
    #[inline(never)]
    fn attach_edge_cold(&mut self, parent: u32, byte: u8, child: u32) {
        let n = &mut self.nodes[(parent - 1) as usize];
        match n.kind {
            EDGE_EMPTY => {
                n.byte = byte;
                n.child_or_many = child;
                n.kind = EDGE_ONE;
            }
            EDGE_ONE => {
                let mut edges = BranchEdges::default();
                edges.insert(n.byte, n.child_or_many);
                edges.insert(byte, child);
                n.child_or_many = self.many_edges.len() as u32;
                n.kind = EDGE_MANY;
                self.many_edges.push(edges);
            }
            _ => self.many_edges[n.child_or_many as usize].insert(byte, child),
        }
    }
    #[inline]
    fn append_chain(&mut self, parent: u32, suffix: &[u8], rule: u32) {
        let (&first, rest) = suffix.split_first().expect("nonempty missing suffix");
        let first_id = self.nodes.len() as u32 + 1;
        if parent == 0 {
            self.root[usize::from(first)] = first_id;
        } else {
            self.attach_edge_cold(parent, first, first_id);
        }
        for &byte in rest {
            let child_or_many = self.nodes.len() as u32 + 2;
            self.nodes.push(Node { rule: NODE_NONE, byte, child_or_many, kind: EDGE_ONE });
        }
        self.nodes.push(Node { rule, byte: 0, child_or_many: 0, kind: EDGE_EMPTY });
    }
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn learn(&mut self, record: RuleRecord) -> bool {
        self.learn_id(record).is_some()
    }
    pub(crate) fn learn_id(&mut self, record: RuleRecord) -> Option<u32> {
        let bytes = record.bytes.as_slice();
        let (&first, rest) = bytes.split_first()?;
        let mut id = self.root[usize::from(first)];
        let mut parent = 0;
        let mut missing = 0;
        if id != 0 {
            for (i, &byte) in rest.iter().enumerate() {
                let n = self.nodes[(id - 1) as usize];
                if n.rule != NODE_NONE {
                    return None; // A known terminal cannot be extended by import.
                }
                parent = id;
                id = self.child(n, byte);
                if id == 0 {
                    missing = i + 1;
                    break;
                }
            }
            if id != 0 {
                let n = self.nodes[(id - 1) as usize];
                if n.rule != NODE_NONE {
                    return (self.rules[n.rule as usize] == record).then_some(n.rule);
                }
                if n.kind != EDGE_EMPTY || self.rules.len() >= crate::learning::MAX_RULES {
                    return None; // Import cannot shadow a longer rule.
                }
                let rule = self.rules.push(record) as u32;
                self.nodes[(id - 1) as usize].rule = rule;
                return Some(rule);
            }
        }
        if self.rules.len() >= crate::learning::MAX_RULES {
            return None;
        }
        let rule = self.rules.push(record) as u32;
        self.append_chain(parent, &bytes[missing..], rule);
        Some(rule)
    }
    #[inline(never)]
    pub fn resolve(
        &mut self,
        memory: &Memory,
        pc: u64,
        work: &mut Work,
    ) -> Result<Resolved, DecodeError> {
        let mut read = Fetch::new(memory, pc, work);
        read.mode = self.mode;
        let first = read.byte()?;
        let mut parent = 0;
        let mut id = self.root[usize::from(first)];
        while id != 0 {
            let n = self.nodes[(id - 1) as usize];
            if n.rule != NODE_NONE {
                read.work.rule_hits += 1;
                let length = read.consumed();
                return Ok(read.resolved(n.rule, length));
            }
            parent = id;
            id = self.child(n, read.byte()?);
        }
        let missing = read.cursor - 1;
        // Replay the prefix without repeating physical fetches. No record or
        // trie node is published on Unsupported/TooLong/a precise byte fault.
        read.cursor = 0;
        let (instruction, flags) = x86::decode_fast(&mut read)?;
        let length = read.consumed();
        let bytes = &read.bytes[..usize::from(length)];
        read.work.decoded += 1;
        let id = self.rules.push(RuleRecord {
            rule: Rule { instruction, length, flags },
            bytes: RuleBytes::from_slice(bytes),
        }) as u32;
        #[cfg(any(target_arch = "wasm32", test))]
        self.mark_decoded(id);
        if missing < bytes.len() {
            self.append_chain(parent, &bytes[missing..], id);
        } else {
            self.rewalk_and_set_cold(bytes, id);
        }
        Ok(read.resolved(id, length))
    }
    /// A trusted imported hint may be longer than the real decode. Only the
    /// bytes actually consumed become the rule/placement (including when
    /// missing == length); those nodes necessarily existed before this miss.
    #[cold]
    #[inline(never)]
    fn rewalk_and_set_cold(&mut self, bytes: &[u8], rule: u32) {
        let mut id = self.root[usize::from(bytes[0])];
        for &byte in &bytes[1..] {
            id = self.child(self.nodes[(id - 1) as usize], byte);
        }
        self.nodes[(id - 1) as usize].rule = rule;
    }
}

#[cfg(test)]
#[path = "../../test/unit/execution/instruction_rules.rs"]
mod tests;
