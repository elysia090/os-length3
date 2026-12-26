//! A synchronous exception belongs to the current CPU. A supported gate
//! swaps the faulting PC for its handler. Only guest instructions can fix
//! the cause and resume with IRETQ. A missing gate leaves the original stop.
use crate::{
    mem::{EXECUTE, PAGE, WRITE},
    exec::{Engine, Environment, Stop},
};

const IF: u64 = 1 << 9;
const RF: u64 = 1 << 16;
const CLEAR: u64 = (1 << 8) | (1 << 14) | RF | (1 << 17);

impl Engine {
    pub(crate) fn deliver_exception(&mut self, stop: &Stop) -> bool {
        let Environment::Guest(b) = &self.environment else { return false };
        if !b.long {
            return false;
        }
        let user = b.ram.0.borrow().user;
        let (vector, error) = match stop {
            Stop::Fault(f) if matches!(f.address >> 47, 0 | 0x1ffff) => {
                let bits = u64::from(f.present)
                    | (u64::from(user && f.access & super::SUPERVISOR == 0) << 2)
                    | (u64::from(f.access & WRITE != 0) << 1)
                    | (u64::from(f.access & EXECUTE != 0) << 4);
                (14, Some(bits))
            }
            Stop::Fault(_) | Stop::GeneralProtection => (13, Some(0)),
            Stop::DivideError => (0, None),
            Stop::FloatingPoint(vector) => (if *vector { 19 } else { 16 }, None),
            Stop::InvalidOpcode => (6, None),
            // A program meets an instruction this processor does not have as
            // on any other. In a kernel it stops the machine.
            Stop::Unsupported if user => (6, None),
            _ => return false,
        };
        if self.enter_gate(vector, error, None).is_err() {
            return false;
        }
        if vector == 14
            && let Stop::Fault(f) = stop
        {
            self.cpu.cr2 = f.address;
        }
        true
    }

    // IDT, GDT and TSS accesses are supervisor accesses, even when a
    // user instruction caused the fault. Restore the old CPL on failure.
    pub(super) fn enter_gate(&mut self, vector: u8, error: Option<u64>, resume: Option<u64>) -> Result<(), Stop> {
        let Environment::Guest(b) = &mut self.environment else { return Err(Stop::Unsupported) };
        let (sp, pc, flags) = b.enter_gate(&mut self.memory, &mut self.index, vector, error,
            (self.cpu.registers[4], resume.unwrap_or(self.cpu.pc),
             self.cpu.flags | if resume.is_none() { RF } else { 0 }))?;
        self.cpu.registers[4] = sp;
        self.cpu.pc = pc;
        self.cpu.flags = flags;
        Ok(())
    }
}

impl super::Board {
    // The guest frame is architectural. The continuation only predicts
    // which generated label can consume the result of IRETQ.
    pub(crate) fn enter_gate(
        &mut self, memory: &mut crate::mem::Memory, index: &mut crate::mem::index::SpanIndex,
        vector: u8, error: Option<u64>, state: (u64, u64, u64),
    ) -> Result<(u64, u64, u64), Stop> {
        if !self.long { return Err(Stop::Unsupported); }
        let from_user = self.ram.0.borrow().user;
        self.ram.0.borrow_mut().set_user(false);
        let result = self.push_gate(memory, index, vector, error, state, from_user);
        if result.is_err() {
            self.ram.0.borrow_mut().set_user(from_user);
        }
        result
    }

    fn push_gate(
        &mut self, memory: &mut crate::mem::Memory, index: &mut crate::mem::index::SpanIndex,
        vector: u8, error: Option<u64>, (sp, pc, flags): (u64, u64, u64), from_user: bool,
    ) -> Result<(u64, u64, u64), Stop> {
        let task = self.task;
        let (base, limit) = self.idtr;
        let cs = self.selectors[1];
        let ss = self.selectors[2];
        let offset = u64::from(vector) * 16;
        if offset + 15 > u64::from(limit) {
            return Err(Stop::GeneralProtection);
        }
        let at = base.checked_add(offset).filter(|&a| a <= u64::MAX - 15).ok_or(Stop::GeneralProtection)?;
        let lo = memory.read(at, 8).map_err(Stop::Fault)?;
        let hi = memory.read(at + 8, 8).map_err(Stop::Fault)?;
        let selector = (lo >> 16) as u16;
        let kind = (lo >> 40) as u8;
        let target = lo & 65535 | ((lo >> 32) & 0xffff0000) | hi << 32;
        let ist = (lo >> 32) as u8;
        if hi >> 32 != 0
            || ist > 7
            || kind & 0x9e != 0x8e
            || (from_user && vector == 3 && kind & 0x60 != 0x60)
            || !matches!(target >> 47, 0 | 0x1ffff)
            || !self.descriptor(memory, index, selector, true, 0)?
        {
            return Err(Stop::GeneralProtection);
        }
        let stack = if ist != 0 || from_user {
            let (_, base, limit) = task.ok_or(Stop::GeneralProtection)?;
            let offset = if ist == 0 { 4 } else { 36 + 8 * (ist as u64 - 1) };
            if offset + 7 > limit as u64 {
                return Err(Stop::GeneralProtection);
            }
            let at = base.checked_add(offset).ok_or(Stop::GeneralProtection)?;
            memory.read(at, 8).map_err(Stop::Fault)?
        } else {
            sp
        };
        let frame = [
            error.unwrap_or(0),
            pc,
            cs as u64,
            flags,
            sp,
            ss as u64,
        ];
        let frame = &frame[usize::from(error.is_none())..];
        let mut bytes = [0; 48];
        for (slot, word) in bytes.chunks_exact_mut(8).zip(frame) {
            slot.copy_from_slice(&word.to_le_bytes());
        }
        let n = frame.len() * 8;
        let dest = (stack & !15).checked_sub(n as u64).ok_or(Stop::GeneralProtection)?;
        memory.write_bytes(dest, &bytes[..n], index).map_err(Stop::Fault)?;
        self.selectors[1] = selector;
        if from_user { self.selectors[2] = 0; }
        Ok((dest, target, flags & !(CLEAR | if kind & 1 == 0 { IF } else { 0 })))
    }

    /// Resolve the whole architectural frame before committing CPL or
    /// selectors. Both execution modes supply the live stack pointer.
    pub(crate) fn interrupt_return(
        &mut self, memory: &mut crate::mem::Memory, index: &mut crate::mem::index::SpanIndex, sp: u64,
    ) -> Result<(u64, u64, u64), Stop> {
        if self.ram.0.borrow().user { return Err(Stop::GeneralProtection); }
        let mut words = [0u64; 5];
        // One translation covers an ordinary interrupt frame. Across a
        // page boundary preserve the exact fault and address-wrap order.
        if sp as usize % PAGE <= PAGE - 40 {
            let frame = memory.block::<40>(sp).map_err(Stop::Fault)?;
            for (word, bytes) in words.iter_mut().zip(frame.as_chunks::<8>().0) {
                *word = u64::from_le_bytes(*bytes);
            }
        } else {
            for (i, word) in words.iter_mut().enumerate() {
                let at = sp.checked_add(i as u64 * 8).ok_or(Stop::GeneralProtection)?;
                *word = memory.read(at, 8).map_err(Stop::Fault)?;
            }
        }
        let [pc, cs, flags, rsp, ss] = words;
        let ring = cs as u16 & 3;
        if !matches!(ring, 0 | 3)
            || !matches!(pc >> 47, 0 | 0x1ffff)
            || !matches!(rsp >> 47, 0 | 0x1ffff)
            || flags & (1 << 17) != 0
            || !self.descriptor(memory, index, cs as u16, true, ring)?
        {
            return Err(Stop::GeneralProtection);
        }
        if ring != 0 || ss as u16 != 0 {
            self.descriptor(memory, index, ss as u16, false, ring)?;
        }
        self.selectors[1] = cs as u16;
        self.selectors[2] = ss as u16;
        self.ram.0.borrow_mut().set_user(ring == 3);
        Ok((pc, rsp, (flags & 0x257fd5) | 2))
    }
}
