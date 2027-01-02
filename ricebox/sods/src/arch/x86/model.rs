//! What CPUID says about the one processor model of both modes.
//!
//! A process finds the same baseline a machine has. Unknown operations never
//! pass for done, even in an advertised instruction family: they stop the run,
//! and to a program under a kernel they are illegal instructions.
use super::Cpu;
use crate::system::pc::TICKS_PER_SECOND;

const TSC: u32 = 1 << 4;

fn identify(leaf: u32, clock: u8) -> [u32; 4] {
    const FPU: u32 = 1;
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
        0x15 => [1, 1 << clock, TICKS_PER_SECOND as u32, 0],
        0x16 => {
            let mhz = ((TICKS_PER_SECOND << clock) / 1_000_000) as u32;
            [mhz, mhz, 0, 0]
        }
        0x80000000 => [0x80000008, 0, 0, 0],
        0x80000001 => [0, 0, 0, (1 << 11) | (1 << 20) | (1 << 29)],
        0x80000008 => [39 | (48 << 8), 0, 0, 0],
        _ => [0; 4],
    }
}

impl Cpu {
    /// The CPUID instruction. A process has no time stamp counter.
    pub(crate) fn identify(&mut self, leaf: u32, machine: bool) {
        let [a, b, c, mut d] = identify(leaf, self.clock);
        if leaf == 1 && !machine { d &= !TSC; }
        self.registers[..4].copy_from_slice(&[a.into(), c.into(), d.into(), b.into()]);
    }
}
