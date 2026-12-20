//! Record local accesses during emission. At an alternate entry, a fault or
//! a short grant, even a write-only destination may retain its old value.
use super::{Bytes, CPU, FLAGS, LAST, LEFT, MEMORY, PC, REGS, SCRATCH, START};
use crate::{code::frame_offset, cpu::Cpu};
use core::mem::{offset_of, size_of};

const FRAME: u32 = 0;
const GRANT: u32 = 1;
const PC_OFFSET: u32 = offset_of!(Cpu, pc) as u32;
pub(super) const FLAG_OFFSET: u32 = offset_of!(Cpu, flags) as u32;
const _: () = {
    assert!(FLAGS - REGS == 16 && offset_of!(Cpu, registers) == 0);
    assert!(PC_OFFSET == 128 && FLAG_OFFSET == 136);
};

fn store(b: &mut Bytes, base: u32, offset: u32, src: u32) {
    b.local(base);
    b.local(src);
    b.op(0x37);
    b.u(3);
    b.u(offset.into());
}

pub(super) fn emit(header: &mut Bytes, body: &mut Bytes) {
    let used = body.1;
    for (offset, local) in [(frame_offset::CPU, CPU), (frame_offset::MEMORY, MEMORY)] {
        if local == MEMORY && used.read & (1 << MEMORY) == 0 { continue; }
        header.local(FRAME);
        header.op(0x28);
        header.u(2);
        header.u(offset.into());
        header.set(local);
    }
    if used.read & (1 << SCRATCH) != 0 {
        header.local(FRAME);
        header.i32(frame_offset::SCRATCH as i32);
        header.op(0x6a);
        header.set(SCRATCH);
    }

    for r in REGS..=FLAGS {
        let offset = if r == FLAGS { FLAG_OFFSET } else { (r - REGS) * size_of::<u64>() as u32 };
        if (used.read | used.written) & (1 << r) != 0 {
            header.load(offset);
            header.set(r);
        }
        if used.written & (1 << r) != 0 {
            store(body, CPU, offset, r);
        }
    }
    header.load(PC_OFFSET);
    header.set(START);
    header.local(START);
    header.set(PC);
    header.local(GRANT);
    header.set(LEFT);
    store(body, CPU, PC_OFFSET, PC);
    store(body, FRAME, frame_offset::LAST_PC, LAST);
    body.local(GRANT);
    body.local(LEFT);
    body.op(0x6b);
    body.op(0x0b);
}
