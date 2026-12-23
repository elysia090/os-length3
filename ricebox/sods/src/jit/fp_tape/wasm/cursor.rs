//! Exact short cuts and whole laps share local vector and countdown state.
use super::*;

const PC: u64 = core::mem::offset_of!(Cpu, pc) as u64;
const FLAGS: u64 = core::mem::offset_of!(Cpu, flags) as u64;
const MXCSR: u64 = core::mem::offset_of!(Cpu, mxcsr) as u64;

#[derive(Clone, Copy)]
struct Cursor {
    left: u32,
    ordinal: u32,
    decremented: u32,
    used: u32,
    entry: u32,
    last: u32,
    next: u32,
    integer_inputs: u16,
    exact: Option<u32>,
    scalar_lanes: bool,
}

impl Cursor {
    fn new(shape: Shape, steps: &[Step], proof: bool, scalar_lanes: bool) -> Self {
        let mut integer_inputs = 0;
        for &step in steps {
            if let Step::FromI32 {src,..} = step && src != shape.counter {
                integer_inputs |= 1 << src;
            }
        }
        let left = VECTORS + shape.live.count_ones();
        let last = left + 4 + u32::from(proof);
        Self {
            left, ordinal: left + 1, decremented: left + 2, used: left + 3,
            entry: ENTRY_PC, last, next: last + 1, integer_inputs,
            exact: proof.then_some(left + 4), scalar_lanes,
        }
    }

    fn load_lanes(self, b: &mut Bytes, shape: Shape) {
        if !self.scalar_lanes {
            load_vectors(b,shape);
            return;
        }
        for reg in 0..16 {
            if shape.live & (1 << reg) != 0 {
                load(b,CPU,0x2b,3,offset(reg)); // f64.load
                b.set(local(shape,reg));
            }
        }
    }

    fn store_lanes(self, b: &mut Bytes, shape: Shape) {
        if !self.scalar_lanes {
            store_vectors(b,shape);
            return;
        }
        for reg in 0..16 {
            if shape.written & (1 << reg) != 0 {
                b.local(CPU);
                b.local(local(shape,reg));
                b.op(0x39); // f64.store; the untouched high lane is never copied
                b.u(3);
                b.u(offset(reg));
            }
        }
    }

    fn read_fp(self, b: &mut Bytes, shape: Shape, reg: u8, output: u32) {
        if self.scalar_lanes {
            b.local(local(shape,reg));
            b.set(output);
        } else {
            float_lane(b,shape,reg,output);
        }
    }

    fn write_fp(self, b:&mut Bytes, shape:Shape, reg:u8) {
        if !self.scalar_lanes { b.local(local(shape,reg)); }
        b.local(VALUE);
        if !self.scalar_lanes {
            simd(b,0x22);
            b.byte(0);
        }
        b.set(local(shape,reg));
    }

    fn integer(self, src: u8) -> u32 {
        self.next + 1 + (self.integer_inputs & ((1 << src) - 1)).count_ones()
    }

    fn debit(self, b: &mut Bytes, by: impl FnOnce(&mut Bytes)) {
        b.local(self.left);
        by(b);
        b.op(0x6b);
        b.set(self.left);
    }

    fn mark(self, b: &mut Bytes, last: u64, next: u64, ordinal: usize) {
        b.i64(last);
        b.set(self.last);
        b.i64(next);
        b.set(self.next);
        b.i32(ordinal as i32);
        b.set(self.ordinal);
    }

    fn decrement(self, b: &mut Bytes, shape: Shape, by: impl FnOnce(&mut Bytes)) {
        b.local(COUNT);
        by(b);
        b.op(0x7d);
        b.mask(shape.width);
        b.set(COUNT);
        b.i32(1);
        b.set(self.decremented);
    }

    fn branch(self, b: &mut Bytes, width: usize, branch: u64, exit: u64, use_count: bool) {
        b.i64(branch);
        b.set(self.last);
        b.i32(width as i32);
        b.i32(0);
        b.local(COUNT);
        b.op(0x50);
        if !use_count {
            load(b, CPU, 0x29, 3, FLAGS);
            b.i64(ZF);
            b.op(0x83);
            b.op(0x50);
            b.op(0x45);
            b.local(self.decremented);
            b.op(0x1b);
        }
        b.op(0x1b);
        b.set(self.ordinal);
        b.i64(exit);
        b.i64(0);
        b.local(self.ordinal);
        b.op(0x1b);
        b.set(self.next);
    }

    fn write_pc(self, b: &mut Bytes, base: u32, to: usize, from: u32) {
        b.local(base);
        b.local(self.entry);
        b.local(from);
        b.op(0x7c);
        store_i64(b, to);
    }

    fn publish(self, b: &mut Bytes, shape: Shape) {
        b.local(BUDGET);
        b.local(self.left);
        b.op(0x6b);
        b.op(0x22);
        b.u(self.used.into());
        small_block(b, 0x04);
        self.store_lanes(b, shape);
        b.local(self.decremented);
        small_block(b, 0x04);
        publish_dec(b, shape, COUNT);
        b.op(0x0b);
        self.write_pc(b, FRAME, frame_offset::LAST_PC as usize, self.last);
        self.write_pc(b, CPU, PC as usize, self.next);
        b.op(0x0b);

        // Only a numerical proof refusal enters the exact evaluator.
        // No PC, vector, counter or flags are published between an
        // ordinary interior suffix and the next whole lap.
        b.local(REASON);
        small_block(b, 0x04);
        b.local(FRAME);
        b.local(self.next);
        b.i64(32);
        b.op(0x86); // use the exact plan-relative cursor, never a guest address
        b.local(self.ordinal);
        b.op(0xad);
        b.op(0x84);
        store_i64(b, frame_offset::SCRATCH as usize);
        b.local(FRAME);
        b.local(self.left);
        b.op(0xad);
        b.i64(0);
        stack(b);
        b.op(0x22);
        b.u(TRIPS.into());
        b.op(0x45);
        b.local(self.used);
        b.op(0x45);
        b.op(0x45);
        b.op(0x71);
        small_block(b, 0x04);
        self.write_pc(b, FRAME, frame_offset::LAST_PC as usize, self.last);
        b.op(0x0b);
        b.local(self.used);
        b.local(TRIPS);
        b.op(0x6a);
        b.op(0x0f);
        b.op(0x0b);
        b.local(self.used);
    }
}

// The cached normal inputs are never changed by a packed write. In the
// short body they are the only bits we may assume when entering at a
// later operation. A completed FP write certifies more in the full body.
fn step(b: &mut Bytes, shape: Shape, op: Step, normal: u16, cursor: Cursor, whole: bool,
    fail: impl Fn(&mut Bytes)) -> u16 {
    let prove = |b:&mut Bytes| {
        b.op(0x45);
        small_block(b,0x04);
        if let Some(exact) = cursor.exact {
            // This grant proved all operations exact. Zero is allowed, and
            // needs no retry to distinguish it from an underflowed result.
            b.local(exact);
            b.op(0x0d);
            b.u(0);
        }
        fail(b);
        b.op(0x0b);
    };
    match op {
        Step::Nop => normal,
        Step::Float {op,dst,src} => {
            cursor.read_fp(b,shape,dst,LEFT_VALUE);
            cursor.read_fp(b,shape,src,RIGHT_VALUE);
            for (r,l) in [(dst,LEFT_VALUE),(src,RIGHT_VALUE)] {
                if normal & (1 << r) == 0 && (l != RIGHT_VALUE || src != dst) {
                    float_exponent(b,l,1,2046);
                    prove(b);
                }
            }
            b.local(LEFT_VALUE);
            b.local(RIGHT_VALUE);
            b.op([0xa0,0xa2,0xa1,0xa3][op as usize]);
            b.set(VALUE);
            float_exponent(b,VALUE,2,2045);
            prove(b);
            cursor.write_fp(b,shape,dst);
            normal | (1 << src) | (1 << dst)
        }
        Step::Packed {dst,..} | Step::Shuffle {dst,..} => {
            vector_step(b,shape,op);
            normal & !(1 << dst)
        }
        Step::FromI32 {dst,src} => {
            b.local(local(shape,dst));
            if src == shape.counter {
                b.local(COUNT);
                b.op(0xa7);
                if whole {
                    b.local(DONE);
                    b.op(0x6b);
                }
                b.op(0xb7); // f64.convert_i32_s is exact
            } else {
                b.local(cursor.integer(src));
            }
            simd(b,0x22);
            b.byte(0);
            b.set(local(shape,dst));
            // The conversion proves normal-or-zero without reading the lane.
            normal | (1 << dst)
        }
    }
}

fn full(b: &mut Bytes, shape: Shape, ops: &[Operation], steps: &[Step], cursor: Cursor, normal: u16) {
    let head = ops[0].pc;
    let width = ops.len();
    let branch = ops[width-1].pc - head;
    full_laps(b,cursor.left,width as i32);
    b.i32(0);
    b.set(DONE);
    small_block(b,0x02);
    small_block(b,0x03);
    let mut normal = normal;
    for (i,&op) in steps.iter().enumerate() {
        normal = step(b,shape,op,normal,cursor,true,|b| {
            b.i32(1);
            b.set(REASON);
            b.i32(i as i32);
            b.set(cursor.ordinal);
            b.i64(ops[i].pc-head);
            b.set(cursor.next);
            if i != 0 {
                b.i64(ops[i-1].pc-head);
                b.set(cursor.last);
            }
            b.op(0x0c);
            b.u(2); // outside proof and full-lap loop
        });
    }
    b.local(DONE);
    b.i32(1);
    b.op(0x6a);
    b.op(0x22);
    b.u(DONE.into());
    b.local(TRIPS);
    b.op(0x49);
    b.op(0x0d);
    b.u(0);
    b.op(0x0b);
    b.op(0x0b);
    cursor.debit(b, |b| {
        b.local(DONE);
        b.i32(width as i32);
        b.op(0x6c);
        b.local(cursor.ordinal);
        b.op(0x6a);
    });
    b.local(DONE);
    small_block(b,0x04);
    cursor.decrement(b,shape,|b| {b.local(DONE);b.op(0xad);});
    b.local(cursor.ordinal);
    b.op(0x45);
    small_block(b,0x04);
    b.i64(branch);
    b.set(cursor.last);
    b.op(0x0b);
    b.op(0x0b);
    b.local(REASON);
    b.op(0x0d);
    b.u(2); // publish completed state at the first genuinely refused step
    cursor.branch(b,width,branch,shape.exit-head,true);
}

fn cut(b: &mut Bytes, shape: Shape, ops: &[Operation], steps: &[Step], cursor: Cursor, normal: u16) {
    let width = ops.len();
    let head = ops[0].pc;
    for _ in 0..width { small_block(b,0x02); }
    b.local(cursor.ordinal);
    b.op(0x0e);
    b.u(width as u64);
    for i in 0..width { b.u(i as u64); }
    b.u(width as u64+2);
    for (i,o) in ops.iter().enumerate() {
        b.op(0x0b);
        let to_publish = (width - i - 1) as u64 + 2;
        if let Some(&op) = steps.get(i) {
            step(b,shape,op,normal,cursor,false,|b| {
                b.i32(1);
                b.set(REASON);
                b.op(0x0c);
                b.u(to_publish+1);
            });
        } else if i == steps.len() {
            cursor.decrement(b,shape,|b| b.i64(1));
        }
        cursor.debit(b,|b| b.i32(1));
        if let Some(next) = ops.get(i+1) {
            cursor.mark(b,o.pc-head,next.pc-head,i+1);
            b.local(cursor.left);
            b.op(0x45);
            b.op(0x0d);
            b.u(to_publish);
        } else {
            cursor.branch(b,width,o.pc-head,shape.exit-head,false);
        }
    }
}

fn sticky_ready(b: &mut Bytes, normal: u16) {
    load(b,CPU,0x29,3,FLAGS);
    b.i64(1 << 8);
    b.op(0x83);
    b.op(0x50);
    load(b,CPU,0x28,2,MXCSR);
    b.i32((3 << 13) | (1 << 12) | (1 << 5));
    b.op(0x71);
    b.i32((1 << 12) | (1 << 5));
    b.op(0x46);
    b.op(0x71);
    for reg in 0..16 {
        if normal & (1 << reg) != 0 {
            load(b,CPU,0x29,0,offset(reg));
            exponent_range(b,1,2046);
            b.op(0x71);
        }
    }
}

fn exact_helper(b: &mut Bytes) {
    b.local(FRAME);
    b.local(BUDGET);
    b.op(0xad);
    b.i64(0);
    stack(b);
    b.op(0x0f);
}

pub(super) fn module(shape: Shape, ops: &[Operation], steps: &[Step], normal: u16,
    scalar_lanes: bool) -> Option<Vec<u8>> {
    let proof = integral::Proof::recognize(steps);
    let cursor = Cursor::new(shape,steps,proof.is_some(),scalar_lanes);
    let width = ops.len() as i32;
    let mut b = Bytes::default();
    b.u(6+u64::from(cursor.integer_inputs!=0));
    let lane_type = if scalar_lanes { 0x7c } else { 0x7b };
    for (n,ty) in [(4,0x7f),(2,0x7e),(3,0x7c),(shape.live.count_ones(),lane_type),(4+u32::from(proof.is_some()),0x7f),(2,0x7e)] {
        b.u(n.into());
        b.byte(ty);
    }
    if cursor.integer_inputs != 0 {
        b.u(cursor.integer_inputs.count_ones().into());
        b.byte(0x7c);
    }
    b.local(BUDGET);
    b.op(0x45);
    small_block(&mut b,0x04);
    b.i32(0);
    b.op(0x0f);
    b.op(0x0b);
    load(&mut b,FRAME,0x28,2,frame_offset::CPU.into());
    b.set(CPU);
    load(&mut b,FRAME,0x28,2,frame_offset::SCRATCH.into());
    b.op(0x22);
    b.u(cursor.ordinal.into());
    b.i32(width);
    b.op(0x4f);
    small_block(&mut b,0x04);
    b.i32(0);
    b.op(0x0f);
    b.op(0x0b);
    if let Some(exact) = proof {
        small_block(&mut b,0x02); // admitted grant
        sticky_ready(&mut b,normal);
        b.op(0x0d);
        b.u(0);
        small_block(&mut b,0x02); // precision proof refusal
        load(&mut b,CPU,0x29,3,FLAGS);
        b.i64(1 << 8);
        b.op(0x83);
        b.op(0x50);
        load(&mut b,CPU,0x28,2,MXCSR);
        b.i32(3 << 13);
        b.op(0x71);
        b.op(0x45); // nearest, including IEEE signs of exact zero
        b.op(0x71);
        b.op(0x45);
        b.op(0x0d);
        b.u(0);
        exact.emit(&mut b,cursor.ordinal,width as u32);
        b.i32(1);
        b.set(cursor.exact.unwrap());
        b.op(0x0c);
        b.u(1);
        b.op(0x0b);
        exact_helper(&mut b);
        b.op(0x0b);
    } else {
        sticky_ready(&mut b,normal);
        b.op(0x45);
        small_block(&mut b,0x04);
        exact_helper(&mut b);
        b.op(0x0b);
    }

    load(&mut b,CPU,0x29,3,PC);
    load(&mut b,FRAME,0x35,2,u64::from(frame_offset::SCRATCH)+4);
    b.op(0x22);
    b.u(cursor.next.into());
    b.op(0x7d);
    b.set(cursor.entry);
    load(&mut b,CPU,0x29,3,8*u64::from(shape.counter));
    b.mask(shape.width);
    b.set(COUNT);
    b.local(BUDGET);
    b.set(cursor.left);
    cursor.load_lanes(&mut b,shape);
    for src in 0..16 {
        if cursor.integer_inputs & (1 << src) != 0 {
            load(&mut b,CPU,0x28,2,core::mem::offset_of!(Cpu,registers) as u64+8*u64::from(src));
            b.op(0xb7);
            b.set(cursor.integer(src));
        }
    }

    small_block(&mut b,0x02);
    small_block(&mut b,0x03);
    b.local(cursor.left);
    b.op(0x45);
    b.local(cursor.ordinal);
    b.i32(width);
    b.op(0x46);
    b.op(0x72);
    b.op(0x0d);
    b.u(1);
    b.local(cursor.ordinal);
    b.op(0x45);
    b.local(cursor.left);
    b.i32(width);
    b.op(0x4f);
    b.op(0x71);
    small_block(&mut b,0x04);
    full(&mut b,shape,ops,steps,cursor,normal);
    b.op(0x05);
    cut(&mut b,shape,ops,steps,cursor,normal);
    b.op(0x0b);
    b.op(0x0c);
    b.u(0);
    b.op(0x0b);
    b.op(0x0b);
    cursor.publish(&mut b,shape);
    b.op(0x0b);
    Some(super::module(b))
}
