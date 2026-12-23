//! Area 5 of the coverage list: 2-adic roots of every polynomial family,
//! against direct evaluation, and the size of the search tree.
use super::*;

/// The Newton row of an integer polynomial given in the power basis.
fn row(power: &[u64]) -> Vec<u64> {
    let eval = |k: u64| power.iter().rev().fold(0u64, |y, &c| y.wrapping_mul(k).wrapping_add(c));
    let mut r: Vec<u64> = (0..power.len().max(1) as u64).map(eval).collect();
    for i in 1..r.len() {
        for j in (i..r.len()).rev() { r[j] = r[j].wrapping_sub(r[j - 1]); }
    }
    r
}

fn eval(power: &[u64], k: u64) -> u64 {
    power.iter().rev().fold(0u64, |y, &c| y.wrapping_mul(k).wrapping_add(c))
}

/// The coefficients of prod (X - a_i), lowest first.
fn from_roots(roots: &[u64]) -> Vec<u64> {
    roots.iter().fold(vec![1u64], |p, &a| {
        let mut q = vec![0u64; p.len() + 1];
        for (i, &c) in p.iter().enumerate() {
            q[i + 1] = q[i + 1].wrapping_add(c);
            q[i] = q[i].wrapping_sub(c.wrapping_mul(a));
        }
        q
    })
}

/// Every root below `hi` agrees with direct evaluation, at several windows.
fn agrees(power: &[u64], w: u32, hi: u64) {
    let m = u64::MAX >> (64 - w);
    let r = row(power);
    for lo in [0, 1, 3, hi / 2] {
        let direct = (lo..=hi).find(|&k| eval(power, k) & m == 0);
        assert_eq!(first_root(&r, w, lo, hi), direct, "{power:?} w={w} lo={lo}");
    }
}

/// Cosets found and splits taken, for one polynomial.
fn shape(power: &[u64], w: u32) -> (usize, usize) {
    SHAPE.with(|c| c.set((0, 0)));
    let (p, bits) = power_basis(&row(power), w);
    let mut out = Vec::new();
    roots_of(p, bits, &mut out);
    (out.len(), SHAPE.with(|c| c.get().0))
}

const WIDTHS: [u32; 10] = [1, 2, 3, 4, 5, 7, 8, 9, 12, 16];

#[test]
fn five_one_degenerate_constant_and_linear() {
    for w in WIDTHS {
        for k in [0, w - 1, w, w + 1] {
            agrees(&[1u64.checked_shl(k).unwrap_or(0)], w, 300);
        }
        for p in [vec![], vec![0], vec![1], vec![7], vec![3, 2], vec![4, 6], vec![5, 3], vec![12, 8]] {
            agrees(&p, w, 300);
        }
    }
}

#[test]
fn five_two_common_power_of_two_content() {
    for w in WIDTHS {
        for g in [1, w / 2, w - 1, w, w + 3] {
            let s = 1u64.checked_shl(g).unwrap_or(0);
            let p: Vec<u64> = from_roots(&[3, 10, 17]).iter().map(|c| c.wrapping_mul(s)).collect();
            agrees(&p, w, 300);
        }
    }
}

#[test]
fn five_three_simple_roots_lift_at_every_width() {
    for w in WIDTHS.into_iter().chain([31, 32, 33, 63, 64]) {
        for p in [from_roots(&[5, 6]), from_roots(&[200, 3, 0x55]), vec![u64::MAX - 40, 1]] {
            agrees(&p, w, 600);
        }
    }
}

#[test]
fn five_four_every_cubic_branch() {
    for w in WIDTHS {
        // Constant, linear, square and cube coefficients of every parity.
        for d in [0u64, 1, 2, 3] {
            for c in [0u64, 1, 2, 3] {
                for b in [0u64, 1, 6] {
                    for a in [1u64, 2, 4] {
                        agrees(&[d, c, b, a], w, 200);
                    }
                }
            }
        }
        // Cubic after trimming a zero leading coefficient.
        agrees(&[6, 1, 3, 2, 0, 0], w, 200);
    }
}

#[test]
fn five_five_a_full_repeated_root_is_one_coset() {
    for w in WIDTHS {
        for m in 2..=5 {
            let p = from_roots(&vec![37; m]);
            agrees(&p, w, 400);
            assert_eq!(shape(&p, w).0, 1, "(x-37)^{m} w={w}");
        }
    }
}

#[test]
fn five_six_close_roots_and_chained_jumps() {
    for w in WIDTHS {
        for k in 1..w.min(9) {
            agrees(&from_roots(&[21, 21 + (1 << k)]), w, 700);
            agrees(&from_roots(&[21, 21, 21 + (1 << k)]), w, 700);
            agrees(&from_roots(&[5, 5 + (1 << k), 5 + (2 << k), 5 + (3 << k)]), w, 700);
        }
    }
}

#[test]
fn five_eight_multiples_of_x_x_minus_one_to_the_w_change_nothing() {
    for w in [1u32, 2, 3, 4, 5, 6] {
        let base = from_roots(&[3, 9]);
        let pad = from_roots(&[0, 1].repeat(w as usize));
        for extra in [vec![1u64], vec![5, 2], vec![0, 0, 3]] {
            // base + (X(X-1))^w * extra: degree below, at and above 2w.
            let mut p = base.clone();
            let prod: Vec<u64> = {
                let mut q = vec![0u64; pad.len() + extra.len() - 1];
                for (i, &a) in pad.iter().enumerate() {
                    for (j, &b) in extra.iter().enumerate() { q[i + j] = q[i + j].wrapping_add(a.wrapping_mul(b)); }
                }
                q
            };
            p.resize(p.len().max(prod.len()), 0);
            for (i, c) in prod.iter().enumerate() { p[i] = p[i].wrapping_add(*c); }
            agrees(&p, w, 300);
            let m = u64::MAX >> (64 - w);
            for k in 0..300 { assert_eq!(eval(&p, k) & m == 0, eval(&base, k) & m == 0); }
        }
    }
}

#[test]
fn five_nine_cosets_and_splits_stay_within_the_degree() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed };
    for _ in 0..4000 {
        let d = 1 + (next() % 8) as usize;
        let roots: Vec<u64> = (0..d).map(|_| next() % 64).collect();
        let w = 1 + (next() % 24) as u32;
        let p = from_roots(&roots);
        let (cosets, splits) = shape(&p, w);
        assert!(cosets <= d, "{roots:?} w={w}: {cosets} cosets");
        // Leaves plus splits: the compact tree's 2d - 1 nodes.
        assert!(cosets + splits < 2 * d, "{roots:?} w={w}: {cosets} cosets, {splits} splits");
    }
}
