//! Scalar doubles with normal operands and results, for compiled code.
//! Everything else is left to the complete evaluator.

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
