//! Architectural effects which need more than GPRs and the memory interface.
use super::Board;
use crate::{
    exec::{Engine, Environment, Stop},
    arch::x86::decode::{System, Width},
};

const PE: u64 = 1;
const PG: u64 = 1 << 31;
const PAE: u64 = 1 << 5;
const LME: u64 = 1 << 8;
const LMA: u64 = 1 << 10;
const IF: u64 = 1 << 9;

impl Board {
    pub(crate) fn cpuid(cpu: &mut crate::arch::x86::Cpu, leaf: u32) {
        let [a, b, c, d] = identify(leaf);
        cpu.registers[..4].copy_from_slice(&[a.into(), c.into(), d.into(), b.into()]);
    }

    pub(crate) fn msr(&mut self, cpu: &mut crate::arch::x86::Cpu, key: u32, write: bool, value: u64) -> Result<u64, Stop> {
        let mut s = self.ram.0.borrow_mut();
        if s.user { return Err(Stop::GeneralProtection); }
        // Platform ID zero and no microcode update installed.
        // The BIOS signature register permits clearing only.
        let mut fixed = 0;
        // Repeated word moves are page-batched. No ERMS/FSRM hint
        // for byte moves, whose per-element budgets are much larger.
        let mut misc_enable = 1;
        let mut feature_control = 1; // Locked, no VMX or SMX.
        let slot = match key {
            0x3a if !write => &mut feature_control,
            0x3a => return Err(Stop::GeneralProtection),
            0x17 if !write => &mut fixed,
            0x8b if !write || value == 0 => &mut fixed,
            0x17 | 0x8b => return Err(Stop::GeneralProtection),
            0x174..=0x176 => &mut self.sysenter[(key - 0x174) as usize],
            0xc0000083 => &mut self.cstar,
            0xc0000080 => &mut s.efer,
            0xc0000081 => &mut self.star,
            0xc0000082 => &mut self.lstar,
            0xc0000084 => &mut self.mask,
            0xc0000100 => &mut cpu.fs_base,
            0xc0000101 => &mut cpu.gs_base,
            0xc0000102 => &mut cpu.kernel_gs,
            0x1a0 if !write => &mut misc_enable,
            // The virtual CPU has a closed register file. Probing an
            // absent MSR raises #GP(0) through the active guest IDT.
            _ => return Err(Stop::GeneralProtection),
        };
        if write {
            if key == 0xc0000080 {
                if value & !0xd01 != 0
                    || (value ^ *slot) & LMA != 0
                    || (*slot & LMA != 0 && value & LME == 0)
                {
                    return Err(Stop::GeneralProtection);
                }
            }
            if matches!(key, 0x175 | 0x176 | 0xc0000082 | 0xc0000083 | 0xc0000100..=0xc0000102)
                && !matches!(value >> 47, 0 | 0x1ffff)
            {
                return Err(Stop::GeneralProtection);
            }
            *slot = if key == 0x174 { value & 65535 } else { value };
            if key == 0xc0000080 {
                s.invalidate();
            }
            Ok(0)
        } else {
            Ok(*slot)
        }
    }

    pub(crate) fn enable_interrupts(&mut self, flags: u64, now: u64) -> Result<u64, Stop> {
        if self.ram.0.borrow().user { return Err(Stop::GeneralProtection); }
        if flags & IF == 0 { self.inhibit_until = now + 1; }
        Ok(flags | IF)
    }

    pub(crate) fn user(&self) -> bool { self.ram.0.borrow().user }

    /// FXSAVE and FXRSTOR, for the interpreter and compiled code alike.
    pub(crate) fn fx_state(
        &mut self, cpu: &mut crate::arch::x86::Cpu, memory: &mut crate::mem::Memory,
        index: &mut crate::mem::index::SpanIndex, at: u64, restore: bool,
    ) -> Result<(), Stop> {
        if at & 15 != 0 {
            return Err(Stop::GeneralProtection);
        }
        if self.ram.0.borrow().cr[0] & 12 != 0 {
            return Err(Stop::Unsupported);
        }
        let n = if self.long { 16 } else { 8 };
        if restore {
            let data = memory.block::<512>(at).map_err(Stop::Fault)?;
            let mxcsr = u32::from_le_bytes(data[24..28].try_into().unwrap());
            if mxcsr > 65535 {
                return Err(Stop::GeneralProtection);
            }
            let control = u16::from_le_bytes([data[0], data[1]]);
            let status = u16::from_le_bytes([data[2], data[3]]);
            self.x87 = (control, status);
            cpu.fp_tags = data[4];
            let top = usize::from(status >> 11 & 7);
            for (i, bytes) in data[32..160].chunks_exact(16).enumerate() {
                cpu.fp[(top + i) & 7].copy_from_slice(&bytes[..10]);
            }
            cpu.mxcsr = mxcsr;
            for (reg, bytes) in cpu.vectors[..n].iter_mut().zip(data[160..].chunks_exact(16)) {
                reg.copy_from_slice(bytes);
            }
        } else {
            let (control, status) = self.x87;
            let mut data = [0; 464]; // The final 48 bytes belong to software.
            data[..2].copy_from_slice(&control.to_le_bytes());
            data[2..4].copy_from_slice(&status.to_le_bytes());
            data[4] = cpu.fp_tags;
            let top = usize::from(status >> 11 & 7);
            for (i, bytes) in data[32..160].chunks_exact_mut(16).enumerate() {
                bytes[..10].copy_from_slice(&cpu.fp[(top + i) & 7]);
            }
            data[24..28].copy_from_slice(&cpu.mxcsr.to_le_bytes());
            data[28..32].copy_from_slice(&0xffffu32.to_le_bytes());
            for (bytes, reg) in data[160..].chunks_exact_mut(16).zip(&cpu.vectors[..n]) {
                bytes.copy_from_slice(reg);
            }
            memory.write_bytes(at, &data, index).map_err(Stop::Fault)?;
        }
        Ok(())
    }

    pub(crate) fn swap_gs(&mut self, cpu: &mut crate::arch::x86::Cpu) -> Result<(), Stop> {
        if self.ram.0.borrow().user { return Err(Stop::GeneralProtection); }
        std::mem::swap(&mut cpu.gs_base, &mut cpu.kernel_gs);
        Ok(())
    }

    pub(super) fn descriptor(
        &self, memory: &mut crate::mem::Memory, index: &mut crate::mem::index::SpanIndex,
        selector: u16, code: bool, ring: u16,
    ) -> Result<bool, Stop> {
        let (base, limit) = self.gdtr;
        if selector < 8 || selector & 7 != ring || selector | 7 > limit {
            return Err(Stop::GeneralProtection);
        }
        let at = base.checked_add((selector & !7) as u64).ok_or(Stop::GeneralProtection)?;
        let raw = memory.read(at, 8).map_err(Stop::Fault)?;
        let access = (raw >> 40) as u8;
        let long = raw & (1 << 53) != 0;
        let default32 = raw & (1 << 54) != 0;
        if access & 0xf0 != (0x90 | (ring as u8) << 5) || (access & 8 != 0) != code || (!code && access & 2 == 0) {
            return Err(Stop::GeneralProtection);
        }
        if code && (long == default32 || (long && self.ram.0.borrow().efer & LMA == 0)) {
            return Err(Stop::GeneralProtection);
        }
        // Only flat descriptors are supported outside 64-bit code.
        if !long
            && !self.long
            && (raw & 0xff00_00ff_ffff_0000 != 0 || raw & 0x008f_0000_0000_ffff != 0x008f_0000_0000_ffff)
        {
            return Err(Stop::Unsupported);
        }
        if access & 1 == 0 {
            memory.write(at + 5, 1, (access | 1) as u64, index).map_err(Stop::Fault)?;
        }
        Ok(long)
    }

    /// Check SCE and the complete target before switching the address-space view.
    pub(crate) fn enter_kernel(&mut self, flags: u64) -> Result<(u64, u64), Stop> {
        if !self.long || self.ram.0.borrow().efer & 1 == 0 {
            return Err(Stop::Unsupported);
        }
        let target = self.lstar;
        if !matches!(target >> 47, 0 | 0x1ffff) {
            return Err(Stop::GeneralProtection);
        }
        let cs = (self.star >> 32) as u16 & !3;
        self.selectors[1] = cs;
        self.selectors[2] = cs.wrapping_add(8);
        let mut s = self.ram.0.borrow_mut();
        s.set_user(false);
        Ok((target, (flags & !self.mask & !0x10000) | 2))
    }

    /// Validate both privilege and the target before committing a return.
    pub(crate) fn sysret(&mut self, pc: u64, flags: u64) -> Result<(u64, u64), Stop> {
        if self.ram.0.borrow().user { return Err(Stop::GeneralProtection); }
        if !self.long || self.ram.0.borrow().efer & 1 == 0 {
            return Err(Stop::Unsupported);
        }
        if !matches!(pc >> 47, 0 | 0x1ffff) {
            return Err(Stop::GeneralProtection);
        }
        let base = (self.star >> 48) as u16;
        self.selectors[1] = base.wrapping_add(16) | 3;
        self.selectors[2] = base.wrapping_add(8) | 3;
        self.ram.0.borrow_mut().set_user(true);
        Ok((pc, (flags & 0x3c7fd5) | 2))
    }

    /// One input word and the live flags. Check privilege before touching
    /// the translation state, regardless of which executor reached the op.
    pub(crate) fn control_value(
        &self, op: System, memory: &crate::mem::Memory, input: u64, flags: u64,
    ) -> Result<(u64, u64), Stop> {
        let user = self.ram.0.borrow().user;
        match op {
            System::ReadSegment(index, ..) => Ok((self.selectors[index as usize].into(), flags)),
            System::Interrupt(false) | System::Invalidate(_) | System::Control(..) if user =>
                Err(Stop::GeneralProtection),
            System::Interrupt(false) => Ok((input, flags & !IF)),
            System::Invalidate(_) => {
                self.ram.0.borrow_mut().invalidate_address(input);
                Ok((0, flags))
            }
            System::Control(write, 3, _) => {
                let mut space = self.ram.0.borrow_mut();
                if write { space.reload_root(input); }
                Ok((space.cr[3], flags))
            }
            System::VerifySegment(write, _) => {
                // Fetch the selector at the caller's privilege. An inaccessible
                // selector clears ZF. Only the implicit GDT load is privileged.
                let sel = input as u16;
                let (base, limit) = self.gdtr;
                let ok = if sel < 8 || sel & 4 != 0 || sel | 7 > limit {
                    false // LLDT supports only the null LDT.
                } else {
                    let at = base.checked_add((sel & !7) as u64).ok_or(Stop::GeneralProtection)?;
                    self.ram.0.borrow_mut().set_user(false);
                    let desc = memory.read(at, 8);
                    self.ram.0.borrow_mut().set_user(user);
                    let raw = desc.map_err(|mut f| {
                        if user { f.access |= super::SUPERVISOR; }
                        Stop::Fault(f)
                    })?;
                    let access = (raw >> 40) as u8;
                    let code = access & 8 != 0;
                    let visible = (code && access & 4 != 0)
                        || (access >> 5) & 3 >= (sel as u8 & 3).max(if user { 3 } else { 0 });
                    access & 16 != 0 && visible
                        && if write { !code && access & 2 != 0 } else { !code || access & 2 != 0 }
                };
                Ok((0, (flags & !crate::arch::x86::ZF) | if ok { crate::arch::x86::ZF } else { 0 }))
            }
            System::PopFlags(w) => {
                let sp = input;
                let n = w.bits() as usize / 8;
                let f = memory.read(sp, n).map_err(Stop::Fault)?;
                let writable = (if user { 0x244dd5 } else { 0x257fd5 }) & w.mask();
                let next = ((flags & !writable) | (f & writable) | 2) & !0x10000;
                let mask = if self.long { u64::MAX } else { u32::MAX as u64 };
                Ok((sp.wrapping_add(n as u64) & mask, next))
            }
            _ => Err(Stop::Unsupported),
        }
    }

    fn write_control(&mut self, reg: u8, value: u64) -> Result<(), Stop> {
        let mut s = self.ram.0.borrow_mut();
        match reg {
            0 => {
                if value & PE == 0
                    || (value & PG != 0 && (s.cr[4] & PAE == 0 || s.efer & LME == 0))
                    || (self.long && value & PG == 0)
                {
                    return Err(Stop::Unsupported);
                }
                if value & PG != 0 {
                    s.efer |= LMA;
                } else {
                    s.efer &= !LMA;
                }
            }
            4 => {
                if value & (1 << 12) != 0 {
                    return Err(Stop::Unsupported);
                }
                if s.efer & LMA != 0 && value & PAE == 0 {
                    return Err(Stop::GeneralProtection);
                }
            }
            8 if self.long && value <= 15 => {}
            _ => return Err(Stop::Unsupported),
        }
        s.cr[reg as usize] = value;
        if matches!(reg, 0 | 4) { s.invalidate(); }
        Ok(())
    }
}

// Fixed single-core x86-64 guest model. These are architectural feature
// groups of the target, not a claim of complete emulator coverage. Unknown
// operations always stop, even for an advertised instruction family.
fn identify(leaf: u32) -> [u32; 4] {
    const FPU: u32 = 1;
    const TSC: u32 = 1 << 4;
    const MSR: u32 = 1 << 5;
    const PAE: u32 = 1 << 6;
    const CX8: u32 = 1 << 8;
    const CMOV: u32 = 1 << 15;
    const MMX: u32 = 1 << 23;
    const FXSR: u32 = 1 << 24;
    const SSE: u32 = 1 << 25;
    const SSE2: u32 = 1 << 26;
    const BASE: u32 = FPU | TSC | MSR | PAE | CX8 | CMOV;
    match leaf {
        0 => [0x16, u32::from_le_bytes(*b"Genu"), u32::from_le_bytes(*b"ntel"), u32::from_le_bytes(*b"ineI")],
        1 => [0x000006f6, 1 << 16, 0, BASE | MMX | FXSR | SSE | SSE2],
        // One virtual tick per cycle. Leaf 15 supplies the exact ratio
        // and reference clock in Hz, leaf 16 reports whole MHz.
        0x15 => [1, 1, super::timer::HZ as u32, 0],
        0x16 => {
            let mhz = (super::timer::HZ / 1_000_000) as u32;
            [mhz, mhz, 0, 0]
        }
        0x80000000 => [0x80000008, 0, 0, 0],
        0x80000001 => [0, 0, 0, (1 << 11) | (1 << 20) | (1 << 29)],
        0x80000008 => [39 | (48 << 8), 0, 0, 0],
        _ => [0; 4],
    }
}

impl Engine {
    pub(crate) fn syscall_entry(&mut self, next: u64) -> Result<Option<Stop>, Stop> {
        let Environment::Guest(b) = &mut self.environment else { return Err(Stop::Unsupported) };
        let (target, flags) = b.enter_kernel(self.cpu.flags)?;
        self.cpu.registers[1] = next;
        self.cpu.registers[11] = self.cpu.flags & !0x10000;
        self.cpu.flags = flags;
        self.cpu.pc = target;
        Ok(None)
    }

    pub(super) fn descriptor(&mut self, selector: u16, code: bool, ring: u16) -> Result<bool, Stop> {
        let Environment::Guest(board) = &self.environment else { return Err(Stop::Unsupported) };
        board.descriptor(&mut self.memory, &mut self.index, selector, code, ring)
    }
    pub(crate) fn step_system(&mut self, op: System, next: u64) -> Result<Option<Stop>, Stop> {
        use System::*;
        let mut pc = next;
        let mut stop = None;
        let Environment::Guest(board) = &self.environment else { return Err(Stop::Unsupported) };
        let long = board.long;
        let word = if long { 8 } else { 4 };
        let mask = if long { u64::MAX } else { u32::MAX as u64 };
        let user = board.ram.0.borrow().user;
        if user
            && !matches!(
                op,
                CpuId
                    | Tsc
                    | Breakpoint
                    | Ud2
                    | FnWait
                    | FnInit
                    | FnStore(..)
                    | Fldcw(..) | Fld(_) | Fstp(_) | FstpReg(_) | Fprem | FnStatus
                    | FxState(..)
                    | LoadMxcsr(..)
                    | ReadSegment(..)
                    | VerifySegment(..)
                    | PopFlags(..)
            )
        {
            return Err(Stop::GeneralProtection);
        }
        match op {
            LoadMxcsr(addr) => {
                let value = self.read_memory(self.address(addr, next), 4).map_err(Stop::Fault)?;
                if value > 65535 {
                    return Err(Stop::GeneralProtection);
                }
                self.cpu.mxcsr = value as u32;
            }
            FxState(restore, addr) => {
                let at = self.address(addr, next);
                let Environment::Guest(b) = &mut self.environment else { unreachable!() };
                b.fx_state(&mut self.cpu, &mut self.memory, &mut self.index, at, restore)?;
            }
            Fld(_) | Fstp(_) | FstpReg(_) | Fprem | FnStatus => self.step_x87(op, next)?,
            FnWait => {
                if board.x87.1 & 0x80 != 0 || board.ram.0.borrow().cr[0] & 10 == 10 {
                    return Err(Stop::Unsupported);
                }
            }
            FnInit | FnStore(..) | Fldcw(..) => {
                if board.ram.0.borrow().cr[0] & 12 != 0 {
                    return Err(Stop::Unsupported);
                }
                if let Fldcw(a) = op {
                    let value = self.read_memory(self.address(a, next), 2).map_err(Stop::Fault)?;
                    self.board_mut()?.x87.0 = (value as u16 & 0x1f3f) | 0x40;
                } else if let FnStore(control, a) = op {
                    let value = if control { board.x87.0 } else { board.x87.1 };
                    self.memory
                        .write(self.address(a, next), 2, value.into(), &mut self.index)
                        .map_err(Stop::Fault)?;
                } else {
                    self.board_mut()?.x87 = (0x37f, 0);
                    self.cpu.fp_tags = 0;
                }
            }
            VerifySegment(_, src) => {
                let selector = self.read(src, Width::Word, next)?;
                self.cpu.flags = board.control_value(op, &self.memory, selector, self.cpu.flags)?.1;
            }
            Task(tr, src) => {
                let sel = self.read(src, Width::Word, next)? as u16;
                if !tr {
                    // A null LLDT invalidates the local descriptor table.
                    if sel & !3 != 0 {
                        return Err(Stop::Unsupported);
                    }
                } else {
                    let (base, limit) = board.gdtr;
                    let wide = board.ram.0.borrow().efer & LMA != 0;
                    if sel & 4 != 0 || sel < 8 || (sel & !7) as u32 + if wide { 15 } else { 7 } > limit as u32 {
                        return Err(Stop::GeneralProtection);
                    }
                    let at = base.checked_add((sel & !7) as u64).ok_or(Stop::GeneralProtection)?;
                    let raw = self.memory.read(at, 8).map_err(Stop::Fault)?;
                    if raw >> 40 & 0x9f != 0x89 {
                        return Err(Stop::GeneralProtection);
                    }
                    let mut addr = ((raw >> 16) & 0xffffff) | ((raw >> 32) & 0xff000000);
                    if wide {
                        addr |= self.memory.read(at.wrapping_add(8), 4).map_err(Stop::Fault)? << 32;
                    }
                    let mut size = (raw & 65535) | ((raw >> 32) & 0xf0000);
                    if raw & (1 << 55) != 0 {
                        size = (size << 12) | 4095;
                    }
                    self.memory.write(at + 5, 1, (raw >> 40) | 2, &mut self.index).map_err(Stop::Fault)?;
                    self.board_mut()?.task = Some((sel, addr, size as u32));
                }
            }
            Interrupt(true) => {
                let Environment::Guest(b) = &mut self.environment else { unreachable!() };
                self.cpu.flags = b.enable_interrupts(self.cpu.flags, self.work.units)?;
            }
            Breakpoint if long => {
                self.enter_gate(3, None, Some(next))?;
                return Ok(None);
            }
            Breakpoint => return Err(Stop::Unsupported),
            Sysret => {
                let Environment::Guest(b) = &mut self.environment else { unreachable!() };
                (pc, self.cpu.flags) = b.sysret(self.cpu.registers[1], self.cpu.registers[11])?;
            }
            InterruptReturn => {
                let Environment::Guest(b) = &mut self.environment else { unreachable!() };
                (pc, self.cpu.registers[4], self.cpu.flags) =
                    b.interrupt_return(&mut self.memory, &mut self.index, self.cpu.registers[4])?;
            }
            Halt => {
                self.board_mut()?.halted = true;
                if self.cpu.flags & IF == 0 {
                    stop = Some(Stop::Halt);
                }
            }
            Interrupt(false) | PopFlags(_) | ReadSegment(..) => {
                let (value, flags) = board.control_value(op, &self.memory, self.cpu.registers[4], self.cpu.flags)?;
                if let ReadSegment(_, width, dest) = op {
                    self.write(dest, width, next, value)?;
                } else {
                    self.cpu.registers[4] = value;
                    self.cpu.flags = flags;
                }
            }
            StoreTable(idt, address) => {
                let (base, limit) = if idt { board.idtr } else { board.gdtr };
                let at = self.address(address, next);
                let mut data = [0; 10];
                data[..2].copy_from_slice(&limit.to_le_bytes());
                data[2..].copy_from_slice(&base.to_le_bytes());
                self.memory.write_bytes(at, &data[..word + 2], &mut self.index).map_err(Stop::Fault)?;
            }
            LoadTable(idt, address) => {
                let at = self.address(address, next);
                self.memory.check(at, word + 2, crate::mem::READ).map_err(Stop::Fault)?;
                let limit = self.memory.read(at, 2).map_err(Stop::Fault)? as u16;
                let base = self.memory.read(at + 2, word).map_err(Stop::Fault)?;
                let b = self.board_mut()?;
                if idt { b.idtr = (base, limit) } else { b.gdtr = (base, limit) }
            }
            Segment(index, source) => {
                let selector = self.read(source, Width::Word, next)? as u16;
                if selector & !3 != 0 {
                    self.descriptor(selector, false, 0)?;
                } else if !long && index == 2 {
                    return Err(Stop::GeneralProtection);
                }
                self.board_mut()?.selectors[index as usize] = selector;
                if index == 2 {
                    self.board_mut()?.inhibit_until = self.work.units + 1;
                }
                if index == 4 {
                    self.cpu.fs_base = 0;
                }
                if index == 5 {
                    self.cpu.gs_base = 0;
                }
            }
            FarReturn(w) => {
                let sp = self.cpu.registers[4];
                let n = w.bits() as usize / 8;
                self.memory.check(sp, n * 2, crate::mem::READ).map_err(Stop::Fault)?;
                pc = self.memory.read(sp, n).map_err(Stop::Fault)?;
                let sel = self.memory.read(sp + n as u64, 2).map_err(Stop::Fault)? as u16;
                if !matches!(pc >> 47, 0 | 0x1ffff) {
                    return Err(Stop::GeneralProtection);
                }
                let target_long = self.descriptor(sel, true, 0)?;
                let b = self.board_mut()?;
                b.selectors[1] = sel;
                b.long = target_long;
                self.cpu.registers[4] = sp.wrapping_add(n as u64 * 2) & mask;
            }
            Ud2 => return Err(Stop::InvalidOpcode),
            CpuId => {
                let leaf = self.cpu.registers[0] as u32;
                Board::cpuid(&mut self.cpu, leaf);
            }
            Debug(write, index, reg) => {
                if !matches!(index, 0..=3 | 6 | 7) {
                    return Err(Stop::Unsupported);
                }
                let r = reg as usize;
                let index = index as usize;
                if write {
                    let value = self.cpu.registers[r] & mask;
                    // Programming a live breakpoint requires #DB delivery.
                    if index == 7 && value & 0x20ff != 0 {
                        return Err(Stop::Unsupported);
                    }
                    if index >= 6 && value >> 32 != 0 {
                        return Err(Stop::GeneralProtection);
                    }
                    self.board_mut()?.debug[index] = match index {
                        6 => (value & 0xe00f) | 0xffff0ff0,
                        7 => value | 0x400,
                        _ => value,
                    };
                } else {
                    self.cpu.registers[r] = board.debug[index] & mask;
                }
            }
            Control(write, 3, r) => {
                let register = &mut self.cpu.registers[r as usize];
                let (value, _) = board.control_value(op, &self.memory, *register & mask, self.cpu.flags)?;
                if !write { *register = value & mask; }
            }
            Control(write, cr, r) => {
                if !matches!(cr, 0 | 2 | 4 | 8) || (cr == 8 && !long) {
                    return Err(Stop::Unsupported);
                }
                let r = r as usize;
                if cr == 2 {
                    if write { self.cpu.cr2 = self.cpu.registers[r] & mask; }
                    else { self.cpu.registers[r] = self.cpu.cr2 & mask; }
                } else if write {
                    let value = self.cpu.registers[r] & mask;
                    self.board_mut()?.write_control(cr, value)?;
                } else {
                    self.cpu.registers[r] = board.ram.0.borrow().cr[cr as usize] & mask;
                }
            }
            Tsc => self.return_pair(self.work.units),
            Msr(write) => {
                let key = self.cpu.registers[1] as u32;
                let value = (self.cpu.registers[2] << 32) | u64::from(self.cpu.registers[0] as u32);
                let Environment::Guest(b) = &mut self.environment else { unreachable!() };
                let value = b.msr(&mut self.cpu, key, write, value)?;
                if !write { self.return_pair(value); }
            }
            Invalidate(a) => {
                let address = self.address(a, next);
                board.control_value(op, &self.memory, address, self.cpu.flags)?;
            }
            SwapGs => {
                let Environment::Guest(b) = &mut self.environment else { unreachable!() };
                b.swap_gs(&mut self.cpu)?;
            }
            Port(write, width, imm) => {
                let port = imm.map_or(self.cpu.registers[2] as u16, u16::from);
                let out = write.then_some(self.cpu.registers[0] as u32);
                let cycles = self.work.units;
                let b = self.board_mut()?;
                if write && width == Width::Byte && out.unwrap() as u8 == 1 && b.batch_signal(port) {
                    stop = Some(Stop::Halt);
                }
                let v = b.ports.access(port, width, out, cycles)?;
                if !write {
                    self.cpu.write(crate::arch::x86::decode::Register { index: 0, high: false }, width, v.into());
                }
            }
        }
        self.cpu.pc = pc;
        Ok(stop)
    }

    pub(super) fn board_mut(&mut self) -> Result<&mut Board, Stop> {
        match &mut self.environment {
            Environment::Guest(b) => Ok(b),
            _ => Err(Stop::Unsupported),
        }
    }

    fn return_pair(&mut self, v: u64) {
        self.cpu.registers[0] = u64::from(v as u32);
        self.cpu.registers[2] = v >> 32;
    }
}

impl Environment {
    pub(crate) fn check_mmx(&self) -> Result<(), Stop> {
        if let Environment::Guest(b) = self
            && b.ram.0.borrow().cr[0] & 12 != 0
        {
            return Err(Stop::Unsupported);
        }
        Ok(())
    }
}
