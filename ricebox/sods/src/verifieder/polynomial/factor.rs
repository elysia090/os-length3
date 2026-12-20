//! Reduce a Newton row to a small polynomial with exactly the same zeros.
//! Coefficients are low first. At most 32 differences of 64-bit values need
//! 64 + v2(31!) = 90 bits. Wrapping u128 arithmetic preserves every low bit.
use super::newton_clock::mask;

/// Multiply by d! in the falling-factorial basis, then strip common content.
pub(super) fn prepare(row: &[u64], width: u32) -> (Vec<u128>, u32) {
    let Some(d) = row.iter().rposition(|&x| x != 0) else { return (vec![0], 0) };
    debug_assert!(d < 32 && width <= 64);
    let bits = width + d as u32 - d.count_ones();
    let mut product = 1u128;
    let mut p = vec![0; d + 1];
    for i in (0..=d).rev() {
        p[i] = product.wrapping_mul(u128::from(row[i])) & mask(bits);
        product = product.wrapping_mul(i as u128);
    }
    let common = p.iter().map(|a| a.trailing_zeros()).min().unwrap().min(bits);
    for a in &mut p {
        *a >>= common;
    }
    (p, bits - common)
}

// At parity e only (x)_0 and (x)_1 can contribute.
fn parity(p: &[u128], e: u128) -> u128 {
    (p[0] ^ (e & p.get(1).copied().unwrap_or(0))) & 1
}

// Exact division by X-e over F2 using X (X)_i = (X)_{i+1} + i (X)_i.
fn divide_root(p: &mut Vec<u128>, e: u128) {
    let mut carry = p.pop().unwrap();
    for (i, a) in p.iter_mut().enumerate().rev() {
        let old = *a;
        *a = carry;
        carry = old ^ (((i as u128 ^ e) & 1) & carry);
    }
    debug_assert_eq!(carry, 0);
    if p.is_empty() {
        p.push(0);
    }
}

/// q stores the lower coefficients of a monic polynomial in the power basis.
/// v inverts the complementary factor modulo q at the preceding precision.
struct Factor {
    q: Vec<u128>,
    v: Vec<u128>,
}

impl Factor {
    fn start(p: &[u128]) -> Self {
        let mut unit: Vec<_> = p.iter().map(|a| a & 1).collect();
        let mut roots = Vec::new();
        while unit.len() > 1 {
            let e = unit[0];
            if parity(&unit, e) != 0 {
                break;
            }
            roots.push(e);
            divide_root(&mut unit, e);
        }
        // Maintain 1 - unit*v = q*r while adjoining the roots one at a time.
        let mut r = vec![0; unit.len()];
        r[0] = 1;
        let mut q = vec![1];
        let mut v = vec![0; roots.len()];
        for e in roots {
            if parity(&r, e) == 1 {
                for (x, y) in v.iter_mut().zip(&q) {
                    *x ^= *y;
                }
                for (x, y) in r.iter_mut().zip(&unit) {
                    *x ^= *y;
                }
            }
            divide_root(&mut r, e);
            r.resize(unit.len(), 0);
            q.push(0);
            for i in (1..q.len()).rev() {
                q[i] = q[i - 1] ^ (e & q[i]);
            }
            q[0] &= e;
        }
        q.pop();
        Self { q, v }
    }

    /// One descending sweep gives p = q² h + q u + error.
    fn remainders(&self, p: &[u128]) -> (Vec<u128>, Vec<u128>) {
        let mut error = vec![0; self.q.len()];
        let mut u = error.clone();
        for (i, &a) in p.iter().enumerate().rev() {
            let carry = self.step(&mut error, i as u128, a);
            self.step(&mut u, i as u128, carry);
        }
        (error, u)
    }

    // r <- ((X-i)r + a) mod q. Return the coefficient cancelled by q.
    fn step(&self, r: &mut [u128], i: u128, a: u128) -> u128 {
        let carry = r[r.len() - 1];
        for j in (0..r.len()).rev() {
            let lower = if j == 0 { a } else { r[j - 1] };
            r[j] = lower.wrapping_sub(i.wrapping_mul(r[j])).wrapping_sub(carry.wrapping_mul(self.q[j]));
        }
        carry
    }

    fn mul(&self, a: &[u128], b: &[u128]) -> Vec<u128> {
        let mut product = vec![0; self.q.len()];
        for &coefficient in a.iter().rev() {
            self.step(&mut product, 0, 0);
            for (x, &y) in product.iter_mut().zip(b) {
                *x = x.wrapping_add(coefficient.wrapping_mul(y));
            }
        }
        product
    }

    fn lift(&mut self, p: &[u128], bits: u32) {
        let mut known = 1;
        while known < bits {
            let next = bits.min(2 * known);
            let (error, u) = self.remainders(p);
            debug_assert!(error.iter().all(|a| a & mask(known) == 0));
            // One inverse correction suffices for the next increment.
            let mut correction = self.mul(&u, &self.v);
            for x in &mut correction {
                *x = x.wrapping_neg();
            }
            correction[0] = correction[0].wrapping_add(2);
            self.v = self.mul(&self.v, &correction);
            // The error already contains 2^known, so keep that scale.
            let delta = self.mul(&error, &self.v);
            for (a, b) in self.q.iter_mut().zip(delta) {
                *a = a.wrapping_add(b) & mask(next);
            }
            known = next;
        }
    }

    // Check divisibility and both parities independently of the inverse.
    fn valid(&self, p: &[u128], bits: u32) -> bool {
        if self.q.is_empty() {
            return parity(p, 0) == 1 && parity(p, 1) == 1;
        }
        let (error, u) = self.remainders(p);
        if error.iter().any(|a| a & mask(bits) != 0) {
            return false;
        }
        let at_zero = self.q[0] & 1;
        let at_one = self.q.iter().fold(1, |acc, a| acc ^ a) & 1;
        (if at_zero == 0 { u[0] & 1 } else { parity(p, 0) }) == 1
            && (if at_one == 0 { u.iter().fold(0, |acc, a| acc ^ a) & 1 } else { parity(p, 1) }) == 1
    }
}

/// A checked monic divisor whose quotient is odd at every integer.
pub(super) fn reduce(p: &[u128], bits: u32) -> Option<Vec<u128>> {
    let mut factor = Factor::start(p);
    if !factor.q.is_empty() {
        factor.lift(p, bits);
    }
    if !factor.valid(p, bits) {
        return None;
    }
    factor.q.push(1);
    Some(factor.q)
}
