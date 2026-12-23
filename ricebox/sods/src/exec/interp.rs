//! One x86 instruction or REP element, with architectural commit boundaries.
use crate::{
    mem::index::SpanIndex,
    arch::x86::{Cpu, packed},
    mem::Memory,
    arch::x86::effect::{RegisterEffect, RegisterValue, writes_destination},
    exec::{Engine, Environment, Io, Stop},
    arch::x86::decode::{Address, Alu, BitOp, Instruction, Mmx, Operand, Register, StringOp, Width},
};
impl crate::mem::Memory {
    /// XCHG, XADD and CMPXCHG all perform one checked read and one write.
    /// Even a failed comparison writes the original memory value. The caller
    /// publishes the old operand and flags only after the store commits.
    pub(crate) fn exchange_word(
        &mut self, op: Instruction, w: Width, at: u64, from: u64, expected: u64,
        flags: u64, index: &mut crate::mem::index::SpanIndex,
    ) -> Result<(u64, u64), crate::mem::Fault> {
        use crate::arch::x86::Cpu;
        let bytes = (w.bits() / 8) as usize;
        let old = self.read_for_update(at, bytes)?;
        let (value, flags) = match op {
            Instruction::Exchange(..) => (from, flags),
            Instruction::ExchangeAdd(..) => Cpu::arithmetic_result(flags, Alu::Add, w, old, from),
            Instruction::CompareExchange(..) => {
                let (_, flags) = Cpu::arithmetic_result(flags, Alu::Compare, w, expected, old);
                (if expected == old { from } else { old }, flags)
            }
            _ => unreachable!(),
        };
        self.write(at, bytes, value, index)?;
        Ok((old, flags))
    }

    // A single access checks its own permission. For a pair, an external
    // owner must admit both operands in order before the first read can
    // materialize anything. Keep this at the actual point of use.
    fn check_pair(&self, first: u64, second: u64, bytes: usize, access: u8) -> Result<(), crate::mem::Fault> {
        if self.is_external() {
            self.check(first, bytes, crate::mem::READ)?;
            self.check(second, bytes, access)?;
        }
        Ok(())
    }

    // Both engines commit RSP and PC together, only after the stack
    // access succeeds. The caller owns the register representation.
    pub(crate) fn stack_control(
        &mut self, op: Instruction, next: u64, sp: u64, input: u64,
        width: Width, index: &mut crate::mem::index::SpanIndex,
    ) -> Result<(u64, u64), crate::mem::Fault> {
        let bytes = u64::from(width.bits() / 8);
        let pushed = sp.wrapping_sub(bytes) & width.mask();
        let target = match op {
            Instruction::Return(extra) => {
                let target = self.read(sp, bytes as usize)?;
                return Ok((sp.wrapping_add(bytes + u64::from(extra)) & width.mask(), target));
            }
            Instruction::Call(d) => next.wrapping_add(d as u64),
            Instruction::Indirect(call, operand) => {
                // The effective address uses the original RSP, even for CALL [RSP].
                let target = if matches!(operand, Operand::Memory(_)) {
                    if call {
                        self.check_pair(input, pushed, bytes as usize, crate::mem::WRITE)?;
                    }
                    self.read(input, bytes as usize)?
                } else { input };
                if !call { return Ok((sp, target)); }
                target
            }
            _ => unreachable!(),
        };
        self.write(pushed, bytes as usize, next, index)?;
        Ok((pushed, target))
    }
}
impl Engine {
    #[inline(always)]
    pub(crate) fn address(&self, a: Address, next: u64) -> u64 {
        self.cpu.address_with_stack(a, next, None)
    }
}
impl crate::arch::x86::Cpu {
    fn segment_base(&self, segment: crate::arch::x86::decode::Segment) -> u64 {
        use crate::arch::x86::decode::Segment::*;
        match segment { Flat => 0, Fs => self.fs_base, Gs => self.gs_base }
    }

    // POP may use a tentative stack pointer. All other operands read
    // the committed register file, including when RSP is the base.
    #[inline(always)]
    pub(crate) fn address_with_stack(&self, a: Address, next: u64, stack: Option<u64>) -> u64 {
        let reg = |r: u8| match stack {
            Some(sp) if r == 4 => sp,
            _ => self.registers[r as usize],
        };
        let mut v = if a.rip {
            next
        } else {
            a.base.map(reg).unwrap_or(0)
        };
        v = v
            .wrapping_add(a.index.map(|r| reg(r) << a.scale).unwrap_or(0))
            .wrapping_add(a.displacement as i64 as u64);
        if a.narrow {
            v = v as u32 as u64;
        }
        v.wrapping_add(self.segment_base(a.segment))
    }
}
impl Operand {
    // Freeze only the effective address. Permissions and translations
    // still belong to each individual access, including the final store.
    #[inline(always)]
    fn resolve(self, cpu: &Cpu, next: u64) -> Operand<u64> {
        match self {
            Operand::Register(r) => Operand::Register(r),
            Operand::Immediate(v) => Operand::Immediate(v),
            Operand::Memory(a) => Operand::Memory(cpu.address_with_stack(a, next, None)),
        }
    }
}

impl Operand<u64> {
    #[inline(always)]
    fn load(self, cpu: &Cpu, memory: &Memory, w: Width, update: bool) -> Result<u64, Stop> {
        match self {
            Operand::Register(r) => Ok(cpu.read(r, w)),
            Operand::Immediate(v) => Ok(v & w.mask()),
            Operand::Memory(at) => {
                let bytes = (w.bits() / 8) as usize;
                if update { memory.read_for_update(at, bytes) } else { memory.read(at, bytes) }
                    .map_err(Stop::Fault)
            }
        }
    }

    #[inline(always)]
    fn store(self, cpu: &mut Cpu, memory: &mut Memory, index: &mut SpanIndex,
             w: Width, value: u64) -> Result<(), Stop> {
        match self {
            Operand::Register(r) => cpu.write(r, w, value),
            Operand::Memory(at) => memory.write(at, (w.bits() / 8) as usize, value, index)
                .map_err(Stop::Fault)?,
            Operand::Immediate(_) => return Err(Stop::Unsupported),
        }
        Ok(())
    }
}

impl Instruction {
    // Operands may fault. Publish arithmetic flags only after the write commits.
    // A data access cannot replace the graph, so the caller can keep its slice.
    #[inline(always)]
    pub(crate) fn transfer(&self, cpu: &mut Cpu, memory: &mut Memory,
                           index: &mut SpanIndex, next: u64) -> Result<(), Stop> {
        match *self {
            Self::Mov(w, dst, src) => {
                let value = src.resolve(cpu, next).load(cpu, memory, w, false)?;
                dst.resolve(cpu, next).store(cpu, memory, index, w, value)
            }
            Self::Alu(op, w, dst, src) => {
                let dst = dst.resolve(cpu, next);
                let writes = writes_destination(op);
                let a = dst.load(cpu, memory, w, writes)?;
                let b = src.resolve(cpu, next).load(cpu, memory, w, false)?;
                let (value, flags) = Cpu::arithmetic_result(cpu.flags, op, w, a, b);
                if writes {
                    dst.store(cpu, memory, index, w, value)?;
                }
                cpu.flags = flags;
                Ok(())
            }
            _ => unreachable!(),
        }
    }
}

impl Engine {
    #[inline(always)]
    pub(crate) fn read(&self, o: Operand, w: Width, next: u64) -> Result<u64, Stop> {
        o.resolve(&self.cpu, next).load(&self.cpu, &self.memory, w, false)
    }

    #[inline(always)]
    pub(crate) fn write(&mut self, o: Operand, w: Width, next: u64, v: u64) -> Result<(), Stop> {
        o.resolve(&self.cpu, next).store(&mut self.cpu, &mut self.memory, &mut self.index, w, v)
    }

    /// A REP grant counts elements, including the one that ends a scan.
    /// Clip the index separately from the linear page (FS/GS, address size).
    pub(crate) fn try_repeated(&mut self, instruction: Instruction, budget: u32, next: u64) -> Result<u32, u32> {
        if !self.can_group() { return Err(1); }
        let extend = self.can_continue();
        Repetition {
            cpu: &mut self.cpu, memory: &mut self.memory, index: &mut self.index,
            static_process: self.static_process, repeat_flags: &mut self.repeat_flags,
        }.run(instruction, budget, next, extend)
    }
}

/// Both callers supply the live registers and the same memory owner.
/// A page cut advances indices, but only the final element advances PC.
pub(crate) struct Repetition<'a> {
    pub cpu: &'a mut Cpu,
    pub memory: &'a mut Memory,
    pub index: &'a mut SpanIndex,
    pub static_process: bool,
    pub repeat_flags: &'a mut Option<(u64, u64)>,
}

impl Repetition<'_> {
    pub(crate) fn run(&mut self, instruction: Instruction, budget: u32, next: u64, extend: bool) -> Result<u32, u32> {
        use crate::jit::region::Stamp;
        // One architectural operation can span many page-sized owner
        // grants. Its time and retirement are settled once by the caller.
        let pc = self.cpu.pc;
        let stamp = Stamp::current(self.memory, self.index);
        let mut paid = 0;
        loop {
            match self.repeat_chunk(instruction, budget - paid, next) {
                Ok(n) => paid += n,
                Err(n) if paid == 0 => return Err(n),
                Err(_) => break,
            }
            if self.cpu.pc != pc || paid == budget || !extend
                || stamp != Stamp::current(self.memory, self.index)
            { break; }
        }
        Ok(paid)
    }

    fn repeat_chunk(&mut self, instruction: Instruction, budget: u32, next: u64) -> Result<u32, u32> {
        use crate::mem::Transfer;
        let Instruction::String { op, width, repeat, narrow, segment } = instruction else { return Err(1) };
        if budget == 0 || repeat == 0 {
            return Err(1);
        }
        let reg = |index| Register { index, high: false };
        let aw = if narrow { Width::Dword } else { Width::Qword };
        let count = self.cpu.read(reg(1), aw);
        if count == 0 {
            self.cpu.pc = next;
            *self.repeat_flags = None;
            return Ok(1);
        }
        let bytes = (width.bits() / 8) as usize;
        let backward = self.cpu.flags & (1 << 10) != 0;
        let mut limit = count.min(u64::from(budget));
        let mut start = |index| {
            let off = self.cpu.read(reg(index), aw);
            let room = if backward { off } else { aw.mask() - off };
            limit = limit.min((room / bytes as u64).saturating_add(1));
            off
        };
        let source = match op {
            StringOp::Load | StringOp::Move | StringOp::Compare => Some(start(6).wrapping_add(self.cpu.segment_base(segment))),
            StringOp::Scan => Some(start(7)),
            _ => None,
        };
        let destination = matches!(op, StringOp::Store | StringOp::Move | StringOp::Compare).then(|| start(7));
        let request = Transfer::new(source, destination, bytes, backward, limit as u32);
        let accumulator = self.cpu.read(reg(0), width);
        let request = match op {
            StringOp::Store => request.fill(accumulator),
            StringOp::Scan | StringOp::Compare => request.until(accumulator, repeat != 0xf3),
            _ => request,
        };
        let done = self.memory.transfer(request, self.static_process, self.index)?;
        if matches!(op, StringOp::Scan | StringOp::Compare) {
            if self.repeat_flags.is_none_or(|(pc,_)| pc != self.cpu.pc) {
                *self.repeat_flags = Some((self.cpu.pc, self.cpu.flags));
            }
            let (a, b) = if op == StringOp::Scan {
                (accumulator, done.last)
            } else {
                (done.last, done.extra[0])
            };
            self.cpu.arithmetic(Alu::Compare, width, a, b);
        } else if op == StringOp::Load {
            self.cpu.write(reg(0), width, done.last);
        }
        if !self.cpu.advance_string(op, aw, repeat, bytes, u64::from(done.count)) {
            self.cpu.pc = next;
            *self.repeat_flags = None;
        }
        Ok(done.count)
    }
}

impl Cpu {
    fn advance_string(&mut self, op: StringOp, aw: Width, repeat: u8, bytes: usize, elements: u64) -> bool {
        let reg = |index| Register { index, high: false };
        let distance = elements * bytes as u64;
        let delta = if self.flags & (1 << 10) != 0 { distance.wrapping_neg() } else { distance };
        if matches!(op, StringOp::Move | StringOp::Load | StringOp::Compare) {
            self.write(reg(6), aw, self.read(reg(6), aw).wrapping_add(delta));
        }
        if !matches!(op, StringOp::Load) {
            self.write(reg(7), aw, self.read(reg(7), aw).wrapping_add(delta));
        }
        if repeat == 0 {
            return false;
        }
        let remaining = self.read(reg(1), aw) - elements;
        self.write(reg(1), aw, remaining);
        let equal = self.flags & crate::arch::x86::ZF != 0;
        remaining != 0 && (!matches!(op, StringOp::Compare | StringOp::Scan) || (repeat == 0xf3) == equal)
    }
}

impl Engine {
    /// Complete at most one string element, so Stop never waits for an
    /// unbounded REP count. Faulting elements commit neither count nor pointers.
    fn string_step(
        &mut self,
        op: StringOp,
        width: Width,
        repeat: u8,
        narrow: bool,
        segment: crate::arch::x86::decode::Segment,
    ) -> Result<bool, Stop> {
        let aw = if narrow { Width::Dword } else { Width::Qword };
        let reg = |index| Register { index, high: false };
        let count = self.cpu.read(reg(1), aw);
        if repeat != 0 && count == 0 {
            return Ok(false);
        }
        let bytes = (width.bits() / 8) as usize;
        let si = self.cpu.read(reg(6), aw);
        let di = self.cpu.read(reg(7), aw);
        let source = si.wrapping_add(self.cpu.segment_base(segment));
        match op {
            StringOp::Move => self.memory.check_pair(source, di, bytes, crate::mem::WRITE).map_err(Stop::Fault)?,
            StringOp::Compare => self.memory.check_pair(source, di, bytes, crate::mem::READ).map_err(Stop::Fault)?,
            _ => {}
        }
        let a = match op {
            StringOp::Move | StringOp::Load | StringOp::Compare => {
                self.memory.read(source, bytes).map_err(Stop::Fault)?
            }
            _ => self.cpu.read(reg(0), width),
        };
        match op {
            StringOp::Move | StringOp::Store => self
                .memory
                .write(di, bytes, a, &mut self.index)
                .map_err(Stop::Fault)?,
            StringOp::Load => self.cpu.write(reg(0), width, a),
            StringOp::Compare | StringOp::Scan => {
                let b = self.memory.read(di, bytes).map_err(Stop::Fault)?;
                self.cpu.arithmetic(Alu::Compare, width, a, b);
            }
        }
        Ok(self.cpu.advance_string(op, aw, repeat, bytes, 1))
    }

    #[inline(never)]
    pub(crate) fn step_boundary(&mut self, op: Instruction, next: u64, io: &mut impl Io) -> Result<Option<Stop>, Stop> {
        let mut destination = next;
        match op {
            Instruction::System(op) => return self.step_system(op, next),
            Instruction::Syscall => return self.step_syscall(next, io),
            Instruction::String {
                op,
                width,
                repeat,
                narrow,
                segment,
            } => {
                let compare_repeat =
                    repeat != 0 && matches!(op, StringOp::Compare | StringOp::Scan);
                if compare_repeat && self.repeat_flags.is_none_or(|(pc, _)| pc != self.cpu.pc) {
                    self.repeat_flags = Some((self.cpu.pc, self.cpu.flags));
                }
                match self.string_step(op, width, repeat, narrow, segment) {
                    Ok(true) => destination = self.cpu.pc,
                    Ok(false) => self.repeat_flags = None,
                    Err(stop) => {
                        if compare_repeat {
                            if let Some((_, flags)) = self.repeat_flags.take() {
                                self.cpu.flags = flags;
                            }
                        }
                        return Err(stop);
                    }
                }
            }
            _ => unreachable!(),
        }
        self.cpu.pc = destination;
        Ok(None)
    }

    #[inline(never)]
    pub(crate) fn step_syscall(&mut self, next: u64, io: &mut impl Io) -> Result<Option<Stop>, Stop> {
        self.hot.leave();
        match self.environment {
            crate::exec::Environment::Local => {}
            crate::exec::Environment::Delegated => return self.step_external_syscall(next),
            crate::exec::Environment::Guest(_) => return self.syscall_entry(next),
        }
        match self
            .process
            .syscall(&mut self.cpu, &mut self.memory, &mut self.index, io)
        {
            crate::system::linux::syscalls::SyscallOutcome::Value(v) => self.cpu.registers[0] = v as u64,
            crate::system::linux::syscalls::SyscallOutcome::Exit(code) => {
                self.cpu.registers[1] = next;
                self.cpu.registers[11] = self.cpu.flags;
                self.cpu.pc = next;
                return Ok(Some(Stop::Exit(code)));
            }
            crate::system::linux::syscalls::SyscallOutcome::Unsupported => return Err(Stop::Unsupported),
            crate::system::linux::syscalls::SyscallOutcome::Capacity => return Err(Stop::Capacity),
        }
        self.cpu.registers[1] = next;
        self.cpu.registers[11] = self.cpu.flags;
        if io.take_checkpoint() {
            self.cpu.pc = next;
            return Ok(Some(Stop::Budget));
        }
        self.cpu.pc = next;
        Ok(None)
    }

    #[cold]
    #[inline(never)]
    fn step_external_syscall(&mut self, next: u64) -> Result<Option<Stop>, Stop> {
        let sequence = self.call_sequence.checked_add(1).ok_or(Stop::Capacity)?;
        self.cpu.registers[1] = next;
        self.cpu.registers[11] = self.cpu.flags;
        self.cpu.pc = next;
        self.call_sequence = sequence;
        self.call_pending = true;
        Ok(Some(Stop::Syscall))
    }

}

impl Instruction {
    /// Both encodings copy a full register. Alignment belongs to memory operands.
    pub(crate) fn vector_copy(self) -> Option<(u8, u8)> {
        use Operand::Register;
        let (dst, src) = match self {
            Self::VectorLoad(dst, Register(r), _) if !r.high => (dst, r.index),
            Self::VectorStore(Register(r), src, _) if !r.high => (r.index, src),
            _ => return None,
        };
        (dst < 16 && src < 16).then_some((dst, src))
    }

    pub(crate) fn vector_address(self) -> Option<Address> {
        use Operand::Memory;
        match self {
            Self::VectorHalf(_, _, _, Memory(a)) | Self::VectorLoad(_, Memory(a), _)
            | Self::VectorStore(Memory(a), _, _) | Self::VectorBinary(_, _, Memory(a)) => Some(a),
            _ => None,
        }
    }

    /// A vector access is one architectural operation even across pages.
    /// The caller resolves the effective address in its own register file.
    pub(crate) fn vector_memory(
        self, cpu: &mut Cpu, memory: &mut Memory, index: &mut SpanIndex, address: u64,
    ) -> Result<(), Stop> {
        use Instruction::*;
        match self {
            VectorLoad(_, _, true) | VectorStore(_, _, true) if address & 15 != 0 =>
                return Err(Stop::GeneralProtection),
            VectorLoad(r, ..) => cpu.vectors[r as usize] = memory.read_vector(address).map_err(Stop::Fault)?,
            VectorStore(_, r, _) =>
                memory.write_vector(address, &cpu.vectors[r as usize], index).map_err(Stop::Fault)?,
            VectorBinary(op, r, _) => {
                let src = memory.read_vector(address).map_err(Stop::Fault)?;
                let dst = &mut cpu.vectors[r as usize];
                *dst = packed::binary(op, *dst, src);
            }
            VectorHalf(store, high, r, _) => {
                let half = if high { 8 } else { 0 };
                let lane = &mut cpu.vectors[r as usize][half..half + 8];
                if store {
                    memory.write_bytes(address, lane, index).map_err(Stop::Fault)?;
                } else {
                    lane.copy_from_slice(&memory.read(address, 8).map_err(Stop::Fault)?.to_le_bytes());
                }
            }
            _ => return Err(Stop::Unsupported),
        }
        Ok(())
    }
}

/// Only ordinary instruction state is borrowed. No instruction in this
/// view can change the dispatch window, deliver interrupts or request I/O.
pub(crate) struct Core<'a> {
    pub cpu: &'a mut Cpu,
    pub memory: &'a mut Memory,
    pub index: &'a mut SpanIndex,
    pub hot: &'a mut crate::exec::profile::HotLoops,
    pub environment: &'a mut Environment,
    pub static_process: bool,
}

impl Core<'_> {
    #[inline(always)]
    fn address(&self, a: Address, next: u64) -> u64 {
        self.cpu.address_with_stack(a, next, None)
    }

    #[inline(always)]
    fn read(&self, o: Operand, w: Width, next: u64) -> Result<u64, Stop> {
        o.resolve(self.cpu, next).load(self.cpu, self.memory, w, false)
    }

    #[inline(always)]
    fn write(&mut self, o: Operand, w: Width, next: u64, v: u64) -> Result<(), Stop> {
        o.resolve(self.cpu, next).store(self.cpu, self.memory, self.index, w, v)
    }

    // A scalar register operand is the low XMM lane, not its numbered GPR.
    // For memory, read only eight bytes before any destination or flag commit.
    fn scalar_qword(&self, source: Operand, next: u64) -> Result<u64, Stop> {
        match source {
            Operand::Register(r) => Ok(u64::from_le_bytes(
                self.cpu.vectors[r.index as usize][..8].try_into().unwrap(),
            )),
            Operand::Memory(a) => self
                .memory
                .read(self.address(a, next), 8)
                .map_err(Stop::Fault),
            Operand::Immediate(_) => Err(Stop::Unsupported),
        }
    }

    fn pointer_width(&self) -> Width {if self.environment.mode_bits() == 32 {Width::Dword} else {Width::Qword}}
    fn push(&mut self, value: u64, width: Width) -> Result<(), Stop> {
        let bytes = (width.bits() / 8) as usize;
        let sp = self.cpu.registers[4].wrapping_sub(bytes as u64) & self.pointer_width().mask();
        self.memory
            .write(sp, bytes, value, self.index)
            .map_err(Stop::Fault)?;
        self.cpu.registers[4] = sp;
        Ok(())
    }
    fn mm(&self, reg: u8) -> [u8; 8] {
        self.cpu.fp[usize::from(reg & 7)][..8].try_into().unwrap()
    }

    fn read_mm(&self, src: Operand, next: u64) -> Result<[u8; 8], Stop> {
        match src {
            Operand::Register(r) => Ok(self.mm(r.index)),
            _ => Ok(self.read(src, Width::Qword, next)?.to_le_bytes()),
        }
    }

    fn step_mmx(&mut self, op: Mmx, next: u64) -> Result<(), Stop> {
        self.environment.check_mmx()?;
        // Resolve every faultable operand before entering MMX state.
        let update = match op {
            Mmx::Empty => {
                self.cpu.fp_tags = 0;
                return Ok(());
            }
            Mmx::Move(true, dst, src) => Some((dst, self.read_mm(src, next)?)),
            Mmx::Move(false, src, Operand::Register(dst)) => Some((dst.index & 7, self.mm(src))),
            Mmx::Move(false, src, dst) => {
                self.write(dst, Width::Qword, next, u64::from_le_bytes(self.mm(src)))?;
                None
            }
            Mmx::Scalar(true, w, dst, src) => Some((dst, self.read(src, w, next)?.to_le_bytes())),
            Mmx::Scalar(false, w, src, dst) => {
                self.write(dst, w, next, u64::from_le_bytes(self.mm(src)))?;
                None
            }
            Mmx::Shift(kind, width, r, n) => Some((r, packed::shift(kind, width, self.mm(r), n))),
            Mmx::Binary(op, r, src) => Some((r, packed::binary(op, self.mm(r), self.read_mm(src, next)?))),
        };
        if let Some((r, value)) = update {
            let slot = &mut self.cpu.fp[r as usize];
            slot[..8].copy_from_slice(&value);
            slot[8..].fill(0xff);
        }
        self.cpu.fp_tags = 0xff;
        Ok(())
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn step_vector(&mut self, instruction: &Instruction, next: u64) -> Result<(), Stop> {
        if let Some(a) = instruction.vector_address() {
            let address = self.address(a, next);
            return instruction.vector_memory(self.cpu, self.memory, self.index, address);
        }
        match *instruction {
            Instruction::VectorHalf(true, ..) => return Err(Stop::Unsupported),
            Instruction::VectorHalf(false, high, dst, Operand::Register(r)) => {
                let to = if high { 8 } else { 0 };
                let src = self.cpu.vectors[r.index as usize];
                self.cpu.vectors[dst as usize][to..to + 8].copy_from_slice(&src[8 - to..16 - to]);
            }
            Instruction::VectorSelect(double, dst, src, control) => {
                let a = self.cpu.vectors[dst as usize];
                let b = self.cpu.vectors[src as usize];
                let mut out = [0; 16];
                if double {
                    let ai = (control & 1) as usize * 8;
                    let bi = ((control >> 1) & 1) as usize * 8;
                    out[..8].copy_from_slice(&a[ai..ai + 8]);
                    out[8..].copy_from_slice(&b[bi..bi + 8]);
                } else {
                    for i in 0..4 {
                        let source = if i < 2 { &a } else { &b };
                        let from = ((control >> (i * 2)) & 3) as usize * 4;
                        out[i * 4..i * 4 + 4].copy_from_slice(&source[from..from + 4]);
                    }
                }
                self.cpu.vectors[dst as usize] = out;
            }
            Instruction::Mmx(op) => self.step_mmx(op, next)?,
            Instruction::VectorShift(kind, width, reg, count) => {
                let v = &mut self.cpu.vectors[reg as usize];
                *v = packed::shift(kind, width, *v, count);
            }
            Instruction::InsertWord(dst, src, lane) => {
                let word = self.read(src, Width::Word, next)? as u16;
                let at = 2 * lane as usize;
                self.cpu.vectors[dst as usize][at..at+2].copy_from_slice(&word.to_le_bytes());
            }
            Instruction::VectorShuffle(lane, dst, _, control) | Instruction::ShuffleMemory(lane, dst, _, control) => {
                let input = match *instruction {
                    Instruction::VectorShuffle(_, _, src, _) => self.cpu.vectors[src as usize],
                    Instruction::ShuffleMemory(_, _, addr, _) => {
                        let at = self.address(addr, next);
                        if at & 15 != 0 { return Err(Stop::GeneralProtection); }
                        self.memory.read_vector(at).map_err(Stop::Fault)?
                    }
                    _ => unreachable!(),
                };
                let mut out = input;
                let (base, width) = match lane {
                    0 => (0, 4),
                    1 => (0, 2),
                    _ => (8, 2),
                };
                for i in 0..4 {
                    let from = base + (((control >> (i * 2)) & 3) as usize) * width;
                    out[base + i * width..base + (i + 1) * width]
                        .copy_from_slice(&input[from..from + width]);
                }
                self.cpu.vectors[dst as usize] = out;
            }
            Instruction::SignedIntToDouble(w, dst, source) => {
                let raw = self.read(source, w, next)?;
                let v = if w == Width::Dword {
                    i64::from(raw as u32 as i32)
                } else {
                    raw as i64
                };
                let (bits, inexact) =
                    crate::arch::x86::scalar::signed_to_f64_bits(v, self.cpu.mxcsr >> 13 & 3);
                // No delivery of an unmasked SIMD precision exception in this
                // user profile. Stop before changing the destination/status.
                if inexact && self.cpu.mxcsr & (1 << 12) == 0 {
                    return Err(Stop::Unsupported);
                }
                if inexact {
                    self.cpu.mxcsr |= 1 << 5;
                }
                self.cpu.vectors[dst as usize][..8].copy_from_slice(&bits.to_le_bytes());
            }
            Instruction::StoreMxcsr(a) => {
                // Bits outside the modeled low sixteen are reserved and store zero.
                let value = u64::from(self.cpu.mxcsr & 0xffff);
                self.write(Operand::Memory(a), Width::Dword, next, value)?;
            }
            Instruction::CompareDoubles(signaling, dst, source) => {
                let a = u64::from_le_bytes(self.cpu.vectors[dst as usize][..8].try_into().unwrap());
                let b = self.scalar_qword(source, next)?;
                let (flags, csr) =
                    crate::arch::x86::scalar::compare_scalar_doubles(a, b, signaling, self.cpu.mxcsr)
                        .ok_or(Stop::Unsupported)?;
                self.cpu.flags = (self.cpu.flags & !crate::arch::x86::ARITHMETIC) | flags;
                self.cpu.mxcsr = csr;
            }
            Instruction::ScalarFloat(op, width, r, src) => {
                let old = self.cpu.vectors[r as usize];
                let n = if op == 0x2c { 4 } else { width.bits() as usize / 8 };
                let raw = match src {
                    Operand::Register(reg) if op != 0x2a =>
                        u64::from_le_bytes(self.cpu.vectors[reg.index as usize][..8].try_into().unwrap()),
                    _ if op == 0x11 => 0,
                    _ => self.read(src, if n == 4 { Width::Dword } else { Width::Qword }, next)?,
                };
                match op {
                    0x10 => {
                        let dst = &mut self.cpu.vectors[r as usize];
                        if matches!(src, Operand::Memory(_)) { *dst = [0; 16]; }
                        dst[..n].copy_from_slice(&raw.to_le_bytes()[..n]);
                    }
                    0x11 => match src {
                        Operand::Register(to) => self.cpu.vectors[to.index as usize][..n].copy_from_slice(&old[..n]),
                        _ => self.write(src, width, next, u64::from_le_bytes(old[..8].try_into().unwrap()))?,
                    },
                    0x2c => {
                        let value = crate::arch::x86::scalar::widen(raw as u32).ok_or(Stop::Unsupported)?;
                        let (out, status) = crate::arch::x86::scalar::truncate_double(value, width.bits()).ok_or(Stop::Unsupported)?;
                        if status & !(self.cpu.mxcsr >> 7) != 0 { return Err(Stop::Unsupported); }
                        self.cpu.write(Register { index: r, high: false }, width, out);
                        self.cpu.mxcsr |= status;
                    }
                    0x5a if n == 4 => {
                        let value = crate::arch::x86::scalar::widen(raw as u32).ok_or(Stop::Unsupported)?;
                        if f32::from_bits(raw as u32).is_nan() { return Err(Stop::Unsupported); }
                        self.cpu.vectors[r as usize][..8].copy_from_slice(&value.to_le_bytes());
                    }
                    _ => {
                        let a = u32::from_le_bytes(old[..4].try_into().unwrap());
                        let (value, flags, csr) = crate::arch::x86::scalar::single(op, a, raw, n, self.cpu.mxcsr)
                            .ok_or(Stop::Unsupported)?;
                        if let Some(flags) = flags {
                            self.cpu.flags = (self.cpu.flags & !crate::arch::x86::ARITHMETIC) | flags;
                        } else {
                            self.cpu.vectors[r as usize][..4].copy_from_slice(&value.to_le_bytes());
                        }
                        self.cpu.mxcsr = csr;
                    }
                }
            }
            op @ (Instruction::MinDouble(dst, source) | Instruction::MaxDouble(dst, source)) => {
                let a = u64::from_le_bytes(self.cpu.vectors[dst as usize][..8].try_into().unwrap());
                let b = self.scalar_qword(source, next)?;
                // Ordered comparison sets no CPU flags here. On equality
                // (including opposite signed zeros), or NaN, use raw source
                // bits, even for an SNaN; unlike the host max primitive.
                let (flags, csr) =
                    crate::arch::x86::scalar::compare_scalar_doubles(a, b, true, self.cpu.mxcsr)
                        .ok_or(Stop::Unsupported)?;
                let first = if matches!(op, Instruction::MinDouble(..)) { crate::arch::x86::CF } else { 0 };
                let bits = if flags == first { a } else { b };
                self.cpu.vectors[dst as usize][..8].copy_from_slice(&bits.to_le_bytes());
                self.cpu.mxcsr = csr;
            }
            Instruction::TruncateDouble(width, dst, source) => {
                let bits = self.scalar_qword(source, next)?;
                let (out, status) = crate::arch::x86::scalar::truncate_double(bits, width.bits())
                    .ok_or(Stop::Unsupported)?;
                // MXCSR's exception masks are seven bits above the status.
                if status & !(self.cpu.mxcsr >> 7) != 0 {
                    return Err(Stop::Unsupported);
                }
                self.cpu.write(dst, width, out);
                self.cpu.mxcsr |= status;
            }
            Instruction::NormalScalarMath(op, dst, source) => {
                let a = u64::from_le_bytes(self.cpu.vectors[dst as usize][..8].try_into().unwrap());
                let b = self.scalar_qword(source, next)?;
                let (bits, inexact) =
                    crate::arch::x86::scalar::normal_scalar_math(a, b, op, (self.cpu.mxcsr >> 13) & 3)
                        .ok_or(Stop::Unsupported)?;
                if inexact && self.cpu.mxcsr & (1 << 12) == 0 {
                    return Err(Stop::Unsupported);
                }
                if inexact {
                    self.cpu.mxcsr |= 1 << 5;
                }
                self.cpu.vectors[dst as usize][..8].copy_from_slice(&bits.to_le_bytes());
            }
            Instruction::VectorLow(into, r, o) => {
                if into {
                    let v = match o {
                        Operand::Register(src) => u64::from_le_bytes(
                            self.cpu.vectors[src.index as usize][..8]
                                .try_into()
                                .unwrap(),
                        ),
                        Operand::Memory(a) => self
                            .memory
                            .read(self.address(a, next), 8)
                            .map_err(Stop::Fault)?,
                        _ => return Err(Stop::Unsupported),
                    };
                    self.cpu.vectors[r as usize] = [0; 16];
                    self.cpu.vectors[r as usize][..8].copy_from_slice(&v.to_le_bytes());
                } else {
                    let v =
                        u64::from_le_bytes(self.cpu.vectors[r as usize][..8].try_into().unwrap());
                    match o {
                        Operand::Register(dst) => {
                            self.cpu.vectors[dst.index as usize] = [0; 16];
                            self.cpu.vectors[dst.index as usize][..8]
                                .copy_from_slice(&v.to_le_bytes());
                        }
                        Operand::Memory(a) => self
                            .memory
                            .write(self.address(a, next), 8, v, self.index)
                            .map_err(Stop::Fault)?,
                        _ => return Err(Stop::Unsupported),
                    }
                }
            }
            Instruction::VectorScalar(into, w, r, o) => {
                if into {
                    let v = self.read(o, w, next)?;
                    let mut bytes = [0; 16];
                    bytes[..(w.bits() / 8) as usize]
                        .copy_from_slice(&v.to_le_bytes()[..(w.bits() / 8) as usize]);
                    self.cpu.vectors[r as usize] = bytes;
                } else {
                    let v =
                        u64::from_le_bytes(self.cpu.vectors[r as usize][..8].try_into().unwrap());
                    self.write(o, w, next, v)?;
                }
            }
            Instruction::VectorBinary(op, r, Operand::Register(src)) => {
                let a = self.cpu.vectors[r as usize];
                let b = self.cpu.vectors[src.index as usize];
                self.cpu.vectors[r as usize] = packed::binary(op, a, b);
            }
            Instruction::VectorMask(r, v) => {
                let mask = self.cpu.vectors[v as usize]
                    .iter()
                    .enumerate()
                    .fold(0u64, |a, (i, b)| a | (((b >> 7) as u64) << i));
                self.cpu.write(r, Width::Dword, mask);
            }

            Instruction::VectorLoad(..) | Instruction::VectorStore(..) => {
                let (dst, src) = instruction.vector_copy().ok_or(Stop::Unsupported)?;
                self.cpu.vectors[dst as usize] = self.cpu.vectors[src as usize];
            }
            Instruction::VectorHalf(..) | Instruction::VectorBinary(..) => return Err(Stop::Unsupported),
            _ => unreachable!("instruction class selected by step"),
        }
        Ok(())
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn step_scalar_rest(&mut self, instruction: &Instruction, next: u64) -> Result<(), Stop> {
        match *instruction {
            Instruction::BitTest(op, width, operand, bit_operand) => {
                let bits = width.bits();
                let bit_value = self.read(bit_operand, width, next)?;
                let memory_address = if let Operand::Memory(mut address) = operand {
                    let offset = if matches!(bit_operand, Operand::Register(_)) {
                        let signed = ((bit_value << (64 - bits)) as i64) >> (64 - bits);
                        signed
                            .div_euclid(bits as i64)
                            .wrapping_mul((bits / 8) as i64)
                    } else {
                        0
                    };
                    let segment = self.cpu.segment_base(address.segment);
                    address.segment = crate::arch::x86::decode::Segment::Flat;
                    let mut at = self.address(address, next).wrapping_add(offset as u64);
                    if address.narrow {
                        at = at as u32 as u64;
                    }
                    Some(at.wrapping_add(segment))
                } else {
                    None
                };
                let old = if let Some(at) = memory_address {
                    let bytes = (bits / 8) as usize;
                    if op == BitOp::Test {
                        self.memory.read(at, bytes)
                    } else {
                        self.memory.read_for_update(at, bytes)
                    }.map_err(Stop::Fault)?
                } else {
                    self.read(operand, width, next)?
                };
                let (value, flags) = crate::arch::x86::Cpu::bit_test(op, width, self.cpu.flags, old, bit_value);
                if op != BitOp::Test {
                    if let Some(at) = memory_address {
                        self.memory
                            .write(at, (bits / 8) as usize, value, self.index)
                            .map_err(Stop::Fault)?;
                    } else {
                        self.write(operand, width, next, value)?;
                    }
                }
                self.cpu.flags = flags;
            }
            Instruction::Direction(on) => {
                self.cpu.flags = (self.cpu.flags & !(1 << 10)) | ((on as u64) << 10)
            }
            Instruction::ComplementCarry => self.cpu.flags ^= crate::arch::x86::CF,
            Instruction::Exchange(w, Operand::Memory(a), Operand::Register(src))
            | Instruction::ExchangeAdd(w, Operand::Memory(a), src)
            | Instruction::CompareExchange(w, Operand::Memory(a), src) => {
                let ax = Register { index: 0, high: false };
                let expected = self.cpu.read(ax, w);
                let (old, flags) = self.memory.exchange_word(
                    *instruction, w, self.address(a, next), self.cpu.read(src, w),
                    expected, self.cpu.flags, self.index,
                ).map_err(Stop::Fault)?;
                if matches!(instruction, Instruction::CompareExchange(..)) {
                    if expected != old { self.cpu.write(ax, w, old); }
                } else {
                    self.cpu.write(src, w, old);
                }
                self.cpu.flags = flags;
            }
            Instruction::Exchange(w, Operand::Register(dst), Operand::Register(src))
            | Instruction::ExchangeAdd(w, Operand::Register(dst), src) => {
                let old = self.cpu.read(dst, w);
                let from = self.cpu.read(src, w);
                let result = if matches!(instruction, Instruction::ExchangeAdd(..)) {
                    self.cpu.arithmetic(Alu::Add, w, old, from)
                } else { from };
                // When both operands alias, the destination wins.
                self.cpu.write(src, w, old);
                self.cpu.write(dst, w, result);
            }
            Instruction::CompareExchange(w, Operand::Register(dst), src) => {
                let ax = Register { index: 0, high: false };
                let old = self.cpu.read(dst, w);
                let expected = self.cpu.read(ax, w);
                self.cpu.arithmetic(Alu::Compare, w, expected, old);
                // Do not clear the high half of an untouched Dword register.
                if expected == old {
                    self.cpu.write(dst, w, self.cpu.read(src, w));
                } else {
                    self.cpu.write(ax, w, old);
                }
            }
            Instruction::Exchange(..) | Instruction::ExchangeAdd(..) | Instruction::CompareExchange(..) =>
                return Err(Stop::Unsupported),
            Instruction::Extend(w, sw, signed, r, src) => {
                let value = self.read(src, sw, next)?;
                let extended = if signed {
                    (((value << (64 - sw.bits())) as i64) >> (64 - sw.bits())) as u64
                } else {
                    value
                };
                self.cpu.write(r, w, extended);
            }
            Instruction::Conditional(cc, w, r, src) => {
                let value = self.read(src, w, next)?;
                let chosen = if self.cpu.condition(cc) {
                    value
                } else {
                    self.cpu.read(r, w)
                };
                self.cpu.write(r, w, chosen);
            }
            Instruction::Set(cc, dst) => {
                self.write(dst, Width::Byte, next, u64::from(self.cpu.condition(cc)))?
            }
            Instruction::Multiply(w, r, a, b) => {
                if let (Some(a), Some(b)) = (RegisterValue::register_or_immediate(a), RegisterValue::register_or_immediate(b)) {
                    RegisterEffect::Product(w, r, a, b).apply(self.cpu, next);
                } else {
                    let a = self.read(a, w, next)?;
                    let b = self.read(b, w, next)?;
                    self.cpu.write_signed_product(r, w, a, b);
                }
            }
            Instruction::WideMultiply(signed, w, src) => {
                let b = self.read(src, w, next)?;
                let (low, high, flags) = crate::arch::x86::Cpu::product(
                    self.cpu.flags, signed, w, self.cpu.registers[0], b,
                );
                let dst = if w == Width::Byte { Width::Word } else { w };
                self.cpu.write(Register { index: 0, high: false }, dst, low);
                if w != Width::Byte {
                    self.cpu.write(Register { index: 2, high: false }, w, high);
                }
                self.cpu.flags = flags;
            }
            Instruction::Divide(signed, w, src) => {
                let b = self.read(src, w, next)?;
                let (low, high) = crate::arch::x86::Cpu::divide(
                    signed, w, self.cpu.registers[0], self.cpu.registers[2], b,
                ).ok_or(Stop::DivideError)?;
                let dst = if w == Width::Byte { Width::Word } else { w };
                self.cpu.write(Register { index: 0, high: false }, dst, low);
                if w != Width::Byte {
                    self.cpu.write(Register { index: 2, high: false }, w, high);
                }
            }
            Instruction::ExtendHigh(w) => {
                let value = self.cpu.registers[0] & w.mask();
                self.cpu.write(
                    crate::arch::x86::decode::Register {
                        index: 2,
                        high: false,
                    },
                    w,
                    if value >> (w.bits() - 1) != 0 {
                        u64::MAX
                    } else {
                        0
                    },
                );
            }
            Instruction::PopCount(w, dst, src) => {
                let value = self.read(src, w, next)?;
                let (count, flags) = crate::arch::x86::Cpu::pop_count(self.cpu.flags, value);
                self.cpu.write(dst, w, count);
                self.cpu.flags = flags;
            }
            Instruction::BitScan(reverse, w, dst, src) => {
                let value = self.read(src, w, next)?;
                let (bit, flags) = crate::arch::x86::Cpu::bit_scan(
                    self.cpu.flags, reverse, self.cpu.read(dst, w), value,
                );
                self.cpu.write(dst, w, bit);
                self.cpu.flags = flags;
            }
            Instruction::DoubleShift(right, w, dst, src, count) => {
                let dst = dst.resolve(self.cpu, next);
                let a = dst.load(self.cpu, self.memory, w, true)?;
                let b = self.cpu.read(src, w);
                let count = self.read(count, Width::Byte, next)?;
                let flags = self.cpu.flags;
                let value = self
                    .cpu
                    .double_shift(right, w, a, b, count)
                    .ok_or(Stop::Unsupported)?;
                if let Err(stop) = dst.store(self.cpu, self.memory, self.index, w, value) {
                    self.cpu.flags = flags;
                    return Err(stop);
                }
            }
            Instruction::Shift(op, w, dst, count) => {
                let dst = dst.resolve(self.cpu, next);
                let a = dst.load(self.cpu, self.memory, w, true)?;
                let n = self.read(count, Width::Byte, next)?;
                let (value, flags) = crate::arch::x86::Cpu::shift_result(self.cpu.flags, op, w, a, n);
                dst.store(self.cpu, self.memory, self.index, w, value)?;
                self.cpu.flags = flags;
            }
            _ => unreachable!("instruction class selected by step"),
        }
        Ok(())
    }

    #[inline(never)]
    pub(crate) fn step_stack_ctrl(&mut self, instruction: &Instruction, next: u64) -> Result<u64, Stop> {
        let mut destination = next;
        match *instruction {
            Instruction::Call(_) | Instruction::Return(_) | Instruction::Indirect(..) => {
                let width = self.pointer_width();
                let input = match *instruction {
                    Instruction::Indirect(_, Operand::Memory(a)) => self.address(a, next),
                    Instruction::Indirect(_, o) => self.read(o, width, next)?,
                    _ => 0,
                };
                (self.cpu.registers[4], destination) = self.memory.stack_control(
                    *instruction, next, self.cpu.registers[4], input, width, self.index,
                ).map_err(Stop::Fault)?;
                self.hot.leave();
            }
            Instruction::Push(w, Operand::Memory(a)) | Instruction::Pop(w, Operand::Memory(a)) => {
                let n = (w.bits() / 8) as usize;
                let old = self.cpu.registers[4];
                let mask = self.pointer_width().mask();
                let (src, dst, sp) = if matches!(instruction, Instruction::Push(..)) {
                    let sp = old.wrapping_sub(n as u64) & mask;
                    (self.address(a, next), sp, sp)
                } else {
                    let sp = old.wrapping_add(n as u64) & mask;
                    (old, self.cpu.address_with_stack(a, next, Some(sp)), sp)
                };
                self.memory.check_pair(src, dst, n, crate::mem::WRITE).map_err(Stop::Fault)?;
                if w == Width::Qword {
                    self.memory.stack_word(src, dst, self.static_process, self.index).map_err(Stop::Fault)?;
                } else {
                    let value = self.memory.read(src, n).map_err(Stop::Fault)?;
                    self.memory.write(dst, n, value, self.index).map_err(Stop::Fault)?;
                }
                self.cpu.registers[4] = sp;
            }
            Instruction::Push(w, o) => {
                let v = self.read(o, w, next)?;
                self.push(v, w)?;
            }
            Instruction::Pop(w, o) => {
                let old = self.cpu.registers[4];
                let bytes = (w.bits() / 8) as usize;
                let v = self.memory.read(old, bytes).map_err(Stop::Fault)?;
                self.cpu.registers[4] = old.wrapping_add(bytes as u64)&self.pointer_width().mask();
                if let Err(e) = self.write(o, w, next, v) {
                    self.cpu.registers[4] = old;
                    return Err(e);
                }
            }
            Instruction::PushFlags(w) => {
                self.push(self.cpu.flags & crate::arch::x86::PUSHF_MASK, w)?;
            }
            Instruction::Leave(w) => {
                let sp = self.cpu.registers[5];
                let bytes = (w.bits() / 8) as usize;
                let v = self.memory.read(sp, bytes).map_err(Stop::Fault)?;
                self.cpu.registers[4] = sp.wrapping_add(bytes as u64);
                self.cpu.write(
                    crate::arch::x86::decode::Register {
                        index: 5,
                        high: false,
                    },
                    w,
                    v,
                );
            }
            _ => unreachable!("instruction class selected by step"),
        }
        Ok(destination)
    }
}
