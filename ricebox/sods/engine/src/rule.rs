//! Byte-prefix rule interning. Fetch occurs only when the decoder or a previously
//! known rule requires a byte. Partial failures never become shared authorities.
use crate::{
    cache::ByteSource,
    memory::Memory,
    x86::{self, Instruction},
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rule {
    pub instruction: Instruction,
    pub length: u8,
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
#[derive(Default)]
struct Node {
    present: [u64; 4],
    children: crate::inline::InlineBuf<u32,8>,
    rule: Option<u32>,
}
impl Node {
    fn rank(&self, byte: u8) -> usize {
        let word = byte as usize / 64;
        self.present[..word]
            .iter()
            .map(|w| w.count_ones() as usize)
            .sum::<usize>()
            + (self.present[word] & ((1u64 << (byte % 64)) - 1)).count_ones() as usize
    }
    fn child(&self, byte: u8) -> Option<u32> {
        (self.present[byte as usize / 64] & (1u64 << (byte % 64)) != 0)
            .then(|| self.children[self.rank(byte)])
    }
}
/// One linear instruction read with a 15-byte architectural bound. Memory
/// permission faults retain the exact byte address, including second pages.
pub struct Fetch<'a> {
    memory: &'a Memory,
    tail: &'a [u8],
    next_source: ByteSource,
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
            tail: &[],
            next_source:ByteSource{frame:0,offset:0,mapping:0},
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
    pub fn byte(&mut self) -> Result<u8, DecodeError> {
        if self.cursor == 15 {
            return Err(DecodeError::TooLong);
        }
        if self.cursor == self.length {
            let (b,s)=if let Some((&v,rest))=self.tail.split_first(){
                let src=self.next_source;self.tail=rest;self.next_source.offset+=1;(v,src)
            }else{
                let address=self.pc.checked_add(self.cursor as u64).ok_or(DecodeError::Unsupported)?;
                if let Some((page,src))=self.memory.fetch_slice(address).map_err(DecodeError::Fault)?{
                    let (&v,rest)=page.split_first().expect("nonempty admitted resident page");
                    self.tail=rest;self.next_source=ByteSource{offset:src.offset+1,..src};(v,src)
                }else{self.memory.fetch(address).map_err(DecodeError::Fault)?}
            };
            self.bytes[self.length] = b;
            self.sources[self.length] = s;
            self.length += 1;
            self.work.fetched += 1;
        }
        let value = self.bytes[self.cursor];
        self.cursor += 1;
        Ok(value)
    }
    pub fn immediate(&mut self, count: usize) -> Result<u64, DecodeError> {
        crate::fetch::InstructionBytes::immediate(self, count)
    }
    pub fn consumed(&self) -> u8 {
        self.cursor as u8
    }
}
pub struct Resolved {
    pub id: u32,
    pub sources: [ByteSource; 15],
    pub length: u8,
}
pub struct RuleStore {
    nodes: crate::inline::InlineBuf<Node,64>,
    rules: crate::inline::InlineBuf<crate::learning::RuleRecord,16>,
}
impl Default for RuleStore {
    fn default() -> Self {
        Self {
            nodes: { let mut n=crate::inline::InlineBuf::default();n.push(Node::default());n },
            rules: Default::default(),
        }
    }
}
impl RuleStore {
    pub fn rule(&self, id: u32) -> Rule {
        self.rules[id as usize].rule
    }
    pub(crate) fn record(&self, id: u32) -> &crate::learning::RuleRecord {
        &self.rules[id as usize]
    }
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn learn(&mut self, record: crate::learning::RuleRecord) -> bool {
        self.learn_id(record).is_some()
    }
    pub(crate) fn learn_id(&mut self, record: crate::learning::RuleRecord) -> Option<u32> {
        let mut node = 0;
        for &byte in &record.bytes {
            if self.nodes[node as usize].rule.is_some() {
                return None;
            }
            node = if let Some(child) = self.nodes[node as usize].child(byte) {
                child
            } else {
                if self.rules.len() >= crate::learning::MAX_RULES {
                    return None;
                }
                let child = self.nodes.len() as u32;
                self.nodes.push(Node::default());
                let n = &mut self.nodes[node as usize];
                let rank = n.rank(byte);
                n.children.insert(rank, child);
                n.present[byte as usize / 64] |= 1u64 << (byte % 64);
                child
            };
        }
        if let Some(id) = self.nodes[node as usize].rule {
            return (self.rules[id as usize] == record).then_some(id);
        }
        if !self.nodes[node as usize].children.is_empty()
            || self.rules.len() >= crate::learning::MAX_RULES
        {
            return None;
        }
        let id = self.rules.len() as u32;
        self.nodes[node as usize].rule = Some(id);
        self.rules.push(record);
        Some(id)
    }
    pub fn resolve(
        &mut self,
        memory: &Memory,
        pc: u64,
        work: &mut Work,
    ) -> Result<Resolved, DecodeError> {
        let mut read = Fetch::new(memory, pc, work);
        let mut node = 0u32;
        loop {
            if let Some(id) = self.nodes[node as usize].rule {
                read.work.rule_hits += 1;
                return Ok(Resolved {
                    id,
                    sources: read.sources,
                    length: read.length as u8,
                });
            }
            let byte = read.byte()?;
            if let Some(child) = self.nodes[node as usize].child(byte) {
                node = child;
                continue;
            }
            break;
        }
        let missing = read.cursor - 1;
        // Replay only the buffered prefix, not the physical reads. The
        // decoder extends it only for bytes the instruction consumes.
        read.cursor = 0;
        let instruction = x86::decode(&mut read)?;
        let length = read.consumed();
        read.work.decoded += 1;
        let rule = Rule {
            instruction,
            length,
        };
        let id = self.rules.len() as u32;
        let record = crate::learning::RuleRecord {
            rule,
            bytes: read.bytes[..length as usize].to_vec(),
        };
        self.rules.push(record);
        let bytes = &read.bytes[..length as usize];
        if let Some(suffix) = bytes.get(missing..) {
            // The first edge was absent and the following nodes are fresh.
            // In particular a prefix shared with a different immediate is
            // not looked up again after decoding the remaining bytes.
            for &byte in suffix {
                let child = self.nodes.len() as u32;
                self.nodes.push(Node::default());
                let n = &mut self.nodes[node as usize];
                let rank = n.rank(byte);
                n.children.insert(rank, child);
                n.present[byte as usize / 64] |= 1u64 << (byte % 64);
                node = child;
            }
        } else {
            // Retain the prior behavior if an existing longer recorded
            // prefix went past this decoder's actual stop.
            node = self.rewalk_decoded_bytes(bytes);
        }
        self.nodes[node as usize].rule = Some(id);
        Ok(Resolved {
            id,
            sources: read.sources,
            length,
        })
    }

    #[cold]
    #[inline(never)]
    fn rewalk_decoded_bytes(&mut self, bytes: &[u8]) -> u32 {
        let mut node = 0;
        for &byte in bytes {
            node = if let Some(child) = self.nodes[node as usize].child(byte) {
                child
            } else {
                let child = self.nodes.len() as u32;
                self.nodes.push(Node::default());
                let n = &mut self.nodes[node as usize];
                let rank = n.rank(byte);
                n.children.insert(rank, child);
                n.present[byte as usize / 64] |= 1u64 << (byte % 64);
                child
            };
        }
        node
    }
}
