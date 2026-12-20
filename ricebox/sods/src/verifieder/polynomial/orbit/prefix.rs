//! For each outstanding guard, prove a quiet prefix. The shared walk
//! starts at the first rank that still needs an observation.
use super::{Clock, Divergence, Guard, Matrix, OrderTest, Row, TERMS, Test, dot};
use std::cell::{OnceCell, RefCell};

#[derive(Default)]
pub(super) struct Prefix {
    order: OnceCell<Option<Box<[Clock; 2]>>>,
    checked: RefCell<Option<Checked>>,
}

// Only this guard's observations are reused. A skipped interval still
// restores every register from the current input and the original matrix.
struct Checked {
    input: Row,
    start: u64,
    end: u64,
}

/// Each word of g A^i (x-y) obeys the same monic recurrence of order m.
/// Test actual words, never just the outcomes of comparisons.
pub(super) fn same_future<'a>(
    step: &Matrix,
    x: &[u64],
    y: &[u64],
    guards: impl Iterator<Item = &'a Guard> + Clone,
) -> bool {
    if x == y {
        return true;
    }
    let rows = guards.flat_map(|g| g.unit.clocks.iter().map(|c| &c.rows[0]));
    if rows.clone().any(|row| dot(row, x) != dot(row, y)) {
        return false;
    }
    let mut delta: Row = x.iter().zip(y).map(|(&a, &b)| a.wrapping_sub(b)).collect();
    let mut scratch = vec![0; x.len()];
    for _ in 1..x.len() {
        step.advance(&mut delta, &mut scratch);
        if rows.clone().any(|row| dot(row, &delta) != 0) {
            return false;
        }
    }
    true
}

impl Guard {
    pub(super) fn known_end(&self, step: &Matrix, x: &[u64], start: u64) -> u64 {
        let prior = self.prefix.checked.borrow();
        if let Some(p) = prior.as_ref()
            && p.start == start
            && same_future(step, x, &p.input, std::iter::once(self))
        {
            return p.end;
        }
        start
    }

    pub(super) fn remember(&self, x: &[u64], start: u64, end: u64) {
        if end - start > x.len() as u64 {
            self.prefix.checked.replace(Some(Checked { input: x.to_vec(), start, end }));
        }
    }

    // Within each parity the transfer is A². Its monic recurrence
    // extends m zero differences, both between words and between ranks.
    pub(super) fn fixed_bits_exclude(&self, step: &Matrix, x: &[u64]) -> bool {
        let mut phases = [[[0u64; 2]; 3]; 2];
        let mut v = x.to_vec();
        let mut tmp = vec![0; x.len()];
        for rank in 0..=x.len() {
            for (phase, words) in phases.iter_mut().enumerate() {
                if rank != 0 || phase != 0 {
                    step.advance(&mut v, &mut tmp);
                }
                let mut values = [0; 2];
                for (out, clock) in values.iter_mut().zip(&self.unit.clocks) {
                    *out = dot(&clock.rows[0], &v);
                }
                if let Test::Order(t) = self.unit.test {
                    if t.reverse {
                        values.swap(0, 1);
                    }
                    for v in &mut values {
                        *v ^= t.bias;
                    }
                }
                let [l, r] = values;
                for (word, value) in words.iter_mut().zip([l, r, l.wrapping_sub(r)]) {
                    if rank == 0 {
                        word[0] = value;
                    } else {
                        word[1] |= word[0] ^ value;
                    }
                }
            }
        }
        phases.into_iter().all(|mut words| {
            for word in &mut words {
                word[1] = u64::MAX.checked_shl(word[1].trailing_zeros()).unwrap_or(0);
            }
            match self.unit.test {
                Test::Zero(Divergence::Zero) => words[0][0] & !words[0][1] != 0,
                Test::Zero(Divergence::Nonzero) => false,
                Test::Order(test) => {
                    // For d = (l-r) mod M, three equivalent tests are
                    // l < r, l < d, and (M-1-r) < d. The last two keep
                    // correlated words precise even if both can wrap.
                    let [[l, a], [r, b], [d, c]] = words;
                    if test.want_less {
                        (l & !a) >= (r | b) || (l & !a).max(!(r | b)) >= (d | c)
                    } else {
                        (l | a) < (r & !b) || (l | a).min(!(r & !b)) < (d & !c)
                    }
                }
            }
        })
    }

    /// Extend the affine order rows only if the regular phase search
    /// failed. A nonzero residual never authorizes truncation.
    pub(super) fn quiet_order(&self, step: &Matrix, x: &[u64], count: u64) -> u64 {
        let Test::Order(test) = self.unit.test else { return 0 };
        let rows = self.prefix.order.get_or_init(|| {
            let pair = std::array::from_fn(|i| Clock::new(self.unit.clocks[i].rows[0].clone(), step, TERMS));
            pair.iter().all(|c| c.tail.is_empty()).then(|| Box::new(pair))
        });
        let Some(rows) = rows else { return 0 };
        let mut terms = [[0; 2]; TERMS];
        let mut n = 0;
        for (j, clock) in rows.iter().enumerate() {
            let len = clock.rows.len().min(count as usize);
            n = n.max(len);
            for (term, row) in terms.iter_mut().zip(&clock.rows[..len]) {
                term[j] = dot(row, x);
            }
        }
        quiet(test, &terms[..n], count)
    }
}

/// Normalize a quiet comparison to L >= R + strict. It suffices to keep
/// L <= MAX, R >= 0 and L - R >= strict on the whole prefix. Each binomial
/// weight is nonnegative and nondecreasing, so charge only adverse changes.
fn quiet(test: OrderTest, terms: &[[u64; 2]], count: u64) -> u64 {
    let left = usize::from(test.reverse == test.want_less);
    let l = terms[0][left] ^ test.bias;
    let r = terms[0][1 - left] ^ test.bias;
    let strict = u64::from(!test.want_less);
    let Some(gap) = l.checked_sub(r).and_then(|d| d.checked_sub(strict)) else { return 0 };
    let covers = |k: u64| {
        let mut room = [u64::MAX - l, r, gap];
        let mut choose = 1u64;
        for (j, term) in terms.iter().enumerate().skip(1) {
            let j = j as u64;
            if j > k {
                break;
            }
            let next = u128::from(choose) * u128::from(k + 1 - j) / u128::from(j);
            let Ok(weight) = u64::try_from(next) else { return false };
            choose = weight;
            let dl = i128::from(term[left] as i64);
            let dr = i128::from(term[1 - left] as i64);
            for (remaining, cost) in room.iter_mut().zip([dl, -dr, dr - dl]) {
                let Some(used) = choose.checked_mul(cost.max(0) as u64) else { return false };
                let Some(rest) = remaining.checked_sub(used) else { return false };
                *remaining = rest;
            }
        }
        true
    };
    if covers(count - 1) {
        return count;
    }
    // The certificate is monotone, even if the branch itself is not.
    let (mut lo, mut hi) = (0, count - 1);
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if covers(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    hi
}

#[cfg(test)]
mod tests {
    use super::*;

    // Unroll the original difference table modulo 2^64. Each proposed
    // silent prefix must be a subset of the actual silent prefix.
    #[test]
    fn order_certificate_is_conservative_across_wrap_and_reversal() {
        let mut seed = 13579u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for i in 0..4096 {
            let degree = 2 + (next() % 6) as usize;
            let mut terms = vec![[0; 2]; degree + 1];
            for term in &mut terms {
                for word in term {
                    let v = next();
                    *word = if i & 8 == 0 { (v % 31).wrapping_sub(15) } else { v };
                }
            }
            terms[0][0] = terms[0][0].wrapping_add((next() & 1) << 63);
            terms[0][1] = terms[0][1].wrapping_add((next() & 1) << 63);
            let test = OrderTest { bias: (i & 1) << 63, reverse: i & 2 != 0, want_less: i & 4 != 0 };
            let count = 1 + next() % 80;
            let end = quiet(test, &terms, count);
            assert!(end <= count);
            for _ in 0..end {
                assert!(!test.order(terms[0][0], terms[0][1]));
                for j in 0..degree {
                    for r in 0..2 {
                        terms[j][r] = terms[j][r].wrapping_add(terms[j + 1][r]);
                    }
                }
            }
        }
    }

    #[test]
    fn large_weights_and_opposite_extreme_slopes_never_wrap_the_bound() {
        let test = OrderTest { bias: 0, reverse: false, want_less: true };
        let mut terms = [[0; 2]; TERMS];
        terms[0][0] = u64::MAX;
        terms[31][1] = 1;
        let end = quiet(test, &terms, u32::MAX.into());
        let binomial = |n: u64| (1..=31u64).fold(1u128, |a, j| a * u128::from(n + 1 - j) / u128::from(j));
        assert!((31..100).contains(&end));
        assert!(binomial(end - 1) <= u128::from(u64::MAX));
        assert!(binomial(end) > u128::from(u64::MAX));
        terms[0] = [u64::MAX - 1, 0];
        terms[1] = [1 << 63, (1 << 63) - 1];
        assert_eq!(quiet(test, &terms, u32::MAX.into()), 1);
    }
}
