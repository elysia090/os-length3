//! One transition on the coordinates actually needed for restoration or a
//! branch. A guard row g is exact when g A^t (A^s - I)^d = 0 for a small
//! transient t, period s and degree d: after t laps each residue class
//! modulo s observes a polynomial in the lap, whose zeros are cosets.
//! A guard without such a certificate is read directly, lap by lap.
use super::{
    CutRefusal, Divergence, Event, Form, Grant, ObservedForm, OrderTest, Window,
    coset,
    forms::{self, Key},
};
use std::cell::RefCell;

type Row = Vec<u64>;
const TERMS: usize = 32;
const ORDER_TERMS: usize = 5;
const PERIODS: u64 = 8;

#[cfg(test)]
std::thread_local! {
    static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn observe(row: &[u64], x: &[u64]) -> u64 {
    #[cfg(test)]
    READS.with(|n| n.set(n.get() + 1));
    dot(row, x)
}

fn dot(row: &[u64], x: &[u64]) -> u64 {
    row.iter().zip(x).fold(0u64, |sum, (&a, &b)| sum.wrapping_add(a.wrapping_mul(b)))
}

pub(super) struct Orbit {
    keys: Vec<Form>,
    pub(super) inputs: RefCell<Row>,
    writes: Vec<(usize, u64)>,
    step: Matrix,
    // Only maps are shared. Every call supplies its own initial vector.
    powers: RefCell<Powers>,
    pub(super) guards: Vec<Guard>,
}

impl Orbit {
    #[cfg(test)]
    pub(super) fn verify(forms: &[Form; 16], narrow: u16, claims: &[(u32, ObservedForm)]) -> Option<Self> {
        Self::project(forms, narrow, &[u64::MAX; 16], claims, 0)
    }

    /// `dead` registers are overwritten after the exit before any read:
    /// they need no coordinate, and every grant ends past that write.
    pub(super) fn project(
        forms: &[Form; 16],
        narrow: u16,
        masks: &[u64; 16],
        claims: &[(u32, ObservedForm)],
        dead: u16,
    ) -> Option<Self> {
        let mut basis = Basis::default();
        let mut writes = Vec::new();
        for (i, f) in forms.iter().enumerate() {
            let mask = masks[i] & if narrow & (1 << i) != 0 { u32::MAX.into() } else { u64::MAX };
            if dead & (1 << i) == 0 && (!f.is_variable(i) || mask != u64::MAX) {
                basis.insert(Form::variable(i))?;
                writes.push((i, mask));
            }
        }
        // Close the span of the restored registers and the guards under
        // one lap. A coordinate is any polynomial, not only a monomial:
        // x - y can close while x and y do not.
        for (_, claim) in claims {
            for f in claim.rows() {
                basis.express(f)?;
            }
        }
        let mut updates = Vec::new();
        while updates.len() < basis.len() {
            let next = basis.polys[updates.len()].after(forms)?;
            updates.push(basis.express(&next)?);
        }
        let claim_terms: Vec<Vec<Vec<(usize, u64)>>> = claims.iter()
            .map(|(_, claim)| claim.rows().iter().map(|f| basis.express(f)).collect::<Option<_>>())
            .collect::<Option<_>>()?;
        // Every row was in the span before closure finished: no new column.
        let n = basis.len();
        let dense = |terms: &[(usize, u64)]| {
            let mut row = vec![0u64; n];
            for &(i, w) in terms { row[i] = row[i].wrapping_add(w); }
            row
        };
        let step = Matrix(updates.iter().flat_map(|t| dense(t)).collect());
        let mut guards: Vec<_> = claims
            .iter()
            .zip(&claim_terms)
            .map(|((position, claim), terms)| {
                let rows: Vec<Row> = terms.iter().map(|t| dense(t)).collect();
                let test = claim.test();
                let phase = Phase::find(&rows, &step, test.terms());
                Guard { position: *position, test, rows, phase }
            })
            .collect();
        // Earlier cheap answers narrow all remaining funded windows.
        guards.sort_unstable_by_key(|g| (g.cost(), g.position));
        let inputs = RefCell::new(vec![0; basis.len()]);
        Some(Self { keys: basis.polys, writes, inputs, step, powers: Default::default(), guards })
    }

    pub(super) fn pack<'a>(&self, state: &[u64; 16], x: &'a mut [u64]) -> &'a [u64] {
        let x = &mut x[..self.keys.len()];
        let (words, products) = x.split_at_mut(self.writes.len());
        for (v, &(i, _)) in words.iter_mut().zip(&self.writes) {
            *v = state[i];
        }
        for (v, poly) in products.iter_mut().zip(&self.keys[words.len()..]) {
            *v = poly.value(state);
        }
        x
    }

    #[cfg(test)]
    pub(super) fn first(&self, x: &[u64], grant: Grant) -> Result<Option<Event>, CutRefusal> {
        self.search(x, grant)
    }

    /// Exact guards answer at once. The rest are read together, lap by
    /// lap, up to the earliest exact answer.
    pub(super) fn search(&self, x: &[u64], grant: Grant) -> Result<Option<Event>, CutRefusal> {
        let mut direct = Vec::new();
        let first = grant.earliest(self.guards.iter().map(|g| (g.position, g)), |g, window| {
            g.first(self, x, window).unwrap_or_else(|| {
                direct.push((g, window));
                None
            })
        })?;
        if direct.is_empty() {
            return Ok(first);
        }
        let lo = direct.iter().map(|(_, w)| w.lo).min().unwrap();
        let hi = direct.iter().map(|(_, w)| w.hi).max().unwrap().min(first.map_or(u64::MAX, |e| e.lap));
        let mut v = self.at(x, lo);
        let mut tmp = vec![0; v.len()];
        for lap in lo..=hi {
            #[cfg(test)]
            VISITS.with(|n| n.set(n.get() + 1));
            let hit = direct
                .iter()
                .filter(|(g, w)| (w.lo..=w.hi).contains(&lap) && g.holds(&v))
                .map(|(g, _)| Event { lap, position: g.position })
                .min();
            if let Some(e) = hit {
                return Ok(Some(first.map_or(e, |prior| prior.min(e))));
            }
            self.step.advance(&mut v, &mut tmp);
        }
        Ok(first)
    }

    fn at(&self, x: &[u64], lap: u64) -> Row {
        if lap == 0 { x.to_vec() } else { self.powers.borrow_mut().apply(&self.step, x, lap).to_vec() }
    }

    /// The registers after `rank` laps, and the words the guards were read
    /// in, before a narrow one was reduced. A form of a later lap holds on
    /// those: -1 and 2^32 - 1 are one doubleword but not one summand.
    pub(super) fn advance(&self, state: &[u64; 16], x: &[u64], rank: u64) -> ([u64; 16], [u64; 16]) {
        if rank == 0 {
            return (*state, *state);
        }
        let mut powers = self.powers.borrow_mut();
        let values = powers.apply(&self.step, x, rank);
        let (mut result, mut words) = (*state, *state);
        for (&(i, mask), &word) in self.writes.iter().zip(values) {
            result[i] = word & mask;
            words[i] = word;
        }
        (result, words)
    }
}

pub(super) struct Guard {
    pub(super) position: u32,
    pub(super) test: Test,
    rows: Vec<Row>,
    phase: Option<Phase>,
}

impl Guard {
    fn cost(&self) -> usize {
        match (&self.test, &self.phase) {
            (Test::Zero(Divergence::Nonzero), _) => 0,
            (_, Some(p)) => p.clocks.iter().map(|c| c.rows.len()).sum::<usize>() * p.period as usize,
            (_, None) => usize::MAX,
        }
    }

    fn holds(&self, x: &[u64]) -> bool {
        let read = |i: usize| observe(&self.rows[i], x);
        match self.test {
            Test::Zero(sense) => sense.holds(read(0)),
            Test::Order(test) => test.order(read(0), read(1)),
        }
    }

    /// The first rank in the window, or None if only a direct read can tell.
    fn first(&self, orbit: &Orbit, x: &[u64], window: Window) -> Option<Option<u64>> {
        let Window { lo, hi } = window;
        let mut v = orbit.at(x, lo);
        let mut tmp = vec![0; v.len()];
        let mut k = lo;
        let mut read = |v: &mut Row, k: &mut u64| {
            orbit.step.advance(v, &mut tmp);
            *k += 1;
        };
        if matches!(self.test, Test::Zero(Divergence::Nonzero)) {
            // Cayley-Hamilton: m zero words in a row stay zero forever.
            let end = hi.min(lo + x.len().max(1) as u64 - 1);
            while k <= end {
                if self.holds(&v) { return Some(Some(k)); }
                read(&mut v, &mut k);
            }
            return Some(None);
        }
        let phase = self.phase.as_ref()?;
        while k < phase.transient {
            if k > hi { return Some(None); }
            if self.holds(&v) { return Some(Some(k)); }
            read(&mut v, &mut k);
        }
        let mut best: Option<u64> = None;
        for _ in 0..phase.period {
            if k > hi || best.is_some_and(|b| k >= b) { break; }
            let count = (hi - k) / phase.period + 1;
            if let Some(j) = phase.solve(self.test, &v, count).ok()? {
                let rank = k + j * phase.period;
                best = Some(best.map_or(rank, |b| b.min(rank)));
            }
            read(&mut v, &mut k);
        }
        Some(best)
    }

    // A reconverging branch also needs the number of hits in a prefix.
    // Certify that its words are affine after at most one incoming sample.
    pub(super) fn counted(&self, _orbit: &Orbit) -> bool {
        self.phase.as_ref().is_some_and(|p| {
            p.period == 1 && p.transient <= 1 && p.clocks.iter().all(|c| c.rows.len() <= 2)
        })
    }

    pub(super) fn counts(&self, orbit: &Orbit, x: &[u64], bound: u64) -> super::paid_weights::Counts {
        let first = bound > 0 && self.holds(x);
        let mut next = x.to_vec();
        if bound > 1 {
            orbit.step.advance(&mut next, &mut vec![0; x.len()]);
        }
        let clocks = &self.phase.as_ref().expect("counted guard").clocks;
        let word = |c: &Clock| if bound > 1 { c.word(&next, bound - 1) } else { [0; 2] };
        // A modular word is zero iff its unsigned value is below one.
        // Both predicates now use the same count, inverse and final arm.
        let lhs = word(&clocks[0]);
        let (lhs, rhs, want_less) = match self.test {
            Test::Zero(sense) => (lhs, [1, 0], sense == Divergence::Zero),
            Test::Order(test) => {
                let (a, b) = test.words(lhs, word(&clocks[1]));
                (a, b, test.want_less)
            }
        };
        super::paid_weights::Counts { first, lhs, rhs, want_less }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Test {
    Zero(Divergence),
    Order(OrderTest),
}
impl Test {
    fn terms(self) -> usize {
        match self {
            Self::Zero(_) => TERMS,
            // Affine words count by lattice sums; polynomial ones by pieces.
            Self::Order(_) => ORDER_TERMS,
        }
    }
}

/// After `transient` laps, lap t + r + j*period observes a polynomial in j
/// for each residue r. Its Newton rows are g (A^period - I)^i.
struct Phase {
    transient: u64,
    period: u64,
    clocks: Vec<Clock>,
}

impl Phase {
    fn find(rows: &[Row], step: &Matrix, terms: usize) -> Option<Self> {
        let m = rows.first().map_or(0, Vec::len);
        // A^t kills the nilpotent part mod 2 after at most m laps, and
        // every power of two after 64 times as many.
        let mut transients = vec![0, 1, 64, 64 * m as u64];
        transients.dedup();
        for transient in transients {
            let settle = (transient > 0).then(|| step.power(transient));
            for period in 1..=PERIODS {
                let clocks: Option<Vec<_>> =
                    rows.iter().map(|g| Clock::new(g, step, period, settle.as_ref(), terms)).collect();
                if let Some(clocks) = clocks {
                    return Some(Self { transient, period, clocks });
                }
            }
        }
        None
    }

    /// Err: only a direct read decides this window.
    fn solve(&self, test: Test, x: &[u64], count: u64) -> Result<Option<u64>, ()> {
        let c = &self.clocks[0];
        match test {
            Test::Zero(_) => {
                let n = (Window { lo: 0, hi: count - 1 }).coefficients((c.rows.len() - 1) as u8);
                let mut terms = [0; TERMS];
                for (out, row) in terms[..n].iter_mut().zip(&c.rows) {
                    *out = observe(row, x);
                }
                Ok(coset::first_in_phase(&terms[..n], count - 1))
            }
            Test::Order(test) if self.clocks.iter().all(|c| c.rows.len() <= 2) => {
                Ok(test.first(c.word(x, count), self.clocks[1].word(x, count), count))
            }
            Test::Order(test) => {
                let row = |c: &Clock| c.rows.iter().map(|r| observe(r, x)).collect::<Vec<_>>();
                test.first_polynomial(row(c), row(&self.clocks[1]), count)
            }
        }
    }
}

struct Clock {
    rows: Vec<Row>,
}

impl Clock {
    /// Rows g (A^s - I)^i until the next one vanishes after the transient.
    fn new(g: &[u64], step: &Matrix, period: u64, settle: Option<&Matrix>, limit: usize) -> Option<Self> {
        let mut rows = vec![g.to_vec()];
        loop {
            let last = rows.last().unwrap();
            let mut next = last.clone();
            for _ in 0..period {
                next = step.left(&next);
            }
            for (v, &a) in next.iter_mut().zip(last) {
                *v = v.wrapping_sub(a);
            }
            let tail = match settle { Some(p) => p.left(&next), None => next.clone() };
            if tail.iter().all(|&a| a == 0) {
                return Some(Self { rows });
            }
            if rows.len() == limit {
                return None;
            }
            rows.push(next);
        }
    }

    fn word(&self, x: &[u64], count: u64) -> [u64; 2] {
        let slope = if count > 1 { self.rows.get(1).map_or(0, |r| observe(r, x)) } else { 0 };
        [observe(&self.rows[0], x), slope]
    }
}

/// One packed row-major table. All powers act on the same basis.
#[derive(Clone, Default)]
struct Matrix(Vec<u64>);

impl Matrix {
    fn rows(&self, m: usize) -> impl Iterator<Item = &[u64]> {
        self.0.chunks_exact(m.max(1))
    }

    fn apply(&self, x: &[u64], out: &mut [u64]) {
        for (v, row) in out.iter_mut().zip(self.rows(x.len())) {
            *v = dot(row, x);
        }
    }

    fn advance(&self, x: &mut Row, tmp: &mut Row) {
        self.apply(x, tmp);
        std::mem::swap(x, tmp);
    }

    fn left(&self, g: &[u64]) -> Row {
        let mut out = vec![0; g.len()];
        self.left_into(g, &mut out);
        out
    }

    fn left_into(&self, g: &[u64], out: &mut [u64]) {
        out.fill(0);
        for (&a, row) in g.iter().zip(self.rows(g.len())) {
            if a != 0 {
                for (v, &b) in out.iter_mut().zip(row) {
                    *v = v.wrapping_add(a.wrapping_mul(b));
                }
            }
        }
    }

    fn multiply(&self, rhs: &Self, m: usize, dest: &mut Self) {
        dest.0.resize(self.0.len(), 0);
        for (row, out) in self.rows(m).zip(dest.0.chunks_exact_mut(m.max(1))) {
            rhs.left_into(row, out);
        }
    }

    fn power(&self, n: u64) -> Self {
        debug_assert!(n > 0);
        let m = self.0.len().isqrt();
        let mut out = self.clone();
        let mut scratch = Self::default();
        for bit in (0..n.ilog2()).rev() {
            out.multiply(&out, m, &mut scratch);
            std::mem::swap(&mut out, &mut scratch);
            if n & (1 << bit) != 0 {
                out.multiply(self, m, &mut scratch);
                std::mem::swap(&mut out, &mut scratch);
            }
        }
        out
    }
}

/// Keep A^(2^i) up to the largest requested bit. A new distance costs
/// matrix-vector products. On reuse, compose its selected bits once.
/// Equal grants can alternate between two adjacent distances.
#[derive(Default)]
struct Powers {
    squares: Vec<Matrix>,
    recent: [(u64, Matrix); 2],
    values: Row,
    scratch: Row,
}

impl Powers {
    fn apply(&mut self, step: &Matrix, x: &[u64], rank: u64) -> &[u64] {
        let m = x.len();
        if m == 0 {
            return &[];
        }
        let (key, map) = &mut self.recent[rank as usize % 2];
        if *key == rank && !map.0.is_empty() {
            map.apply(x, &mut self.values);
            return &self.values;
        }
        if self.squares.is_empty() {
            self.values.resize(m, 0);
            self.scratch.resize(m, 0);
            self.squares.push(step.clone());
        }
        // Double bit precision on demand. Short intervals need only
        // a short ladder, even at the largest supported dimension.
        let bits = (1 + rank.ilog2()).next_power_of_two() as usize;
        while self.squares.len() < bits {
            let last = self.squares.last().unwrap();
            let mut next = Matrix::default();
            last.multiply(last, m, &mut next);
            self.squares.push(next);
        }
        let mut bits = rank;
        let mut factors = std::iter::from_fn(|| {
            if bits == 0 {
                return None;
            }
            let i = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            Some(&self.squares[i])
        });
        if *key == rank {
            map.clone_from(factors.next().unwrap());
            let mut temp = Matrix::default();
            for factor in factors {
                map.multiply(factor, m, &mut temp);
                std::mem::swap(map, &mut temp);
            }
            map.apply(x, &mut self.values);
        } else {
            *key = rank;
            map.0.clear();
            self.values.copy_from_slice(x);
            for factor in factors {
                factor.advance(&mut self.values, &mut self.scratch);
            }
        }
        &self.values
    }
}

#[cfg(test)]
mod tests;

/// Polynomials in echelon form by leading monomial, each led by one.
#[derive(Default)]
struct Basis {
    polys: Vec<Form>,
    lead: std::collections::BTreeMap<Key, usize>,
}

impl Basis {
    fn len(&self) -> usize { self.polys.len() }

    fn insert(&mut self, f: Form) -> Option<usize> {
        let &(key, _) = f.0.as_slice().last()?;
        if self.polys.len() == forms::CAPACITY || self.lead.contains_key(&key) { return None; }
        self.lead.insert(key, self.polys.len());
        self.polys.push(f);
        Some(self.polys.len() - 1)
    }

    /// f as a combination of the basis, extended by its remainder.
    fn express(&mut self, f: &Form) -> Option<Vec<(usize, u64)>> {
        let mut rest = f.clone();
        let mut terms = Vec::new();
        let mut remainder = Form::default();
        while let Some(&(key, c)) = rest.0.as_slice().last() {
            let Some(&i) = self.lead.get(&key) else {
                remainder.add(key, c);
                rest.add(key, c.wrapping_neg());
                continue;
            };
            rest.update(&self.polys[i].scale(c), true);
            terms.push((i, c));
        }
        // A unit leading coefficient keeps the remainder whole; otherwise
        // each of its monomials becomes a coordinate of its own.
        match remainder.0.as_slice().last() {
            None => {}
            Some(&(_, lead)) if lead & 1 == 1 => {
                terms.push((self.insert(remainder.scale(inverse(lead)))?, lead));
            }
            Some(_) => {
                for &(key, c) in remainder.0.iter() {
                    terms.push((self.insert(Form::single(key, 1))?, c));
                }
            }
        }
        Some(terms)
    }
}

fn inverse(odd: u64) -> u64 {
    let mut x = 1u64;
    for _ in 0..6 { x = x.wrapping_mul(2u64.wrapping_sub(odd.wrapping_mul(x))); }
    x
}
