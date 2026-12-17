//! Least funded zero or nonzero of a Newton polynomial modulo 2^w.
//! The root search here supports degree at most three and 32-bit paid ranks.

/// Coefficients are rebased to the first funded rank and already clipped.
/// Before the first nonzero a_j every value is zero by triangularity;
/// at j the only possible term is a_j * binom(j,j) = a_j. This uses
/// no division in the coefficient ring, nor evaluation at unpaid ranks.
pub(super) fn first_nonzero(mut coefficients: impl Iterator<Item = u64>) -> Option<u64> {
    coefficients.position(|c| c != 0).map(|j| j as u64)
}

/// Search inclusive ranks for Σ a[j] binom(k,j) = 0 modulo 2^64.
pub(super) fn first_zero(a: [u64; 4], lo: u64, hi: u64) -> Option<u64> {
    assert!(hi <= u64::from(u32::MAX));
    solve(a, 64, lo, hi, &mut || {})
}

fn solve(a: [u64; 4], w: u32, lo: u64, hi: u64, visit: &mut impl FnMut()) -> Option<u64> {
    if lo > hi { return None; }
    let mask = u64::MAX >> (64-w);
    let [left, slope, second, third] = a.map(|x| x & mask);
    if second | third == 0 {
        visit();
        return linear(left, slope, w, lo, hi);
    }
    let [a, b, c, d] = [left, slope, second, third].map(u128::from);
    // 6 F(k) = 6a + 6bk + 3c k(k-1) + d k(k-1)(k-2). The
    // odd factor 3 is a unit, so the exact equivalent modulus is 2^(w+1).
    let p = [6*a, (6*b + 2*d).wrapping_sub(3*c), (3*c).wrapping_sub(3*d), d];
    search(p, w+1, 0, 1, lo, hi, visit)
}

/// Solve a + b k=0. Dividing out the full common power of two is
/// exact, after which an odd unit has a unique inverse. The low-bit
/// class is intersected with the paid interval without scanning laps.
fn linear(a: u64, b: u64, w: u32, lo: u64, hi: u64) -> Option<u64> {
    if b == 0 { return (a == 0).then_some(lo); }
    let shift = b.trailing_zeros();
    if a & ((1u64 << shift)-1) != 0 { return None; }
    let odd = b >> shift;
    // Every odd square is 1 modulo 8; each Newton step doubles the
    // number of correct bits. Five steps cover even a 64-bit modulus.
    let mut inverse = odd;
    for _ in 0..5 {
        inverse = inverse.wrapping_mul(2u64.wrapping_sub(odd.wrapping_mul(inverse)));
    }
    let mask = u64::MAX >> (64-(w-shift));
    let r = (a >> shift).wrapping_neg().wrapping_mul(inverse) & mask;
    let first = lo.checked_add(r.wrapping_sub(lo) & mask)?;
    (first <= hi).then_some(first)
}

fn search(
    mut p: [u128; 4], mut bits: u32, residue: u64, stride: u64,
    lo: u64, hi: u64, visit: &mut impl FnMut(),
) -> Option<u64> {
    // Least member of this low-bit residue class within the funded window.
    let first = lo + (residue.wrapping_sub(lo) & (stride-1));
    if first > hi { return None; }
    visit();
    let mask = (1u128 << bits) - 1;
    p = p.map(|c| c & mask);
    let content = p.iter().map(|c| c.trailing_zeros()).min().unwrap();
    if content >= bits { return Some(first); }
    bits -= content;
    p = p.map(|c| c >> content);

    let [a,b,c,d] = p;
    if hi - first < stride {
        let t = u128::from((first-residue) / stride);
        let value = d.wrapping_mul(t).wrapping_add(c).wrapping_mul(t)
            .wrapping_add(b).wrapping_mul(t).wrapping_add(a);
        return (value & ((1u128 << bits) - 1) == 0).then_some(first);
    }
    // An odd constant modulo two cannot have roots. For a root of
    // multiplicity m, every transformed coefficient above degree m has
    // strictly higher valuation than coefficient m, so dividing content
    // gives degree at most m modulo two. Multiplicities of the two parity
    // roots sum to at most the parent degree. Each rank depth consequently
    // has at most three branching nodes (and at most six children).
    let mut best = None;
    for e in 0..=1 {
        let (constant, linear, quadratic) = if e == 0 {
            (a,b,c)
        } else {
            (a+b+c+d, b+2*c+3*d, c+3*d)
        };
        if constant & 1 != 0 { continue; }
        let p = [constant, 2*linear, 4*quadratic, 8*d];
        if let Some(found) = search(p, bits, residue + e*stride, 2*stride,
            lo, best.map_or(hi, |prior| prior-1), visit)
        {
            if found == lo { return Some(lo); }
            best = Some(found);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(a: [u64;4], k: u64, w: u32) -> u64 {
        let k = u128::from(k);
        let two = k*k.saturating_sub(1)/2;
        let three = k*k.saturating_sub(1)*k.saturating_sub(2)/6;
        let n = u128::from(a[0]).wrapping_add(u128::from(a[1])*k)
            .wrapping_add(u128::from(a[2]).wrapping_mul(two))
            .wrapping_add(u128::from(a[3]).wrapping_mul(three));
        (n & ((1u128 << w)-1)) as u64
    }

    #[test]
    fn small_width_every_coefficient() {
        for w in 1..=3 {
            let m = 1u64 << w;
            for x in 0..m.pow(4) {
                let a = std::array::from_fn(|i| (x >> (i as u32*w)) & (m-1));
                for (lo,hi) in [(0,4*m+3),(1,2*m),(m/2,3*m),(2*m,2*m),(8,7)] {
                    let expected = (lo..=hi).find(|&k| value(a,k,w) == 0);
                    let mut visits = 0;
                    assert_eq!(solve(a,w,lo,hi,&mut || visits+=1),expected, "w={w} a={a:?} [{lo},{hi}]");
                    assert!(visits <= 1+6*32);
                }
            }
        }
    }

    #[test]
    fn first_nonzero_is_the_first_nonzero_funded_coefficient() {
        for w in 1..=3 {
            let m = 1u64 << w;
            for x in 0..m.pow(4) {
                let a = std::array::from_fn(|i| (x >> (i as u32*w)) & (m-1));
                for hi in [0,1,2,3,12] {
                    assert_eq!(first_nonzero(a.into_iter().take(hi as usize + 1)),
                        (0..=hi).find(|&k| value(a,k,w) != 0));
                }
            }
        }
        let mut inspected = 0;
        assert_eq!(first_nonzero([0,0,1u64 << 63,7].into_iter().inspect(|_| inspected += 1)), Some(2));
        assert_eq!(inspected,3);
    }

    #[test]
    fn linear_families_reduce_to_one_residue_at_every_word_width() {
        for w in 1..=6 {
            let modulus = 1u64 << w;
            for a in 0..modulus {
                for b in 0..modulus {
                    let p = [a,b,0,0];
                    for (lo, hi) in [(0,modulus),(1,2*modulus),(modulus+1,modulus+1)] {
                        let mut visits = 0;
                        assert_eq!(solve(p,w,lo,hi,&mut || visits+=1),
                            (lo..=hi).find(|&k| value(p,k,w)==0));
                        assert_eq!(visits, 1);
                    }
                }
            }
        }
        let high = 1u64<<63;
        let near = u64::from(u32::MAX);
        assert_eq!(first_zero([high,high,0,0],near-1,near),Some(near));
        assert_eq!(first_zero([1,high,0,0],near-1,near),None);
        assert_eq!(first_zero([u64::MAX,1,0,0],near-1,near),None);
    }

    #[test]
    fn huge_funded_windows_do_not_scan_ranks() {
        let hi = u64::from(u32::MAX);
        let r = hi - 123;
        let mut checked = 0;
        let root = |a, lo, high, visits: &mut usize| solve(a, 64, lo, high, &mut || *visits+=1);
        // k-r and (k-r)^2 both have only r as a root in a 32-bit window.
        assert_eq!(root([r.wrapping_neg(),1,0,0],0,hi,&mut checked),Some(r));
        assert_eq!(root([r*r,1u64.wrapping_sub(2*r),2,0],0,hi,&mut checked),Some(r));
        assert_eq!(root([r*r,1u64.wrapping_sub(2*r),2,0],r+1,hi,&mut checked),None);
        // k^3 has many roots, represented by one dyadic class.
        assert_eq!(root([0,1,6,6],1,hi,&mut checked),Some(1<<22));
        assert!(checked <= 4*(1+6*32));
        assert_eq!(first_zero([1,0,0,0],0,hi),None);
        assert_eq!(first_zero([0,0,0,0],hi-1,hi),Some(hi-1));
    }

    #[test]
    fn coefficients_at_full_precision_and_near_wrapped_rank() {
        let mut s = 1u64;
        let mut next = || { s ^= s<<13; s ^= s>>7; s ^= s<<17; s };
        for _ in 0..2000 {
            let mut a = std::array::from_fn(|_| next());
            let hi = next() & u64::from(u32::MAX);
            let lo = hi.saturating_sub(40);
            let forced = lo+(hi-lo)/2;
            a[0] = a[0].wrapping_sub(value(a,forced,64));
            assert_eq!(first_zero(a,lo,hi),(lo..=hi).find(|&k|value(a,k,64)==0));
        }
    }
}
