//! The x87 stack inside a region: loads, stores, sums and products. The
//! arm takes what is exact in the 64 bits of a register, so there is nothing
//! to round, and no flag, no empty and no full register to report. Integers
//! and their products with small numbers are. The owner does the rest.
use super::*;
use super::float::{constant, unless, LEAST};
use crate::arch::x86::{Cpu, x87::{Fpu, X87, C1, SUMMARY}};
use core::mem::offset_of;

const FPU: usize = offset_of!(Cpu, fpu);
const REGISTERS: u32 = (FPU + offset_of!(Fpu, registers)) as u32;
const TAGS: u32 = (FPU + offset_of!(Fpu, tags)) as u32;
const STATE: u32 = (FPU + offset_of!(Fpu, barred)) as u32;
const CONTROL: u32 = (FPU + offset_of!(Fpu, control)) as u32;
const STATUS: u32 = (FPU + offset_of!(Fpu, status)) as u32;
const TOP: i32 = 7 << 11;
/// Exponent of a register whose significand is an integer.
const WHOLE: u64 = 16383 + 63;

#[derive(Clone, Copy)]
enum Extended {
    LoadInteger(Width, Address),
    LoadReal(Width, Address),
    StoreInteger(Width, Address, bool),
    StoreReal(Width, Address, bool),
    /// The field of D8, the other operand, the result and whether to pop.
    Arithmetic(u8, Other, u8, bool),
}
#[derive(Clone, Copy)]
enum Other { Integer(Width, Address), Register(u8) }

fn lower(i: Instruction) -> Option<Extended> {
    use Extended::*;
    let Instruction::X87(op) = i else { return None };
    let (dword, qword, word) = (Width::Dword, Width::Qword, Width::Word);
    Some(match op {
        X87::Memory(op @ (1 | 5), 0, a) => LoadReal(if op == 1 { dword } else { qword }, a),
        X87::Memory(op @ (1 | 5), field @ (2 | 3), a) => StoreReal(if op == 1 { dword } else { qword }, a, field == 3),
        X87::Memory(3, 0, a) => LoadInteger(dword, a),
        X87::Memory(7, 0, a) => LoadInteger(word, a),
        X87::Memory(7, 5, a) => LoadInteger(qword, a),
        X87::Memory(op @ (3 | 7), field @ 1..=3, a) => StoreInteger(if op == 3 { dword } else { word }, a, field != 2),
        X87::Memory(5, 1, a) | X87::Memory(7, 7, a) => StoreInteger(qword, a, true),
        X87::Memory(op @ (2 | 6), field @ (0 | 1 | 4 | 5), a) =>
            Arithmetic(field, Other::Integer(if op == 2 { dword } else { word }, a), 0, false),
        X87::Register(op @ (0 | 4 | 6), code) if matches!(code >> 3 & 7, 0 | 1 | 4 | 5) =>
            Arithmetic(code >> 3 & 7, Other::Register(code & 7), if op == 0 { 0 } else { code & 7 }, op == 6),
        _ => return None,
    })
}

pub(super) fn known(i: Instruction) -> bool { lower(i).is_some() }

fn simd(b: &mut Bytes, op: u8, lane: u8) {
    xmm_loop::simd(b, op);
    b.byte(lane);
}

/// A scratch vector: the significand of a register, then sign and exponent.
#[derive(Clone, Copy)]
struct Pair(u32);

impl Pair {
    fn get(self, b: &mut Bytes, lane: u8) {
        b.local(self.0);
        simd(b, 0x1d, lane); // i64x2.extract_lane
    }
    /// From both halves on the stack.
    fn set(self, b: &mut Bytes) {
        b.set(CARRY);
        xmm_loop::simd(b, 0x12); // i64x2.splat
        b.local(CARRY);
        simd(b, 0x1e, 1); // i64x2.replace_lane
        b.set(self.0);
    }
    fn exponent(self, b: &mut Bytes) {
        self.get(b, 1);
        b.i64(0x7fff);
        b.op(0x83);
    }
    fn sign(self, b: &mut Bytes) {
        self.get(b, 1);
        b.i64(0x8000);
        b.op(0x83);
    }
    fn load(self, b: &mut Bytes, i: u8) {
        have(b, i);
        unless(b);
        address(b, i);
        b.memarg(0x29, 0, REGISTERS);
        address(b, i);
        b.memarg(0x33, 0, REGISTERS + 8);
        self.set(b);
        // A normal number or a zero.
        self.get(b, 0);
        b.i64(0);
        b.op(0x53);
        self.exponent(b);
        b.i64(1);
        b.op(0x7d);
        b.i64(0x7ffe);
        b.0.extend([0x54, 0x71]);
        self.get(b, 0);
        self.exponent(b);
        b.0.extend([0x84, 0x50, 0x72]);
        unless(b);
    }
    fn store(self, b: &mut Bytes, i: u8) {
        address(b, i);
        self.get(b, 0);
        b.memarg(0x37, 0, REGISTERS);
        address(b, i);
        self.get(b, 1);
        b.memarg(0x3d, 0, REGISTERS + 8);
    }
    /// The integer on the stack.
    fn integer(self, b: &mut Bytes) {
        b.op(0x22);
        b.u(LOADED.into());
        b.local(LOADED);
        b.i64(63);
        b.0.extend([0x87, 0x85]);
        b.local(LOADED);
        b.i64(63);
        b.0.extend([0x87, 0x7d]); // the size
        b.op(0x22);
        b.u(CARRY.into());
        b.local(CARRY);
        b.op(0x79);
        b.op(0x86);
        b.i64(WHOLE);
        b.local(CARRY);
        b.0.extend([0x79, 0x7d]);
        b.local(LOADED);
        b.i64(48);
        b.op(0x88);
        b.i64(0x8000);
        b.0.extend([0x83, 0x84]);
        b.i64(0);
        b.local(LOADED);
        b.0.extend([0x50, 0x45, 0x1b]); // zero has no exponent
        self.set(b);
    }
    /// The integer this is, below 2^62 in size.
    fn whole(self, b: &mut Bytes) {
        let shift = |b: &mut Bytes| {
            b.i64(WHOLE);
            self.exponent(b);
            b.op(0x7d);
        };
        shift(b);
        b.i64(2);
        b.op(0x7d);
        b.i64(62);
        b.op(0x54);
        self.get(b, 0);
        shift(b);
        b.op(0x88);
        shift(b);
        b.op(0x86);
        self.get(b, 0);
        b.0.extend([0x51, 0x71]);
        self.get(b, 0);
        self.get(b, 1);
        b.0.extend([0x84, 0x50, 0x72]);
        unless(b);
        self.get(b, 0);
        shift(b);
        b.op(0x88);
        // Its negative where the sign is set.
        self.get(b, 1);
        b.i64(48);
        b.op(0x86);
        b.i64(63);
        b.op(0x87);
        b.op(0x22);
        b.u(CARRY.into());
        b.op(0x85);
        b.local(CARRY);
        b.op(0x7d);
    }
}

/// The physical number of ST(i).
fn number(b: &mut Bytes, i: u8) {
    b.local(CPU);
    b.memarg(0x2f, 1, STATUS);
    b.i32(11);
    b.op(0x76);
    if i != 0 { b.i32(i.into()); b.op(0x6a); }
    b.i32(7);
    b.op(0x71);
}
fn address(b: &mut Bytes, i: u8) {
    b.local(CPU);
    number(b, i);
    b.i32(10);
    b.0.extend([0x6c, 0x6a]);
}
/// Whether ST(i) holds something.
fn have(b: &mut Bytes, i: u8) {
    b.local(CPU);
    b.memarg(0x2d, 0, TAGS);
    number(b, i);
    b.op(0x76);
    b.i32(1);
    b.op(0x71);
}
/// Clear C1 and turn the stack by so many registers.
fn turn(b: &mut Bytes, by: i32) {
    b.local(CPU);
    b.local(CPU);
    b.memarg(0x2f, 1, STATUS);
    b.i32(!(TOP | i32::from(C1)));
    b.op(0x71);
    b.local(CPU);
    b.memarg(0x2f, 1, STATUS);
    if by != 0 { b.i32(by << 11); b.op(0x6a); }
    b.i32(TOP);
    b.0.extend([0x71, 0x72]);
    b.memarg(0x3b, 1, STATUS);
}
fn pop(b: &mut Bytes) {
    b.local(CPU);
    b.local(CPU);
    b.memarg(0x2d, 0, TAGS);
    b.i32(!1);
    number(b, 0);
    b.0.extend([0x77, 0x71]); // rotate left
    b.memarg(0x3a, 0, TAGS);
}
/// Leave a store or a result: C1 is clear, and the top may go.
fn done(b: &mut Bytes, pops: bool) {
    if pops { pop(b); }
    turn(b, i32::from(pops));
}
fn push(b: &mut Bytes, value: Pair) {
    value.store(b, 7);
    b.local(CPU);
    b.local(CPU);
    b.memarg(0x2d, 0, TAGS);
    b.i32(1);
    number(b, 7);
    b.0.extend([0x74, 0x72]);
    b.memarg(0x3a, 0, TAGS);
    turn(b, 7);
}

impl Bytes {
    /// Inside two open blocks: leaving the inner one takes the owner.
    pub(super) fn extended_hit(&mut self, lookup: u64, o: &crate::jit::region::Operation, entry: u64) {
        let op = lower(o.rule.instruction).unwrap();
        self.1.vectors = self.1.vectors.max(3);
        let first = LAST + 1 + self.1.extra.0;
        let [x, y, z] = [Pair(first), Pair(first + 1), Pair(first + 2)];
        let b = self;
        // The unit is there and no exception waits.
        b.local(CPU);
        b.memarg(0x2d, 0, STATE);
        b.local(CPU);
        b.memarg(0x2f, 1, STATUS);
        b.i32(SUMMARY.into());
        b.0.extend([0x71, 0x72]);
        b.likely(false);
        b.reject();
        let read = |b: &mut Bytes, w: Width, a: Address| {
            b.address(a, o, entry);
            b.set(LOADED);
            b.read_word(lookup, w);
        };
        match op {
            Extended::LoadInteger(w, a) => {
                have(b, 7);
                b.likely(false);
                b.reject();
                read(b, w, a);
                b.local(LOADED);
                b.sign_extend(w);
                x.integer(b);
                push(b, x);
            }
            Extended::LoadReal(w, a) => {
                have(b, 7);
                b.likely(false);
                b.reject();
                read(b, w, a);
                if w == Width::Dword {
                    // Every single is a double.
                    b.local(LOADED);
                    b.0.extend([0xa7, 0xbe, 0xbb, 0xbd]);
                    b.set(LOADED);
                }
                let size = |b: &mut Bytes| {
                    b.local(LOADED);
                    b.0.extend([0xbf, 0x99]);
                };
                size(b);
                constant(b, if w == Width::Dword { f32::MIN_POSITIVE.into() } else { LEAST });
                b.op(0x66);
                size(b);
                constant(b, f64::MAX);
                b.0.extend([0x65, 0x71]);
                size(b);
                constant(b, 0.0);
                b.0.extend([0x61, 0x72]);
                unless(b);
                // The hidden bit and the bias, unless it is a zero.
                b.local(LOADED);
                b.i64(11);
                b.op(0x86);
                b.i64(1 << 63);
                b.op(0x84);
                b.i64(0);
                size(b);
                constant(b, 0.0);
                b.0.extend([0x62, 0x1b]);
                b.local(LOADED);
                b.i64(52);
                b.op(0x88);
                b.i64(0x7ff);
                b.op(0x83);
                b.i64(16383 - 1023);
                b.op(0x7c);
                b.i64(0);
                size(b);
                constant(b, 0.0);
                b.0.extend([0x62, 0x1b]);
                b.local(LOADED);
                b.i64(48);
                b.op(0x88);
                b.i64(0x8000);
                b.0.extend([0x83, 0x84]);
                x.set(b);
                push(b, x);
            }
            Extended::StoreInteger(w, a, pops) => {
                x.load(b, 0);
                x.whole(b);
                b.op(0x22);
                b.u(CARRY.into());
                b.local(CARRY);
                b.sign_extend(w);
                b.op(0x51);
                unless(b);
                b.store_extended(lookup, w, a, o, entry);
                done(b, pops);
            }
            Extended::StoreReal(w, a, pops) => {
                let (spare, bias, most, fraction) = if w == Width::Qword { (11, 1023, 2046, 52) } else { (40, 127, 254, 23) };
                x.load(b, 0);
                x.get(b, 0);
                b.i64((1 << spare) - 1);
                b.0.extend([0x83, 0x50]);
                x.exponent(b);
                b.i64(16383 - bias + 1);
                b.op(0x7d);
                b.i64(most);
                b.op(0x54);
                x.get(b, 0);
                b.0.extend([0x50, 0x72, 0x71]);
                unless(b);
                x.get(b, 0);
                b.i64(spare);
                b.op(0x88);
                b.i64((1 << fraction) - 1);
                b.op(0x83);
                x.exponent(b);
                b.i64(16383 - bias);
                b.op(0x7d);
                b.i64(fraction);
                b.op(0x86);
                b.i64(0);
                x.get(b, 0);
                b.0.extend([0x50, 0x45, 0x1b, 0x84]);
                x.sign(b);
                b.i64(w.bits() as u64 - 16);
                b.0.extend([0x86, 0x84]);
                b.set(CARRY);
                b.store_extended(lookup, w, a, o, entry);
                done(b, pops);
            }
            Extended::Arithmetic(field, other, to, pops) => {
                // To nearest, in all 64 bits: an exact zero is positive.
                b.local(CPU);
                b.memarg(0x2f, 1, CONTROL);
                b.i32(0xf00);
                b.op(0x71);
                b.i32(0x300);
                b.op(0x46);
                unless(b);
                match other {
                    Other::Register(i) => y.load(b, i),
                    Other::Integer(w, a) => {
                        read(b, w, a);
                        b.local(LOADED);
                        b.sign_extend(w);
                        y.integer(b);
                    }
                }
                x.load(b, 0);
                if field == 1 {
                    // The odd parts have at most 64 bits together.
                    for p in [x, y] { p.get(b, 0); b.op(0x7a); }
                    b.op(0x7c);
                    b.op(0x22);
                    b.u(LOADED.into());
                    b.i64(64);
                    b.op(0x5a);
                    unless(b);
                    for p in [x, y] {
                        p.get(b, 0);
                        p.get(b, 0);
                        b.0.extend([0x7a, 0x88]);
                    }
                    b.op(0x7e);
                    b.set(CARRY);
                    // Its exponent without the shift: LOADED, or zero for zero.
                    b.local(LOADED);
                    x.exponent(b);
                    y.exponent(b);
                    b.0.extend([0x7c, 0x7c]);
                    b.i64(WHOLE);
                    b.op(0x7d);
                    b.local(CARRY);
                    b.0.extend([0x79, 0x7d]);
                    b.set(LOADED);
                    b.local(LOADED);
                    b.i64(1);
                    b.op(0x7d);
                    b.i64(0x7ffe);
                    b.op(0x54);
                    b.local(CARRY);
                    b.0.extend([0x50, 0x72]);
                    unless(b);
                    b.local(CARRY);
                    b.local(CARRY);
                    b.0.extend([0x79, 0x86]);
                    b.local(LOADED);
                    b.i64(0);
                    b.local(CARRY);
                    b.0.extend([0x50, 0x45, 0x1b]);
                    x.sign(b);
                    y.sign(b);
                    b.0.extend([0x85, 0x84]);
                    z.set(b);
                } else {
                    x.whole(b);
                    b.set(LOADED);
                    y.whole(b);
                    b.set(CARRY);
                    let (left, right) = if field == 5 { (CARRY, LOADED) } else { (LOADED, CARRY) };
                    b.local(left);
                    b.local(right);
                    b.op(if field == 0 { 0x7c } else { 0x7d });
                    z.integer(b);
                }
                z.store(b, to);
                done(b, pops);
            }
        }
    }

    /// CARRY to memory, unless the page misses.
    fn store_extended(&mut self, lookup: u64, w: Width, a: Address, o: &crate::jit::region::Operation, entry: u64) {
        self.address(a, o, entry);
        self.set(LOADED);
        self.write_pointer(lookup, w);
        self.local(CARRY);
        self.memarg(match w { Width::Word => 0x3d, Width::Dword => 0x3e, _ => 0x37 }, 0, 0);
    }
}
