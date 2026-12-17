//! A finite difference certificate for the actual normalized quiet lap.
//! Check Delta(h) = h after the lap minus h on the same source forms.
//! A vanishing higher difference proves the Newton series for every
//! entry, without recognizing any instruction sequence or probing ranks.
use crate::{
    cpu::{ARITHMETIC, Cpu, FlagTest, ZF, effect::{RegisterEffect, RegisterValue}},
    inline::InlineBuf,
    rule::EntryDecode,
    x86::{Alu, Instruction, Register, Width},
};
use super::{CutRefusal, observation::{Event, Grant, Window}};
mod newton_clock;
mod order_clock;
mod paid_weights;
use paid_weights::Weighted;

const UNIT: u8 = 16;
const ONE: (u8, u8) = (UNIT, UNIT);
pub(crate) const MAX_TRACE: usize = 24;

pub(crate) enum AfterStep {
    Continue,
    Reenter,
    Diverge,
}

/// In the quiet trace the instruction is paid once and reaches continuing.
/// Departure is determined by the real successor, not the branch encoding.
pub(crate) struct Step {
    next: u64,
    continuing: u64,
    completes_lap: bool,
    effect: RegisterEffect,
}
impl Step {
    pub(crate) fn apply(&self, cpu: &mut Cpu) -> AfterStep {
        let actual = self.effect.apply(cpu, self.next).unwrap_or(self.next);
        cpu.pc = actual;
        if actual != self.continuing { AfterStep::Diverge }
        else if self.completes_lap { AfterStep::Reenter }
        else { AfterStep::Continue }
    }
}

fn low_word(r: Register) -> bool { !r.high && r.index < 16 }
fn plain(value: RegisterValue) -> bool {
    match value {
        RegisterValue::Register(r) => low_word(r),
        RegisterValue::Immediate(_) => true,
    }
}

/// Extract canonical effects whose data and observations have a verifier
/// representation. A branch still needs the corresponding flag producer.
pub(crate) fn normalize(instruction: Instruction) -> Option<RegisterEffect> {
    let effect = RegisterEffect::from_decoded(instruction)?;
    let modeled = match effect {
        RegisterEffect::Move(Width::Qword, dst, src) => low_word(dst) && plain(src),
        RegisterEffect::Arithmetic(
            Alu::Add | Alu::Sub | Alu::Compare | Alu::Dec, Width::Qword, dst, src,
        ) => low_word(dst) && plain(src),
        RegisterEffect::Product(Width::Qword, dst, a, b) => low_word(dst) && plain(a) && plain(b),
        RegisterEffect::Branch { cc, .. } => {
            let flags = FlagTest::for_condition(cc);
            cc < 16 && (flags == FlagTest::Zero || OrderTest::from_flags(flags, false).is_some())
        }
        _ => false,
    };
    modeled.then_some(effect)
}

type Monomial = (u8, u8);
type Term = (Monomial, u64);

/// One exact ordered sparse form. Small supports stay on the stack; larger
/// ones spill without changing the algebra or the set of forms that fit.
#[derive(Clone, Default)]
struct Form(InlineBuf<Term, 4>);
impl PartialEq for Form {
    fn eq(&self, rhs: &Self) -> bool { self.0.as_slice() == rhs.0.as_slice() }
}
impl Eq for Form {}
impl Form {
    fn single(key: (u8, u8), c: u64) -> Self {
        let mut f = Self::default();
        f.add(key, c);
        f
    }
    fn variable(r: usize) -> Self { Self::single((r as u8, UNIT), 1) }
    fn read(value: RegisterValue, state: &[Self; 16]) -> Self {
        match value {
            RegisterValue::Register(r) => state[usize::from(r.index)].clone(),
            RegisterValue::Immediate(v) => Self::single(ONE, v),
        }
    }
    fn add(&mut self, key: Monomial, c: u64) {
        if c == 0 { return; }
        match self.0.binary_search_by_key(&key, |term| term.0) {
            Ok(i) => {
                let next = self.0[i].1.wrapping_add(c);
                if next == 0 { self.0.remove(i); } else { self.0[i].1 = next; }
            }
            Err(i) => self.0.insert(i, (key, c)),
        }
    }
    fn update(&mut self, rhs: &Self, subtract: bool) {
        for &(key, c) in rhs.0.iter() { self.add(key, if subtract { c.wrapping_neg() } else { c }); }
    }
    fn multiply(&self, rhs: &Self) -> Option<Self> {
        let mut product = Self::default();
        product.add_product(self, rhs, 1)?;
        Some(product)
    }
    fn add_product(&mut self, left: &Self, right: &Self, scale: u64) -> Option<()> {
        for &((a,b), c) in left.0.iter() {
            for &((x,y), d) in right.0.iter() {
                let value = c.wrapping_mul(d).wrapping_mul(scale);
                if value == 0 { continue; }
                let key = if b == UNIT && y == UNIT { (a.min(x), a.max(x)) }
                    else if a == UNIT { (x,y) }
                    else if x == UNIT { (a,b) }
                    // The representation limit is not intrinsic sequentiality.
                    else { return None };
                self.add(key, value);
            }
        }
        Some(())
    }
    fn after(&self, transfer: &[Self; 16]) -> Option<Self> {
        let mut out = Self::default();
        for &((a,b), c) in self.0.iter() {
            match (a,b) {
                (UNIT, UNIT) => out.add(ONE, c),
                (_, UNIT) => {
                    for &(term, weight) in transfer[usize::from(a)].0.iter() {
                        out.add(term, c.wrapping_mul(weight));
                    }
                }
                _ => out.add_product(&transfer[usize::from(a)], &transfer[usize::from(b)], c)?,
            }
        }
        Some(out)
    }
    fn constant(&self) -> Option<u64> {
        match self.0.as_slice() {
            [] => Some(0),
            [(ONE, word)] => Some(*word),
            _ => None,
        }
    }
    fn is_variable(&self, r: usize) -> bool {
        self.0.as_slice() == [((r as u8, UNIT), 1)]
    }
    fn value(&self, state: &[u64; 16]) -> u64 {
        let v = |r: u8| if r == UNIT { 1 } else { state[usize::from(r)] };
        self.0.iter().fold(0u64, |acc, &((a,b), c)| acc.wrapping_add(c.wrapping_mul(v(a)).wrapping_mul(v(b))))
    }
}

const TERMS: usize = 4;

struct Series {
    origin: u64,
    terms: Vec<Form>,
}

impl Series {
    fn differences(mut form: Form, transfer: &[Form; 16], limit: usize) -> Option<Vec<Form>> {
        let mut terms = Vec::new();
        while !form.0.is_empty() {
            if terms.len() == limit { return None; }
            let mut next = form.after(transfer)?;
            for &(key, coefficient) in form.0.iter() { next.add(key, coefficient.wrapping_neg()); }
            terms.push(form);
            form = next;
        }
        Some(terms)
    }

    fn bounded(form: &Form, transfer: &[Form; 16], limit: usize) -> Option<Self> {
        if let Some(terms) = Self::differences(form.clone(), transfer, limit) {
            return Some(Self { origin: 0, terms });
        }
        // First step need not preserve an incoming scratch value. Certify
        // the orbit one lap later and retain a separate exact rank zero.
        let terms = Self::differences(form.after(transfer)?, transfer, limit)?;
        Some(Self { origin: 1, terms })
    }

    fn verify(form: &Form, transfer: &[Form; 16]) -> Option<Self> {
        Self::bounded(form, transfer, TERMS)
    }

    fn coefficient(&self, i: usize, from: u64, evaluate: &mut impl FnMut(&Form) -> u64) -> u64 {
        debug_assert!(from >= self.origin && from - self.origin <= 1);
        let Some(term) = self.terms.get(i) else { return 0; };
        if from != self.origin && let Some(next) = self.terms.get(i + 1) {
            // Translation by one, only for a funded coefficient.
            let mut shifted = term.clone();
            shifted.update(next, false);
            evaluate(&shifted)
        } else { evaluate(term) }
    }

    fn evaluate(&self, state: &[u64; 16], binomials: &[u64; TERMS]) -> u64 {
        self.terms.iter().zip(binomials).fold(0u64, |result, (term, &binomial)|
            result.wrapping_add(term.value(state).wrapping_mul(binomial)))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Divergence { Nonzero, Zero }
impl Divergence {
    fn holds(self, value: u64) -> bool { (value == 0) == (self == Self::Zero) }
}

/// After CMP/SUB the ordered predicates are unsigned or signed, strict
/// or weak. Reverse the operands to express the weak forms as complements
/// of strict order. Bias signed words by 2^63 before comparing unsigned.
#[derive(Clone, Copy, PartialEq, Eq)]
struct OrderTest { bias: u64, reverse: bool, want_less: bool }
impl OrderTest {
    fn from_flags(flags: FlagTest, inverted: bool) -> Option<Self> {
        let (signed, reverse) = match flags {
            FlagTest::Borrow => (false, false),
            FlagTest::BorrowOrZero => (false, true),
            FlagTest::SignedLess => (true, false),
            FlagTest::SignedLessOrZero => (true, true),
            _ => return None,
        };
        Some(Self { bias: u64::from(signed) << 63, reverse, want_less: inverted == reverse })
    }

    fn order(self, lhs: u64, rhs: u64) -> bool {
        let (x, y) = if self.reverse { (rhs, lhs) } else { (lhs, rhs) };
        ((x ^ self.bias) < (y ^ self.bias)) == self.want_less
    }

    fn words(self, mut lhs: [u64; 2], mut rhs: [u64; 2]) -> ([u64; 2], [u64; 2]) {
        if self.reverse { std::mem::swap(&mut lhs, &mut rhs); }
        lhs[0] ^= self.bias;
        rhs[0] ^= self.bias;
        (lhs, rhs)
    }

    fn first(self, lhs: [u64; 2], rhs: [u64; 2], count: u64) -> Option<u64> {
        let (lhs, rhs) = self.words(lhs, rhs);
        order_clock::first(lhs, rhs, count, self.want_less)
    }
}

struct ObservationRow {
    initial: Form,
    series: Series,
}
impl ObservationRow {
    fn verify(initial: Form, transfer: &[Form; 16], terms: usize) -> Option<Self> {
        let series = Series::bounded(&initial, transfer, terms)?;
        Some(Self { initial, series })
    }
}

struct Relation {
    test: OrderTest,
    lhs: ObservationRow,
    rhs: ObservationRow,
}
impl Relation {
    fn verify(test: OrderTest, [lhs,rhs]: [Form; 2], transfer: &[Form; 16]) -> Option<Self> {
        Some(Self { test, lhs: ObservationRow::verify(lhs, transfer, 2)?,
            rhs: ObservationRow::verify(rhs, transfer, 2)? })
    }

    fn first(&self, window: Window, evaluate: &mut impl FnMut(&Form) -> u64) -> Option<u64> {
        let from = window.lo.max(self.lhs.series.origin).max(self.rhs.series.origin);
        if from != window.lo && self.test.order(evaluate(&self.lhs.initial), evaluate(&self.rhs.initial)) {
            return Some(window.lo);
        }
        if from > window.hi { return None; }
        let lhs = self.lhs.series.coefficient(0, from, evaluate);
        let rhs = self.rhs.series.coefficient(0, from, evaluate);
        // Read slopes only after the actual first funded rank fails.
        if self.test.order(lhs, rhs) { return Some(from); }
        if from == window.hi { return None; }
        let left = [lhs, self.lhs.series.coefficient(1, from, evaluate)];
        let right = [rhs, self.rhs.series.coefficient(1, from, evaluate)];
        self.test.first(left, right, window.hi - from + 1).map(|local| from + local)
    }
}

#[derive(PartialEq, Eq)]
enum ObservedForm {
    Zero(Divergence, Form),
    Order(OrderTest, Box<[Form; 2]>),
}
impl ObservedForm {
    fn unchanged_by(&self, shift: &[Form; 16]) -> bool {
        let fixed = |form: &Form| form.after(shift).as_ref() == Some(form);
        match self {
            Self::Zero(_, form) => fixed(form),
            Self::Order(_, pair) => pair.iter().all(fixed),
        }
    }
}

/// Apply symbolic canonical effects independently of the ordered control
/// decision. The same transition is used when checking either arm.
struct Symbols {
    forms: [Form; 16],
    last_zero: Option<Form>,
    last_order: Option<[Form; 2]>,
    killed_flags: u64,
    uses_order: bool,
}
impl Symbols {
    fn new(uses_order: bool) -> Self {
        Self { forms: std::array::from_fn(Form::variable), last_zero: None, last_order: None,
            killed_flags: 0, uses_order }
    }

    fn apply(&mut self, effect: RegisterEffect) -> Option<()> {
        let written = effect.written_arithmetic_flags();
        self.killed_flags |= written;
        if written & ZF != 0 { self.last_zero = None; }
        if written != 0 { self.last_order = None; }
        match effect {
            RegisterEffect::Move(_, dst, src) =>
                self.forms[usize::from(dst.index)] = Form::read(src, &self.forms),
            RegisterEffect::Product(_, dst, a, b) => {
                self.forms[usize::from(dst.index)] =
                    Form::read(a, &self.forms).multiply(&Form::read(b, &self.forms))?;
            }
            RegisterEffect::Arithmetic(op, _, dst, src) => {
                let rhs = Form::read(src, &self.forms);
                let lhs = &mut self.forms[usize::from(dst.index)];
                if self.uses_order && matches!(op, Alu::Compare | Alu::Sub) {
                    self.last_order = Some([lhs.clone(), rhs.clone()]);
                }
                match op {
                    Alu::Compare => {
                        let mut z = lhs.clone();
                        z.update(&rhs, true);
                        self.last_zero = Some(z);
                    }
                    Alu::Add | Alu::Sub | Alu::Dec => {
                        if op == Alu::Dec && !matches!(src, RegisterValue::Immediate(1)) { return None; }
                        lhs.update(&rhs, op != Alu::Add);
                        self.last_zero = Some(lhs.clone());
                    }
                    _ => return None,
                }
            }
            RegisterEffect::Branch { .. } => {}
        }
        Some(())
    }

    fn departure(&self, cc: u8, quiet_taken: bool) -> Option<ObservedForm> {
        let flags = FlagTest::for_condition(cc);
        let inverted = (cc & 1 != 0) ^ quiet_taken;
        if flags == FlagTest::Zero {
            let sense = if inverted { Divergence::Nonzero } else { Divergence::Zero };
            Some(ObservedForm::Zero(sense, self.last_zero.clone()?))
        } else {
            Some(ObservedForm::Order(OrderTest::from_flags(flags, inverted)?,
                Box::new(self.last_order.as_ref()?.clone())))
        }
    }
}
enum Observation {
    Zero(Divergence, ObservationRow),
    Order(Box<Relation>),
}
struct Observer {
    position: u32,
    observation: Observation,
}
impl Observer {
    fn verify(position: u32, claim: ObservedForm, transfer: &[Form; 16]) -> Option<Self> {
        let observation = match claim {
            ObservedForm::Zero(sense, initial) =>
                Observation::Zero(sense, ObservationRow::verify(initial, transfer, TERMS)?),
            ObservedForm::Order(test, forms) => Observation::Order(Box::new(Relation::verify(test, *forms, transfer)?)),
        };
        Some(Self { position, observation })
    }

    fn priority(&self) -> u8 {
        match &self.observation {
            Observation::Zero(Divergence::Nonzero, _) => 0,
            Observation::Zero(Divergence::Zero, _) => 1,
            Observation::Order(_) => 2,
        }
    }

    fn first(&self, mut window: Window, evaluate: &mut impl FnMut(&Form) -> u64) -> Option<u64> {
        let (sense, row) = match &self.observation {
            Observation::Zero(sense, row) => (*sense, row),
            Observation::Order(relation) => return relation.first(window, evaluate),
        };
        if window.lo < row.series.origin {
            if sense.holds(evaluate(&row.initial)) { return Some(0); }
            window.lo = row.series.origin;
            if window.lo > window.hi { return None; }
        }
        let length = row.series.terms.len();
        let count = window.coefficients(length.saturating_sub(1) as u8).min(length);
        let values = (0..count).map(|i| row.series.coefficient(i, window.lo, evaluate));
        let relative = match sense {
            Divergence::Nonzero => newton_clock::first_nonzero(values),
            Divergence::Zero => {
                let mut coefficients = [0; TERMS];
                for (out, value) in coefficients.iter_mut().zip(values) { *out = value; }
                newton_clock::first_zero(coefficients, 0, window.hi - window.lo)
            }
        };
        relative.map(|relative| window.lo + relative)
    }
}

pub(crate) struct Polynomial {
    pub steps: Vec<Step>,
    rows: [Option<Series>; 16],
    observers: Vec<Observer>,
    weighted: Option<Box<Weighted>>,
}

pub(crate) struct PrefixPlan {
    pub paid: u32,
    pub skipped_paid: u32,
    pub skipped_laps: u64,
    pub skipped_short_laps: u64,
    pub leaves: bool,
}

impl Polynomial {
    pub(super) fn verify(trace: &[EntryDecode], head: u64, end: u64) -> Option<Self> {
        if trace.is_empty() || trace.len() > MAX_TRACE { return None; }
        let mut steps = Vec::new();
        let mut observers = Vec::new();
        // Equalities do not need a pair of operand snapshots.
        let uses_order = trace.iter().any(|d| matches!(d.record().rule.instruction, Instruction::Branch(cc, _)
            if OrderTest::from_flags(FlagTest::for_condition(cc), false).is_some()));
        let mut symbols = Symbols::new(uses_order);
        for (position, decoded) in trace.iter().enumerate() {
            let ins = decoded.record().rule;
            let next = decoded.pc().checked_add(u64::from(ins.length))?;
            let effect = normalize(ins.instruction)?;
            let successor = trace.get(position + 1);
            let continuing = successor.map_or(head, EntryDecode::pc);
            if !matches!(effect, RegisterEffect::Branch { .. }) && next != continuing { return None; }
            symbols.apply(effect)?;
            if let RegisterEffect::Branch { cc, displacement } = effect {
                let target = Cpu::branch_destination(next, displacement);
                if target != continuing && next != continuing { return None; }
                if target != next {
                    let quiet_taken = target == continuing;
                    let actual_other = if quiet_taken { next } else { target };
                    // An internal departure must land at an exact witness.
                    // Unless certified below, that cut reauthorizes there.
                    if (head..end).contains(&actual_other)
                        && trace.binary_search_by_key(&actual_other, EntryDecode::pc).is_err()
                    { return None; }
                    observers.push((position as u32, symbols.departure(cc, quiet_taken)?));
                }
            }
            steps.push(Step { next, continuing, completes_lap: successor.is_none(), effect });
        }
        // These accepted arithmetic transfers never read an incoming flag
        // as a data input. All arithmetic flags must be overwritten in a
        // quiet lap so only one preceding lap is needed on restoration.
        if symbols.killed_flags != ARITHMETIC { return None; }

        let forms = &symbols.forms;
        let mut rows = std::array::from_fn(|_| None);
        for (r, form) in forms.iter().enumerate() {
            if !form.is_variable(r) { rows[r] = Some(Series::verify(&Form::variable(r), forms)?); }
        }
        let weighted = Weighted::verify(trace, &steps, &observers, forms).map(Box::new);
        let mut observers = observers.into_iter()
            .filter(|(position, _)| weighted.as_ref().is_none_or(|w| w.fork != *position))
            .map(|(position, claim)| Observer::verify(position, claim, forms))
            .collect::<Option<Vec<_>>>()?;
        // Cheap certificates can bound expensive ones. Grant still selects
        // the first pair (lap, position), not the first query.
        if observers.iter().any(|o| o.priority() == 0) {
            observers.sort_unstable_by_key(|o| (o.priority(), o.position));
        }
        Some(Self { steps, rows, observers, weighted })
    }

    pub(crate) fn join(&self, at: u32, pc: u64) -> Option<u32> {
        let weighted = self.weighted.as_ref()?;
        (weighted.fork == at && weighted.join_pc == pc).then_some(weighted.join)
    }

    pub(crate) fn prefix(&self, state: &[u64; 16], budget: u32) -> Result<PrefixPlan, CutRefusal> {
        let length = self.steps.len() as u32;
        if let Some(weighted) = &self.weighted {
            return weighted.prefix(&self.observers[0], state, length, budget);
        }
        let grant = Grant { length, start: 0, budget };
        let event = self.first_event(state, grant)?;
        let paid = event.map_or(budget, |hit| grant.paid(hit));
        let skip = (paid.saturating_sub(1) / length).saturating_sub(1);
        Ok(PrefixPlan { paid, skipped_paid: skip * length, skipped_laps: u64::from(skip),
            skipped_short_laps: 0, leaves: event.is_some() })
    }

    pub(crate) fn advance_prefix(&self, state: &[u64; 16], prefix: &PrefixPlan) -> [u64; 16] {
        let mut result = self.advance(state, prefix.skipped_laps);
        if let Some(weighted) = &self.weighted {
            for (word, delta) in result.iter_mut().zip(weighted.delta) {
                *word = word.wrapping_add(delta.wrapping_mul(prefix.skipped_short_laps));
            }
        }
        result
    }

    fn advance(&self, state: &[u64; 16], rank: u64) -> [u64; 16] {
        if rank == 0 { return *state; }
        debug_assert!(rank <= u64::from(u32::MAX));
        let binomials = |k: u64| {
            let n = u128::from(k);
            [1, k, (n * n.saturating_sub(1) / 2) as u64,
                (n * n.saturating_sub(1) * n.saturating_sub(2) / 6) as u64]
        };
        let at = [binomials(rank), binomials(rank-1)];
        std::array::from_fn(|i| self.rows[i].as_ref().map_or(state[i], |law|
            law.evaluate(state, &at[law.origin as usize])))
    }

    fn first_event(&self, state: &[u64; 16], grant: Grant) -> Result<Option<Event>, CutRefusal> {
        self.first_event_with(grant, |form| form.value(state))
    }

    fn first_event_with(
        &self, grant: Grant, mut evaluate: impl FnMut(&Form) -> u64,
    ) -> Result<Option<Event>, CutRefusal> {
        grant.earliest(self.observers.iter().map(|o| (o.position, o)),
            |observer, window| observer.first(window, &mut evaluate))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> Polynomial {
        let mut transfer = std::array::from_fn(Form::variable);
        for r in [0,1] { transfer[r].add(ONE, 1); }
        let observers = [(1,0,1), (3,1,0)].into_iter().map(|(position, reg, target)| {
            let mut zero = Form::variable(reg);
            zero.add(ONE, 0u64.wrapping_sub(target));
            Observer::verify(position, ObservedForm::Zero(Divergence::Zero, zero), &transfer).unwrap()
        }).collect();
        Polynomial { steps: Vec::new(), rows: std::array::from_fn(|_| None), observers, weighted: None }
    }

    #[test]
    fn ordered_flags_are_the_same_after_compare_and_subtract() {
        let edges = [0, 1, 2, (1u64 << 63)-1, 1u64 << 63, (1u64 << 63)+1, u64::MAX-1, u64::MAX];
        for op in [Alu::Compare, Alu::Sub] {
            for lhs in edges { for rhs in edges {
                let (_, flags) = Cpu::arithmetic_result(0x8d7, op, Width::Qword, lhs, rhs);
                let cpu = Cpu { flags, ..Cpu::default() };
                for cc in [2,3,6,7,12,13,14,15] {
                    for quiet_taken in [false,true] {
                        let test = OrderTest::from_flags(FlagTest::for_condition(cc), (cc & 1 != 0) ^ quiet_taken).unwrap();
                        assert_eq!(test.order(lhs,rhs), cpu.condition(cc) != quiet_taken);
                    }
                }
            }}
        }
    }

    #[test]
    fn ordered_clock_keeps_live_rank_zero_and_only_funded_coefficients() {
        let mut transfer = std::array::from_fn(Form::variable);
        transfer[0].add(ONE, 1);
        transfer[1] = Form::variable(0);
        transfer[1].add(ONE, 2);
        let test = OrderTest::from_flags(FlagTest::Borrow, false).unwrap();
        let claim = || ObservedForm::Order(test, Box::new([Form::variable(0), Form::variable(1)]));
        let observer = Observer::verify(1, claim(), &transfer).unwrap();
        let mut state = [0;16];
        state[0] = 2;
        state[1] = 1;
        let mut seen = 0;
        assert_eq!(observer.first(Window { lo: 0, hi: 0 }, &mut |f| { seen += 1; f.value(&state) }), None);
        assert_eq!(seen,2);
        assert_eq!(observer.first(Window { lo: 0, hi: 1 }, &mut |f| f.value(&state)), Some(1));
        assert_eq!(observer.first(Window { lo: 1, hi: 1 }, &mut |f| f.value(&state)), Some(1));
        state[1] = 7;
        assert_eq!(observer.first(Window { lo: 0, hi: 1 }, &mut |f| f.value(&state)), Some(0));

        transfer[0] = Form::variable(0);
        transfer[0].update(&Form::variable(2), false);
        transfer[2].add(ONE, 1);
        // Order needs affine words, not merely a quadratic modular row.
        assert!(Observer::verify(1, claim(), &transfer).is_none());
    }

    #[test]
    fn scattered_coefficients_spill_without_changing_ring_cancellation() {
        let mut f = Form::default();
        for r in (0..16).rev() {
            f.add((r, UNIT), u64::MAX);
        }
        for r in (0..16).filter(|r| *r != 7) {
            f.add((r, UNIT), 1);
        }
        f.add((7, UNIT), 2);
        assert!(f.is_variable(7));
        assert!(f.clone().is_variable(7));
        assert_eq!(f.multiply(&f).unwrap().value(&[u64::MAX; 16]), 1);
    }

    #[test]
    fn no_unfunded_coefficients_and_an_interrupted_clock_is_rebased() {
        let plan = plan();
        for (start,budget,expected,samples) in [
            (0,1,None,0),
            (0,2,None,1),
            (0,4,Some(Event { lap: 0, position: 3 }),2),
            (3,3,Some(Event { lap: 0, position: 3 }),2),
        ] {
            let mut seen = 0;
            let found = plan.first_event_with(Grant { length: 4, start, budget }, |form| {
                seen += 1;
                form.value(&[0; 16])
            }).unwrap();
            assert_eq!(found, expected);
            assert_eq!(seen, samples);
        }
    }

    #[test]
    fn first_nonzero_clips_zero_search_without_hiding_an_earlier_position() {
        let mut transfer = std::array::from_fn(Form::variable);
        transfer[0].add(ONE, 1);
        let mut earlier = Form::variable(0);
        earlier.add(ONE, u64::MAX);
        let observers = vec![
            Observer::verify(3, ObservedForm::Zero(Divergence::Nonzero, Form::variable(0)), &transfer).unwrap(),
            Observer::verify(1, ObservedForm::Zero(Divergence::Zero, earlier), &transfer).unwrap(),
        ];
        let p = Polynomial { steps: Vec::new(), rows: std::array::from_fn(|_| None), observers, weighted: None };
        assert_eq!(p.first_event(&[0;16], Grant { length: 4, start: 0, budget: 5 }).unwrap(), None);
        assert_eq!(p.first_event(&[0;16], Grant { length: 4, start: 0, budget: 8 }).unwrap(),
            Some(Event { lap: 1, position: 1 }));
        let mut seen = 0;
        let mut state = [0;16];
        state[0] = 4;
        assert_eq!(p.first_event_with(Grant { length: 4, start: 2, budget: 1_000_000 }, |form| {
            seen += 1;
            form.value(&state)
        }).unwrap(), Some(Event { lap: 0, position: 3 }));
        assert_eq!(seen, 1);
    }

    #[test]
    fn a_rank_zero_sample_cannot_be_substituted_with_an_overwritten_value() {
        let mut transfer = std::array::from_fn(Form::variable);
        transfer[1] = Form::variable(0);
        transfer[0].add(ONE, 1);
        let observer = Observer::verify(1, ObservedForm::Zero(Divergence::Zero, Form::variable(1)), &transfer).unwrap();
        let Observation::Zero(_, row) = &observer.observation else { panic!("expected equality row") };
        assert_eq!(row.series.origin, 1);
        let plan = Polynomial {
            steps: Vec::new(),
            rows: std::array::from_fn(|_| None),
            observers: vec![observer],
            weighted: None,
        };
        let mut state = [0; 16];
        state[1] = 27;
        assert_eq!(plan.first_event(&state, Grant { length: 4, start: 0, budget: 2 }).unwrap(), None);
        assert_eq!(plan.first_event(&state, Grant { length: 4, start: 0, budget: 6 }).unwrap(),
            Some(Event { lap: 1, position: 1 }));
        state[1] = 0;
        assert_eq!(plan.first_event(&state, Grant { length: 4, start: 0, budget: 6 }).unwrap(),
            Some(Event { lap: 0, position: 1 }));
    }
}
