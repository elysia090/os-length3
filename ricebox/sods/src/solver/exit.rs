//! The first lap at which affine words leave a loop. Lap k compares
//! lhs + k*dl with rhs + k*dr modulo 2^w, as CMP lhs, rhs, and the loop
//! continues while condition cc holds. Equality is a dyadic coset, an
//! unsigned order is a floor sum. No lap is scanned, and wrapping words
//! get the same exact answer as monotone ones.
use super::order_clock;

/// The least k < count whose comparison fails cc, or None if every
/// lap in the window continues. Conditions other than the unsigned and
/// equality tests (2..=7) are not answered.
pub(crate) fn first_exit(cc: u8, lhs: [u64; 2], rhs: [u64; 2], width: u32, count: u64) -> Option<u64> {
    if count == 0 { return None; }
    let mask = u64::MAX >> (64 - width);
    let (l, r) = (lhs.map(|x| x & mask), rhs.map(|x| x & mask));
    let diff = [l[0].wrapping_sub(r[0]) & mask, l[1].wrapping_sub(r[1]) & mask];
    let order = |a, b, want_less| order_clock::first_in_word(a, b, count, want_less, width);
    match cc {
        // JB, JAE: CF is lhs < rhs. JBE, JA: CF|ZF is rhs >= lhs reversed.
        2 => order(l, r, false),
        3 => order(l, r, true),
        6 => order(r, l, true),
        7 => order(r, l, false),
        // JE leaves at the first difference: an affine word is zero
        // everywhere iff its value and slope are both zero.
        4 => if diff[0] != 0 { Some(0) } else { (diff[1] != 0 && count > 1).then_some(1) },
        5 => affine_root(diff, width).filter(|&k| k < count),
        _ => None,
    }
}

/// The least k with d0 + k*d1 = 0 modulo 2^w. A linear word has one coset
/// of roots, so this is the coset engine's answer in closed form.
fn affine_root([d0, d1]: [u64; 2], width: u32) -> Option<u64> {
    if d0 == 0 {
        return Some(0);
    }
    let v = d1.trailing_zeros();
    if v >= width || d0.trailing_zeros() < v {
        return None;
    }
    let (odd, mut inverse) = (d1 >> v, d1 >> v);
    for _ in 0..6 {
        inverse = inverse.wrapping_mul(2u64.wrapping_sub(odd.wrapping_mul(inverse)));
    }
    let k = (d0.wrapping_neg() >> v).wrapping_mul(inverse);
    Some(if width - v >= 64 { k } else { k & ((1u64 << (width - v)) - 1) })
}

/// Laps a DEC/JNZ latch runs from a counter of `count` before its DEC,
/// capped at `limit`. A zero counter wraps and runs 2^w laps.
pub(crate) fn countdown_laps(count: u64, width: u32, limit: u32) -> u32 {
    let laps = first_exit(5, [count.wrapping_sub(1), u64::MAX], [0, 0], width, u64::from(limit));
    laps.map_or(limit, |k| k as u32 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arch::x86::Cpu;
    use crate::arch::x86::decode::{Alu, Width};

    fn direct(cc: u8, lhs: [u64; 2], rhs: [u64; 2], width: Width, count: u64) -> Option<u64> {
        let m = width.mask();
        (0..count).find(|&k| {
            let a = lhs[0].wrapping_add(k.wrapping_mul(lhs[1])) & m;
            let b = rhs[0].wrapping_add(k.wrapping_mul(rhs[1])) & m;
            let (_, flags) = Cpu::arithmetic_result(0, Alu::Compare, width, a, b);
            !Cpu { flags, ..Cpu::default() }.condition(cc)
        })
    }

    #[test]
    fn every_condition_matches_the_flags_including_wraps() {
        let words = [0, 1, 2, 7, 0x7fff_ffff, 0x8000_0000, 0xffff_fffe, 0xffff_ffff, 1 << 40, u64::MAX - 3];
        let slopes = [0, 1, 3, u64::MAX, u64::MAX - 1, 0x1_0000_0001];
        for width in [Width::Dword, Width::Qword] {
            let bits = if width == Width::Dword { 32 } else { 64 };
            for cc in 2..=7 {
                for &a in &words {
                    for &da in &slopes {
                        for &b in &words[..6] {
                            for &db in &[0, 1] {
                                let count = 40;
                                assert_eq!(
                                    first_exit(cc, [a, da], [b, db], bits, count),
                                    direct(cc, [a, da], [b, db], width, count),
                                    "cc={cc} a={a:#x} da={da:#x} b={b:#x} db={db} w={bits}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_closed_form_root_agrees_with_the_coset_engine() {
        for width in [8, 32, 64] {
            for d0 in [0u64, 1, 2, 6, 0x80, 0xff, 1 << 31, u64::MAX] {
                for d1 in [0u64, 1, 2, 3, 4, 12, 0x81, u64::MAX, 1 << 40] {
                    let m = u64::MAX >> (64 - width);
                    let (a, b) = (d0 & m, d1 & m);
                    assert_eq!(affine_root([a, b], width), super::super::coset::first_root(&[a, b], width, 0, u64::MAX),
                        "{a:#x} {b:#x} w{width}");
                }
            }
        }
    }

    #[test]
    fn countdowns_stop_at_zero_or_the_limit() {
        for (count, width, limit, laps) in [
            (1, 64, 9, 1), (5, 64, 9, 5), (12, 64, 9, 9), (0, 64, 9, 9),
            (0, 8, 1000, 256), (0x101, 8, 1000, 1), (0, 16, u32::MAX, 65536),
        ] {
            assert_eq!(countdown_laps(count, width, limit), laps, "{count} w{width} {limit}");
        }
    }

    #[test]
    fn a_distant_exit_is_found_without_scanning() {
        // Counting up by 3 to 3 * 10^9 under JNE, and past it under JB.
        let n = 1_000_000_000u64;
        assert_eq!(first_exit(5, [3, 3], [3 * n, 0], 64, u64::from(u32::MAX)), Some(n - 1));
        assert_eq!(first_exit(2, [3, 3], [3 * n + 1, 0], 64, u64::from(u32::MAX)), Some(n));
        // A step that never hits the bound exactly wraps first.
        assert_eq!(first_exit(5, [1, 2], [0, 0], 64, u64::from(u32::MAX)), None);
    }
}


