//! Compile closed register tapes into one generated span. Packed and FP
//! spans use the same grant, retirement, frame, and exact continuation.
use super::{Shape, Step};
use crate::{code::frame_offset, cpu::{Cpu, AF, OF, PF, SF, ZF}, region::Operation};
use crate::tier::{Bytes, Plan, xmm_bitlap, xmm_loop::{shuffle, simd}};
mod packed;

const FRAME: u32 = 0;
const BUDGET: u32 = 1;
const CPU: u32 = 2;
const TRIPS: u32 = 3;
const DONE: u32 = 4;
const REASON: u32 = 5;
const COUNT: u32 = 6;
const POST: u32 = 7;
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
fn checked_stop(b: &mut Bytes, ordinal: usize) {
    b.op(0x45);
    small_block(b, 0x04);
    b.i32(ordinal as i32 + 2);
    b.set(REASON);
    b.op(0x0c);
    b.u(2); // outside the proof check and the lap loop
    b.op(0x0b);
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
fn relative_pc(b: &mut Bytes, distance: u64) {
    load(b, CPU, 0x29, 3, core::mem::offset_of!(Cpu,pc) as u64);
    b.i64(distance);
    b.op(0x7c);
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

#[inline(never)]
fn publish_clean(b: &mut Bytes, shape: Shape, branch: u64, exit: u64) {
    publish_dec(b,shape,POST);
    b.local(FRAME);
    relative_pc(b,branch);
    store_i64(b, frame_offset::LAST_PC as usize);
    b.local(POST);
    b.op(0x50);
    small_block(b,0x04);
    b.local(CPU);
    relative_pc(b,exit);
    store_i64(b, core::mem::offset_of!(Cpu,pc));
    b.op(0x0b);
}

impl Shape {
    #[cold]
    #[inline(never)]
    pub(crate) fn vector_module(self, ops: &[Operation]) -> Option<Vec<u8>> {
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
                Step::Float {dst,src,..} => fp_reads |= (1 << dst) | (1 << src),
                Step::Packed {dst,..} | Step::Shuffle {dst,..} => vector_writes |= 1 << dst,
                Step::FromI32 {..} => return None,
            }
        }
        // Pure FP shapes do not acquire a new Wasm SIMD capability.
        if vector_writes == 0 { return None; }
        let entry_normal = fp_reads & !vector_writes;
        let width = ops.len() as i32;
        let mut b = Bytes::default();
        b.u(4);
        for (n, ty) in [(4,0x7f),(2,0x7e),(3,0x7c),(self.live.count_ones(),0x7b)] {
            b.u(n.into());
            b.byte(ty);
        }
        b.local(BUDGET);
        b.op(0x45);
        small_block(&mut b, 0x04);
        b.i32(0);
        b.op(0x0f);
        b.op(0x0b);

        load(&mut b, FRAME, 0x28, 2, crate::code::frame_offset::CPU.into());
        b.set(CPU);
        load(&mut b, FRAME, 0x28, 2, frame_offset::SCRATCH.into());
        b.op(0x45);
        b.local(BUDGET);
        b.i32(width);
        b.op(0x4f); // i32.ge_u
        b.op(0x71);
        load(&mut b, CPU, 0x29, 3, core::mem::offset_of!(Cpu, flags) as u64);
        b.i64(1 << 8);
        b.op(0x83);
        b.op(0x50);
        b.op(0x71);
        load(&mut b, CPU, 0x28, 2, core::mem::offset_of!(Cpu, mxcsr) as u64);
        b.i32((3 << 13) | (1 << 12) | (1 << 5));
        b.op(0x71);
        b.i32((1 << 12) | (1 << 5));
        b.op(0x46); // i32.eq
        b.op(0x71);
        // Registers never written by a packed operation stay normal
        // after every accepted FP write. Validate their inputs once.
        for r in 0..16 {
            if entry_normal & (1 << r) != 0 {
                load(&mut b, CPU, 0x29, 0, offset(r));
                exponent_range(&mut b, 1, 2046);
                b.op(0x71);
            }
        }
        b.op(0x45);
        small_block(&mut b, 0x04);
        b.local(FRAME);
        b.local(BUDGET);
        b.op(0xad);
        b.i64(0);
        stack(&mut b); // typed precise path for guard and interior cuts
        b.op(0x0f);
        b.op(0x0b);

        load(&mut b, CPU, 0x29, 3, 8 * u64::from(self.counter));
        b.mask(self.width);
        b.set(COUNT);
        full_laps(&mut b,BUDGET,width);

        b.i32(1); // clean end of whole laps, not an arithmetic refusal
        b.set(REASON);
        load_vectors(&mut b, self);
        small_block(&mut b, 0x02);
        small_block(&mut b, 0x03);
        let mut normal = entry_normal;
        for (i, &op) in steps.iter().enumerate() {
            match op {
                Step::Float { op,dst,src } => {
                    float_lane(&mut b,self,dst,LEFT_VALUE);
                    float_lane(&mut b,self,src,RIGHT_VALUE);
                    if normal & (1 << dst) == 0 {
                        float_exponent(&mut b,LEFT_VALUE,1,2046);
                        checked_stop(&mut b,i);
                    }
                    if normal & (1 << src) == 0 && src != dst {
                        float_exponent(&mut b,RIGHT_VALUE,1,2046);
                        checked_stop(&mut b,i);
                    }
                    b.local(LEFT_VALUE);
                    b.local(RIGHT_VALUE);
                    b.op([0xa0,0xa2,0xa1,0xa3][op as usize]);
                    b.set(VALUE);
                    float_exponent(&mut b,VALUE,2,2045);
                    checked_stop(&mut b,i);
                    b.local(local(self,dst));
                    b.local(VALUE);
                    simd(&mut b, 0x22); // f64x2.replace_lane
                    b.byte(0);
                    b.set(local(self,dst));
                    normal |= (1 << src) | (1 << dst);
                }
                Step::Packed { dst,.. } | Step::Shuffle { dst,.. } => {
                    vector_step(&mut b,self,op);
                    normal &= !(1 << dst);
                }
                Step::FromI32 {..} => unreachable!(),

            }
        }
        b.local(DONE);
        b.i32(1);
        b.op(0x6a);
        b.op(0x22);
        b.u(DONE.into());
        b.local(TRIPS);
        b.op(0x49); // i32.lt_u
        b.op(0x0d);
        b.u(0);
        b.op(0x0b);
        b.op(0x0b);
        store_vectors(&mut b, self);
        b.local(COUNT);
        b.local(DONE);
        b.op(0xad);
        b.op(0x7d);
        b.mask(self.width);
        b.set(POST);
        b.local(DONE);
        b.i32(width);
        b.op(0x6c);
        b.set(TRIPS); // the actual completed guest retirements
        b.local(REASON);
        b.i32(1);
        b.op(0x46);
        b.local(TRIPS);
        b.local(BUDGET);
        b.op(0x46);
        b.local(POST);
        b.op(0x50);
        b.op(0x72);
        b.op(0x71);
        small_block(&mut b,0x04);
        let head = ops.first()?.pc;
        publish_clean(&mut b,self,ops.last()?.pc.checked_sub(head)?,self.exit.checked_sub(head)?);
        b.local(TRIPS);
        b.op(0x0f);
        b.op(0x0b);
        // The precise tail knows the exact allowed operation order.
        // Give it completed whole laps and the first refused operation,
        // never a guest address or a new stop authority.
        b.local(FRAME);
        b.local(BUDGET);
        b.op(0xad);
        b.i64(32);
        b.op(0x86); // i64.shl
        b.local(DONE);
        b.op(0xad);
        b.op(0x84); // or
        b.local(REASON);
        b.op(0xad);
        stack(&mut b);
        b.op(0x0b);
        Some(module(b))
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
    let mut m = Bytes(b"\0asm\x01\0\0\0".to_vec());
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
    m.section(3,Bytes(vec![1,0]));
    let mut exports = Bytes(vec![2]);
    for name in ["run","resume"] {
        exports.name(name);
        exports.0.extend_from_slice(&[0,1]);
    }
    m.section(7,exports);
    let mut code = Bytes(vec![1]);
    code.u(body.0.len() as u64);
    code.0.extend(body.0);
    m.section(10,code);
    m.0
}
