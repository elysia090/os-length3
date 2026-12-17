//! One x86 instruction or REP element, with architectural commit boundaries.
use crate::{
    cpu::effect::{RegisterEffect, RegisterValue, writes_destination},
    runtime::{Engine, Io, Stop},
    x86::{Address, Alu, BitOp, Instruction, Operand, Register, Shift, StringOp, VectorOp, Width},
};
impl Engine {
    fn address(&self, a: Address, next: u64) -> u64 {
        self.address_with_stack(a, next, None)
    }
    fn address_with_stack(&self, a: Address, next: u64, stack: Option<u64>) -> u64 {
        self.cpu.address_with_stack(a, next, stack)
    }
}
impl crate::cpu::Cpu {
    pub(crate) fn address_with_stack(&self, a: Address, next: u64, stack: Option<u64>) -> u64 {
        let reg = |r: u8| {
            if r == 4 {
                stack.unwrap_or(self.registers[4])
            } else {
                self.registers[r as usize]
            }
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
        if a.fs {
            v = v.wrapping_add(self.fs_base);
        }
        v
    }
}
impl Engine {
    fn read(&self, o: Operand, w: Width, next: u64) -> Result<u64, Stop> {
        Ok(match o {
            Operand::Register(r) => self.cpu.read(r, w),
            Operand::Immediate(v) => v & w.mask(),
            Operand::Memory(a) => self
                .memory
                .read(self.address(a, next), (w.bits() / 8) as usize)
                .map_err(Stop::Fault)?,
        })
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
    fn write(&mut self, o: Operand, w: Width, next: u64, v: u64) -> Result<(), Stop> {
        match o {
            Operand::Register(r) => self.cpu.write(r, w, v),
            Operand::Memory(a) => self
                .memory
                .write(
                    self.address(a, next),
                    (w.bits() / 8) as usize,
                    v,
                    &mut self.index,
                )
                .map_err(Stop::Fault)?,
            Operand::Immediate(_) => return Err(Stop::Unsupported),
        };
        Ok(())
    }
    fn push(&mut self, value: u64, width: Width) -> Result<(), Stop> {
        let bytes = (width.bits() / 8) as usize;
        let sp = self.cpu.registers[4].wrapping_sub(bytes as u64);
        self.memory
            .write(sp, bytes, value, &mut self.index)
            .map_err(Stop::Fault)?;
        self.cpu.registers[4] = sp;
        Ok(())
    }
    /// Copy only a fully certified prefix of F3 MOVS; its count and budget
    /// are in *elements*. Index wrap and segment-base arithmetic are separate
    /// from the linear-page limit in Memory (notably with an FS override).
    pub(crate) fn try_repeated_move(
        &mut self,
        width: Width,
        narrow: bool,
        fs: bool,
        budget: u32,
        next: u64,
    ) -> Result<u32, u32> {
        if budget < 2 || self.cpu.flags & ((1 << 8) | (1 << 18)) != 0 {
            return Err(1);
        }
        let reg = |index| Register { index, high: false };
        let aw = if narrow { Width::Dword } else { Width::Qword };
        let count = self.cpu.read(reg(1), aw);
        if count < 2 {
            return Err(1);
        }
        let width = (width.bits() / 8) as usize;
        let si = self.cpu.read(reg(6), aw);
        let di = self.cpu.read(reg(7), aw);
        let mask = aw.mask();
        let backward = self.cpu.flags & (1 << 10) != 0;
        let starts = |off| {
            let room: u64 = if backward { off } else { mask - off };
            (room / width as u64).saturating_add(1)
        };
        // No intermediate observation can occur until the caller's next
        // execution-budget boundary on this private synchronous RAM route.
        let limit = count.min(budget as u64).min(starts(si)).min(starts(di)) as u32;
        let source = si
            .checked_add(if fs { self.cpu.fs_base } else { 0 })
            .ok_or(1u32)?;
        // This path only admits ordinary low-canonical userspace addresses.
        // A page boundary at the top is also a canonical-address boundary.
        if source >= (1u64 << 47) || di >= (1u64 << 47) {
            return Err(1);
        }
        let n =
            self.memory
                .repeated_move(source, di, width, backward, limit, self.static_process)?;
        let distance = n as u64 * width as u64;
        let advance = |p: u64| {
            if backward {
                p.wrapping_sub(distance)
            } else {
                p.wrapping_add(distance)
            }
        };
        self.cpu.write(reg(6), aw, advance(si));
        self.cpu.write(reg(7), aw, advance(di));
        self.cpu.write(reg(1), aw, count - n as u64);
        if n as u64 == count {
            self.cpu.pc = next;
            self.repeat_flags = None;
        }
        Ok(n)
    }
    /// Complete at most one string element, so Stop never waits for an
    /// unbounded REP count. Faulting elements commit neither count nor pointers.
    fn string_step(
        &mut self,
        op: StringOp,
        width: Width,
        repeat: u8,
        narrow: bool,
        fs: bool,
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
        let source = si.wrapping_add(if fs { self.cpu.fs_base } else { 0 });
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
        let delta = if self.cpu.flags & (1 << 10) != 0 {
            (0u64).wrapping_sub(bytes as u64)
        } else {
            bytes as u64
        };
        if matches!(op, StringOp::Move | StringOp::Load | StringOp::Compare) {
            self.cpu.write(reg(6), aw, si.wrapping_add(delta));
        }
        if !matches!(op, StringOp::Load) {
            self.cpu.write(reg(7), aw, di.wrapping_add(delta));
        }
        if repeat == 0 {
            return Ok(false);
        }
        self.cpu.write(reg(1), aw, count.wrapping_sub(1));
        let equal = self.cpu.flags & crate::cpu::ZF != 0;
        Ok(count > 1
            && (!matches!(op, StringOp::Compare | StringOp::Scan)
                || if repeat == 0xf3 { equal } else { !equal }))
    }
    fn vector_read(&self, operand: Operand, next: u64, aligned: bool) -> Result<[u8; 16], Stop> {
        match operand {
            Operand::Register(r) => Ok(self.cpu.vectors[r.index as usize]),
            Operand::Memory(a) => {
                let address = self.address(a, next);
                if aligned && address & 15 != 0 {
                    return Err(Stop::GeneralProtection);
                }
                self.memory.read_vector(address).map_err(Stop::Fault)
            }
            _ => Err(Stop::Unsupported),
        }
    }
    fn vector_write(
        &mut self,
        operand: Operand,
        next: u64,
        aligned: bool,
        bytes: [u8; 16],
    ) -> Result<(), Stop> {
        match operand {
            Operand::Register(r) => self.cpu.vectors[r.index as usize] = bytes,
            Operand::Memory(a) => {
                let address = self.address(a, next);
                if aligned && address & 15 != 0 {
                    return Err(Stop::GeneralProtection);
                }
                self.memory
                    .write_vector(address, &bytes, &mut self.index)
                    .map_err(Stop::Fault)?;
            }
            _ => return Err(Stop::Unsupported),
        };
        Ok(())
    }
    /// External OS effects must not materialize an earlier operand before a
    /// later operand is known to be permitted. A single access is admitted by
    /// its beginRead/beginWrite operation; multi-access instructions preflight
    /// their complete read/write sets first. REP calls this per element.
    fn preflight(&self, instruction: &Instruction, next: u64) -> Result<(), Stop> {
        use crate::memory::{READ, WRITE};
        let mut accesses = [(0u64, 0usize, 0u8); 4];
        let mut count = 0;
        let mut add = |address, length, access| {
            accesses[count] = (address, length, access);
            count += 1;
        };
        let operand = |o: Operand| {
            if let Operand::Memory(a) = o {
                Some(self.address(a, next))
            } else {
                None
            }
        };
        let width = |w: Width| (w.bits() / 8) as usize;
        macro_rules! op {
            ($o:expr,$w:expr,$a:expr) => {
                if let Some(at) = operand($o) {
                    add(at, width($w), $a)
                }
            };
        }
        macro_rules! vector {
            ($o:expr,$n:expr,$a:expr,$aligned:expr) => {
                if let Some(at) = operand($o) {
                    if $aligned && at & 15 != 0 {
                        return Err(Stop::GeneralProtection);
                    }
                    add(at, $n, $a)
                }
            };
        }
        match *instruction {
            Instruction::Mov(w, a, b) => {
                op!(b, w, READ);
                op!(a, w, WRITE);
            }
            Instruction::Alu(kind, w, a, b) => {
                op!(a, w, READ);
                op!(b, w, READ);
                if writes_destination(kind) {
                    op!(a, w, WRITE);
                }
            }
            Instruction::Exchange(w, a, b) => {
                op!(a, w, READ);
                op!(b, w, READ);
                op!(a, w, WRITE);
                op!(b, w, WRITE);
            }
            Instruction::CompareExchange(w, a, _) | Instruction::ExchangeAdd(w, a, _) => {
                op!(a, w, READ);
                op!(a, w, WRITE);
            }
            Instruction::Extend(_, w, _, _, a)
            | Instruction::Conditional(_, w, _, a)
            | Instruction::BitScan(_, w, _, a)
            | Instruction::WideMultiply(_, w, a)
            | Instruction::Divide(_, w, a) => op!(a, w, READ),
            Instruction::Multiply(w, _, a, b) => {
                op!(a, w, READ);
                op!(b, w, READ);
            }
            Instruction::Set(_, a) => op!(a, Width::Byte, WRITE),
            Instruction::Shift(_, w, a, b) | Instruction::DoubleShift(_, w, a, _, b) => {
                op!(a, w, READ);
                op!(b, Width::Byte, READ);
                op!(a, w, WRITE);
            }
            Instruction::BitTest(kind, w, a, b) => {
                if let Operand::Memory(mut address) = a {
                    let bits = w.bits();
                    let bit = match b {
                        Operand::Register(r) => self.cpu.read(r, w),
                        Operand::Immediate(v) => v & w.mask(),
                        Operand::Memory(_) => return Err(Stop::Unsupported),
                    };
                    let delta = if matches!(b, Operand::Register(_)) {
                        (((bit << (64 - bits)) as i64) >> (64 - bits))
                            .div_euclid(bits as i64)
                            .wrapping_mul((bits / 8) as i64)
                    } else {
                        0
                    };
                    let segment = if address.fs { self.cpu.fs_base } else { 0 };
                    address.fs = false;
                    let mut at = self.address(address, next).wrapping_add(delta as u64);
                    if address.narrow {
                        at = at as u32 as u64;
                    }
                    at = at.wrapping_add(segment);
                    add(at, width(w), READ);
                    if kind != BitOp::Test {
                        add(at, width(w), WRITE);
                    }
                }
            }
            Instruction::VectorLoad(_, o, a) => vector!(o, 16, READ, a),
            Instruction::VectorStore(o, _, a) => vector!(o, 16, WRITE, a),
            Instruction::VectorBinary(_, _, o) => vector!(o, 16, READ, false),
            Instruction::VectorScalar(into, w, _, o) => op!(o, w, if into { READ } else { WRITE }),
            Instruction::SignedIntToDouble(w, _, o) => op!(o, w, READ),
            Instruction::StoreMxcsr(a) => op!(Operand::Memory(a), Width::Dword, WRITE),
            Instruction::CompareDoubles(_, _, o) => op!(o, Width::Qword, READ),
            Instruction::MaxDouble(_, o) => op!(o, Width::Qword, READ),
            Instruction::TruncateDouble(_, _, o) => op!(o, Width::Qword, READ),
            Instruction::NormalScalarMath(_, _, o) => op!(o, Width::Qword, READ),
            Instruction::VectorLow(into, _, o) => {
                op!(o, Width::Qword, if into { READ } else { WRITE })
            }
            Instruction::VectorHalf(store, _, _, o) => {
                op!(o, Width::Qword, if store { WRITE } else { READ })
            }
            Instruction::Call(_) => add(self.cpu.registers[4].wrapping_sub(8), 8, WRITE),
            Instruction::Indirect(call, o) => {
                op!(o, Width::Qword, READ);
                if call {
                    add(self.cpu.registers[4].wrapping_sub(8), 8, WRITE);
                }
            }
            Instruction::Return(_) => add(self.cpu.registers[4], 8, READ),
            Instruction::Push(w, o) => {
                op!(o, w, READ);
                add(
                    self.cpu.registers[4].wrapping_sub(width(w) as u64),
                    width(w),
                    WRITE,
                );
            }
            Instruction::PushFlags(w) => add(
                self.cpu.registers[4].wrapping_sub(width(w) as u64),
                width(w),
                WRITE,
            ),
            Instruction::Pop(w, o) => {
                add(self.cpu.registers[4], width(w), READ);
                if let Operand::Memory(a) = o {
                    add(
                        self.address_with_stack(
                            a,
                            next,
                            Some(self.cpu.registers[4].wrapping_add(width(w) as u64)),
                        ),
                        width(w),
                        WRITE,
                    );
                }
            }
            Instruction::Leave(w) => add(self.cpu.registers[5], width(w), READ),
            Instruction::String {
                op,
                width: w,
                repeat,
                narrow,
                fs,
            } => {
                let mask = if narrow { u32::MAX as u64 } else { u64::MAX };
                if repeat == 0 || self.cpu.registers[1] & mask != 0 {
                    let si = (self.cpu.registers[6] & mask).wrapping_add(if fs {
                        self.cpu.fs_base
                    } else {
                        0
                    });
                    let di = self.cpu.registers[7] & mask;
                    if matches!(op, StringOp::Move | StringOp::Load | StringOp::Compare) {
                        add(si, width(w), READ);
                    }
                    if matches!(op, StringOp::Move | StringOp::Store) {
                        add(di, width(w), WRITE);
                    }
                    if matches!(op, StringOp::Compare | StringOp::Scan) {
                        add(di, width(w), READ);
                    }
                }
            }
            _ => {}
        }
        if count > 1 {
            for &(at, len, access) in &accesses[..count] {
                self.memory.check(at, len, access).map_err(Stop::Fault)?;
            }
        }
        Ok(())
    }
    // Normal RAM already faults at the architectural access. Only an external
    // owner needs a complete permission preflight before its first effect.
    #[cold]
    #[inline(never)]
    fn preflight_external_or_restore(
        &mut self,
        instruction: &Instruction,
        next: u64,
    ) -> Result<(), Stop> {
        if let Err(stop) = self.preflight(instruction, next) {
            if matches!(
                instruction,
                Instruction::String {
                    op: StringOp::Compare | StringOp::Scan,
                    repeat: 1..,
                    ..
                }
            ) {
                if let Some((pc, flags)) = self.repeat_flags.take() {
                    if pc == self.cpu.pc {
                        self.cpu.flags = flags;
                    }
                }
            }
            return Err(stop);
        }
        Ok(())
    }

    // Keep the scalar entry a separate body in the final Wasm too: executing
    // one MOV must not compile every vector/stack/ALU path along with run().
    #[inline(never)]
    pub(crate) fn step(
        &mut self,
        instruction: &Instruction,
        next: u64,
        io: &mut impl Io,
    ) -> Result<Option<Stop>, Stop> {
        if self.memory.is_external() {
            self.preflight_external_or_restore(instruction, next)?;
        }
        match *instruction {
            Instruction::Nop => {}
            Instruction::Mov(Width::Dword, Operand::Register(r), Operand::Immediate(v)) => {
                self.cpu.registers[r.index as usize] = v as u32 as u64;
            }
            Instruction::Lea(Width::Qword, r, a) if a.rip && a.index.is_none() && !a.narrow => {
                self.cpu.registers[r.index as usize] = next.wrapping_add(a.displacement as i64 as u64);
            }
            Instruction::Syscall => return self.step_syscall(next,io),
            _ => {self.cpu.pc = self.step_other(instruction,next)?;return Ok(None);}
        }
        self.cpu.pc=next;
        Ok(None)
    }

    // Every other instruction keeps its original effect and retirement order.
    #[cold] #[inline(never)]
    fn step_other(&mut self,instruction:&Instruction,next:u64)->Result<u64,Stop> {
        let mut destination = next;
        match *instruction {
            Instruction::Nop => {}
            Instruction::Mov(Width::Dword, Operand::Register(r), Operand::Immediate(v)) => {
                self.cpu.registers[r.index as usize] = v as u32 as u64;
            }
            Instruction::Mov(w, Operand::Register(r), src @ (Operand::Register(_) | Operand::Immediate(_))) => {
                RegisterEffect::Move(w, r, RegisterValue::register_or_immediate(src).unwrap())
                    .apply(&mut self.cpu, next);
            }
            Instruction::Mov(w, dst, src) => self.step_move(w, dst, src, next)?,
            Instruction::Lea(Width::Qword, r, a) if a.rip && a.index.is_none() && !a.narrow => {
                // LEA ignores the segment override, as does the general arm.
                self.cpu.registers[r.index as usize] =
                    next.wrapping_add(a.displacement as i64 as u64);
            }
            Instruction::Lea(w, r, a) => self.step_lea(w, r, a, next),
            Instruction::Jump(d) => destination = next.wrapping_add(d as u64),
            Instruction::Branch(cc, displacement) => {
                destination = RegisterEffect::Branch { cc, displacement }.apply(&mut self.cpu, next).unwrap_or(next);
            }
            Instruction::Alu(op, w, Operand::Register(dst), src @ (Operand::Register(_) | Operand::Immediate(_))) => {
                RegisterEffect::Arithmetic(op, w, dst, RegisterValue::register_or_immediate(src).unwrap())
                    .apply(&mut self.cpu, next);
            }
            Instruction::Alu(op, w, dst, src) => self.step_alu(op, w, dst, src, next)?,
            Instruction::Syscall => unreachable!("syscall exits through step"),
            Instruction::VectorHalf(..)
            | Instruction::VectorSelect(..)
            | Instruction::VectorShift(..)
            | Instruction::VectorShuffle(..)
            | Instruction::SignedIntToDouble(..)
            | Instruction::StoreMxcsr(..)
            | Instruction::CompareDoubles(..)
            | Instruction::MaxDouble(..)
            | Instruction::TruncateDouble(..)
            | Instruction::NormalScalarMath(..)
            | Instruction::VectorLoad(..)
            | Instruction::VectorStore(..)
            | Instruction::VectorLow(..)
            | Instruction::VectorScalar(..)
            | Instruction::VectorBinary(..)
            | Instruction::VectorMask(..) => self.step_vector(instruction, next)?,
            Instruction::Call(..)
            | Instruction::Indirect(..)
            | Instruction::Return(..)
            | Instruction::Push(..)
            | Instruction::Pop(..)
            | Instruction::PushFlags(..)
            | Instruction::Leave(..) => destination = self.step_stack_ctrl(instruction, next)?,
            Instruction::BitTest(..)
            | Instruction::Direction(..)
            | Instruction::String { .. }
            | Instruction::Carry(..)
            | Instruction::ComplementCarry
            | Instruction::Exchange(..)
            | Instruction::CompareExchange(..)
            | Instruction::ExchangeAdd(..)
            | Instruction::Extend(..)
            | Instruction::Conditional(..)
            | Instruction::Set(..)
            | Instruction::Multiply(..)
            | Instruction::WideMultiply(..)
            | Instruction::Divide(..)
            | Instruction::ExtendHigh(..)
            | Instruction::BitScan(..)
            | Instruction::DoubleShift(..)
            | Instruction::Shift(..) => destination = self.step_scalar_rest(instruction, next)?,
        }
        Ok(destination)
    }

    #[inline(never)]
    fn step_move(&mut self, w: Width, dst: Operand, src: Operand, next: u64) -> Result<(), Stop> {
        let v = self.read(src, w, next)?;
        self.write(dst, w, next, v)
    }

    #[inline(never)]
    fn step_lea(&mut self, w: Width, r: Register, mut a: Address, next: u64) {
        a.fs = false;
        let v = self.address(a, next);
        self.cpu.write(r, w, v);
    }

    #[inline(never)]
    fn step_alu(
        &mut self,
        op: Alu,
        w: Width,
        dst: Operand,
        src: Operand,
        next: u64,
    ) -> Result<(), Stop> {
        let a = self.read(dst, w, next)?;
        let b = self.read(src, w, next)?;
        let old = self.cpu.flags;
        let value = self.cpu.arithmetic(op, w, a, b);
        if writes_destination(op) {
            if let Err(e) = self.write(dst, w, next, value) {
                self.cpu.flags = old;
                return Err(e);
            }
        }
        Ok(())
    }

    #[inline(never)]
    pub(crate) fn step_syscall(&mut self, next: u64, io: &mut impl Io) -> Result<Option<Stop>, Stop> {
        self.hot.leave();
        if self.external_calls {
            return self.step_external_syscall(next);
        }
        match self
            .process
            .syscall(&mut self.cpu, &mut self.memory, &mut self.index, io)
        {
            crate::process::syscalls::SyscallOutcome::Value(v) => self.cpu.registers[0] = v as u64,
            crate::process::syscalls::SyscallOutcome::Exit(code) => {
                self.cpu.registers[1] = next;
                self.cpu.registers[11] = self.cpu.flags;
                self.cpu.pc = next;
                return Ok(Some(Stop::Exit(code)));
            }
            crate::process::syscalls::SyscallOutcome::Unsupported => return Err(Stop::Unsupported),
            crate::process::syscalls::SyscallOutcome::Capacity => return Err(Stop::Capacity),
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

    #[cold]
    #[inline(never)]
    fn step_vector(&mut self, instruction: &Instruction, next: u64) -> Result<(), Stop> {
        match *instruction {
            Instruction::VectorHalf(store, high, register, operand) => {
                let half = if high { 8 } else { 0 };
                if store {
                    let Operand::Memory(address) = operand else {
                        return Err(Stop::Unsupported);
                    };
                    let bytes: [u8; 8] = self.cpu.vectors[register as usize][half..half + 8]
                        .try_into()
                        .unwrap();
                    self.memory
                        .write_block(self.address(address, next), &bytes, &mut self.index)
                        .map_err(Stop::Fault)?;
                } else {
                    let bytes: [u8; 8] = match operand {
                        Operand::Register(r) => {
                            let from = if high { 0 } else { 8 };
                            self.cpu.vectors[r.index as usize][from..from + 8]
                                .try_into()
                                .unwrap()
                        }
                        Operand::Memory(a) => self
                            .memory
                            .read(self.address(a, next), 8)
                            .map_err(Stop::Fault)?
                            .to_le_bytes(),
                        _ => return Err(Stop::Unsupported),
                    };
                    self.cpu.vectors[register as usize][half..half + 8].copy_from_slice(&bytes);
                }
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
            Instruction::VectorShift(kind, width, reg, count) => {
                let input = self.cpu.vectors[reg as usize];
                let mut out = [0; 16];
                let width = width as usize;
                if width == 16 {
                    let count = (count as usize).min(16);
                    if kind == Shift::Left {
                        out[count..].copy_from_slice(&input[..16 - count]);
                    } else {
                        out[..16 - count].copy_from_slice(&input[count..]);
                    }
                } else {
                    let bits = (width * 8) as u32;
                    for at in (0..16).step_by(width) {
                        let mut bytes = [0; 8];
                        bytes[..width].copy_from_slice(&input[at..at + width]);
                        let value = u64::from_le_bytes(bytes);
                        let result = if kind == Shift::Arithmetic {
                            let signed = ((value << (64 - bits)) as i64) >> (64 - bits);
                            (signed >> (count as u32).min(bits - 1)) as u64
                        } else if count as u32 >= bits {
                            0
                        } else if kind == Shift::Left {
                            value << count
                        } else {
                            value >> count
                        };
                        out[at..at + width].copy_from_slice(&result.to_le_bytes()[..width]);
                    }
                }
                self.cpu.vectors[reg as usize] = out;
            }
            Instruction::VectorShuffle(lane, dst, src, control) => {
                let input = self.cpu.vectors[src as usize];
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
                    crate::cpu::scalar::signed_to_f64_bits(v, self.cpu.mxcsr >> 13 & 3);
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
                    crate::cpu::scalar::compare_scalar_doubles(a, b, signaling, self.cpu.mxcsr)
                        .ok_or(Stop::Unsupported)?;
                self.cpu.flags = (self.cpu.flags & !crate::cpu::ARITHMETIC) | flags;
                self.cpu.mxcsr = csr;
            }
            Instruction::MaxDouble(dst, source) => {
                let a = u64::from_le_bytes(self.cpu.vectors[dst as usize][..8].try_into().unwrap());
                let b = self.scalar_qword(source, next)?;
                // Ordered comparison sets no CPU flags here. On equality
                // (including opposite signed zeros), or NaN, use raw source
                // bits, even for an SNaN; unlike the host max primitive.
                let (flags, csr) =
                    crate::cpu::scalar::compare_scalar_doubles(a, b, true, self.cpu.mxcsr)
                        .ok_or(Stop::Unsupported)?;
                let bits = if flags == 0 { a } else { b };
                self.cpu.vectors[dst as usize][..8].copy_from_slice(&bits.to_le_bytes());
                self.cpu.mxcsr = csr;
            }
            Instruction::TruncateDouble(width, dst, source) => {
                let bits = self.scalar_qword(source, next)?;
                let (out, status) = crate::cpu::scalar::truncate_double(bits, width.bits())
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
                    crate::cpu::scalar::normal_scalar_math(a, b, op, (self.cpu.mxcsr >> 13) & 3)
                        .ok_or(Stop::Unsupported)?;
                if inexact && self.cpu.mxcsr & (1 << 12) == 0 {
                    return Err(Stop::Unsupported);
                }
                if inexact {
                    self.cpu.mxcsr |= 1 << 5;
                }
                self.cpu.vectors[dst as usize][..8].copy_from_slice(&bits.to_le_bytes());
            }
            Instruction::VectorLoad(r, o, aligned) => {
                let value = self.vector_read(o, next, aligned)?;
                self.cpu.vectors[r as usize] = value;
            }
            Instruction::VectorStore(o, r, aligned) => {
                self.vector_write(o, next, aligned, self.cpu.vectors[r as usize])?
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
                            .write(self.address(a, next), 8, v, &mut self.index)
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
            Instruction::VectorBinary(op, r, o) => {
                let a = self.cpu.vectors[r as usize];
                let b = self.vector_read(o, next, false)?;
                let mut out = [0; 16];
                match op {
                    VectorOp::Xor | VectorOp::And | VectorOp::AndNot | VectorOp::Or => {
                        for i in 0..16 {
                            out[i] = match op {
                                VectorOp::Xor => a[i] ^ b[i],
                                VectorOp::And => a[i] & b[i],
                                VectorOp::AndNot => !a[i] & b[i],
                                _ => a[i] | b[i],
                            };
                        }
                    }
                    VectorOp::UnpackLow(n) | VectorOp::UnpackHigh(n) => {
                        let n = n as usize;
                        let base = if matches!(op, VectorOp::UnpackHigh(_)) {
                            8
                        } else {
                            0
                        };
                        for i in 0..8 / n {
                            out[2 * i * n..(2 * i + 1) * n]
                                .copy_from_slice(&a[base + i * n..base + (i + 1) * n]);
                            out[(2 * i + 1) * n..(2 * i + 2) * n]
                                .copy_from_slice(&b[base + i * n..base + (i + 1) * n]);
                        }
                    }
                    VectorOp::Equal(n)
                    | VectorOp::Greater(n)
                    | VectorOp::Add(n)
                    | VectorOp::Sub(n) => {
                        let n = n as usize;
                        for i in (0..16).step_by(n) {
                            let mut av = [0; 8];
                            let mut bv = [0; 8];
                            av[..n].copy_from_slice(&a[i..i + n]);
                            bv[..n].copy_from_slice(&b[i..i + n]);
                            let av = u64::from_le_bytes(av);
                            let bv = u64::from_le_bytes(bv);
                            let value = match op {
                                VectorOp::Equal(_) => {
                                    if av == bv {
                                        u64::MAX
                                    } else {
                                        0
                                    }
                                }
                                VectorOp::Greater(_) => {
                                    if ((av << (64 - 8 * n)) as i64) > ((bv << (64 - 8 * n)) as i64)
                                    {
                                        u64::MAX
                                    } else {
                                        0
                                    }
                                }
                                VectorOp::Add(_) => av.wrapping_add(bv),
                                _ => av.wrapping_sub(bv),
                            };
                            out[i..i + n].copy_from_slice(&value.to_le_bytes()[..n]);
                        }
                    }
                }
                self.cpu.vectors[r as usize] = out;
            }
            Instruction::VectorMask(r, v) => {
                let mask = self.cpu.vectors[v as usize]
                    .iter()
                    .enumerate()
                    .fold(0u64, |a, (i, b)| a | (((b >> 7) as u64) << i));
                self.cpu.write(r, Width::Dword, mask);
            }

            _ => unreachable!("instruction class selected by step"),
        }
        Ok(())
    }

    #[cold]
    #[inline(never)]
    fn step_scalar_rest(&mut self, instruction: &Instruction, next: u64) -> Result<u64, Stop> {
        let mut destination = next;
        match *instruction {
            Instruction::BitTest(op, width, operand, bit_operand) => {
                let bits = width.bits();
                let bit_value = self.read(bit_operand, width, next)?;
                let bit = (bit_value & (bits as u64 - 1)) as u32;
                let memory_address = if let Operand::Memory(mut address) = operand {
                    let offset = if matches!(bit_operand, Operand::Register(_)) {
                        let signed = ((bit_value << (64 - bits)) as i64) >> (64 - bits);
                        signed
                            .div_euclid(bits as i64)
                            .wrapping_mul((bits / 8) as i64)
                    } else {
                        0
                    };
                    let segment = if address.fs { self.cpu.fs_base } else { 0 };
                    address.fs = false;
                    let mut at = self.address(address, next).wrapping_add(offset as u64);
                    if address.narrow {
                        at = at as u32 as u64;
                    }
                    Some(at.wrapping_add(segment))
                } else {
                    None
                };
                let old = if let Some(at) = memory_address {
                    self.memory
                        .read(at, (bits / 8) as usize)
                        .map_err(Stop::Fault)?
                } else {
                    self.read(operand, width, next)?
                };
                let mask = 1u64 << bit;
                if op != BitOp::Test {
                    let value = match op {
                        BitOp::Set => old | mask,
                        BitOp::Reset => old & !mask,
                        BitOp::Complement => old ^ mask,
                        BitOp::Test => unreachable!(),
                    };
                    if let Some(at) = memory_address {
                        self.memory
                            .write(at, (bits / 8) as usize, value, &mut self.index)
                            .map_err(Stop::Fault)?;
                    } else {
                        self.write(operand, width, next, value)?;
                    }
                }
                self.cpu.flags = (self.cpu.flags & !crate::cpu::CF) | u64::from(old & mask != 0);
            }
            Instruction::Direction(on) => {
                self.cpu.flags = (self.cpu.flags & !(1 << 10)) | ((on as u64) << 10)
            }
            Instruction::String {
                op,
                width,
                repeat,
                narrow,
                fs,
            } => {
                let compare_repeat =
                    repeat != 0 && matches!(op, StringOp::Compare | StringOp::Scan);
                if compare_repeat && self.repeat_flags.is_none_or(|(pc, _)| pc != self.cpu.pc) {
                    self.repeat_flags = Some((self.cpu.pc, self.cpu.flags));
                }
                match self.string_step(op, width, repeat, narrow, fs) {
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
            Instruction::ComplementCarry => self.cpu.flags ^= crate::cpu::CF,
            Instruction::Carry(on) => self.cpu.flags = (self.cpu.flags & !1) | u64::from(on),
            Instruction::Exchange(w, a, b) => {
                let av = self.read(a, w, next)?;
                let bv = self.read(b, w, next)?;
                self.write(a, w, next, bv)?;
                self.write(b, w, next, av)?;
            }
            Instruction::CompareExchange(w, dst, src) => {
                let old = self.read(dst, w, next)?;
                let from = self.cpu.read(src, w);
                let acc = Register {
                    index: 0,
                    high: false,
                };
                let expected = self.cpu.read(acc, w);
                let flags = self.cpu.flags;
                self.cpu.arithmetic(Alu::Compare, w, expected, old);
                // A failed comparison still writes back to memory. Writing
                // back a register would wrongly clear its upper half at 32 bits.
                let matched = expected == old;
                if matched || !matches!(dst, Operand::Register(_)) {
                    if let Err(e) = self.write(dst, w, next, if matched { from } else { old }) {
                        self.cpu.flags = flags;
                        return Err(e);
                    }
                }
                if !matched {
                    self.cpu.write(acc, w, old);
                }
            }
            Instruction::ExchangeAdd(w, dst, src) => {
                let old = self.read(dst, w, next)?;
                let from = self.cpu.read(src, w);
                let flags = self.cpu.flags;
                let value = self.cpu.arithmetic(Alu::Add, w, old, from);
                if matches!(dst, Operand::Memory(_)) {
                    if let Err(e) = self.write(dst, w, next, value) {
                        self.cpu.flags = flags;
                        return Err(e);
                    }
                    self.cpu.write(src, w, old);
                } else {
                    self.cpu.write(src, w, old);
                    self.write(dst, w, next, value)?;
                }
            }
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
                    RegisterEffect::Product(w, r, a, b).apply(&mut self.cpu, next);
                } else {
                    let a = self.read(a, w, next)?;
                    let b = self.read(b, w, next)?;
                    self.cpu.write_signed_product(r, w, a, b);
                }
            }
            Instruction::WideMultiply(signed, w, src) => {
                let b = self.read(src, w, next)?;
                let a = self.cpu.registers[0] & w.mask();
                let bits = w.bits();
                let ext = |v: u64| (((v << (64 - bits)) as i64) >> (64 - bits)) as i128;
                let product = if signed {
                    (ext(a) * ext(b)) as u128
                } else {
                    a as u128 * b as u128
                };
                let low = product as u64 & w.mask();
                let high = (product >> bits) as u64 & w.mask();
                let overflow = if signed {
                    product as i128 != ext(low)
                } else {
                    high != 0
                };
                self.cpu.flags = (self.cpu.flags & !(crate::cpu::CF | crate::cpu::OF))
                    | if overflow {
                        crate::cpu::CF | crate::cpu::OF
                    } else {
                        0
                    };
                if w == Width::Byte {
                    self.cpu.write(
                        Register {
                            index: 0,
                            high: false,
                        },
                        Width::Word,
                        product as u64,
                    );
                } else {
                    self.cpu.write(
                        Register {
                            index: 0,
                            high: false,
                        },
                        w,
                        low,
                    );
                    self.cpu.write(
                        Register {
                            index: 2,
                            high: false,
                        },
                        w,
                        high,
                    );
                }
            }
            Instruction::Divide(signed, w, src) => {
                let b = self.read(src, w, next)?;
                let bits = w.bits();
                let low = self.cpu.registers[0] & w.mask();
                let high = if w == Width::Byte {
                    (self.cpu.registers[0] >> 8) & 255
                } else {
                    self.cpu.registers[2] & w.mask()
                };
                let dividend = ((high as u128) << bits) | low as u128;
                let (q, rem) = if signed {
                    let dividend = ((dividend << (128 - 2 * bits)) as i128) >> (128 - 2 * bits);
                    let divisor = (((b << (64 - bits)) as i64) >> (64 - bits)) as i128;
                    let q = dividend.checked_div(divisor).ok_or(Stop::DivideError)?;
                    let rem = dividend.checked_rem(divisor).ok_or(Stop::DivideError)?;
                    if q < -(1i128 << (bits - 1)) || q >= (1i128 << (bits - 1)) {
                        return Err(Stop::DivideError);
                    }
                    (q as u64, rem as u64)
                } else {
                    if b == 0 {
                        return Err(Stop::DivideError);
                    }
                    let q = dividend / b as u128;
                    if q > w.mask() as u128 {
                        return Err(Stop::DivideError);
                    }
                    (q as u64, (dividend % b as u128) as u64)
                };
                if w == Width::Byte {
                    self.cpu.write(
                        Register {
                            index: 0,
                            high: false,
                        },
                        Width::Word,
                        (q & 255) | ((rem & 255) << 8),
                    );
                } else {
                    self.cpu.write(
                        Register {
                            index: 0,
                            high: false,
                        },
                        w,
                        q,
                    );
                    self.cpu.write(
                        Register {
                            index: 2,
                            high: false,
                        },
                        w,
                        rem,
                    );
                }
            }
            Instruction::ExtendHigh(w) => {
                let value = self.cpu.registers[0] & w.mask();
                self.cpu.write(
                    crate::x86::Register {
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
            Instruction::BitScan(reverse, w, dst, src) => {
                let value = self.read(src, w, next)?;
                if value == 0 {
                    self.cpu.flags |= crate::cpu::ZF;
                    // x86 leaves the zero-source result undefined. Retain the selected
                    // lane and apply the normal zero extension for a dword destination.
                    if w == Width::Dword {
                        let lane = self.cpu.read(dst, w);
                        self.cpu.write(dst, w, lane);
                    }
                } else {
                    self.cpu.flags &= !crate::cpu::ZF;
                    self.cpu.write(
                        dst,
                        w,
                        if reverse {
                            63 - value.leading_zeros()
                        } else {
                            value.trailing_zeros()
                        } as u64,
                    );
                }
            }
            Instruction::DoubleShift(right, w, dst, src, count) => {
                let a = self.read(dst, w, next)?;
                let b = self.cpu.read(src, w);
                let count = self.read(count, Width::Byte, next)?;
                let flags = self.cpu.flags;
                let value = self
                    .cpu
                    .double_shift(right, w, a, b, count)
                    .ok_or(Stop::Unsupported)?;
                if let Err(stop) = self.write(dst, w, next, value) {
                    self.cpu.flags = flags;
                    return Err(stop);
                }
            }
            Instruction::Shift(op, w, dst, count) => {
                let a = self.read(dst, w, next)?;
                let n = self.read(count, Width::Byte, next)?;
                let flags = self.cpu.flags;
                let value = self.cpu.shift(op, w, a, n);
                if let Err(e) = self.write(dst, w, next, value) {
                    self.cpu.flags = flags;
                    return Err(e);
                }
            }
            _ => unreachable!("instruction class selected by step"),
        }
        Ok(destination)
    }

    #[inline(never)]
    fn step_stack_ctrl(&mut self, instruction: &Instruction, next: u64) -> Result<u64, Stop> {
        let mut destination = next;
        match *instruction {
            Instruction::Call(d) => {
                self.push(next, Width::Qword)?;
                destination = next.wrapping_add(d as u64);
                self.hot.leave();
            }
            Instruction::Indirect(call, operand) => {
                let target = self.read(operand, Width::Qword, next)?;
                if call {
                    self.push(next, Width::Qword)?;
                }
                destination = target;
                self.hot.leave();
            }
            Instruction::Return(extra) => {
                let sp = self.cpu.registers[4];
                let target = self.memory.read(sp, 8).map_err(Stop::Fault)?;
                self.cpu.registers[4] = sp.wrapping_add(8 + extra as u64);
                destination = target;
                self.hot.leave();
            }
            Instruction::Push(Width::Qword, Operand::Memory(a)) => {
                let source = self.address(a, next);
                let sp = self.cpu.registers[4].wrapping_sub(8);
                self.memory
                    .stack_word(source, sp, self.static_process, &mut self.index)
                    .map_err(Stop::Fault)?;
                self.cpu.registers[4] = sp;
            }
            Instruction::Pop(Width::Qword, Operand::Memory(a)) => {
                let old = self.cpu.registers[4];
                let advanced = old.wrapping_add(8);
                let destination = self.address_with_stack(a, next, Some(advanced));
                self.memory
                    .stack_word(old, destination, self.static_process, &mut self.index)
                    .map_err(Stop::Fault)?;
                self.cpu.registers[4] = advanced;
            }
            Instruction::Push(w, o) => {
                let v = self.read(o, w, next)?;
                self.push(v, w)?;
            }
            Instruction::Pop(w, o) => {
                let old = self.cpu.registers[4];
                let bytes = (w.bits() / 8) as usize;
                let v = self.memory.read(old, bytes).map_err(Stop::Fault)?;
                self.cpu.registers[4] = old.wrapping_add(bytes as u64);
                if let Err(e) = self.write(o, w, next, v) {
                    self.cpu.registers[4] = old;
                    return Err(e);
                }
            }
            Instruction::PushFlags(w) => {
                self.push(self.cpu.flags & !0x30000, w)?;
            }
            Instruction::Leave(w) => {
                let sp = self.cpu.registers[5];
                let bytes = (w.bits() / 8) as usize;
                let v = self.memory.read(sp, bytes).map_err(Stop::Fault)?;
                self.cpu.registers[4] = sp.wrapping_add(bytes as u64);
                self.cpu.write(
                    crate::x86::Register {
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
