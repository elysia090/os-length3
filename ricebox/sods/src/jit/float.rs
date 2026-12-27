//! Scalar binary64 inside a region. The CPU keeps every XMM register, so
//! an operation loads its operands, computes with the host's own rounding
//! and stores the result. The arm takes only what it can answer exactly:
//! operands that are zero or normal, a result that is zero or away from
//! both ends of the range, and rounding to nearest with a masked precision
//! exception. The owner does the rest, with every flag and fault.
use super::*;
use crate::arch::x86::{sse::{Prefix, Sse}, ARITHMETIC, CF, ZF};

/// The operation and the operand that may be in memory.
#[derive(Clone, Copy)]
enum Float {
    /// The low lane of one register into another.
    Move(Width, u8, u8),
    FromInteger(Width, u8),
    ToInteger(Width, Register),
    Compare(u8),
    /// The smaller, or the larger, of two.
    Select(bool, u8),
    Add(bool, u8),
    Multiply(bool, u8),
    Root(u8),
}

fn lower(i: Instruction) -> Option<(Float, Operand)> {
    use Instruction::*;
    let (op, src) = match i {
        ScalarFloat(0x10, w, r, src @ Operand::Register(other)) => (Float::Move(w, r, other.index), src),
        ScalarFloat(0x11, w, r, src @ Operand::Register(other)) => (Float::Move(w, other.index, r), src),
        SignedIntToDouble(w @ (Width::Dword | Width::Qword), r, src) => (Float::FromInteger(w, r), src),
        TruncateDouble(w @ (Width::Dword | Width::Qword), r, src) => (Float::ToInteger(w, r), src),
        CompareDoubles(_, r, src) => (Float::Compare(r), src),
        MinDouble(r, src) => (Float::Select(false, r), src),
        MaxDouble(r, src) => (Float::Select(true, r), src),
        NormalScalarMath(op @ (0 | 2), r, src) => (Float::Add(op == 2, r), src),
        NormalScalarMath(op @ (1 | 3), r, src) => (Float::Multiply(op == 3, r), src),
        Sse(self::Sse { prefix: Prefix::Double, opcode: 0x51, register, source, .. }) => (Float::Root(register), source),
        _ => return None,
    };
    matches!(src, Operand::Register(_) | Operand::Memory(_)).then_some((op, src))
}

/// Whether the region has an arm of its own for this operation.
pub(super) fn known(i: Instruction) -> bool { lower(i).is_some() }

const MXCSR: u32 = core::mem::offset_of!(crate::arch::x86::Cpu, mxcsr) as u32;
const NEAREST: i32 = 3 << 13;
const MASKED: i32 = 1 << 12;
const INEXACT: i32 = 1 << 5;
pub(super) const LEAST: f64 = f64::MIN_POSITIVE;

pub(super) fn constant(b: &mut Bytes, v: f64) {
    b.op(0x44);
    b.0.extend(v.to_le_bytes());
}

/// The scratch vectors X, Y and Z each hold one double.
#[derive(Clone, Copy)]
struct Slot(u32);

impl Slot {
    fn get(self, b: &mut Bytes) {
        b.local(self.0);
        xmm_loop::simd(b, 0x21); // f64x2.extract_lane
        b.byte(0);
    }
    fn set(self, b: &mut Bytes) {
        xmm_loop::simd(b, 0x14); // f64x2.splat
        b.set(self.0);
    }
    fn size(self, b: &mut Bytes) {
        self.get(b);
        b.op(0x99); // f64.abs
    }
    fn zero(self, b: &mut Bytes) {
        self.get(b);
        constant(b, 0.0);
        b.op(0x61);
    }
    /// Zero or at least `least` in size: neither a NaN nor a denormal.
    fn plain(self, b: &mut Bytes) {
        self.size(b);
        constant(b, LEAST);
        b.op(0x66);
        self.zero(b);
        b.op(0x72);
    }
    fn load(self, b: &mut Bytes, register: u8) {
        b.local(CPU);
        b.memarg(0x2b, 3, xmm_loop::offset(register) as u32);
        self.set(b);
    }
    fn store(self, b: &mut Bytes, register: u8) {
        b.local(CPU);
        self.get(b);
        b.memarg(0x39, 3, xmm_loop::offset(register) as u32);
    }
}

pub(super) fn unless(b: &mut Bytes) {
    b.op(0x45);
    b.likely(false);
    b.reject();
}

/// Record a rounding, whose condition is on the stack.
fn rounded(b: &mut Bytes) {
    b.0.extend([0x04, 0x40]);
    b.local(CPU);
    b.local(CPU);
    b.memarg(0x28, 2, MXCSR);
    b.i32(INEXACT);
    b.op(0x72);
    b.memarg(0x36, 2, MXCSR);
    b.op(0x0b);
}

/// Rounding to nearest with precision masked, and `sticky` flags in it.
fn control(b: &mut Bytes, sticky: i32) {
    b.local(CPU);
    b.memarg(0x28, 2, MXCSR);
    b.i32(NEAREST | MASKED | sticky);
    b.op(0x71);
    b.i32(MASKED | sticky);
    b.op(0x46);
}

impl Bytes {
    /// Inside two open blocks: leaving the inner one takes the owner.
    pub(super) fn float_hit(&mut self, lookup: u64, o: &crate::jit::region::Operation, entry: u64) {
        let (op, src) = lower(o.rule.instruction).unwrap();
        self.1.vectors = self.1.vectors.max(3);
        let first = LAST + 1 + self.1.extra.0;
        let [x, y, z] = [Slot(first), Slot(first + 1), Slot(first + 2)];
        if let Operand::Memory(a) = src {
            let w = if let Float::FromInteger(w, _) = op { w } else { Width::Qword };
            self.address(a, o, entry);
            self.set(LOADED);
            self.read_word(lookup, w);
        }
        let b = self;
        let source = |b: &mut Bytes, slot: Slot| match src {
            Operand::Register(r) => slot.load(b, r.index),
            _ => {
                b.local(LOADED);
                b.op(0xbf); // f64.reinterpret_i64
                slot.set(b);
            }
        };
        match op {
            Float::Move(w, dst, src) => {
                let (load, store) = if w == Width::Qword { (0x29, 0x37) } else { (0x35, 0x3e) };
                b.local(CPU);
                b.local(CPU);
                b.memarg(load, 2, xmm_loop::offset(src) as u32);
                b.memarg(store, 2, xmm_loop::offset(dst) as u32);
            }
            Float::FromInteger(w, dst) => {
                if let Operand::Register(_) = src {
                    b.value(src, w);
                    b.set(LOADED);
                }
                if w == Width::Qword {
                    // Every integer of 53 bits is a double.
                    b.local(LOADED);
                    b.i64(1 << 53);
                    b.op(0x7c);
                    b.i64(1 << 54);
                    b.op(0x58);
                    unless(b);
                }
                b.local(CPU);
                b.local(LOADED);
                if w == Width::Qword { b.op(0xb9); } else { b.0.extend([0xa7, 0xb7]); }
                b.memarg(0x39, 3, xmm_loop::offset(dst) as u32);
            }
            Float::ToInteger(w, dst) => {
                source(b, x);
                x.plain(b);
                x.size(b);
                constant(b, if w == Width::Qword { 9223372036854775808.0 } else { 2147483648.0 });
                b.op(0x63);
                b.op(0x71);
                b.local(CPU);
                b.memarg(0x28, 2, MXCSR);
                b.i32(MASKED);
                b.op(0x71);
                b.i32(0);
                b.op(0x47);
                b.op(0x71);
                unless(b);
                x.get(b);
                b.op(0xb0); // i64.trunc_f64_s
                b.op(0x22);
                b.u(CARRY.into());
                b.op(0xb9);
                x.get(b);
                b.op(0x62);
                rounded(b);
                b.local(CARRY);
                b.write(dst, w);
            }
            Float::Compare(dst) => {
                x.load(b, dst);
                source(b, y);
                x.plain(b);
                y.plain(b);
                b.op(0x71);
                unless(b);
                b.local(FLAGS);
                b.i64(!ARITHMETIC);
                b.op(0x83);
                for (order, flag) in [(0x63, CF), (0x61, ZF)] {
                    x.get(b);
                    y.get(b);
                    b.op(order);
                    b.op(0xad);
                    b.i64(flag.trailing_zeros().into());
                    b.0.extend([0x86, 0x84]);
                }
                b.set(FLAGS);
            }
            Float::Select(larger, dst) => {
                x.load(b, dst);
                source(b, y);
                x.plain(b);
                y.plain(b);
                b.op(0x71);
                unless(b);
                // Two zeros are equal, and then the source is the answer.
                b.local(CPU);
                x.get(b);
                y.get(b);
                x.get(b);
                y.get(b);
                b.op(if larger { 0x64 } else { 0x63 });
                b.op(0x1b);
                b.memarg(0x39, 3, xmm_loop::offset(dst) as u32);
            }
            Float::Root(dst) => {
                source(b, x);
                // No root of a normal number is near an end of the range.
                x.get(b);
                constant(b, LEAST);
                b.op(0x66);
                x.get(b);
                constant(b, f64::MAX);
                b.op(0x65);
                b.op(0x71);
                control(b, INEXACT);
                b.op(0x71);
                x.zero(b);
                b.op(0x72);
                unless(b);
                x.get(b);
                b.op(0x9f);
                z.set(b);
                z.store(b, dst);
            }
            Float::Add(_, dst) | Float::Multiply(_, dst) => {
                x.load(b, dst);
                source(b, y);
                x.get(b);
                y.get(b);
                b.op(match op {
                    Float::Add(false, _) => 0xa0,
                    Float::Add(true, _) => 0xa1,
                    Float::Multiply(false, _) => 0xa2,
                    _ => 0xa3,
                });
                z.set(b);
                x.plain(b);
                y.plain(b);
                b.op(0x71);
                z.size(b);
                constant(b, f64::MAX);
                b.op(0x65);
                b.op(0x71);
                // A result this large was not tiny before it was rounded.
                // A zero is exact: a difference of equals, or a factor.
                z.size(b);
                constant(b, 2.0 * LEAST);
                b.op(0x66);
                z.zero(b);
                match op {
                    Float::Multiply(divide, _) => {
                        x.zero(b);
                        if !divide {
                            y.zero(b);
                            b.op(0x72);
                        }
                        b.op(0x71);
                    }
                    _ => {}
                }
                b.op(0x72);
                b.op(0x71);
                if matches!(op, Float::Multiply(..)) {
                    control(b, INEXACT);
                    b.op(0x71);
                    unless(b);
                } else {
                    control(b, 0);
                    b.op(0x71);
                    unless(b);
                    // The error of a sum is a double: recover it exactly.
                    // (x - (z - t)) + (±y - t), where t = z - x.
                    x.get(b);
                    z.get(b);
                    z.get(b);
                    x.get(b);
                    b.0.extend([0xa1, 0xa1, 0xa1]);
                    y.get(b);
                    if matches!(op, Float::Add(true, _)) { b.op(0x9a); }
                    z.get(b);
                    x.get(b);
                    b.0.extend([0xa1, 0xa1, 0xa0]);
                    constant(b, 0.0);
                    b.op(0x62);
                    rounded(b);
                }
                z.store(b, dst);
            }
        }
    }
}
