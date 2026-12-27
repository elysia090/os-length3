//! Architectural state and defined integer flags, independent of execution tier.
use crate::arch::x86::decode::{Alu, Register, Shift, Width};
pub(crate) mod carry;
pub mod decode;
pub(crate) mod fetch;
pub(crate) mod step;
pub(crate) mod packed;
pub(crate) mod lower;
// Scalar floating-point helpers apply the guest MXCSR rounding rules.
pub(crate) mod scalar;
pub(crate) mod float;
#[cfg(all(test, target_arch = "x86_64", target_os = "linux"))]
#[path = "../../../test/unit/arch/x86/native.rs"]
mod native;
mod transcend;
pub(crate) mod model;
pub mod sse;
pub mod x87;

/// PUSHF clears RF and VM in the saved image.
pub(crate) const PUSHF_MASK: u64 = !0x30000;
pub const CF: u64 = 1;
pub const PF: u64 = 4;
pub const AF: u64 = 16;
pub const ZF: u64 = 64;
pub const SF: u64 = 128;
pub(crate) const TF: u64 = 1 << 8;
pub(crate) const AC: u64 = 1 << 18;
pub const IF: u64 = 512;
pub const DF: u64 = 1024;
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

    /// The flags the condition reads.
    pub(crate) fn mask(self) -> u64 {
        match self {
            Self::Overflow => OF,
            Self::Borrow => CF,
            Self::Zero => ZF,
            Self::BorrowOrZero => CF | ZF,
            Self::Sign => SF,
            Self::Parity => PF,
            Self::SignedLess => SF | OF,
            Self::SignedLessOrZero => ZF | SF | OF,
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
    pub fpu: x87::Fpu,
    /// The GS base SWAPGS exchanges with gs_base (IA32_KERNEL_GS_BASE).
    pub kernel_gs: u64,
    /// The last page-fault address (CR2).
    pub cr2: u64,
    /// The time stamp counter runs `1 << clock` times its nominal rate.
    pub clock: u8,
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
            fpu: x87::Fpu::default(),
            kernel_gs: 0,
            cr2: 0,
            clock: 0,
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
    /// Give the flags a value under which `cc` holds, if it does not.
    pub(crate) fn satisfy(&mut self, cc: u8) {
        const TESTED: [u64; 5] = [1, 1 << 2, 1 << 6, 1 << 7, 1 << 11];
        let rest = self.flags & !TESTED.iter().sum::<u64>();
        for n in 0..1 << TESTED.len() {
            if self.condition(cc) { return; }
            self.flags = TESTED.iter().enumerate().fold(rest, |f, (k, bit)| if n >> k & 1 != 0 { f | bit } else { f });
        }
        debug_assert!(self.condition(cc));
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
    #[inline]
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
                    r < a || (c != 0 && r == a),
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
                    a < b || (c != 0 && a == b),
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
        let written = crate::ir::arithmetic_flags_written(op);
        let flags = (u64::from(cf) * CF)
            | (u64::from(of) * OF)
            | (u64::from(af) * AF)
            | (u64::from(result == 0) * ZF)
            | ((result >> (w.bits() - 1)) * SF)
            | (u64::from((result as u8).count_ones() & 1 == 0) * PF);
        (result, (incoming & !written) | (flags & written) | 2)
    }
    /// The low part includes the complete AX result for a byte multiply.
    /// The destination write selects the actual lane in all other cases.
    pub(crate) fn product(incoming: u64, signed: bool, w: Width, a: u64, b: u64) -> (u64, u64, u64) {
        let bits = w.bits();
        let sign = |v: u64| (((v << (64 - bits)) as i64) >> (64 - bits)) as i128;
        let product = if signed {
            (sign(a) * sign(b)) as u128
        } else {
            u128::from(a & w.mask()) * u128::from(b & w.mask())
        };
        let low = product as u64;
        let high = (product >> bits) as u64 & w.mask();
        let overflow = if signed { product as i128 != sign(low) } else { high != 0 };
        let flags = (incoming & !crate::ir::PRODUCT_FLAGS)
            | if overflow { crate::ir::PRODUCT_FLAGS } else { 0 };
        (low, high, flags)
    }

    pub(crate) fn signed_product(incoming: u64, w: Width, a: u64, b: u64) -> (u64, u64) {
        let (low, _, flags) = Self::product(incoming, true, w, a, b);
        (low & w.mask(), flags)
    }

    /// The high and low halves are sampled before either destination
    /// changes. Byte division consumes and produces both lanes of AX.
    pub(crate) fn divide(signed: bool, w: Width, ax: u64, dx: u64, src: u64) -> Option<(u64, u64)> {
        let bits = w.bits();
        let high = if w == Width::Byte { ax >> 8 } else { dx };
        let dividend = (u128::from(high & w.mask()) << bits) | u128::from(ax & w.mask());
        let divisor = src & w.mask();
        let (q, r) = if signed {
            let shift = 128 - 2 * bits;
            let a = ((dividend << shift) as i128) >> shift;
            let b = i128::from(((divisor << (64 - bits)) as i64) >> (64 - bits));
            let q = a.checked_div(b)?;
            let limit = 1i128 << (bits - 1);
            if !(-limit..limit).contains(&q) { return None; }
            (q as u64, (a % b) as u64)
        } else {
            let b = u128::from(divisor);
            let q = dividend.checked_div(b)?;
            if q > u128::from(w.mask()) { return None; }
            (q as u64, (dividend % b) as u64)
        };
        Some(if w == Width::Byte { ((q & 255) | ((r & 255) << 8), 0) } else { (q, r) })
    }

    pub(crate) fn bit_test(
        op: crate::arch::x86::decode::BitOp, w: Width, flags: u64, old: u64, bit: u64,
    ) -> (u64, u64) {
        use crate::arch::x86::decode::BitOp;
        let mask = 1u64 << (bit & u64::from(w.bits() - 1));
        let value = match op {
            BitOp::Set => old | mask,
            BitOp::Reset => old & !mask,
            BitOp::Complement => old ^ mask,
            BitOp::Test => old,
        };
        (value, (flags & !CF) | u64::from(old & mask != 0))
    }

    // Zero retains the selected lane. The ordinary destination write
    // still clears the high bits on a dword result.
    pub(crate) fn bit_scan(flags: u64, reverse: bool, old: u64, value: u64) -> (u64, u64) {
        if value == 0 {
            return (old, flags | ZF);
        }
        let bit = if reverse { 63 - value.leading_zeros() } else { value.trailing_zeros() };
        (u64::from(bit), flags & !ZF)
    }

    pub(crate) fn pop_count(flags: u64, value: u64) -> (u64, u64) {
        let next = (flags & !ARITHMETIC) | if value == 0 { ZF } else { 0 };
        (u64::from(value.count_ones()), next)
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
    ) -> u64 {
        let bits = w.bits();
        let n = (count & if bits == 64 { 63 } else { 31 }) as u32;
        let (mut a, mut b, mut n) = (dst & w.mask(), src & w.mask(), n);
        if n == 0 {
            return a;
        }
        let single = n == 1;
        // The manual leaves counts above 16 undefined for a word. The CPUs
        // go on shifting: after the source comes the destination again.
        if n > bits {
            (a, b, n) = (b, a, n - bits);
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
        if single {
            self.flags = (self.flags & !OF) | (((a ^ r) >> (bits - 1) & 1) << 11);
        }
        r
    }
    /// Rotate the value and CF together, a word of one more bit.
    pub(crate) fn rotate_carry(flags: u64, right: bool, w: Width, value: u64, count: u64) -> (u64, u64) {
        let bits = w.bits();
        let a = value & w.mask();
        let masked = count as u32 & if bits == 64 { 63 } else { 31 };
        let n = masked % (bits + 1);
        if n == 0 {
            return (a, flags);
        }
        let left = if right { bits + 1 - n } else { n };
        let word = u128::from(a) | u128::from(flags & CF) << bits;
        let turned = word << left | word >> (bits + 1 - left);
        let r = turned as u64 & w.mask();
        let mut out = (flags & !CF) | (turned >> bits) as u64 & 1;
        if masked == 1 {
            // Left: the new top bit against the new CF. Right: the top two.
            let other = if right { r >> (bits - 2) } else { out };
            out = (out & !OF) | (((r >> (bits - 1)) ^ other) & 1) << 11;
        }
        (r, out)
    }
    pub fn shift(&mut self, op: Shift, w: Width, value: u64, count: u64) -> u64 {
        let (value, flags) = Self::shift_result(self.flags, op, w, value, count);
        self.flags = flags;
        value
    }

    pub(crate) fn shift_result(
        mut flags: u64, op: Shift, w: Width, value: u64, count: u64,
    ) -> (u64, u64) {
        let bits = w.bits();
        let a = value & w.mask();
        let n = (count as u32) & if bits == 64 { 63 } else { 31 };
        if n == 0 {
            return (a, flags);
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
            flags = (flags & !CF) | cf;
            if n == 1 {
                let of = if op == Shift::RotateLeft {
                    (r >> (bits - 1)) ^ cf
                } else {
                    (r >> (bits - 1)) ^ (r >> (bits - 2))
                };
                flags = (flags & !OF) | ((of & 1) << 11);
            }
            return (r, flags);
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
        // The manual leaves AF, and OF for a count above one, undefined. The
        // processors clear the one and derive the other from the operand
        // alone, so nothing of the status before a shift survives it.
        let of = match op {
            Shift::Left => (a >> (bits - 1)) ^ (a >> (bits - 2)),
            Shift::Right => a >> (bits - 1),
            _ => 0,
        };
        flags = (flags & !ARITHMETIC)
            | cf
            | (of & 1) << 11
            | if r == 0 { ZF } else { 0 }
            | if r >> (bits - 1) != 0 { SF } else { 0 }
            | if (r as u8).count_ones() % 2 == 0 {
                PF
            } else {
                0
            };
        (r, flags)
    }
}
