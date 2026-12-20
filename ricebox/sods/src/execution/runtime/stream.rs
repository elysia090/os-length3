//! A taken edge is a hint. Re-read the live placements, derive one
//! contiguous group per lap, and ask the memory owner for a paid prefix.
//! Partial laps stay with the instruction dispatcher.
use super::{Cpu, Engine, Instruction, PaidWork};
use crate::{
    inline::InlineBuf,
    memory::Transfer,
    x86::{Address, Alu, Operand, Register, Width},
};
use Operand::{Immediate, Memory, Register as Reg};

const CAPACITY: usize = 12;

impl Engine {
    /// Look only at existing instruction starts. In particular this cannot
    /// fetch through a guest page boundary or create a new dependency.
    fn placed(&self, pc: u64, epoch: u64) -> Option<crate::rule::Rule> {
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
        self.check_rule(self.rules.rule(id), handle).ok().map(|pair| pair.0)
    }

    #[inline(never)]
    pub(super) fn run_stream(&mut self, left: &mut u32) -> Option<()> {
        let (head, tail) = self.stream.take()?;
        if self.cpu.pc != head || tail - head > 15 * CAPACITY as u64 || !self.can_continue() {
            return None;
        }
        let epoch = self.memory.code_epoch();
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
        let lap = body.prove(&self.cpu, cc, limit)?;
        let done = self.memory.transfer(lap.request, self.static_process, &mut self.index).ok()?;
        self.window.graph.remember_stream(head, tail);
        lap.restore(&mut self.cpu, done);
        PaidWork::completed(cost * done.count).record(left, &mut self.work);
        if self.cpu.condition(cc) {
            self.stream = Some((head, tail));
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

    // A strict order can change only on reaching or crossing the
    // threshold. Include that lap, then use the real final comparison.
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

#[derive(Default)]
struct Span {
    first: Option<u64>,
    bytes: usize,
}
impl Span {
    fn append(&mut self, first: u64, bytes: usize, backward: bool) -> Option<()> {
        if let Some(low) = self.first {
            if backward {
                if first.checked_add(bytes as u64)? != low {
                    return None;
                }
                self.first = Some(first);
            } else if low.checked_add(self.bytes as u64)? != first {
                return None;
            }
        } else {
            self.first = Some(first);
        }
        self.bytes += bytes;
        Some(())
    }
}

enum Flags {
    Compare { width: Width, varying: Option<Register>, bound: u64, reverse: bool },
    Update(Update),
}

struct Stream {
    request: Transfer,
    updates: InlineBuf<Update, 3>,
    loads: InlineBuf<Load, 8>,
    flags: Flags,
    part: usize,
}

// Check the static shape while walking the live starts. An unsupported
// instruction ends discovery before any subsequent placement lookup.
#[derive(Default)]
struct Body {
    ops: InlineBuf<Instruction, CAPACITY>,
    compare: Option<(Width, Operand, Operand)>,
    updated: u16,
    scratch: u16,
    updates: InlineBuf<Update, 3>,
}

fn bit(r: Register) -> u16 {
    1u16 << r.index
}

impl Body {
    fn push(&mut self, op: Instruction, last: bool) -> Option<()> {
        match op {
            Instruction::Alu(Alu::Compare, w, a, b) if last => {
                self.compare = Some((w, a, b));
                return Some(());
            }
            Instruction::Mov(_, Reg(r), Memory(_)) | Instruction::Extend(_, _, _, r, Memory(_)) => {
                if r.high {
                    return None;
                }
                self.scratch |= bit(r);
            }
            Instruction::Mov(_, Memory(_), _) => {}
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

    fn prove(self, cpu: &Cpu, cc: u8, mut limit: u32) -> Option<Stream> {
        let Self { ops, compare, updated, scratch, updates } = self;
        let body = ops.as_slice();
        if updated & scratch != 0 || updated == 0 {
            return None;
        }
        let stable = |operand, w: Width| match operand {
            Immediate(v) => Some(v & w.mask()),
            Reg(r) if (updated | scratch) & bit(r) == 0 => Some(cpu.read(r, w)),
            _ => None,
        };

        let mut stride = 0i64;
        let mut address = |a: Address, at: usize| {
            if a.rip || a.narrow || [a.base, a.index].into_iter().flatten().any(|r| scratch & (1 << r) != 0) {
                return None;
            }
            let mut first = cpu.address_with_stack(a, 0, None);
            let mut step = 0;
            for u in updates.iter() {
                let factor = i64::from(a.base == Some(u.reg.index))
                    + (i64::from(a.index == Some(u.reg.index)) << a.scale);
                if factor == 0 {
                    continue;
                }
                if u.width != Width::Qword {
                    return None;
                }
                let d = factor * u.delta;
                step += d;
                if u.at < at {
                    first = first.wrapping_add_signed(d);
                }
            }
            if step == 0 || stride != 0 && stride != step {
                return None;
            }
            stride = step;
            Some((first, step < 0))
        };

        let mut input = Span::default();
        let mut output = Span::default();
        let mut loads = InlineBuf::<Load, 8>::default();
        let mut stores = 0;
        let mut part = 0;
        let mut seed = 0;
        let mut repeat = true;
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
                        let word = stable(src, w)?;
                        // Pack a short pattern. Longer fills must repeat
                        // one invariant word at every slot.
                        repeat &= bytes == part && (stores == 0 || seed & w.mask() == word);
                        if output.bytes + bytes <= 8 {
                            seed |= word << (8 * output.bytes);
                        } else if !repeat {
                            return None;
                        }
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

        let mut stop = None;
        let flags = if let Some((width, a, b)) = compare {
            let (operand, bound, reverse) =
                if let Some(v) = stable(b, width) { (a, v, false) } else { (b, stable(a, width)?, true) };
            let varying = match operand {
                Reg(r) if updated & bit(r) != 0 => {
                    let u = updates.iter().find(|u| u.reg == r && u.width == width)?;
                    let n = u.limit(cpu.read(r, width), bound, cc, reverse)?;
                    limit = u64::from(limit).min(n) as u32;
                    Some(r)
                }
                other => {
                    if !matches!(cc, 4 | 5) || stores != 0 {
                        return None;
                    }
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
                    stop = Some((bound, cc == 5));
                    None
                }
            };
            Flags::Compare { width, varying, bound, reverse }
        } else {
            // With no CMP, a single arithmetic update owns the live flags.
            // For JAE stop before the first borrowing subtraction.
            let mut writers = updates.iter().filter(|u| u.flags.is_some());
            let u = *writers.next()?;
            if writers.next().is_some() || u.delta >= 0 {
                return None;
            }
            let (op, _) = u.flags?;
            if !matches!((op, cc), (Alu::Sub, 3 | 5) | (Alu::Dec, 5)) {
                return None;
            }
            let n = cpu.read(u.reg, u.width) / u.delta.unsigned_abs();
            limit = u64::from(limit).min(n) as u32;
            Flags::Update(u)
        };
        let width = stride.unsigned_abs() as usize;
        if input.first.is_none() && width <= 8 {
            part = width;
        }
        if limit < 2
            || part == 0
            || width == 0
            || width % part != 0
            || width / part > 8
            || input.first.is_some() && input.bytes != width
            || output.first.is_some() && output.bytes != width
            || input.first.is_some() && output.first.is_some() && (stores != loads.len() || pending != 0)
            || output.first.is_none() && loads.len() > 1
        {
            return None;
        }
        let mut request =
            Transfer::group(input.first, output.first, part, width / part, stride < 0, limit, alternating);
        if let Some((bound, equal)) = stop {
            request = request.until(bound, equal);
        }
        if input.first.is_none() {
            request = request.fill(seed);
        }
        Some(Stream { request, updates, loads, flags, part })
    }
}

impl Stream {
    // Materialize the last completed group. All updates are independent,
    // and a partial destination register retains its untouched high bits.
    fn restore(self, cpu: &mut Cpu, done: crate::memory::Progress) {
        for u in self.updates.iter() {
            let value = cpu.read(u.reg, u.width).wrapping_add_signed(u.delta * i64::from(done.count));
            cpu.write(u.reg, u.width, value);
        }
        for (i, load) in self.loads.iter().enumerate() {
            let shift = 64 - 8 * self.part;
            let last = done.word(i);
            let value = if load.signed { ((last << shift) as i64 >> shift) as u64 } else { last };
            cpu.write(load.reg, load.width, value);
        }
        match self.flags {
            Flags::Compare { width, varying, bound, reverse } => {
                let observed = varying.map_or(done.last, |r| cpu.read(r, width));
                let (a, b) = if reverse { (bound, observed) } else { (observed, bound) };
                cpu.arithmetic(Alu::Compare, width, a, b);
            }
            Flags::Update(u) => {
                let (kind, operand) = u.flags.unwrap();
                let before = cpu.read(u.reg, u.width).wrapping_add_signed(-u.delta);
                cpu.arithmetic(kind, u.width, before, operand);
            }
        }
    }
}
