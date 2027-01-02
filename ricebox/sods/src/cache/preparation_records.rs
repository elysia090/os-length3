//! Image-private immutable preparation records.
//!
//! The embedding moves these records only between instances of the same owned
//! program and compatible preparation contract. These are not an input language
//! or a persistent cache.
//! A record carries content, never a placement, permission, CPU or memory owner.
//! Every executable installation obtains fresh dependency handles from the
//! receiving owner. An instruction travels as its bytes: the receiver decodes
//! them, so there is no second description of the instruction set to keep.
use crate::{
    jit::region::{Exit, ExitKind, Head, Operation, Plan, Target},
    exec::rules::{self, Rule},
    arch::x86::fetch::MAX_INSTRUCTION,
};

// x86 lengths are 1..=15; the unused high nibble marks the record format.
pub(crate) const PROFILE: &[u8; 8] = b"S20JQ002";
const RULE_SCOPE: u8 = 0x50;
const LENGTH_MASK: u8 = 0x0f;
const _: () = assert!(MAX_INSTRUCTION <= LENGTH_MASK as usize);
pub(crate) const PREPARATION_CONTRACT: u32 = 0x2014_5102;
pub(crate) const MAX_RULES: usize = crate::support::limits::START_LIMIT;
pub(crate) const MAX_PLANS: usize = 1024;

/// Canonical owned instruction prefix. Bytes beyond len are always zero and
/// are neither serialized nor inherited from speculative trie traversal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RuleBytes {
    buf: [u8; MAX_INSTRUCTION],
    len: u8,
}
impl RuleBytes {
    #[inline]
    pub(crate) fn from_slice(bytes: &[u8]) -> Self {
        let mut buf = [0; MAX_INSTRUCTION];
        buf[..bytes.len()].copy_from_slice(bytes);
        Self { buf, len: bytes.len() as u8 }
    }
    #[inline]
    pub(crate) fn as_slice(&self) -> &[u8] {
        &self.buf[..usize::from(self.len)]
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RuleRecord {
    pub bytes: RuleBytes,
    pub rule: Rule,
}
#[derive(Clone, Debug)]
pub(crate) struct PlanRecord {
    pub entry: u64,
    pub operations: Vec<(Operation, RuleRecord)>,
    pub handoffs: usize,
    pub fanout: Vec<(u32, u32)>,
    pub tree: bool,
    /// The module's entries, in its own order.
    pub heads: Vec<Head>,
}
impl PlanRecord {
    pub fn plan(&self) -> Plan {
        Plan {
            entry: self.entry,
            operations: self.operations.iter().map(|(op, _)| *op).collect(),
            dependencies: Vec::with_capacity(self.operations.len()),
            handoffs: self.handoffs, fanout: self.fanout.clone(), tree: self.tree,
        }
    }
}

pub(crate) fn record_bytes(record: &RuleRecord) -> Vec<u8> {
    let mut out = Vec::new();
    record.put(&mut out);
    out
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(length)?;
        let bytes = self.bytes.get(self.at..end)?;
        self.at = end;
        Some(bytes)
    }
    fn finished(&self) -> bool {
        self.at == self.bytes.len()
    }
}
trait Wire: Sized {
    fn put(&self, out: &mut Vec<u8>);
    fn get(input: &mut Reader<'_>) -> Option<Self>;
}
macro_rules! number {
    ($($t:ty),+ $(,)?) => {$ (
        impl Wire for $t {
            fn put(&self, out: &mut Vec<u8>) { out.extend_from_slice(&self.to_le_bytes()); }
            fn get(input: &mut Reader<'_>) -> Option<Self> {
                Some(Self::from_le_bytes(input.take(std::mem::size_of::<Self>())?.try_into().ok()?))
            }
        }
    )+};
}
number!(u8, u16, u32, u64);
impl Wire for bool {
    fn put(&self, out: &mut Vec<u8>) {
        u8::from(*self).put(out);
    }
    fn get(input: &mut Reader<'_>) -> Option<Self> {
        match u8::get(input)? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}
macro_rules! tagged {
    ($t:ty { $( $tag:literal => $variant:ident $( ( $($name:ident : $field:ty),+ ) )? ),+ $(,)? }) => {
        impl Wire for $t {
            fn put(&self, out: &mut Vec<u8>) {
                match self { $( Self::$variant $(($($name),+))? => {
                    ($tag as u8).put(out); $($($name.put(out);)+)?
                }),+ }
            }
            fn get(input: &mut Reader<'_>) -> Option<Self> {
                match u8::get(input)? {
                    $( $tag => Some(Self::$variant $(($(<$field>::get(input)?),+))?) ),+,
                    _ => None
                }
            }
        }
    };
}
tagged!(ExitKind { 0 => Cold, 1 => Handoff, 2 => SideEffect, 3 => ReadGuard, 4 => Budget });
tagged!(Target { 0 => Inside(a:u32), 1 => Outside(a:Exit) });
impl Wire for Exit {
    fn put(&self, out: &mut Vec<u8>) {
        self.pc.put(out);
        self.kind.put(out);
    }
    fn get(input: &mut Reader<'_>) -> Option<Self> {
        Some(Self {
            pc: u64::get(input)?,
            kind: ExitKind::get(input)?,
        })
    }
}
impl Wire for RuleRecord {
    fn put(&self, out: &mut Vec<u8>) {
        (RULE_SCOPE | self.rule.length).put(out);
        out.extend_from_slice(self.bytes.as_slice());
    }
    fn get(input: &mut Reader<'_>) -> Option<Self> {
        let scoped = u8::get(input)?;
        if scoped & !LENGTH_MASK != RULE_SCOPE {
            return None;
        }
        rules::decode_bytes(input.take(usize::from(scoped & LENGTH_MASK))?)
    }
}
#[cfg(test)]
pub(crate) fn rules_bytes(records: &[RuleRecord]) -> Vec<u8> {
    if records.is_empty() {
        return Vec::new();
    }
    let mut out = PROFILE.to_vec();
    0u8.put(&mut out);
    (records.len() as u32).put(&mut out);
    for record in records {
        let at = out.len();
        0u32.put(&mut out);
        record.put(&mut out);
        let length = (out.len() - at - 4) as u32;
        out[at..at + 4].copy_from_slice(&length.to_le_bytes());
    }
    out
}
pub(crate) fn read_record(bytes: &[u8]) -> Option<RuleRecord> {
    let mut input = Reader { bytes, at: 0 };
    let record = RuleRecord::get(&mut input)?;
    input.finished().then_some(record)
}
pub(crate) fn read_rules(bytes: &[u8]) -> Option<Vec<RuleRecord>> {
    let mut input = Reader { bytes, at: 0 };
    if input.take(8)? != PROFILE || u8::get(&mut input)? != 0 {
        return None;
    }
    let count = u32::get(&mut input)? as usize;
    if count > MAX_RULES {
        return None;
    }
    let mut records = Vec::with_capacity(count);
    for _ in 0..count {
        let length = u32::get(&mut input)? as usize;
        let mut record = Reader {
            bytes: input.take(length)?,
            at: 0,
        };
        records.push(RuleRecord::get(&mut record)?);
        if !record.finished() {
            return None;
        }
    }
    input.finished().then_some(records)
}
pub(crate) fn plan_bytes(record: &PlanRecord) -> Vec<u8> {
    let mut out = PROFILE.to_vec();
    1u8.put(&mut out);
    record.entry.put(&mut out);
    (record.operations.len() as u32).put(&mut out);
    (record.handoffs as u32).put(&mut out);
    for (op, rule) in &record.operations {
        op.pc.put(&mut out);
        rule.put(&mut out);
        op.taken.put(&mut out);
        op.fallthrough.put(&mut out);
    }
    (record.fanout.len() as u32).put(&mut out);
    for (from, to) in &record.fanout {
        from.put(&mut out);
        to.put(&mut out);
    }
    record.tree.put(&mut out);
    (record.heads.len() as u32).put(&mut out);
    for head in &record.heads {
        head.ordinal.put(&mut out);
        head.offset.put(&mut out);
        head.open.put(&mut out);
    }
    out
}
pub(crate) fn read_plan(bytes: &[u8]) -> Option<PlanRecord> {
    let mut input = Reader { bytes, at: 0 };
    if input.take(8)? != PROFILE || u8::get(&mut input)? != 1 {
        return None;
    }
    let entry = u64::get(&mut input)?;
    let count = u32::get(&mut input)? as usize;
    if count == 0 {
        return None;
    }
    let handoffs = u32::get(&mut input)? as usize;
    // Every row takes at least a byte, so the input bounds the reservation.
    let mut operations = Vec::with_capacity(count.min(bytes.len()));
    for _ in 0..count {
        let pc = u64::get(&mut input)?;
        let rule = RuleRecord::get(&mut input)?;
        pc.checked_add(rule.rule.length as u64)?;
        let taken = Target::get(&mut input)?;
        let fallthrough = Target::get(&mut input)?;
        if [taken, fallthrough]
            .into_iter()
            .any(|t| matches!(t,Target::Inside(i) if i as usize>=count))
        {
            return None;
        }
        operations.push((
            Operation {
                pc,
                rule: rule.rule,
                taken,
                fallthrough,
            },
            rule,
        ));
    }
    let inside = |i: u32| (i as usize) < count;
    let mut fanout = Vec::new();
    for _ in 0..u32::get(&mut input)? {
        let edge = (u32::get(&mut input)?, u32::get(&mut input)?);
        if !inside(edge.0) || !inside(edge.1) {
            return None;
        }
        fanout.push(edge);
    }
    let tree = bool::get(&mut input)?;
    let mut heads = Vec::new();
    for _ in 0..u32::get(&mut input)? {
        let head = Head { ordinal: u16::get(&mut input)?, offset: u16::get(&mut input)?, open: bool::get(&mut input)? };
        if !inside(head.ordinal.into()) {
            return None;
        }
        heads.push(head);
    }
    if operations
        .iter()
        .any(|(op, _)| !crate::jit::region_instruction(op.rule.instruction))
    {
        if count != 6 {
            return None;
        }
        let six = std::array::from_fn::<_, 6, _>(|i| operations[i].0);
        if crate::jit::byte_copy::ByteCopy::from_operations(&six).is_none() {
            return None;
        }
    }
    (input.finished() && operations[0].0.pc == entry).then_some(PlanRecord {
        entry,
        operations,
        handoffs,
        fanout,
        tree,
        heads,
    })
}

pub(crate) fn read_bundle(bytes: &[u8]) -> Option<(Vec<RuleRecord>, Vec<(u32, PlanRecord)>)> {
    let mut input = Reader { bytes, at: 0 };
    if input.take(8)? != PROFILE || u8::get(&mut input)? != 2 {
        return None;
    }
    let n = u32::get(&mut input)? as usize;
    let rules = read_rules(input.take(n)?)?;
    let count = u32::get(&mut input)? as usize;
    if count > MAX_PLANS {
        return None;
    }
    let mut plans = Vec::with_capacity(count);
    for _ in 0..count {
        let id = u32::get(&mut input)?;
        let n = u32::get(&mut input)? as usize;
        if id == 0 {
            return None;
        }
        plans.push((id, read_plan(input.take(n)?)?));
    }
    input.finished().then_some((rules, plans))
}

#[cfg(test)]
#[path = "../../test/unit/cache/preparation_records.rs"]
mod tests;
