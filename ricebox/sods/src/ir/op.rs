//! The operations every tier executes. `arch/x86/lower.rs` produces them;
//! the interpreter evaluates them on a `Cpu`, the loop solver evaluates
//! them on polynomial forms, and both read the same variant.
use crate::arch::x86::{
    ARITHMETIC, CF, Cpu, OF, PF, SF, ZF,
    decode::{Address, Alu, BitOp, Operand, Register, Shift, Width},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Value {
    Register(Register),
    Immediate(u64),
}

impl Value {
    pub(crate) fn register_or_immediate(operand: Operand) -> Option<Self> {
        match operand {
            Operand::Register(r) => Some(Self::Register(r)),
            Operand::Immediate(v) => Some(Self::Immediate(v)),
            Operand::Memory(_) => None,
        }
    }

    pub(crate) fn operand(self) -> Operand {
        match self {
            Self::Register(r) => Operand::Register(r),
            Self::Immediate(v) => Operand::Immediate(v),
        }
    }
}

/// One register-level operation. Memory operands stay in the decoded
/// instruction until the memory operations join this set.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Op {
    Nop,
    Carry(bool),
    Jump(Register),
    Address(Width, Register, Address),
    Move(Width, Register, Value),
    Arithmetic(Alu, Width, Register, Value),
    Product(Width, Register, Value, Value),
    /// Both registers take the other's old value. When they alias, the
    /// first operand's write wins.
    Exchange(Width, Register, Register),
    /// `width`-bit destination from a `from`-bit source, zero or sign filled.
    Extend { width: Width, from: Width, signed: bool, dst: Register, src: Register },
    /// A shift or rotate by a decoded count, already masked as x86 does.
    Shift(Shift, Width, Register, u8),
    ByteSwap(Width, Register),
    Branch { cc: Option<u8>, displacement: i64 },
}

/// One word read, changed and written back: the forms whose destination
/// may be memory. `Update::result` is their only definition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Update {
    Arithmetic(Alu),
    Bit(BitOp),
    Shift(Shift),
    /// RCL, or RCR when set.
    RotateCarry(bool),
    Exchange,
    ExchangeAdd,
    CompareExchange,
}

impl Update {
    /// The new word and flags. Only `CompareExchange` reads `expected`,
    /// the accumulator. When it differs, the old word is written back.
    pub(crate) fn result(self, w: Width, flags: u64, old: u64, from: u64, expected: u64) -> (u64, u64) {
        match self {
            Self::Arithmetic(op) => Cpu::arithmetic_result(flags, op, w, old, from),
            Self::Bit(op) => Cpu::bit_test(op, w, flags, old, from),
            Self::Shift(op) => Cpu::shift_result(flags, op, w, old, from),
            Self::RotateCarry(right) => Cpu::rotate_carry(flags, right, w, old, from),
            Self::Exchange => (from, flags),
            Self::ExchangeAdd => Cpu::arithmetic_result(flags, Alu::Add, w, old, from),
            Self::CompareExchange => {
                let (_, flags) = Cpu::arithmetic_result(flags, Alu::Compare, w, expected, old);
                (if expected == old { from } else { old }, flags)
            }
        }
    }

    /// The old word goes to a register.
    pub(crate) fn exchanges(self) -> bool {
        matches!(self, Self::Exchange | Self::ExchangeAdd | Self::CompareExchange)
    }

    pub(crate) fn writes(self) -> bool {
        match self {
            Self::Arithmetic(op) => writes_destination(op),
            Self::Bit(op) => op != BitOp::Test,
            _ => true,
        }
    }
}

#[inline]
pub(crate) fn writes_destination(op: Alu) -> bool {
    !matches!(op, Alu::Compare | Alu::Test)
}

#[inline]
pub(crate) fn arithmetic_flags_written(op: Alu) -> u64 {
    match op {
        Alu::Not => 0,
        Alu::Inc | Alu::Dec => ARITHMETIC & !CF,
        _ => ARITHMETIC,
    }
}

pub(crate) const PRODUCT_FLAGS: u64 = CF | OF;

/// The flags a shift by a masked, nonzero count replaces. A zero count
/// replaces nothing. OF is defined only for a count of one.
pub(crate) fn shift_flags_written(op: Shift, count: u8) -> u64 {
    let of = if count == 1 { OF } else { 0 };
    match (op, count) {
        (_, 0) => 0,
        (Shift::RotateLeft | Shift::RotateRight, _) => CF | of,
        _ => CF | PF | ZF | SF | of,
    }
}

impl Op {
    /// All operands, including destinations. A missing read here would
    /// allow a projected or independent register to escape its domain.
    pub(crate) fn registers(self) -> u16 {
        let bit = |r: Register| 1u16 << r.index;
        let from = |v| if let Value::Register(r) = v { bit(r) } else { 0 };
        match self {
            Self::Arithmetic(_, _, r, v) | Self::Move(_, r, v) => bit(r) | from(v),
            Self::Product(_, r, a, b) => bit(r) | from(a) | from(b),
            Self::Address(_, r, a) => bit(r) | a.base.map_or(0, |i| 1 << i) | a.index.map_or(0, |i| 1 << i),
            Self::Exchange(_, a, b) | Self::Extend { dst: a, src: b, .. } => bit(a) | bit(b),
            Self::Jump(r) | Self::Shift(_, _, r, _) | Self::ByteSwap(_, r) => bit(r),
            Self::Nop | Self::Carry(_) | Self::Branch { .. } => 0,
        }
    }

    pub(crate) fn written_arithmetic_flags(self) -> u64 {
        match self {
            Self::Carry(_) => CF,
            Self::Arithmetic(op, ..) => arithmetic_flags_written(op),
            Self::Product(..) => PRODUCT_FLAGS,
            Self::Shift(op, _, _, n) => shift_flags_written(op, n),
            Self::Nop | Self::Jump(_) | Self::Address(..) | Self::Move(..) | Self::Branch { .. }
            | Self::Exchange(..) | Self::Extend { .. } | Self::ByteSwap(..) => 0,
        }
    }

    /// The flags the operation reads.
    pub(crate) fn read_flags(self) -> u64 {
        match self {
            Self::Branch { cc: Some(cc), .. } => crate::arch::x86::FlagTest::for_condition(cc).mask(),
            Self::Arithmetic(Alu::Adc | Alu::Sbb, ..) => CF,
            _ => 0,
        }
    }

    /// A run of identical copies has a closed form.
    pub(crate) fn repeatable(self) -> bool {
        matches!(self, Self::Arithmetic(..) | Self::Move(..) | Self::Nop | Self::Carry(_))
    }
}
