//! A coordinate disjoint from the guard and the other updates need not
//! be polynomial. Close its own transfer under repetition. Never discard
//! a dependency merely because the destination is absent from a guard.
use super::{Alu, Cpu, Register, Op as Effect, Operand, Step, Width};
use crate::arch::x86::CF;

/// An isolated bitwise prefix and a whole lap use the same affine bit map.
#[derive(Clone, Copy)]
pub(super) struct Bits {
    keep: u64,
    flip: u64,
}

impl Bits {
    pub(super) fn identity(w: Width) -> Self { Self { keep: w.mask(), flip: 0 } }

    pub(super) fn append(&mut self, op: Alu, width: Width, value: u64, count: u32) {
        let x = value & width.mask();
        match op {
            Alu::And => { self.keep &= x; self.flip &= x; }
            Alu::Or => { self.keep &= !x; self.flip |= x; }
            Alu::Xor => if count & 1 != 0 { self.flip ^= x; },
            _ => unreachable!(),
        }
    }

    pub(super) fn apply(self, x: u64, n: u32) -> u64 {
        let change = if n & 1 == 0 { self.flip & !self.keep } else { self.flip };
        (x & self.keep) ^ change
    }
}

pub(super) enum Independent {
    Bits { dst: Register, width: Width, map: Bits },
    Carry { effect: Effect, count: u32 },
    Linear(Box<Gf2Lap>),
    Cyclic(Box<Cyclic>),
}

impl Independent {
    pub(super) fn handles(effect: Effect) -> bool {
        matches!(
            effect,
            Effect::Arithmetic(Alu::Adc | Alu::Sbb, ..)
                | Effect::Arithmetic(Alu::And | Alu::Or | Alu::Xor, _, _, Operand::Immediate(_))
        )
    }

    pub(super) fn collect(
        steps: &[Step], written: u16, projected: u16, group: Option<Gf2>, cyclic: Option<Cyclic>,
    ) -> Option<Vec<Self>> {
        let members = group.as_ref().map_or(0u16, |g| g.members.iter().fold(0, |m, &r| m | 1 << r))
            | cyclic.as_ref().map_or(0, |c| c.members);
        let isolated = |effect: Effect| {
            Self::handles(effect)
                && effect.registers() & members == 0
                && !matches!(effect, Effect::Arithmetic(_,_,r,_) if projected & (1<<r.index) != 0)
        };
        let mut parts = Vec::new();
        if let Some(mut g) = group {
            for s in steps { g.step(s.effect); }
            parts.push(Self::Linear(Box::new(Gf2Lap::new(g))));
        }
        if let Some(c) = cyclic { parts.push(Self::Cyclic(Box::new(c))); }
        let mut separate = 0u16;
        let mut carry = false;
        for step in steps.iter().filter(|s| isolated(s.effect)) {
            let Effect::Arithmetic(op, width, dst, src) = step.effect else { unreachable!() };
            separate |= 1 << dst.index;
            if matches!(op, Alu::Adc | Alu::Sbb) {
                if carry || matches!(src, Operand::Register(r) if r != dst && written & (1 << r.index) != 0) {
                    return None;
                }
                carry = true;
                parts.push(Self::Carry { effect: step.effect, count: step.count });
                continue;
            }
            let Operand::Immediate(x) = src else { return None };
            let i = parts.iter().position(|p| matches!(p, Self::Bits {dst: r, ..} if *r == dst)).unwrap_or_else(
                || {
                    parts.push(Self::Bits { dst, width, map: Bits::identity(width) });
                    parts.len() - 1
                },
            );
            let Self::Bits { width: w, map, .. } = &mut parts[i] else { unreachable!() };
            if *w != width { return None; }
            map.append(op, width, x, step.count);
        }
        if separate == 0 {
            return Some(parts);
        }
        for step in steps {
            let e = step.effect;
            if !matches!(e, Effect::Arithmetic(Alu::Adc | Alu::Sbb, ..))
                && carry
                && e.written_arithmetic_flags() & CF != 0
            {
                return None;
            }
            if isolated(e) {
                continue;
            }
            if e.registers() & separate != 0 {
                return None;
            }
        }
        Some(parts)
    }

    /// Whether `advance` can run these laps from this state.
    pub(super) fn ready(&self, cpu: &Cpu, laps: u32) -> bool {
        match self { Self::Cyclic(c) => c.ready(&cpu.registers, laps), _ => true }
    }

    pub(super) fn advance(&self, cpu: &mut Cpu, laps: u32) {
        match *self {
            // f(x) = (x & keep) ^ flip. Overwritten bits keep the final
            // assignment. Toggled bits cancel in pairs.
            Self::Bits { dst, width, map } => {
                cpu.write(dst, width, map.apply(cpu.read(dst, width), laps));
            }
            Self::Carry { effect, count } => {
                // Covered operations are bounded by the paid u32 grant.
                effect.apply_run(cpu, 0, count * laps);
            }
            Self::Linear(ref lap) => lap.advance(cpu, laps),
            Self::Cyclic(ref c) => c.advance(cpu, laps),
        }
    }
}

/// Registers that only xor, shift, rotate, move and mask one another
/// form an affine map over GF(2). Bits of the group's lap input, then a
/// constant one, index every row.
#[derive(Clone)]
pub(super) struct Gf2 {
    pub(super) members: Vec<usize>,
    rows: Vec<Vec<u64>>,
}

impl Gf2 {
    fn width(&self) -> usize { self.members.len() * 64 + 1 }
    fn words(&self) -> usize { self.width().div_ceil(64) }
    fn unit(&self, bit: usize) -> Vec<u64> {
        let mut row = vec![0; self.words()];
        row[bit / 64] |= 1 << (bit % 64);
        row
    }
    fn slot(&self, r: Register) -> Option<usize> {
        self.members.iter().position(|&m| m == usize::from(r.index))
    }

    /// The group of a lap, if every step touching it is such an operation
    /// and no flag it writes is read before another step replaces it.
    pub(super) fn of(steps: &[Step]) -> Option<Self> {
        use crate::arch::x86::decode::Shift as S;
        let linear = |e: Effect| match e {
            Effect::Move(w, _, Operand::Register(_)) | Effect::Shift(S::Left | S::Right | S::Arithmetic | S::RotateLeft | S::RotateRight, w, ..)
            | Effect::Arithmetic(Alu::Xor, w, _, _) | Effect::Arithmetic(Alu::And | Alu::Or, w, _, Operand::Immediate(_)) =>
                matches!(w, Width::Dword | Width::Qword),
            _ => false,
        };
        let mut group = steps.iter().filter(|s| matches!(s.effect, Effect::Shift(..)))
            .fold(0u16, |m, s| m | s.effect.registers());
        if group == 0 { return None; }
        loop {
            let grown = steps.iter().filter(|s| s.effect.registers() & group != 0)
                .fold(group, |m, s| m | s.effect.registers());
            if grown == group { break; }
            group = grown;
        }
        let touching: Vec<&Step> = steps.iter().filter(|s| s.effect.registers() & group != 0).collect();
        if touching.iter().any(|s| !linear(s.effect) || s.count != 1) { return None; }
        // Flags written inside the group are dead: replaced before a read.
        let mut stale = 0u64;
        for s in steps.iter().chain(steps) {
            let reads = s.effect.read_flags();
            if reads & stale != 0 { return None; }
            let written = s.effect.written_arithmetic_flags();
            if s.effect.registers() & group != 0 { stale |= written; } else { stale &= !written; }
        }
        let members: Vec<usize> = (0..16).filter(|i| group & (1 << i) != 0).collect();
        let mut g = Self { members, rows: Vec::new() };
        g.rows = (0..g.width()).map(|b| g.unit(b)).collect();
        Some(g)
    }

    /// Apply one step to the prefix map. Steps outside the group pass.
    pub(super) fn step(&mut self, e: Effect) {
        use crate::arch::x86::decode::Shift as S;
        let constant = self.width() - 1;
        let (w, d) = match e {
            Effect::Move(w, d, _) | Effect::Shift(_, w, d, _) | Effect::Arithmetic(_, w, d, _) => (w, d),
            _ => return,
        };
        let Some(at) = self.slot(d) else { return };
        let bits = if w == Width::Dword { 32 } else { 64 };
        let old: Vec<Vec<u64>> = self.rows[at * 64..at * 64 + 64].to_vec();
        let zero = vec![0u64; self.words()];
        let source = |r: Register| -> Vec<Vec<u64>> {
            let i = self.slot(r).unwrap();
            self.rows[i * 64..i * 64 + 64].to_vec()
        };
        let mut new: Vec<Vec<u64>> = match e {
            Effect::Move(_, _, Operand::Register(s)) => source(s),
            Effect::Arithmetic(Alu::Xor, _, _, Operand::Register(s)) => {
                let s = source(s);
                old.iter().zip(&s).map(|(a, b)| a.iter().zip(b).map(|(x, y)| x ^ y).collect()).collect()
            }
            Effect::Arithmetic(op, _, _, Operand::Immediate(c)) => (0..64).map(|i| {
                let on = c >> i & 1 == 1;
                match (op, on) {
                    (Alu::Xor, true) => { let mut r = old[i].clone(); r[constant / 64] ^= 1 << (constant % 64); r }
                    (Alu::And, false) => zero.clone(),
                    (Alu::Or, true) => self.unit(constant),
                    _ => old[i].clone(),
                }
            }).collect(),
            Effect::Shift(op, _, _, n) => {
                let n = usize::from(n) % bits;
                (0..64).map(|i| {
                    if i >= bits { return zero.clone(); }
                    let from = match op {
                        S::Left => i.checked_sub(n),
                        S::Right => (i + n < bits).then_some(i + n),
                        S::Arithmetic => Some((i + n).min(bits - 1)),
                        S::RotateLeft => Some((i + bits - n) % bits),
                        S::RotateRight => Some((i + n) % bits),
                    };
                    from.map_or_else(|| zero.clone(), |f| old[f].clone())
                }).collect()
            }
            _ => return,
        };
        for row in new.iter_mut().skip(bits) { *row = zero.clone(); }
        self.rows.splice(at * 64..at * 64 + 64, new);
    }

    /// The value of register r under the prefix map, for one input.
    pub(super) fn value(&self, r: usize, input: &[u64; 16]) -> u64 {
        let x = self.pack(input);
        let at = self.members.iter().position(|&m| m == r).unwrap();
        (0..64).fold(0, |v, i| v | u64::from(parity(&self.rows[at * 64 + i], &x)) << i)
    }

    fn pack(&self, input: &[u64; 16]) -> Vec<u64> {
        let mut x = vec![0u64; self.words()];
        for (k, &m) in self.members.iter().enumerate() { x[k] = input[m]; }
        let c = self.width() - 1;
        x[c / 64] |= 1 << (c % 64);
        x
    }

    fn apply(&self, x: &[u64]) -> Vec<u64> {
        let mut y = vec![0u64; self.words()];
        for (b, row) in self.rows.iter().enumerate() {
            y[b / 64] |= u64::from(parity(row, x)) << (b % 64);
        }
        y
    }

    fn square(&self) -> Self {
        // (M M) row b = sum over set bits j of row b of M's row j.
        let rows = self.rows.iter().map(|row| {
            let mut out = vec![0u64; self.words()];
            for j in 0..self.width() {
                if row[j / 64] >> (j % 64) & 1 == 1 {
                    for (o, v) in out.iter_mut().zip(&self.rows[j]) { *o ^= v; }
                }
            }
            out
        }).collect();
        Self { members: self.members.clone(), rows }
    }
}

fn parity(a: &[u64], b: &[u64]) -> bool {
    a.iter().zip(b).fold(0, |p, (x, y)| p ^ (x & y).count_ones()) & 1 == 1
}


/// A whole lap of the group and its squarings, built once per model.
pub(super) struct Gf2Lap {
    powers: Vec<Gf2>,
}

impl Gf2Lap {
    pub(super) fn new(lap: Gf2) -> Self {
        let mut powers = vec![lap];
        for _ in 1..32 { let next = powers.last().unwrap().square(); powers.push(next); }
        Self { powers }
    }

    pub(super) fn advance(&self, cpu: &mut Cpu, laps: u32) {
        let g = &self.powers[0];
        let mut x = g.pack(&cpu.registers);
        for (i, p) in self.powers.iter().enumerate() {
            if laps >> i & 1 == 1 { x = p.apply(&x); }
        }
        for (k, &m) in g.members.iter().enumerate() { cpu.registers[m] = x[k]; }
    }
}

/// Registers that only feed one another through register operations,
/// observed by no guard. Iterated concretely, their state is eventually
/// periodic when the lap contracts it, as x*x + c does 2-adically:
/// n laps are mu + (n - mu) mod lambda laps. Brent's search is bounded.
pub(super) struct Cyclic {
    pub(super) members: u16,
    pub(super) steps: Vec<Effect>,
    // (input, laps) -> output of the last query.
    memo: std::cell::RefCell<Option<([u64; 16], u32, [u64; 16])>>,
    // A search that found no cycle within the limit is not repeated.
    open: std::cell::Cell<bool>,
}

impl Cyclic {
    const LIMIT: u32 = 1 << 12;

    pub(super) fn of(steps: &[Step], exclude: u16) -> Option<Self> {
        let product = |e: Effect| matches!(e, Effect::Product(..));
        let mut group = steps.iter().filter(|s| product(s.effect)).fold(0u16, |m, s| m | s.effect.registers()) & !exclude;
        if group == 0 { return None; }
        loop {
            let grown = steps.iter().filter(|s| s.effect.registers() & group != 0)
                .fold(group, |m, s| m | s.effect.registers());
            if grown == group { break; }
            group = grown;
        }
        if group & exclude != 0 { return None; }
        let register_op = |e: Effect| matches!(e,
            Effect::Move(..) | Effect::Product(..) | Effect::Address(..) | Effect::Shift(..)
            | Effect::Arithmetic(Alu::Add | Alu::Sub | Alu::Inc | Alu::Dec | Alu::Neg | Alu::Not
                | Alu::And | Alu::Or | Alu::Xor, ..));
        let touching: Vec<&Step> = steps.iter().filter(|s| s.effect.registers() & group != 0).collect();
        if touching.iter().any(|s| !register_op(s.effect) || s.count != 1) { return None; }
        // A register stepped only by a constant has period 2^64 / gcd:
        // no group holding one repeats within the limit.
        let stepped = |r: u8| touching.iter().filter(|s| s.effect.registers() & (1 << r) != 0).all(|s| matches!(s.effect,
            Effect::Arithmetic(Alu::Add | Alu::Sub | Alu::Inc | Alu::Dec, _, d, Operand::Immediate(_)) if d.index == r));
        if (0..16).any(|r| group & (1 << r) != 0 && stepped(r)) { return None; }
        let mut stale = 0u64;
        for s in steps.iter().chain(steps) {
            let reads = s.effect.read_flags();
            if reads & stale != 0 { return None; }
            let written = s.effect.written_arithmetic_flags();
            if s.effect.registers() & group != 0 { stale |= written; } else { stale &= !written; }
        }
        Some(Self { members: group, steps: touching.iter().map(|s| s.effect).collect(), memo: Default::default(), open: Default::default() })
    }

    fn lap(&self, state: &mut [u64; 16]) {
        let mut cpu = Cpu::default();
        cpu.registers = *state;
        for &e in &self.steps { e.apply(&mut cpu, 0); }
        *state = cpu.registers;
    }

    fn key(&self, state: &[u64; 16]) -> [u64; 16] {
        std::array::from_fn(|i| if self.members & (1 << i) != 0 { state[i] } else { 0 })
    }

    /// The group after `laps` laps, if its cycle is found within the limit.
    pub(super) fn ready(&self, state: &[u64; 16], laps: u32) -> bool {
        let start = self.key(state);
        if let Some((s, n, _)) = *self.memo.borrow() && s == start && n == laps { return true; }
        if self.open.get() { return false; }
        let mut out = start;
        if laps <= Self::LIMIT {
            for _ in 0..laps { self.lap(&mut out); }
        } else {
            // Brent: the cycle length, then its first entry.
            let (mut power, mut lambda) = (1u32, 1u32);
            let (mut tortoise, mut hare) = (start, start);
            self.lap(&mut hare);
            while self.key(&tortoise) != self.key(&hare) {
                if power == lambda { tortoise = hare; power *= 2; lambda = 0; }
                if power > Self::LIMIT { self.open.set(true); return false; }
                self.lap(&mut hare);
                lambda += 1;
            }
            let (mut a, mut b) = (start, start);
            for _ in 0..lambda { self.lap(&mut b); }
            let mut mu = 0u32;
            while self.key(&a) != self.key(&b) {
                self.lap(&mut a);
                self.lap(&mut b);
                mu += 1;
                if mu > Self::LIMIT { self.open.set(true); return false; }
            }
            out = a;
            for _ in 0..(laps - mu) % lambda { self.lap(&mut out); }
        }
        *self.memo.borrow_mut() = Some((start, laps, self.key(&out)));
        true
    }

    fn advance(&self, cpu: &mut Cpu, laps: u32) {
        let ok = self.ready(&cpu.registers, laps);
        debug_assert!(ok);
        let (_, _, out) = self.memo.borrow().unwrap();
        for i in 0..16 { if self.members & (1 << i) != 0 { cpu.registers[i] = out[i]; } }
    }
}
