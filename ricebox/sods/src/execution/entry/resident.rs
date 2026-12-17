//! Certified straight-line register entry with a precise exit. A resident prefix
//! uses the same decode and register effects as the ordinary CPU, rather than
//! serializing the same records and compiling one Wasm body per operation.
use super::carry::{CarrySource, CarryWord};
use crate::{
    cpu::{CF, Cpu},
    learning::RuleRecord,
    memory::{EXECUTE, Memory},
    region::{Exit, ExitKind, Operation, Target},
    rule::{Work, decode_for_entry},
    x86::{Address, Alu, Instruction, Operand, Register, Width},
};

#[derive(Clone, Copy)]
enum Source {
    Register(Register),
    Immediate(u64),
}
impl Source {
    fn from(src: Operand) -> Option<Self> {
        match src {
            Operand::Register(r) => Some(Self::Register(r)),
            Operand::Immediate(v) => Some(Self::Immediate(v)),
            Operand::Memory(_) => None,
        }
    }
    fn read(self, cpu: &Cpu, width: Width) -> u64 {
        match self {
            Self::Register(r) => cpu.read(r, width),
            Self::Immediate(v) => v & width.mask(),
        }
    }
}

#[derive(Clone, Copy)]
enum Op {
    Nop,
    Carry(bool),
    Move(Width, Register, Source),
    Rip(Width, Register, i32),
    Alu(Alu, Width, Register, Source),
}
impl Op {
    fn lower(ins: Instruction) -> Option<Self> {
        match ins {
            Instruction::Nop => Some(Self::Nop),
            Instruction::Carry(on) => Some(Self::Carry(on)),
            Instruction::Mov(w, Operand::Register(r), src) =>
                Some(Self::Move(w, r, Source::from(src)?)),
            Instruction::Lea(w, r, Address { rip: true, base: None, index: None, narrow: false, displacement, .. }) =>
                Some(Self::Rip(w, r, displacement)),
            Instruction::Alu(op, w, Operand::Register(r), src) =>
                Some(Self::Alu(op, w, r, Source::from(src)?)),
            _ => None,
        }
    }
    /// Materialize the operands for the last real operation of a verified run.
    /// No intermediate register state or flags are visible within this grant.
    fn advance_alu(cpu: &mut Cpu, op: Alu, w: Width, dst: Register, src: Source, count: u32) {
        // CMP/TEST never write either operand. AND/OR are idempotent, and
        // their flags depend only on the final result.
        if matches!(op, Alu::Compare | Alu::Test | Alu::And | Alu::Or) {
            return;
        }

        let a = cpu.read(dst, w);
        // Both operands were decoded at the same width. Two different slices
        // of the same register can only be its disjoint high and low bytes.
        let same = matches!(src, Source::Register(r) if r == dst);
        let n = u64::from(count);
        let before = match (op, same) {
            (Alu::Add | Alu::Inc, true) => a.checked_shl(count).unwrap_or(0),
            (Alu::Sub | Alu::Dec | Alu::Xor, true) => 0,
            (Alu::Add | Alu::Inc, false) => a.wrapping_add(src.read(cpu, w).wrapping_mul(n)),
            (Alu::Sub | Alu::Dec, false) => a.wrapping_sub(src.read(cpu, w).wrapping_mul(n)),
            (Alu::Xor, false) => if count & 1 != 0 { a ^ src.read(cpu, w) } else { a },
            (Alu::Neg, _) => if count & 1 != 0 { a.wrapping_neg() } else { a },
            (Alu::Not, _) => if count & 1 != 0 { !a } else { a },
            (Alu::Adc | Alu::Sbb, _) => {
                let source = if same { CarrySource::Destination } else { CarrySource::Invariant(src.read(cpu, w)) };
                let word = CarryWord::read(a, cpu.flags).advance(op, w, source, count);
                cpu.flags = word.flags(cpu.flags);
                word.value
            }
            (Alu::Compare | Alu::Test | Alu::And | Alu::Or, _) => unreachable!(),
        };
        cpu.write(dst, w, before);
    }

    #[cold]
    #[inline(never)]
    fn run_repeated(self, cpu: &mut Cpu, next: u64, count: u32) {
        debug_assert!(count > 1);
        if let Self::Alu(op, w, dst, src) = self {
            Self::advance_alu(cpu, op, w, dst, src, count - 1);
        }
        // MOV's source is invariant: either the same slice, a different
        // register, or the other byte of the same register. The last write
        // also performs the required dword zero extension. A RIP-relative
        // address uses the last instruction's real next PC.
        self.run(cpu, next);
    }

    fn run(self, cpu: &mut Cpu, next: u64) {
        match self {
            Self::Nop => (),
            Self::Carry(on) => cpu.flags = (cpu.flags & !CF) | u64::from(on),
            Self::Move(w, r, src) => cpu.write(r, w, src.read(cpu, w)),
            Self::Rip(w, r, disp) => cpu.write(r, w, next.wrapping_add_signed(i64::from(disp))),
            Self::Alu(op, w, r, src) => {
                let result = cpu.arithmetic(op, w, cpu.read(r, w), src.read(cpu, w));
                if !matches!(op, Alu::Compare | Alu::Test) {
                    cpu.write(r, w, result);
                }
            }
        }
    }
}

/// An exact-byte repetition inside a single certified code page. Offsets are
/// relative to the first instruction, and only actual PC starts are entries.
struct Run {
    at: u16,
    width: u8,
    count: u16,
    op: Option<Op>,
}

/// The first two instructions already match. Grow a completely verified
/// periodic prefix, then locate the first whole mismatching record. Neither
/// test reads beyond this page, including when it ends in a partial record.
#[cold]
#[inline(never)]
pub(super) fn repeat_count(bytes: &[u8], width: usize) -> usize {
    let records = bytes.len() / width;
    let mut matched = 2;
    while matched < records {
        let step = matched.min(records - matched);
        let from = matched * width;
        if bytes[..step * width] == bytes[from..from + step * width] {
            matched += step;
        } else {
            let mut lo = 0;
            let mut hi = step;
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                // Do not compare an already accepted prefix again.
                if bytes[lo * width..mid * width]
                    == bytes[from + lo * width..from + mid * width]
                {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            return matched + lo;
        }
    }
    matched
}

pub(super) struct Prefix {
    entry: u64,
    bytes: Vec<u8>,
    end: u64,
    terminal_width: u8,
    precise: bool,
    starts: u16,
    runs: Vec<Run>,
}
impl Prefix {
    #[inline(never)]
    pub(super) fn discover(
        memory: &Memory, entry: u64, allow_open: bool,
    ) -> Option<(Self, Option<RuleRecord>, Work)> {
        let (page, _) = memory.fetch_slice(entry).ok()??;
        let mut work = Work::default();
        let mut runs = Vec::new();
        let mut starts = 0u16;
        let mut precise = false;
        let mut at = 0;
        let (end, checked, syscall, proved_open) = loop {
            let pc = entry.checked_add(at as u64)?;
            if at == page.len() {
                break (pc, at, None, false);
            }
            let Ok(record) = decode_for_entry(memory, pc, &mut work) else {
                break (pc, at, None, false);
            };
            let width = usize::from(record.rule.length);
            let mut next = at + width;
            if next > page.len() {
                break (pc, at, None, false);
            }
            if matches!(record.rule.instruction, Instruction::Syscall) {
                break (pc, next, Some(record), false);
            }
            let op = Op::lower(record.rule.instruction);
            if op.is_none() {
                if !allow_open || runs.is_empty() {
                    break (pc, at, None, false);
                }
                // Leave real memory and stack effects to the precise
                // executor, without discarding later register spans in
                // this same straight-line corridor.
                if opens_word_copy(memory, pc, record, &mut work) {
                    break (pc, at, None, true);
                }
                if record.rule.flags & crate::x86::RULE_SEQ == 0 || !record.shareable() {
                    break (pc, at, None, !super::lowers(record.rule.instruction));
                }
                precise = true;
            }
            let mut count = 1;
            if op.is_some() && page[next..].starts_with(record.bytes.as_slice()) {
                count = repeat_count(&page[at..], width);
                work.fetched += ((count - 1) * width) as u64;
                work.rule_hits += (count - 1) as u64;
                next = at + count * width;
            }
            runs.push(Run { at: at as u16, width: width as u8, count: count as u16, op });
            starts += count as u16;
            at = next;
        };
        // The current owner may need precise CPU dispatch at the uncovered
        // boundary. That does not revoke the already valid register prefix.
        // Only a certified syscall exit may seed the after-host continuation.
        if runs.is_empty() || syscall.is_none() && !proved_open { return None; }
        let bytes = page.get(..checked)?;
        memory.address_view().resolve(entry, checked as u64, EXECUTE)?;
        Some((Self {
            entry, bytes: bytes.to_vec(), end,
            terminal_width: syscall.as_ref().map_or(0, |r| r.rule.length),
            precise, starts, runs,
        }, syscall, work))
    }

    pub(super) fn ends_at(&self, pc: u64) -> bool {
        self.terminal_width != 0 && self.end == pc
    }

    pub(super) fn is_open(&self) -> bool {
        self.terminal_width == 0
    }

    pub(super) fn contains_boundary(&self, pc: u64) -> bool {
        self.entry <= pc && pc <= self.end
    }

    pub(super) fn pure_host_prefix(&self) -> bool {
        !self.is_open() && !self.precise
    }

    /// Reconfirm the exact terminal bytes in the currently executable
    /// page. This proof has no raw pointer, never covers a different owner,
    /// and does not authorize any memory operation by the syscall itself.
    pub(super) fn host_next(&self, memory: &Memory, pc: u64) -> Option<u64> {
        if !self.ends_at(pc) { return None; }
        let width = usize::from(self.terminal_width);
        let at = usize::try_from(pc.checked_sub(self.entry)?).ok()?;
        let (current, _) = memory.fetch_slice(pc).ok()??;
        if current.get(..width)? != self.bytes.get(at..at + width)? { return None; }
        pc.checked_add(u64::from(self.terminal_width))
    }

    pub(super) fn starts(&self) -> u32 {
        u32::from(self.starts) + u32::from(self.terminal_width != 0)
    }

    #[cfg(any(target_arch = "wasm32", test))]
    pub(super) fn budget_before(
        &self, pc: u64, budget: u32, mut starts: impl FnMut(u64, u64, u64) -> Option<u64>,
    ) -> u32 {
        if budget == 0 { return 0; }
        let mut funded = 0;
        for run in &self.runs {
            if run.op.is_none() { break; }
            let start = self.entry + u64::from(run.at);
            let step = u64::from(run.width);
            let last = start + step * u64::from(run.count - 1);
            if pc > last { continue; }
            let first = pc.max(start);
            if (first - start) % step != 0 { return 0; }
            let n = ((last - first) / step + 1).min(u64::from(budget - funded)) as u32;
            let last = first + u64::from(n - 1) * step;
            if let Some(cut) = starts(first, last, step) {
                return funded + ((cut - first) / step) as u32;
            }
            funded += n;
            if funded == budget { break; }
        }
        funded
    }

    #[inline(never)]
    pub(super) fn run(&self, cpu: &mut Cpu, memory: &Memory, budget: u32) -> Option<u32> {
        if budget == 0 || cpu.pc >= self.end || cpu.flags & (1 << 8) != 0 {
            return None;
        }
        let at = u16::try_from(cpu.pc.checked_sub(self.entry)?).ok()?;
        let index = self.runs.partition_point(|r| r.at <= at).checked_sub(1)?;
        let first = &self.runs[index];
        let offset = at - first.at;
        if offset % u16::from(first.width) != 0 {
            return None;
        }
        let mut first_skip = u32::from(offset / u16::from(first.width));
        if first_skip >= u32::from(first.count) {
            return None;
        }
        let (page, _) = memory.fetch_slice(self.entry).ok()??;
        if page.get(..self.bytes.len())? != self.bytes {
            return None;
        }
        let mut pc = cpu.pc;
        let mut left = budget;
        for run in &self.runs[index..] {
            let Some(op) = run.op else { break; };
            let count = (u32::from(run.count) - first_skip).min(left);
            let width = u64::from(run.width);
            let next = pc + width * u64::from(count);
            if count == 1 {
                op.run(cpu, next);
            } else {
                op.run_repeated(cpu, next, count);
            }
            pc = next;
            left -= count;
            if left == 0 { break; }
            first_skip = 0;
        }
        if budget == left { return None; }
        cpu.pc = pc;
        Some(budget - left)
    }
}


/// Topology is not inferred from the first memory operation. Only the
/// existing exact counted-copy recognizer may hand off a reachable loop
/// here; a different live branch retains the usual checked linked seed.
fn opens_word_copy(memory: &Memory, pc: u64, record: RuleRecord, work: &mut Work) -> bool {
    use crate::tier::word_copy::WordCopy;
    if !matches!(record.rule.instruction,
        Instruction::Mov(Width::Qword, Operand::Register(_), Operand::Memory(_)))
    {
        return false;
    }
    let mut ops = Vec::with_capacity(6);
    let mut pc = pc;
    let mut rule = record.rule;
    for i in 0..6 {
        let Some(next) = pc.checked_add(u64::from(rule.length)) else { return false; };
        let finish = i == 5;
        let taken = Target::Inside(if finish { 0 } else { i + 1 });
        let fallthrough = if finish {
            Target::Outside(Exit { pc: next, kind: ExitKind::Cold })
        } else {
            taken
        };
        ops.push(Operation { pc, rule, taken, fallthrough });
        if !finish {
            let Ok(next_rule) = decode_for_entry(memory, next, work) else { return false; };
            rule = next_rule.rule;
            pc = next;
        }
    }
    WordCopy::recognize(&ops).is_some()
}

#[cfg(test)]
#[path = "../../../test/unit/execution/entry/repeat.rs"]
mod tests;
