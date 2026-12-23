//! Pure binary64 arithmetic proofs for the owner-local register tape.
use crate::arch::x86::scalar::normal_scalar_math;

const SIGN: u64 = 1 << 63;
const FRAC: u64 = (1 << 52) - 1;
const PM: u32 = 1 << 12;
const PE: u32 = 1 << 5;

pub(super) fn nearest_sticky(mxcsr: u32) -> bool {
    mxcsr & ((3 << 13) | PM | PE) == PM | PE
}

fn exponent(bits: u64) -> i32 {
    ((bits >> 52) & 0x7ff) as i32
}

fn interior(bits: u64) -> bool {
    (2..=2045).contains(&exponent(bits))
}

/// Wasm uses nearest-even. Only use it for normal inputs and results
/// strictly inside the exponent bounds; preserve the reference behavior
/// at the edges and recover the exact precision bit from the operands.
fn nearest_mul_div(a: u64, b: u64, op: u8, mxcsr: u32) -> Option<(u64, bool)> {
    if mxcsr >> 13 & 3 != 0 || !matches!(op, 1 | 3) {
        return None;
    }
    let exponent = |x: u64| ((x >> 52) & 0x7ff) as i32;
    let (ea, eb) = (exponent(a), exponent(b));
    if !(1..=2046).contains(&ea) || !(1..=2046).contains(&eb) {
        return None;
    }
    let (x, y) = (f64::from_bits(a), f64::from_bits(b));
    let result = (if op == 1 { x * y } else { x / y }).to_bits();
    if !interior(result) {
        return None;
    }
    if nearest_sticky(mxcsr) {
        return Some((result, false));
    }
    let er = exponent(result);
    let (sa, sb) = ((1 << 52) | (a & FRAC), (1 << 52) | (b & FRAC));
    let (za, zb) = (sa.trailing_zeros(), sb.trailing_zeros());
    let inexact = if op == 1 {
        // A product of two 53-bit significands is 105 or 106 bits.
        // At exactly 52 trailing zeros, a product below the exponent
        // transition is already representable and cannot round up to it.
        match za + zb {
            0..=51 => true,
            52 => er > ea + eb - 1023,
            _ => false,
        }
    } else {
        // Cancellation of powers of two leaves odd significands. The
        // rational has a dyadic representation iff its odd denominator
        // divides its numerator; the quotient cannot exceed 53 bits.
        (sa >> za) % (sb >> zb) != 0
    };
    Some((result, inexact))
}

/// FastTwoSum recovers the rounding error from the *same* serial sum.
/// With the larger-magnitude operand first and finite interior results,
/// `small - (sum - large)` is the exact discarded residual under RN.
fn nearest_add_sub(a: u64, mut b: u64, op: u8, mxcsr: u32) -> Option<(u64, bool)> {
    if mxcsr >> 13 & 3 != 0 || !matches!(op, 0 | 2) {
        return None;
    }
    if op == 2 {
        b ^= SIGN;
    }
    let exponent = |x: u64| ((x >> 52) & 0x7ff) as u32;
    if !(1..=2046).contains(&exponent(a)) || !(1..=2046).contains(&exponent(b)) {
        return None;
    }
    let (large, small) = if a & !SIGN >= b & !SIGN { (a, b) } else { (b, a) };
    let (x, y) = (f64::from_bits(large), f64::from_bits(small));
    let sum = x + y;
    let bits = sum.to_bits();
    if !(2..=2045).contains(&exponent(bits)) {
        return None;
    }
    // Once precision is already sticky and masked, no otherwise admissible
    // inexact operation can change the observable result or status.
    if mxcsr & ((1 << 12) | (1 << 5)) == ((1 << 12) | (1 << 5)) {
        return Some((bits, false));
    }
    Some((bits, y - (sum - x) != 0.0))
}

#[cfg(target_arch = "wasm32")]
pub(super) fn scalar_math(a: u64, b: u64, op: u8, mxcsr: u32) -> Option<(u64, bool)> {
    let rc = mxcsr >> 13 & 3;
    let fast = if matches!(op, 0 | 2) {
        nearest_add_sub(a, b, op, mxcsr)
    } else {
        nearest_mul_div(a, b, op, mxcsr)
    };
    fast.or_else(|| normal_scalar_math(a, b, op, rc))
}

#[cfg(target_arch = "wasm32")]
#[inline(always)]
pub(super) fn native_nearest_interior(a: u64, b: u64, op: u8) -> Option<u64> {
    if !(1..=2046).contains(&exponent(a)) || !(1..=2046).contains(&exponent(b)) {
        return None;
    }
    let (x,y)=(f64::from_bits(a),f64::from_bits(b));
    let bits = match op {0=>x+y,1=>x*y,2=>x-y,3=>x/y,_=>return None}.to_bits();
    interior(bits).then_some(bits)
}

/// On a common dyadic grid, a same-sign sum whose integer magnitude never
/// exceeds 2^53 is exactly representable at every intermediate step.
fn exact_prefix(a: u64, b: u64, limit: u32) -> Option<(u64, u32)> {
    fn normalized(bits: u64) -> Option<(u64, i32)> {
        let exponent = ((bits >> 52) & 0x7ff) as i32;
        if exponent == 0 || exponent == 0x7ff {
            return None;
        }
        let sig = (1 << 52) | (bits & FRAC);
        let zeros = sig.trailing_zeros();
        Some((sig >> zeros, exponent - 1075 + zeros as i32))
    }
    fn scale(sig: u64, shift: u32) -> Option<u64> {
        if 64 - sig.leading_zeros() + shift > 54 {
            return None;
        }
        Some(sig << shift)
    }
    if (a ^ b) & SIGN != 0 {
        return None;
    }
    let (a_mag, a_exp) = normalized(a)?;
    let (b_mag, b_exp) = normalized(b)?;
    let grid = a_exp.min(b_exp);
    let x = scale(a_mag, (a_exp - grid) as u32)?;
    let y = scale(b_mag, (b_exp - grid) as u32)?;
    let count = u64::from(limit).min((1u64 << 53).checked_sub(x)? / y);
    if count < 2 {
        return None;
    }
    let sum = x + y * count;
    let top = 63 - sum.leading_zeros();
    let exponent = grid + top as i32;
    if !(-1022..=1023).contains(&exponent) {
        return None;
    }
    let sig = if top > 52 { sum >> (top - 52) } else { sum << (52 - top) };
    Some(((a & SIGN) | ((exponent + 1023) as u64) << 52 | (sig & FRAC), count as u32))
}

/// Execute every rounding step. Once precision is both sticky and masked,
/// only the resulting value can change in this normal finite interval.
fn serial_normal_prefix(a: u64, b: u64, laps: u32, mxcsr: u32) -> Option<u64> {
    if laps < 2 || !nearest_sticky(mxcsr) || (a ^ b) & SIGN != 0 {
        return None;
    }
    let exponent = |x: u64| ((x >> 52) & 0x7ff) as u32;
    let (ea, eb) = (exponent(a), exponent(b));
    if !(2..=2044).contains(&ea) || !(1..=2044).contains(&eb) {
        return None;
    }
    // Let x and d be nonnegative magnitudes. If the next rounded value z
    // exceeds x, its predecessor is at least x, so rounding to z requires
    // x+d >= (x+z)/2. Thus each step grows by at most 2d. This upper bound
    // stays strictly below exponent 1023; monotonicity bounds it below too.
    let growth = u32::BITS - (laps - 1).leading_zeros() + 1;
    if eb + growth > 2044 {
        return None;
    }
    let mut sum = f64::from_bits(a);
    let delta = f64::from_bits(b);
    for _ in 0..laps {
        sum += delta;
    }
    Some(sum.to_bits())
}

/// Let δ = ||b|-1| and u = 2^-53. For |b| in [3/4,5/4], both
/// a product and a quotient have relative displacement at most 2δ
/// before rounding. For normal results the rounded displacement is
/// bounded by 4 max(δ,2u). If its power-of-two upper bound times the
/// lap count is <= 1/4, Bernoulli and the geometric majorant keep
/// every magnitude in [3/4,4/3] of its initial magnitude. With one
/// spare binade this also proves normality used by the rounding bound.
fn product_envelope(a: u64, b: u64, laps: u32) -> bool {
    if laps == 0 || !(3..=2044).contains(&exponent(a)) {
        return false;
    }
    let magnitude = f64::from_bits(b & !SIGN);
    if !(0.75..=1.25).contains(&magnitude) {
        return false;
    }
    // The subtraction is exact by Sterbenz. Bound by powers of two
    // instead of multiplying rounded doubles to decide admissibility.
    let epsilon = (magnitude - 1.0).abs().max(f64::EPSILON).to_bits();
    let rate = exponent(epsilon) - 1023 + i32::from(epsilon & FRAC != 0);
    let length = (u32::BITS - (laps - 1).leading_zeros()) as i32;
    rate + length + 2 <= -2
}

/// Run the true serial hardware arithmetic, not a closed form. An
/// unproved boundary leaves the first refused operation unretired.
#[inline(always)]
fn serial<const OP: u8, const ALIAS: bool, const CHECK: bool>(
    mut x: f64, b: f64, laps: u32,
) -> (u64, u32) {
    let mut done = 0;
    while done < laps {
        let rhs = if ALIAS { x } else { b };
        let value = match OP {
            0 => x + rhs,
            1 => x * rhs,
            2 => x - rhs,
            _ => x / rhs,
        };
        if CHECK && !interior(value.to_bits()) {
            break;
        }
        x = value;
        done += 1;
    }
    (x.to_bits(), done)
}

/// The certified normal envelope needs no result test inside the loop.
/// Keep this arithmetic body independent of the proof's locals and ABI.
#[inline(never)]
fn serial_product<const DIV: bool>(mut x: f64, b: f64, laps: u32) -> u64 {
    for _ in 0..laps {
        x = if DIV { x / b } else { x * b };
    }
    x.to_bits()
}

#[inline(never)]
fn serial_fp_prefix(a: u64, b: u64, op: u8, alias: bool, laps: u32, mxcsr: u32)
    -> Option<(u64, u32)>
{
    if !nearest_sticky(mxcsr)
        || !(1..=2046).contains(&exponent(a)) || !(1..=2046).contains(&exponent(b))
    {
        return None;
    }
    if !alias && matches!(op, 0 | 2)
        && let Some(result) = serial_normal_prefix(a, b ^ if op == 2 { SIGN } else { 0 }, laps, mxcsr)
    {
        return Some((result, laps));
    }
    let (x, y) = (f64::from_bits(a), f64::from_bits(b));
    if !alias && matches!(op, 1 | 3) && product_envelope(a, b, laps) {
        let bits = if op == 1 { serial_product::<false>(x, y, laps) }
                   else { serial_product::<true>(x, y, laps) };
        return Some((bits, laps));
    }
    let (bits, count) = match (op, alias) {
        (0, false) => serial::<0, false, true>(x, y, laps),
        (1, false) => serial::<1, false, true>(x, y, laps),
        (2, false) => serial::<2, false, true>(x, y, laps),
        (3, false) => serial::<3, false, true>(x, y, laps),
        (0, true) => serial::<0, true, true>(x, y, laps),
        (1, true) => serial::<1, true, true>(x, y, laps),
        // Subtracting or dividing a normal operand by itself never
        // needs this path; the existing exact scalar operation covers it.
        _ => return None,
    };
    (count != 0).then_some((bits, count))
}

/// A fixed near-one divisor has reduced odd denominator q and signed
/// displacement r. RN changes the significand by k=floor((m*r+q/2)/q),
/// without halfway ties. For growth, reflect m inside its binade so
/// the running coordinate decreases by k in both directions. Only the
/// integer ceiling at the bucket start changes; retirement is identical.
#[cfg(any(target_arch = "wasm32", test))]
#[inline(never)]
fn div_breakpoints(a: u64, b: u64, laps: u32, mxcsr: u32) -> Option<u64> {
    const U: u64 = 1 << 52;
    const REFLECT: u64 = 3 * U - 1;
    let mantissa = b & FRAC;
    let (grow, d, base) = match exponent(b) {
        1023 if mantissa != 0 => (false, mantissa, U),
        1022 => (true, U - mantissa, 2 * U),
        _ => return None,
    };
    if !nearest_sticky(mxcsr) || laps == 0 { return None; }
    let shift = d.trailing_zeros();
    let r = d >> shift;
    if r > (u64::MAX >> 54) { return None; } // the normalized integers fit in u64
    let unit = base >> shift;
    let scale = unit.trailing_zeros();
    let q = if grow { unit - r } else { unit + r };

    // A full bucket is about q/r integers wide and each RN step uses
    // at most 2*d of them. Account for two partial ends per binade;
    // the magnitude proof permits at most one binade crossing. Budget
    // twelve hardware-divide equivalents per bucket (three unsigned
    // divisions plus the integer work). No guess about guest quanta.
    const BUCKET_DIVIDE_COST: u64 = 12;
    let bucket = q / r;
    let amortized = bucket / (2 * d);
    if amortized <= BUCKET_DIVIDE_COST
        || u64::from(laps) <= BUCKET_DIVIDE_COST * (4 + u64::from(laps).div_ceil(amortized))
        || !product_envelope(a, b, laps)
    {
        return None;
    }

    let divisor = f64::from_bits(b & !SIGN);
    let mut bits = a & !SIGN;
    let half = q / 2;
    let mut left = u64::from(laps);
    let bucket_tail = q - bucket * r;
    let signed_step = if grow { 1u64 } else { u64::MAX };
    let edge = U + u64::from(!grow);
    // The outer loop advances only when IEEE binade spacing changes.
    while left != 0 {
        let prefix = bits & !FRAC;
        let m = U | (bits & FRAC);
        let numerator = m * r + half;
        let estimate = numerator >> scale;
        let remainder = numerator & (unit - 1);
        // The amortization guard gives estimate*r <= q/12, hence no
        // more than one quotient correction for either unit ± r.
        let mut k = if grow {
            estimate + u64::from(remainder + estimate * r >= q)
        } else {
            estimate - u64::from(remainder < estimate * r)
        };
        // In the growth case R-floor(T/r) = ceil((R*r-T)/r).
        // d>=2 gives a full bucket shorter than U; for d=1 the
        // upper bound is 3*U-2. So the reflected numerator is positive.
        let (mut position, first) = if grow {
            (REFLECT - m, REFLECT * r + half + 1 - (k + 1) * q)
        } else {
            (m, k * q - half)
        };
        let mut threshold = if r == 1 { first } else { (first + r - 1) / r };
        let mut slack = threshold * r - first;
        loop {
            // k>=1 for nonzero d and m>=U. In the selected binade,
            // either boundary clip leaves a uniformly spaced result.
            let lower = threshold.max(edge + k);
            if position < lower {
                let m = if grow { REFLECT - position } else { position };
                bits = (f64::from_bits(prefix | (m & FRAC)) / divisor).to_bits();
                left -= 1;
                break;
            }
            let take = left.min(1 + (position - lower) / k);
            position -= take * k;
            left -= take;
            if left == 0 {
                let m = if grow { REFLECT - position } else { position };
                bits = prefix | (m & FRAC);
                break;
            }
            if position < threshold {
                // The last step entered the next bucket by at most k
                // integers. Because k*r < q, it cannot skip a bucket.
                // Subtract q from either threshold numerator, keeping
                // its ceiling with a one-bit remainder carry.
                k = k.wrapping_add(signed_step);
                slack += bucket_tail;
                let carry = u64::from(slack >= r);
                threshold -= bucket + carry;
                slack -= carry * r;
            }
        }
    }
    Some(bits | ((a ^ (if laps & 1 == 0 { 0 } else { b })) & SIGN))
}

/// Arithmetic evidence only: never reads or commits CPU, counter, PC or
/// flags. The same tape cursor owns every retirement and architectural exit.
#[cfg(target_arch = "wasm32")]
#[inline(never)]
pub(super) fn scalar_batch(a: u64, b: u64, op: u8, alias: bool, laps: u32, mxcsr: u32)
    -> Option<(u64, u32, bool)>
{
    if laps > 1 && !alias && matches!(op, 0 | 2)
        && let Some((bits, count)) = exact_prefix(a, b ^ if op == 2 { SIGN } else { 0 }, laps)
    {
        return Some((bits, count, false));
    }
    if op == 3 && !alias && let Some(bits) = div_breakpoints(a, b, laps, mxcsr) {
        return Some((bits, laps, false));
    }
    let sample = scalar_math(a, b, op, mxcsr);
    if laps > 1 {
        if let Some((bits, inexact)) = sample
            && bits == a && (!inexact || mxcsr & PM != 0)
        {
            return Some((bits, laps, inexact));
        }
        if let Some((bits, count)) = serial_fp_prefix(a, b, op, alias, laps, mxcsr) {
            return Some((bits, count, false));
        }
    }
    let (bits, inexact) = sample?;
    (!inexact || mxcsr & PM != 0).then_some((bits, 1, inexact))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_divide_breakpoints_match_every_sequential_result() {
        // Include both changing spacings, several odd reduced increments
        // and negative signs at binade edges.
        let mut tested = 0;
        for exp in [3u64, 301, 1021, 2044] {
            for delta in [1u64, 1<<10, 1<<20, 1<<22, 3<<20, 7<<18, 13<<16] {
                for m in [0u64, 1, 31, 1<<34, 0x8ab_cdef, FRAC-1, FRAC] {
                    for signs in [0,1,2,3] {
                        let a = (exp << 52) | m | if signs & 1 == 0 {0} else {SIGN};
                        let sign = if signs & 2 == 0 {0} else {SIGN};
                        for mag in [(1023 << 52) | delta, (1022 << 52) | ((1<<52) - delta)] {
                            let b = mag | sign;
                            let n = 8193;
                            let rounded = div_breakpoints(a,b,n,0x1fa0).unwrap();
                            let mut exact = f64::from_bits(a);
                            for _ in 0..n { exact /= f64::from_bits(b); }
                            assert_eq!(rounded,exact.to_bits(),"{a:x}/{b:x}");
                            tested += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(tested, 1568);
        let a = 0.25f64.to_bits();
        let b = 0x3ff0000000400000;
        assert!(div_breakpoints(a,b,7,0x1fa0).is_none()); // fixed cost exceeds the gain
        for status in [0x1f80, 0x3fa0, 0x0fa0] {
            assert!(div_breakpoints(a,b,8193,status).is_none());
        }
        assert!(div_breakpoints(a,b | 0x123,8193,0x1fa0).is_none()); // wide integer product
    }

    #[test]
    fn serial_normal_prefix_keeps_each_rounding_step() {
        let a = 0.1f64.to_bits();
        let b = 0.2f64.to_bits();
        let full = serial_normal_prefix(a, b, 12345, 0x1fa0).unwrap();
        let mut expected = a;
        let mut precision = false;
        for _ in 0..12345 {
            let (value, inexact) = normal_scalar_math(expected, b, 0, 0).unwrap();
            expected = value;
            precision |= inexact;
        }
        assert!(precision);
        assert_eq!(full, expected);
        assert_ne!(full, (0.1 + 0.2 * 12345.0f64).to_bits());
        assert!(serial_normal_prefix(a, b, 12345, 0x1f80).is_none());
        assert!(serial_normal_prefix(1 << 52, b, 12345, 0x1fa0).is_none());
        assert!(serial_normal_prefix(a ^ SIGN, b, 12345, 0x1fa0).is_none());
        assert!(serial_normal_prefix(a, (2044u64) << 52, 8, 0x1fa0).is_none());
    }

    #[test]
    fn four_serial_operations_leave_the_first_unproved_step_pending() {
        let mut state = 13u64;
        let mut checked = 0;
        let mut cut = 0;
        for i in 0..32768 {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            let near_one = (1023u64 << 52) + (state & 4095);
            let a = (state & SIGN) | ((1 + (state >> 50) % 2046) << 52) | (state & FRAC);
            let b = if i % 2 == 0 { near_one | ((state << 1) & SIGN) } else {
                (state & (SIGN | FRAC)) ^ ((1 + (state >> 33) % 2046) << 52)
            };
            for op in 0..4 {
                let laps = 1 + (i % 17) as u32;
                let alias = i % 7 == 0;
                let source = if alias { a } else { b };
                if let Some((actual, count)) = serial_fp_prefix(a, source, op, alias, laps, 0x1fa0) {
                    assert!(count > 0 && count <= laps);
                    let mut expected = a;
                    for _ in 0..count {
                        let rhs = if alias { expected } else { b };
                        let (value, _) = normal_scalar_math(expected, rhs, op, 0).unwrap();
                        assert!(interior(value));
                        expected = value;
                    }
                    assert_eq!(actual, expected, "{op} {a:x} {b:x} {alias}");
                    if count < laps {
                        let rhs = if alias { actual } else { b };
                        let next = match op {0=>serial::<0,false,true>(f64::from_bits(actual),f64::from_bits(rhs),1),1=>serial::<1,false,true>(f64::from_bits(actual),f64::from_bits(rhs),1),2=>serial::<2,false,true>(f64::from_bits(actual),f64::from_bits(rhs),1),_=>serial::<3,false,true>(f64::from_bits(actual),f64::from_bits(rhs),1)};
                        assert_eq!(next.1, 0);
                        cut += 1;
                    }
                    checked += 1;
                }
            }
        }
        assert!(checked > 60000 && cut > 1000);
        for mode in [0x1f80, 0xfa0, 0x3fa0, 0x5fa0, 0x7fa0] {
            assert!(serial_fp_prefix(1.2f64.to_bits(), 1.1f64.to_bits(), 1, false, 32, mode).is_none());
        }
    }

    #[test]
    fn product_envelope_retains_each_rounding_at_both_caps() {
        let factor = 0x3ff0_0000_0000_0001u64;
        for op in [1, 3] {
            for exponent in [3u64, 1023, 2044] {
                let a = (exponent << 52) | FRAC;
                let b = factor | SIGN;
                assert!(product_envelope(a, b, 4097));
                let (actual, count) = serial_fp_prefix(a, b, op, false, 4097, 0x1fa0).unwrap();
                assert_eq!(count, 4097);
                let mut expected = a;
                for _ in 0..count {
                    expected = normal_scalar_math(expected, b, op, 0).unwrap().0;
                    assert!(interior(expected));
                }
                assert_eq!(actual, expected);
            }
        }
        assert!(!product_envelope(1.0f64.to_bits(), 1.25f64.to_bits(), 2));
        assert!(!product_envelope(0, factor, 1));
    }

    #[test]
    fn nearest_serial_sums_recover_the_exact_precision_bit() {
        let mut state = 987u64;
        let mut checked = 0;
        for i in 0..65536 {
            let mut next = || { state = state.wrapping_mul(6364136223846793005).wrapping_add(1); state };
            let x = next();
            let y = next();
            let ea = 1 + (x >> 48) % 2046;
            let eb = if i % 2 == 0 { ea } else { 1 + (y >> 48) % 2046 };
            let a = (x & (SIGN | FRAC)) | (ea << 52);
            let b = (y & (SIGN | FRAC)) | (eb << 52);
            for op in [0, 2] {
                if let Some(fast) = nearest_add_sub(a, b, op, 0x1f80) {
                    assert_eq!(Some(fast), normal_scalar_math(a, b, op, 0), "{a:x} {b:x} {op}");
                    assert_eq!(nearest_add_sub(a, b, op, 0x1fa0), Some((fast.0, false)));
                    checked += 1;
                }
            }
        }
        assert!(checked > 20_000);
    }

    #[test]
    fn normal_nearest_products_and_ratios_recover_the_exact_precision_bit() {
        let mut state = 1237u64;
        let mut checked = 0;
        for i in 0..32768 {
            let mut next = || {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                state
            };
            let x = next();
            let y = next();
            let (za, zb) = (i % 53, (i / 53) % 53);
            let a = (x & SIGN) | ((512 + (x >> 48) % 1024) << 52) | (x & FRAC) >> za << za;
            let b = (y & SIGN) | ((512 + (y >> 48) % 1024) << 52) | (y & FRAC) >> zb << zb;
            for op in [1, 3] {
                if let Some(fast) = nearest_mul_div(a, b, op, 0) {
                    assert_eq!(Some(fast), normal_scalar_math(a, b, op, 0), "{a:x} {b:x} {op}");
                    checked += 1;
                }
            }
        }
        assert!(checked > 10_000);
    }

    #[test]
    fn every_proved_prefix_matches_serial_binary64_in_all_rounding_modes() {
        let mut checked = 0;
        let mut state = 13u64;
        for i in 0..16_384 {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            let ex = ((state >> 48) % 2046 + 1) << 52;
            let sign = state & SIGN;
            let a = sign | ex | ((state & 255) << (i % 39));
            let b = sign | ex | (((state >> 8) & 255) << ((i + 7) % 39));
            let limit = (state >> 8 & 63) as u32;
            if let Some((expected, n)) = exact_prefix(a, b, limit) {
                checked += 1;
                for rc in 0..4 {
                    let mut observed = a;
                    for _ in 0..n {
                        let (value, inexact) = normal_scalar_math(observed, b, 0, rc).unwrap();
                        assert!(!inexact);
                        observed = value;
                    }
                    assert_eq!(observed, expected);
                }
            }
        }
        assert!(checked > 1000);
        assert_eq!(exact_prefix(0x4340_0000_0000_0000, 0x3ff0_0000_0000_0000, 30), None);
        assert_eq!(exact_prefix(0x7fef_ffff_ffff_ffff, 0x7fef_ffff_ffff_ffff, 30), None);
        assert_eq!(exact_prefix(0x3ff0_0000_0000_0000, 0xbff0_0000_0000_0000, 30), None);
    }
}
