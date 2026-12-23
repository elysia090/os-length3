//! Scalar doubles admitted by the ordinary file CPU. Non-normal arithmetic results,
//! unsupported operands and unmasked exceptions are left uncommitted.
use super::{CF, PF, ZF};

/// One conversion from integer bits, using the guest's MXCSR rounding direction.
pub(crate) fn signed_to_f64_bits(n: i64, mode: u32) -> (u64, bool) {
    signed_bits(n, mode, 52, 63, 1023)
}

pub(crate) fn signed_to_f32_bits(n: i64, mode: u32) -> (u32, bool) {
    let (bits, inexact) = signed_bits(n, mode, 23, 31, 127);
    (bits as u32, inexact)
}

fn signed_bits(n: i64, mode: u32, fraction: u32, sign: u32, bias: u32) -> (u64, bool) {
    let mag = n.unsigned_abs();
    if mag == 0 {
        return (0, false);
    }
    let negative = n < 0;
    let mut exponent = 63 - mag.leading_zeros();
    let mut inexact = false;
    let mut sig = if exponent <= fraction {
        mag << (fraction - exponent)
    } else {
        let drop = exponent - fraction;
        let kept = mag >> drop;
        let remainder = mag & ((1 << drop) - 1);
        inexact = remainder != 0;
        let half = 1 << (drop - 1);
        let up = match mode {
            0 => remainder > half || remainder == half && kept & 1 == 1,
            1 => negative && inexact,
            2 => !negative && inexact,
            _ => false,
        };
        kept + u64::from(up)
    };
    if sig == 1 << (fraction + 1) {
        sig >>= 1;
        exponent += 1;
    }
    let bits =
        (u64::from(negative) << sign) | (u64::from(exponent + bias) << fraction) | (sig & ((1 << fraction) - 1));
    (bits, inexact)
}

/// Ordered comparison uses the exact binary64 bits, including signed zeros and NaN class.
pub(crate) fn compare_scalar_doubles(
    a: u64,
    b: u64,
    signaling: bool,
    csr: u32,
) -> Option<(u64, u32)> {
    const SIGN: u64 = 1 << 63;
    const INF: u64 = 0x7ff0_0000_0000_0000;
    const QUIET: u64 = 1 << 51;
    let (am, bm) = (a & !SIGN, b & !SIGN);
    // The unmasked denormal/invalid delivery path belongs to another profile.
    // Conservatively leave all subnormal operands to that path for now.
    if (am != 0 && am < (1 << 52)) || (bm != 0 && bm < (1 << 52)) {
        return None;
    }
    let nan = am > INF || bm > INF;
    if nan {
        let inv = signaling || am > INF && am & QUIET == 0 || bm > INF && bm & QUIET == 0;
        if inv && csr & (1 << 7) == 0 {
            return None;
        }
        return Some((ZF | PF | CF, csr | u32::from(inv)));
    }
    let ord = |v: u64| if v & SIGN != 0 { !v } else { v ^ SIGN };
    let flags = if a == b || am == 0 && bm == 0 {
        ZF
    } else if ord(a) < ord(b) {
        CF
    } else {
        0
    };
    Some((flags, csr))
}

/// Truncation to signed integer is independent of MXCSR rounding direction.
pub(crate) fn truncate_double(bits: u64, width: u32) -> Option<(u64, u32)> {
    if width != 32 && width != 64 {
        return None;
    }
    let raw = (bits >> 52) & 0x7ff;
    let frac = bits & ((1u64 << 52) - 1);
    let sign = bits >> 63 != 0;
    let boundary = 1u64 << (width - 1);
    if raw == 0 {
        return if frac == 0 { Some((0, 0)) } else { None };
    }
    let exponent = raw as i32 - 1023;
    if raw == 0x7ff || exponent >= width as i32 {
        return Some((boundary, 1));
    }
    if exponent < 0 {
        return Some((0, 32));
    }
    let m = (1u64 << 52) | frac;
    let (mag, truncate) = if exponent >= 52 {
        (m << (exponent - 52), false)
    } else {
        let shift = 52 - exponent;
        (m >> shift, m & ((1u64 << shift) - 1) != 0)
    };
    if mag > boundary || mag == boundary && !sign {
        return Some((boundary, 1));
    }
    let v = if sign { mag.wrapping_neg() } else { mag };
    Some((
        if width == 32 { u64::from(v as u32) } else { v },
        if truncate { 32 } else { 0 },
    ))
}

/// Round only once. The admitted subset handles normal finite results; unsupported operands stop before commit.
fn round_normal(sign: bool, mag: u128, power: i32, rc: u32) -> Option<(u64, bool)> {
    let top = 127 - mag.leading_zeros() as i32;
    let mut exponent = top + power;
    if !(-1022..=1023).contains(&exponent) {
        return None;
    }
    let mut inexact = false;
    let mut sig = if top <= 52 {
        mag << (52 - top)
    } else {
        let discard = top - 52;
        let kept = mag >> discard;
        let rem = mag & ((1u128 << discard) - 1);
        if exponent == 1023 && kept == (1u128 << 53) - 1 && rem != 0 {
            return None;
        }
        let half = 1u128 << (discard - 1);
        inexact = rem != 0;
        let rise = match rc {
            0 => rem > half || rem == half && kept & 1 != 0,
            1 => sign && inexact,
            2 => !sign && inexact,
            _ => false,
        };
        kept + u128::from(rise)
    };
    if sig == 1u128 << 53 {
        sig >>= 1;
        exponent += 1;
    }
    if exponent > 1023 {
        return None;
    }
    Some((
        (u64::from(sign) << 63)
            | (((exponent + 1023) as u64) << 52)
            | (sig as u64 & ((1u64 << 52) - 1)),
        inexact,
    ))
}

/// Finite binary64 arithmetic. Guest rounding and the precision flag are independent of host FP.
pub(crate) fn normal_scalar_math(a: u64, mut b: u64, op: u8, rc: u32) -> Option<(u64, bool)> {
    const SIGN: u64 = 1u64 << 63;
    const MAX: u64 = 0x7fef_ffff_ffff_ffff;
    if op > 3 {
        return None;
    }
    if op == 2 {
        b ^= SIGN;
    }
    fn parts(bits: u64) -> Option<(bool, u64, i32)> {
        let ex = (bits >> 52) & 0x7ff;
        let frac = bits & ((1u64 << 52) - 1);
        let sign = bits >> 63 != 0;
        if ex == 0 {
            return if frac == 0 { Some((sign, 0, 0)) } else { None };
        }
        if ex == 0x7ff {
            return None;
        }
        Some((sign, (1u64 << 52) | frac, ex as i32 - 1023 - 52))
    }
    let (sa, ma, ea) = parts(a)?;
    let (sb, mb, eb) = parts(b)?;
    if op == 3 {
        // Obtain the whole binary64 significand and the exact remainder as
        // integers. Dividing a rounded f64 twice would not recover MXCSR.RC.
        if mb == 0 {
            return None;
        }
        let sign = sa ^ sb;
        if ma == 0 {
            return Some((u64::from(sign) << 63, false));
        }
        let below = ma < mb;
        let mut exponent = ea - eb - i32::from(below);
        if !(-1022..=1023).contains(&exponent) {
            return None;
        }
        let scaled = u128::from(ma) << (52 + u32::from(below));
        let den = u128::from(mb);
        let mut q = scaled / den;
        let rest = scaled % den;
        let inexact = rest != 0;
        if exponent == 1023 && q == (1u128 << 53) - 1 && inexact {
            return None;
        }
        let up = match rc {
            0 => 2 * rest > den || 2 * rest == den && q & 1 != 0,
            1 => sign && inexact,
            2 => !sign && inexact,
            _ => false,
        };
        q += u128::from(up);
        if q == 1u128 << 53 {
            q >>= 1;
            exponent += 1;
        }
        if exponent > 1023 {
            return None;
        }
        return Some((
            (u64::from(sign) << 63)
                | (((exponent + 1023) as u64) << 52)
                | (q as u64 & ((1u64 << 52) - 1)),
            inexact,
        ));
    }
    if op == 1 {
        if ma == 0 || mb == 0 {
            return Some((u64::from(sa ^ sb) << 63, false));
        }
        return round_normal(sa ^ sb, u128::from(ma) * u128::from(mb), ea + eb, rc);
    }
    if ma == 0 && mb == 0 {
        return Some((u64::from(if sa == sb { sa } else { rc == 1 }) << 63, false));
    }
    if ma == 0 {
        return Some((b, false));
    }
    if mb == 0 {
        return Some((a, false));
    }
    let (large, sl, ml, el, ss, ms, es) = if ea >= eb {
        (a, sa, ma, ea, sb, mb, eb)
    } else {
        (b, sb, mb, eb, sa, ma, ea)
    };
    let gap = el - es;
    if gap > 70 {
        if large & !SIGN == MAX && sl == ss {
            return None;
        }
        // If the addend points upward (is positive) or downward (negative),
        // RN keeps the dominant value; only directed modes take a neighbor.
        let step = match rc {
            1 => ss,
            2 => !ss,
            3 => ss != sl,
            _ => false,
        };
        if !step {
            return Some((large, true));
        }
        let bits = if sl == ss { large + 1 } else { large - 1 };
        let raw_exp = (bits >> 52) & 0x7ff;
        if raw_exp == 0 || raw_exp == 0x7ff {
            return None;
        }
        return Some((bits, true));
    }
    let x = (i128::from(ml) << gap) * if sl { -1 } else { 1 };
    let y = i128::from(ms) * if ss { -1 } else { 1 };
    let sum = x + y;
    if sum == 0 {
        return Some((u64::from(rc == 1) << 63, false));
    }
    round_normal(sum < 0, sum.unsigned_abs(), es, rc)
}

#[cfg(all(test, target_arch = "x86_64"))]
#[path = "../../../test/unit/arch/x86/scalar.rs"]
mod tests;

/// Exact widening for compares. Preserve the signaling bit of a NaN.
pub(crate) fn widen(bits: u32) -> Option<u64> {
    let value = f32::from_bits(bits);
    if value.is_subnormal() { return None; }
    Some(if value.is_nan() {
        (u64::from(bits >> 31) << 63) | (0x7ff << 52) | (u64::from(bits & 0x7fffff) << 29)
    } else { (value as f64).to_bits() })
}

pub(crate) fn single(op: u8, lhs: u32, raw: u64, n: usize, csr: u32) -> Option<(u32, Option<u64>, u32)> {
    let round = csr >> 13 & 3;
    let rhs = raw as u32;
    let (bits, inexact) = match op {
        0x2a => signed_to_f32_bits(if n == 4 { raw as i32 as i64 } else { raw as i64 }, round),
        0x2e | 0x2f | 0x5d | 0x5f => {
            let (flags, csr) = compare_scalar_doubles(widen(lhs)?, widen(rhs)?, op != 0x2e, csr)?;
            if op < 0x50 { return Some((0, Some(flags), csr)); }
            let first = if op == 0x5d { CF } else { 0 };
            return Some((if flags == first { lhs } else { rhs }, None, csr));
        }
        _ => {
            let a = f32::from_bits(lhs);
            let b = if op == 0x5a { f64::from_bits(raw) } else { f64::from_bits(widen(rhs)?) };
            if round != 0 || !b.is_finite() || b.is_subnormal()
                || (op != 0x5a && (!a.is_finite() || a.is_subnormal())) { return None; }
            let a = a as f64;
            let value = match op {
                0x58 => a + b, 0x59 => a * b, 0x5a => b, 0x5c => a - b, 0x5e if b != 0.0 => a / b,
                _ => return None,
            };
            let rounded = value as f32;
            if !rounded.is_finite() || (value != 0.0 && !rounded.is_normal()) { return None; }
            // The widened addition itself may have lost a small addend.
            // Recover its residual even when the exact sum is ±one operand.
            let lost = rounded as f64 != value || match op {
                0x58 | 0x5c => {
                    let addend = if op == 0x58 { b } else { -b };
                    let z = value - a;
                    (a - (value - z)) + (addend - z) != 0.0
                }
                _ => false,
            };
            (rounded.to_bits(), lost)
        }
    };
    if inexact && csr & (1 << 12) == 0 { return None; }
    Some((bits, None, csr | (u32::from(inexact) << 5)))
}
