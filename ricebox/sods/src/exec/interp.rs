//! One x86 instruction or REP element, with architectural commit boundaries.
use crate::{
    mem::index::SpanIndex,
    arch::x86::{Cpu, packed},
    mem::Memory,
    ir::{Op, Update},
    exec::{Engine, Environment, Io, Stop, processes::{self, Event}},
    arch::x86::decode::{Address, Alu, Instruction, Mmx, Operand, Register, StringOp, Width},
    arch::x86::{sse::{File, Outcome, Sse}, x87::{Transfer, X87}},
};
impl crate::mem::Memory {
    /// One checked read and one write. The caller publishes the old word
    /// and the flags only after the store commits.
    pub(crate) fn update(
        &mut self, update: Update, w: Width, at: u64, from: u64, expected: u64,
        flags: u64, index: &mut crate::mem::index::SpanIndex,
    ) -> Result<(u64, u64), crate::mem::Fault> {
        let bytes = (w.bits() / 8) as usize;
        let old = self.read_for_update(at, bytes)?;
        let (value, flags) = update.result(w, flags, old, from, expected);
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
    pub(crate) fn segment_base(&self, segment: crate::arch::x86::decode::Segment) -> u64 {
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
        let stamp = Stamp::current(self.memory, self.index, pc);
        let mut paid = 0;
        loop {
            match self.repeat_chunk(instruction, budget - paid, next) {
                Ok(n) => paid += n,
                Err(n) if paid == 0 => return Err(n),
                Err(_) => break,
            }
            if self.cpu.pc != pc || paid == budget || !extend
                || stamp != Stamp::current(self.memory, self.index, pc)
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
            crate::system::linux::syscalls::SyscallOutcome::Exit(code) if self.process.pid != processes::ROOT => {
                self.processes.event = Some(Event::End(u32::from(code) << 8));
                return Ok(Some(Stop::Budget));
            }
            crate::system::linux::syscalls::SyscallOutcome::Exit(code) => {
                self.cpu.registers[1] = next;
                self.cpu.registers[11] = self.cpu.flags;
                self.cpu.pc = next;
                return Ok(Some(Stop::Exit(code)));
            }
            crate::system::linux::syscalls::SyscallOutcome::Unsupported => return Err(Stop::Unsupported),
            crate::system::linux::syscalls::SyscallOutcome::Again => {
                self.processes.event = Some(Event::Wait { next });
                return Ok(Some(Stop::Budget));
            }
            crate::system::linux::syscalls::SyscallOutcome::Processes
            | crate::system::linux::syscalls::SyscallOutcome::Resumed | crate::system::linux::syscalls::SyscallOutcome::Yielded => {
                self.processes.event = Some(Event::Call { next });
                return Ok(Some(Stop::Budget));
            }
        }
        self.cpu.registers[1] = next;
        self.cpu.registers[11] = self.cpu.flags;
        if self.process.deliverable().is_some() {
            self.cpu.pc = next;
            self.processes.event = Some(Event::Signal);
            return Ok(Some(Stop::Budget));
        }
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

impl Cpu {
    /// FXSAVE and FXRSTOR with the first `n` vector registers.
    pub(crate) fn fx_state(
        &mut self, memory: &mut Memory, index: &mut SpanIndex, at: u64, restore: bool, n: usize,
    ) -> Result<(), Stop> {
        if at & 15 != 0 {
            return Err(Stop::GeneralProtection);
        }
        if restore {
            let data = memory.block::<512>(at).map_err(Stop::Fault)?;
            let mxcsr = u32::from_le_bytes(data[24..28].try_into().unwrap());
            if mxcsr > 65535 {
                return Err(Stop::GeneralProtection);
            }
            let word = |i: usize| u16::from_le_bytes([data[i], data[i + 1]]);
            self.fpu.load(word(0), word(2), data[4], &data[32..160]);
            self.mxcsr = mxcsr;
            for (reg, bytes) in self.vectors[..n].iter_mut().zip(data[160..].chunks_exact(16)) {
                reg.copy_from_slice(bytes);
            }
        } else {
            let mut data = [0; 464]; // The final 48 bytes belong to software.
            data[..2].copy_from_slice(&self.fpu.control.to_le_bytes());
            data[2..4].copy_from_slice(&self.fpu.status.to_le_bytes());
            data[4] = self.fpu.tags;
            for (i, bytes) in data[32..160].chunks_exact_mut(16).enumerate() {
                bytes[..10].copy_from_slice(&self.fpu.registers[(self.fpu.top() + i) & 7]);
            }
            data[24..28].copy_from_slice(&self.mxcsr.to_le_bytes());
            data[28..32].copy_from_slice(&0xffffu32.to_le_bytes());
            for (bytes, reg) in data[160..].chunks_exact_mut(16).zip(&self.vectors[..n]) {
                bytes.copy_from_slice(reg);
            }
            memory.write_bytes(at, &data, index).map_err(Stop::Fault)?;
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
        self.cpu.fpu.registers[usize::from(reg & 7)][..8].try_into().unwrap()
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
                self.cpu.fpu.tags = 0;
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
        if let Some((r, value)) = update { self.set_mm(r, value); }
        self.enter_mmx();
        Ok(())
    }

    fn set_mm(&mut self, r: u8, value: [u8; 8]) {
        let slot = &mut self.cpu.fpu.registers[usize::from(r)];
        slot[..8].copy_from_slice(&value);
        slot[8..].fill(0xff);
    }

    /// Every MMX instruction but EMMS marks the whole stack as in use.
    fn enter_mmx(&mut self) {
        self.cpu.fpu.tags = 0xff;
        self.cpu.fpu.status &= !(7 << 11);
    }

    fn step_x87(&mut self, op: X87, next: u64) -> Result<(), Stop> {
        self.environment.check_mmx()?;
        let mut buffer = [0; 108];
        let (at, n) = match op {
            X87::Memory(_, _, a) => (self.address(a, next), op.transfer()),
            _ => (0, Transfer::None),
        };
        let input = match n {
            Transfer::Load(n) => {
                self.memory.read_into(at, &mut buffer[..n]).map_err(Stop::Fault)?;
                &buffer[..n]
            }
            _ => &[],
        };
        // A fault of a store leaves the unit as it was.
        let mut fpu = self.cpu.fpu;
        let (mut ax, mut flags) = (self.cpu.registers[0], self.cpu.flags);
        let out = fpu.execute(op, input, &mut ax, &mut flags).map_err(|()| Stop::FloatingPoint(false))?;
        if !out.is_empty() { self.memory.write_bytes(at, &out, self.index).map_err(Stop::Fault)?; }
        self.cpu.fpu = fpu;
        self.cpu.registers[0] = ax;
        self.cpu.flags = flags;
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
            Instruction::X87(op) => self.step_x87(op, next)?,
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
            Instruction::StoreMxcsr(a) => {
                // Bits outside the modeled low sixteen are reserved and store zero.
                let value = u64::from(self.cpu.mxcsr & 0xffff);
                self.write(Operand::Memory(a), Width::Dword, next, value)?;
            }
            // Loads clear the rest of the register, moves keep it.
            Instruction::ScalarFloat(0x10, width, r, Operand::Memory(a)) => {
                let raw = self.read(Operand::Memory(a), width, next)?;
                self.cpu.vectors[r as usize] = u128::from(raw).to_le_bytes();
            }
            Instruction::ScalarFloat(0x11, width, r, Operand::Memory(a)) => {
                let raw = u64::from_le_bytes(self.cpu.vectors[r as usize][..8].try_into().unwrap());
                self.write(Operand::Memory(a), width, next, raw)?;
            }
            Instruction::ScalarFloat(op @ (0x10 | 0x11), width, r, Operand::Register(other)) => {
                let (to, from) = if op == 0x10 { (r, other.index) } else { (other.index, r) };
                let n = width.bits() as usize / 8;
                let from = self.cpu.vectors[from as usize];
                self.cpu.vectors[to as usize][..n].copy_from_slice(&from[..n]);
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
            _ => return self.step_sse(Sse::of(instruction).ok_or(Stop::Unsupported)?, next),
        }
        Ok(())
    }

    fn step_sse(&mut self, op: Sse, next: u64) -> Result<(), Stop> {
        let wide = |v: [u8; 8]| u128::from(u64::from_le_bytes(v)).to_le_bytes();
        let n = op.bytes();
        let mmx = op.target() == File::Mmx || op.origin() == File::Mmx && matches!(op.source, Operand::Register(_));
        if mmx { self.environment.check_mmx()?; }
        let own = match op.target() {
            File::Vector => self.cpu.vectors[usize::from(op.register)],
            File::Mmx => wide(self.mm(op.register)),
            File::General => u128::from(self.cpu.registers[usize::from(op.register)]).to_le_bytes(),
        };
        let mut data = [0; 16];
        match op.source {
            Operand::Register(r) => data = match op.origin() {
                File::Vector => self.cpu.vectors[usize::from(r.index)],
                File::Mmx => wide(self.mm(r.index)),
                File::General => u128::from(self.cpu.registers[usize::from(r.index)]).to_le_bytes(),
            },
            Operand::Memory(a) => {
                let at = self.address(a, next);
                if n == 16 && at & 15 != 0 { return Err(Stop::GeneralProtection); }
                if op.stores() {
                    self.memory.write_bytes(at, &own[..n], self.index).map_err(Stop::Fault)?;
                    if mmx { self.enter_mmx(); }
                    return Ok(());
                }
                self.memory.read_into(at, &mut data[..n]).map_err(Stop::Fault)?;
            }
            _ => return Err(Stop::Unsupported),
        }
        if op.masked() {
            let at = self.address(op.destination(), next);
            let mut old = [0; 16];
            if data[..n].iter().any(|b| b >> 7 != 0) {
                self.memory.read_into(at, &mut old[..n]).map_err(Stop::Fault)?;
                for i in 0..n { if data[i] >> 7 != 0 { old[i] = own[i]; } }
                self.memory.write_bytes(at, &old[..n], self.index).map_err(Stop::Fault)?;
            }
            if mmx { self.enter_mmx(); }
            return Ok(());
        }
        let result = op.evaluate(own, data, &mut self.cpu.mxcsr).map_err(|()| Stop::FloatingPoint(true))?;
        if mmx { self.enter_mmx(); }
        let value = match result {
            Outcome::Flags(flags) => {
                self.cpu.flags = self.cpu.flags & !crate::arch::x86::ARITHMETIC | flags;
                return Ok(());
            }
            Outcome::Value(value) => value,
        };
        match op.target() {
            File::Vector => self.cpu.vectors[usize::from(op.register)] = value,
            File::Mmx => self.set_mm(op.register, value[..8].try_into().unwrap()),
            File::General => {
                let raw = u64::from_le_bytes(value[..8].try_into().unwrap());
                self.cpu.write(op.general(), if op.wide { Width::Qword } else { Width::Dword }, raw);
            }
        }
        Ok(())
    }

    /// A load faults before its operation changes anything.
    #[inline(always)]
    pub(crate) fn load(&mut self, op: Op, next: u64) -> Result<(), Stop> {
        let Some((w, a)) = op.load() else { unreachable!() };
        let word = self.read(Operand::Memory(a), w, next)?;
        op.apply_with(self.cpu, next, word);
        Ok(())
    }

    /// Stores and arithmetic on memory.
    #[inline(always)]
    pub(crate) fn transfer(&mut self, ins: &Instruction, next: u64) -> Result<(), Stop> {
        match *ins {
            Instruction::Mov(w, dst, src) => {
                let value = self.read(src, w, next)?;
                self.write(dst, w, next, value)
            }
            Instruction::Alu(op, w, dst, src) => self.update(Update::Arithmetic(op), w, dst, src, next),
            _ => unreachable!(),
        }
    }

    /// A register index of BT and its modifying forms selects a word
    /// relative to a memory operand.
    fn bit_word(&self, dst: Operand, src: Operand, w: Width, bit: u64, next: u64) -> Operand<u64> {
        let (Operand::Memory(mut a), Operand::Register(_)) = (dst, src) else {
            return dst.resolve(self.cpu, next);
        };
        let shift = 64 - w.bits();
        let word = (((bit << shift) as i64) >> shift).div_euclid(w.bits().into());
        let segment = self.cpu.segment_base(a.segment);
        a.segment = crate::arch::x86::decode::Segment::Flat;
        let mut at = self.address(a, next).wrapping_add_signed(word * i64::from(w.bits() / 8));
        if a.narrow {
            at = at as u32 as u64;
        }
        Operand::Memory(at.wrapping_add(segment))
    }

    #[inline(always)]
    fn update(&mut self, update: Update, w: Width, dst: Operand, src: Operand, next: u64) -> Result<(), Stop> {
        let count = matches!(update, Update::Shift(_) | Update::RotateCarry(_));
        let from = self.read(src, if count { Width::Byte } else { w }, next)?;
        let dst = if matches!(update, Update::Bit(_)) {
            self.bit_word(dst, src, w, from, next)
        } else {
            dst.resolve(self.cpu, next)
        };
        let old = dst.load(self.cpu, self.memory, w, update.writes())?;
        let ax = Register { index: 0, high: false };
        let expected = self.cpu.read(ax, w);
        let (value, flags) = update.result(w, self.cpu.flags, old, from, expected);
        let failed = update == Update::CompareExchange && expected != old;
        let register = matches!(dst, Operand::Register(_));
        if update.writes() && !register {
            dst.store(self.cpu, self.memory, self.index, w, value)?;
        }
        if failed {
            self.cpu.write(ax, w, old);
        } else if matches!(update, Update::Exchange | Update::ExchangeAdd) && let Operand::Register(src) = src {
            self.cpu.write(src, w, old);
        }
        // When both operands alias, the destination wins. A failed
        // comparison leaves a register destination untouched.
        if update.writes() && register && !failed {
            dst.store(self.cpu, self.memory, self.index, w, value)?;
        }
        self.cpu.flags = flags;
        Ok(())
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn step_scalar_rest(&mut self, instruction: &Instruction, next: u64) -> Result<(), Stop> {
        match *instruction {
            Instruction::Direction(on) => {
                self.cpu.flags = (self.cpu.flags & !crate::arch::x86::DF) | ((on as u64) * crate::arch::x86::DF)
            }
            Instruction::ComplementCarry => self.cpu.flags ^= crate::arch::x86::CF,
            Instruction::Set(cc, dst) => {
                self.write(dst, Width::Byte, next, u64::from(self.cpu.condition(cc)))?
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
            Instruction::DoubleShift(right, w, dst, src, count) => {
                let dst = dst.resolve(self.cpu, next);
                let a = dst.load(self.cpu, self.memory, w, true)?;
                let b = self.cpu.read(src, w);
                let count = self.read(count, Width::Byte, next)?;
                let flags = self.cpu.flags;
                let value = self
                    .cpu
                    .double_shift(right, w, a, b, count);
                if let Err(stop) = dst.store(self.cpu, self.memory, self.index, w, value) {
                    self.cpu.flags = flags;
                    return Err(stop);
                }
            }
            ins => {
                let Some((update, w, dst, src)) = Update::lower(ins) else {
                    unreachable!("instruction class selected by step")
                };
                self.update(update, w, dst, src, next)?;
            }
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
            Instruction::CountBranch(kind, narrow, by) => {
                let w = if narrow { Width::Dword } else { Width::Qword };
                let rcx = Register { index: 1, high: false };
                let count = self.cpu.read(rcx, w).wrapping_sub(u64::from(kind != 3)) & w.mask();
                if kind != 3 { self.cpu.write(rcx, w, count); }
                let zero = self.cpu.flags & crate::arch::x86::ZF != 0;
                if match kind { 0 => count != 0 && !zero, 1 => count != 0 && zero, 2 => count != 0, _ => count == 0 } {
                    destination = next.wrapping_add_signed(by) & self.pointer_width().mask();
                }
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
