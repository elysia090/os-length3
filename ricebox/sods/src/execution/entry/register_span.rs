//! An owner-local register computation with exact guest instruction cuts.
//! Never lower a covered PC into a second entry or compile an indirect
//! arrival as a separate prefix. A real taken edge can continue in place.
use super::{*, carry::{CarrySource, CarryWord}};
use crate::hot::HotLoops;

pub(super) struct RegisterSpans {
    spans: Vec<Span>,
}

pub(super) struct Span {
    head: u64,
    register: Register,
    width: Width,
    bytes: Vec<u8>,
    cuts: Vec<Cut>,
    starts: u32,
    runs: Vec<Run>,
    reads_carry: bool,
    latch: Option<Latch>,
}

// A run of equal-width instructions needs just one affine PC map, even
// across pages. The opcode and the width of an instruction may change
// independently, so cuts and arithmetic runs do not share an index.
struct Cut {
    byte: u32,
    ordinal: u32,
    width: u32,
}

struct Run {
    end: u32,
    op: Alu,
    source: Operand,
    next_reads_carry: bool,
}

struct Latch {
    counter: Register,
    width: Width,
    backedge: Backedge,
    exit: u64,
    payload: Option<LapEffect>,
    fold_carry: bool,
}

#[derive(Clone, Copy)]
enum Backedge {
    Direct,
    Register(Register),
}

fn shape(instruction: Instruction) -> Option<(Alu, Width, Register, Operand)> {
    let Instruction::Alu(
        op @ (Alu::Add | Alu::Sub | Alu::Xor | Alu::Or | Alu::And | Alu::Compare | Alu::Test | Alu::Adc | Alu::Sbb),
        width @ (Width::Dword | Width::Qword),
        Operand::Register(dst),
        src,
    ) = instruction else { return None };
    if dst.high { return None; }
    if !matches!(src, Operand::Immediate(_)) && src != Operand::Register(dst)
        && !(matches!(op, Alu::Adc | Alu::Sbb) && matches!(src, Operand::Register(r) if !r.high))
    {
        return None;
    }
    Some((op, width, dst, src))
}

impl RegisterSpans {
    pub(super) fn remember_reached(&mut self, span: Span) {
        let at = self.spans.partition_point(|s| s.head < span.head);
        if self.spans.get(at).is_some_and(|s| s.head == span.head) {
            self.spans[at] = span;
        } else {
            self.spans.insert(at, span);
        }
    }

    pub(super) fn reached(span: Span) -> Self {
        Self { spans: vec![span] }
    }

    pub(super) fn at(&self, pc: u64) -> Option<&Span> {
        let index = self.spans.partition_point(|s| s.head <= pc).checked_sub(1)?;
        let span = &self.spans[index];
        (pc < span.end()?).then_some(span)
    }
}

impl Span {
    fn end(&self) -> Option<u64> {
        self.head.checked_add(self.bytes.len() as u64)
    }

    fn record(&mut self, record: &RuleRecord, bytes: &[u8]) {
        // Each graph vertex owns at most one page or one x86 instruction.
        let width = u32::from(record.rule.length);
        if self.cuts.last().is_none_or(|cut| cut.width != width) {
            self.cuts.push(Cut { byte: self.bytes.len() as u32, ordinal: self.starts, width });
        }
        self.bytes.extend_from_slice(bytes);
        self.starts += bytes.len() as u32 / width;
    }

    fn ordinal(&self, pc: u64) -> Option<u32> {
        let byte = u32::try_from(pc.checked_sub(self.head)?).ok()?;
        if byte as usize >= self.bytes.len() { return None; }
        let cut = &self.cuts[self.cuts.partition_point(|c| c.byte <= byte) - 1];
        let delta = byte - cut.byte;
        (delta % cut.width == 0).then_some(cut.ordinal + delta / cut.width)
    }

    fn pc(&self, ordinal: u32) -> u64 {
        let cut = &self.cuts[self.cuts.partition_point(|c| c.ordinal <= ordinal) - 1];
        self.head + u64::from(cut.byte + (ordinal - cut.ordinal) * cut.width)
    }

    fn push(&mut self, record: &RuleRecord, op: Alu, source: Operand, bytes: Option<&[u8]>) {
        self.record(record, bytes.unwrap_or(record.bytes.as_slice()));
        let end = self.starts;
        let reads_carry = matches!(op, Alu::Adc | Alu::Sbb);
        self.reads_carry |= reads_carry;
        if let Some(last) = self.runs.last_mut() {
            if last.op == op && last.source == source {
                last.end = end;
                return;
            }
            // This producer's flags are needed before the new run, not
            // just at grant exit. Record the dependency at discovery.
            last.next_reads_carry = reads_carry;
        }
        self.runs.push(Run { end, op, source, next_reads_carry: false });
    }

    fn append_latch(
        &mut self, memory: &Memory, dec_pc: u64, dec: RuleRecord, work: &mut Work,
    ) -> Option<()> {
        let Instruction::Alu(Alu::Dec, width @ (Width::Qword | Width::Dword),
            Operand::Register(counter), Operand::Immediate(1)) = dec.rule.instruction else { return None };
        if counter.high || self.register.index == counter.index { return None; }

        let branch_pc = dec_pc.checked_add(u64::from(dec.rule.length))?;
        let branch = crate::rule::decode_for_entry(memory, branch_pc, work).ok()?;
        let next = branch_pc.checked_add(u64::from(branch.rule.length))?;
        let (backedge, exit, end, indirect) = match branch.rule.instruction {
            Instruction::Branch(5, displacement)
                if next.wrapping_add_signed(displacement) == self.head =>
            {
                (Backedge::Direct, next, next, None)
            }
            Instruction::Branch(4, displacement) => {
                let jump = crate::rule::decode_for_entry(memory, next, work).ok()?;
                let Instruction::Indirect(false, Operand::Register(target)) = jump.rule.instruction else { return None };
                if target.high || target.index == counter.index || target.index == self.register.index {
                    return None;
                }
                let end = next.checked_add(u64::from(jump.rule.length))?;
                (Backedge::Register(target), next.wrapping_add_signed(displacement), end, Some((next, jump)))
            }
            _ => return None,
        };
        u32::try_from(end.checked_sub(self.head)?).ok()?;
        let records = [(dec_pc, dec), (branch_pc, branch)].into_iter().chain(indirect);
        let address = memory.address_view();
        if !records.clone().all(|(pc, record)| {
            let bytes = record.bytes.as_slice();
            executable_bytes(memory, pc, bytes).is_some()
                && (0..bytes.len()).all(|n| address.resolve(pc + n as u64, 1, crate::memory::EXECUTE).is_some())
        }) {
            return None;
        }

        for (_, record) in records {
            self.record(&record, record.bytes.as_slice());
        }
        let payload = (!self.reads_carry)
            .then(|| LapEffect::compose(&self.runs, self.width)).flatten();
        // DEC preserves CF. A single stable arithmetic run can therefore
        // advance the same (word, CF) across completed laps.
        let fold_carry = self.reads_carry && matches!(
            self.runs.as_slice(), [run] if run.source != Operand::Register(counter));
        self.latch = Some(Latch { counter, width, backedge, exit, payload, fold_carry });
        Some(())
    }

    /// The owner reached this exact PC. Equal instruction bytes can prove a
    /// real contiguous arithmetic run without building an entry graph. Never
    /// infer the next operation from a label or an unchecked executable page.
    #[cold]
    #[inline(never)]
    pub(super) fn discover_reached(memory: &Memory, head: u64, instruction: Instruction, work: &mut Work) -> Option<Self> {
        let (_, width, register, _) = shape(instruction)?;
        let mut span = Self {
            head, register, width, bytes: Vec::new(), cuts: Vec::new(), starts: 0,
            runs: Vec::new(), reads_carry: false, latch: None,
        };
        let address = memory.address_view();
        let mut pc = head;
        let mut tail = None;
        loop {
            let Ok(record) = crate::rule::decode_for_entry(memory, pc, work) else { break; };
            let Some((op, w, dst, src)) = shape(record.rule.instruction) else {
                tail = Some((pc,record));
                break;
            };
            if w != width || dst != register {
                break;
            }
            let len = usize::from(record.rule.length);
            let (page, _) = memory.fetch_slice(pc).ok()??;
            let mut count = 1;
            if page.get(len..).is_some_and(|rest| rest.starts_with(record.bytes.as_slice())) {
                count = resident::repeat_count(page, len);
            } else if pc == head {
                // A single observed operation is not a repeated run.
                return None;
            }
            let size = count * len;
            if u32::try_from(span.bytes.len().checked_add(size)?).is_err()
                || address.resolve(pc, size as u64, crate::memory::EXECUTE).is_none()
            {
                break;
            }
            work.fetched += (size - len) as u64;
            work.rule_hits += (count - 1) as u64;
            span.push(&record, op, src, (count > 1).then(|| &page[..size]));
            pc = pc.checked_add(size as u64)?;
        }
        if span.starts == 0 { return None; }
        if let Some((pc, record)) = tail {
            let _ = span.append_latch(memory, pc, record, work);
        }
        Some(span)
    }

    // Sources other than the destination are unchanged inside one payload.
    // A DEC register can be read here before or after its locally held update.
    fn carry_source(&self, cpu: &Cpu, run: &Run, counter: CounterAtLap) -> CarrySource {
        match run.source {
            Operand::Immediate(v) => CarrySource::Invariant(v),
            Operand::Register(r) if r == self.register => CarrySource::Destination,
            Operand::Register(r) => {
                let value = if let Some(latch) = &self.latch && r == latch.counter {
                    counter.read(latch.width)
                } else {
                    cpu.read(r, self.width)
                };
                CarrySource::Invariant(value)
            },
            Operand::Memory(_) => unreachable!(),
        }
    }

    fn advance_carry(&self, state: &mut State, cpu: &mut Cpu, run: &Run, counter: CounterAtLap, count: u32) -> CarrySource {
        state.publish_flags(cpu, self.width);
        let source = self.carry_source(cpu, run, counter);
        let word = CarryWord::read(state.value, cpu.flags).advance(run.op, self.width, source, count);
        state.value = word.value;
        cpu.flags = word.flags(cpu.flags);
        source
    }

    // Normally only the final producer contributes flags. An ADC/SBB also
    // needs the exact CF established by the immediately preceding producer.
    fn payload<const READS_CARRY: bool>(
        &self, state: &mut State, cpu: &mut Cpu, counter: CounterAtLap, mut at: u32, end: u32,
    ) {
        let first = if at == 0 { 0 } else { self.runs.partition_point(|run| run.end <= at) };
        for run in &self.runs[first..] {
            let next = run.end.min(end);
            let count = next - at;
            let mask = self.width.mask();
            if READS_CARRY && run.takes_carry() {
                let source = self.advance_carry(state, cpu, run, counter, count - 1);
                state.value = cpu.arithmetic(run.op, self.width, state.value, source.operand(state.value));
                state.dec = None;
            } else {
                if next == end || (READS_CARRY && run.next_reads_carry) {
                    let before = run.advance(state.value, count - 1, mask);
                    let src = if let Operand::Immediate(v) = run.source { v } else { before };
                    state.flags = Some((run.op, before, src));
                    state.dec = None;
                }
                state.value = run.advance(state.value, count, mask);
            }
            if next == end { break; }
            at = next;
        }
    }

    pub(super) fn run(&self, cpu: &mut Cpu, memory: &Memory, budget: u32, hot: &mut HotLoops) -> Option<u32> {
        // The admitted payload determines this once per grant. A producer with
        // no CF consumer has no carry tests or flag materialization per lap.
        if self.reads_carry {
            self.run_grant::<true>(cpu, memory, budget, hot)
        } else {
            self.run_grant::<false>(cpu, memory, budget, hot)
        }
    }

    #[inline(never)]
    fn run_grant<const READS_CARRY: bool>(
        &self, cpu: &mut Cpu, memory: &Memory, budget: u32, hot: &mut HotLoops,
    ) -> Option<u32> {
        if budget == 0 || cpu.flags & (1 << 8) != 0 { return None; }
        let mut at = self.ordinal(cpu.pc)?;
        executable_bytes(memory, self.head, &self.bytes)?;
        let size = self.runs.last()?.end;
        let mut state = State {
            value: cpu.registers[self.register.index as usize],
            flags: None, dec: None,
        };
        let mut left = budget;
        let mut next = None;
        // Before the first DEC, a wider source operand can still see the
        // counter's original high bits. DEC clears them only when it writes.
        let mut counter = self.latch.as_ref().map_or(0, |l|
            cpu.read(l.counter, if READS_CARRY { Width::Qword } else { l.width }));
        let mut wrote_counter = false;
        // Execute the actual first transfer, including any interior entry.
        // Only a taken, unchanged register target proves another lap.
        while left != 0 {
            if at < size {
                let count = left.min(size - at);
                self.payload::<READS_CARRY>(&mut state, cpu, CounterAtLap::first(counter), at, at + count);
                left -= count;
                at += count;
            }
            let Some(latch) = &self.latch else { break };
            if left != 0 && at == size {
                state.dec = Some(counter);
                counter = counter.wrapping_sub(1) & latch.width.mask();
                wrote_counter = true;
                at += 1;
                left -= 1;
            }
            if left == 0 { break; }
            if at == size + 1 {
                let zero = if state.dec.is_some() { counter == 0 } else { cpu.condition(4) };
                left -= 1;
                if zero {
                    next = Some(latch.exit);
                    break;
                }
                at += 1;
            }
            let terminal_discount = match latch.backedge {
                Backedge::Direct => 0,
                Backedge::Register(target) => {
                    // An unclosed edge remains exactly at JMP for target resolution.
                    if left == 0 || cpu.read(target, Width::Qword) != self.head { break; }
                    left -= 1;
                    1
                }
            };
            hot.leave();
            at = 0;

            // DEC and its branch retire in all laps. A separate indirect
            // jump is taken in nonterminal laps only. A zero counter wraps
            // too late to terminate in a u32-sized grant.
            let cost = u64::from(size) + 2 + terminal_discount;
            // A taken branch follows a locally performed DEC, or resumes
            // its already-published result at an interior instruction.
            let remaining = if READS_CARRY { counter & latch.width.mask() } else { counter };
            let terminal = remaining != 0 && remaining <= (u64::from(left) + terminal_discount) / cost;
            let laps = if terminal { remaining } else { u64::from(left) / cost };
            if laps != 0 {
                let first = CounterAtLap::first(counter);
                let prefix = laps - 1;
                if READS_CARRY && latch.fold_carry {
                    // The skipped payload work is bounded by this grant.
                    self.advance_carry(&mut state, cpu, &self.runs[0], first,
                        (prefix * u64::from(size)) as u32);
                    self.payload::<READS_CARRY>(&mut state, cpu, first, 0, size);
                } else if let Some(effect) = latch.payload {
                    // Materialize only the final payload before publishing
                    // its flags through DEC at the observable exit.
                    state.value = effect.repeat(state.value, prefix as u32, self.width.mask());
                    self.payload::<READS_CARRY>(&mut state, cpu, first, 0, size);
                } else {
                    for elapsed in 0..laps {
                        self.payload::<READS_CARRY>(&mut state, cpu, CounterAtLap { value: counter, elapsed }, 0, size);
                    }
                }
                state.dec = Some(remaining.wrapping_sub(prefix));
                counter = remaining.wrapping_sub(laps) & latch.width.mask();
                wrote_counter = true;
                left -= (laps * cost - u64::from(terminal) * terminal_discount) as u32;
                if terminal {
                    next = Some(latch.exit);
                    break;
                }
            }
        }
        if left == budget { return None; }
        cpu.registers[self.register.index as usize] = state.value;
        if let Some((op, a, b)) = state.flags {
            cpu.arithmetic(op, self.width, a, b);
        }
        if let Some(latch) = &self.latch && wrote_counter {
            cpu.write(latch.counter, latch.width, counter);
            if let Some(before) = state.dec {
                cpu.arithmetic(Alu::Dec, latch.width, before, 1);
            }
        }
        cpu.pc = next.unwrap_or_else(|| self.pc(at));
        Some(budget - left)
    }
}

// Flag-independent payloads can compose a single operation family across
// laps. CMP and TEST do not write the register, even in a dword body.
#[derive(Clone, Copy)]
enum LapEffect {
    Observe,
    Add(u64),
    Scale { shift: u32, fixed: u64 },
    Bits { keep: u64, flip: u64 },
}

impl LapEffect {
    fn compose(runs: &[Run], width: Width) -> Option<Self> {
        let bits = width.bits();
        let mask = width.mask();
        let mut affine = None::<(u32, u64)>;
        let mut bitwise = None::<(u64, u64)>;
        let mut at = 0;

        for run in runs {
            let count = run.end - at;
            at = run.end;
            match run.op {
                Alu::Adc | Alu::Sbb => return None,
                Alu::Compare | Alu::Test => {}
                Alu::Add | Alu::Sub => {
                    if bitwise.is_some() { return None; }
                    let (shift, offset) = affine.get_or_insert((0, 0));
                    let step = match (run.op, run.source) {
                        (Alu::Add, Operand::Register(_)) => count.min(bits),
                        (Alu::Sub, Operand::Register(_)) => bits,
                        _ => 0,
                    };
                    let origin = run.advance(0, count, mask);
                    *offset = offset.checked_shl(step).unwrap_or(0).wrapping_add(origin) & mask;
                    *shift = (*shift + step).min(bits);
                }
                Alu::And | Alu::Or | Alu::Xor => {
                    if affine.is_some() { return None; }
                    let (keep, flip) = bitwise.get_or_insert((mask, 0));
                    let next_flip = run.advance(0, count, mask);
                    let next_keep = run.advance(mask, count, mask) ^ next_flip;
                    *keep &= next_keep;
                    *flip = (*flip & next_keep) ^ next_flip;
                }
                _ => unreachable!(),
            }
        }

        if let Some((shift, offset)) = affine {
            if shift == 0 { return Some(Self::Add(offset)); }
            // For a = 2^shift, (1-a) is invertible in the guest word ring.
            // Multiply (1+a)(1+a²)... until the remaining power vanishes.
            let mut inverse = 1u64;
            let mut power = shift;
            while power < bits {
                inverse = inverse.wrapping_add(inverse << power);
                power *= 2;
            }
            let fixed = offset.wrapping_mul(inverse) & mask;
            return Some(Self::Scale { shift, fixed });
        }

        Some(match bitwise {
            Some((keep, flip)) => Self::Bits { keep, flip },
            None => Self::Observe,
        })
    }

    fn repeat(self, value: u64, laps: u32, mask: u64) -> u64 {
        if laps == 0 { return value; }
        match self {
            Self::Observe => value,
            Self::Add(delta) => value.wrapping_add(delta.wrapping_mul(u64::from(laps))) & mask,
            Self::Scale { shift, fixed } => {
                let shift = (u64::from(shift) * u64::from(laps)).min(u64::from(u64::BITS)) as u32;
                // F(x) = fixed + a(x-fixed); when a^laps vanishes only
                // the fixed point remains, including a reset (a = 0).
                let delta = value.wrapping_sub(fixed).checked_shl(shift).unwrap_or(0);
                fixed.wrapping_add(delta) & mask
            }
            Self::Bits { keep, flip } => {
                let flip = if laps & 1 == 0 { flip & !keep } else { flip };
                (value & keep) ^ flip
            }
        }
    }
}

// Counted laps need the countdown value only if an ADC/SBB reads it.
#[derive(Clone, Copy)]
struct CounterAtLap {
    value: u64,
    elapsed: u64,
}

impl CounterAtLap {
    fn first(value: u64) -> Self {
        Self { value, elapsed: 0 }
    }

    fn read(self, width: Width) -> u64 {
        if self.elapsed == 0 { self.value }
        else { self.value.wrapping_sub(self.elapsed) & width.mask() }
    }
}

struct State {
    value: u64,
    flags: Option<(Alu, u64, u64)>,
    dec: Option<u64>,
}

impl State {
    fn publish_flags(&mut self, cpu: &mut Cpu, width: Width) {
        if let Some((op, a, b)) = self.flags.take() {
            cpu.arithmetic(op, width, a, b);
        }
    }
}

impl Run {
    fn takes_carry(&self) -> bool {
        matches!(self.op, Alu::Adc | Alu::Sbb)
    }

    // Repeated immediate or self operations compose in the guest word
    // ring. CMP and TEST retain even the unused high half of a dword.
    fn advance(&self, value: u64, count: u32, mask: u64) -> u64 {
        if count == 0 { return value; }
        let v = match (self.op, self.source) {
            (Alu::Compare | Alu::Test, _) => return value,
            (Alu::Add, Operand::Immediate(n)) => value.wrapping_add(n.wrapping_mul(u64::from(count))),
            (Alu::Sub, Operand::Immediate(n)) => value.wrapping_sub(n.wrapping_mul(u64::from(count))),
            (Alu::Add, _) => value.checked_shl(count).unwrap_or(0),
            (Alu::Xor, Operand::Immediate(n)) => if count & 1 == 0 { value } else { value ^ n },
            (Alu::Sub | Alu::Xor, _) => 0,
            (Alu::And, Operand::Immediate(n)) => value & n,
            (Alu::Or, Operand::Immediate(n)) => value | n,
            (Alu::And | Alu::Or, _) => value,
            _ => unreachable!(),
        };
        v & mask
    }
}

#[cfg(test)]
#[path = "../../../test/unit/execution/entry/register_span.rs"]
mod tests;
