//! Fixed frame transfers for region functions. Local declarations, grant
//! checks, cursor handling and all control flow belong to the enclosing plan.
use super::{CPU, FLAGS, LAST, LEFT, MEMORY, PC, REGS, SCRATCH, START};
use crate::{code::frame_offset, cpu::Cpu};
use core::mem::{offset_of, size_of};

const FRAME: u32 = 0;
const GRANT: u32 = 1;
const PC_OFFSET: u32 = offset_of!(Cpu, pc) as u32;
pub(super) const FLAG_OFFSET: u32 = offset_of!(Cpu, flags) as u32;
const REG_COUNT: u32 = FLAGS - REGS;
const _: () = {
    assert!(REG_COUNT == 16 && offset_of!(Cpu, registers) == 0);
    assert!(PC_OFFSET == 128 && FLAG_OFFSET == 136);
};

const fn register_offset(i: u32) -> u32 {
    offset_of!(Cpu, registers) as u32 + i * size_of::<u64>() as u32
}

pub(super) static ENTER: [u8; 157] = {
    let mut b = Encoding::new();
    b.pointer(frame_offset::CPU, CPU);
    b.pointer(frame_offset::MEMORY, MEMORY);
    b.get(FRAME);
    b.byte(0x41); // i32.const, positive one-byte signed LEB
    assert!(frame_offset::SCRATCH < 64);
    b.byte(frame_offset::SCRATCH as u8);
    b.byte(0x6a); // i32.add
    b.set(SCRATCH);

    let mut i = 0;
    while i < REG_COUNT {
        b.load(register_offset(i), REGS + i);
        i += 1;
    }
    b.load(FLAG_OFFSET, FLAGS);
    b.load(PC_OFFSET, START);
    b.get(START);
    b.set(PC);
    b.get(GRANT);
    b.set(LEFT);
    b.finish()
};

pub(super) static LEAVE: [u8; 141] = {
    let mut b = Encoding::new();
    let mut i = 0;
    while i < REG_COUNT {
        b.store(CPU, register_offset(i), REGS + i);
        i += 1;
    }
    b.store(CPU, FLAG_OFFSET, FLAGS);
    b.store(CPU, PC_OFFSET, PC);
    b.store(FRAME, frame_offset::LAST_PC, LAST);
    b.get(GRANT);
    b.get(LEFT);
    b.byte(0x6b); // i32.sub
    b.byte(0x0b); // end
    b.finish()
};

/// A size mismatch is a compile-time error, not zero padding in a module.
struct Encoding<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Encoding<N> {
    const fn new() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }

    const fn finish(self) -> [u8; N] {
        assert!(self.len == N);
        self.bytes
    }

    const fn byte(&mut self, v: u8) {
        self.bytes[self.len] = v;
        self.len += 1;
    }

    const fn uleb(&mut self, mut v: u32) {
        while v >= 128 {
            self.byte((v as u8 & 127) | 128);
            v >>= 7;
        }
        self.byte(v as u8);
    }

    const fn get(&mut self, index: u32) {
        self.byte(0x20);
        self.uleb(index);
    }

    const fn set(&mut self, index: u32) {
        self.byte(0x21);
        self.uleb(index);
    }

    const fn pointer(&mut self, offset: u32, dst: u32) {
        self.get(FRAME);
        self.byte(0x28); // i32.load
        self.uleb(2);
        self.uleb(offset);
        self.set(dst);
    }

    const fn load(&mut self, offset: u32, dst: u32) {
        self.get(CPU);
        self.byte(0x29); // i64.load
        self.uleb(3);
        self.uleb(offset);
        self.set(dst);
    }

    const fn store(&mut self, base: u32, offset: u32, src: u32) {
        self.get(base);
        self.get(src);
        self.byte(0x37); // i64.store
        self.uleb(3);
        self.uleb(offset);
    }
}
