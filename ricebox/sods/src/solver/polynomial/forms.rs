//! Sparse integer polynomials in the incoming registers, modulo 2^64.
//! Each key holds the exponent of each register. Only reachable monomials
//! become coordinates. An infinite closure never becomes a checked cut.
use super::InlineBuf;
use crate::arch::x86::decode::Operand;

pub(super) const CAPACITY: usize = 160;
pub(super) type Key = [u8; 16];
pub(super) const ONE: Key = [0; 16];

pub(super) fn variable(r: usize) -> Key {
    let mut key = ONE;
    key[r] = 1;
    key
}

pub(super) fn value(key: &Key, state: &[u64; 16]) -> u64 {
    if *key == ONE {
        return 1;
    }
    key.iter().zip(state).fold(1, |p, (&n, &x)| if n == 0 { p } else { p.wrapping_mul(x.wrapping_pow(n.into())) })
}

#[derive(Clone, Default)]
pub(super) struct Form(pub(super) InlineBuf<(Key, u64), 2>);

impl PartialEq for Form {
    fn eq(&self, rhs: &Self) -> bool {
        self.0.as_slice() == rhs.0.as_slice()
    }
}
impl Eq for Form {}

impl Form {
    pub(super) fn single(key: Key, c: u64) -> Self {
        let mut f = Self::default();
        f.add(key, c);
        f
    }
    pub(super) fn variable(r: usize) -> Self {
        Self::single(variable(r), 1)
    }
    pub(super) fn read(value: Operand, state: &[Self; 16]) -> Self {
        match value {
            Operand::Register(r) => state[usize::from(r.index)].clone(),
            Operand::Immediate(v) => Self::single(ONE, v),
            Operand::Memory(_) => unreachable!("the solver has no loads"),
        }
    }
    pub(super) fn add(&mut self, key: Key, c: u64) {
        if c == 0 {
            return;
        }
        match self.0.binary_search_by_key(&key, |term| term.0) {
            Ok(i) => {
                let next = self.0[i].1.wrapping_add(c);
                if next == 0 {
                    self.0.remove(i);
                } else {
                    self.0[i].1 = next;
                }
            }
            Err(i) => self.0.insert(i, (key, c)),
        }
    }
    pub(super) fn update(&mut self, rhs: &Self, subtract: bool) {
        for &(key, c) in rhs.0.iter() {
            self.add(key, if subtract { c.wrapping_neg() } else { c });
        }
    }
    pub(super) fn scale(&self, c: u64) -> Self {
        let mut out = Self::default();
        for &(key, a) in self.0.iter() {
            out.add(key, a.wrapping_mul(c));
        }
        out
    }
    pub(super) fn multiply(&self, rhs: &Self) -> Option<Self> {
        let mut out = Self::default();
        for (k, a) in self.0.iter() {
            for (l, b) in rhs.0.iter() {
                let coeff = a.wrapping_mul(*b);
                if coeff == 0 {
                    continue;
                }
                let mut key = *k;
                for (n, m) in key.iter_mut().zip(l) {
                    *n = n.checked_add(*m)?;
                }
                out.add(key, coeff);
                if out.0.len() > CAPACITY {
                    return None;
                }
            }
        }
        Some(out)
    }
    pub(super) fn substitute(key: &Key, transfer: &[Self; 16]) -> Option<Self> {
        let mut result = Self::single(ONE, 1);
        for (&exp, f) in key.iter().zip(transfer) {
            if exp == 0 {
                continue;
            }
            let mut power = f.clone();
            let mut n = exp;
            loop {
                if n & 1 != 0 {
                    result = result.multiply(&power)?;
                }
                n >>= 1;
                if n == 0 {
                    break;
                }
                power = power.multiply(&power)?;
            }
        }
        Some(result)
    }
    pub(super) fn after(&self, transfer: &[Self; 16]) -> Option<Self> {
        let mut out = Self::default();
        for (key, c) in self.0.iter() {
            out.update(&Self::substitute(key, transfer)?.scale(*c), false);
            if out.0.len() > CAPACITY {
                return None;
            }
        }
        Some(out)
    }
    pub(super) fn constant(&self) -> Option<u64> {
        match self.0.as_slice() {
            [] => Some(0),
            [(ONE, word)] => Some(*word),
            _ => None,
        }
    }
    pub(super) fn is_variable(&self, r: usize) -> bool {
        self.0.as_slice() == [(variable(r), 1)]
    }
    pub(super) fn value(&self, state: &[u64; 16]) -> u64 {
        self.0.iter().fold(0u64, |acc, (key, c)| acc.wrapping_add(c.wrapping_mul(value(key, state))))
    }
}
