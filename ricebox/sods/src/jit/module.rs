//! The Wasm encoder: LEB128 numbers, sections, locals, and the frame
//! offsets generated code reads.
use super::*;
use crate::arch::x86::decode::{Operand, Register, Width};

pub(super) const REGS: u32 = 2;
pub(super) const FLAGS: u32 = 18;
pub(super) const LEFT: u32 = 19;
pub(super) const A: u32 = 20;
pub(super) const B: u32 = 21;
pub(super) const RESULT: u32 = 22;
pub(super) const CARRY: u32 = 23;
pub(super) const START: u32 = 24;
pub(super) const PC: u32 = 25;
pub(super) const LOADED: u32 = 26;
pub(super) const INDEX: u32 = 27;
pub(super) const CPU: u32 = 28;
pub(super) const MEMORY: u32 = 29;
pub(super) const SCRATCH: u32 = 30;
pub(super) const LAST: u32 = 31;
#[derive(Default)]
pub(super) struct Bytes(pub(super) Vec<u8>, pub(super) Locals, pub(super) Hints);

/// Branches with a known usual direction: the offset of each `if` or
/// `br_if`, and whether it is usually taken. An engine that reads them
/// moves the other arm, and its spills, out of the path that runs.
pub(super) type Hints = Vec<(u32, bool)>;

#[derive(Default, Clone, Copy)]
pub(super) struct Locals {
    pub(super) read: u32,
    pub(super) written: u32,
    pub(super) tail: Option<(u32, u64)>,
    pub(super) cyclic: bool,
    /// The shared page check of the next access, the first pointer local
    /// and which of them hold a pointer.
    pub(super) site: Option<shared::Site>,
    pub(super) pointers: u32,
    pub(super) shared: u16,
    /// The recipe standing for the arithmetic flags at this operation, if
    /// it is known and the flags word is not current.
    pub(super) status: Option<(deferred::Form, Width)>,
    pub(super) windows: words::Windows,
    pub(super) projected: bool,
    /// The region suspends itself at some call and may resume there.
    pub(super) suspends: bool,
    /// A CALL, RET or indirect jump may complete without the owner.
    pub(super) stacked: bool,
    /// Registers the finished region reads and writes, once known: a call
    /// can then suspend and resume the region where it stands.
    pub(super) masks: Option<(u32, u32)>,
    /// Every address of the region is a constant, not an offset from START.
    pub(super) absolute: bool,
    /// The local that holds the packed entry a suspended region resumes at.
    pub(super) again: Option<u32>,
    /// The local that holds where the innermost inlined call returns to.
    pub(super) inlined: Option<u32>,
    /// The declared locals behind LAST: how many, and which are i64.
    pub(super) extra: (u32, u64),
    pub(super) batch: Option<Batch>,
    /// Scratch vectors behind every other local. None outlives the
    /// operation or run that fills it.
    pub(super) vectors: u8,
}
impl From<Vec<u8>> for Bytes {
    fn from(bytes: Vec<u8>) -> Self { Self(bytes, Locals::default(), Hints::new()) }
}
impl Bytes {
    #[inline(never)]
    pub(super) fn byte(&mut self, n: u8) {
        self.0.push(n);
    }
    pub(super) fn u(&mut self, mut v: u64) {
        loop {
            let byte = (v & 127) as u8;
            v >>= 7;
            self.byte(byte | if v == 0 { 0 } else { 128 });
            if v == 0 {
                break;
            }
        }
    }
    pub(super) fn s(&mut self, mut v: i64) {
        loop {
            let byte = (v & 127) as u8;
            v >>= 7;
            let done = (v == 0 && byte & 64 == 0) || (v == -1 && byte & 64 != 0);
            self.byte(byte | if done { 0 } else { 128 });
            if done {
                break;
            }
        }
    }
    pub(super) fn name(&mut self, s: &str) {
        self.u(s.len() as u64);
        self.0.extend_from_slice(s.as_bytes());
    }
    pub(super) fn section(&mut self, id: u8, b: Bytes) {
        self.byte(id);
        self.u(b.0.len() as u64);
        self.0.extend_from_slice(&b.0);
    }
    /// The next opcode is a branch that is usually taken, or usually not.
    pub(super) fn likely(&mut self, taken: bool) {
        self.2.push((self.0.len() as u32, taken));
    }
    pub(super) fn op(&mut self, opcode: u8) {
        self.byte(opcode);
    }
    pub(super) fn local(&mut self, i: u32) {
        if i < u32::BITS { self.1.read |= 1 << i; }
        self.op(0x20);
        self.u(i as u64);
    }
    pub(super) fn set(&mut self, i: u32) {
        if i <= FLAGS { self.1.written |= 1 << i; }
        self.op(0x21);
        self.u(i as u64);
    }
    pub(super) fn i32(&mut self, v: i32) {
        self.op(0x41);
        self.s(v as i64);
    }
    pub(super) fn i64(&mut self, v: u64) {
        self.op(0x42);
        self.s(v as i64);
    }
    pub(super) fn mask(&mut self, w: Width) {
        if w == Width::Dword {
            self.0.extend([0xa7, 0xad]); // wrap to i32, then zero-extend
        } else if w != Width::Qword {
            self.i64(w.mask());
            self.op(0x83);
        }
    }
    pub(super) fn sign_extend(&mut self, w: Width) {
        match w {
            Width::Byte => self.op(0xc2),
            Width::Word => self.op(0xc3),
            Width::Dword => self.op(0xc4),
            Width::Qword => {}
        }
    }
    pub(super) fn load(&mut self, offset: u32) {
        self.local(CPU);
        self.op(0x29);
        self.u(3);
        self.u(offset as u64);
    }
    pub(super) fn value(&mut self, o: Operand, w: Width) {
        match o {
            Operand::Register(r) => {
                self.local(REGS + r.index as u32);
                if r.high {
                    self.i64(8);
                    self.op(0x88);
                }
                self.mask(w);
            }
            Operand::Immediate(v) => self.i64(v & w.mask()),
            Operand::Memory(_) => self.local(LOADED),
        }
    }
    pub(super) fn write_scratch(&mut self, r: Register, w: Width) {
        self.local(SCRATCH);
        self.op(0x29);
        self.u(3);
        self.u(0);
        self.write(r, w);
    }
    pub(super) fn write(&mut self, r: Register, w: Width) {
        self.mask(w);
        self.write_lane(r, w);
    }
    // The value on the operand stack already fits in its guest lane.
    pub(super) fn write_lane(&mut self, r: Register, w: Width) {
        if matches!(w, Width::Byte | Width::Word) {
            let shift = if r.high { 8 } else { 0 };
            if shift != 0 {
                self.i64(shift);
                self.op(0x86);
            }
            self.local(REGS + r.index as u32);
            self.i64(!(w.mask() << shift));
            self.op(0x83);
            self.op(0x84);
        }
        self.set(REGS + r.index as u32);
    }
    pub(super) fn flag(&mut self, mask: u64, build: impl FnOnce(&mut Self)) {
        if mask != 0 {
            build(self);
            self.op(0x84);
        }
    }
}
