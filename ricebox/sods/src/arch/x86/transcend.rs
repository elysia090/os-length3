//! The transcendental x87 functions with 128-bit significands.
//!
//! The architecture allows an error of one unit in the last place. Working
//! with twice the significand leaves far less before the one rounding.
use super::float::Num;

/// The value is `mant / 2^127 * 2^exp` and `mant` is normal, or zero.
#[derive(Clone, Copy)]
pub(crate) struct Wide { sign: bool, exp: i32, mant: u128 }

const fn constant(exp: i32, mant: u128) -> Wide { Wide { sign: false, exp, mant } }
const ONE: Wide = constant(0, 1 << 127);
pub(crate) const PI: Wide = constant(1, 0xc90fdaa2_2168c234_c4c6628b_80dc1cd1);
pub(crate) const LN2: Wide = constant(-1, 0xb17217f7_d1cf79ab_c9e3b398_03f2f6af);
pub(crate) const LOG2_10: Wide = constant(1, 0xd49a784b_cd1b8afe_492bf6ff_4dafdb4d);
pub(crate) const LOG2_E: Wide = constant(0, 0xb8aa3b29_5c17f0bb_be87fed0_691d3e89);
pub(crate) const LOG10_2: Wide = constant(-2, 0x9a209a84_fbcff798_8f8959ac_0b7c9178);

impl Wide {
    pub(crate) fn new(a: Num) -> Self {
        Self { sign: a.sign, exp: a.exp, mant: u128::from(a.mant) << 64 }
    }
    /// The pieces `Env::finish` rounds. The last bit is sticky.
    pub(crate) fn parts(self) -> (bool, i32, u128) { (self.sign, self.exp, self.mant | u128::from(self.mant != 0)) }
    pub(crate) fn exact(self) -> (bool, i32, u128) { (self.sign, self.exp, self.mant) }
    fn small(n: u32) -> Self { Self::normal(false, 127, u128::from(n)) }
    fn normal(sign: bool, exp: i32, mant: u128) -> Self {
        if mant == 0 { return Self { sign, exp: 0, mant }; }
        let n = mant.leading_zeros();
        Self { sign, exp: exp - n as i32, mant: mant << n }
    }
    pub(crate) fn negate(self) -> Self { Self { sign: !self.sign, ..self } }
    pub(crate) fn scale(self, n: i32) -> Self { Self { exp: self.exp + n, ..self } }

    pub(crate) fn mul(self, other: Self) -> Self {
        let split = |x: u128| (x >> 64, x & u128::from(u64::MAX));
        let ((a, b), (c, d)) = (split(self.mant), split(other.mant));
        let (ad, bc) = (a * d, b * c);
        let middle = (b * d >> 64) + split(ad).1 + split(bc).1;
        let high = a * c + (ad >> 64) + (bc >> 64) + (middle >> 64);
        Self::normal(self.sign != other.sign, self.exp + other.exp + 1, high)
    }

    pub(crate) fn add(self, other: Self) -> Self {
        let (a, b) = if other.mant == 0 || self.mant != 0 && (self.exp, self.mant) >= (other.exp, other.mant) {
            (self, other)
        } else { (other, self) };
        let shift = (a.exp - b.exp) as u32;
        if b.mant == 0 || shift > 127 { return a; }
        let (x, y) = (a.mant >> 1, b.mant >> 1 >> shift);
        Self::normal(a.sign, a.exp + 1, if a.sign == b.sign { x + y } else { x - y })
    }

    pub(crate) fn div(self, other: Self) -> Self {
        let mut rest = self.mant >> 1;
        let divisor = other.mant >> 1;
        let mut quotient = 0u128;
        for _ in 0..128 {
            quotient <<= 1;
            if rest >= divisor {
                rest -= divisor;
                quotient |= 1;
            }
            rest <<= 1;
        }
        Self::normal(self.sign != other.sign, self.exp - other.exp, quotient)
    }

    fn root(self) -> Self {
        let odd = self.exp & 1;
        let scaled = Self { exp: odd, ..self };
        let guess = (2f64.powi(odd) * (self.mant >> 64) as f64 / 2f64.powi(63)).sqrt();
        let bits = guess.to_bits();
        let mut y = Self { sign: false, exp: (bits >> 52) as i32 - 1023, mant: 1 << 127 | u128::from(bits << 12) << 63 };
        for _ in 0..2 { y = y.add(scaled.div(y)).scale(-1); }
        y.scale((self.exp - odd) / 2)
    }

    /// The sum of `term(n)`, until one no longer counts.
    fn series(mut term: impl FnMut(u32) -> Self) -> Self {
        let mut sum = Self { sign: false, exp: 0, mant: 0 };
        for n in 0.. {
            let t = term(n);
            if t.mant == 0 || sum.mant != 0 && t.exp < sum.exp - 128 { break; }
            sum = sum.add(t);
        }
        sum
    }

    /// `2 atanh(self)` or `2 atan(self)`, for small arguments.
    fn inverse_tangent(self, circular: bool) -> Self {
        let square = self.mul(self);
        let square = if circular { square.negate() } else { square };
        let mut power = self.scale(1);
        Self::series(|n| {
            if n != 0 { power = power.mul(square); }
            power.div(Self::small(2 * n + 1))
        })
    }

    /// The angle of a positive fraction up to 1.
    fn angle(mut self) -> Self {
        for _ in 0..3 { self = self.div(ONE.add(ONE.add(self.mul(self)).root())); }
        self.inverse_tangent(true).scale(2)
    }
}

/// `log2(x)` for a positive number.
pub(crate) fn log2(x: Num) -> Wide {
    let mut exp = x.exp;
    let mut m = Wide { exp: 0, ..Wide::new(x) };
    if x.mant > 0xb504f333_f9de6484 {
        m.exp = -1;
        exp += 1;
    }
    let log = m.add(ONE.negate()).div(m.add(ONE)).inverse_tangent(false).mul(LOG2_E);
    log.add(Wide { sign: exp < 0, ..Wide::small(exp.unsigned_abs()) })
}

/// `log2(1 + x)` for |x| < 1.
pub(crate) fn log2_1p(x: Num) -> Wide {
    let x = Wide::new(x);
    x.div(x.add(ONE.scale(1))).inverse_tangent(false).mul(LOG2_E)
}

/// `2^x - 1` for |x| <= 1.
pub(crate) fn exp2_m1(x: Num) -> Wide {
    let x = Wide::new(x).mul(LN2);
    let mut power = x;
    Wide::series(|n| {
        if n != 0 { power = power.mul(x).div(Wide::small(n + 1)); }
        power
    })
}

/// The angle of the point (x, y), both finite and not zero.
pub(crate) fn angle(y: Num, x: Num) -> Wide {
    let (b, a) = (Wide { sign: false, ..Wide::new(y) }, Wide { sign: false, ..Wide::new(x) });
    let steep = (b.exp, b.mant) > (a.exp, a.mant);
    let first = if steep { a.div(b) } else { b.div(a) }.angle();
    let first = if steep { PI.scale(-1).add(first.negate()) } else { first };
    let whole = if x.sign { PI.add(first.negate()) } else { first };
    Wide { sign: y.sign, ..whole }
}

/// Sine and cosine for |x| < 2^63. The hardware reduces by a pi of 66
/// bits, and programs rely on neither more nor less.
pub(crate) fn sine_cosine(x: Num) -> (Wide, Wide) {
    const HALF_PI: u128 = 0xc_90fdaa22_168c234c; // times 2^-67
    let magnitude = Wide { sign: false, ..Wide::new(x) };
    let (mut turns, mut rest) = (0u64, magnitude);
    if x.exp >= -1 {
        let mut r = u128::from(x.mant);
        let mut left = x.exp + 4;
        // Units of 2^-67: the significand counts 2^(exp - 63).
        while left > 0 {
            let n = left.min(32);
            r <<= n;
            turns = turns << n | (r / HALF_PI) as u64;
            r %= HALF_PI;
            left -= n;
        }
        if left == 0 && x.exp + 4 <= 0 { r = u128::from(x.mant); }
        let past = 2 * r > HALF_PI;
        if past { turns = turns.wrapping_add(1); }
        rest = Wide::normal(past, 60, if past { HALF_PI - r } else { r });
    }
    let square = rest.mul(rest).negate();
    let series = |first: Wide, start: u32| {
        let mut term = first;
        Wide::series(|n| {
            if n != 0 { term = term.mul(square).div(Wide::small((2 * n + start) * (2 * n + start - 1))); }
            term
        })
    };
    let sine = if rest.mant == 0 { rest } else { series(rest, 1) };
    let cosine = series(ONE, 0);
    let (s, c) = match turns & 3 {
        0 => (sine, cosine),
        1 => (cosine, sine.negate()),
        2 => (sine.negate(), cosine.negate()),
        _ => (cosine.negate(), sine),
    };
    (if x.sign { s.negate() } else { s }, c)
}
