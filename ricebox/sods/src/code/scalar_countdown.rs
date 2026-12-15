//! Run precise binary64 arithmetic without leaving the countdown's owner.
#[cfg(target_arch = "wasm32")]
use super::{CallFrame, Cpu};
use crate::cpu::scalar::normal_scalar_math;
#[cfg(target_arch = "wasm32")]
use crate::{tier::scalar_countdown::ScalarCountdown, x86::Alu};

const SIGN: u64 = 1 << 63;
const FRAC: u64 = (1 << 52) - 1;

#[cfg(target_arch = "wasm32")]
fn lane(cpu: &Cpu, reg: u8) -> u64 {
    u64::from_le_bytes(cpu.vectors[reg as usize][..8].try_into().unwrap())
}

#[cfg(target_arch = "wasm32")]
fn set_lane(cpu: &mut Cpu, reg: u8, bits: u64) {
    cpu.vectors[reg as usize][..8].copy_from_slice(&bits.to_le_bytes());
}

/// Wasm uses nearest-even. Only use it for normal inputs and results
/// strictly inside the exponent bounds; preserve the reference behavior
/// at the edges and recover the exact precision bit from the operands.
fn nearest_mul_div(a: u64, b: u64, op: u8, rc: u32) -> Option<(u64, bool)> {
    if rc != 0 || !matches!(op, 1 | 3) {
        return None;
    }
    let exponent = |x: u64| ((x >> 52) & 0x7ff) as i32;
    let (ea, eb) = (exponent(a), exponent(b));
    if !(1..=2046).contains(&ea) || !(1..=2046).contains(&eb) {
        return None;
    }
    let (x, y) = (f64::from_bits(a), f64::from_bits(b));
    let result = (if op == 1 { x * y } else { x / y }).to_bits();
    let er = exponent(result);
    if !(2..=2045).contains(&er) {
        return None;
    }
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
fn scalar_math(a: u64, b: u64, op: u8, mxcsr: u32) -> Option<(u64, bool)> {
    let rc = mxcsr >> 13 & 3;
    let fast = if matches!(op, 0 | 2) {
        nearest_add_sub(a, b, op, mxcsr)
    } else {
        nearest_mul_div(a, b, op, rc)
    };
    fast.or_else(|| normal_scalar_math(a, b, op, rc))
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
    const PM: u32 = 1 << 12;
    const PE: u32 = 1 << 5;
    if laps < 2 || mxcsr & ((3 << 13) | PM | PE) != PM | PE || (a ^ b) & SIGN != 0 {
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

#[cfg(target_arch = "wasm32")]
pub(super) fn execute(frame: &mut CallFrame, budget: u32, shape: ScalarCountdown) -> u32 {
    let phase = frame.scratch as u32 as usize;
    if budget == 0 || phase >= 3 {
        return 0;
    }
    let memory = unsafe { &*frame.memory };
    let cpu = unsafe { &mut *frame.cpu };
    if !memory.local_read_scope() || cpu.flags & (1 << 8) != 0 {
        return 0;
    }
    let entry = cpu.pc.wrapping_sub(u64::from(shape.offsets[phase]));
    let pc = |i: usize| entry.wrapping_add(u64::from(shape.offsets[i]));
    let counter = shape.counter as usize;
    let mut phase = phase;
    let mut left = budget;
    let mut last = 0;
    while left != 0 && phase < 3 {
        let count = cpu.registers[counter];
        let mut sample = None;
        if phase == 0 && left >= 6 {
            let count = count & shape.width.mask();
            let laps = if count == 0 { left / 3 } else { count.min(u64::from(left / 3)) as u32 };
            if laps >= 2 {
                let a = lane(cpu, shape.dst);
                let b = lane(cpu, shape.source);
                let linear = if shape.dst != shape.source && matches!(shape.op, 0 | 2) {
                    exact_prefix(a, b ^ (if shape.op == 2 { SIGN } else { 0 }), laps)
                } else { None };
                let proved = linear.map(|(value, laps)| (value, laps, false)).or_else(|| {
                    // If the current operation maps the exact bit pattern
                    // back to itself, each next lap repeats those operands.
                    sample = scalar_math(a, b, shape.op, cpu.mxcsr);
                    let (out, inexact) = sample?;
                    (out == a && (!inexact || cpu.mxcsr & (1 << 12) != 0))
                        .then_some((out, laps, inexact))
                });
                let proved = proved.or_else(|| {
                    if shape.dst == shape.source || !matches!(shape.op, 0 | 2) {
                        return None;
                    }
                    let b = b ^ if shape.op == 2 { SIGN } else { 0 };
                    serial_normal_prefix(a, b, laps, cpu.mxcsr).map(|value| (value, laps, false))
                });
                if let Some((value, laps, inexact)) = proved {
                    set_lane(cpu, shape.dst, value);
                    if inexact { cpu.mxcsr |= 1 << 5; }
                    let top = count.wrapping_sub(u64::from(laps) - 1);
                    cpu.registers[counter] = cpu.arithmetic(Alu::Dec, shape.width, top, 1);
                    last = pc(2);
                    phase = if cpu.registers[counter] == 0 { 3 } else { 0 };
                    left -= 3 * laps;
                    continue;
                }
            }
        }
        let next = match phase {
            0 => {
                let Some((value, inexact)) = sample.or_else(|| {
                    scalar_math(lane(cpu, shape.dst), lane(cpu, shape.source), shape.op, cpu.mxcsr)
                }) else { break };
                if inexact && cpu.mxcsr & (1 << 12) == 0 {
                    break; // Ordinary execution reports the exact stopping instruction.
                }
                if inexact { cpu.mxcsr |= 1 << 5; }
                set_lane(cpu, shape.dst, value);
                1
            }
            1 => {
                cpu.registers[counter] = cpu.arithmetic(Alu::Dec, shape.width, count, 1);
                2
            }
            _ => if cpu.flags & crate::cpu::ZF != 0 { 3 } else { 0 },
        };
        last = pc(phase);
        phase = next;
        left -= 1;
    }
    cpu.pc = pc(phase);
    frame.last_pc = last;
    budget - left
}

#[cfg(test)]
mod tests {
    use super::*;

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
