//! Binary floating point as x86 defines it, in software.
//!
//! Every format is unpacked into one number with a 64-bit significand. An
//! operation yields up to 128 bits of the exact result, whose last bit is
//! sticky, and `Env::finish` rounds them once for the target. The exception
//! bits have the same places in MXCSR and in the x87 status word.

pub(crate) const INVALID: u16 = 1;
pub(crate) const DENORMAL: u16 = 2;
pub(crate) const ZERO_DIVIDE: u16 = 4;
pub(crate) const OVERFLOW: u16 = 8;
pub(crate) const UNDERFLOW: u16 = 16;
pub(crate) const INEXACT: u16 = 32;

const TOP: u64 = 1 << 63;
const QUIET: u64 = 1 << 62;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Zero,
    Finite,
    Infinity,
    Nan,
    /// An 80-bit pattern without its integer bit. Every use is invalid.
    Unsupported,
}

/// The value is `mant / 2^63 * 2^exp`. A finite significand has its top bit
/// set, also where the stored form is denormal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Num {
    pub sign: bool,
    pub kind: Kind,
    pub exp: i32,
    pub mant: u64,
    pub denormal: bool,
}

/// Exponent and fraction bits, and whether the integer bit is stored.
#[derive(Clone, Copy)]
pub(crate) struct Format {
    exponent: u32,
    fraction: u32,
    explicit: bool,
}
pub(crate) const F32: Format = Format { exponent: 8, fraction: 23, explicit: false };
pub(crate) const F64: Format = Format { exponent: 11, fraction: 52, explicit: false };
pub(crate) const F80: Format = Format { exponent: 15, fraction: 63, explicit: true };

impl Format {
    fn bias(self) -> i32 { (1 << (self.exponent - 1)) - 1 }
    fn least(self) -> i32 { 1 - self.bias() }

    pub(crate) fn unpack(self, bits: u128) -> Num {
        let stored = self.fraction + u32::from(self.explicit);
        let head = (bits >> stored) as u32;
        let sign = head >> self.exponent & 1 != 0;
        let field = head & ((1 << self.exponent) - 1);
        let low = ((bits & ((1u128 << stored) - 1)) << (64 - stored)) as u64;
        // Without a stored integer bit the fraction starts one lower.
        let (integer, rest) = if self.explicit { (low >> 63 != 0, low) } else { (field != 0, low >> 1) };
        let num = |kind, exp, mant| Num { sign, kind, exp, mant, denormal: false };
        if field == (1 << self.exponent) - 1 {
            let mant = rest | TOP;
            return if !integer { num(Kind::Unsupported, 0, 0) }
                else if mant == TOP { num(Kind::Infinity, 0, TOP) }
                else { num(Kind::Nan, 0, mant) };
        }
        if field == 0 {
            if rest == 0 { return num(Kind::Zero, 0, 0); }
            let shift = rest.leading_zeros();
            return Num { denormal: true, ..num(Kind::Finite, self.least() - shift as i32, rest << shift) };
        }
        if !integer { return num(Kind::Unsupported, 0, 0); }
        num(Kind::Finite, field as i32 - self.bias(), rest | TOP)
    }

    /// `num` must be exact in this format.
    pub(crate) fn pack(self, num: Num) -> u128 {
        let stored = self.fraction + u32::from(self.explicit);
        let infinite = (1u32 << self.exponent) - 1;
        let (field, mant) = match num.kind {
            Kind::Zero => (0, 0),
            Kind::Infinity => (infinite, TOP),
            Kind::Nan | Kind::Unsupported => (infinite, num.mant | TOP),
            Kind::Finite if num.exp < self.least() => (0, num.mant >> (self.least() - num.exp).min(63)),
            Kind::Finite => ((num.exp + self.bias()) as u32, num.mant),
        };
        let mant = if self.explicit { mant } else { (mant & !TOP) >> (63 - self.fraction) };
        u128::from(u32::from(num.sign) << self.exponent | field) << stored | u128::from(mant)
    }
}

pub(crate) const INDEFINITE: Num = Num { sign: true, kind: Kind::Nan, exp: 0, mant: TOP | QUIET, denormal: false };

impl Num {
    pub(crate) fn zero(sign: bool) -> Self { Self { sign, kind: Kind::Zero, exp: 0, mant: 0, denormal: false } }
    pub(crate) fn infinity(sign: bool) -> Self { Self { sign, kind: Kind::Infinity, exp: 0, mant: TOP, denormal: false } }
    pub(crate) fn finite(sign: bool, exp: i32, mant: u64) -> Self {
        if mant == 0 { return Self::zero(sign); }
        let n = mant.leading_zeros();
        Self { sign, kind: Kind::Finite, exp: exp - n as i32, mant: mant << n, denormal: false }
    }
    pub(crate) fn integer(value: i64) -> Self { Self::finite(value < 0, 63, value.unsigned_abs()) }
    pub(crate) fn is_nan(self) -> bool { self.kind == Kind::Nan }
    pub(crate) fn signals(self) -> bool {
        self.kind == Kind::Unsupported || self.kind == Kind::Nan && self.mant & QUIET == 0
    }
    pub(crate) fn negate(self) -> Self { Self { sign: !self.sign, ..self } }
    fn quiet(self) -> Self {
        if self.kind == Kind::Unsupported { INDEFINITE } else { Self { mant: self.mant | QUIET, ..self } }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Arithmetic { Add, Multiply, Subtract, Divide }

/// The rounding rules of one operation and the exceptions it met.
#[derive(Clone, Copy)]
pub(crate) struct Env {
    /// 0 nearest, 1 down, 2 up, 3 towards zero.
    pub rounding: u8,
    /// Significand bits, and the exponents of the normal range.
    precision: u32,
    least: i32,
    most: i32,
    /// Set bits are masked.
    pub masks: u16,
    pub flags: u16,
    /// The last rounding increased the magnitude.
    pub up: bool,
    /// The x87 picks the larger of two NaNs, SSE the first.
    x87: bool,
    flush: bool,
}

impl Env {
    pub(crate) fn x87(control: u16) -> Self {
        let precision = [24, 64, 53, 64][usize::from(control >> 8 & 3)];
        Self { rounding: (control >> 10 & 3) as u8, precision, least: -16382, most: 16383,
            masks: control & 63, flags: 0, up: false, x87: true, flush: false }
    }

    pub(crate) fn sse(mxcsr: u32, format: Format) -> Self {
        Self { rounding: (mxcsr >> 13 & 3) as u8, masks: (mxcsr >> 7 & 63) as u16, flags: 0, up: false,
            x87: false, flush: mxcsr & 0x8000 != 0 && mxcsr & 0x800 != 0, ..Self::x87(0) }.shaped(format)
    }

    /// Round for a stored format.
    pub(crate) fn shaped(self, format: Format) -> Self {
        Self { precision: format.fraction + 1, least: format.least(), most: format.bias(), ..self }
    }

    pub(crate) fn unmasked(self) -> u16 { self.flags & !self.masks }

    /// Rounds `mant`, whose top bit is set, to its first `bits`.
    fn round(&mut self, sign: bool, mant: u128, bits: i32) -> (u128, bool) {
        let (kept, half, below) = match bits {
            1.. => {
                let cut = 128 - bits as u32;
                (mant >> cut, mant >> (cut - 1) & 1 != 0, mant << (bits + 1) != 0)
            }
            0 => (0, true, mant << 1 != 0),
            _ => (0, false, true),
        };
        let exact = !half && !below;
        self.up = !exact && match self.rounding {
            0 => half && (below || kept & 1 != 0),
            1 => sign,
            2 => !sign,
            _ => false,
        };
        (kept + u128::from(self.up), exact)
    }

    /// Rounds an exact result for the target. Its last bit is sticky.
    pub(crate) fn finish(&mut self, sign: bool, mut exp: i32, mut mant: u128) -> Num {
        if mant == 0 { return Num::zero(sign); }
        let n = mant.leading_zeros();
        mant <<= n;
        exp -= n as i32;
        let bits = self.precision as i32;
        let (kept, exact) = self.round(sign, mant, bits);
        let carry = i32::from(kept >> bits != 0);
        let value = (kept << (64 - bits) >> carry) as u64;
        let rounded = exp + carry;
        // An unmasked overflow or underflow of a register keeps the
        // significand and moves the exponent into range.
        const WRAP: i32 = 24576;
        if rounded > self.most {
            self.flags |= OVERFLOW;
            if self.x87 && self.masks & OVERFLOW == 0 && self.most == 16383 {
                if !exact { self.flags |= INEXACT; }
                return Num::finite(sign, rounded - WRAP, value);
            }
            self.flags |= INEXACT;
            self.up = match self.rounding { 0 => true, 1 => sign, 2 => !sign, _ => false };
            return if self.up { Num::infinity(sign) }
                else { Num::finite(sign, self.most, u64::MAX << (64 - bits)) };
        }
        if rounded < self.least {
            if self.masks & UNDERFLOW == 0 {
                self.flags |= UNDERFLOW;
                if self.x87 && self.most == 16383 {
                    if !exact { self.flags |= INEXACT; }
                    return Num::finite(sign, rounded + WRAP, value);
                }
            }
            if self.flush {
                self.flags |= UNDERFLOW | INEXACT;
                return Num::zero(sign);
            }
            let left = bits - (self.least - exp);
            let (kept, exact) = self.round(sign, mant, left);
            if !exact { self.flags |= UNDERFLOW | INEXACT; }
            return Num::finite(sign, self.least, (kept << (64 - bits)) as u64);
        }
        if !exact { self.flags |= INEXACT; }
        Num::finite(sign, rounded, value)
    }

    /// Rounds one number again, as a store or a conversion does.
    pub(crate) fn convert(&mut self, a: Num) -> Num {
        if a.signals() { self.flags |= INVALID; }
        match a.kind {
            Kind::Nan | Kind::Unsupported => {
                // A NaN loses the low bits of its payload.
                let a = a.quiet();
                Num { mant: a.mant & u64::MAX << (64 - self.precision), ..a }
            }
            Kind::Finite => self.finish(a.sign, a.exp, u128::from(a.mant) << 64),
            _ => a,
        }
    }

    pub(crate) fn invalid(&mut self) -> Num {
        self.flags |= INVALID;
        INDEFINITE
    }

    /// The result for operands of which one is a NaN.
    pub(crate) fn propagate(&mut self, a: Num, b: Num) -> Num {
        if a.signals() || b.signals() { self.flags |= INVALID; }
        if a.kind == Kind::Unsupported || b.kind == Kind::Unsupported { return INDEFINITE; }
        if !a.is_nan() { return b.quiet(); }
        if !b.is_nan() || !self.x87 { return a.quiet(); }
        if a.signals() != b.signals() { return if a.signals() { b } else { a }; }
        let first = if a.mant != b.mant { a.mant > b.mant } else { !a.sign };
        if first { a.quiet() } else { b.quiet() }
    }

    pub(crate) fn special(a: Num, b: Num) -> bool {
        [a, b].iter().any(|x| matches!(x.kind, Kind::Nan | Kind::Unsupported))
    }

    fn denormal(&mut self, a: Num, b: Num) {
        if a.denormal || b.denormal { self.flags |= DENORMAL; }
    }

    pub(crate) fn arithmetic(&mut self, op: Arithmetic, a: Num, b: Num) -> Num {
        use Kind::*;
        if Self::special(a, b) { return self.propagate(a, b); }
        let sign = a.sign != b.sign;
        match op {
            Arithmetic::Add => self.add(a, b),
            Arithmetic::Subtract => self.add(a, b.negate()),
            Arithmetic::Multiply => {
                if matches!((a.kind, b.kind), (Zero, Infinity) | (Infinity, Zero)) { return self.invalid(); }
                self.denormal(a, b);
                if a.kind == Infinity || b.kind == Infinity { return Num::infinity(sign); }
                if a.kind == Zero || b.kind == Zero { return Num::zero(sign); }
                self.finish(sign, a.exp + b.exp + 1, u128::from(a.mant) * u128::from(b.mant))
            }
            Arithmetic::Divide => {
                if a.kind == b.kind && matches!(a.kind, Zero | Infinity) { return self.invalid(); }
                if b.kind == Zero && a.kind == Finite {
                    self.flags |= ZERO_DIVIDE;
                    return Num::infinity(sign);
                }
                self.denormal(a, b);
                if a.kind == Infinity || b.kind == Zero { return Num::infinity(sign); }
                if a.kind == Zero || b.kind == Infinity { return Num::zero(sign); }
                let divisor = u128::from(b.mant);
                let high = u128::from(a.mant) << 63;
                let rest = (high % divisor) << 63;
                let quotient = high / divisor << 63 | rest / divisor;
                self.finish(sign, a.exp - b.exp + 1, quotient | u128::from(rest % divisor != 0))
            }
        }
    }

    fn add(&mut self, a: Num, b: Num) -> Num {
        use Kind::*;
        if a.kind == Infinity && b.kind == Infinity && a.sign != b.sign { return self.invalid(); }
        self.denormal(a, b);
        if a.kind == Infinity { return a; }
        if b.kind == Infinity { return b; }
        if a.kind == Zero && b.kind == Zero {
            return Num::zero(if a.sign == b.sign { a.sign } else { self.rounding == 1 });
        }
        if b.kind == Zero { return self.finish(a.sign, a.exp, u128::from(a.mant) << 64); }
        if a.kind == Zero { return self.finish(b.sign, b.exp, u128::from(b.mant) << 64); }
        let (a, b) = if (a.exp, a.mant) >= (b.exp, b.mant) { (a, b) } else { (b, a) };
        let shift = (a.exp - b.exp).min(127) as u32;
        let x = u128::from(a.mant) << 63;
        let y = u128::from(b.mant) << 63;
        let y = y >> shift | u128::from(y & ((1 << shift) - 1) != 0);
        let sum = if a.sign == b.sign { x + y } else { x - y };
        if sum == 0 { return Num::zero(self.rounding == 1); }
        self.finish(a.sign, a.exp + 1, sum)
    }

    pub(crate) fn square_root(&mut self, a: Num) -> Num {
        if Self::special(a, a) { return self.propagate(a, a); }
        if a.kind == Kind::Zero { return a; }
        if a.sign { return self.invalid(); }
        if a.denormal { self.flags |= DENORMAL; }
        if a.kind == Kind::Infinity { return a; }
        let odd = a.exp & 1;
        let square = u128::from(a.mant) << (63 + odd);
        let root = square.isqrt();
        let rest = square - root * root;
        // The remainder tells the half apart: a root never ends there.
        let tail = if rest > root { 1 << 63 | 1 } else { u128::from(rest != 0) };
        self.finish(false, (a.exp - odd) / 2, root << 64 | tail)
    }

    /// None if unordered. `quiet` accepts quiet NaNs without an exception.
    pub(crate) fn compare(&mut self, a: Num, b: Num, quiet: bool) -> Option<std::cmp::Ordering> {
        use std::cmp::Ordering::*;
        if Self::special(a, b) {
            if !quiet || a.signals() || b.signals() { self.flags |= INVALID; }
            return None;
        }
        self.denormal(a, b);
        let key = |x: Num| match x.kind {
            Kind::Zero => (0, 0, 0),
            Kind::Infinity => (2, 0, 0),
            _ => (1, x.exp, x.mant),
        };
        let (ka, kb) = (key(a), key(b));
        Some(match (a.sign, b.sign) {
            _ if ka.0 == 0 && kb.0 == 0 => Equal,
            (false, false) => ka.cmp(&kb),
            (true, true) => kb.cmp(&ka),
            (true, false) => Less,
            (false, true) => Greater,
        })
    }

    /// An integral value, still as a number.
    pub(crate) fn integral(&mut self, a: Num) -> Num {
        if Self::special(a, a) { return self.propagate(a, a); }
        if a.denormal { self.flags |= DENORMAL; }
        if a.kind != Kind::Finite || a.exp >= 63 { return a; }
        let (kept, exact) = self.round(a.sign, u128::from(a.mant) << 64, a.exp + 1);
        if !exact { self.flags |= INEXACT; }
        Num::finite(a.sign, 63, kept as u64)
    }

    /// A signed integer of `bits`, or None with the invalid exception.
    pub(crate) fn to_integer(&mut self, a: Num, bits: u32) -> Option<i64> {
        let before = self.flags;
        let value = if Self::special(a, a) { None } else { Some(self.integral(a)) }.and_then(|r| {
            let magnitude = match r.kind {
                Kind::Zero => 0,
                Kind::Finite if r.exp < 64 => r.mant >> (63 - r.exp),
                _ => return None,
            };
            (magnitude < 1 << (bits - 1) || a.sign && magnitude == 1 << (bits - 1))
                .then_some(if a.sign { (magnitude as i64).wrapping_neg() } else { magnitude as i64 })
        });
        self.flags &= !DENORMAL | before;
        if value.is_none() {
            self.flags = before | INVALID;
            self.up = false;
        }
        value
    }
}
