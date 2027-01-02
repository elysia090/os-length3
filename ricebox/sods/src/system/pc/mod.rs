//! Machine construction ends at a normal Engine with its first funded
//! instruction still pending. The guest kernel owns the process ABI.
mod boot;
mod batch;
use batch::{IO, ROOT};
mod control;
mod exception;
mod memory;
mod pic;
mod ports;
mod rtc;
mod timer;
mod virtio;
pub(crate) use timer::HZ as TICKS_PER_SECOND;
use crate::{
    arch::x86::Cpu,
    mem::Memory,
    exec::{Engine, Environment},
};
use memory::Ram;

// The machine word view points at this live Space for the entire grant.
// Reading through it also sees changes made by a previous owner call.
pub(crate) const CR3_OFFSET: u32 = core::mem::offset_of!(memory::Space, control.cr) as u32 + 3 * 8;

pub use boot::MemoryImage;
pub use virtio::Device;

#[derive(Clone)]
pub(crate) struct Board {
    checkpoint: Option<Box<batch::Checkpoint>>,
    /// The checkpoint is inside a request, at its first look at the input.
    prepared: bool,
    batch: Option<batch::Phase>,
    ram: Ram,
    ports: ports::Ports,
    inhibit_until: u64,
    halted: bool,
    /// Idle time passes only as the host says.
    live: bool,
    task: Option<(u16, u64, u32)>,
    gdtr: (u64, u16),
    idtr: (u64, u16),
    selectors: [u16; 6],
    long: bool,
    debug: [u64; 8],
    sysenter: [u64; 3],
    cstar: u64,
    star: u64,
    lstar: u64,
    mask: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadError {
    Header,
    Layout,
    Command,
}

const GDT: usize = 0x7000;
// Fault metadata for implicit system-table reads made on behalf of CPL3.
const SUPERVISOR: u8 = 1 << 7;
const PARAMS: usize = 0x9000;
const COMMAND: usize = 0x20000;
const MIB: usize = 1 << 20;

pub(crate) enum Boundary {
    Ready(crate::arch::x86::decode::Mode),
    Elapsed(u32),
}

impl Board {
    fn accepts_interrupts(&self, flags: u64) -> bool {
        self.long && flags & 512 != 0
    }

    // Unmasking can deliver nothing inside the grant when no line is
    // pending and no deadline falls before its end. An interrupt shadow
    // only postpones delivery, so it never makes the answer unsafe.
    pub(crate) fn check_unmask(&mut self, now: u64, left: u32) -> bool {
        self.ports.next(now).is_none()
            && self.ports.deadline().is_none_or(|end| end.saturating_sub(now) >= u64::from(left))
    }

    pub(crate) fn grant(&self, flags: u64, now: u64, limit: u32) -> u32 {
        let end =
            if self.inhibit_until > now { self.inhibit_until } else { self.ports.deadline().unwrap_or(u64::MAX) };
        // A grant can unmask interrupts on a return. Respect a future
        // deadline from the outset, but never stall with IF clear.
        if end <= now && !self.accepts_interrupts(flags) { return limit; }
        u64::from(limit).min(end.saturating_sub(now)) as u32
    }
}

impl Engine {
    // One boundary between CPU instructions. Interrupt entry and idle
    // time spend the caller's grant without retiring an instruction.
    pub(crate) fn boundary(&mut self, limit: u32) -> Result<Boundary, crate::exec::Stop> {
        use crate::{exec::Stop, arch::x86::decode::Mode};
        let now = self.work.units;
        let flags = self.cpu.flags;
        let b = self.board_mut()?;
        if b.accepts_interrupts(flags) && now >= b.inhibit_until {
            if let Some((line, vector)) = b.ports.next(now) {
                self.enter_gate(vector, None, Some(self.cpu.pc))?;
                let b = self.board_mut()?;
                b.halted = false;
                b.ports.acknowledge(line);
                return Ok(Boundary::Elapsed(1));
            }
            if b.halted {
                let at = b.ports.deadline().filter(|_| !b.live).ok_or(Stop::Halt)?;
                return Ok(Boundary::Elapsed(u64::from(limit).min(at - now) as u32));
            }
        } else if b.halted {
            return Err(Stop::Halt);
        }
        Ok(Boundary::Ready(if b.long { Mode::Long } else { Mode::Protected }))
    }

    fn boot_entry(ram: Ram, pc: u64, long: bool) -> Self {
        let mut e = Self::with_memory(0, u32::MAX, Memory::external(Box::new(ram.clone())));
        e.environment = Environment::Guest(Box::new(Board {
            ram,
            checkpoint: None,
            prepared: false,
            batch: None,
            inhibit_until: 0,
            halted: false,
            live: false,
            ports: ports::Ports::default(),
            task: None,
            gdtr: (GDT as u64, 31),
            idtr: (0, 0),
            selectors: [24, 16, 24, 24, 24, 24],
            long,
            debug: [0, 0, 0, 0, 0, 0, 0xffff0ff0, 0x400],
            sysenter: [0; 3],
            cstar: 0,
            star: 0,
            lstar: 0,
            mask: 0,
        }));
        e.cpu = Cpu { pc, flags: 2, ..Cpu::default() };
        e.cpu.registers[6] = PARAMS as u64;
        e.cpu.registers[4] = 0x40000;
        e
    }
    /// Peek at the current instruction without acquiring a placement or
    /// setting the paging structures' accessed bits.
    pub fn instruction_byte(&self, offset: u32) -> Option<u8> {
        if offset >= 15 {
            return None;
        }
        let Environment::Guest(board) = &self.environment else { return None };
        board.ram.0.borrow_mut().inspect(self.cpu.pc.checked_add(offset as u64)?)
    }
    pub fn physical(&self, at: u64) -> Option<u8> {
        let Environment::Guest(board) = &self.environment else { return None };
        let ram = board.ram.0.borrow();
        ram.byte(ram.backing(at, crate::mem::READ)? as u64)
    }
    pub fn mode_bits(&self) -> u32 {
        self.environment.mode_bits()
    }
}
impl Environment {
    pub(crate) fn mode_bits(&self) -> u32 {
        if matches!(self, Environment::Guest(b) if !b.long) { 32 } else { 64 }
    }
}

#[cfg(test)]
#[path = "../../../test/unit/system/pc.rs"]
mod tests;
