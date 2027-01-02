//! Least funded rank satisfying an unsigned order on two words: affine
//! words by lattice counting, polynomial words by monotone pieces.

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

/// Words given by Newton rows: w(j) = sum c_i C(j, i) mod 2^64. Each row
/// is lifted to an integer polynomial, exact in i128. The window splits
/// where either word wraps or where the difference or a word turns;
/// inside a piece the order is monotone and a binary search finds its
/// first hit. Err means only a direct read can decide.
pub(crate) fn first_polynomial(lhs: &[u64], rhs: &[u64], count: u64, want_less: bool) -> Result<Option<u64>, ()> {
    const PIECES: usize = 256;
    let lift = |row: &[u64]| row.iter().map(|&c| i128::from(c as i64)).collect::<Vec<_>>();
    let (p, q) = (lift(lhs), lift(rhs));
    let n = p.len().max(q.len());
    let d: Vec<i128> = (0..n).map(|i| p.get(i).unwrap_or(&0) - q.get(i).unwrap_or(&0)).collect();
    let at = |c: &[i128], j: u64| newton(c, j).ok_or(());
    let wraps = |c: &[i128], j: u64| at(c, j).map(|v| v >> 64);
    let hit = |j: u64| -> Result<bool, ()> {
        let (x, y) = (at(&p, j)?, at(&q, j)?);
        Ok(((x as u64) < (y as u64)) == want_less)
    };
    // Every point where a word, or their difference, changes direction.
    let mut turns = Vec::new();
    for c in [&p, &q, &d] {
        turns.extend(sign_changes(&difference(c), 0, count)?);
    }
    turns.sort_unstable();
    let mut s = 0;
    for _ in 0..PIECES {
        if s >= count { return Ok(None); }
        if hit(s)? { return Ok(Some(s)); }
        // The piece ends at the next turn or the next wrap of either word.
        let mut end = turns.iter().copied().find(|&t| t > s).unwrap_or(count).min(count);
        for c in [&p, &q] {
            let k = wraps(c, s)?;
            end = end.min(first_from(s + 1, end, |j| Ok(wraps(c, j)? != k))?.unwrap_or(end));
        }
        // One wrap count per word and a monotone difference: the order
        // flips at most once in [s, end).
        if let Some(j) = first_from(s + 1, end, hit)? { return Ok(Some(j)); }
        s = end;
    }
    Err(())
}

/// sum c_i C(j, i), or None if it leaves i128.
fn newton(c: &[i128], j: u64) -> Option<i128> {
    let mut sum = 0i128;
    let mut binomial = 1i128;
    for (i, &a) in c.iter().enumerate() {
        if i > 0 {
            binomial = binomial.checked_mul(i128::from(j) - (i as i128 - 1))? / i as i128;
        }
        if binomial == 0 { break; }
        sum = sum.checked_add(a.checked_mul(binomial)?)?;
    }
    Some(sum)
}

/// The Newton row of w(j + 1) - w(j).
fn difference(c: &[i128]) -> Vec<i128> {
    c.iter().skip(1).copied().collect()
}

/// Every j in (lo, hi) where sign(w(j)) differs from sign(w(j - 1)).
fn sign_changes(c: &[i128], lo: u64, hi: u64) -> Result<Vec<u64>, ()> {
    let sign = |j: u64| newton(c, j).map(i128::signum).ok_or(());
    if c.iter().skip(1).all(|&a| a == 0) || hi <= lo + 1 { return Ok(Vec::new()); }
    // w is monotone between consecutive turns of its own difference.
    let mut bounds = vec![lo];
    bounds.extend(sign_changes(&difference(c), lo, hi)?);
    bounds.push(hi);
    let mut out = Vec::new();
    for pair in bounds.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let mut from = a;
        // A monotone piece crosses each sign at most once each way.
        for _ in 0..2 {
            let start = sign(from)?;
            // Monotone on [a, b] inclusive: a change may land on b.
            match first_from(from + 1, (b + 1).min(hi), |j| Ok(sign(j)? != start))? {
                Some(j) => { out.push(j); from = j; }
                None => break,
            }
        }
    }
    Ok(out)
}

/// The least j in [lo, hi) with f(j), when f is monotone false-then-true.
fn first_from(lo: u64, hi: u64, f: impl Fn(u64) -> Result<bool, ()>) -> Result<Option<u64>, ()> {
    if lo >= hi || !f(hi - 1)? { return Ok(None); }
    let (mut a, mut b) = (lo, hi - 1);
    while a < b {
        let m = a + (b - a) / 2;
        if f(m)? { b = m; } else { a = m + 1; }
    }
    Ok(Some(a))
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

    #[test]
    fn polynomial_words_match_a_direct_walk() {
        let mut state = 0x9e3779b97f4a7c15u64;
        let mut rand = || { state ^= state<<13; state ^= state>>7; state ^= state<<17; state };
        let word = |c: &[u64], j: u64| {
            let mut sum = 0u64;
            let mut b = 1u128;
            for (i, &a) in c.iter().enumerate() {
                if i > 0 { b = if j + 1 < i as u64 { 0 } else { b * u128::from(j + 1 - i as u64) / i as u128 }; }
                sum = sum.wrapping_add(a.wrapping_mul(b as u64));
            }
            sum
        };
        for round in 0..3000 {
            let small = |r: u64| ((r % 2001) as i64 - 1000) as u64;
            let pick = |r: u64| if round % 3 == 0 { r } else { small(r) };
            let lhs: Vec<u64> = (0..1 + round % 4).map(|_| pick(rand())).collect();
            let rhs: Vec<u64> = (0..1 + (round / 4) % 3).map(|_| pick(rand())).collect();
            let count = rand() % 300;
            for want in [true, false] {
                let expect = (0..count).find(|&j| (word(&lhs, j) < word(&rhs, j)) == want);
                if let Ok(found) = first_polynomial(&lhs, &rhs, count, want) {
                    assert_eq!(found, expect, "lhs={lhs:?} rhs={rhs:?} count={count} want={want}");
                }
            }
        }
        // A square crossing a bound far away: (a + j)^2 < b.
        let a = 3u64;
        let square = [a * a, 2 * a + 1, 2];
        let bound = [1u64 << 40];
        let first = first_polynomial(&square, &bound, 1 << 32, false).unwrap().unwrap();
        assert!((a + first) * (a + first) >= 1 << 40 && (a + first - 1) * (a + first - 1) < 1 << 40);
    }
}
