//! An owner-local register computation with exact guest instruction cuts.
//! Never lower a covered PC into a second entry or compile an indirect
//! arrival as a separate prefix. A real taken edge can continue in place.
use super::*;
use crate::hot::HotLoops;

pub(super) struct RegisterSpans(Vec<Span>);

pub(super) struct Span {
    head: u64,
    register: Register,
    width: Width,
    bytes: Vec<u8>,
    // Byte offset at every possible grant boundary, including the end.
    offsets: Vec<u16>,
    runs: Vec<Run>,
    latch: Option<Latch>,
}

struct Run {
    end: u32,
    op: Alu,
    source: Operand,
}

struct Latch {
    counter: Register,
    width: Width,
    target: Register,
    exit: u64,
}

fn shape(instruction: Instruction) -> Option<(Alu, Width, Register, Operand)> {
    let Instruction::Alu(
        op @ (Alu::Add | Alu::Sub | Alu::Xor | Alu::Or | Alu::And | Alu::Compare | Alu::Test),
        width @ (Width::Dword | Width::Qword),
        Operand::Register(dst),
        src,
    ) = instruction else { return None };
    if dst.high || !matches!(src, Operand::Immediate(_)) && src != Operand::Register(dst) {
        return None;
    }
    Some((op, width, dst, src))
}

impl RegisterSpans {
    pub(super) fn take(graph: &BTreeMap<u64, RuleRecord>, ids: &mut BTreeMap<u64, u32>) -> Option<Self> {
        // Direct backedges already have a cyclic plan. Only a graph with
        // no known cycle needs to close an indirect edge at execution time.
        if graph.iter().any(|(&pc, &r)| {
            successors(pc, r).into_iter().flatten().any(|next| next <= pc)
        }) {
            return None;
        }
        let targets: BTreeSet<_> = graph.iter().filter_map(|(&pc, &record)| {
            match record.rule.instruction {
                Instruction::Jump(_) => successors(pc, record)[0],
                Instruction::Branch(_, _) => successors(pc, record)[1],
                _ => None,
            }
        }).collect();
        let mut spans = Vec::new();
        let mut iter = graph.iter().peekable();
        while let Some((&head, record)) = iter.next() {
            let Some((op, width, register, source)) = shape(record.rule.instruction) else { continue };
            if !ids.contains_key(&head) { continue; }
            let mut span = Span {
                head, register, width, bytes: Vec::new(), offsets: vec![0],
                runs: Vec::new(), latch: None,
            };
            span.push(record, op, source);
            while let Some(&(&pc, r)) = iter.peek()
                && Some(pc) == span.end()
                && !targets.contains(&pc) && ids.contains_key(&pc)
                && let Some((op, w, dst, source)) = shape(r.rule.instruction)
                && w == width && dst == register
            {
                span.push(r, op, source);
                iter.next();
            }
            // An overlapping instruction has its own authority. Do not
            // claim a byte interval with a second, interleaved start.
            if iter.peek().is_some_and(|&(&pc, _)| Some(pc) < span.end()) { continue; }
            if let Some((latch, tail)) = span.closing(graph, ids) {
                for r in tail { span.record(r); }
                span.latch = Some(latch);
            }
            // A solitary operation without a loop has nothing to combine.
            if span.offsets.len() > 2 && span.end().is_some() { spans.push(span); }
        }
        if spans.is_empty() { return None; }
        let mut next = 0;
        let mut remaining = spans.as_slice();
        ids.retain(|&pc, id| {
            while remaining.first().is_some_and(|s| s.end().unwrap() <= pc) {
                remaining = &remaining[1..];
            }
            if remaining.first().is_some_and(|s| s.head <= pc) { return false; }
            next += 1;
            *id = next;
            true
        });
        Some(Self(spans))
    }

    pub(super) fn at(&self, pc: u64) -> Option<&Span> {
        let index = self.0.partition_point(|s| s.head <= pc).checked_sub(1)?;
        let span = &self.0[index];
        (pc < span.end()?).then_some(span)
    }
}

impl Span {
    fn end(&self) -> Option<u64> {
        self.head.checked_add(self.bytes.len() as u64)
    }

    fn record(&mut self, record: &RuleRecord) {
        const _: () = assert!(LIMIT * 15 <= u16::MAX as usize);
        self.bytes.extend_from_slice(record.bytes.as_slice());
        self.offsets.push(self.bytes.len() as u16);
    }

    fn push(&mut self, record: &RuleRecord, op: Alu, source: Operand) {
        let end = self.offsets.len() as u32;
        self.record(record);
        if let Some(last) = self.runs.last_mut() && last.op == op && last.source == source {
            last.end = end;
        } else {
            self.runs.push(Run {end, op, source});
        }
    }

    fn closing<'a>(&self, graph: &'a BTreeMap<u64, RuleRecord>, ids: &BTreeMap<u64, u32>)
        -> Option<(Latch, [&'a RuleRecord; 3])>
    {
        let start = self.end()?;
        let mut tail = graph.range(start..);
        let (&pc, dec) = tail.next()?;
        let (&branch, jz) = tail.next()?;
        let (&jump, indirect) = tail.next()?;
        let Instruction::Alu(Alu::Dec, width @ (Width::Qword | Width::Dword),
            Operand::Register(counter), Operand::Immediate(1)) = dec.rule.instruction else { return None };
        let Instruction::Indirect(false, Operand::Register(target)) = indirect.rule.instruction else { return None };
        if start != pc || pc.checked_add(u64::from(dec.rule.length))? != branch
            || !matches!(jz.rule.instruction, Instruction::Branch(4, _))
            || !ids.contains_key(&pc) || !ids.contains_key(&branch)
            || counter.high || target.high || counter.index == target.index
            || self.register.index == counter.index || self.register.index == target.index
        {
            return None;
        }
        let [Some(next), Some(exit)] = successors(branch, *jz) else { return None };
        let after = jump.checked_add(u64::from(indirect.rule.length))?;
        if jump != next || tail.next().is_some_and(|(&pc, _)| pc < after) { return None; }
        Some((Latch {counter, width, target, exit}, [dec, jz, indirect]))
    }

    // Only the last producer can affect the flags at the exit. A cut at
    // any earlier operation uses the same calculation on that prefix.
    fn payload(&self, state: &mut State, mut at: u32, end: u32) {
        let first = if at == 0 { 0 } else { self.runs.partition_point(|run| run.end <= at) };
        for run in &self.runs[first..] {
            let next = run.end.min(end);
            let count = next - at;
            let mask = self.width.mask();
            if next == end {
                let before = run.advance(state.value, count - 1, mask);
                let src = if let Operand::Immediate(v) = run.source { v } else { before };
                state.flags = Some((run.op, before, src));
                state.dec = None;
            }
            state.value = run.advance(state.value, count, mask);
            if next == end { break; }
            at = next;
        }
    }

    #[inline(never)]
    pub(super) fn run(&self, cpu: &mut Cpu, memory: &Memory, budget: u32, hot: &mut HotLoops) -> Option<u32> {
        if budget == 0 || cpu.flags & (1 << 8) != 0 { return None; }
        let offset = u16::try_from(cpu.pc.checked_sub(self.head)?).ok()?;
        let mut at = self.offsets.binary_search(&offset).ok()? as u32;
        executable_bytes(memory, self.head, &self.bytes)?;
        let size = self.runs.last()?.end;
        let mut state = State {
            value: cpu.registers[self.register.index as usize],
            flags: None, dec: None,
        };
        let mut left = budget;
        let mut next = None;
        let mut counter = self.latch.as_ref().map_or(0, |l| cpu.read(l.counter, l.width));
        let mut wrote_counter = false;
        // Execute the actual first transfer, including any interior entry.
        // Only a taken, unchanged register target proves another lap.
        while left != 0 {
            if at < size {
                let count = left.min(size - at);
                self.payload(&mut state, at, at + count);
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
            if left != 0 && at == size + 1 {
                let taken = if state.dec.is_some() { counter == 0 } else { cpu.condition(4) };
                left -= 1;
                if taken {
                    next = Some(latch.exit);
                    break;
                }
                at += 1;
            }
            // An unclosed edge remains exactly at JMP for target resolution.
            if left == 0 || cpu.read(latch.target, Width::Qword) != self.head { break; }
            hot.leave();
            left -= 1;
            at = 0;

            // All remaining complete laps are register-only. DEC and JZ
            // retire on every lap, JMP only on nonterminal laps. A zero
            // counter wraps too late to terminate in a u32-sized grant.
            let cost = u64::from(size) + 3;
            let terminal = counter != 0 && counter <= (u64::from(left) + 1) / cost;
            let laps = if terminal { counter } else { u64::from(left) / cost };
            if laps != 0 {
                for _ in 0..laps { self.payload(&mut state, 0, size); }
                state.dec = Some(counter.wrapping_sub(laps - 1));
                counter = counter.wrapping_sub(laps) & latch.width.mask();
                wrote_counter = true;
                left -= (laps * cost - u64::from(terminal)) as u32;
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
        cpu.pc = next.unwrap_or_else(|| self.head + u64::from(self.offsets[at as usize]));
        Some(budget - left)
    }
}

struct State {
    value: u64,
    flags: Option<(Alu, u64, u64)>,
    dec: Option<u64>,
}

impl Run {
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
#[path = "../../../test/unit/entry/register-span.rs"]
mod tests;
