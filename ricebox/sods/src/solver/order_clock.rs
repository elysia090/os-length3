//! Least funded rank satisfying an unsigned order on two affine words.

/// Test ranks 0..count in order. A false want_less asks for lhs >= rhs.
pub(crate) fn first(lhs: [u64; 2], rhs: [u64; 2], count: u64, want_less: bool) -> Option<u64> {
    assert!(count <= 1 << 32);
    first_in_word(lhs, rhs, count, want_less, 64)
}

/// Count the same ordered hits in a funded prefix without locating each hit.
pub(crate) fn count(lhs: [u64; 2], rhs: [u64; 2], ranks: u64, want_less: bool) -> u64 {
    assert!(ranks <= 1 << 32);
    let less = less_count(lhs, rhs, ranks, 1u128 << 64) as u64;
    if want_less { less } else { ranks - less }
}

pub(crate) fn first_in_word(lhs: [u64; 2], rhs: [u64; 2], count: u64, want_less: bool, width: u32) -> Option<u64> {
    if count == 0 { return None; }
    if (lhs[0] < rhs[0]) == want_less { return Some(0); }
    if count == 1 || lhs == rhs || (lhs[1] == 0 && rhs[1] == 0) { return None; }
    let modulus = 1u128 << width;
    let has_match = |n: u64| {
        let less = less_count(lhs, rhs, n, modulus);
        if want_less { less != 0 } else { less < u128::from(n) }
    };
    if !has_match(count) { return None; }
    // Invariant: prefix lo has no hit, prefix hi has a hit. Prefix length
    // hi contains ranks 0..hi-1; no assumption about monotonicity of words.
    let (mut lo, mut hi) = (1, count);
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if has_match(mid) { hi = mid; } else { lo = mid; }
    }
    Some(hi - 1)
}

fn less_count(lhs: [u64; 2], rhs: [u64; 2], n: u64, m: u128) -> u128 {
    if n == 0 { return 0; }
    let n = u128::from(n);
    let [x, a] = lhs.map(u128::from);
    let [y, b] = rhs.map(u128::from);
    // Write X=M*qx+rx, Y=M*qy+ry. Then floor((X+M-Y)/M)
    // is qx-qy+(rx>=ry). Add M*i so the difference slope is
    // nonnegative and compensate by adding sum(i) back to the count.
    let fx = floors(n, m, a, x);
    let fy = floors(n, m, b, y);
    let diff = floors(n, m, a+m-b, x+m-y);
    fx + n*(n-1)/2 + n - fy - diff
}

// Sum floor((a*i+b)/m), i=0..n-1, by quotient stripping and
// Euclidean lattice transposition. Initial a,b < 2*m, m <= 2^64,
// n <= 2^32. After stripping, a*n+b < 2^97 and the next n does
// not increase. All other terms are nonnegative pieces of the original
// sum, which is < n*(n+1) for positive n (and fits u128).
fn floors(mut n: u128, mut m: u128, mut a: u128, mut b: u128) -> u128 {
    let mut sum = 0;
    loop {
        sum += n*(n-1)/2 * (a/m) + n*(b/m);
        a %= m;
        b %= m;
        let top = a*n+b;
        if top < m { return sum; }
        n = top/m;
        b = top%m;
        std::mem::swap(&mut m, &mut a);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exhaustive_small_words() {
        for width in 1..=3 {
            let m = 1u64 << width;
            for (lhs,rhs) in (0..m*m).flat_map(|x|
                (0..m*m).map(move |y| ([x%m,x/m],[y%m,y/m])))
            {
                let less = |k| ((lhs[0]+lhs[1]*k) & (m-1)) < ((rhs[0]+rhs[1]*k) & (m-1));
                for n in 0..=2*m+1 {
                    assert_eq!(less_count(lhs,rhs,n,u128::from(m)),
                        (0..n).filter(|&k| less(k)).count() as u128);
                    for want in [true,false] {
                        assert_eq!(first_in_word(lhs,rhs,n,want,width),
                            (0..n).find(|&k| less(k)==want),
                            "width={width} lhs={lhs:?} rhs={rhs:?} n={n} want={want}");
                    }
                }
            }
        }
    }

    #[test]
    fn full_funded_window_and_endpoints() {
        let n = 1u64 << 32;
        let late = [u64::MAX-(n-2),1];
        let early = [0,2];
        assert_eq!(first(late,early,n,true),Some(n-1));
        assert_eq!(first(late,early,n-1,true),None);
        assert_eq!(first(early,late,n,false),Some(n-1));
        assert_eq!(first(early,late,n-1,false),None);
        assert_eq!(first([0,u64::MAX],[0,u64::MAX],n,true),None);
        assert_eq!(first([0,u64::MAX],[0,u64::MAX],n,false),Some(0));
        assert_eq!(first([u64::MAX,1],[0,0],n,true),None);
        assert_eq!(first([u64::MAX,1],[1,2],n,true),Some(1));
        assert_eq!(first([u64::MAX,1],[1,2],1,true),None);
        assert_eq!(first([u64::MAX,1],[1,2],0,false),None);
    }

    #[test]
    fn independently_wrapping_full_width() {
        let mut state = 0x1234567890abcdefu64;
        let mut rand = || { state ^= state<<13; state ^= state>>7; state ^= state<<17; state };
        for _ in 0..4000 {
            let lhs = [rand(),rand()];
            let rhs = [rand(),rand()];
            let count = rand()%160;
            let less = |i| lhs[0].wrapping_add(lhs[1].wrapping_mul(i)) <
                rhs[0].wrapping_add(rhs[1].wrapping_mul(i));
            assert_eq!(less_count(lhs,rhs,count,1u128<<64),
                (0..count).filter(|&k| less(k)).count() as u128);
            for want in [true,false] {
                assert_eq!(first(lhs,rhs,count,want),(0..count).find(|&k| less(k)==want));
            }
        }
    }
}
