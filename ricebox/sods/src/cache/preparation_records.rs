//! Image-private immutable preparation records.
//!
//! The embedding moves these records only between instances of the same owned
//! program and compatible preparation contract. These are not an input language
//! or a persistent cache.
//! A record carries content, never a placement, permission, CPU or memory owner.
//! Every executable installation obtains fresh dependency handles from the
//! receiving owner. Serialization does not run the decoder or the emitter.
use crate::{
    jit::region::{Exit, ExitKind, Operation, Plan, Target},
    exec::rules::Rule,
    arch::x86::decode::*,
};

// Decoder semantics scope both whole preparations and individual directory records.
// x86 lengths are 1..=15; the unused high nibble gives each record its scope.
pub(crate) const PROFILE: &[u8; 8] = b"S20JQ002";
const RULE_SCOPE: u8 = 0x40;
pub(crate) const PREPARATION_CONTRACT: u32 = 0x2014_5102;
pub(crate) const MAX_RULES: usize = crate::support::limits::START_LIMIT;
pub(crate) const MAX_PLANS: usize = 1024;

/// Canonical owned instruction prefix. Bytes beyond len are always zero and
/// are neither serialized nor inherited from speculative trie traversal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RuleBytes {
    buf: [u8; 15],
    len: u8,
}
impl RuleBytes {
    #[inline]
    pub(crate) fn from_slice(bytes: &[u8]) -> Self {
        let mut buf = [0; 15];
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
}
impl PlanRecord {
    pub fn plan(&self) -> Plan {
        Plan {
            entry: self.entry,
            operations: self.operations.iter().map(|(op, _)| *op).collect(),
            dependencies: Vec::with_capacity(self.operations.len()),
            handoffs: self.handoffs, fanout: Vec::new(), tree: false,
        }
    }
}

pub(crate) fn record_bytes(record: &RuleRecord) -> Vec<u8> {
    let mut out = Vec::new();
    record.try_put(&mut out);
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
    ($($(#[$put:meta])* $t:ty),+ $(,)?) => {$ (
        impl Wire for $t {
            $(#[$put])*
            fn put(&self, out: &mut Vec<u8>) { out.extend_from_slice(&self.to_le_bytes()); }
            fn get(input: &mut Reader<'_>) -> Option<Self> {
                Some(Self::from_le_bytes(input.take(std::mem::size_of::<Self>())?.try_into().ok()?))
            }
        }
    )+};
}
// Keep the capacity check for one byte shared across instruction tags and
// one-byte fields. The wider numeric wire operations keep their default codegen.
number!(#[inline(never)] u8, u16, u32, u64, i32, i64);
impl Wire for bool {
    fn put(&self, out: &mut Vec<u8>) {
        (*self as u8).put(out);
    }
    fn get(input: &mut Reader<'_>) -> Option<Self> {
        match u8::get(input)? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}
impl Wire for Option<u8> {
    fn put(&self, out: &mut Vec<u8>) {
        self.is_some().put(out);
        if let Some(value) = self {
            value.put(out);
        }
    }
    fn get(input: &mut Reader<'_>) -> Option<Self> {
        Some(if bool::get(input)? {
            Some(u8::get(input)?)
        } else {
            None
        })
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
tagged!(Width { 0 => Byte, 1 => Word, 2 => Dword, 3 => Qword });
tagged!(Alu { 0 => Add, 1 => Or, 2 => Adc, 3 => Sbb, 4 => And, 5 => Sub,
    6 => Xor, 7 => Compare, 8 => Test, 9 => Inc, 10 => Dec, 11 => Neg, 12 => Not });
tagged!(BitOp { 0 => Test, 1 => Set, 2 => Reset, 3 => Complement });
tagged!(Shift { 0 => Left, 1 => Right, 2 => Arithmetic, 3 => RotateLeft, 4 => RotateRight });
tagged!(Segment { 0 => Flat, 1 => Fs, 2 => Gs });
tagged!(StringOp { 0 => Move, 1 => Store, 2 => Load, 3 => Compare, 4 => Scan });
tagged!(VectorOp { 0 => Xor, 1 => And, 2 => AndNot, 3 => Or, 4 => UnpackLow(a:u8),
    5 => UnpackHigh(a:u8), 6 => Equal(a:u8), 7 => Greater(a:u8), 8 => Sub(a:u8), 9 => Add(a:u8),
    10 => MinU8, 11 => MaxU8, 12 => PackUnsignedBytes, 13 => PackSignedBytes, 14 => PackSignedWords, 15 => MulUnsignedDwords });
tagged!(Operand { 0 => Register(a:Register), 1 => Memory(a:Address), 2 => Immediate(a:u64) });
tagged!(ExitKind { 0 => Cold, 1 => Handoff, 2 => SideEffect, 3 => ReadGuard, 4 => Budget });
tagged!(Target { 0 => Inside(a:u32), 1 => Outside(a:Exit) });
impl Wire for Register {
    fn put(&self, out: &mut Vec<u8>) {
        self.index.put(out);
        self.high.put(out);
    }
    fn get(input: &mut Reader<'_>) -> Option<Self> {
        let value = Self {
            index: u8::get(input)?,
            high: bool::get(input)?,
        };
        (value.index < 16 && (!value.high || value.index < 4)).then_some(value)
    }
}
impl Wire for Address {
    fn put(&self, out: &mut Vec<u8>) {
        self.base.put(out);
        self.index.put(out);
        self.scale.put(out);
        self.displacement.put(out);
        self.rip.put(out);
        self.segment.put(out);
        self.narrow.put(out);
    }
    fn get(input: &mut Reader<'_>) -> Option<Self> {
        let value = Self {
            base: Option::<u8>::get(input)?,
            index: Option::<u8>::get(input)?,
            scale: u8::get(input)?,
            displacement: i32::get(input)?,
            rip: bool::get(input)?,
            segment: Segment::get(input)?,
            narrow: bool::get(input)?,
        };
        (value.base.is_none_or(|x| x < 16) && value.index.is_none_or(|x| x < 16) && value.scale < 4)
            .then_some(value)
    }
}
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
// Explicit tags are a private, engine-versioned transport, not Rust layout or
// numeric enum casts. The structural string variant is encoded separately.
impl Wire for Instruction {
    fn put(&self, out: &mut Vec<u8>) {
        macro_rules! fields { ($tag:expr $(,$f:expr)* ) => {{ ($tag as u8).put(out); $($f.put(out);)* }} }
        match self {
            Self::SignedIntToDouble(w, r, o) => fields!(65, w, r, o),
            Self::StoreMxcsr(a) => fields!(67, a),
            Self::CompareDoubles(o, r, s) => fields!(70, o, r, s),
            Self::MaxDouble(r, s) => fields!(73, r, s),
            Self::ShuffleMemory(l, d, a, c) => fields!(77, l, d, a, c),
            Self::InsertWord(d, o, c) => fields!(78, d, o, c),
            Self::MinDouble(r, s) => fields!(75, r, s),
            Self::ScalarFloat(op, w, r, s) => fields!(76, op, w, r, s),
            Self::TruncateDouble(w, d, s) => fields!(74, w, d, s),
            Self::NormalScalarMath(m, r, s) => fields!(68, m, r, s),
            Self::Nop => fields!(0),
            Self::BitScan(a, b, c, d) => fields!(1, a, b, c, d),
            Self::BitTest(a, b, c, d) => fields!(2, a, b, c, d),
            Self::VectorLoad(a, b, c) => fields!(3, a, b, c),
            Self::VectorShuffle(a, b, c, d) => fields!(4, a, b, c, d),
            Self::VectorSelect(a, b, c, d) => fields!(5, a, b, c, d),
            Self::VectorShift(a, b, c, d) => fields!(6, a, b, c, d),
            Self::VectorStore(a, b, c) => fields!(7, a, b, c),
            Self::VectorScalar(a, b, c, d) => fields!(8, a, b, c, d),
            Self::VectorLow(a, b, c) => fields!(9, a, b, c),
            Self::VectorHalf(a, b, c, d) => fields!(10, a, b, c, d),
            Self::VectorBinary(a, b, c) => fields!(11, a, b, c),
            Self::VectorMask(a, b) => fields!(12, a, b),
            Self::Mov(a, b, c) => fields!(13, a, b, c),
            Self::Exchange(a, b, c) => fields!(14, a, b, c),
            Self::CompareExchange(a, b, c) => fields!(15, a, b, c),
            Self::ExchangeAdd(a, b, c) => fields!(16, a, b, c),
            Self::Extend(a, b, c, d, e) => fields!(17, a, b, c, d, e),
            Self::ExtendHigh(a) => fields!(18, a),
            Self::Conditional(a, b, c, d) => fields!(19, a, b, c, d),
            Self::Set(a, b) => fields!(20, a, b),
            Self::Multiply(a, b, c, d) => fields!(21, a, b, c, d),
            Self::WideMultiply(a, b, c) => fields!(22, a, b, c),
            Self::Divide(a, b, c) => fields!(23, a, b, c),
            Self::Shift(a, b, c, d) => fields!(24, a, b, c, d),
            Self::DoubleShift(a, b, c, d, e) => fields!(25, a, b, c, d, e),
            Self::Lea(a, b, c) => fields!(26, a, b, c),
            Self::Alu(a, b, c, d) => fields!(27, a, b, c, d),
            Self::Jump(a) => fields!(28, a),
            Self::Branch(a, b) => fields!(29, a, b),
            Self::Call(a) => fields!(30, a),
            Self::Indirect(a, b) => fields!(31, a, b),
            Self::Return(a) => fields!(32, a),
            Self::Push(a, b) => fields!(33, a, b),
            Self::Pop(a, b) => fields!(34, a, b),
            Self::Syscall => fields!(35),
            Self::Carry(a) => fields!(36, a),
            Self::Direction(a) => fields!(37, a),
            Self::String {
                op,
                width,
                repeat,
                narrow,
                segment,
            } => fields!(38, op, width, repeat, narrow, segment),
            Self::Leave(a) => fields!(39, a),
            Self::PushFlags(a) => fields!(40, a),
            Self::System(_) | Self::Mmx(_) | Self::X87(_) | Self::CountBranch(..) | Self::Sse(_) | Self::ByteSwap(..) | Self::ComplementCarry | Self::RotateCarry(..) | Self::PopCount(..) => unreachable!("owner-local instruction has no wire tag"),
        }
    }
    fn get(input: &mut Reader<'_>) -> Option<Self> {
        macro_rules! get {
            ($t:ty) => {
                <$t>::get(input)?
            };
        }
        let instruction = match get!(u8) {
            65 => Self::SignedIntToDouble(get!(Width), get!(u8), get!(Operand)),
            67 => Self::StoreMxcsr(get!(Address)),
            70 => Self::CompareDoubles(get!(bool), get!(u8), get!(Operand)),
            73 => Self::MaxDouble(get!(u8), get!(Operand)),
            77 => Self::ShuffleMemory(get!(u8), get!(u8), get!(Address), get!(u8)),
            78 => Self::InsertWord(get!(u8), get!(Operand), get!(u8)),
            75 => Self::MinDouble(get!(u8), get!(Operand)),
            76 => Self::ScalarFloat(get!(u8), get!(Width), get!(u8), get!(Operand)),
            74 => Self::TruncateDouble(get!(Width), get!(Register), get!(Operand)),
            68 => Self::NormalScalarMath(get!(u8), get!(u8), get!(Operand)),
            0 => Self::Nop,
            1 => Self::BitScan(get!(bool), get!(Width), get!(Register), get!(Operand)),
            2 => Self::BitTest(get!(BitOp), get!(Width), get!(Operand), get!(Operand)),
            3 => Self::VectorLoad(get!(u8), get!(Operand), get!(bool)),
            4 => Self::VectorShuffle(get!(u8), get!(u8), get!(u8), get!(u8)),
            5 => Self::VectorSelect(get!(bool), get!(u8), get!(u8), get!(u8)),
            6 => Self::VectorShift(get!(Shift), get!(u8), get!(u8), get!(u8)),
            7 => Self::VectorStore(get!(Operand), get!(u8), get!(bool)),
            8 => Self::VectorScalar(get!(bool), get!(Width), get!(u8), get!(Operand)),
            9 => Self::VectorLow(get!(bool), get!(u8), get!(Operand)),
            10 => Self::VectorHalf(get!(bool), get!(bool), get!(u8), get!(Operand)),
            11 => Self::VectorBinary(get!(VectorOp), get!(u8), get!(Operand)),
            12 => Self::VectorMask(get!(Register), get!(u8)),
            13 => Self::Mov(get!(Width), get!(Operand), get!(Operand)),
            14 => Self::Exchange(get!(Width), get!(Operand), get!(Operand)),
            15 => Self::CompareExchange(get!(Width), get!(Operand), get!(Register)),
            16 => Self::ExchangeAdd(get!(Width), get!(Operand), get!(Register)),
            17 => Self::Extend(
                get!(Width),
                get!(Width),
                get!(bool),
                get!(Register),
                get!(Operand),
            ),
            18 => Self::ExtendHigh(get!(Width)),
            19 => Self::Conditional(get!(u8), get!(Width), get!(Register), get!(Operand)),
            20 => Self::Set(get!(u8), get!(Operand)),
            21 => Self::Multiply(get!(Width), get!(Register), get!(Operand), get!(Operand)),
            22 => Self::WideMultiply(get!(bool), get!(Width), get!(Operand)),
            23 => Self::Divide(get!(bool), get!(Width), get!(Operand)),
            24 => Self::Shift(get!(Shift), get!(Width), get!(Operand), get!(Operand)),
            25 => Self::DoubleShift(
                get!(bool),
                get!(Width),
                get!(Operand),
                get!(Register),
                get!(Operand),
            ),
            26 => Self::Lea(get!(Width), get!(Register), get!(Address)),
            27 => Self::Alu(get!(Alu), get!(Width), get!(Operand), get!(Operand)),
            28 => Self::Jump(get!(i64)),
            29 => Self::Branch(get!(u8), get!(i64)),
            30 => Self::Call(get!(i64)),
            31 => Self::Indirect(get!(bool), get!(Operand)),
            32 => Self::Return(get!(u16)),
            33 => Self::Push(get!(Width), get!(Operand)),
            34 => Self::Pop(get!(Width), get!(Operand)),
            35 => Self::Syscall,
            36 => Self::Carry(get!(bool)),
            37 => Self::Direction(get!(bool)),
            38 => Self::String {
                op: get!(StringOp),
                width: get!(Width),
                repeat: get!(u8),
                narrow: get!(bool),
                segment: get!(Segment),
            },
            39 => Self::Leave(get!(Width)),
            40 => Self::PushFlags(get!(Width)),
            _ => return None,
        };
        // These indices are used by execution as array indices. The original
        // rule is generated internally; the transport still checks its shape.
        let valid = match instruction {
            Self::SignedIntToDouble(w, r, o) => {
                r < 16
                    && matches!(w, Width::Dword | Width::Qword)
                    && !matches!(o, Operand::Immediate(_))
            }
            Self::CompareDoubles(_, r, o) => r < 16 && !matches!(o, Operand::Immediate(_)),
            Self::ShuffleMemory(l, d, ..) => l <= 2 && d < 16,
            Self::InsertWord(d, o, c) => d < 16 && !matches!(o, Operand::Immediate(_)) && c < 8,
            Self::ScalarFloat(op, w, r, o) => r < 16 && !matches!(o, Operand::Immediate(_))
                && match op {
                    0x2a | 0x2c | 0x5a | 0x10 | 0x11 => matches!(w, Width::Dword | Width::Qword),
                    0x2e | 0x2f | 0x58 | 0x59 | 0x5c..=0x5f => w == Width::Dword,
                    _ => false,
                },
            Self::MaxDouble(r, o) | Self::MinDouble(r, o) => r < 16 && !matches!(o, Operand::Immediate(_)),
            Self::TruncateDouble(w, d, o) => {
                matches!(w, Width::Dword | Width::Qword)
                    && !d.high
                    && !matches!(o, Operand::Immediate(_))
            }
            Self::NormalScalarMath(op, r, o) => {
                op < 4 && r < 16 && !matches!(o, Operand::Immediate(_))
            }
            Self::VectorLoad(r, _, _)
            | Self::VectorScalar(_, _, r, _)
            | Self::VectorLow(_, r, _)
            | Self::VectorHalf(_, _, r, _)
            | Self::VectorStore(_, r, _)
            | Self::VectorMask(_, r) => r < 16,
            Self::VectorShuffle(lane, a, b, _) => lane <= 2 && a < 16 && b < 16,
            Self::VectorSelect(_, a, b, _) => a < 16 && b < 16,
            Self::VectorShift(_, width, r, _) => r < 16 && matches!(width, 2 | 4 | 8 | 16),
            Self::VectorBinary(op, r, _) => {
                r < 16
                    && match op {
                        VectorOp::UnpackLow(n)
                        | VectorOp::UnpackHigh(n)
                        | VectorOp::Equal(n)
                        | VectorOp::Greater(n)
                        | VectorOp::Sub(n)
                        | VectorOp::Add(n) => matches!(n, 1 | 2 | 4 | 8),
                        _ => true,
                    }
            }
            Self::Conditional(c, _, _, _) | Self::Set(c, _) | Self::Branch(c, _) => c < 16,
            Self::String { repeat, .. } => matches!(repeat, 0 | 0xf2 | 0xf3),
            _ => true,
        };
        valid.then_some(instruction)
    }
}
impl RuleRecord {
    /// Owner-local scalar extensions are not part of the shared vocabulary.
    /// Keep the original profile closed even for a reader without negotiation.
    pub(crate) fn shareable(&self) -> bool {
        !matches!(self.rule.instruction, Instruction::System(_) | Instruction::Mmx(_) | Instruction::X87(_) | Instruction::CountBranch(..) | Instruction::Sse(_) | Instruction::ByteSwap(..) | Instruction::ComplementCarry | Instruction::RotateCarry(..) | Instruction::PopCount(..))
    }
    fn try_put(&self, out: &mut Vec<u8>) -> bool {
        if !self.shareable() {
            return false;
        }
        (RULE_SCOPE | self.rule.length).put(out);
        out.extend_from_slice(self.bytes.as_slice());
        self.rule.instruction.put(out);
        true
    }
    fn get(input: &mut Reader<'_>) -> Option<Self> {
        let scoped = u8::get(input)?;
        let length = scoped & 15;
        if scoped & 0xf0 != RULE_SCOPE || length == 0 {
            return None;
        }
        let bytes = RuleBytes::from_slice(input.take(length as usize)?);
        Some(Self {
            bytes,
            rule: Rule::new(Instruction::get(input)?, length),
        })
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
        if !record.try_put(&mut out) {
            return Vec::new();
        }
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
        if !rule.try_put(&mut out) {
            return Vec::new();
        }
        op.taken.put(&mut out);
        op.fallthrough.put(&mut out);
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
    if count == 0 || count > crate::jit::region::REGION_LIMIT {
        return None;
    }
    let handoffs = u32::get(&mut input)? as usize;
    if handoffs > count * 2 {
        return None;
    }
    let mut operations = Vec::with_capacity(count);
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
