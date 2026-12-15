//! Straight-line register entry ending at a real syscall. A resident prefix
//! uses the same decode and register effects as the ordinary CPU, rather than
//! serializing the same records and compiling one Wasm body per operation.
use crate::{
    cpu::Cpu,
    learning::RuleRecord,
    memory::{EXECUTE, Memory},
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
    Move(Width, Register, Source),
    Rip(Width, Register, i32),
    Alu(Alu, Width, Register, Source),
}
impl Op {
    fn lower(ins: Instruction) -> Option<Self> {
        match ins {
            Instruction::Nop => Some(Self::Nop),
            Instruction::Mov(w, Operand::Register(r), src) =>
                Some(Self::Move(w, r, Source::from(src)?)),
            Instruction::Lea(w, r, Address { rip: true, base: None, index: None, narrow: false, displacement, .. }) =>
                Some(Self::Rip(w, r, displacement)),
            Instruction::Alu(op, w, Operand::Register(r), src) =>
                Some(Self::Alu(op, w, r, Source::from(src)?)),
            _ => None,
        }
    }
    #[cold]
    #[inline(never)]
    fn run_repeated(self, cpu: &mut Cpu, pc: u64, width: u64, count: u32) {
        match self {
            // These operations either do not affect the CPU or overwrite
            // their only output without reading the previous output.
            // A PC-relative address belongs to the last instruction in the
            // accepted grant, never to the saved record's original PC.
            Self::Nop | Self::Move(_, _, Source::Immediate(_)) | Self::Rip(..) =>
                self.run(cpu, pc + width * u64::from(count)),
            Self::Move(_, _, Source::Register(_)) | Self::Alu(..) => {
                // A genuine dependency, including flags, remains sequential.
                for i in 1..=count {
                    self.run(cpu, pc + width * u64::from(i));
                }
            }
        }
    }

    fn run(self, cpu: &mut Cpu, next: u64) {
        match self {
            Self::Nop => (),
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
    op: Op,
}

/// The first two instructions already match. Grow a completely verified
/// periodic prefix, then locate the first whole mismatching record. Neither
/// test reads beyond this page, including when it ends in a partial record.
#[cold]
#[inline(never)]
fn repeat_count(bytes: &[u8], width: usize) -> usize {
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
    syscall: u64,
    starts: u16,
    runs: Vec<Run>,
}
impl Prefix {
    #[inline(never)]
    pub(super) fn discover(memory: &Memory, entry: u64) -> Option<(Self, RuleRecord, Work)> {
        let (page, _) = memory.fetch_slice(entry).ok()??;
        let mut work = Work::default();
        let mut runs = Vec::new();
        let mut starts = 0u16;
        let mut at = 0;
        loop {
            let pc = entry.checked_add(at as u64)?;
            let record = decode_for_entry(memory, pc, &mut work).ok()?;
            let width = usize::from(record.rule.length);
            let mut end = at + width;
            let bytes = page.get(..end)?;
            if matches!(record.rule.instruction, Instruction::Syscall) {
                // Keep the original stack, syscall, and host writer. A guard
                // failure never retires an instruction in this fast prefix.
                if runs.is_empty() { return None; }
                memory.address_view().resolve(entry, end as u64, EXECUTE)?;
                return Some((Self { entry, bytes: bytes.to_vec(), syscall: pc, starts, runs }, record, work));
            }
            let op = Op::lower(record.rule.instruction)?;
            let mut count = 1;
            if page.get(end..).is_some_and(|rest| rest.starts_with(record.bytes.as_slice())) {
                count = repeat_count(&page[at..], width);
                work.fetched += ((count - 1) * width) as u64;
                work.rule_hits += (count - 1) as u64;
                end = at + count * width;
            }
            if end == page.len() { return None; }
            runs.push(Run { at: at as u16, width: width as u8, count: count as u16, op });
            starts += count as u16;
            at = end;
        }
    }

    pub(super) fn ends_at(&self, pc: u64) -> bool {
        self.syscall == pc
    }

    pub(super) fn starts(&self) -> u32 {
        // The final syscall is admitted but is executed by the resident CPU.
        u32::from(self.starts) + 1
    }

    #[inline(never)]
    pub(super) fn run(&self, cpu: &mut Cpu, memory: &Memory, budget: u32) -> Option<u32> {
        if budget == 0 || cpu.pc >= self.syscall || cpu.flags & (1 << 8) != 0 {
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
            let count = (u32::from(run.count) - first_skip).min(left);
            let width = u64::from(run.width);
            let next = pc + width * u64::from(count);
            if count == 1 {
                run.op.run(cpu, next);
            } else {
                run.op.run_repeated(cpu, pc, width, count);
            }
            pc = next;
            left -= count;
            if left == 0 { break; }
            first_skip = 0;
        }
        cpu.pc = pc;
        Some(budget - left)
    }
}


#[cfg(test)]
#[path = "../../../test/unit/entry/repeat.rs"]
mod tests;
