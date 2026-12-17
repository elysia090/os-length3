//! Architectural state and defined integer flags, independent of execution tier.
use crate::x86::{Alu, Register, Shift, Width};
pub(crate) mod effect;
// Scalar floating-point helpers apply the guest MXCSR rounding rules.
pub(crate) mod scalar;

pub const CF: u64 = 1;
pub const PF: u64 = 4;
pub const AF: u64 = 16;
pub const ZF: u64 = 64;
pub const SF: u64 = 128;
pub const OF: u64 = 2048;
pub const ARITHMETIC: u64 = CF | PF | AF | ZF | SF | OF;

/// The non-inverted flag expression of a decoded condition code. The
/// low condition bit negates it. Both concrete and symbolic control use
/// this classification, without assigning branch roles by opcode.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FlagTest {
    Overflow, Borrow, Zero, BorrowOrZero, Sign, Parity, SignedLess, SignedLessOrZero,
}
impl FlagTest {
    #[inline]
    pub(crate) fn for_condition(cc: u8) -> Self {
        match cc >> 1 {
            0 => Self::Overflow,
            1 => Self::Borrow,
            2 => Self::Zero,
            3 => Self::BorrowOrZero,
            4 => Self::Sign,
            5 => Self::Parity,
            6 => Self::SignedLess,
            _ => Self::SignedLessOrZero,
        }
    }

    #[inline]
    fn reads(self, flags: u64) -> bool {
        match self {
            Self::Overflow => flags & OF != 0,
            Self::Borrow => flags & CF != 0,
            Self::Zero => flags & ZF != 0,
            Self::BorrowOrZero => flags & (CF | ZF) != 0,
            Self::Sign => flags & SF != 0,
            Self::Parity => flags & PF != 0,
            Self::SignedLess => (flags & SF != 0) != (flags & OF != 0),
            Self::SignedLessOrZero => (flags & ZF != 0) || ((flags & SF != 0) != (flags & OF != 0)),
        }
    }
}
#[repr(C)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cpu {
    pub registers: [u64; 16],
    pub pc: u64,
    pub flags: u64,
    pub fs_base: u64,
    pub gs_base: u64,
    pub vectors: [[u8; 16]; 16],
    pub mxcsr: u32,
}
impl Default for Cpu {
    fn default() -> Self {
        Self {
            registers: [0; 16],
            pc: 0,
            flags: 0x202,
            fs_base: 0,
            gs_base: 0,
            vectors: [[0; 16]; 16],
            mxcsr: 0x1f80,
        }
    }
}
impl Cpu {
    pub fn read(&self, r: Register, w: Width) -> u64 {
        (self.registers[r.index as usize] >> if r.high { 8 } else { 0 }) & w.mask()
    }
    pub fn write(&mut self, r: Register, w: Width, value: u64) {
        let v = value & w.mask();
        let old = &mut self.registers[r.index as usize];
        *old = match w {
            Width::Qword | Width::Dword => v,
            _ => {
                let shift = if r.high { 8 } else { 0 };
                (*old & !(w.mask() << shift)) | (v << shift)
            }
        };
    }
    pub fn condition(&self, cc: u8) -> bool {
        FlagTest::for_condition(cc).reads(self.flags) ^ (cc & 1 != 0)
    }
    pub(crate) fn branch_destination(next: u64, displacement: i64) -> u64 {
        next.wrapping_add_signed(displacement)
    }

    /// A taken target is distinct from a fallthrough, even at displacement 0.
    pub(crate) fn conditional_destination(&self, cc: u8, next: u64, displacement: i64) -> Option<u64> {
        self.condition(cc).then(|| Self::branch_destination(next, displacement))
    }

    pub fn arithmetic(&mut self, op: Alu, w: Width, a: u64, b: u64) -> u64 {
        let (result, flags) = Self::arithmetic_result(self.flags, op, w, a, b);
        self.flags = flags;
        result
    }

    /// Compute the exact producer result without publishing architectural
    /// state. Ordinary instructions and verified cuts use the same law.
    pub(crate) fn arithmetic_result(incoming: u64, op: Alu, w: Width, a: u64, b: u64) -> (u64, u64) {
        let mask = w.mask();
        let a = a & mask;
        let b = b & mask;
        let carry = u64::from(incoming & CF != 0);
        if op == Alu::Not {
            return (!a & mask, incoming);
        }
        let (result, cf, of, af) = match op {
            Alu::Add | Alu::Adc | Alu::Inc => {
                let c = if op == Alu::Adc { carry } else { 0 };
                let r = a.wrapping_add(b).wrapping_add(c) & mask;
                (
                    r,
                    (a as u128 + b as u128 + c as u128) > (mask as u128),
                    (!(a ^ b) & (a ^ r)) >> (w.bits() - 1) != 0,
                    (a ^ b ^ r) & 16 != 0,
                )
            }
            Alu::Sub | Alu::Sbb | Alu::Compare | Alu::Dec | Alu::Neg => {
                let c = if op == Alu::Sbb { carry } else { 0 };
                let (a, b) = if op == Alu::Neg { (0, a) } else { (a, b) };
                let r = a.wrapping_sub(b).wrapping_sub(c) & mask;
                (
                    r,
                    (a as u128) < b as u128 + c as u128,
                    ((a ^ b) & (a ^ r)) >> (w.bits() - 1) != 0,
                    (a ^ b ^ r) & 16 != 0,
                )
            }
            Alu::Or | Alu::And | Alu::Xor | Alu::Test => {
                let r = match op {
                    Alu::Or => a | b,
                    Alu::Xor => a ^ b,
                    _ => a & b,
                };
                (r, false, false, false)
            }
            Alu::Not => unreachable!(),
        };
        let mut flags = incoming & !ARITHMETIC;
        if cf {
            flags |= CF;
        }
        if of {
            flags |= OF;
        }
        if af {
            flags |= AF;
        }
        if result == 0 {
            flags |= ZF;
        }
        if result >> (w.bits() - 1) != 0 {
            flags |= SF;
        }
        if (result as u8).count_ones() % 2 == 0 {
            flags |= PF;
        }
        let preserved = ARITHMETIC & !effect::arithmetic_flags_written(op);
        (result, (flags & !preserved) | (incoming & preserved) | 2)
    }
    pub(crate) fn signed_product(incoming: u64, w: Width, a: u64, b: u64) -> (u64, u64) {
        let sign = |v: u64| (((v << (64 - w.bits())) as i64) >> (64 - w.bits())) as i128;
        let product = sign(a) * sign(b);
        let value = product as u64 & w.mask();
        let flags = (incoming & !effect::PRODUCT_FLAGS)
            | if product != sign(value) { effect::PRODUCT_FLAGS } else { 0 };
        (value, flags)
    }

    pub(crate) fn write_signed_product(&mut self, register: Register, width: Width, a: u64, b: u64) {
        let (value, flags) = Self::signed_product(self.flags, width, a, b);
        self.flags = flags;
        self.write(register, width, value);
    }

    pub fn double_shift(
        &mut self,
        right: bool,
        w: Width,
        dst: u64,
        src: u64,
        count: u64,
    ) -> Option<u64> {
        let bits = w.bits();
        let n = (count & if bits == 64 { 63 } else { 31 }) as u32;
        let a = dst & w.mask();
        let b = src & w.mask();
        if n == 0 {
            return Some(a);
        }
        // For a 16-bit operand the architecture does not define counts >16.
        if n > bits {
            return None;
        }
        let r = if right {
            ((a as u128 >> n) | ((b as u128) << (bits - n))) as u64
        } else {
            (((a as u128) << n) | ((b as u128) >> (bits - n))) as u64
        } & w.mask();
        let cf = if right { a >> (n - 1) } else { a >> (bits - n) } & 1;
        self.flags = (self.flags & !(CF | PF | ZF | SF))
            | cf
            | if r == 0 { ZF } else { 0 }
            | if r >> (bits - 1) != 0 { SF } else { 0 }
            | if (r as u8).count_ones() % 2 == 0 {
                PF
            } else {
                0
            };
        if n == 1 {
            self.flags = (self.flags & !OF) | (((a ^ r) >> (bits - 1) & 1) << 11);
        }
        Some(r)
    }
    pub fn shift(&mut self, op: Shift, w: Width, value: u64, count: u64) -> u64 {
        let bits = w.bits();
        let a = value & w.mask();
        let n = (count as u32) & if bits == 64 { 63 } else { 31 };
        if n == 0 {
            return a;
        }
        if matches!(op, Shift::RotateLeft | Shift::RotateRight) {
            let effective = n % bits;
            let r = if effective == 0 {
                a
            } else if op == Shift::RotateLeft {
                (a << effective) | (a >> (bits - effective))
            } else {
                (a >> effective) | (a << (bits - effective))
            } & w.mask();
            let cf = if op == Shift::RotateLeft {
                r & 1
            } else {
                r >> (bits - 1)
            };
            self.flags = (self.flags & !CF) | cf;
            if n == 1 {
                let of = if op == Shift::RotateLeft {
                    (r >> (bits - 1)) ^ cf
                } else {
                    (r >> (bits - 1)) ^ (r >> (bits - 2))
                };
                self.flags = (self.flags & !OF) | ((of & 1) << 11);
            }
            return r;
        }
        let signed = ((a << (64 - bits)) as i64) >> (64 - bits);
        let r = match op {
            Shift::Left => {
                if n < bits {
                    a << n
                } else {
                    0
                }
            }
            Shift::Right => {
                if n < bits {
                    a >> n
                } else {
                    0
                }
            }
            _ => {
                if n < bits {
                    (signed >> n) as u64
                } else {
                    if signed < 0 { u64::MAX } else { 0 }
                }
            }
        } & w.mask();
        let cf = if n <= bits {
            if op == Shift::Left {
                (a >> (bits - n)) & 1
            } else {
                (a >> (n - 1)) & 1
            }
        } else if op == Shift::Arithmetic {
            (signed < 0) as u64
        } else {
            0
        };
        self.flags = (self.flags & !(CF | PF | ZF | SF))
            | cf
            | if r == 0 { ZF } else { 0 }
            | if r >> (bits - 1) != 0 { SF } else { 0 }
            | if (r as u8).count_ones() % 2 == 0 {
                PF
            } else {
                0
            };
        if n == 1 {
            let of = match op {
                Shift::Left => (r >> (bits - 1)) ^ cf,
                Shift::Right => a >> (bits - 1),
                _ => 0,
            };
            self.flags = (self.flags & !OF) | ((of & 1) << 11);
        }
        r
    }
}
