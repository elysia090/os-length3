//! Architectural effects which need more than GPRs and the memory interface.
use super::Board;
use crate::{
    runtime::{Engine, Environment, Stop},
    x86::{System, Width},
};

const PE: u64 = 1;
const PG: u64 = 1 << 31;
const PAE: u64 = 1 << 5;
const LME: u64 = 1 << 8;
const LMA: u64 = 1 << 10;
const IF: u64 = 1 << 9;

impl Board {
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
            2 | 3 => {}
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
        s.invalidate();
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
        0 => [1, u32::from_le_bytes(*b"Genu"), u32::from_le_bytes(*b"ntel"), u32::from_le_bytes(*b"ineI")],
        1 => [0x000006f6, 1 << 16, 0, BASE | MMX | FXSR | SSE | SSE2],
        0x80000000 => [0x80000008, 0, 0, 0],
        0x80000001 => [0, 0, 0, (1 << 11) | (1 << 20) | (1 << 29)],
        0x80000008 => [39 | (48 << 8), 0, 0, 0],
        _ => [0; 4],
    }
}

impl Engine {
    pub(crate) fn syscall_entry(&mut self, next: u64) -> Result<Option<Stop>, Stop> {
        let Environment::Guest(b) = &mut self.environment else { return Err(Stop::Unsupported) };
        if !b.long || b.ram.0.borrow().efer & 1 == 0 {
            return Err(Stop::Unsupported);
        }
        let target = b.lstar;
        if !matches!(target >> 47, 0 | 0x1ffff) {
            return Err(Stop::GeneralProtection);
        }
        let cs = (b.star >> 32) as u16 & !3;
        self.cpu.registers[1] = next;
        self.cpu.registers[11] = self.cpu.flags & !0x10000;
        self.cpu.flags = (self.cpu.flags & !b.mask & !0x10000) | 2;
        self.cpu.pc = target;
        b.selectors[1] = cs;
        b.selectors[2] = cs.wrapping_add(8);
        let mut s = b.ram.0.borrow_mut();
        s.set_user(false);
        Ok(None)
    }

    fn sysret(&mut self) -> Result<u64, Stop> {
        let pc = self.cpu.registers[1];
        let flags = self.cpu.registers[11];
        let b = self.board_mut()?;
        if !b.long || b.ram.0.borrow().efer & 1 == 0 {
            return Err(Stop::Unsupported);
        }
        if !matches!(pc >> 47, 0 | 0x1ffff) {
            return Err(Stop::GeneralProtection);
        }
        let base = (b.star >> 48) as u16;
        b.selectors[1] = base.wrapping_add(16) | 3;
        b.selectors[2] = base.wrapping_add(8) | 3;
        b.ram.0.borrow_mut().set_user(true);
        self.cpu.flags = (flags & 0x3c7fd5) | 2;
        Ok(pc)
    }

    pub(super) fn descriptor(&mut self, selector: u16, code: bool, ring: u16) -> Result<bool, Stop> {
        let Environment::Guest(b) = &self.environment else { return Err(Stop::Unsupported) };
        let (base, limit) = b.gdtr;
        if selector < 8 || selector & 7 != ring || selector | 7 > limit {
            return Err(Stop::GeneralProtection);
        }
        let at = base.checked_add((selector & !7) as u64).ok_or(Stop::GeneralProtection)?;
        let raw = self.memory.read(at, 8).map_err(Stop::Fault)?;
        let access = (raw >> 40) as u8;
        let long = raw & (1 << 53) != 0;
        let default32 = raw & (1 << 54) != 0;
        if access & 0xf0 != (0x90 | (ring as u8) << 5) || (access & 8 != 0) != code || (!code && access & 2 == 0) {
            return Err(Stop::GeneralProtection);
        }
        if code && (long == default32 || (long && b.ram.0.borrow().efer & LMA == 0)) {
            return Err(Stop::GeneralProtection);
        }
        // Only flat descriptors are supported outside 64-bit code.
        if !long
            && !b.long
            && (raw & 0xff00_00ff_ffff_0000 != 0 || raw & 0x008f_0000_0000_ffff != 0x008f_0000_0000_ffff)
        {
            return Err(Stop::Unsupported);
        }
        if access & 1 == 0 {
            self.memory.write(at + 5, 1, (access | 1) as u64, &mut self.index).map_err(Stop::Fault)?;
        }
        Ok(long)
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
                    | FnWait
                    | FnInit
                    | FnStore(..)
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
            FxState(restore, addr) => self.fx_state(self.address(addr, next), restore)?,
            FnWait => {
                if board.x87.1 & 0x80 != 0 || board.ram.0.borrow().cr[0] & 10 == 10 {
                    return Err(Stop::Unsupported);
                }
            }
            FnInit | FnStore(..) => {
                if board.ram.0.borrow().cr[0] & 12 != 0 {
                    return Err(Stop::Unsupported);
                }
                if let FnStore(control, a) = op {
                    let value = if control { board.x87.0 } else { board.x87.1 };
                    self.memory
                        .write(self.address(a, next), 2, value.into(), &mut self.index)
                        .map_err(Stop::Fault)?;
                } else {
                    self.board_mut()?.x87 = (0x37f, 0);
                    self.cpu.fp_tags = 0;
                }
            }
            VerifySegment(write, src) => {
                // Fetch the selector at the caller's privilege. An inaccessible
                // selector clears ZF. Only the implicit GDT load is privileged.
                let sel = self.read(src, Width::Word, next)? as u16;
                let (base, limit) = board.gdtr;
                let ok = if sel < 8 || sel & 4 != 0 || sel | 7 > limit {
                    false // LLDT supports only the null LDT.
                } else {
                    let at = base.checked_add((sel & !7) as u64).ok_or(Stop::GeneralProtection)?;
                    board.ram.0.borrow_mut().set_user(false);
                    let desc = self.memory.read(at, 8);
                    board.ram.0.borrow_mut().set_user(user);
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
                self.cpu.flags = (self.cpu.flags & !crate::cpu::ZF) | if ok { crate::cpu::ZF } else { 0 };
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
            Interrupt(set) => {
                if set && self.cpu.flags & IF == 0 {
                    self.board_mut()?.inhibit_until = self.work.units + 1;
                }
                self.cpu.flags = (self.cpu.flags & !IF) | if set { IF } else { 0 };
            }
            Breakpoint if long => {
                self.enter_gate(3, None, Some(next))?;
                return Ok(None);
            }
            Breakpoint => return Err(Stop::Unsupported),
            Sysret => pc = self.sysret()?,
            InterruptReturn => pc = self.interrupt_return()?,
            Halt => {
                self.board_mut()?.halted = true;
                if self.cpu.flags & IF == 0 {
                    stop = Some(Stop::Halt);
                }
            }
            PopFlags(w) => {
                let sp = self.cpu.registers[4];
                let n = w.bits() as usize / 8;
                let f = self.memory.read(sp, n).map_err(Stop::Fault)?;
                let writable = (if user { 0x244dd5 } else { 0x257fd5 }) & w.mask();
                self.cpu.flags = ((self.cpu.flags & !writable) | (f & writable) | 2) & !0x10000;
                self.cpu.registers[4] = sp.wrapping_add(n as u64) & mask;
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
                self.memory.check(at, word + 2, crate::memory::READ).map_err(Stop::Fault)?;
                let limit = self.memory.read(at, 2).map_err(Stop::Fault)? as u16;
                let base = self.memory.read(at + 2, word).map_err(Stop::Fault)?;
                let b = self.board_mut()?;
                if idt { b.idtr = (base, limit) } else { b.gdtr = (base, limit) }
            }
            ReadSegment(index, width, dest) => {
                let value = board.selectors[index as usize];
                self.write(dest, width, next, u64::from(value))?;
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
                self.memory.check(sp, n * 2, crate::memory::READ).map_err(Stop::Fault)?;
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
            CpuId => {
                let [a, b, c, d] = identify(self.cpu.registers[0] as u32);
                self.cpu.registers[..4].copy_from_slice(&[a.into(), c.into(), d.into(), b.into()]);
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
            Control(write, cr, r) => {
                if !matches!(cr, 0 | 2 | 3 | 4 | 8) || (cr == 8 && !long) {
                    return Err(Stop::Unsupported);
                }
                let r = r as usize;
                if write {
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
                let mut s = b.ram.0.borrow_mut();
                // Platform ID zero and no microcode update installed.
                // The BIOS signature register permits clearing only.
                let mut fixed = 0;
                let mut feature_control = 1; // Locked, no VMX or SMX.
                let slot = match key {
                    0x3a if !write => &mut feature_control,
                    0x3a => return Err(Stop::GeneralProtection),
                    0x17 if !write => &mut fixed,
                    0x8b if !write || value == 0 => &mut fixed,
                    0x17 | 0x8b => return Err(Stop::GeneralProtection),
                    0x174..=0x176 => &mut b.sysenter[(key - 0x174) as usize],
                    0xc0000083 => &mut b.cstar,
                    0xc0000080 => &mut s.efer,
                    0xc0000081 => &mut b.star,
                    0xc0000082 => &mut b.lstar,
                    0xc0000084 => &mut b.mask,
                    0xc0000100 => &mut self.cpu.fs_base,
                    0xc0000101 => &mut self.cpu.gs_base,
                    0xc0000102 => &mut b.kernel_gs,
                    0x1a0 if !write => &mut fixed,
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
                } else {
                    let value = *slot;
                    drop(s);
                    self.return_pair(value);
                }
            }
            Invalidate(_) => board.ram.0.borrow_mut().invalidate(),
            SwapGs => {
                let Environment::Guest(b) = &mut self.environment else { unreachable!() };
                std::mem::swap(&mut self.cpu.gs_base, &mut b.kernel_gs);
            }
            Port(write, width, imm) => {
                let port = imm.map_or(self.cpu.registers[2] as u16, u16::from);
                let out = write.then_some(self.cpu.registers[0] as u32);
                let cycles = self.work.units;
                let v = self.board_mut()?.ports.access(port, width, out, cycles)?;
                if !write {
                    self.cpu.write(crate::x86::Register { index: 0, high: false }, width, v.into());
                }
            }
        }
        self.cpu.pc = pc;
        Ok(stop)
    }

    fn fx_state(&mut self, at: u64, restore: bool) -> Result<(), Stop> {
        if at & 15 != 0 {
            return Err(Stop::GeneralProtection);
        }
        let b = self.board_mut()?;
        if b.ram.0.borrow().cr[0] & 12 != 0 {
            return Err(Stop::Unsupported);
        }
        let n = if b.long { 16 } else { 8 };
        if restore {
            let data = self.memory.block::<512>(at).map_err(Stop::Fault)?;
            let mxcsr = u32::from_le_bytes(data[24..28].try_into().unwrap());
            if mxcsr > 65535 {
                return Err(Stop::GeneralProtection);
            }
            // The supported register layouts are empty and flat MMX.
            if data[4] != 0 && (data[4] != 0xff || data[3] & 0x38 != 0) {
                return Err(Stop::Unsupported);
            }
            let control = u16::from_le_bytes([data[0], data[1]]);
            let status = u16::from_le_bytes([data[2], data[3]]);
            self.board_mut()?.x87 = (control, status);
            self.cpu.fp_tags = data[4];
            for (reg, bytes) in self.cpu.fp.iter_mut().zip(data[32..160].chunks_exact(16)) {
                reg.copy_from_slice(&bytes[..10]);
            }
            self.cpu.mxcsr = mxcsr;
            for (reg, bytes) in self.cpu.vectors[..n].iter_mut().zip(data[160..].chunks_exact(16)) {
                reg.copy_from_slice(bytes);
            }
        } else {
            let (control, status) = b.x87;
            let mut data = [0; 464]; // The final 48 bytes belong to software.
            data[..2].copy_from_slice(&control.to_le_bytes());
            data[2..4].copy_from_slice(&status.to_le_bytes());
            data[4] = self.cpu.fp_tags;
            for (bytes, reg) in data[32..160].chunks_exact_mut(16).zip(&self.cpu.fp) {
                bytes[..10].copy_from_slice(reg);
            }
            data[24..28].copy_from_slice(&self.cpu.mxcsr.to_le_bytes());
            data[28..32].copy_from_slice(&0xffffu32.to_le_bytes());
            for (bytes, reg) in data[160..].chunks_exact_mut(16).zip(&self.cpu.vectors[..n]) {
                bytes.copy_from_slice(reg);
            }
            self.memory.write_bytes(at, &data, &mut self.index).map_err(Stop::Fault)?;
        }
        Ok(())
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
