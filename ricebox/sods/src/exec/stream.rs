//! A taken edge is a hint. Re-read the live placements, derive one
//! contiguous group per lap, and ask the memory owner for a paid prefix.
//! A cut is a whole number of groups and one bounded prefix.
use super::{Cpu, Engine, Instruction, PaidWork};
use crate::{
    support::inline_storage::InlineBuf,
    mem::Transfer,
    arch::x86::decode::{Address, Alu, Operand, Register, Width},
};
use Operand::{Immediate, Memory, Register as Reg};

pub(crate) mod cells;
pub(super) mod recur;
mod chase;
mod scan;
const CAPACITY: usize = 12;

impl Engine {
    /// Look only at existing instruction starts. In particular this cannot
    /// fetch through a guest page boundary or create a new dependency.
    fn placed(&self, pc: u64, epoch: u64) -> Option<crate::exec::rules::Rule> {
        if self.entry_code.as_ref().is_some_and(|e| e.has_checked_cut(pc)) {
            return None;
        }
        let handle = self.window.placements.get(self.relative_pc(pc)?)?;
        let id = self.index.placed(handle, epoch, &self.memory)?;
        if !self.memory.is_external() {
            let bytes = self.rules.record_copy(id).bytes;
            if !self.memory.fetch_slice(pc).ok()??.0.starts_with(bytes.as_slice()) {
                return None;
            }
        }
        Some(self.rules.rule(id))
    }

    #[inline(never)]
    pub(super) fn run_stream(&mut self, left: &mut u32) -> Option<()> {
        let (head, tail) = self.stream.take()?;
        if self.cpu.pc != head || tail - head > 15 * CAPACITY as u64 || !self.can_continue() {
            return None;
        }
        let epoch = self.memory.fetch_epoch(head);
        let mut body = Body::default();
        let mut pc = head;
        while pc < tail && body.ops.len() < CAPACITY {
            #[cfg(test)]
            { self.window.graph.work.stream_lookups += 1; }
            let rule = self.placed(pc, epoch)?;
            pc = pc.checked_add(rule.length.into())?;
            body.push(rule.instruction, pc == tail)?;
        }
        let length = body.ops.len() + usize::from(body.compare.is_some());
        if pc != tail || self.code.covers(head, length, tail) {
            return None;
        }
        let edge = self.placed(pc, epoch)?;
        let Instruction::Branch(cc @ 2..=7, d) = edge.instruction else {
            return None;
        };
        let exit = pc.checked_add(edge.length.into())?;
        if Cpu::branch_destination(exit, d) != head {
            return None;
        }
        let cost = length as u32 + 1;
        let limit = self.execution_limit(*left) / cost;
        if limit < 2 {
            return None;
        }
        let proof = body.finish(cc, false)?;
        let mut lap = proof.bind(&self.cpu, limit)?;
        let done = lap.complete(|request| self.memory.transfer(request, self.static_process, &mut self.index).ok())?;
        let paid = cost * done.count;
        let repeat = self.window.graph.remember_stream(head, tail, paid);
        lap.restore(&mut self.cpu, done);
        PaidWork::completed(paid).record(left, &mut self.work);
        if self.cpu.condition(cc) {
            self.stream = repeat.then_some((head, tail));
        } else {
            self.cpu.pc = exit;
            self.hot.leave();
        }
        self.window.graph.compiled_exit(tail, self.cpu.pc);
        Some(())
    }
}

// A lap changes each induction register once, by a known amount.
// Address coefficients include both the base and the scaled index.
#[derive(Clone, Copy)]
struct Update {
    at: usize,
    reg: Register,
    width: Width,
    delta: i64,
    flags: Option<(Alu, u64)>,
}

impl Update {
    /// The flags this update left, from the value it left.
    fn replay(&self, cpu: &mut Cpu) {
        let Some((kind, operand)) = self.flags else { return };
        let before = cpu.read(self.reg, self.width).wrapping_add_signed(-self.delta);
        cpu.arithmetic(kind, self.width, before, operand);
    }

    fn read(at: usize, op: Instruction) -> Option<Self> {
        let (reg, width, delta, flags) = match op {
            Instruction::Alu(kind, w @ (Width::Qword | Width::Dword), Reg(r), Immediate(v)) => {
                let delta = match kind {
                    Alu::Inc | Alu::Add => v as i64,
                    Alu::Dec | Alu::Sub => v.wrapping_neg() as i64,
                    _ => return None,
                };
                (r, w, delta, Some((kind, v)))
            }
            Instruction::Lea(Width::Qword, r, a)
                if a.base == Some(r.index) && !a.narrow && !a.rip && a.index.is_none() =>
            {
                (r, Width::Qword, i64::from(a.displacement), None)
            }
            _ => return None,
        };
        (1..=64).contains(&delta.unsigned_abs()).then_some(Self { at, reg, width, delta, flags })
    }

    // Size one batch, not the exit: the real final comparison decides the
    // branch. An approaching word can change a strict order only on reaching
    // or crossing the threshold, so stop the batch at that lap. A larger
    // exact count makes page-limited transfers refuse and is slower.
    fn limit(self, start: u64, bound: u64, cc: u8, reverse: bool) -> Option<u64> {
        let descending = self.delta < 0;
        let step = self.delta.unsigned_abs();
        let dist = if descending { start.checked_sub(bound)? } else { bound.checked_sub(start)? };
        match cc {
            5 if dist % step == 0 => Some(dist / step),
            2 | 7 if (cc == 7) == (descending ^ reverse) => Some(dist.div_ceil(step)),
            3 | 6 if (cc == 3) == (descending ^ reverse) => Some((dist / step).saturating_add(1)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
struct Load {
    reg: Register,
    width: Width,
    signed: bool,
}

/// acc = acc * multiplier + loaded value, once per lap. The IMUL, if
/// any, comes before the ADD; nothing else reads the accumulator.
#[derive(Clone, Copy)]
struct FoldOp {
    acc: Register,
    width: Width,
    source: Register,
    multiplier: Option<(usize, u64)>,
    add: usize,
}

/// A compare and a JE or JNE that leaves the loop in the middle of a lap.
/// The loaded word meets an invariant or a second read stream.
#[derive(Clone, Copy)]
struct ScanExit {
    width: Width,
    compare: usize,
    /// The invariant, or None for the second stream.
    bound: Option<Operand>,
    /// The loaded word is the second operand of the compare.
    reverse: bool,
    /// Stop on equal (JE) or on unequal (JNE).
    equal: bool,
}

// Normalize each address to the beginning of the lap, including any
// updates before its use. Equal register expressions need no live guard.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Origin {
    address: Address,
    bias: i64,
}

impl Origin {
    fn resolve(self, cpu: &Cpu) -> u64 {
        cpu.address_with_stack(self.address, 0, None).wrapping_add_signed(self.bias)
    }
}

#[derive(Default)]
struct Span {
    first: Option<Origin>,
    guards: Vec<Origin>,
    bytes: usize,
    back: usize,
}
impl Span {
    fn append(&mut self, mut at: Origin, bytes: usize, backward: bool) -> Option<()> {
        if let Some(first) = self.first {
            // Normalize to the first access, even in a descending group.
            if backward {
                self.back += bytes;
                at.bias += self.back as i64;
            } else {
                at.bias -= self.bytes as i64;
            }
            if first.address == at.address {
                if first.bias != at.bias { return None; }
            } else {
                self.guards.push(at);
            }
        } else {
            self.first = Some(at);
        }
        self.bytes += bytes;
        Some(())
    }

    fn resolve(&self, cpu: &Cpu) -> Option<Option<u64>> {
        let Some(first) = self.first else { return Some(None) };
        let origin = first.resolve(cpu);
        for guard in &self.guards {
            if guard.resolve(cpu) != origin { return None; }
        }
        let low = origin.checked_sub(self.back as u64)?;
        low.checked_add((self.bytes - 1) as u64)?;
        Some(Some(low))
    }
}

#[derive(Clone, Copy, Default)]
struct Cut {
    ordinal: u32,
    reads: u8,
    bytes: u8,
}

#[derive(Clone, Copy)]
enum Limit {
    Compare { width: Width, varying: Option<Update>, bound: Operand, reverse: bool },
    Update(Update),
    /// A loop closed by JMP leaves only at its middle exit. The update,
    /// if any, is the last flag writer.
    Unbounded(Option<Update>),
}

#[derive(Clone, Copy)]
enum Flags {
    Compare { width: Width, varying: Option<Register>, bound: u64, reverse: bool },
    Update(Update),
    None,
}

struct Stream<'a> {
    fold: Option<FoldOp>,
    scan: Option<ScanExit>,
    request: Transfer,
    updates: &'a [Update],
    loads: &'a [Load],
    flags: Flags,
    part: usize,
}

// Check the static shape while walking the live starts. An unsupported
// instruction ends discovery before any subsequent placement lookup.
#[derive(Default)]
struct Body {
    ops: InlineBuf<Instruction, CAPACITY>,
    cuts: [Cut; CAPACITY + 1],
    compare: Option<(Width, Operand, Operand)>,
    updated: u16,
    scratch: u16,
    updates: InlineBuf<Update, 3>,
    fold: Option<FoldOp>,
    multiply: Option<(usize, Register, Width, u64)>,
    middle: Option<(usize, Width, Operand, Operand)>,
    exit: Option<(usize, Width, Operand, Operand, bool)>,
}

fn bit(r: Register) -> u16 {
    1u16 << r.index
}

impl Body {
    fn push(&mut self, op: Instruction, last: bool) -> Option<()> {
        let i = self.ops.len();
        let mut cut = self.cuts[i];
        match op {
            Instruction::Mov(_, Reg(_), Memory(_)) | Instruction::Extend(_, _, _, _, Memory(_))
            | Instruction::Alu(Alu::Compare, _, Memory(_), _)
            | Instruction::Alu(Alu::Compare, _, _, Memory(_)) => cut.reads += 1,
            Instruction::Mov(w, Memory(_), _) => cut.bytes += (w.bits() / 8) as u8,
            _ => {}
        }
        self.cuts[i + 1] = cut;
        match op {
            Instruction::Alu(Alu::Compare, w, a, b) if last => {
                self.compare = Some((w, a, b));
                return Some(());
            }
            Instruction::Alu(Alu::Compare, w, a, b) if self.middle.is_none() && self.exit.is_none() => {
                self.middle = Some((i, w, a, b));
            }
            // Laps are complete while it is not taken, wherever it goes.
            Instruction::Branch(cc @ (4 | 5), _) if !last => {
                let (at, w, a, b) = self.middle.take().filter(|m| m.0 + 1 == i)?;
                self.exit = Some((at, w, a, b, cc == 4));
            }
            Instruction::Mov(_, Reg(r), Memory(_)) | Instruction::Extend(_, _, _, r, Memory(_)) => {
                if r.high {
                    return None;
                }
                self.scratch |= bit(r);
            }
            Instruction::Mov(_, Memory(_), _) => {}
            Instruction::Multiply(w @ (Width::Qword | Width::Dword), acc, Reg(r), Immediate(k))
                if r == acc && !acc.high && self.multiply.is_none() && self.fold.is_none() =>
            {
                self.multiply = Some((i, acc, w, k));
            }
            Instruction::Alu(Alu::Add, width @ (Width::Qword | Width::Dword), Reg(acc), Reg(source))
                if self.scratch & bit(source) != 0 && !acc.high && !source.high && self.fold.is_none() =>
            {
                let multiplier = match self.multiply {
                    Some((at, r, w, k)) if r == acc && w == width => Some((at, k)),
                    Some(_) => return None,
                    None => None,
                };
                self.fold = Some(FoldOp { acc, width, source, multiplier, add: i });
            }
            _ => {
                let u = Update::read(self.ops.len(), op)?;
                if self.updated & bit(u.reg) != 0 {
                    return None;
                }
                self.updated |= bit(u.reg);
                self.updates.push(u);
            }
        }
        self.ops.push(op);
        Some(())
    }

    // All register dependencies and the order of effects are immutable.
    // Only live values, independent address equalities and authority vary.
    fn finish(self, cc: u8, always: bool) -> Option<Repeat> {
        let Self { ops, compare, updated, scratch, updates, cuts, fold, multiply, middle, exit } = self;
        let body = ops.as_slice();
        if updated & scratch != 0 || updated == 0 || middle.is_some() { return None; }
        if multiply.is_some() && fold.is_none_or(|f| f.multiplier.is_none()) { return None; }
        let accumulator = fold.map_or(0, |f| bit(f.acc));
        if accumulator & (updated | scratch) != 0 { return None; }
        let output_mask = updated | scratch | accumulator;
        let mut input_mask = output_mask;
        let stable = |operand| match operand {
            Immediate(_) => true,
            Reg(r) => output_mask & bit(r) == 0,
            _ => false,
        };
        let mut changes = [None; 16];
        for u in updates.iter() { changes[u.reg.index as usize] = Some(u); }
        let mut address_mask = 0u16;
        let mut stride = 0i64;
        let mut address = |mut a: Address, at: usize| {
            if a.rip || a.narrow { return None; }
            let mut bias = i64::from(a.displacement);
            a.displacement = 0;
            let mut step = 0;
            for (reg, shift) in [(a.base, 0), (a.index, a.scale)] {
                let Some(r) = reg else { continue };
                address_mask |= 1 << r;
                if scratch & (1 << r) != 0 { return None; }
                let Some(u) = changes[r as usize] else { continue };
                if u.width != Width::Qword { return None; }
                let d = u.delta << shift;
                step += d;
                if u.at < at { bias += d; }
            }
            if step == 0 || stride != 0 && stride != step { return None; }
            stride = step;
            Some((Origin { address: a, bias }, step < 0))
        };

        let mut input = Span::default();
        let mut output = Span::default();
        let mut loads = InlineBuf::<Load, 8>::default();
        let mut stores = 0;
        let mut part = 0;
        let mut fill = Vec::new();
        let mut ramp = None;
        let mut alternating = false;
        let mut pending = 0;
        for (i, &op) in body.iter().enumerate() {
            let (addr, w, load) = match op {
                Instruction::Mov(w, Reg(reg), Memory(addr)) => {
                    (addr, w, Load { reg, width: w, signed: false })
                }
                Instruction::Extend(width, w, signed, reg, Memory(addr)) => {
                    (addr, w, Load { reg, width, signed })
                }
                Instruction::Mov(w, Memory(addr), src) => {
                    let (first, rev) = address(addr, i)?;
                    let bytes = w.bits() as usize / 8;
                    if stores == 8 {
                        return None;
                    }
                    if stores == 0 {
                        if scratch == 0 {
                            part = bytes;
                        }
                        alternating = loads.len() == 1;
                    }
                    if scratch != 0 {
                        if bytes != part {
                            return None;
                        }
                        let load = loads.get(stores)?;
                        if src != Reg(load.reg) || pending & bit(load.reg) == 0 {
                            return None;
                        }
                        pending &= !bit(load.reg);
                    } else {
                        // The one word a lap stores may itself advance.
                        if !stable(src) {
                            let Reg(r) = src else { return None };
                            let u = *changes[r.index as usize]?;
                            if stores != 0 || r != u.reg || r.high { return None; }
                            ramp = Some((u, u.at < i));
                        } else if ramp.is_some() { return None; }
                        if let Reg(r) = src { input_mask |= bit(r); }
                        fill.push((w, src));
                    }
                    output.append(first, bytes, rev && scratch != 0)?;
                    stores += 1;
                    continue;
                }
                _ => continue, // validated induction update
            };
            let (first, rev) = address(addr, i)?;
            let bytes = w.bits() as usize / 8;
            if loads.len() == 8
                || pending & bit(load.reg) != 0
                || stores > 0 && (!alternating || stores != loads.len())
            {
                return None;
            }
            if loads.is_empty() {
                part = bytes;
            }
            if bytes != part {
                return None;
            }
            pending |= bit(load.reg);
            input.append(first, bytes, rev)?;
            loads.push(load);
        }

        // A middle exit compares the lap's one load, or reads its own
        // operand, with an invariant or a second stream.
        let scan = if let Some((at, width, a, b, equal)) = exit {
            let bytes = width.bits() as usize / 8;
            // Compared before it is loaded, the register holds the word of
            // the lap before.
            let loaded = |o: Operand| matches!(o, Reg(r) if loads.len() == 1 && loads[0].reg == r && part == bytes)
                && body[..at].iter().any(|op| matches!(op, Instruction::Mov(_, Reg(_), Memory(_)) | Instruction::Extend(_, _, _, _, Memory(_))));
            let (reverse, other) = if loaded(a) { (false, b) } else if loaded(b) { (true, a) }
                else if loads.is_empty() && matches!(a, Memory(_)) { (false, b) }
                else if loads.is_empty() && matches!(b, Memory(_)) { (true, a) }
                else { return None };
            if loads.is_empty() {
                let Memory(addr) = (if reverse { b } else { a }) else { return None };
                let (first, rev) = address(addr, at)?;
                input.append(first, bytes, rev)?;
                part = bytes;
            }
            let bound = match other {
                Memory(addr) => {
                    let (first, rev) = address(addr, at)?;
                    output.append(first, bytes, rev)?;
                    None
                }
                o if stable(o) => {
                    if let Reg(r) = o { input_mask |= bit(r); }
                    Some(o)
                }
                _ => return None,
            };
            if stores != 0 || fold.is_some() || compare.is_some() { return None; }
            Some(ScanExit { width, compare: at, bound, reverse, equal })
        } else { None };
        let limit = if let Some((width, a, b)) = compare {
            let (operand, bound, reverse) = if stable(b) { (a, b, false) }
                else if stable(a) { (b, a, true) } else { return None };
            let varying = match operand {
                Reg(r) if updated & bit(r) != 0 => {
                    let u = *changes[r.index as usize]?;
                    if u.reg != r || u.width != width { return None; }
                    Some(u)
                }
                other => {
                    if !matches!(cc, 4 | 5) || stores != 0 { return None; }
                    let bytes = width.bits() as usize / 8;
                    match other {
                        Memory(addr) if loads.is_empty() => {
                            let (first, _) = address(addr, body.len())?;
                            input.append(first, bytes, false)?;
                            part = bytes;
                        }
                        Reg(r) if loads.len() == 1 && loads[0].reg == r && part == bytes => {}
                        _ => return None,
                    }
                    None
                }
            };
            if let Reg(r) = bound { input_mask |= bit(r); }
            Limit::Compare { width, varying, bound, reverse }
        } else {
            // The last flag writer decides the branch. An earlier one may
            // leave the carry, which the last lap replays from the updates
            // alone: the sum of a fold is not among them.
            let written = |u: &Update| u.flags.map_or(0, |(op, _)| crate::ir::arithmetic_flags_written(op));
            let last = updates.iter().filter(|u| u.flags.is_some()).max_by_key(|u| u.at).copied();
            if (always || fold.is_some()) && let Some(u) = last && updates.iter().any(|v| written(v) & !written(&u) != 0) { return None; }
            if always {
                if scan.is_none() { return None; }
                Limit::Unbounded(last)
            } else {
                let u = last?;
                if u.delta >= 0 { return None; }
                if !matches!((u.flags?.0, cc), (Alu::Sub, 3 | 5) | (Alu::Dec, 5)) { return None; }
                Limit::Update(u)
            }
        };
        input_mask |= address_mask | accumulator;
        if let Some(f) = fold {
            // One loaded word per lap feeds the accumulator, read only.
            let [load] = loads.as_slice() else { return None };
            let before = body.iter().position(|op| matches!(op,
                Instruction::Mov(_, Reg(r), Memory(_)) | Instruction::Extend(_, _, _, r, Memory(_)) if *r == load.reg));
            if stores != 0 || load.reg != f.source || address_mask & accumulator != 0
                || load.width.bits() < 32 || before.is_none_or(|at| at > f.add)
                || matches!(limit, Limit::Compare { varying: None, .. })
            {
                return None;
            }
        }
        let width = stride.unsigned_abs() as usize;
        if input.first.is_none() && width <= 8 {
            part = width;
        }
        if part == 0
            || width == 0
            || width % part != 0
            || width / part > 8
            || input.first.is_some() && input.bytes != width
            || output.first.is_some() && output.bytes != width
            || input.first.is_some() && output.first.is_some() && scan.is_none()
                && (stores != loads.len() || pending != 0)
            || output.first.is_none() && loads.len() > 1
        {
            return None;
        }
        if ramp.is_some() && width != part { return None; }
        if width > 8 && !fill.is_empty() {
            // A long fill repeats one word. Only distinct live operands
            // can still disagree after compilation.
            if fill.iter().any(|(w, _)| w.bits() as usize != part * 8) { return None; }
            if fill.iter().all(|v| *v == fill[0]) { fill.truncate(1); }
        }
        let cost = (body.len() + usize::from(compare.is_some()) + 1) as u32;
        Some(Repeat {
            input, output, fill, ramp, updates, loads, limit, cuts, input_mask, output_mask, fold, scan,
            width, part, backward: stride < 0, alternating, cc, always, cost,
        })
    }
}

// One immutable proof for an observed lap, independent of its entry values.
pub(crate) struct Repeat {
    fold: Option<FoldOp>,
    scan: Option<ScanExit>,
    input: Span,
    output: Span,
    fill: Vec<(Width, Operand)>,
    // The stored register's update, and whether it comes before the store.
    ramp: Option<(Update, bool)>,
    updates: InlineBuf<Update, 3>,
    loads: InlineBuf<Load, 8>,
    limit: Limit,
    cuts: [Cut; CAPACITY + 1],
    input_mask: u16,
    output_mask: u16,
    width: usize,
    part: usize,
    backward: bool,
    alternating: bool,
    cc: u8,
    always: bool,
    cost: u32,
}

pub(crate) enum Bound {
    Counter(Width, Operand, Operand, u64),
    Scan(u32),
}

/// Masks are in guest register order. They must cover the entire lap,
/// even when a producer appears after the latch in the Wasm layout.
pub(crate) struct Offer {
    pub span: Option<Box<SpanCopy>>,
    pub distance: Bound,
    pub input: u16,
    pub output: u16,
    pub register_only: bool,
}

/// A contiguous transfer whose only runtime predicates are the trip
/// count and the two live page grants. The generator can consume this
/// descriptor in place, without exporting the guest register tuple.
pub(crate) struct SpanCopy {
    pub source: Address,
    pub destination: Address,
    pub steps: Vec<(Register, Width, i64)>,
    pub bytes: usize,
    pub unit: usize,
    pub backward: bool,
    pub cost: u32,
}

/// Most bindings never reach a summary. Allocate only the pointer
/// table on first use, then construct each reached latch once.
#[derive(Default)]
pub(crate) struct Index(std::cell::OnceCell<Box<[Slot]>>);

#[derive(Default)]
struct Slot {
    lap: std::cell::OnceCell<Option<Box<Lap>>>,
    // Offers in a row that advanced too little to pay for themselves.
    idle: std::cell::Cell<u32>,
    // Entries of the region whose first offer is refused unseen.
    skip: std::cell::Cell<u32>,
}

impl Index {
    pub(crate) fn get(&self, plan: &crate::jit::region::Plan, tail: usize) -> Option<&Lap> {
        let slots = self.0.get_or_init(|| (0..plan.operations.len()).map(|_| Slot::default()).collect());
        slots[tail].lap.get_or_init(|| {
            let lap = Lap::at(plan, tail)?;
            if let Lap::Whole(whole) = &lap { whole.defer(); }
            Some(Box::new(lap))
        }).as_deref()
    }

    /// A refusal without a look, and the arrivals to let pass after it. The
    /// wait in the generated code ends with its activation; a loop that is
    /// entered often and never gains must not be examined on every entry.
    pub(crate) fn skip(&self, tail: usize) -> Option<u32> {
        let slot = self.0.get()?.get(tail)?;
        let left = slot.skip.get().checked_sub(1)?;
        slot.skip.set(left);
        Some(Self::PAUSE)
    }

    const PAUSE: u32 = 64;

    /// How many arrivals the latch lets pass before its next offer. An
    /// inner loop of a few laps is cheaper in its own code than any proof;
    /// each offer that gains little doubles the wait. The bound keeps what
    /// a later long run can lose independent of its laps.
    pub(crate) fn wait(&self, tail: usize, paid: u32) -> u32 {
        const WORTH: u32 = 2048;
        const FREE: u32 = 3;
        const MOST: u32 = 12;
        let Some(slot) = self.0.get().and_then(|s| s.get(tail)) else { return 0 };
        // A transfer of words pays from its first page and has its own bound.
        if matches!(slot.lap.get().and_then(|l| l.as_deref()), Some(Lap::Words(_))) { return 0; }
        let idle = if paid >= WORTH { 0 } else { (slot.idle.get() + 1).min(FREE + MOST) };
        slot.idle.set(idle);
        let wait = if idle <= FREE { 0 } else { 1 << (idle - FREE) };
        slot.skip.set(wait / Self::PAUSE);
        wait
    }
}

/// Freeze the shape, never a prior result or a memory permission.
pub(crate) enum Lap {
    Words(Repeat),
    Scan(scan::Scan),
    Chase(chase::Chase),
    /// The long arm, then the lap that leaves at the arm's entry.
    Registers { tapes: Box<[crate::solver::polynomial::Polynomial]>, long: bool },
    /// The same, with fixed memory cells as further coordinates.
    Cells(Box<[cells::Cells]>),
    /// Laps composed over the period of their arms, else the lap alone.
    Composed(cells::Composed, Option<Box<Lap>>),
    /// Laps whose cells move with a period, as one lap on fixed cells.
    Rotated(cells::Rotated),
    /// A loop around others, or on vectors: only complete laps advance.
    Whole(cells::Whole),
}

impl Lap {
    pub(crate) fn at(plan: &crate::jit::region::Plan, tail: usize) -> Option<Self> {
        let edge = plan.operations.get(tail)?;
        if !matches!(edge.rule.instruction, Instruction::Branch(..) | Instruction::Jump(_)) { return None; }
        if let Some(words) = Repeat::at(plan, tail) {
            return Some(Self::Words(words));
        }
        if matches!(edge.rule.instruction, Instruction::Jump(_)) { return None; }
        // The other proofs take each inner loop for one that ends at once.
        if let Some(whole) = cells::Whole::around(plan, tail) {
            return Some(Self::Whole(whole));
        }
        let alone = Self::alone(plan, tail);
        if alone.as_ref().is_none_or(Self::solved) && let Some(composed) = cells::Composed::at(plan, tail) {
            return Some(Self::Composed(composed, alone.map(Box::new)));
        }
        if alone.is_none() && let Some(rotated) = cells::Rotated::at(plan, tail) {
            return Some(Self::Rotated(rotated));
        }
        alone
    }

    fn alone(plan: &crate::jit::region::Plan, tail: usize) -> Option<Self> {
        use crate::solver::polynomial::Polynomial;
        let long = Polynomial::from_return(plan, tail, false);
        let has_long = long.is_some();
        let tapes: Box<[_]> = long.into_iter().chain(Polynomial::from_return(plan, tail, true)).collect();
        let cells: Box<[_]> = [(false, true), (true, true), (false, false), (true, false)].into_iter()
            .filter_map(|(short, held)| cells::Cells::at(plan, tail, short, held)).filter(cells::Cells::closes).collect();
        // A slice computed once leaves a tape free of its nonlinear words.
        if !tapes.is_empty() && !cells.iter().any(cells::Cells::sliced) {
            return Some(Self::Registers { tapes, long: has_long });
        }
        if !cells.is_empty() {
            return Some(Self::Cells(cells));
        }
        if let Some(scan) = scan::Scan::at(plan, tail) {
            return Some(Self::Scan(scan));
        }
        if let Some(chase) = chase::Chase::at(plan, tail) {
            return Some(Self::Chase(chase));
        }
        None
    }

    /// After a refusal: the grant that a proved exit needs.
    pub(crate) fn wanted(&self) -> u32 {
        match self {
            Self::Registers { tapes, .. } => tapes.iter().map(|t| t.wanted()).max().unwrap_or(0),
            Self::Composed(_, Some(alone)) => alone.wanted(),
            Self::Whole(whole) => whole.wanted(),
            _ => 0,
        }
    }

    /// A proof that advances many laps at once.
    pub(crate) fn solved(&self) -> bool {
        matches!(self, Self::Registers { .. } | Self::Cells(_) | Self::Composed(..) | Self::Rotated(_) | Self::Whole(_))
    }

    /// Only the lap that leaves where an arm begins was proved.
    pub(crate) fn exits_at_arm(&self) -> bool {
        match self {
            Self::Composed(_, Some(alone)) => alone.exits_at_arm(),
            _ => matches!(self, Self::Registers { long: false, .. }),
        }
    }

    pub(crate) fn offer(&self, paged: bool) -> Option<Offer> {
        match self {
            // Process memory runs the same transfer through its owner. The
            // inline span copy reads paged memory only.
            Self::Words(words) => Some(Offer {
                span: if paged { words.copy() } else { None }, distance: words.distance(),
                input: words.input_mask, output: words.output_mask, register_only: false,
            }),
            Self::Scan(scan) => paged.then_some(Offer {
                span: None, distance: Bound::Scan(scan.cost()), input: u16::MAX, output: u16::MAX, register_only: true,
            }),
            // Local memory and plain pages are both read without effects.
            Self::Chase(chase) => Some(Offer {
                span: None, distance: Bound::Scan(chase.cost()), input: u16::MAX, output: u16::MAX, register_only: true,
            }),
            Self::Registers { tapes, .. } => {
                let mask = tapes.iter().fold(0, |m, t| m | t.operands());
                let length = tapes.iter().map(|t| t.length).max().unwrap();
                Some(Offer { span: None, distance: Bound::Scan(length), input: mask, output: mask, register_only: true })
            }
            Self::Cells(tapes) => {
                let mask = tapes.iter().fold(0, |m, t| m | t.operands());
                let length = tapes.iter().map(|t| t.length()).max().unwrap();
                Some(Offer { span: None, distance: Bound::Scan(length), input: mask, output: mask, register_only: true })
            }
            Self::Rotated(rotated) => Some(Offer {
                span: None, distance: Bound::Scan(rotated.length()), input: rotated.operands(), output: rotated.operands(), register_only: true,
            }),
            Self::Whole(whole) => Some(Offer {
                span: None, distance: Bound::Scan(whole.length()), input: u16::MAX, output: u16::MAX, register_only: true,
            }),
            Self::Composed(composed, alone) => {
                let inner = alone.as_ref().and_then(|a| a.offer(paged));
                let mask = composed.operands() | inner.as_ref().map_or(0, |o| o.input | o.output);
                Some(Offer {
                    span: None, distance: Bound::Scan(composed.length()), input: mask, output: mask, register_only: true,
                })
            }
        }
    }

    /// Return the debit and both endpoints of the last paid instruction.
    /// A refusal leaves all live operands available to the same edge.
    pub(crate) fn apply(
        &self, plan: &crate::jit::region::Plan, tail: usize, cpu: &mut Cpu,
        memory: &mut super::Memory, index: &mut crate::mem::index::SpanIndex, static_process: bool,
        left: u32, previous: u64,
    ) -> Option<(u32, u64, u64)> {
        use crate::jit::region::Target::Inside;
        match self {
            Self::Scan(scan) => scan.apply(plan, cpu, memory, left),
            Self::Chase(chase) => chase.apply(cpu, memory, left),
            Self::Registers { tapes, .. } => {
                let decode = |pc| crate::exec::rules::decode_for_entry(memory, pc, &mut Default::default())
                    .ok().map(|w| (w.rule.instruction, w.rule.length));
                let (paid, last) = tapes.iter().find_map(|t| t.prefix(cpu, left, decode))?;
                Some((paid, last, cpu.pc))
            }
            Self::Cells(tapes) => {
                let (paid, last) = tapes.iter().find_map(|t| t.apply(cpu, memory, index, left))?;
                Some((paid, last, cpu.pc))
            }
            Self::Rotated(rotated) => {
                let (paid, last) = rotated.apply(plan, cpu, memory, index, left)?;
                Some((paid, last, cpu.pc))
            }
            Self::Whole(whole) => {
                let Inside(head) = plan.operations[tail].taken else { return None };
                cpu.pc = plan.operations[head as usize].pc;
                let (paid, last) = whole.apply(cpu, memory, index, &|_| None, left)?;
                // The laps that stay rewrite the flags, but the generated latch
                // tests them once more now, and those it passed may be stale.
                // A complete lap ends in the taken branch.
                if let Instruction::Branch(cc, _) = plan.operations[tail].rule.instruction { cpu.satisfy(cc); }
                Some((paid, last, cpu.pc))
            }
            Self::Composed(composed, alone) => match composed.apply(plan, cpu, memory, index, left) {
                Some((paid, last)) => Some((paid, last, cpu.pc)),
                None => alone.as_ref()?.apply(plan, tail, cpu, memory, index, static_process, left, previous),
            },
            Self::Words(words) => {
                debug_assert_eq!(words.cuts[0].ordinal as usize, tail);
                let (paid, part) = words.run(cpu, memory, index, static_process, left, previous)?;
                let last = &plan.operations[words.cuts[part].ordinal as usize];
                let next = if part == 0 && (words.always || cpu.condition(words.cc)) {
                    let Inside(j) = last.taken else { unreachable!() };
                    plan.operations[j as usize].pc
                } else {
                    last.pc.wrapping_add(last.rule.length.into())
                };
                Some((paid, last.pc, next))
            }
        }
    }
}

impl Repeat {
    pub(crate) fn at(plan: &crate::jit::region::Plan, tail: usize) -> Option<Self> {
        use crate::jit::region::Target::{Inside, Outside};
        let edge = plan.operations.get(tail)?;
        let (cc, always) = match edge.rule.instruction {
            Instruction::Branch(cc @ 2..=7, _) => (cc, false),
            Instruction::Jump(_) => (5, true),
            _ => return None,
        };
        let Inside(mut next) = edge.taken else { return None };
        let mut body = Body::default();
        body.cuts[0].ordinal = tail as u32;
        for length in 1..=CAPACITY {
            let op = plan.operations.get(next as usize)?;
            // A middle branch may leave the loop when it is taken. One
            // taken to stay in it has the opposite condition.
            let j = match (op.rule.instruction, op.taken, op.fallthrough) {
                (Instruction::Branch(..), Outside(_), Inside(j)) => j,
                (Instruction::Branch(..), ..) => return None,
                (_, Inside(j), _) => j,
                _ => return None,
            };
            let last = j as usize == tail;
            body.push(op.rule.instruction, last)?;
            body.cuts[length].ordinal = next;
            if last { return body.finish(cc, always); }
            next = j;
        }
        None
    }

    fn copy(&self) -> Option<Box<SpanCopy>> {
        if self.scan.is_some() { return None; }
        // For an ordered comparison the step must approach the limit.
        // Before the last step, strict and inclusive guards agree.
        if let Limit::Compare { varying: Some(u), reverse, .. } = self.limit {
            if self.cc != 5 && !(matches!(self.cc, 2 | 3 | 6 | 7)
                && matches!(self.cc, 3 | 7) == ((u.delta < 0) ^ reverse)) {
                return None;
            }
        } else if !matches!(self.limit, Limit::Update(_)) {
            return None;
        }
        let start = |span: &Span| {
            let first = span.first?;
            if !span.guards.is_empty() { return None; }
            let displacement = (first.bias - span.back as i64).try_into().ok()?;
            Some(Address { displacement, ..first.address })
        };
        Some(Box::new(SpanCopy {
            source: start(&self.input)?,
            destination: start(&self.output)?,
            steps: self.updates.iter().map(|u| (u.reg, u.width, u.delta)).collect(),
            bytes: self.width,
            unit: if self.alternating { self.part } else { self.width },
            backward: self.backward,
            cost: self.cost,
        }))
    }

    // A forecast has no authority. Resolve the actual count in bind.
    pub(crate) fn distance(&self) -> Bound {
        let (u, bound) = match self.limit {
            Limit::Compare { varying: Some(u), bound, .. } => (u, bound),
            Limit::Compare { varying: None, .. } | Limit::Unbounded(_) => return Bound::Scan(self.cost),
            Limit::Update(u) => (u, Immediate(0)),
        };
        let (hi, lo) = if u.delta < 0 { (Reg(u.reg), bound) } else { (bound, Reg(u.reg)) };
        Bound::Counter(u.width, hi, lo, u.delta.unsigned_abs())
    }

    fn bind(&self, cpu: &Cpu, mut count: u32) -> Option<Stream<'_>> {
        let value = |operand, w: Width| match operand {
            Immediate(v) => v & w.mask(),
            Reg(r) => cpu.read(r, w),
            Memory(_) => unreachable!(),
        };
        let flags = match self.limit {
            Limit::Compare { width, varying, bound, reverse } => {
                let bound = value(bound, width);
                if let Some(u) = varying {
                    let n = u.limit(cpu.read(u.reg, width), bound, self.cc, reverse)?;
                    count = u64::from(count).min(n) as u32;
                }
                Flags::Compare { width, varying: varying.map(|u| u.reg), bound, reverse }
            }
            Limit::Unbounded(u) => u.map_or(Flags::None, Flags::Update),
            Limit::Update(u) => {
                let laps = cpu.read(u.reg, u.width) / u.delta.unsigned_abs();
                count = u64::from(count).min(laps.saturating_add(u64::from(self.cc == 3))) as u32;
                Flags::Update(u)
            }
        };
        if count == 0 { return None; }
        let mut request = Transfer::group(
            self.input.resolve(cpu)?, self.output.resolve(cpu)?, self.part,
            self.width / self.part, self.backward, count, self.alternating,
        );
        if let Flags::Compare { varying: None, bound, .. } = flags {
            request = request.until(bound, self.cc == 5);
        }
        if let Some((&(w, src), rest)) = self.fill.split_first() {
            let mut seed = value(src, w);
            if self.width <= 8 {
                let mut shift = w.bits();
                for &(w, src) in rest {
                    seed |= value(src, w) << shift;
                    shift += w.bits();
                }
            } else if rest.iter().any(|&(w, src)| value(src, w) != seed) {
                return None;
            }
            request = request.fill(seed);
            if let Some((u, updated)) = self.ramp {
                // A doubleword register that has not wrapped yet may hold high bits.
                let word = cpu.read(u.reg, Width::Qword);
                let first = if updated { word.wrapping_add_signed(u.delta) & u.width.mask() } else { word };
                if first & !u.width.mask() != 0 { return None; }
                request = request.fill(first).ramp(u.delta as u64, u.width.mask());
            }
        }
        if let Some(x) = self.scan {
            request = request.until(x.bound.map_or(0, |o| value(o, x.width)), x.equal);
        }
        if let Some(f) = self.fold {
            let load = self.loads[0];
            request = request.fold(crate::mem::Fold {
                multiplier: f.multiplier.map_or(1, |(_, k)| k), initial: cpu.read(f.acc, f.width),
                signed: load.signed, mask: load.width.mask() & f.width.mask(),
            });
        }
        Some(Stream { fold: self.fold, scan: self.scan, request, updates: &self.updates, loads: &self.loads, flags, part: self.part })
    }

    // Called only after the branch was taken. Reconstruct its flags
    // from the same final operands if the next grant is shorter than
    // one lap. A refused prefix cannot change registers or memory.
    pub(crate) fn run(
        &self, cpu: &mut Cpu, memory: &mut super::Memory, index: &mut crate::mem::index::SpanIndex,
        static_process: bool, left: u32, previous: u64,
    ) -> Option<(u32, usize)> {
        if left == 0 { return None; }
        let (whole, tail) = (left / self.cost, (left % self.cost) as usize);
        let cut = self.cuts[tail];
        let reads = usize::from(cut.reads);
        let compare = matches!(self.limit, Limit::Compare { .. }) && tail + 1 == self.cost as usize;
        let mut lap = self.bind(cpu, whole.max(1))?;
        lap.request.count = lap.request.count.min(whole as usize);
        let mut count = 0;
        if lap.request.count != 0 {
            let mut send = |request| if memory.has_word_pages() {
                memory.committed(request)
            } else {
                memory.transfer(request, static_process, index).ok()
            };
            let done = lap.complete(&mut send)?;
            count = done.count;
            lap.restore(cpu, done);
        }
        if count == whole && tail != 0 && (whole == 0 || cpu.condition(self.cc)) && memory.has_word_pages()
            && self.fold.is_none() && self.scan.is_none()
            && let Some(words) = memory.final_group(lap.request, reads, usize::from(cut.bytes))
        {
            if whole == 0 { lap.status(cpu, previous); }
            lap.restore_loads(cpu, words, reads);
            for u in lap.updates.iter().filter(|u| u.at < tail) {
                let value = cpu.read(u.reg, u.width);
                let next = match u.flags {
                    Some((op, v)) => cpu.arithmetic(op, u.width, value, v),
                    None => value.wrapping_add_signed(u.delta),
                };
                cpu.write(u.reg, u.width, next);
            }
            if compare { lap.status(cpu, words.last); }
            return Some((left, tail));
        }
        (count != 0).then_some((count * self.cost, 0))
    }
}

impl Stream<'_> {
    /// Transfer the complete laps. The lap that stops a scan leaves in its
    /// middle: run those before it and leave that one to the ordinary code.
    fn complete(
        &mut self, mut send: impl FnMut(crate::mem::Transfer) -> Option<crate::mem::Progress>,
    ) -> Option<crate::mem::Progress> {
        let done = send(self.request)?;
        if self.scan.is_none_or(|x| (done.last == done.extra[0]) != x.equal) { return Some(done); }
        if done.count < 2 { return None; }
        self.request.count = done.count as usize - 1;
        send(self.request)
    }

    // Materialize the last completed group. All updates are independent,
    // and a partial destination register retains its untouched high bits.
    fn restore(&self, cpu: &mut Cpu, done: crate::mem::Progress) {
        for u in self.updates.iter() {
            let value = cpu.read(u.reg, u.width).wrapping_add_signed(u.delta * i64::from(done.count));
            cpu.write(u.reg, u.width, value);
        }
        self.restore_loads(cpu, done, self.loads.len());
        if let Some(f) = self.fold {
            cpu.write(f.acc, f.width, done.fold[1]);
        }
        // Each flag producer of the last lap, replayed in lap order. The
        // IMUL of a fold is replaced by its ADD.
        let last = match self.flags {
            Flags::Update(u) => Some(u.at),
            _ => None,
        };
        let replay = |cpu: &mut Cpu, range: std::ops::Range<usize>| {
            for u in self.updates.iter().filter(|u| range.contains(&u.at) && last.is_some_and(|at| u.at <= at)) { u.replay(cpu); }
        };
        // A lap has a fold or a middle exit, never both.
        let middle = self.fold.map(|f| f.add).or(self.scan.map(|x| x.compare)).unwrap_or(0);
        replay(cpu, 0..middle);
        if let Some(f) = self.fold {
            let product = done.fold[0].wrapping_mul(f.multiplier.map_or(1, |(_, k)| k)) & f.width.mask();
            cpu.arithmetic(Alu::Add, f.width, product, cpu.read(f.source, f.width));
        }
        if let Some(x) = self.scan {
            let (a, b) = (done.last, done.extra[0]);
            let (a, b) = if x.reverse { (b, a) } else { (a, b) };
            cpu.arithmetic(Alu::Compare, x.width, a, b);
        }
        replay(cpu, middle..usize::MAX);
        if let Flags::Compare { .. } = self.flags { self.status(cpu, done.last); }
    }

    fn restore_loads(&self, cpu: &mut Cpu, done: crate::mem::Progress, count: usize) {
        for (i, load) in self.loads.iter().take(count).enumerate() {
            let shift = 64 - 8 * self.part;
            let last = done.word(i);
            let value = if load.signed { ((last << shift) as i64 >> shift) as u64 } else { last };
            cpu.write(load.reg, load.width, value);
        }
    }

    fn status(&self, cpu: &mut Cpu, last: u64) {
        match self.flags {
            Flags::Compare { width, varying, bound, reverse } => {
                let observed = varying.map_or(last, |r| cpu.read(r, width));
                let (a, b) = if reverse { (bound, observed) } else { (observed, bound) };
                cpu.arithmetic(Alu::Compare, width, a, b);
            }
            Flags::Update(last) => for u in self.updates.iter().filter(|u| u.at <= last.at) { u.replay(cpu); }
            Flags::None => {}
        }
    }
}


#[cfg(test)]
#[path = "../../test/unit/exec/stream.rs"]
mod tests;
