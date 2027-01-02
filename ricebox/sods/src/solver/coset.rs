//! Exact zeros of a phase polynomial modulo 2^w, as disjoint dyadic cosets.
//!
//! A guard observed at ranks k = 0, 1, 2, ... of one phase is a Newton row
//! r: f(k) = sum r_i C(k, i) mod 2^64. Multiplying by d! gives an integer
//! polynomial P with 2^64 | f(k) iff 2^(64 + v2(d!)) | P(k). Its zero set
//! is a finite union of cosets base + 2^bits Z, at most one per root
//! (counted with multiplicity) of P mod 2. The first funded rank is the
//! least coset element in the window. No rank is scanned.

/// A coset base + 2^bits Z with 0 <= base < 2^bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Coset {
    pub base: u128,
    pub bits: u32,
}

impl Coset {
    /// The least element at or after lo.
    fn first_from(self, lo: u128) -> u128 {
        lo + (self.base.wrapping_sub(lo) & mask(self.bits))
    }
}

/// Every phase supplies one Newton row, independent of the loop spelling.
pub(crate) fn first_in_phase(row: &[u64], hi: u64) -> Option<u64> {
    first_root(row, 64, 0, hi)
}

pub(crate) fn first_root(row: &[u64], w: u32, lo: u64, hi: u64) -> Option<u64> {
    if lo > hi { return None; }
    let (p, bits) = power_basis(row, w);
    if p.len() <= 2 {
        // a X + b = 0 mod 2^bits is one coset, or none, or all ranks.
        let (b, a) = (p.first().copied().unwrap_or(0), p.get(1).copied().unwrap_or(0));
        let v = a.trailing_zeros().min(bits);
        if b & mask(v) != 0 { return None; }
        let w = bits - v;
        let odd = a >> v.min(127);
        let mut inverse = 1u128;
        for _ in 0..7 { inverse = inverse.wrapping_mul(2u128.wrapping_sub(odd.wrapping_mul(inverse))); }
        let base = (b >> v.min(127)).wrapping_neg().wrapping_mul(inverse) & mask(w);
        let x = Coset { base, bits: w }.first_from(lo.into());
        return (x <= u128::from(hi)).then_some(x as u64);
    }
    let mut roots = Vec::new();
    roots_of(p, bits, &mut roots);
    roots.iter().map(|c| c.first_from(lo.into())).filter(|&x| x <= u128::from(hi)).min().map(|x| x as u64)
}

fn mask(bits: u32) -> u128 {
    if bits >= 128 { u128::MAX } else { (1 << bits) - 1 }
}

/// P = sum (d!/i!) r_i (X)_i in the power basis, modulo 2^(w + v2(d!)).
fn power_basis(row: &[u64], w: u32) -> (Vec<u128>, u32) {
    let narrow = |x: u64| u128::from(x) & mask(w);
    let Some(d) = row.iter().rposition(|&x| narrow(x) != 0) else { return (Vec::new(), w) };
    let bits = w + d as u32 - d.count_ones();
    let m = mask(bits);
    // Horner in the falling-factorial basis: P <- P * (X - i) + (d!/i!) r_i.
    let mut p = vec![narrow(row[d])];
    let mut scale = 1u128;
    for i in (0..d).rev() {
        scale = scale.wrapping_mul(i as u128 + 1);
        let shift = (i as u128).wrapping_neg();
        let mut next = vec![0u128; p.len() + 1];
        for (j, &c) in p.iter().enumerate() {
            next[j + 1] = next[j + 1].wrapping_add(c);
            next[j] = next[j].wrapping_add(c.wrapping_mul(shift));
        }
        next[0] = next[0].wrapping_add(scale.wrapping_mul(narrow(row[i])));
        p = next.into_iter().map(|c| c & m).collect();
    }
    (p, bits)
}

fn trim(p: &mut Vec<u128>) {
    while p.last() == Some(&0) { p.pop(); }
}

/// Divide out the common power of two. Returns the remaining precision.
fn normalize(p: &mut Vec<u128>, w: u32) -> u32 {
    let m = mask(w);
    let common = p.iter().map(|c| (c & m).trailing_zeros()).min().unwrap_or(128).min(w);
    for c in p.iter_mut() { *c = (*c & m) >> common.min(127); }
    if common == w { p.clear(); }
    trim(p);
    w - common
}

/// p(a + 2^b X) modulo 2^w.
fn substitute(p: &mut [u128], a: u128, b: u32, w: u32) {
    let m = mask(w);
    // Taylor shift by a, one synthetic division per coefficient.
    for i in (1..p.len()).rev() {
        for j in i..p.len() {
            p[j - 1] = p[j - 1].wrapping_add(a.wrapping_mul(p[j])) & m;
        }
    }
    for (i, c) in p.iter_mut().enumerate() {
        let s = (i as u64 * u64::from(b)).min(u64::from(w)) as u32;
        *c = if s >= w { 0 } else { (*c << s) & m };
    }
}

/// Value and derivative modulo 2^w.
fn jet(p: &[u128], x: u128, w: u32) -> (u128, u128) {
    let m = mask(w);
    p.iter().rev().fold((0, 0), |(y, d), &c| {
        ((y.wrapping_mul(x).wrapping_add(c)) & m, (d.wrapping_mul(x).wrapping_add(y)) & m)
    })
}

/// A simple root mod 2 lifts uniquely: Newton doubles the known bits.
fn lift(p: &[u128], mut x: u128, w: u32) -> u128 {
    let mut known = 1;
    while known < w {
        known = (2 * known).min(w);
        let (y, d) = jet(p, x, known);
        let mut inverse = 1u128;
        for _ in 0..7 { inverse = inverse.wrapping_mul(2u128.wrapping_sub(d.wrapping_mul(inverse))); }
        x = x.wrapping_sub(y.wrapping_mul(inverse)) & mask(known);
    }
    x & mask(w)
}

/// Append the zero set of p modulo 2^w, restricted to base + 2^bits X.
fn roots_of(p: Vec<u128>, w: u32, out: &mut Vec<Coset>) {
    let start = out.len();
    collect(p, w, 0, 0, out);
    merge_siblings(&mut out[start..].to_vec(), out, start);
}

/// Join two cosets that are the halves of one: a polynomial that vanishes
/// on both parities of a class without vanishing identically splits there.
fn merge_siblings(found: &mut Vec<Coset>, out: &mut Vec<Coset>, start: usize) {
    loop {
        let pair = (0..found.len()).flat_map(|i| (0..found.len()).map(move |j| (i, j))).find(|&(i, j)| {
            let (a, b) = (found[i], found[j]);
            a.bits == b.bits && a.bits > 0 && b.base == a.base + (1 << (a.bits - 1))
        });
        let Some((i, j)) = pair else { break };
        let joined = Coset { base: found[i].base, bits: found[i].bits - 1 };
        found.swap_remove(i.max(j));
        found.swap_remove(i.min(j));
        found.push(joined);
    }
    out.truncate(start);
    out.append(found);
}

#[cfg(test)]
thread_local! {
    /// Splits taken and dead branches met, for the size bound tests.
    static SHAPE: core::cell::Cell<(usize, usize)> = const { core::cell::Cell::new((0, 0)) };
}

fn collect(mut p: Vec<u128>, mut w: u32, mut base: u128, mut bits: u32, out: &mut Vec<Coset>) {
    loop {
        w = normalize(&mut p, w);
        if w == 0 || p.is_empty() {
            out.push(Coset { base, bits });
            return;
        }
        let even = p[0] & 1 == 0;
        let odd = jet(&p, 1, 1).0 == 0;
        let a = match (even, odd) {
            (false, false) => {
                #[cfg(test)]
                SHAPE.with(|c| c.set((c.get().0, c.get().1 + 1)));
                return;
            }
            (true, true) => {
                #[cfg(test)]
                SHAPE.with(|c| c.set((c.get().0 + 1, c.get().1)));
                let mut left = p.clone();
                substitute(&mut left, 0, 1, w);
                collect(left, w, base, bits + 1, out);
                base += 1 << bits;
                bits += 1;
                substitute(&mut p, 1, 1, w);
                continue;
            }
            (_, odd) => u128::from(odd),
        };
        if jet(&p, a, 1).1 & 1 != 0 {
            let x = lift(&p, a, w);
            out.push(Coset { base: base + (x << bits), bits: bits + w });
            return;
        }
        // A repeated root mod 2: one more bit, and the content grows.
        base += a << bits;
        bits += 1;
        substitute(&mut p, a, 1, w);
    }
}

#[cfg(test)]
#[path = "../../test/unit/solver/coset.rs"]
mod families;

#[cfg(test)]
mod tests {
    use super::*;

    // Evaluate a Newton row at k by k Pascal additions.
    fn value<const N: usize>(row: [u64; N], k: u64, w: u32) -> u64 {
        let mut cur = row;
        for _ in 0..k {
            for i in 1..N { cur[i - 1] = cur[i - 1].wrapping_add(cur[i]); }
        }
        cur[0] & (u64::MAX >> (64 - w))
    }

    #[test]
    fn small_widths_match_brute_force() {
        for w in 1..=3 {
            let m = 1u64 << w;
            for x in 0..m.pow(4) {
                let a: [u64; 4] = std::array::from_fn(|i| (x >> (i as u32 * w)) & (m - 1));
                for (lo, hi) in [(0, 0), (0, 3), (1, 12), (5, 40)] {
                    assert_eq!(first_root(&a, w, lo, hi), (lo..=hi).find(|&k| value(a, k, w) == 0), "{a:?} w={w}");
                }
            }
        }
    }

    #[test]
    fn huge_windows_do_not_scan_ranks() {
        let hi = u64::from(u32::MAX);
        let r = hi - 123;
        assert_eq!(first_root(&[r.wrapping_neg(), 1], 64, 0, hi), Some(r));
        // (k - r)^2 = k^2 - (2r - 1) k + r^2 - r ... in the Newton basis.
        assert_eq!(first_root(&[r * r, 1u64.wrapping_sub(2 * r), 2], 64, 0, hi), Some(r));
        assert_eq!(first_root(&[r * r, 1u64.wrapping_sub(2 * r), 2], 64, r + 1, hi), None);
        // k^3 has many roots, one dyadic class.
        assert_eq!(first_root(&[0, 1, 6, 6], 64, 1, hi), Some(1 << 22));
        assert_eq!(first_root(&[1], 64, 0, hi), None);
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
        for len in 1..=32 {
            for j in 0..64 {
                let mut row: Vec<_> = (0..len).map(|_| next() << j).collect();
                let mut cur = row.clone();
                let samples: Vec<_> = (0..128)
                    .map(|_| {
                        let value = cur[0];
                        for i in 1..len { cur[i - 1] = cur[i - 1].wrapping_add(cur[i]); }
                        value
                    })
                    .collect();
                let target = samples[(next() % 128) as usize];
                row[0] = row[0].wrapping_sub(target);
                for hi in [0, 7, 127] {
                    let wanted = samples[..=hi].iter().position(|x| *x == target);
                    assert_eq!(first_in_phase(&row, hi as u64), wanted.map(|i| i as u64));
                }
            }
        }
    }

    #[test]
    fn a_root_of_high_multiplicity_is_one_coset() {
        for degree in 2..=16u32 {
            // (k - c)^degree in the power basis, converted by sampling.
            let c = 0x7fed_cba9u64;
            let f = |k: u64| k.wrapping_sub(c).wrapping_pow(degree);
            let mut row: Vec<u64> = (0..=u64::from(degree)).map(f).collect();
            for i in 1..row.len() {
                for j in (i..row.len()).rev() { row[j] = row[j].wrapping_sub(row[j - 1]); }
            }
            let mut roots = Vec::new();
            let (p, bits) = power_basis(&row, 64);
            roots_of(p, bits, &mut roots);
            assert_eq!(roots.len(), 1);
            assert_eq!(first_in_phase(&row, u64::MAX), Some(c & (u64::MAX >> (64 - 64u32.div_ceil(degree)))));
        }
    }
}
