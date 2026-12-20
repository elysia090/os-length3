//! Find the first funded rank. A coset is represented by its low bits,
//! so even a root of very high multiplicity needs no list of candidates.
use super::factor;

pub(super) fn first_nonzero(mut coefficients: impl Iterator<Item = u64>) -> Option<u64> {
    // At the first nonzero a_j, the only surviving term is a_j * binom(j,j).
    coefficients.position(|c| c != 0).map(|j| j as u64)
}

/// Every phase supplies one Newton row, independent of the loop spelling.
pub(super) fn first_in_phase(row: &[u64], hi: u64) -> Option<u64> {
    solve(row, 64, 0, hi, &mut || {})
}

fn solve(row: impl AsRef<[u64]>, w: u32, lo: u64, hi: u64, visit: &mut impl FnMut()) -> Option<u64> {
    if lo > hi { return None; }
    let row = row.as_ref();
    let len = row.iter().rposition(|&x| x != 0).map_or(0, |i| i + 1);
    if len <= 2 {
        visit();
        let coefficient = |i| row.get(i).copied().unwrap_or(0) & (u64::MAX >> (64 - w));
        return linear(coefficient(0), coefficient(1), w, lo, hi);
    }
    let (p, bits) = factor::prepare(&row[..len], w);
    if bits == 0 { return Some(lo); }
    let q = factor::reduce(&p, bits).unwrap_or_else(|| expand(&p));
    seek(q, bits, u128::from(lo), u128::from(hi), visit).map(|x| x as u64)
}

pub(super) fn mask(bits: u32) -> u128 {
    (1u128 << bits) - 1
}

// First x in [lo,hi] congruent to r modulo 2^bits.
fn member(r: u128, bits: u32, lo: u128, hi: u128) -> Option<u128> {
    let x = lo + (r.wrapping_sub(lo) & mask(bits));
    (x <= hi).then_some(x)
}

fn linear(a: u64, b: u64, w: u32, lo: u64, hi: u64) -> Option<u64> {
    if b == 0 {
        return (a == 0).then_some(lo);
    }
    let shift = b.trailing_zeros();
    if a & ((1u64 << shift) - 1) != 0 {
        return None;
    }
    let odd = b >> shift;
    let mut inverse = odd;
    let mut known = 3; // An odd square is 1 modulo 8.
    while known < w - shift {
        inverse = inverse.wrapping_mul(2u64.wrapping_sub(odd.wrapping_mul(inverse)));
        known *= 2;
    }
    let r = (a >> shift).wrapping_neg().wrapping_mul(inverse);
    member(r.into(), w - shift, lo.into(), hi.into()).map(|x| x as u64)
}

// Horner evaluation returns the value and its derivative in one pass.
fn eval(p: &[u128], x: u128) -> (u128, u128) {
    p.iter().rev().fold((0u128, 0u128), |(v, d), &a| {
        (v.wrapping_mul(x).wrapping_add(a), d.wrapping_mul(x).wrapping_add(v))
    })
}

fn lift(p: &[u128], mut x: u128, bits: u32) -> u128 {
    let mut inverse = 1u128;
    let mut known = 1;
    while known < bits {
        known = bits.min(2 * known);
        let (value, slope) = eval(p, x);
        inverse = inverse.wrapping_mul(2u128.wrapping_sub(slope.wrapping_mul(inverse)));
        x = x.wrapping_sub(value.wrapping_mul(inverse)) & mask(known);
    }
    x
}

fn expand(p: &[u128]) -> Vec<u128> {
    let mut out = vec![0u128; p.len()];
    for (i, &a) in p.iter().enumerate().rev() {
        for j in (1..p.len() - i).rev() {
            out[j] = out[j - 1].wrapping_sub((i as u128).wrapping_mul(out[j]));
        }
        out[0] = a.wrapping_sub((i as u128).wrapping_mul(out[0]));
    }
    out
}

// Taylor coefficients of p(center + X), computed in place.
fn translate(p: &[u128], center: u128) -> Vec<u128> {
    let mut q = p.to_vec();
    if center != 0 {
        for i in (0..p.len() - 1).rev() {
            for j in i..p.len() - 1 {
                q[j] = q[j].wrapping_add(q[j + 1].wrapping_mul(center));
            }
        }
    }
    q
}

fn stretch(p: &mut [u128], depth: u32, bits: u32) {
    for (i, a) in p.iter_mut().enumerate() {
        let shift = i as u32 * depth;
        *a = if shift >= bits { 0 } else { (*a << shift) & mask(bits) };
    }
}

fn strip(p: &mut [u128], bits: u32) -> u32 {
    let common = p.iter().map(|a| a.trailing_zeros()).min().unwrap().min(bits);
    for a in p {
        *a = (*a & mask(bits)) >> common;
    }
    bits - common
}

// The (m-1)st Hasse derivative at e+2X predicts the center of a repeated
// root. Its odd-slope lift leaves at most v2(m) high bits to improve.
fn center(p: &[u128], e: u128, m: usize, bits: u32) -> u128 {
    let mut choose = 1u128;
    let derivative: Vec<_> = p[m - 1..]
        .iter()
        .enumerate()
        .map(|(j, a)| {
            let c = a.wrapping_mul(choose);
            choose = choose * (j + m) as u128 / (j + 1) as u128;
            c
        })
        .collect();
    let mut aux = translate(&derivative, e);
    stretch(&mut aux, 1, bits);
    strip(&mut aux, bits);
    let seed = aux[0] & 1;
    let (value, slope) = eval(&aux, seed);
    if value & 1 == 0 && slope & 1 == 1 { e + 2 * lift(&aux, seed, bits / m as u32) } else { e }
}

// For p(a+X) = sum c_i X^i the maximal common depth at this center
// satisfies (m-i)k <= v2(c_i) for i < m and m*k <= bits.
fn jump(p: &[u128], e: u128, m: usize, bits: u32) -> (u128, u32) {
    let limit = bits / m as u32;
    if limit < 2 {
        return (e, 1);
    }
    let mut a = center(p, e, m, bits);
    let depth = |x| {
        translate(p, x)[..m]
            .iter()
            .enumerate()
            .fold(limit, |k, (i, c)| k.min(c.trailing_zeros() / (m - i) as u32))
    };
    let mut k = depth(a);
    while k < limit {
        let b = a + (1u128 << k);
        let larger = depth(b);
        if larger <= k {
            break;
        }
        (a, k) = (b, larger);
    }
    if k == 0 { (e, 1) } else { (a & mask(k), k) }
}

fn seek(mut p: Vec<u128>, bits: u32, lo: u128, hi: u128, visit: &mut impl FnMut()) -> Option<u128> {
    visit();
    let bits = strip(&mut p, bits);
    if bits == 0 || p[0] == 0 && lo == 0 {
        return Some(lo);
    }
    if lo == hi {
        return (eval(&p, lo).0 & mask(bits) == 0).then_some(lo);
    }
    let m = p.iter().rposition(|a| a & 1 != 0)?;
    if m == 0 {
        return None;
    }
    let mut best = None;
    for e in 0..=1 {
        let (value, slope) = eval(&p, e);
        if value & 1 != 0 {
            continue;
        }
        let upper = best.map_or(hi, |x| x - 1);
        let hit = if slope & 1 != 0 {
            member(lift(&p, e, bits), bits, lo, upper)
        } else {
            // A full-degree chain can only continue at a unique parity.
            let (base, k) = if eval(&p, 1 - e).0 & 1 != 0 { jump(&p, e, m, bits) } else { (e, 1) };
            let Some(first) = member(base, k, lo, upper) else { continue };
            let mut q = translate(&p, base);
            stretch(&mut q, k, bits);
            seek(q, bits, first >> k, (upper - base) >> k, visit).map(|z| base + (z << k))
        };
        if let Some(x) = hit {
            if x == lo {
                return Some(x);
            }
            best = Some(x);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first_zero(row: [u64; 4], lo: u64, hi: u64) -> Option<u64> {
        solve(row, 64, lo, hi, &mut || {})
    }

    fn value(a: [u64; 4], k: u64, w: u32) -> u64 {
        let k = u128::from(k);
        let two = k * k.saturating_sub(1) / 2;
        let three = k * k.saturating_sub(1) * k.saturating_sub(2) / 6;
        let n = u128::from(a[0])
            .wrapping_add(u128::from(a[1]) * k)
            .wrapping_add(u128::from(a[2]).wrapping_mul(two))
            .wrapping_add(u128::from(a[3]).wrapping_mul(three));
        (n & ((1u128 << w) - 1)) as u64
    }

    #[test]
    fn small_width_every_coefficient() {
        for w in 1..=3 {
            let m = 1u64 << w;
            for x in 0..m.pow(4) {
                let a = std::array::from_fn(|i| (x >> (i as u32 * w)) & (m - 1));
                for (lo, hi) in [(0, 4 * m + 3), (1, 2 * m), (m / 2, 3 * m), (2 * m, 2 * m), (8, 7)] {
                    let expected = (lo..=hi).find(|&k| value(a, k, w) == 0);
                    let mut visits = 0;
                    assert_eq!(
                        solve(a, w, lo, hi, &mut || visits += 1),
                        expected,
                        "w={w} a={a:?} [{lo},{hi}]"
                    );
                    assert!(visits <= 1 + 6 * 32);
                }
            }
        }
    }

    #[test]
    fn first_nonzero_is_the_first_nonzero_funded_coefficient() {
        for w in 1..=3 {
            let m = 1u64 << w;
            for x in 0..m.pow(4) {
                let a = std::array::from_fn(|i| (x >> (i as u32 * w)) & (m - 1));
                for hi in [0, 1, 2, 3, 12] {
                    assert_eq!(
                        first_nonzero(a.into_iter().take(hi as usize + 1)),
                        (0..=hi).find(|&k| value(a, k, w) != 0)
                    );
                }
            }
        }
        let mut inspected = 0;
        assert_eq!(first_nonzero([0, 0, 1u64 << 63, 7].into_iter().inspect(|_| inspected += 1)), Some(2));
        assert_eq!(inspected, 3);
    }

    #[test]
    fn linear_families_reduce_to_one_residue_at_every_word_width() {
        for w in 1..=6 {
            let modulus = 1u64 << w;
            for a in 0..modulus {
                for b in 0..modulus {
                    let p = [a, b, 0, 0];
                    for (lo, hi) in [(0, modulus), (1, 2 * modulus), (modulus + 1, modulus + 1)] {
                        let mut visits = 0;
                        assert_eq!(
                            solve(p, w, lo, hi, &mut || visits += 1),
                            (lo..=hi).find(|&k| value(p, k, w) == 0)
                        );
                        assert_eq!(visits, 1);
                    }
                }
            }
        }
        let high = 1u64 << 63;
        let near = u64::from(u32::MAX);
        assert_eq!(first_zero([high, high, 0, 0], near - 1, near), Some(near));
        assert_eq!(first_zero([1, high, 0, 0], near - 1, near), None);
        assert_eq!(first_zero([u64::MAX, 1, 0, 0], near - 1, near), None);
    }

    #[test]
    fn huge_funded_windows_do_not_scan_ranks() {
        let hi = u64::from(u32::MAX);
        let r = hi - 123;
        let mut checked = 0;
        let root = |a, lo, high, visits: &mut usize| solve(a, 64, lo, high, &mut || *visits += 1);
        // k-r and (k-r)^2 both have only r as a root in a 32-bit window.
        assert_eq!(root([r.wrapping_neg(), 1, 0, 0], 0, hi, &mut checked), Some(r));
        assert_eq!(root([r * r, 1u64.wrapping_sub(2 * r), 2, 0], 0, hi, &mut checked), Some(r));
        assert_eq!(root([r * r, 1u64.wrapping_sub(2 * r), 2, 0], r + 1, hi, &mut checked), None);
        // k^3 has many roots, represented by one dyadic class.
        assert_eq!(root([0, 1, 6, 6], 1, hi, &mut checked), Some(1 << 22));
        assert!(checked <= 4 * (1 + 6 * 32));
        assert_eq!(first_zero([1, 0, 0, 0], 0, hi), None);
        assert_eq!(first_zero([0, 0, 0, 0], hi - 1, hi), Some(hi - 1));
    }

    #[test]
    fn coefficients_at_full_precision_and_near_wrapped_rank() {
        let mut s = 1u64;
        let mut next = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        for _ in 0..2000 {
            let mut a = std::array::from_fn(|_| next());
            let hi = next() & u64::from(u32::MAX);
            let lo = hi.saturating_sub(40);
            let forced = lo + (hi - lo) / 2;
            a[0] = a[0].wrapping_sub(value(a, forced, 64));
            assert_eq!(first_zero(a, lo, hi), (lo..=hi).find(|&k| value(a, k, 64) == 0));
        }
    }

    #[test]
    fn lifted_degrees_and_validation_match_the_lean_cases() {
        // Same 255 shapes and 9 precisions as DyadicRoots v6 Checks.testCost.
        for shape in 1..256u128 {
            let row: Vec<_> = (0..8).map(|i| ((shape >> i) & 1) + 2 * (i + shape + 1).pow(3)).collect();
            let p = expand(&row);
            let mult = |e| translate(&p, e).iter().take_while(|x| *x & 1 == 0).count();
            for bits in [1, 2, 3, 5, 8, 9, 16, 33, 65] {
                let q = factor::reduce(&row, bits).expect("validated lift");
                assert_eq!(q.len() - 1, mult(0) + mult(1));
                for k in 0..12 {
                    assert_eq!(eval(&p, k).0 & mask(bits) == 0, eval(&q, k).0 & mask(bits) == 0);
                }
            }
        }
    }

    #[test]
    fn general_newton_rows_agree_with_pascal_addition() {
        let mut seed = 19u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for len in 5..=32 {
            for j in 0..64 {
                let mut row: Vec<_> = (0..len).map(|_| next() << j).collect();
                let mut cur = row.clone();
                let samples: Vec<_> = (0..128)
                    .map(|_| {
                        let value = cur[0];
                        for i in 1..len {
                            cur[i - 1] = cur[i - 1].wrapping_add(cur[i]);
                        }
                        value
                    })
                    .collect();
                let target = samples[(next() % 128) as usize];
                row[0] = row[0].wrapping_sub(target);
                let (p, bits) = factor::prepare(&row, 64);
                if bits > 0 {
                    assert!(factor::reduce(&p, bits).is_some());
                }
                for hi in [0, 7, 127] {
                    let wanted = samples[..=hi].iter().position(|x| *x == target);
                    assert_eq!(first_in_phase(&row, hi as u64), wanted.map(|i| i as u64));
                }
            }
        }
    }

    #[test]
    fn an_entire_repeated_root_chain_takes_constant_many_nodes() {
        for degree in 2..=16 {
            let mut p = vec![0; degree + 1];
            p[degree] = 1;
            let center = 0x7fed_cba9u128;
            let q = translate(&p, center.wrapping_neg());
            let mut nodes = 0;
            let got = seek(q, 64, 0, u32::MAX.into(), &mut || nodes += 1);
            assert_eq!(got, Some(center & mask(64u32.div_ceil(degree as u32))));
            assert!(nodes <= 3, "degree {degree} visited {nodes} nodes");
        }
    }
}
