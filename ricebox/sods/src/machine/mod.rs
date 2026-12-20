//! Machine construction ends at a normal Engine with its first funded
//! instruction still pending. The guest kernel owns the process ABI.
mod control;
mod exception;
mod memory;
mod pic;
mod ports;
mod rtc;
mod timer;
use crate::{
    cpu::Cpu,
    memory::Memory,
    runtime::{Engine, Environment},
};
use memory::Ram;

pub(crate) struct Board {
    ram: Ram,
    ports: ports::Ports,
    inhibit_until: u64,
    halted: bool,
    x87: (u16, u16),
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
    kernel_gs: u64,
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
    Ready(crate::x86::Mode),
    Elapsed(u32),
}

impl Board {
    fn accepts_interrupts(&self, flags: u64) -> bool {
        self.long && flags & 512 != 0
    }

    pub(crate) fn grant(&self, flags: u64, now: u64, limit: u32) -> u32 {
        if !self.accepts_interrupts(flags) {
            return limit;
        }
        let end =
            if self.inhibit_until > now { self.inhibit_until } else { self.ports.deadline().unwrap_or(u64::MAX) };
        u64::from(limit).min(end.saturating_sub(now)) as u32
    }
}

impl Engine {
    // One boundary between CPU instructions. Interrupt entry and idle
    // time spend the caller's grant without retiring an instruction.
    pub(crate) fn boundary(&mut self, limit: u32) -> Result<Boundary, crate::runtime::Stop> {
        use crate::{runtime::Stop, x86::Mode};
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
                let at = b.ports.deadline().ok_or(Stop::Halt)?;
                return Ok(Boundary::Elapsed(u64::from(limit).min(at - now) as u32));
            }
        } else if b.halted {
            return Err(Stop::Halt);
        }
        Ok(Boundary::Ready(if b.long { Mode::Long } else { Mode::Protected }))
    }

    /// Linux boot protocol 2.12+ with a relocatable x86-64 bzImage, entering
    /// at its flat protected-mode entry. All guest ranges are disjoint.
    pub fn linux(image: &[u8], initrd: &[u8], command: &[u8], bytes: usize) -> Result<Self, LoadError> {
        use LoadError::*;
        if image.len() < 0x268
            || &image[0x202..0x206] != b"HdrS"
            || image[0x1fe..0x200] != [0x55, 0xaa]
            || u16::from_le_bytes([image[0x206], image[0x207]]) < 0x20c
            || image[0x211] & 1 == 0
            || image[0x234] == 0
            || image[0x236] & 1 == 0
        {
            return Err(Header);
        }
        let field = |i: usize| u32::from_le_bytes(image[i..i + 4].try_into().unwrap()) as usize;
        let offset = (if image[0x1f1] == 0 { 4 } else { image[0x1f1] as usize } + 1) * 512;
        let size = field(0x1f4).checked_mul(16).ok_or(Header)?;
        let header_end = 0x202 + image[0x201] as usize;
        if size == 0
            || header_end < 0x264
            || header_end > offset
            || offset > image.len()
            || size > image.len() - offset
        {
            return Err(Header);
        }
        if command.contains(&0) || command.len() > field(0x238) || command.len() >= 0xa0000 - COMMAND {
            return Err(Command);
        }
        if !(2 * MIB..=1024 * MIB).contains(&bytes) || bytes % 4096 != 0 {
            return Err(Layout);
        }
        let align = field(0x230);
        let entry = field(0x258);
        let workspace = field(0x260);
        let top = bytes.min(field(0x22c).saturating_add(1));
        let rd = if initrd.is_empty() { bytes } else { top.checked_sub(initrd.len()).ok_or(Layout)? & !4095 };
        if field(0x25c) != 0
            || !align.is_power_of_two()
            || entry % align != 0
            || entry < MIB
            || workspace < size
            || entry > rd
            || workspace > rd - entry
        {
            return Err(Layout);
        }
        let ram = Ram::new(bytes);
        {
            let mut data = ram.0.borrow_mut();
            data.put(GDT + 16, &0x00cf9b000000ffffu64.to_le_bytes());
            data.put(GDT + 24, &0x00cf93000000ffffu64.to_le_bytes());
            data.put(PARAMS + 0x1f1, &image[0x1f1..header_end]);
            data.put(PARAMS + 0x210, &[0xff, 1]);
            for (p, v) in [
                (0x208, 0),
                (0x214, entry),
                (0x218, if initrd.is_empty() { 0 } else { rd }),
                (0x21c, initrd.len()),
                (0x224, 0),
                (0x228, COMMAND),
            ] {
                data.put(PARAMS + p, &(v as u32).to_le_bytes());
            }
            for p in [0x240, 0x250] {
                data.put(PARAMS + p, &[0; 8]);
            }
            let ranges = [(0, 0xa0000, 1u32), (0xa0000, 0x60000, 2), (MIB, bytes - MIB, 1)];
            data.put(PARAMS + 0x1e8, &[ranges.len() as u8]);
            for (i, (base, n, kind)) in ranges.into_iter().enumerate() {
                let p = PARAMS + 0x2d0 + i * 20;
                data.put(p, &(base as u64).to_le_bytes());
                data.put(p + 8, &(n as u64).to_le_bytes());
                data.put(p + 16, &kind.to_le_bytes());
            }
            data.put(COMMAND, command);
            data.put(entry, &image[offset..offset + size]);
            data.put(rd, initrd);
        }
        Ok(Self::protected(ram, entry as u64, PARAMS as u64))
    }

    fn protected(ram: Ram, pc: u64, params: u64) -> Self {
        let mut e = Self::with_memory(0, u32::MAX, Memory::external(Box::new(ram.clone())));
        e.environment = Environment::Guest(Box::new(Board {
            ram,
            inhibit_until: 0,
            halted: false,
            ports: ports::Ports::default(),
            x87: (0x37f, 0),
            task: None,
            gdtr: (GDT as u64, 31),
            idtr: (0, 0),
            selectors: [24, 16, 24, 24, 24, 24],
            long: false,
            debug: [0, 0, 0, 0, 0, 0, 0xffff0ff0, 0x400],
            sysenter: [0; 3],
            cstar: 0,
            star: 0,
            lstar: 0,
            mask: 0,
            kernel_gs: 0,
        }));
        e.cpu = Cpu { pc, flags: 2, ..Cpu::default() };
        e.cpu.registers[6] = params;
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
        board.ram.0.borrow().byte(at)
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
#[path = "../../test/unit/machine.rs"]
mod tests;
