//! Compile closed register tapes into one generated span. Packed and FP
//! spans use the same grant, retirement, frame, and exact continuation.
use super::{Shape, Step};
use crate::{execution::compiled_code::frame_offset, cpu::{Cpu, AF, OF, PF, SF, ZF}, compiler::region::Operation};
use crate::compiler::wasm::{Bytes, Plan, xmm_bitlap, xmm_loop::{shuffle, simd}};
mod cursor;
mod integral;
mod packed;

const FRAME: u32 = 0;
const BUDGET: u32 = 1;
const CPU: u32 = 2;
const TRIPS: u32 = 3;
const DONE: u32 = 4;
const REASON: u32 = 5;
const COUNT: u32 = 6;
const ENTRY_PC: u32 = 7;
const LEFT_VALUE: u32 = 8;
const RIGHT_VALUE: u32 = 9;
const VALUE: u32 = 10;
const VECTORS: u32 = 11;

fn offset(r: u8) -> u64 {
    core::mem::offset_of!(Cpu, vectors) as u64 + 16 * u64::from(r)
}
fn vector_base(shape: Shape) -> u32 {
    if shape.floating { VECTORS } else { LEFT_VALUE }
}
fn local(shape: Shape, r: u8) -> u32 {
    vector_base(shape) + (shape.live & ((1 << r) - 1)).count_ones()
}

#[inline(never)]
fn load(b: &mut Bytes, pointer: u32, op: u8, align: u64, offset: u64) {
    b.local(pointer);
    b.op(op);
    b.u(align);
    b.u(offset);
}
#[inline(never)]
fn small_block(b: &mut Bytes, op: u8) {
    b.op(op);
    b.byte(0x40);
}
#[inline(never)]
fn exponent_range(b: &mut Bytes, low: i32, high: i32) {
    b.i64(52);
    b.op(0x88); // i64.shr_u
    b.op(0xa7); // i32.wrap_i64
    b.i32(0x7ff);
    b.op(0x71);
    b.i32(low);
    b.op(0x6b);
    b.i32(high - low);
    b.op(0x4d); // i32.le_u
}
fn stack(b: &mut Bytes) {
    b.op(0x10);
    b.u(0);
}
#[inline(never)]
fn float_lane(b: &mut Bytes, shape: Shape, reg: u8, dst: u32) {
    b.local(local(shape, reg));
    simd(b, 0x21); // f64x2.extract_lane
    b.byte(0);
    b.set(dst);
}
#[inline(never)]
fn float_exponent(b: &mut Bytes, v: u32, low: i32, high: i32) {
    b.local(v);
    b.op(0xbd); // i64.reinterpret_f64
    exponent_range(b, low, high);
}

#[inline(never)]
fn or_flag(b: &mut Bytes, shift: u64) {
    b.op(0xad); // i64.extend_i32_u
    b.i64(shift);
    b.op(0x86);
    b.op(0x84);
}
#[inline(never)]
fn store_i64(b: &mut Bytes, offset: usize) {
    b.op(0x37);
    b.u(3);
    b.u(offset as u64);
}
#[inline(never)]
fn publish_dec(b: &mut Bytes, shape: Shape, post: u32) {
    b.local(CPU);
    b.local(post);
    store_i64(b, 8 * usize::from(shape.counter));
    b.local(CPU);
    load(b, CPU, 0x29, 3, core::mem::offset_of!(Cpu,flags) as u64);
    b.i64(!(OF | SF | ZF | AF | PF));
    b.op(0x83); // DEC preserves CF and every nonarithmetic flag.
    let bit = u64::from(shape.width.bits() - 1);
    b.local(post);
    b.i64((1 << bit) - 1);
    b.op(0x51);
    or_flag(b,11); // OF: (minimum signed - 1) within this width.
    b.local(post);
    b.i64(bit);
    b.op(0x88);
    b.i64(7);
    b.op(0x86);
    b.op(0x84); // SF
    b.local(post);
    b.op(0x50);
    or_flag(b,6);
    b.local(post);
    b.i64(15);
    b.op(0x83);
    b.i64(15);
    b.op(0x51);
    or_flag(b,4); // AF: result low nibble 15 means subtraction borrowed.
    b.local(post);
    b.op(0xa7);
    b.i32(255);
    b.op(0x71);
    b.op(0x69); // popcnt
    b.i32(1);
    b.op(0x71);
    b.op(0x45);
    or_flag(b,2);
    store_i64(b, core::mem::offset_of!(Cpu,flags));
}

impl Shape {
    #[cold]
    #[inline(never)]
    pub(crate) fn vector_module(self, ops: &[Operation]) -> Option<Vec<u8>> {
        // A single scalar recurrence has its own prefix proof. Its cursor
        // keeps all NOPs so a cut before or after it remains observable.
        if self.single_float.is_some() { return None; }
        let payload = ops.get(..ops.len().checked_sub(2)?)?;
        let steps: Vec<_> = payload.iter()
            .map(|op| Step::decode(op.rule.instruction)).collect::<Option<_>>()?;
        if !self.floating {
            return packed::module(self, ops, payload, &steps);
        }
        let mut fp_reads = 0u16;
        let mut vector_writes = 0u16;
        for &op in &steps {
            match op {
                Step::Nop => {}
                Step::Float {dst,src,..} => fp_reads |= (1 << dst) | (1 << src),
                Step::Packed {dst,..} | Step::Shuffle {dst,..} => vector_writes |= 1 << dst,
                Step::FromI32 {dst,..} => vector_writes |= 1 << dst,
            }
        }
        // FP-only laps keep just their low f64 lanes.
        let scalar_lanes = vector_writes == 0;
        cursor::module(self, ops, &steps, fp_reads & !vector_writes, scalar_lanes)
    }
}

#[inline(never)]
fn full_laps(b: &mut Bytes, available: u32, width: i32) {
    b.local(available);
    b.i32(width);
    b.op(0x6e);
    b.set(TRIPS);
    b.local(COUNT);
    b.i64(1);
    b.op(0x7d); // zero counter wraps; it cannot exhaust a u32 grant
    b.local(TRIPS);
    b.op(0xad);
    b.op(0x54);
    small_block(b, 0x04);
    b.local(COUNT);
    b.op(0xa7);
    b.set(TRIPS);
    b.op(0x0b);
}

#[inline(never)]
fn load_vectors(b: &mut Bytes, shape: Shape) {
    for r in 0..16 {
        if shape.live & (1 << r) != 0 {
            b.local(CPU);
            simd(b, 0);
            b.u(0);
            b.u(offset(r));
            b.set(local(shape,r));
        }
    }
}

#[inline(never)]
fn store_vectors(b: &mut Bytes, shape: Shape) {
    for r in 0..16 {
        if shape.written & (1 << r) != 0 {
            b.local(CPU);
            b.local(local(shape,r));
            simd(b,11);
            b.u(0);
            b.u(offset(r));
        }
    }
}

#[inline(never)]
fn vector_step(b: &mut Bytes, shape: Shape, op: Step) {
    match op {
        Step::Nop => {}
        Step::Packed { dst,src,opcode,swap } => {
            let (a,z) = if swap { (src,dst) } else { (dst,src) };
            b.local(local(shape,a));
            b.local(local(shape,z));
            simd(b,opcode);
            b.set(local(shape,dst));
        }
        Step::Shuffle { dst,src,control } => {
            b.local(local(shape,src));
            b.local(local(shape,src));
            shuffle(b,control);
            b.set(local(shape,dst));
        }
        _ => unreachable!(),
    }
}

#[inline(never)]
fn module(body: Bytes) -> Vec<u8> {
    let mut m = Bytes::from(b"\0asm\x01\0\0\0".to_vec());
    let mut ty = Bytes::default();
    ty.0.extend_from_slice(&[2,0x60,2,0x7f,0x7f,1,0x7f,0x60,3,0x7f,0x7e,0x7e,1,0x7f]);
    m.section(1,ty);
    let mut imports = Bytes::default();
    imports.u(2);
    imports.name("engine");
    imports.name("stack");
    imports.0.extend_from_slice(&[0,1]);
    imports.name("engine");
    imports.name("memory");
    imports.0.extend_from_slice(&[2,0,0]);
    m.section(2,imports);
    m.section(3,Bytes::from(vec![1,0]));
    let mut exports = Bytes::from(vec![2]);
    for name in ["run","resume"] {
        exports.name(name);
        exports.0.extend_from_slice(&[0,1]);
    }
    m.section(7,exports);
    let mut code = Bytes::from(vec![1]);
    code.u(body.0.len() as u64);
    code.0.extend(body.0);
    m.section(10,code);
    m.0
}
