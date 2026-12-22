//! One transition on the coordinates actually needed for restoration or a
//! branch. For each observation g, the i-th coefficient at phase a is
//! g (A^s - I)^i A^a x. The last row certifies the omitted tail.
use super::{
    CutRefusal, Divergence, Event, Form, Grant, ObservedForm, OrderTest, Window,
    forms::{self, Key},
    newton_clock,
};
use std::cell::{OnceCell, RefCell};

mod prefix;

type Row = Vec<u64>;
const TERMS: usize = 32;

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

pub(super) enum Search {
    Known(Option<Event>),
    NeedsWalk,
}

// A witnessed return of the observation is a proof about all future
// ranks. An ordinary budget end proves only the finite prefix.
enum Walked {
    End,
    Hit(Event),
    Cycle { through: u64 },
}

pub(super) struct Orbit {
    keys: Vec<Key>,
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
        Self::project(forms, narrow, &[u64::MAX; 16], claims)
    }

    pub(super) fn project(
        forms: &[Form; 16],
        narrow: u16,
        masks: &[u64; 16],
        claims: &[(u32, ObservedForm)],
    ) -> Option<Self> {
        let mut keys = Vec::new();
        let mut writes = Vec::new();
        for (i, f) in forms.iter().enumerate() {
            let mask = masks[i] & if narrow & (1 << i) != 0 { u32::MAX.into() } else { u64::MAX };
            if !f.is_variable(i) || mask != u64::MAX {
                keys.push(forms::variable(i));
                writes.push((i, mask));
            }
        }
        // Close the coordinate set under substitution. A product such as
        // x*y can itself be a coordinate even when a register accumulates it.
        // Column order is first discovery, independent of map ordering.
        // The same index serves both closure and dense row construction.
        let mut columns: std::collections::BTreeMap<Key, usize> =
            keys.iter().copied().enumerate().map(|(i, key)| (key, i)).collect();
        let mut include = |keys: &mut Vec<Key>, f: &Form| {
            for (key, _) in f.0.iter() {
                if let std::collections::btree_map::Entry::Vacant(slot) = columns.entry(*key) {
                    if keys.len() == forms::CAPACITY {
                        return None;
                    }
                    slot.insert(keys.len());
                    keys.push(*key);
                }
            }
            Some(())
        };
        for (_, claim) in claims {
            for f in claim.rows() {
                include(&mut keys, f)?;
            }
        }
        let mut updates = Vec::new();
        while updates.len() < keys.len() {
            let next = Form::substitute(&keys[updates.len()], forms)?;
            include(&mut keys, &next)?;
            updates.push(next);
        }
        let dense = |f: &Form| {
            let mut row = vec![0; keys.len()];
            for (key, weight) in f.0.iter() {
                row[columns[key]] = *weight;
            }
            row
        };
        let step = Matrix(updates.iter().flat_map(dense).collect());
        let mut guards: Vec<_> = claims
            .iter()
            .map(|(position, claim)| {
                let rows = claim.rows().iter().map(dense);
                let unit = Phase::new(rows, &step, claim.test());
                Guard { position: *position, unit, wider: OnceCell::new(), prefix: prefix::Prefix::default() }
            })
            .collect();
        // Earlier cheap answers narrow all remaining funded windows.
        guards.sort_unstable_by_key(|g| (g.unit.cost(), g.position));
        let inputs = RefCell::new(vec![0; keys.len()]);
        Some(Self { keys, writes, inputs, step, powers: Default::default(), guards })
    }

    pub(super) fn pack<'a>(&self, state: &[u64; 16], x: &'a mut [u64]) -> &'a [u64] {
        let x = &mut x[..self.keys.len()];
        let (words, products) = x.split_at_mut(self.writes.len());
        for (v, &(i, _)) in words.iter_mut().zip(&self.writes) {
            *v = state[i];
        }
        for (v, key) in products.iter_mut().zip(&self.keys[words.len()..]) {
            *v = forms::value(key, state);
        }
        x
    }

    #[cfg(test)]
    pub(super) fn first(&self, x: &[u64], grant: Grant) -> Result<Option<Event>, CutRefusal> {
        match self.search(x, grant, true)? {
            Search::Known(hit) => Ok(hit),
            Search::NeedsWalk => unreachable!(),
        }
    }

    /// Never start a speculative linear search for a scheduler hint.
    pub(super) fn search(&self, x: &[u64], grant: Grant, walk: bool) -> Result<Search, CutRefusal> {
        let mut pending = Vec::new();
        let first = grant.earliest(self.guards.iter().map(|g| (g.position, g)), |g, window| {
            match g.first(self, x, window) {
                Ok(hit) => hit,
                Err(remaining) => {
                    pending.push((g, remaining));
                    None
                }
            }
        })?;
        // Sweep the union, so a short unresolved guard cannot force a
        // traversal of the gap before another guard's first unknown rank.
        pending.sort_unstable_by_key(|(_, w)| w.lo);
        let mut rest = pending.as_slice();
        while let Some((_, w)) = rest.first() {
            let start = w.lo;
            if first.is_some_and(|e| e.lap < start) {
                break;
            }
            let mut last = w.hi;
            let mut n = 1;
            while n < rest.len() && rest[n].1.lo <= last + 1 {
                last = last.max(rest[n].1.hi);
                n += 1;
            }
            let (group, tail) = rest.split_at(n);
            last = first.map_or(last, |e| last.min(e.lap));
            // A hint can inspect one boundary per group. Failure to prove a longer
            // quiet prefix need not mean the branch fires at that rank.
            let stop = if walk { last } else { start };
            let result = self.walk(x, group, start, stop);
            if !walk && matches!(result, Walked::End) && start < last {
                return Ok(Search::NeedsWalk);
            }
            if walk {
                for &(g, span) in group {
                    // The saved anchor is at or after the first eligible
                    // rank. Intervals before span.lo were already proved
                    // quiet. A shorter guard need not cover the cycle.
                    let end = match result {
                        Walked::Cycle { through } if span.hi >= through => u64::MAX,
                        Walked::Hit(e) => e.lap.min(span.hi + 1),
                        _ => last.min(span.hi) + 1,
                    };
                    if end > span.lo {
                        g.remember(x, u64::from(g.position < grant.start), end);
                    }
                }
            }
            if let Walked::Hit(event) = result {
                return Ok(Search::Known(Some(first.map_or(event, |prior| prior.min(event)))));
            }
            rest = tail;
        }
        Ok(Search::Known(first))
    }

    // Walk all unresolved observations together. A late or absent first
    // guard cannot spend a whole grant ahead of an early second guard.
    fn walk(&self, x: &[u64], pending: &[(&Guard, Window)], start: u64, last: u64) -> Walked {
        let mut v =
            if start == 0 { x.to_vec() } else { self.powers.borrow_mut().apply(&self.step, x, start).to_vec() };
        let mut tmp = vec![0; x.len()];
        let mut saved = v.clone();
        let stride = x.len().max(1).next_power_of_two() as u64;
        let mut probe = start.max(1) + stride;
        let mut reset = probe;
        let mut block = 2 * stride;
        for lap in start..=last {
            #[cfg(test)]
            VISITS.with(|n| n.set(n.get() + 1));
            let hit = pending
                .iter()
                .filter(|(g, w)| (w.lo..=w.hi).contains(&lap) && g.unit.holds(&v))
                .map(|(g, _)| Event { lap, position: g.position })
                .min();
            if let Some(e) = hit { return Walked::Hit(e); }
            if lap == last { break; }
            self.step.advance(&mut v, &mut tmp);
            // Brent's cycle check on the observed words. Use a power-of-two
            // stride of at least m laps to amortize the m-term equality certificate.
            // The first checkpoint must include all positions.
            if lap == 0 {
                saved.copy_from_slice(&v);
            } else if lap + 1 == probe {
                if prefix::same_future(&self.step, &saved, &v, pending.iter().map(|&(g, _)| g)) {
                    return Walked::Cycle { through: lap };
                }
                if probe == reset {
                    saved.copy_from_slice(&v);
                    reset += block;
                    block *= 2;
                }
                probe += stride;
            }
        }
        Walked::End
    }

    pub(super) fn advance(&self, state: &[u64; 16], x: &[u64], rank: u64) -> [u64; 16] {
        if rank == 0 {
            return *state;
        }
        let mut powers = self.powers.borrow_mut();
        let values = powers.apply(&self.step, x, rank);
        let mut result = *state;
        for (&(i, mask), &word) in self.writes.iter().zip(values) {
            result[i] = word & mask;
        }
        result
    }
}

pub(super) struct Guard {
    pub(super) position: u32,
    unit: Phase,
    wider: OnceCell<Phase>,
    prefix: prefix::Prefix,
}

// The prefix still requiring direct observations, clipped to its window.
struct Walk(u64);

impl Guard {
    fn first(&self, orbit: &Orbit, state: &[u64], window: Window) -> Result<Option<u64>, Window> {
        let known = if self.unit.certified() { window.lo } else { self.known_end(&orbit.step, state, window.lo) };
        if known > window.hi {
            return Ok(None);
        }
        let next: Row;
        let x = if window.lo == 0 {
            state
        } else {
            next = orbit.step.rows(state.len()).map(|row| dot(row, state)).collect();
            &next
        };
        let count = window.hi - window.lo + 1;
        match self.locate(orbit, x, count) {
            Ok(hit) => Ok(hit.map(|k| k + window.lo)),
            Err(Walk(n)) => {
                let lo = known.max(window.lo + self.quiet_order(&orbit.step, x, n));
                let hi = window.lo + n - 1;
                if lo > hi { Ok(None) } else { Err(Window { lo, hi }) }
            }
        }
    }

    fn locate(&self, orbit: &Orbit, x: &[u64], count: u64) -> Result<Option<u64>, Walk> {
        let m = x.len().max(1) as u64;
        let a = &orbit.step;
        let p = &self.unit;
        if count == 1 {
            return Ok(p.holds(x).then_some(0));
        }
        if matches!(p.test, Test::Zero(Divergence::Nonzero)) {
            // Cayley-Hamilton extends an all-zero prefix of length m.
            if p.certified() {
                let terms = p.clocks[0].rows.iter().take(count as usize);
                return Ok(newton_clock::first_nonzero(terms.map(|row| observe(row, x))));
            }
            return Err(Walk(count.min(m)));
        }
        if p.certified() {
            return Ok(p.solve(x, count));
        }
        if p.holds(x) {
            return Ok(Some(0));
        }
        if count <= m {
            return Err(Walk(count));
        }
        if let Some(origin) = p.origin(a, x, 1) {
            return Ok(p.search(a, x, count, origin, 1));
        }

        if self.fixed_bits_exclude(a, x) {
            return Ok(None);
        }
        let stride = 2 * m.next_power_of_two();
        let cost = stride * p.test.terms() as u64;
        if count <= cost {
            return Err(Walk(count));
        }
        let wider = self.wider.get_or_init(|| p.at_stride(&orbit.step.power(stride)));
        // A contracting part can survive the start of the run. Over a
        // 64-bit ring its nilpotent prefix has length at most 64*m.
        let limit = (count - m).min(64 * m);
        if let Some(origin) = wider.origin(a, x, limit) {
            return Ok(wider.search(a, x, count, origin, stride));
        }
        // Infer missing factors of the period from the observation alone.
        // A stride is just a proposal until every full-width tail passes.
        let mut stride = stride;
        let mut next = None;
        let mut room = (count / cost).min(1024);
        while room >= 3 {
            let phase = next.as_ref().unwrap_or(wider);
            let Some(period) = phase.period(a, x, stride, room) else {
                break;
            };
            stride *= period;
            room /= period;
            let phase = p.at_stride(&a.power(stride));
            if let Some(origin) = phase.origin(a, x, limit) {
                return Ok(phase.search(a, x, count, origin, stride));
            }
            next = Some(phase);
        }
        Err(Walk(count))
    }

    // A reconverging branch also needs the number of hits in a prefix.
    // Certify that its words are affine after at most one incoming sample.
    pub(super) fn counted(&self, orbit: &Orbit) -> bool {
        self.unit.clocks.iter().all(|c| {
            // A zero observation may store more differences than an order
            // observation. In either case certify the second difference.
            let second = c.rows.get(2).unwrap_or(&c.tail);
            second.is_empty() || orbit.step.left(second).iter().all(|&x| x == 0)
        })
    }

    pub(super) fn counts(&self, orbit: &Orbit, x: &[u64], bound: u64) -> super::paid_weights::Counts {
        let first = bound > 0 && self.unit.holds(x);
        let mut next = x.to_vec();
        if bound > 1 {
            orbit.step.advance(&mut next, &mut vec![0; x.len()]);
        }
        let word = |c: &Clock| if bound > 1 { c.word(&next, bound - 1) } else { [0; 2] };
        // A modular word is zero iff its unsigned value is below one.
        // Both predicates now use the same count, inverse and final arm.
        let lhs = word(&self.unit.clocks[0]);
        let (lhs, rhs, want_less) = match self.unit.test {
            Test::Zero(sense) => (lhs, [1, 0], sense == Divergence::Zero),
            Test::Order(test) => {
                let (a, b) = test.words(lhs, word(&self.unit.clocks[1]));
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
            Self::Order(_) => 2,
        }
    }
}

struct Phase {
    test: Test,
    clocks: Vec<Clock>,
}

impl Phase {
    fn new(rows: impl Iterator<Item = Row>, step: &Matrix, test: Test) -> Self {
        Self { test, clocks: rows.map(|g| Clock::new(g, step, test.terms())).collect() }
    }

    fn cost(&self) -> usize {
        if matches!(self.test, Test::Zero(Divergence::Nonzero)) {
            return 0;
        }
        if !self.certified() {
            return TERMS + 1;
        }
        self.clocks.iter().map(|c| c.rows.len()).sum()
    }

    fn certified(&self) -> bool {
        self.clocks.iter().all(|c| c.tail.is_empty())
    }

    fn at_stride(&self, step: &Matrix) -> Self {
        Self::new(self.clocks.iter().map(|c| c.rows[0].clone()), step, self.test)
    }

    fn holds(&self, x: &[u64]) -> bool {
        let read = |i: usize| observe(&self.clocks[i].rows[0], x);
        match self.test {
            Test::Zero(sense) => sense.holds(read(0)),
            Test::Order(test) => test.order(read(0), read(1)),
        }
    }

    fn solve(&self, x: &[u64], count: u64) -> Option<u64> {
        let c = &self.clocks[0];
        match self.test {
            Test::Zero(_) => {
                let n = (Window { lo: 0, hi: count - 1 }).coefficients((c.rows.len() - 1) as u8);
                let mut terms = [0; TERMS];
                for (out, row) in terms[..n].iter_mut().zip(&c.rows) {
                    *out = observe(row, x);
                }
                newton_clock::first_in_phase(&terms[..n], count - 1)
            }
            Test::Order(test) => test.first(c.word(x, count), self.clocks[1].word(x, count), count),
        }
    }

    // Find the first m consecutive zero observations of every tail.
    // A prefix preceding that certificate must still be inspected exactly.
    fn origin(&self, step: &Matrix, x: &[u64], limit: u64) -> Option<u64> {
        if self.certified() {
            return Some(0);
        }
        let mut v = x.to_vec();
        let mut tmp = vec![0; x.len()];
        let m = x.len() as u64;
        let mut start = 0;
        for j in 0..limit + m {
            if self.clocks.iter().any(|c| dot(&c.tail, &v) != 0) {
                start = j + 1;
                if start > limit {
                    break;
                }
            }
            if j + 1 == start + m {
                return Some(start);
            }
            step.advance(&mut v, &mut tmp);
        }
        None
    }

    // Use the first surviving bit of one residual after the transient.
    // Taking the stride before sampling removes powers of two from its
    // period. Hidden registers cannot force a longer observation period.
    fn period(&self, step: &Matrix, x: &[u64], stride: u64, room: u64) -> Option<u64> {
        let m = x.len();
        let mut v = x.to_vec();
        let mut tmp = vec![0; m];
        for _ in 0..64 * m {
            step.advance(&mut v, &mut tmp);
        }
        let jump = step.power(stride);
        for c in &self.clocks {
            if c.tail.is_empty() {
                continue;
            }
            // Select a phase containing a residual. Only the final check
            // with consecutive A iterates can certify all phases together.
            for _ in 0..m {
                if dot(&c.tail, &v) != 0 {
                    let mut samples = Vec::with_capacity(m + room as usize);
                    for _ in 0..m + room as usize {
                        samples.push(dot(&c.tail, &v));
                        jump.advance(&mut v, &mut tmp);
                    }
                    let bit = samples[..m].iter().map(|a| a.trailing_zeros()).min()?;
                    for a in &mut samples {
                        *a = (*a >> bit) & 1;
                    }
                    let period = (1..=room as usize).step_by(2).find(|&k| samples[..m] == samples[k..k + m])?;
                    return (period > 1).then_some(period as u64);
                }
                step.advance(&mut v, &mut tmp);
            }
        }
        None
    }

    fn search(&self, step: &Matrix, x: &[u64], count: u64, origin: u64, stride: u64) -> Option<u64> {
        let mut v = x.to_vec();
        let mut tmp = vec![0; x.len()];
        for j in 0..origin.min(count) {
            if self.holds(&v) {
                return Some(j);
            }
            step.advance(&mut v, &mut tmp);
        }
        let mut best = count;
        for j in origin..origin + stride {
            if j >= best {
                break;
            }
            if let Some(k) = self.solve(&v, 1 + (best - j - 1) / stride) {
                best = j + k * stride;
            }
            step.advance(&mut v, &mut tmp);
        }
        (best != count).then_some(best)
    }
}

struct Clock {
    rows: Vec<Row>,
    tail: Row,
}

impl Clock {
    fn new(mut g: Row, step: &Matrix, limit: usize) -> Self {
        let mut rows = Vec::new();
        loop {
            let mut next = step.left(&g);
            for (v, &a) in next.iter_mut().zip(&g) {
                *v = v.wrapping_sub(a);
            }
            rows.push(g);
            if next.iter().all(|&a| a == 0) {
                return Self { rows, tail: Vec::new() };
            }
            if rows.len() == limit {
                return Self { rows, tail: next };
            }
            g = next;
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
