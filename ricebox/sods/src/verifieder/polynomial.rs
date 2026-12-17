//! A finite difference certificate for the actual normalized quiet lap.
//! Check Delta(h) = h after the lap minus h on the same source forms.
//! A vanishing higher difference proves the Newton series for every
//! entry, without recognizing any instruction sequence or probing ranks.
use crate::{
    cpu::{ARITHMETIC, Cpu, ZF, effect::{RegisterEffect, RegisterValue}},
    inline::InlineBuf,
    rule::EntryDecode,
    x86::{Alu, Instruction, Register, Width},
};
use super::{CutRefusal, observation::{Event, Grant}};
mod newton_clock;

const UNIT: u8 = 16;
const ONE: (u8, u8) = (UNIT, UNIT);
pub(crate) const MAX_TRACE: usize = 24;

pub(crate) struct Step {
    pub next: u64,
    pub effect: RegisterEffect,
}

fn low_word(r: Register) -> bool { !r.high && r.index < 16 }
fn plain(value: RegisterValue) -> bool {
    match value {
        RegisterValue::Register(r) => low_word(r),
        RegisterValue::Immediate(_) => true,
    }
}

/// The ring proof currently describes full-width bits and ZF. Other
/// canonical effects remain executable, but have no certificate here.
pub(crate) fn normalize(instruction: Instruction) -> Option<RegisterEffect> {
    let effect = RegisterEffect::from_decoded(instruction)?;
    let modeled = match effect {
        RegisterEffect::Move(Width::Qword, dst, src) => low_word(dst) && plain(src),
        RegisterEffect::Arithmetic(
            Alu::Add | Alu::Sub | Alu::Compare | Alu::Dec, Width::Qword, dst, src,
        ) => low_word(dst) && plain(src),
        RegisterEffect::Product(Width::Qword, dst, a, b) => low_word(dst) && plain(a) && plain(b),
        RegisterEffect::Branch { cc: 4 | 5, .. } => true,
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
    fn differences(mut form: Form, transfer: &[Form; 16]) -> Option<Vec<Form>> {
        let mut terms = Vec::new();
        while !form.0.is_empty() {
            if terms.len() == TERMS { return None; }
            let mut next = form.after(transfer)?;
            for &(key, coefficient) in form.0.iter() { next.add(key, coefficient.wrapping_neg()); }
            terms.push(form);
            form = next;
        }
        Some(terms)
    }

    fn verify(form: &Form, transfer: &[Form; 16]) -> Option<Self> {
        if let Some(terms) = Self::differences(form.clone(), transfer) {
            return Some(Self { origin: 0, terms });
        }
        // First step need not preserve an incoming scratch value. Certify
        // the orbit one lap later and retain a separate exact rank zero.
        let terms = Self::differences(form.after(transfer)?, transfer)?;
        Some(Self { origin: 1, terms })
    }

    fn evaluate(&self, state: &[u64; 16], binomials: &[u64; TERMS]) -> u64 {
        self.terms.iter().zip(binomials).fold(0u64, |result, (term, &binomial)|
            result.wrapping_add(term.value(state).wrapping_mul(binomial)))
    }
}

struct Observer {
    position: u32,
    initial: Form,
    series: Series,
}
impl Observer {
    fn verify(position: u32, initial: Form, transfer: &[Form; 16]) -> Option<Self> {
        let series = Series::verify(&initial, transfer)?;
        Some(Self { position, initial, series })
    }
}

pub(crate) struct Polynomial {
    pub steps: Vec<Step>,
    rows: [Option<Series>; 16],
    observers: Vec<Observer>,
}

impl Polynomial {
    pub(super) fn verify(trace: &[EntryDecode], head: u64, end: u64) -> Option<Self> {
        if trace.len() > MAX_TRACE { return None; }
        let mut forms = std::array::from_fn(Form::variable);
        let mut steps = Vec::new();
        let mut observers = Vec::new();
        let mut last_zero = None;
        let mut killed_flags = 0;
        for (position, decoded) in trace.iter().enumerate() {
            let ins = decoded.record().rule;
            let next = decoded.pc().checked_add(u64::from(ins.length))?;
            let effect = normalize(ins.instruction)?;
            let written = effect.written_arithmetic_flags();
            killed_flags |= written;
            if written & ZF != 0 { last_zero = None; }
            match effect {
                RegisterEffect::Move(_, dst, src) => forms[usize::from(dst.index)] = Form::read(src, &forms),
                RegisterEffect::Product(_, dst, a, b) => {
                    forms[usize::from(dst.index)] = Form::read(a, &forms).multiply(&Form::read(b, &forms))?;
                }
                RegisterEffect::Arithmetic(op, _, dst, src) => {
                    let rhs = Form::read(src, &forms);
                    let lhs = &mut forms[usize::from(dst.index)];
                    match op {
                        Alu::Compare => {
                            let mut z = lhs.clone();
                            z.update(&rhs, true);
                            last_zero = Some(z);
                        }
                        Alu::Add | Alu::Sub | Alu::Dec => {
                            if op == Alu::Dec && !matches!(src, RegisterValue::Immediate(1)) { return None; }
                            lhs.update(&rhs, op != Alu::Add);
                            last_zero = Some(lhs.clone());
                        }
                        _ => return None,
                    }
                }
                RegisterEffect::Branch { cc, displacement } => {
                    // A quiet lap follows forward fallthroughs and the one
                    // closing JNZ. All other taken edges must leave the cut.
                    let target = Cpu::branch_destination(next, displacement);
                    if position + 1 == trace.len() {
                        if cc != 5 || target != head { return None; }
                    } else if cc != 4 || (head..end).contains(&target) {
                        return None;
                    }
                    observers.push((position as u32, last_zero.clone()?));
                }
            }
            steps.push(Step { next, effect });
        }
        if !matches!(steps.last()?.effect, RegisterEffect::Branch { .. }) { return None; }
        // These accepted arithmetic transfers never read an incoming flag
        // as a data input. All arithmetic flags must be overwritten in a
        // quiet lap so only one preceding lap is needed on restoration.
        if killed_flags != ARITHMETIC { return None; }

        let mut rows = std::array::from_fn(|_| None);
        for (r, form) in forms.iter().enumerate() {
            if !form.is_variable(r) { rows[r] = Some(Series::verify(&Form::variable(r), &forms)?); }
        }
        let observers = observers.into_iter().map(|(position, zero)|
            Observer::verify(position, zero, &forms)).collect::<Option<Vec<_>>>()?;
        Some(Self { steps, rows, observers })
    }

    pub(crate) fn advance(&self, state: &[u64; 16], rank: u64) -> [u64; 16] {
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

    pub(crate) fn first_event(&self, state: &[u64; 16], grant: Grant) -> Result<Option<Event>, CutRefusal> {
        self.first_event_with(grant, |form| form.value(state))
    }

    fn first_event_with(
        &self, grant: Grant, mut evaluate: impl FnMut(&Form) -> u64,
    ) -> Result<Option<Event>, CutRefusal> {
        grant.earliest(self.observers.iter().map(|o| (o.position, o)), |o, mut window| {
            if window.lo < o.series.origin {
                if evaluate(&o.initial) == 0 { return Some(0); }
                window.lo = o.series.origin;
                if window.lo > window.hi { return None; }
            }
            // The interrupted entry has a local lower bound of at most
            // one. The bound is fixed before even evaluating the forms.
            let terms = &o.series.terms;
            let degree = terms.len().saturating_sub(1) as u8;
            let count = window.coefficients(degree);
            let mut coefficients = [0; TERMS];
            for (i, (out, term)) in coefficients[..count].iter_mut().zip(terms).enumerate() {
                if window.lo != o.series.origin && let Some(next) = terms.get(i + 1) {
                    // Newton translation by one, materialized only for a funded coefficient.
                    let mut shifted = term.clone();
                    shifted.update(next, false);
                    *out = evaluate(&shifted);
                } else { *out = evaluate(term); }
            }
            newton_clock::first_zero(coefficients, 0, window.hi - window.lo)
                .map(|relative| window.lo + relative)
        })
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
            Observer::verify(position, zero, &transfer).unwrap()
        }).collect();
        Polynomial { steps: Vec::new(), rows: std::array::from_fn(|_| None), observers }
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
    fn a_rank_zero_sample_cannot_be_substituted_with_an_overwritten_value() {
        let mut transfer = std::array::from_fn(Form::variable);
        transfer[1] = Form::variable(0);
        transfer[0].add(ONE, 1);
        let observer = Observer::verify(1, Form::variable(1), &transfer).unwrap();
        assert_eq!(observer.series.origin, 1);
        let plan = Polynomial {
            steps: Vec::new(),
            rows: std::array::from_fn(|_| None),
            observers: vec![observer],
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
