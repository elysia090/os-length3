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

pub(super) struct Prefix {
    entry: u64,
    bytes: Vec<u8>,
    syscall: u64,
    ops: Vec<(u64, Op)>,
}
impl Prefix {
    #[inline(never)]
    pub(super) fn discover(memory: &Memory, entry: u64) -> Option<(Self, RuleRecord, Work)> {
        let (page, _) = memory.fetch_slice(entry).ok()??;
        let mut work = Work::default();
        let mut ops = Vec::new();
        let mut pc = entry;
        let mut at = 0;
        let mut previous: Option<(RuleRecord, Op)> = None;
        loop {
            // Complete decode bytes are independent of guest PC. Match the
            // entire record inside this very page, never just its first byte
            // or a hash. The operation still resolves RIP from the new PC.
            let (record, lower) = if let Some((record, op)) = previous
                && page.get(at..).is_some_and(|rest| rest.starts_with(record.bytes.as_slice()))
            {
                work.fetched += u64::from(record.rule.length);
                work.rule_hits += 1;
                (record, Some(op))
            } else {
                (decode_for_entry(memory, pc, &mut work).ok()?, None)
            };
            let next = pc.checked_add(u64::from(record.rule.length))?;
            let end = at + usize::from(record.rule.length);
            let bytes = page.get(..end)?;
            if matches!(record.rule.instruction, Instruction::Syscall) {
                // Keep the original stack, syscall, and host writer. A guard
                // failure never retires an instruction in this fast prefix.
                if ops.is_empty() { return None; }
                memory.address_view().resolve(entry, end as u64, EXECUTE)?;
                return Some((Self { entry, bytes: bytes.to_vec(), syscall: pc, ops }, record, work));
            }
            let op = lower.or_else(|| Op::lower(record.rule.instruction))?;
            ops.push((pc, op));
            if end == page.len() { return None; }
            previous = Some((record, op));
            at = end;
            pc = next;
        }
    }

    pub(super) fn ends_at(&self, pc: u64) -> bool {
        self.syscall == pc
    }

    pub(super) fn starts(&self) -> u32 {
        // The final syscall is admitted but is executed by the resident CPU.
        self.ops.len() as u32 + 1
    }

    #[inline(never)]
    pub(super) fn run(&self, cpu: &mut Cpu, memory: &Memory, budget: u32) -> Option<u32> {
        let position = self.ops.binary_search_by_key(&cpu.pc, |&(pc, _)| pc).ok()?;
        if cpu.flags & (1 << 8) != 0 {
            return None;
        }
        let (page, _) = memory.fetch_slice(self.entry).ok()??;
        if page.get(..self.bytes.len())? != self.bytes {
            return None;
        }
        let count = (self.ops.len() - position).min(budget as usize);
        let mut next = cpu.pc;
        for i in position..position + count {
            next = self.ops.get(i + 1).map_or(self.syscall, |&(pc, _)| pc);
            self.ops[i].1.run(cpu, next);
        }
        cpu.pc = next;
        Some(count as u32)
    }
}
