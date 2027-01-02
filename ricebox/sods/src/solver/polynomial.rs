//! A grant names one paid prefix, including a final partial run or exit.
use super::{
    CutRefusal,
    observation::{Event, Grant, Window},
};
use crate::{
    ir::{Op, writes_destination},
    arch::x86::{
        Cpu, FlagTest, ZF,
    },
    support::inline_storage::InlineBuf,
    exec::rules::EntryDecode,
    arch::x86::decode::{Alu, Instruction, Operand, Register, Shift, Width},
};
use std::cell::{Cell, Ref, RefCell};
mod forms;
use super::{coset, order_clock};
mod orbit;
mod paid_weights;
use forms::{Form, ONE};
use orbit::{Orbit, Test};
use paid_weights::Discount;
mod independent;
mod symbols;
use independent::Independent;
use symbols::Symbols;

pub(crate) struct Polynomial {
    pub steps: Vec<Step>,
    // Registers overwritten after the exit before any read, and the
    // instructions that overwrite them. A grant then ends past them.
    // The exit edge, and once read: registers that the exit block
    // overwrites before any read, and how many instructions it takes.
    exit: Option<u64>,
    dead: std::cell::OnceCell<(u16, u32)>,
    // The work to the exit, when a grant was refused for lack of it.
    wanted: Cell<u32>,
    pub length: u32,
    pub(crate) laps: Vec<Lap>,
    pub(crate) cyclic: bool,
    last: Cell<Option<(u64, usize, u32)>>,
}

// Steps are stored once in address order. A lap is a path through
// that tape, with its own paid ordinals and read-only parameters.
pub(crate) struct Lap {
    end: usize,
    omit: std::ops::Range<usize>,
    pub(crate) length: u32,
    dead: Cell<u16>,
    model: RefCell<Option<Binding>>,
}

// Rejected shapes depend on the same read-only words as accepted ones.
// A changing induction variable must not trigger another proof attempt.
struct Binding {
    constants: Vec<(usize, u64)>,
    model: Option<Model>,
}

impl Lap {
    fn new(steps: &[Step], omit: std::ops::Range<usize>) -> Self {
        let length = steps.last().unwrap().ordinal + steps.last().unwrap().count
            - steps[omit.clone()].iter().map(|s| s.count).sum::<u32>();
        Self { end: steps.len(), omit, length, dead: Cell::new(0), model: RefCell::new(None) }
    }

    pub(crate) fn model(&self, steps: &[Step], state: &[u64; 16]) -> Ref<'_, Option<Model>> {
        if self.model.borrow().as_ref().is_none_or(|m| m.constants.iter().any(|&(r, v)| state[r] != v)) {
            let steps = &steps[..self.end];
            let projected;
            let path = if self.omit.is_empty() {
                steps
            } else {
                let mut ordinal = 0;
                projected = steps[..self.omit.start]
                    .iter()
                    .chain(&steps[self.omit.end..])
                    .map(|s| {
                        let step = Step { ordinal, ..*s };
                        ordinal += s.count;
                        step
                    })
                    .collect::<Vec<_>>();
                &projected
            };
            let linear = independent::Gf2::of(path).map_or(0, |g| g.members.iter().fold(0, |m, &r| m | 1 << r));
            let symbols = |isolated| { let mut s = Symbols::new(path, state); s.isolated = isolated; s };
            let first = symbols(linear);
            let inputs = path.iter().fold(0, |mask, s| mask | s.effect.registers()) & !first.written;
            let constants = |named: u16| (0..16).filter(|i| inputs & !named & (1 << i) != 0)
                .map(|i| (i, state[i])).collect();
            let build = |s| Model::build(path, self.length, state, s, self.omit.is_empty(), self.dead.get());
            // A word that is only added or compared keeps its name, so the
            // model serves every value: a bound that an outer loop moves,
            // for one. A model with a short arm may need the word.
            let named = if first.projected == 0 { named(path, linear) & inputs } else { 0 };
            let general = (named != 0).then(|| { let mut s = symbols(linear); s.name(named); build(s) }).flatten();
            let arm = |m: &Model| m.discount.is_some();
            let (constants, model) = match general {
                Some(m) if arm(&m) || m.orbit.guards.len() != 2 => (constants(named), Some(m)),
                general => match build(first) {
                    Some(m) if general.is_none() || arm(&m) => (constants(0), Some(m)),
                    _ if general.is_some() => (constants(named), general),
                    // A group iterated to its cycle only where the forms do not close.
                    _ => (constants(0), independent::Cyclic::of(path, linear).and_then(|c| build(symbols(linear | c.members)))),
                },
            };
            self.model.replace(Some(Binding { constants, model }));
        }
        Ref::map(self.model.borrow(), |slot| &slot.as_ref().unwrap().model)
    }
}

pub(crate) struct Model {
    length: u32,
    independent: Vec<Independent>,
    // The earliest straight prefix that replaces every flag written
    // by a lap. Publishing that prefix needs no preceding flag replay.
    flags_after: u32,
    offer: RefCell<Option<Offer>>,
    orbit: Orbit,
    discount: Option<Discount>,
    outputs: Option<Box<paid_weights::Outputs>>,
    exit_only: bool,
}

impl Polynomial {
    pub(super) fn verify(steps: Vec<Step>, state: &[u64; 16]) -> Option<Self> {
        let head = steps.first()?.pc;
        let split = steps.iter().position(|s| s.destination() == Some(head))? + 1;
        let primary = Lap::new(&steps[..split], 0..0);
        primary.model(&steps, state).as_ref()?;
        let mut laps = vec![primary];
        let mut steps = steps;
        if split < steps.len() {
            let side = steps[..split]
                .iter()
                .position(|s| s.destination() == Some(steps[split].pc))
                .map(|fork| Lap::new(&steps, fork + 1..split));
            if let Some(side) = side.filter(|p| p.model(&steps, state).is_some()) {
                laps.push(side);
            } else {
                steps.truncate(split);
            }
        }
        Some(Self::new(steps, laps))
    }

    /// The binding already owns these decoded starts. Walk one arm in
    /// guest order, irrespective of the emitter's label order: the long
    /// arm, or with `short` the forward edge past every arm, which turns
    /// the arm's entry into an exit. A join must land on this same tape.
    /// No missing arm can confer authority.
    pub(crate) fn from_return(plan: &crate::jit::region::Plan, tail: usize, short: bool) -> Option<Self> {
        let mut tape = Self::along(plan, tail, short, |_, _, i| normalize(i))?;
        let branch = &plan.operations[tail];
        tape.exit = Some(branch.pc + u64::from(branch.rule.length));
        Some(tape)
    }

    /// The same walk, with each instruction, its address and end given a meaning
    /// by `lower` in lap order. Without an exit block, no register is dead after it.
    pub(crate) fn along(
        plan: &crate::jit::region::Plan, tail: usize, short: bool, mut lower: impl FnMut(u64, u64, Instruction) -> Option<Op>,
    ) -> Option<Self> {
        use crate::jit::region::Target::Inside;
        let branch = plan.operations.get(tail)?;
        let Inside(mut at) = branch.taken else { return None };
        let head = plan.operations.get(at as usize)?.pc;
        if head >= branch.pc { return None; }
        let mut pc = head;
        let mut steps = Vec::new();
        let mut skipped = false;
        loop {
            let op = plan.operations.get(at as usize)?;
            if op.pc < pc || pc > branch.pc || op.rule.length == 0 { return None; }
            if op.pc != pc {
                // Only a taken forward branch skips bytes.
                let last: &Step = steps.last()?;
                if !short || last.destination()? != op.pc { return None; }
                pc = op.pc;
            }
            let length = op.rule.length;
            let effect = lower(pc, pc + u64::from(length), op.rule.instruction)?;
            let ordinal = steps.len() as u32;
            steps.push(Step { ordinal, count: 1, pc, length, effect, live: 0, guard: None });
            pc = pc.checked_add(u64::from(length))?;
            if at as usize == tail {
                if steps.last()?.destination()? != head { return None; }
                break;
            }
            let edge = match effect {
                Op::Branch { cc: Some(_), .. } => {
                    let dest = steps.last()?.destination()?;
                    let Inside(j) = op.taken else { return None };
                    if dest < pc || dest > branch.pc || plan.operations.get(j as usize)?.pc != dest {
                        return None;
                    }
                    if short && dest > pc {
                        skipped = true;
                        op.taken
                    } else {
                        op.fallthrough
                    }
                }
                Op::Branch { .. } | Op::Jump(_) => return None,
                _ => op.taken,
            };
            let Inside(j) = edge else { return None };
            at = j;
        }
        if short && !skipped { return None; }
        Some(Self::ordinary(steps, true))
    }

    pub(crate) fn effects(&self) -> impl Iterator<Item = Op> + '_ { self.steps.iter().map(|s| s.effect) }

    /// Whether the lap can have a closed form at all. That depends on its
    /// shape and on the words it only reads, never on the counters, so a
    /// shape that no kind of such word closes is not worth an offer.
    pub(crate) fn closes(&self) -> bool {
        const WORDS: [u64; 6] = [1, 0, u64::MAX, 0xff, 4096, 5];
        self.laps.iter().any(|lap| WORDS.iter().any(|&w| lap.model(&self.steps, &[w; 16]).is_some()))
    }

    /// The grant that would reach the exit, once, after a refusal.
    pub(crate) fn wanted(&self) -> u32 { self.wanted.take() }

    pub(crate) fn operands(&self) -> u16 {
        self.steps.iter().fold(0, |mask, s| mask | s.effect.registers())
    }

    /// A generated return must publish the actual last instruction as well
    /// as the next one. The last funded lap supplies both endpoints.
    /// `decode` reads the straight exit block, once.
    pub(crate) fn prefix(
        &self, cpu: &mut Cpu, budget: u32, decode: impl Fn(u64) -> Option<(Instruction, u8)>,
    ) -> Option<(u32, u64)> {
        let written = self.steps.iter().fold(0u16, |m, s| m | s.effect.registers());
        let &(dead, kills) = self.dead.get_or_init(|| self.exit.map_or((0, 0), |pc| exit_writes(pc, written, decode)));
        self.laps[0].dead.set(dead);
        let binding = self.laps[0].model(&self.steps, &cpu.registers);
        let model = binding.as_ref()?;
        model.outputs.as_ref()?;
        // A dead register is stale at the exit. The grant must leave room
        // for the exit block to overwrite it before the grant can end. A
        // model that restores them all may stop anywhere, but only where
        // the grant itself ends.
        let dead = if model.exit_only { dead } else { 0 };
        let room = if dead == 0 { 0 } else { kills + 1 };
        let (paid, _, last) = model.skip(&self.steps, cpu, budget.checked_sub(room)?).ok()?;
        if last.is_none() && dead != 0 {
            let units = model.next_grant(cpu, u32::MAX - room);
            self.wanted.set(if units == 0 { 0 } else { units + room });
        }
        Some((paid, last?))
    }

    pub(crate) fn ordinary(steps: Vec<Step>, cyclic: bool) -> Self {
        let laps = if cyclic { vec![Lap::new(&steps, 0..0)] } else { Vec::new() };
        Self::new(steps, laps)
    }

    fn new(mut steps: Vec<Step>, laps: Vec<Lap>) -> Self {
        let last = steps.last().unwrap();
        let length = last.ordinal + last.count;
        // A later writer kills the flags only when that instruction is
        // funded. A branch or carry consumer ends straight-line liveness.
        let mut kill = None;
        for step in steps.iter_mut().rev() {
            if let Some(end) = kill {
                step.live = end - step.ordinal;
            }
            match step.effect {
                Op::Branch { .. }
                | Op::Jump(_)
                | Op::Arithmetic(Alu::Adc | Alu::Sbb, ..) => kill = None,
                e if e.written_arithmetic_flags() == crate::arch::x86::ARITHMETIC => kill = Some(step.ordinal + 1),
                _ => {}
            }
        }
        Self { steps, length, cyclic: !laps.is_empty(), laps, last: Cell::new(None), exit: None, dead: Default::default(), wanted: Cell::new(0) }
    }

    pub(crate) fn locate(&self, pc: u64) -> Option<(usize, u32)> {
        if let Some((prior, i, at)) = self.last.get()
            && prior == pc
        {
            return Some((i, at));
        }
        let i = self.steps.partition_point(|s| s.pc <= pc).checked_sub(1)?;
        let at = self.steps[i].position(pc)?;
        self.last.set(Some((pc, i, at)));
        Some((i, at))
    }

    pub(crate) fn remember(&self, pc: u64, i: usize, at: u32) {
        debug_assert_eq!(self.steps[i].position(pc), Some(at));
        self.last.set(Some((pc, i, at)));
    }

    // The SDK can give one grant to a known interval. Unknown searches
    // never receive a larger window merely because the host asked.
    pub(crate) fn next_grant(&self, cpu: &Cpu, limit: u32) -> u32 {
        for lap in &self.laps {
            let binding = lap.model(&self.steps, &cpu.registers);
            if let Some(model) = binding.as_ref() {
                let units = model.next_grant(cpu, limit);
                if units != 0 {
                    return units;
                }
            }
        }
        0
    }
}

impl Model {
    fn next_grant(&self, cpu: &Cpu, limit: u32) -> u32 {
        let mut inputs = self.orbit.inputs.borrow_mut();
        let x = self.orbit.pack(&cpu.registers, &mut inputs);
        let price = paid_weights::Price::new(self.length, limit, self.discount.as_ref(), &self.orbit, x);
        let Ok(Some(span)) = self.interval(x, &price, limit) else { return 0 };
        if span.laps < 2 && self.discount.is_none() {
            return 0;
        }
        self.offer.replace(Some(Offer { registers: cpu.registers, span }));
        span.units
    }
}

/// A single paid interval. The last observation, if any, is executed
/// by the CPU. Only the complete silent laps before it may be jumped.
#[derive(Clone, Copy)]
struct Interval {
    laps: u64,
    units: u32,
    observed: bool,
}

/// The scheduler may ask for the length before it commits a grant.
/// Only the same head and input can reuse the computed interval.
/// Register-only guards are proved from this lap's actual producers.
struct Offer {
    registers: [u64; 16],
    span: Interval,
}

impl Model {
    // `own`: the path is the tape itself, so a partial lap can be replayed
    // from it even across a skipped arm.
    fn build(steps: &[Step], length: u32, state: &[u64; 16], mut symbols: Symbols, own: bool, dead: u16) -> Option<Self> {
        let head = steps.first()?.pc;
        let end = steps.last()?.end();
        let group = independent::Gf2::of(steps).filter(|g| g.members.iter().all(|&r| symbols.isolated & 1 << r != 0));
        let linear = group.as_ref().map_or(0, |g| g.members.iter().fold(0, |m, &r| m | 1 << r));
        let cyclic = independent::Cyclic::of(steps, linear).filter(|c| symbols.isolated & c.members == c.members);
        let replay = cyclic.as_ref().map(|c| (c.members, c.steps.clone()));
        let independent = Independent::collect(steps, symbols.written, symbols.projected, group.clone(), cyclic)?;
        let mut outputs = Box::<paid_weights::Outputs>::default();
        outputs.group = group;
        outputs.cyclic = replay;
        let mut flags_after = u32::MAX;
        let mut straight = independent.is_empty();
        let mut claims = Vec::new();
        let mut contiguous = true;
        let mut skips = false;
        let mut operands: [Vec<Form>; 3] = Default::default();
        for (i, step) in steps.iter().enumerate() {
            // A resolved conditional move claims its condition like a branch.
            if let Some((cc, held)) = step.guard {
                if !own { return None; }
                claims.push((step.ordinal, symbols.departure(cc, held)?));
            }
            // The operands behind each class of flags the lap leaves.
            for (slot, bit) in operands.iter_mut().zip([crate::arch::x86::CF, crate::arch::x86::OF, crate::arch::x86::ZF]) {
                if step.effect.written_arithmetic_flags() & bit != 0 {
                    let read = step.effect.registers();
                    *slot = (0..16).filter(|r| read & 1 << r != 0).map(|r| symbols.forms[r].clone()).collect();
                }
            }
            symbols.apply(step, &mut claims)?;
            outputs.record(i, step, &symbols, state);
            straight &= claims.is_empty()
                && !matches!(step.effect, Op::Branch { .. } | Op::Jump(_));
            if straight && symbols.killed_flags == crate::arch::x86::ARITHMETIC {
                flags_after = flags_after.min(step.ordinal + 1);
            }
            if let Op::Jump(r) = step.effect {
                if step.ordinal != length - 1 || symbols.written & (1 << r.index) != 0 {
                    return None;
                }
                // The live indirect target is checked before each grant
                // and before executing this instruction.
            } else if let Op::Branch { cc, displacement } = step.effect {
                let target = Cpu::branch_destination(step.end(), displacement);
                if target == step.end() && step.ordinal != length - 1 {
                    continue;
                }
                let successor = steps.get(i + 1).map_or(head, |s| s.pc);
                let taken = target == successor;
                if !taken && (cc.is_none() || successor != step.end() || target == head) {
                    return None;
                }
                // A taken edge lands on the next step of this tape.
                if own && taken && successor != head {
                    skips = true;
                } else {
                    contiguous &= !taken || successor == head;
                }
                if (head..end).contains(&target) && !is_start(steps, target) {
                    return None;
                }
                if let Some(cc) = cc {
                    claims.push((step.ordinal, symbols.departure(cc, taken)?));
                }
            } else if step.ordinal + step.count == length {
                return None;
            }
        }
        symbols.restore_constants();
        let dead = unseen(dead, &symbols, operands.iter().flatten());
        let mut orbit = Orbit::project(&symbols.forms, symbols.narrow, symbols.output_masks()?, &claims, dead)?;
        let discount = if dead == 0 && contiguous && !skips && independent.is_empty() && symbols.projected == 0 {
            Discount::verify(steps, &claims, &symbols, &mut orbit, state)
        } else {
            None
        };
        let outputs = contiguous.then_some(outputs);
        Some(Self {
            length, orbit, discount, outputs, independent, flags_after, offer: RefCell::new(None), exit_only: dead != 0,
        })
    }

    pub(crate) fn join(&self, at: u32, pc: u64) -> Option<u32> {
        let arm = self.discount.as_ref()?;
        (arm.fork == at && arm.join_pc == pc).then_some(arm.join)
    }

    fn interval(
        &self,
        x: &[u64],
        price: &paid_weights::Price,
        budget: u32,
    ) -> Result<Option<Interval>, CutRefusal> {
        let funded = price.complete(budget);
        let residue = u64::from(budget) - price.paid(funded);
        // A verified join leaves only the terminal guard. A strict
        // residue cannot reach it, even on the short arm.
        let grant = Grant { length: self.length, start: 0, budget: funded * u64::from(self.length) + residue };
        let first = self.orbit.search(x, grant)?;
        let Some(e) = first else { return Ok(Some(Interval { laps: funded, units: budget, observed: false })); };
        let units = if self.discount.is_some() {
            debug_assert_eq!(e.position + 1, self.length);
            price.paid(e.lap + 1)
        } else {
            price.paid(e.lap) + u64::from(e.position) + 1
        };
        debug_assert!(units <= u64::from(budget));
        Ok(Some(Interval { laps: e.lap, units: units as u32, observed: true }))
    }

    /// Return a paid prefix and whether it followed a return to the head.
    pub(crate) fn skip(
        &self, steps: &[Step], cpu: &mut Cpu, budget: u32,
    ) -> Result<(u32, bool, Option<u64>), CutRefusal> {
        let mut buffer = self.orbit.inputs.borrow_mut();
        let x = self.orbit.pack(&cpu.registers, &mut buffer);
        let price = paid_weights::Price::new(self.length, budget, self.discount.as_ref(), &self.orbit, x);
        let span = if let Some(quote) = self.offer.borrow_mut().take()
            && quote.span.units == budget
            && quote.registers == cpu.registers
        {
            quote.span
        } else {
            self.interval(x, &price, budget)?.ok_or(CutRefusal::Meaning)?
        };
        let mut rank = span.laps;
        if let Some(long) = &self.outputs {
            let complete = price.paid(rank);
            let tail = span.units - complete as u32;
            // An early unproved departure belongs to the ordinary tape.
            // A verified join has no such interior observation.
            let close = self.discount.is_some() || !span.observed || tail == self.length;
            // Dead registers are stale until the exit overwrites them.
            if self.exit_only && !(span.observed && tail == self.length) { return Ok((0, false, None)); }
            if rank == 0 && !close { return Ok((0, false, None)); }
            let mut last = None;
            let mut words = cpu.registers;
            let finish = |cpu: &mut Cpu, words: &mut [u64; 16], k: u64, n: u32| {
                if let Some(a) = &self.discount && n > a.fork + 1 && price.takes_join(k) {
                    a.outputs.finish(steps, cpu, words, n + a.join - a.fork - 1)
                } else {
                    long.finish(steps, cpu, words, n)
                }
            };
            if rank > 0 {
                let k = rank - 1;
                if !self.independent.iter().all(|p| p.ready(cpu, k as u32)) { return Ok((0, false, None)); }
                (cpu.registers, words) = self.orbit.advance(&cpu.registers, x, k);
                if k > 0 {
                    let before = cpu.registers;
                    for part in &self.independent { part.advance(cpu, k as u32); }
                    for r in 0..16 { if cpu.registers[r] != before[r] { words[r] = cpu.registers[r]; } }
                }
                if let Some(a) = &self.discount {
                    let short = price.short(k);
                    for (word, d) in cpu.registers.iter_mut().chain(&mut words).zip(a.delta.into_iter().cycle()) {
                        *word = word.wrapping_add(short.wrapping_mul(d));
                    }
                }
                last = Some(finish(cpu, &mut words, k, (complete - price.paid(k)) as u32));
                debug_assert_eq!(cpu.pc, steps[0].pc);
            }
            if close && tail > 0 { last = Some(finish(cpu, &mut words, rank, tail)); }
            return Ok((if close { span.units } else { complete as u32 }, rank != 0, last));
        }
        if u64::from(budget) - price.paid(rank) < u64::from(self.flags_after) {
            rank = rank.saturating_sub(1);
        }
        if rank == 0 { return Ok((0, false, None)); }
        let paid = price.paid(rank);
        if paid == 0 || paid > u64::from(budget) {
            return Err(CutRefusal::Meaning);
        }
        if !self.independent.iter().all(|p| p.ready(cpu, rank as u32)) { return Ok((0, false, None)); }
        cpu.registers = self.orbit.advance(&cpu.registers, x, rank).0;
        for part in &self.independent {
            part.advance(cpu, rank as u32);
        }
        Ok((paid as u32, true, None))
    }
}

/// The registers that every step of a path only copies, adds, subtracts or
/// compares. None where a step works on bits, other than those of the group
/// `isolated`, which has its own transfer.
fn named(path: &[Step], isolated: u16) -> u16 {
    let mut others = 0;
    for step in path {
        others |= match step.effect {
            e if e.registers() & isolated != 0 => e.registers(),
            Op::Nop | Op::Branch { .. } | Op::Address(..) | Op::Move(..) | Op::Shift(..) => 0,
            Op::Arithmetic(Alu::Add | Alu::Sub | Alu::Inc | Alu::Dec | Alu::Compare | Alu::Neg | Alu::Not, ..) => 0,
            Op::Jump(_) | Op::Product(..) | Op::Exchange(..) => step.effect.registers(),
            _ => return 0,
        };
    }
    !others
}

/// The dead registers whose start of the grant may stand for their word at
/// the last lap. That lap still computes from it: the flags it leaves, and
/// every live register. Where a word is part of such a value, the part must
/// not change from lap to lap (`Execution.kept_part`), as x - y when both
/// move alike.
fn unseen<'a>(mut dead: u16, symbols: &'a Symbols, operands: impl Iterator<Item = &'a Form> + Clone) -> u16 {
    let variables = |key: &forms::Key| (0..16).filter(|&r| key[r] != 0).fold(0u16, |m, r| m | 1 << r);
    loop {
        let stale = (0..16).filter(|&r| !symbols.forms[r].is_variable(r)).fold(0, |m, r| m | 1 << r) & dead;
        if stale == 0 { return dead; }
        let live = symbols.forms.iter().enumerate().filter(|(r, _)| dead & 1 << r == 0).map(|(_, f)| f);
        let mut seen = 0;
        for f in operands.clone().chain(live) {
            let mut part = Form::default();
            let mut read = 0;
            for &(key, c) in f.0.iter().filter(|(key, _)| variables(key) & stale != 0) {
                part.add(key, c);
                read |= variables(&key);
            }
            if read != 0 && (read & symbols.narrow != 0 || part.after(&symbols.forms).as_ref() != Some(&part)) { seen |= read; }
        }
        if seen & dead == 0 { return dead; }
        dead &= !seen;
    }
}

/// Registers of the lap that the straight exit block overwrites before
/// any read, and the number of exit instructions up to the last such
/// write. A zero idiom reads nothing.
fn exit_writes(mut pc: u64, written: u16, decode: impl Fn(u64) -> Option<(Instruction, u8)>) -> (u16, u32) {
    let (mut read, mut dead, mut used) = (0u16, 0u16, 0);
    for n in 1..=8 {
        let Some((instruction, length)) = decode(pc) else { break };
        let Some(effect) = normalize(instruction) else { break };
        if length == 0 || matches!(effect, Op::Branch { .. } | Op::Jump(_)) { break; }
        let full = |w: Width| matches!(w, Width::Dword | Width::Qword);
        let (target, source) = match effect {
            Op::Move(w, d, src) if full(w) => (Some(d), match src { Operand::Register(r) => 1 << r.index, _ => 0 }),
            Op::Arithmetic(Alu::Xor | Alu::Sub, w, d, Operand::Register(r)) if full(w) && r == d => (Some(d), 0),
            e => (None, e.registers()),
        };
        read |= source;
        if let Some(d) = target {
            let bit = 1u16 << d.index;
            if read & bit == 0 && written & bit != 0 && dead & bit == 0 {
                dead |= bit;
                used = n;
            }
        }
        pc += u64::from(length);
    }
    (dead, used)
}

// A composed or calling tape visits addresses out of order.
fn is_start(steps: &[Step], target: u64) -> bool {
    steps.iter().any(|s| s.position(target).is_some())
}

/// A run is a compact sequence of identical decoder witnesses. Repetition
/// changes neither the PC map nor the producer of the last paid flags.
#[derive(Clone, Copy)]
pub(crate) struct Step {
    pub ordinal: u32,
    pub count: u32,
    pub pc: u64,
    pub length: u8,
    effect: Op,
    live: u32,
    // A conditional move resolved on this lap: its condition and whether
    // it held. The lap departs where the condition changes.
    guard: Option<(u8, bool)>,
}
impl Step {
    fn destination(&self) -> Option<u64> {
        let Op::Branch { displacement, .. } = self.effect else { return None };
        Some(Cpu::branch_destination(self.end(), displacement))
    }
    /// One instruction of a lap with the meaning it has on that lap.
    pub(crate) fn new(ordinal: u32, pc: u64, length: u8, effect: Op) -> Self {
        Self { ordinal, count: 1, pc, length, effect, live: 0, guard: None }
    }
    /// The same, for a conditional move whose condition held or not.
    pub(crate) fn guarded(self, cc: u8, held: bool) -> Self {
        Self { guard: Some((cc, held)), ..self }
    }
        pub(super) fn decode(w: &EntryDecode, ordinal: u32, count: u32) -> Option<Self> {
        let rule = w.record().rule;
        let effect = normalize(rule.instruction)?;
        if count == 0 || count > 1 && !effect.repeatable() {
            return None;
        }
        Some(Self { pc: w.pc(), length: rule.length, ordinal, count, effect, live: 0, guard: None })
    }
    pub(crate) fn end(&self) -> u64 {
        self.pc + u64::from(self.count) * u64::from(self.length)
    }
    pub(crate) fn position(&self, pc: u64) -> Option<u32> {
        let d = pc.checked_sub(self.pc)?;
        (pc < self.end() && d % u64::from(self.length) == 0)
            .then(|| self.ordinal + (d / u64::from(self.length)) as u32)
    }
    #[inline]
    pub(crate) fn apply(&self, cpu: &mut Cpu, n: u32, budget: u32) {
        let next = cpu.pc + u64::from(n) * u64::from(self.length);
        if n == 1
            && self.live != 0
            && budget >= self.live
            && let Op::Arithmetic(op, w, dst, src) = self.effect
        {
            if writes_destination(op) {
                let a = cpu.read(dst, w);
                let b = crate::ir::read(cpu, src, w, 0);
                cpu.write(dst, w, Cpu::arithmetic_result(cpu.flags, op, w, a, b).0);
            }
            cpu.pc = next;
        } else {
            cpu.pc = self.effect.apply_run(cpu, next, n).unwrap_or(next);
        }
    }
    pub(crate) fn indirect(&self) -> Option<Register> {
        if let Op::Jump(r) = self.effect { Some(r) } else { None }
    }
}

fn low_word(r: Register) -> bool {
    !r.high && r.index < 16
}
fn plain(value: Operand) -> bool {
    match value {
        Operand::Register(r) => low_word(r),
        Operand::Immediate(_) => true,
        Operand::Memory(_) => false,
    }
}

pub(crate) fn normalize(instruction: Instruction) -> Option<Op> {
    let effect = Op::lower(instruction)?;
    let modeled = match effect {
        Op::Nop => true,
        Op::Jump(r) => low_word(r),
        Op::Address(Width::Qword | Width::Dword, dst, a) => {
            low_word(dst)
                && !a.narrow
                && a.base.is_none_or(|r| r < 16)
                && a.index.is_none_or(|r| r < 16)
                && a.scale <= 3
        }
        Op::Move(Width::Qword | Width::Dword, dst, src) => low_word(dst) && plain(src),
        Op::Arithmetic(_, Width::Qword | Width::Dword, dst, src) => low_word(dst) && plain(src),
        Op::Product(Width::Qword | Width::Dword, dst, a, b) => low_word(dst) && plain(a) && plain(b),
        Op::Exchange(Width::Qword | Width::Dword, a, b) => low_word(a) && low_word(b),
        // Symbols takes a shift to the left, a GF(2) group the others.
        Op::Shift(_, Width::Qword | Width::Dword, dst, _) => low_word(dst),
        Op::Branch { cc: None, .. } => true,
        Op::Branch { cc: Some(cc), .. } => {
            let flags = FlagTest::for_condition(cc);
            cc < 16
                && (matches!(flags, FlagTest::Zero | FlagTest::Sign)
                    || OrderTest::from_flags(flags, false).is_some())
        }
        _ => false,
    };
    modeled.then_some(effect)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Divergence {
    Nonzero,
    Zero,
}
impl Divergence {
    fn holds(self, value: u64) -> bool {
        (value == 0) == (self == Self::Zero)
    }
}

/// After CMP/SUB the ordered predicates are unsigned or signed, strict
/// or weak. Reverse the operands to express the weak forms as complements
/// of strict order. Bias signed words by 2^63 before comparing unsigned.
#[derive(Clone, Copy, PartialEq, Eq)]
struct OrderTest {
    bias: u64,
    reverse: bool,
    want_less: bool,
}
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
        if self.reverse {
            std::mem::swap(&mut lhs, &mut rhs);
        }
        lhs[0] ^= self.bias;
        rhs[0] ^= self.bias;
        (lhs, rhs)
    }

    fn first_polynomial(self, mut lhs: Vec<u64>, mut rhs: Vec<u64>, count: u64) -> Result<Option<u64>, ()> {
        if self.reverse {
            std::mem::swap(&mut lhs, &mut rhs);
        }
        // XOR of the top bit adds 2^63 to every value: the constant term.
        for w in [&mut lhs, &mut rhs] {
            if let Some(c) = w.first_mut() { *c ^= self.bias; }
        }
        order_clock::first_polynomial(&lhs, &rhs, count, self.want_less)
    }

    fn first(self, lhs: [u64; 2], rhs: [u64; 2], count: u64) -> Option<u64> {
        let (lhs, rhs) = self.words(lhs, rhs);
        order_clock::first(lhs, rhs, count, self.want_less)
    }
}

#[derive(Clone, PartialEq, Eq)]
enum ObservedForm {
    Zero(Divergence, Form),
    Order(OrderTest, Box<[Form; 2]>),
}
impl ObservedForm {
    fn unchanged_by(&self, shift: &[Form; 16]) -> bool {
        self.rows().iter().all(|f| f.after(shift).as_ref() == Some(f))
    }
    fn rows(&self) -> &[Form] {
        match self {
            Self::Zero(_, f) => std::slice::from_ref(f),
            Self::Order(_, pair) => pair.as_slice(),
        }
    }
    fn test(&self) -> Test {
        match self {
            Self::Zero(z, _) => Test::Zero(*z),
            Self::Order(t, _) => Test::Order(*t),
        }
    }
}
