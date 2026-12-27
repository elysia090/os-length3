//! Scalar instruction vocabulary and instruction-body decoding shared across x86 modes. No guest-address or process data is
//! embedded in a decoded rule; relative branches are resolved at execution.
use crate::arch::x86::fetch::{DecodeError, InstructionBytes};
use crate::arch::x86::{sse::{Prefix, Sse}, x87::X87};
use crate::exec::rules::Fetch;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    // The discriminant is log2(bytes).
    Byte = 0,
    Word = 1,
    Dword = 2,
    Qword = 3,
}
impl Width {
    pub fn bits(self) -> u32 {
        8 << (self as u32)
    }
    pub fn mask(self) -> u64 {
        u64::MAX >> (64 - self.bits())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Register {
    pub index: u8,
    pub high: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Segment {
    Flat,
    Fs,
    Gs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Address {
    pub base: Option<u8>,
    pub index: Option<u8>,
    pub scale: u8,
    pub displacement: i32,
    pub rip: bool,
    pub segment: Segment,
    pub narrow: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operand<A = Address> {
    Register(Register),
    Memory(A),
    Immediate(u64),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alu {
    Add,
    Or,
    Adc,
    Sbb,
    And,
    Sub,
    Xor,
    Compare,
    Test,
    Inc,
    Dec,
    Neg,
    Not,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BitOp {
    Test,
    Set,
    Reset,
    Complement,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shift {
    Left,
    Right,
    Arithmetic,
    RotateLeft,
    RotateRight,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StringOp {
    Move,
    Store,
    Load,
    Compare,
    Scan,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VectorOp {
    Xor,
    And,
    AndNot,
    Or,
    UnpackLow(u8),
    UnpackHigh(u8),
    Equal(u8),
    Greater(u8),
    Sub(u8),
    Add(u8),
    MinU8,
    MaxU8,
    PackUnsignedBytes,
    MulUnsignedDwords,
    PackSignedBytes,
    PackSignedWords,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mmx {
    Empty,
    Move(bool, u8, Operand),
    Scalar(bool, Width, u8, Operand),
    Shift(Shift, u8, u8, u8),
    Binary(VectorOp, u8, Operand),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    User,
    Protected,
    Long,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    FxState(bool, Address),
    LoadMxcsr(Address),
    FlushLine(Address),
    Task(bool, Operand),
    VerifySegment(bool, Operand),
    Interrupt(bool),
    PopFlags(Width),
    LoadTable(bool, Address),
    StoreTable(bool, Address),
    Segment(u8, Operand),
    ReadSegment(u8, Width, Operand),
    Breakpoint,
    Ud2,
    Sysret,
    InterruptReturn,
    FarReturn(Width),
    CpuId,
    Control(bool, u8, u8),
    Debug(bool, u8, u8),
    Msr(bool),
    Tsc,
    Port(bool, Width, Option<u8>),
    Halt,
    SwapGs,
    Invalidate(Address),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Instruction {
    System(System),
    ByteSwap(Width, Register),
    Nop,
    SignedIntToDouble(Width, u8, Operand),
    StoreMxcsr(Address),
    CompareDoubles(bool, u8, Operand),
    MaxDouble(u8, Operand),
    MinDouble(u8, Operand),
    ScalarFloat(u8, Width, u8, Operand),
    TruncateDouble(Width, Register, Operand),
    NormalScalarMath(u8, u8, Operand),
    BitScan(bool, Width, Register, Operand),
    PopCount(Width, Register, Operand),
    BitTest(BitOp, Width, Operand, Operand),
    Mmx(Mmx),
    X87(X87),
    Sse(Sse),
    VectorLoad(u8, Operand, bool),
    VectorShuffle(u8, u8, u8, u8),
    ShuffleMemory(u8, u8, Address, u8),
    InsertWord(u8, Operand, u8),
    VectorSelect(bool, u8, u8, u8),
    VectorShift(Shift, u8, u8, u8),
    VectorStore(Operand, u8, bool),
    VectorScalar(bool, Width, u8, Operand),
    VectorLow(bool, u8, Operand),
    VectorHalf(bool, bool, u8, Operand),
    VectorBinary(VectorOp, u8, Operand),
    VectorMask(Register, u8),
    Mov(Width, Operand, Operand),
    Exchange(Width, Operand, Operand),
    CompareExchange(Width, Operand, Register),
    ExchangeAdd(Width, Operand, Register),
    Extend(Width, Width, bool, Register, Operand),
    ExtendHigh(Width),
    Conditional(u8, Width, Register, Operand),
    Set(u8, Operand),
    Multiply(Width, Register, Operand, Operand),
    WideMultiply(bool, Width, Operand),
    Divide(bool, Width, Operand),
    Shift(Shift, Width, Operand, Operand),
    DoubleShift(bool, Width, Operand, Register, Operand),
    /// RCL, or RCR when set: CF is one more bit of the rotated value.
    RotateCarry(bool, Width, Operand, Operand),
    Lea(Width, Register, Address),
    Alu(Alu, Width, Operand, Operand),
    Jump(i64),
    Branch(u8, i64),
    /// LOOPNE, LOOPE, LOOP and JRCXZ, or JECXZ when narrow.
    CountBranch(u8, bool, i64),
    Call(i64),
    Indirect(bool, Operand),
    Return(u16),
    Push(Width, Operand),
    Pop(Width, Operand),
    Syscall,
    Carry(bool),
    Direction(bool),
    String { op: StringOp, width: Width, repeat: u8, narrow: bool, segment: Segment },
    Leave(Width),
    PushFlags(Width),
    ComplementCarry,
}
fn register(bits: u8, rex: u8, byte: bool) -> Register {
    Register {
        index: if byte && rex == 0 && bits >= 4 { bits - 4 } else { bits },
        high: byte && rex == 0 && bits >= 4,
    }
}
impl InstructionBytes for Fetch<'_> {
    fn protected(&self) -> bool {
        self.mode == Mode::Protected
    }
    fn byte(&mut self) -> Result<u8, DecodeError> {
        Fetch::byte(self)
    }
}

#[inline(never)]
fn operand(
    f: &mut impl InstructionBytes,
    modrm: u8,
    rex: u8,
    byte: bool,
    segment: Segment,
    narrow: bool,
) -> Result<Operand, DecodeError> {
    let mode = modrm >> 6;
    let rm = modrm & 7;
    if mode == 3 {
        return Ok(Operand::Register(register(rm + ((rex & 1) << 3), rex, byte)));
    }
    let mut a = Address {
        base: Some(rm + ((rex & 1) << 3)),
        index: None,
        scale: 0,
        displacement: 0,
        rip: false,
        segment,
        narrow,
    };
    if rm == 4 {
        let sib = f.byte()?;
        a.scale = sib >> 6;
        let index = (sib >> 3) & 7;
        if index != 4 || rex & 2 != 0 {
            a.index = Some(index + ((rex & 2) << 2));
        }
        a.base = Some((sib & 7) + ((rex & 1) << 3));
        if mode == 0 && sib & 7 == 5 {
            a.base = None;
            a.displacement = f.immediate(4)? as u32 as i32;
        }
    } else if mode == 0 && rm == 5 {
        a.base = None;
        a.rip = !f.protected();
        a.displacement = f.immediate(4)? as u32 as i32;
    }
    if mode == 1 {
        a.displacement = f.byte()? as i8 as i32;
    } else if mode == 2 {
        a.displacement = f.immediate(4)? as u32 as i32;
    }
    Ok(Operand::Memory(a))
}
pub const RULE_SEQ: u8 = 1 << 0;
pub const RULE_CTRL: u8 = 1 << 1;
pub const RULE_REP_MOVS: u8 = 1 << 2;
pub const RULE_STRING: u8 = 1 << 3;
pub const RULE_SYSCALL: u8 = 1 << 4;
impl Instruction {
    pub(crate) fn rule_flags(self) -> u8 {
        match self {
            Self::Jump(_) | Self::Branch(_, _) | Self::CountBranch(..) | Self::Call(_) | Self::Indirect(_, _) | Self::Return(_) => {
                RULE_CTRL
            }
            Self::Syscall => RULE_SYSCALL,
            Self::String { op: StringOp::Move, repeat: 0xf3, .. } => RULE_REP_MOVS | RULE_STRING,
            Self::String { .. } => RULE_STRING,
            _ => RULE_SEQ,
        }
    }
}

/// A present REX 40 differs from no REX for byte registers. The last
/// prefix from each legacy group wins and cancels any earlier REX.
#[derive(Clone, Copy)]
struct Prefixes {
    mode: Mode,
    rex: u8,
    repeat: u8,
    segment: Segment,
    narrow: bool,
    lock: bool,
    word: bool,
}

impl Prefixes {
    fn new(mode: Mode, rex: u8) -> Self {
        Self {
            mode,
            rex,
            repeat: 0,
            segment: Segment::Flat,
            narrow: mode == Mode::Protected,
            lock: false,
            word: false,
        }
    }

    fn legacy(self) -> bool {
        self.mode == Mode::Protected
    }
    fn machine(self) -> bool {
        self.mode != Mode::User
    }
    fn stack(self, word: bool) -> Width {
        if word {
            Width::Word
        } else if self.legacy() {
            Width::Dword
        } else {
            Width::Qword
        }
    }
}
#[inline(never)]
pub(crate) fn decode_fast(f: &mut Fetch<'_>) -> Result<(Instruction, u8), DecodeError> {
    let mut opcode = f.byte()?;
    // The short recognizers below assume long-mode addressing and stack width.
    if f.protected() {
        return decode_prefixed_cold(f, opcode, Prefixes::new(f.mode, 0));
    }
    let mut rex = 0;
    if opcode & 0xf0 == 0x40 {
        rex = opcode;
        opcode = f.byte()?;
    }
    let width = if rex & 8 == 0 { Width::Dword } else { Width::Qword };
    match opcode {
        0xb8..=0xbf if rex & 8 == 0 => {
            let dst = Register { index: (opcode & 7) + ((rex & 1) << 3), high: false };
            Ok((
                Instruction::Mov(Width::Dword, Operand::Register(dst), Operand::Immediate(u64::from(f.u32_le()?))),
                RULE_SEQ,
            ))
        }
        0x8d => {
            let modrm = f.byte()?;
            let addr = if modrm & 0xc7 == 5 {
                Address {
                    base: None,
                    index: None,
                    scale: 0,
                    displacement: f.u32_le()? as i32,
                    rip: true,
                    segment: Segment::Flat,
                    narrow: false,
                }
            } else {
                lea_address(f, modrm, rex, Segment::Flat, false)?
            };
            let dst = Register { index: ((modrm >> 3) & 7) + ((rex & 4) << 1), high: false };
            Ok((Instruction::Lea(width, dst, addr), RULE_SEQ))
        }
        0x0f => {
            let second = f.byte()?;
            if second == 5 {
                Ok((Instruction::Syscall, RULE_SYSCALL))
            } else {
                decode_extended_cold(f, second, rex, width)
            }
        }
        // Includes a second REX and a legacy prefix after REX. Never fetch
        // another byte until the original prefix/opcode actually requires it.
        _ => decode_prefixed_cold(f, opcode, Prefixes::new(f.mode, rex)),
    }
}
#[cold]
#[inline(never)]
fn decode_extended_cold(
    f: &mut Fetch<'_>,
    second: u8,
    rex: u8,
    width: Width,
) -> Result<(Instruction, u8), DecodeError> {
    let instruction = decode_extended(f, second, Prefixes::new(f.mode, rex), width)?;
    Ok((instruction, instruction.rule_flags()))
}
#[cold]
#[inline(never)]
fn decode_prefixed_cold(
    f: &mut Fetch<'_>,
    mut opcode: u8,
    mut p: Prefixes,
) -> Result<(Instruction, u8), DecodeError> {
    loop {
        match opcode {
            0x66 => p.word = true,
            0x67 if p.legacy() => return Err(DecodeError::Unsupported),
            0x67 => p.narrow = true,
            0x64 => p.segment = Segment::Fs,
            0x65 => p.segment = Segment::Gs,
            0x2e | 0x3e | 0x26 | 0x36 => p.segment = Segment::Flat,
            0xf0 => p.lock = true,
            0xf2 | 0xf3 => p.repeat = opcode,
            0x40..=0x4f if !p.legacy() => {
                p.rex = opcode;
                opcode = f.byte()?;
                continue;
            }
            _ => {
                let instruction = decode_body(f, opcode, p)?;
                return Ok((instruction, instruction.rule_flags()));
            }
        }
        p.rex = 0;
        opcode = f.byte()?;
    }
}
// The short primary decoder uses one real immediate reader, rather than
// compiling a width-specific expansion at every hot opcode site. Fetch still
// observes each byte in program order and reports the original fault.
#[inline(never)]
fn primary_immediate(f: &mut impl InstructionBytes, count: usize) -> Result<u64, DecodeError> {
    f.immediate(count)
}

#[inline(never)]
fn decode_body(f: &mut impl InstructionBytes, opcode: u8, p: Prefixes) -> Result<Instruction, DecodeError> {
    let Prefixes { rex, word, segment, narrow, lock, .. } = p;
    let width = if rex & 8 != 0 {
        Width::Qword
    } else if word {
        Width::Word
    } else {
        Width::Dword
    };
    let reg = |r, byte| Operand::Register(register(r, rex, byte));
    let instruction = match opcode {
        0xb0..=0xbf => {
            let byte = opcode < 0xb8;
            let w = if byte { Width::Byte } else { width };
            let v = primary_immediate(f, (w.bits() / 8) as usize)?;
            Instruction::Mov(w, reg((opcode & 7) + ((rex & 1) << 3), byte), Operand::Immediate(v))
        }
        0xe9 => Instruction::Jump(primary_immediate(f, 4)? as u32 as i32 as i64),
        0xeb => Instruction::Jump(f.byte()? as i8 as i64),
        0xe0..=0xe3 => Instruction::CountBranch(opcode & 3, p.narrow, f.byte()? as i8 as i64),
        0x70..=0x7f => Instruction::Branch(opcode & 15, f.byte()? as i8 as i64),
        0x0f => {
            let second = f.byte()?;
            if second == 0x05 { Instruction::Syscall } else { decode_extended(f, second, p, width)? }
        }
        0x8d => {
            let modrm = f.byte()?;
            let address = if modrm & 0xc7 == 5 {
                // The generic decoder yields precisely this record for
                // ModRM mod=00/rm=101, regardless of destination register.
                Address {
                    base: None,
                    index: None,
                    scale: 0,
                    displacement: primary_immediate(f, 4)? as u32 as i32,
                    rip: !f.protected(),
                    segment,
                    narrow,
                }
            } else {
                lea_address(f, modrm, rex, segment, narrow)?
            };
            let dst = register(((modrm >> 3) & 7) + ((rex & 4) << 1), rex, false);
            Instruction::Lea(width, dst, address)
        }
        _ => match decode_primary_fixed(opcode, p, width)? {
            Some(instruction) => instruction,
            None => decode_primary_other(f, opcode, p, width)?,
        },
    };
    if lock {
        check_lock(&instruction)?;
    }
    Ok(instruction)
}

#[cold]
#[inline(never)]
fn lea_address(
    f: &mut impl InstructionBytes,
    modrm: u8,
    rex: u8,
    segment: Segment,
    narrow: bool,
) -> Result<Address, DecodeError> {
    match operand(f, modrm, rex, false, segment, narrow)? {
        Operand::Memory(address) => Ok(address),
        _ => Err(DecodeError::Unsupported),
    }
}

#[cold]
#[inline(never)]
fn check_lock(instruction: &Instruction) -> Result<(), DecodeError> {
    let legal = match *instruction {
        Instruction::Alu(op, _, Operand::Memory(_), _) => !matches!(op, Alu::Compare | Alu::Test),
        Instruction::BitTest(op, _, Operand::Memory(_), _) => op != BitOp::Test,
        Instruction::Exchange(_, Operand::Memory(_), _)
        | Instruction::CompareExchange(_, Operand::Memory(_), _)
        | Instruction::ExchangeAdd(_, Operand::Memory(_), _) => true,
        _ => false,
    };
    if legal { Ok(()) } else { Err(DecodeError::Unsupported) }
}

/// Primary instructions whose opcode and prefixes determine all operands.
/// A caller does not fetch a ModRM or an immediate merely to classify them.
/// Preserve the common LOCK check in decode_body, including errors.
#[inline(never)]
fn decode_primary_fixed(opcode: u8, p: Prefixes, width: Width) -> Result<Option<Instruction>, DecodeError> {
    let Prefixes { rex, word, segment, narrow, repeat, .. } = p;
    let reg = |r, byte| Operand::Register(register(r, rex, byte));
    let stack_width = p.stack(word);
    Ok(Some(match opcode {
        0x40..=0x4f if p.legacy() => Instruction::Alu(
            if opcode & 8 == 0 { Alu::Inc } else { Alu::Dec },
            width,
            reg(opcode & 7, false),
            Operand::Immediate(1),
        ),
        0xfa | 0xfb if p.machine() => Instruction::System(System::Interrupt(opcode == 0xfb)),
        0xf4 if p.machine() => Instruction::System(System::Halt),
        0xcc if p.machine() => Instruction::System(System::Breakpoint),
        0xcf if p.machine() && width == Width::Qword => Instruction::System(System::InterruptReturn),
        0xcb if p.machine() => Instruction::System(System::FarReturn(width)),
        0x9b => Instruction::X87(X87::Wait),
        0x9d if p.machine() => Instruction::System(System::PopFlags(stack_width)),
        // F3 makes this PAUSE, a hint.
        0x90 if rex & 1 == 0 => Instruction::Nop,
        0x90..=0x97 => Instruction::Exchange(width, reg(0, false), reg((opcode & 7) + ((rex & 1) << 3), false)),
        0xfc => Instruction::Direction(false),
        0xfd => Instruction::Direction(true),
        0xa4..=0xa7 | 0xaa..=0xaf => Instruction::String {
            op: match opcode & !1 {
                0xa4 => StringOp::Move,
                0xa6 => StringOp::Compare,
                0xaa => StringOp::Store,
                0xac => StringOp::Load,
                _ => StringOp::Scan,
            },
            width: if opcode & 1 == 0 { Width::Byte } else { width },
            repeat,
            narrow,
            segment,
        },
        0xf5 => Instruction::ComplementCarry,
        0xf8 => Instruction::Carry(false),
        0xf9 => Instruction::Carry(true),
        0x98 => Instruction::Extend(
            width,
            match width {
                Width::Qword => Width::Dword,
                Width::Dword => Width::Word,
                _ => Width::Byte,
            },
            true,
            register(0, rex, false),
            reg(0, false),
        ),
        0x99 => Instruction::ExtendHigh(width),
        0xc9 => Instruction::Leave(stack_width),
        0x9c => Instruction::PushFlags(stack_width),
        0x50..=0x57 => Instruction::Push(stack_width, reg((opcode & 7) + ((rex & 1) << 3), false)),
        0x58..=0x5f => Instruction::Pop(stack_width, reg((opcode & 7) + ((rex & 1) << 3), false)),
        0xc3 => Instruction::Return(0),
        _ => return Ok(None),
    }))
}

// Keep the rest of the primary opcode space lazy without recognizing a
// particular executable or changing the exact prefix/LOCK contract.
#[inline(never)]
fn decode_primary_other(
    f: &mut impl InstructionBytes,
    opcode: u8,
    p: Prefixes,
    width: Width,
) -> Result<Instruction, DecodeError> {
    let Prefixes { rex, word, segment, narrow, .. } = p;
    let reg = |r, byte| Operand::Register(register(r, rex, byte));
    let stack_width = p.stack(word);
    Ok(match opcode {
        0xd8..=0xdf => {
            let m = f.byte()?;
            Instruction::X87(X87::decode(opcode & 7, m, || lea_address(f, m, rex, segment, narrow))?)
        }
        0x8c | 0x8e if p.machine() => {
            let m = f.byte()?;
            let seg = (m >> 3) & 7;
            if seg > 5 || (opcode == 0x8e && seg == 1) {
                return Err(DecodeError::Unsupported);
            }
            let rm = operand(f, m, rex, false, segment, narrow)?;
            Instruction::System(if opcode == 0x8e {
                System::Segment(seg, rm)
            } else {
                System::ReadSegment(seg, if m >= 0xc0 { width } else { Width::Word }, rm)
            })
        }
        0xe4..=0xe7 | 0xec..=0xef if p.machine() => {
            let port = if opcode & 8 == 0 { Some(f.byte()?) } else { None };
            Instruction::System(System::Port(
                opcode & 2 != 0,
                if opcode & 1 == 0 {
                    Width::Byte
                } else if word {
                    Width::Word
                } else {
                    Width::Dword
                },
                port,
            ))
        }
        0x63 if !p.legacy() => {
            let m = f.byte()?;
            let src = operand(f, m, rex, false, segment, narrow)?;
            Instruction::Extend(
                width,
                Width::Dword,
                true,
                register(((m >> 3) & 7) + ((rex & 4) << 1), rex, false),
                src,
            )
        }
        0x69 | 0x6b => {
            let m = f.byte()?;
            let src = operand(f, m, rex, false, segment, narrow)?;
            let value = if opcode == 0x6b {
                f.byte()? as i8 as i64 as u64
            } else if width == Width::Word {
                f.immediate(2)? as u16 as i16 as i64 as u64
            } else {
                f.immediate(4)? as u32 as i32 as i64 as u64
            };
            Instruction::Multiply(
                width,
                register(((m >> 3) & 7) + ((rex & 4) << 1), rex, false),
                src,
                Operand::Immediate(value),
            )
        }
        0xc0 | 0xc1 | 0xd0..=0xd3 => {
            let byte = opcode & 1 == 0;
            let w = if byte { Width::Byte } else { width };
            let m = f.byte()?;
            let group = (m >> 3) & 7;
            let dst = operand(f, m, rex, byte, segment, narrow)?;
            let count = if opcode < 0xd0 {
                Operand::Immediate(f.byte()? as u64)
            } else if opcode & 2 == 0 {
                Operand::Immediate(1)
            } else {
                reg(1, false)
            };
            let op = match group {
                0 => Shift::RotateLeft,
                1 => Shift::RotateRight,
                2 | 3 => return Ok(Instruction::RotateCarry(group == 3, w, dst, count)),
                4 | 6 => Shift::Left,
                5 => Shift::Right,
                7 => Shift::Arithmetic,
                _ => return Err(DecodeError::Unsupported),
            };
            Instruction::Shift(op, w, dst, count)
        }
        0xa8 | 0xa9 => {
            let w = if opcode == 0xa8 { Width::Byte } else { width };
            let v = f.immediate((w.bits() / 8).min(4) as usize)?;
            Instruction::Alu(
                Alu::Test,
                w,
                reg(0, opcode == 0xa8),
                Operand::Immediate(if w == Width::Qword { v as u32 as i32 as i64 as u64 } else { v }),
            )
        }
        0xf6 | 0xf7 => {
            let byte = opcode == 0xf6;
            let w = if byte { Width::Byte } else { width };
            let m = f.byte()?;
            let group = (m >> 3) & 7;
            let dst = operand(f, m, rex, byte, segment, narrow)?;
            match group {
                0 => {
                    let v = f.immediate((w.bits() / 8).min(4) as usize)?;
                    Instruction::Alu(
                        Alu::Test,
                        w,
                        dst,
                        Operand::Immediate(if w == Width::Qword { v as u32 as i32 as i64 as u64 } else { v }),
                    )
                }
                2 => Instruction::Alu(Alu::Not, w, dst, Operand::Immediate(0)),
                3 => Instruction::Alu(Alu::Neg, w, dst, Operand::Immediate(0)),
                4 | 5 => Instruction::WideMultiply(group == 5, w, dst),
                6 | 7 => Instruction::Divide(group == 7, w, dst),
                _ => return Err(DecodeError::Unsupported),
            }
        }
        0x8f => {
            let m = f.byte()?;
            if (m >> 3) & 7 != 0 {
                return Err(DecodeError::Unsupported);
            }
            Instruction::Pop(stack_width, operand(f, m, rex, false, segment, narrow)?)
        }
        0x68 | 0x6a => Instruction::Push(
            stack_width,
            Operand::Immediate(if opcode == 0x6a {
                f.byte()? as i8 as i64 as u64
            } else {
                if word { f.immediate(2)? } else { f.immediate(4)? as u32 as i32 as i64 as u64 }
            }),
        ),
        0x86 | 0x87 => {
            let m = f.byte()?;
            let byte = opcode == 0x86;
            let dst = operand(f, m, rex, byte, segment, narrow)?;
            Instruction::Exchange(
                if byte { Width::Byte } else { width },
                dst,
                reg(((m >> 3) & 7) + ((rex & 4) << 1), byte),
            )
        }
        0x88..=0x8b => {
            let byte = opcode & 1 == 0;
            let m = f.byte()?;
            let src = operand(f, m, rex, byte, segment, narrow)?;
            let dst = register(((m >> 3) & 7) + ((rex & 4) << 1), rex, byte);
            let w = if byte { Width::Byte } else { width };
            if opcode & 2 != 0 {
                Instruction::Mov(w, Operand::Register(dst), src)
            } else {
                Instruction::Mov(w, src, Operand::Register(dst))
            }
        }
        0xc6 | 0xc7 => {
            let m = f.byte()?;
            if (m >> 3) & 7 != 0 {
                return Err(DecodeError::Unsupported);
            }
            let w = if opcode == 0xc6 { Width::Byte } else { width };
            let dst = operand(f, m, rex, opcode == 0xc6, segment, narrow)?;
            let v = f.immediate((w.bits() / 8).min(4) as usize)?;
            Instruction::Mov(
                w,
                dst,
                Operand::Immediate(if w == Width::Qword { v as u32 as i32 as i64 as u64 } else { v }),
            )
        }
        0x00..=0x3d if opcode & 7 <= 5 => {
            let op = alu((opcode >> 3) & 7);
            let byte = opcode & 1 == 0;
            let w = if byte { Width::Byte } else { width };
            if opcode & 7 >= 4 {
                let v = f.immediate((w.bits() / 8).min(4) as usize)?;
                Instruction::Alu(
                    op,
                    w,
                    reg(0, byte),
                    Operand::Immediate(if w == Width::Qword { v as u32 as i32 as i64 as u64 } else { v }),
                )
            } else {
                let m = f.byte()?;
                let rm = operand(f, m, rex, byte, segment, narrow)?;
                let r = reg(((m >> 3) & 7) + ((rex & 4) << 1), byte);
                let (dst, src) = if opcode & 2 == 0 { (rm, r) } else { (r, rm) };
                Instruction::Alu(op, w, dst, src)
            }
        }
        0x80 | 0x81 | 0x83 => {
            let byte = opcode == 0x80;
            let w = if byte { Width::Byte } else { width };
            let m = f.byte()?;
            let dst = operand(f, m, rex, byte, segment, narrow)?;
            let count = if opcode == 0x81 { (w.bits() / 8).min(4) as usize } else { 1 };
            let value = f.immediate(count)?;
            let v = if opcode == 0x83 {
                value as u8 as i8 as i64 as u64
            } else if w == Width::Qword {
                value as u32 as i32 as i64 as u64
            } else {
                value
            };
            Instruction::Alu(alu((m >> 3) & 7), w, dst, Operand::Immediate(v))
        }
        0x84 | 0x85 => {
            let byte = opcode == 0x84;
            let w = if byte { Width::Byte } else { width };
            let m = f.byte()?;
            let dst = operand(f, m, rex, byte, segment, narrow)?;
            Instruction::Alu(Alu::Test, w, dst, reg(((m >> 3) & 7) + ((rex & 4) << 1), byte))
        }
        0xfe | 0xff => {
            let byte = opcode == 0xfe;
            let m = f.byte()?;
            let group = (m >> 3) & 7;
            let dst = operand(f, m, rex, byte, segment, narrow)?;
            match group {
                0 | 1 => Instruction::Alu(
                    if group == 0 { Alu::Inc } else { Alu::Dec },
                    if byte { Width::Byte } else { width },
                    dst,
                    Operand::Immediate(1),
                ),
                2 if !byte => Instruction::Indirect(true, dst),
                4 if !byte => Instruction::Indirect(false, dst),
                6 if !byte => Instruction::Push(stack_width, dst),
                _ => return Err(DecodeError::Unsupported),
            }
        }
        0xe8 => Instruction::Call(f.immediate(4)? as u32 as i32 as i64),
        0xc2 => Instruction::Return(f.immediate(2)? as u16),
        _ => return Err(DecodeError::Unsupported),
    })
}

// Multi-byte SIMD/integer forms must not inflate the short first-run
// dispatcher. The caller already consumed the same second opcode byte and
// still applies the common LOCK validation after this returns.
#[inline(never)]
fn decode_extended(
    f: &mut impl InstructionBytes,
    opcode: u8,
    p: Prefixes,
    width: Width,
) -> Result<Instruction, DecodeError> {
    let Prefixes { rex, word, segment, narrow, repeat, lock, .. } = p;
    let reg = |r, byte| Operand::Register(register(r, rex, byte));
    Ok(match opcode {
        0xc8..=0xcf if matches!(width, Width::Dword | Width::Qword) => {
            Instruction::ByteSwap(width, register((opcode & 7) | ((rex & 1) << 3), rex, false))
        }
        0x07 if p.machine() && width == Width::Qword => Instruction::System(System::Sysret),
        0x00 if p.machine() => {
            let m = f.byte()?;
            let group = (m >> 3) & 7;
            if !(2..=5).contains(&group) {
                return Err(DecodeError::Unsupported);
            }
            let src = operand(f, m, rex, false, segment, narrow)?;
            Instruction::System(match group {
                2 | 3 => System::Task(group == 3, src),
                _ => System::VerifySegment(group == 5, src),
            })
        }
        0x01 if p.machine() => {
            let m = f.byte()?;
            if m == 0xf8 && !p.legacy() {
                Instruction::System(System::SwapGs)
            } else {
                let a = lea_address(f, m, rex, segment, narrow)?;
                Instruction::System(match (m >> 3) & 7 {
                    0 | 1 => System::StoreTable(m & 8 != 0, a),
                    2 | 3 => System::LoadTable(m & 8 != 0, a),
                    7 => System::Invalidate(a),
                    _ => return Err(DecodeError::Unsupported),
                })
            }
        }
        0x20..=0x23 if p.machine() => {
            let m = f.byte()?;
            if m >> 6 != 3 {
                return Err(DecodeError::Unsupported);
            }
            let (write, index, reg) = (opcode & 2 != 0, (m >> 3) & 7 | ((rex & 4) << 1), m & 7 | ((rex & 1) << 3));
            Instruction::System(if opcode & 1 == 0 {
                System::Control(write, index, reg)
            } else {
                System::Debug(write, index, reg)
            })
        }
        0x0b if p.machine() => Instruction::System(System::Ud2),
        0x30 | 0x32 if p.machine() => Instruction::System(System::Msr(opcode == 0x30)),
        0x31 if p.machine() => Instruction::System(System::Tsc),
        0xa2 => Instruction::System(System::CpuId),
        0xc6 if repeat == 0 => {
            let m = f.byte()?;
            let dst = ((m >> 3) & 7) + ((rex & 4) << 1);
            match operand(f, m, rex, false, segment, narrow)? {
                Operand::Register(r) => Instruction::VectorSelect(word, dst, r.index, f.byte()?),
                source => {
                    let prefix = if word { Prefix::Word } else { Prefix::None };
                    Instruction::Sse(Sse::new(prefix, 0xc6, false, dst, source, f.byte()?))
                }
            }
        }
        0x77 if !word && repeat == 0 => Instruction::Mmx(Mmx::Empty),
        op @ 0x71..=0x73 if repeat == 0 => {
            let m = f.byte()?;
            if m >> 6 != 3 {
                return Err(DecodeError::Unsupported);
            }
            let group = (m >> 3) & 7;
            let width = if op == 0x73 && matches!(group, 3 | 7) { 16 } else { 1 << (op - 0x70) };
            let kind = match group {
                2 => Shift::Right,
                4 if op != 0x73 => Shift::Arithmetic,
                6 => Shift::Left,
                3 if word && op == 0x73 => Shift::Right,
                7 if word && op == 0x73 => Shift::Left,
                _ => return Err(DecodeError::Unsupported),
            };
            let count = f.byte()?;
            if word {
                Instruction::VectorShift(kind, width, (m & 7) + ((rex & 1) << 3), count)
            } else {
                Instruction::Mmx(Mmx::Shift(kind, width, m & 7, count))
            }
        }
        0xc4 if word && repeat == 0 && !lock => {
            let m = f.byte()?;
            let src = operand(f, m, rex, false, segment, narrow)?;
            Instruction::InsertWord(((m >> 3) & 7) + ((rex & 4) << 1), src, f.byte()? & 7)
        }
        0x70 if !lock && (word || matches!(repeat, 0xf2 | 0xf3)) => {
            let m = f.byte()?;
            let lane = match repeat { 0xf2 => 1, 0xf3 => 2, _ => 0 };
            let dst = ((m >> 3) & 7) + ((rex & 4) << 1);
            match operand(f, m, rex, false, segment, narrow)? {
                Operand::Register(r) => Instruction::VectorShuffle(lane, dst, r.index, f.byte()?),
                Operand::Memory(a) => Instruction::ShuffleMemory(lane, dst, a, f.byte()?),
                _ => unreachable!(),
            }
        }
        // MOVSLDUP and MOVSHDUP are fixed dword shuffles.
        op @ (0x12 | 0x16) if repeat == 0xf3 && !lock => {
            let m = f.byte()?;
            let dst = ((m >> 3) & 7) + ((rex & 4) << 1);
            let control = if op == 0x12 { 0xa0 } else { 0xf5 };
            match operand(f, m, rex, false, segment, narrow)? {
                Operand::Register(r) => Instruction::VectorShuffle(0, dst, r.index, control),
                Operand::Memory(a) => Instruction::ShuffleMemory(0, dst, a, control),
                _ => unreachable!(),
            }
        }
        op @ (0x12 | 0x13 | 0x16 | 0x17) if repeat == 0 => {
            let m = f.byte()?;
            let o = operand(f, m, rex, false, segment, narrow)?;
            if m >> 6 == 3 && (word || op & 1 != 0) {
                return Err(DecodeError::Unsupported);
            }
            Instruction::VectorHalf(op & 1 != 0, op & 4 != 0, ((m >> 3) & 7) + ((rex & 4) << 1), o)
        }
        op @ (0xa3 | 0xab | 0xb3 | 0xbb | 0xba) => {
            let m = f.byte()?;
            let dst = operand(f, m, rex, false, segment, narrow)?;
            let (kind, bit) = if op == 0xba {
                let kind = (m >> 3) & 7;
                if kind < 4 {
                    return Err(DecodeError::Unsupported);
                }
                (kind - 4, Operand::Immediate(f.byte()? as u64))
            } else {
                ((op - 0xa3) / 8, reg(((m >> 3) & 7) + ((rex & 4) << 1), false))
            };
            Instruction::BitTest(
                match kind {
                    0 => BitOp::Test,
                    1 => BitOp::Set,
                    2 => BitOp::Reset,
                    _ => BitOp::Complement,
                },
                width,
                dst,
                bit,
            )
        }
        0xb8 if repeat == 0xf3 => {
            let m = f.byte()?;
            let dst = register(((m >> 3) & 7) + ((rex & 4) << 1), rex, false);
            Instruction::PopCount(width, dst, operand(f, m, rex, false, segment, narrow)?)
        }
        // F3 selects TZCNT/LZCNT on newer CPUs. The fixed board has neither
        // BMI1 nor ABM and runs the older form. TZCNT and BSF agree on every
        // nonzero source, the only case where compilers emit `rep bsf`, so a
        // process gets it too. LZCNT differs from BSR and stays refused.
        op @ (0xbc | 0xbd) if repeat == 0 || repeat == 0xf3 && (op == 0xbc || p.machine()) => {
            let m = f.byte()?;
            let src = operand(f, m, rex, false, segment, narrow)?;
            Instruction::BitScan(op == 0xbd, width, register(((m >> 3) & 7) + ((rex & 4) << 1), rex, false), src)
        }
        op @ (0xa4 | 0xa5 | 0xac | 0xad) => {
            let m = f.byte()?;
            let dst = operand(f, m, rex, false, segment, narrow)?;
            let src = register(((m >> 3) & 7) + ((rex & 4) << 1), rex, false);
            let count = if op & 1 == 0 {
                Operand::Immediate(f.byte()? as u64)
            } else {
                Operand::Register(Register { index: 1, high: false })
            };
            Instruction::DoubleShift(op & 8 != 0, width, dst, src, count)
        }
        op @ (0xb0 | 0xb1 | 0xc0 | 0xc1) => {
            let m = f.byte()?;
            let byte = op & 1 == 0;
            let dst = operand(f, m, rex, byte, segment, narrow)?;
            let src = register(((m >> 3) & 7) + ((rex & 4) << 1), rex, byte);
            let w = if byte { Width::Byte } else { width };
            if op & 0x40 == 0 {
                Instruction::CompareExchange(w, dst, src)
            } else {
                Instruction::ExchangeAdd(w, dst, src)
            }
        }
        op @ 0x40..=0x4f => {
            let m = f.byte()?;
            let src = operand(f, m, rex, false, segment, narrow)?;
            Instruction::Conditional(op & 15, width, register(((m >> 3) & 7) + ((rex & 4) << 1), rex, false), src)
        }
        op @ 0x90..=0x9f => {
            let m = f.byte()?;
            let dst = operand(f, m, rex, true, segment, narrow)?;
            Instruction::Set(op & 15, dst)
        }
        0xaf => {
            let m = f.byte()?;
            let src = operand(f, m, rex, false, segment, narrow)?;
            let dst = register(((m >> 3) & 7) + ((rex & 4) << 1), rex, false);
            Instruction::Multiply(width, dst, Operand::Register(dst), src)
        }
        op @ (0x10 | 0x11 | 0x2a | 0x2c | 0x58 | 0x59 | 0x5a | 0x5c | 0x5d | 0x5e | 0x5f)
            if !word && !lock && (repeat == 0xf3 || repeat == 0xf2 && op == 0x5a) =>
        {
            let m = f.byte()?;
            let src = operand(f, m, rex, false, segment, narrow)?;
            let wide = repeat == 0xf2 || matches!(op, 0x2a | 0x2c) && rex & 8 != 0;
            let (width, r) = (if wide { Width::Qword } else { Width::Dword }, ((m >> 3) & 7) + ((rex & 4) << 1));
            match (op, src) {
                // MOVSS to and from memory is MOVD.
                (0x10 | 0x11, Operand::Memory(_)) => Instruction::VectorScalar(op == 0x10, width, r, src),
                _ => Instruction::ScalarFloat(op, width, r, src),
            }
        }
        // Scalar memory loads zero the upper lane; memory stores do not touch XMM.
        op @ (0x10 | 0x11) if repeat == 0xf2 && !word && !lock => {
            let m = f.byte()?;
            let rm = operand(f, m, rex, false, segment, narrow)?;
            let r = ((m >> 3) & 7) + ((rex & 4) << 1);
            match rm {
                Operand::Memory(_) => Instruction::VectorLow(op == 0x10, r, rm),
                _ => Instruction::ScalarFloat(op, Width::Qword, r, rm),
            }
        }
        0x2a if repeat == 0xf2 && !word && !lock => {
            let m = f.byte()?;
            let src = operand(f, m, rex, false, segment, narrow)?;
            Instruction::SignedIntToDouble(
                if rex & 8 != 0 { Width::Qword } else { Width::Dword },
                ((m >> 3) & 7) + ((rex & 4) << 1),
                src,
            )
        }
        0xae if repeat == 0 && !word && !lock => {
            let m = f.byte()?;
            if matches!(m, 0xe8 | 0xf0 | 0xf8) {
                // The single CPU performs all memory effects synchronously.
                Instruction::Nop
            } else {
                let group = (m >> 3) & 7;
                if group > 3 && (group != 7 || m >= 0xc0) {
                    return Err(DecodeError::Unsupported);
                }
                let a = lea_address(f, m, rex, segment, narrow)?;
                match group {
                    3 => Instruction::StoreMxcsr(a),
                    2 => Instruction::System(System::LoadMxcsr(a)),
                    7 => Instruction::System(System::FlushLine(a)),
                    _ => Instruction::System(System::FxState(group == 1, a)),
                }
            }
        }
        op @ (0x2e | 0x2f) if repeat == 0 && !lock => {
            let m = f.byte()?;
            let src = operand(f, m, rex, false, segment, narrow)?;
            let dst = ((m >> 3) & 7) + ((rex & 4) << 1);
            if word { Instruction::CompareDoubles(op == 0x2f, dst, src) }
            else { Instruction::ScalarFloat(op, Width::Dword, dst, src) }
        }
        op @ (0x5d | 0x5f) if repeat == 0xf2 && !word && !lock => {
            let m = f.byte()?;
            let src = operand(f, m, rex, false, segment, narrow)?;
            let make = if op == 0x5d { Instruction::MinDouble } else { Instruction::MaxDouble };
            make(((m >> 3) & 7) + ((rex & 4) << 1), src)
        }
        0x2c if repeat == 0xf2 && !word && !lock => {
            let m = f.byte()?;
            let src = operand(f, m, rex, false, segment, narrow)?;
            let d = register(((m >> 3) & 7) + ((rex & 4) << 1), rex, false);
            Instruction::TruncateDouble(if rex & 8 != 0 { Width::Qword } else { Width::Dword }, d, src)
        }
        op @ (0x58 | 0x59 | 0x5c | 0x5e) if repeat == 0xf2 && !word && !lock => {
            let m = f.byte()?;
            let src = operand(f, m, rex, false, segment, narrow)?;
            Instruction::NormalScalarMath(
                match op {
                    0x58 => 0,
                    0x59 => 1,
                    0x5c => 2,
                    _ => 3,
                },
                ((m >> 3) & 7) + ((rex & 4) << 1),
                src,
            )
        }
        op @ (0x10 | 0x11 | 0x28 | 0x29 | 0x6f | 0x7f)
            if repeat == 0 || repeat == 0xf3 && matches!(op, 0x6f | 0x7f) =>
        {
            let m = f.byte()?;
            let operand = operand(f, m, rex, false, segment, narrow)?;
            let v = ((m >> 3) & 7) + ((rex & 4) << 1);
            let aligned = matches!(op, 0x28 | 0x29) || matches!(op, 0x6f | 0x7f) && repeat == 0 && word;
            if matches!(op, 0x6f | 0x7f) && !word && repeat == 0 {
                Instruction::Mmx(Mmx::Move(op == 0x6f, v & 7, operand))
            } else if matches!(op, 0x11 | 0x29 | 0x7f) {
                Instruction::VectorStore(operand, v, aligned)
            } else {
                Instruction::VectorLoad(v, operand, aligned)
            }
        }
        op @ (0x7e | 0xd6) if (op == 0x7e && repeat == 0xf3) || (op == 0xd6 && word && repeat == 0) => {
            let m = f.byte()?;
            let o = operand(f, m, rex, false, segment, narrow)?;
            Instruction::VectorLow(op == 0x7e, ((m >> 3) & 7) + ((rex & 4) << 1), o)
        }
        op @ (0x6e | 0x7e) if repeat == 0 => {
            let m = f.byte()?;
            let rm = operand(f, m, rex, false, segment, narrow)?;
            let v = (m >> 3) & 7;
            let w = if rex & 8 != 0 { Width::Qword } else { Width::Dword };
            if word {
                Instruction::VectorScalar(op == 0x6e, w, v + ((rex & 4) << 1), rm)
            } else {
                Instruction::Mmx(Mmx::Scalar(op == 0x6e, w, v, rm))
            }
        }
        0xd7 if word && repeat == 0 => {
            let m = f.byte()?;
            if m >> 6 != 3 {
                return Err(DecodeError::Unsupported);
            }
            Instruction::VectorMask(
                register(((m >> 3) & 7) + ((rex & 4) << 1), rex, false),
                (m & 7) + ((rex & 1) << 3),
            )
        }
        op @ (0x54..=0x57 | 0x60..=0x6d | 0x74..=0x76 | 0xd4 | 0xda | 0xdb | 0xde | 0xdf | 0xeb | 0xef | 0xf4 | 0xf8..=0xfe)
            if repeat == 0 =>
        {
            if matches!(op, 0x6c | 0x6d) && !word {
                return Err(DecodeError::Unsupported);
            }
            let operation = match op {
                0x54 | 0xdb => VectorOp::And,
                0x55 | 0xdf => VectorOp::AndNot,
                0x56 | 0xeb => VectorOp::Or,
                0x57 | 0xef => VectorOp::Xor,
                0x60..=0x62 => VectorOp::UnpackLow(1 << (op - 0x60)),
                0x63 => VectorOp::PackSignedBytes,
                0x67 => VectorOp::PackUnsignedBytes,
                0x6b => VectorOp::PackSignedWords,
                0x68..=0x6a => VectorOp::UnpackHigh(1 << (op - 0x68)),
                0x6c => VectorOp::UnpackLow(8),
                0x6d => VectorOp::UnpackHigh(8),
                0x64..=0x66 => VectorOp::Greater(1 << (op - 0x64)),
                0x74..=0x76 => VectorOp::Equal(1 << (op - 0x74)),
                0xd4 => VectorOp::Add(8),
                0xf4 => VectorOp::MulUnsignedDwords,
                0xda => VectorOp::MinU8,
                0xde => VectorOp::MaxU8,
                0xf8..=0xfb => VectorOp::Sub(1 << (op - 0xf8)),
                0xfc..=0xfe => VectorOp::Add(1 << (op - 0xfc)),
                _ => return Err(DecodeError::Unsupported),
            };
            let m = f.byte()?;
            let src = operand(f, m, rex, false, segment, narrow)?;
            let v = (m >> 3) & 7;
            if !word && op > 0x57 {
                Instruction::Mmx(Mmx::Binary(operation, v, src))
            } else {
                Instruction::VectorBinary(operation, v + ((rex & 4) << 1), src)
            }
        }
        0x1e => {
            // 0F 1E /r is in the reserved-NOP hint space. ENDBR32/64 and
            // RDSSPD/Q have no effect without CET, which this CPU never
            // enables. Decode the complete operand without touching memory.
            let m = f.byte()?;
            operand(f, m, rex, false, segment, narrow)?;
            Instruction::Nop
        }
        0x18 => {
            // PREFETCHh is a cache hint. Decode its complete memory operand
            // without reading data or raising a fault for an unmapped target.
            let m = f.byte()?;
            if m >= 0xc0 || m & 0x20 != 0 {
                return Err(DecodeError::Unsupported);
            }
            operand(f, m, rex, false, segment, narrow)?;
            Instruction::Nop
        }
        0x1f => {
            let m = f.byte()?;
            if (m >> 3) & 7 != 0 {
                return Err(DecodeError::Unsupported);
            }
            operand(f, m, rex, false, segment, narrow)?;
            Instruction::Nop
        }
        op @ (0xb6 | 0xb7 | 0xbe | 0xbf) => {
            let m = f.byte()?;
            let sw = if op & 1 == 0 { Width::Byte } else { Width::Word };
            let src = operand(f, m, rex, sw == Width::Byte, segment, narrow)?;
            Instruction::Extend(
                width,
                sw,
                op & 8 != 0,
                register(((m >> 3) & 7) + ((rex & 4) << 1), rex, false),
                src,
            )
        }
        op @ 0x80..=0x8f => Instruction::Branch(op & 15, f.immediate(4)? as u32 as i32 as i64),
        op => {
            let prefix = match repeat {
                0xf2 => Prefix::Double,
                0xf3 => Prefix::Single,
                _ if word => Prefix::Word,
                _ => Prefix::None,
            };
            let m = f.byte()?;
            if lock || !Sse::known(prefix, op, m) { return Err(DecodeError::Unsupported); }
            let source = operand(f, m, rex, false, segment, narrow)?;
            let immediate = if Sse::immediate(op) { f.byte()? } else { 0 };
            Instruction::Sse(Sse::new(prefix, op, rex & 8 != 0, ((m >> 3) & 7) + ((rex & 4) << 1), source, immediate))
        }
    })
}
fn alu(n: u8) -> Alu {
    match n {
        0 => Alu::Add,
        1 => Alu::Or,
        2 => Alu::Adc,
        3 => Alu::Sbb,
        4 => Alu::And,
        5 => Alu::Sub,
        6 => Alu::Xor,
        _ => Alu::Compare,
    }
}

#[cfg(test)]
#[path = "../../../test/unit/arch/x86/branch.rs"]
mod tests;
