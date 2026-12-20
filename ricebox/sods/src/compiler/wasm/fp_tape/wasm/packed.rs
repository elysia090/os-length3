//! No-fault register spans can share the generated frame all the way
//! through an interior budget cut, without asking the precise FP helper.
use super::*;

#[derive(Clone, Copy)]
struct Position {
    left: u32,
    ordinal: u32,
    end: u32,
    remain: u32,
    integers: u16,
    entry: u32,
    last: u32,
    next: u32,
}

impl Position {
    fn new(shape: Shape, integers: u16) -> Self {
        let left = vector_base(shape) + shape.live.count_ones();
        let entry = left + 4 + integers.count_ones();
        Self { left, ordinal:left+1, end:left+2, remain:left+3, integers, entry, last:entry+1, next:entry+2 }
    }

    fn integer(self, reg: u8) -> u32 {
        self.remain + 1 + (self.integers & ((1 << reg) - 1)).count_ones()
    }

    #[inline(never)]
    fn step(self, b: &mut Bytes, shape: Shape, op: Step, whole: bool) {
        match op {
            Step::FromI32 { dst,src } => {
                b.local(local(shape,dst));
                if src == shape.counter {
                    b.local(COUNT);
                    b.op(0xa7);
                    if whole {
                        // No such conversion may use a reduced vector orbit.
                        b.local(TRIPS);
                        b.op(0x6b);
                        b.local(self.remain);
                        b.op(0x6a);
                    }
                } else {
                    b.local(self.integer(src));
                }
                b.op(0xb7); // f64.convert_i32_s, always exact
                simd(b,0x22);
                b.byte(0);
                b.set(local(shape,dst));
            }
            _ => vector_step(b,shape,op),
        }
    }

    #[inline(never)]
    fn branch(self, b: &mut Bytes, width: i32, branch: u64, exit: u64, executed_dec: bool) {
        b.i64(branch);
        b.set(self.last);
        b.i32(width);
        b.i32(0);
        b.local(COUNT);
        b.op(0x50);
        if !executed_dec {
            load(b, CPU, 0x29, 3, core::mem::offset_of!(Cpu, flags) as u64);
            b.i64(ZF);
            b.op(0x83);
            b.op(0x50);
            b.op(0x45);
            b.local(REASON); // a DEC has run in this grant
            b.op(0x1b);
        }
        b.op(0x1b); // exit ordinal or the real taken header
        b.set(self.ordinal);
        b.i64(exit);
        b.i64(0);
        b.local(self.ordinal);
        b.op(0x1b);
        b.set(self.next);
    }

    #[inline(never)]
    fn mark(self, b: &mut Bytes, offset: u64, next: u64) {
        b.i64(offset);
        b.set(self.last);
        b.i64(next);
        b.set(self.next);
    }

    #[inline(never)]
    fn includes(self, b: &mut Bytes, ordinal: i32) {
        b.local(self.ordinal);
        b.i32(ordinal);
        b.op(0x4d);
        b.local(self.end);
        b.i32(ordinal);
        b.op(0x4b);
        b.op(0x71);
        small_block(b,0x04);
    }

    #[inline(never)]
    fn subtract(self, b: &mut Bytes, shape: Shape) {
        b.op(0x7d);
        b.mask(shape.width);
        b.set(COUNT);
        b.i32(1);
        b.set(REASON);
    }

    #[inline(never)]
    fn orbit(self, b: &mut Bytes, payload: &[Operation]) {
        b.local(TRIPS);
        if let Some((prefix, period)) = xmm_bitlap::Lap::orbit(payload) {
            if period == 1 {
                b.i32(prefix);
                b.local(TRIPS);
                b.i32(prefix);
                b.op(0x49);
                b.op(0x1b);
            } else {
                b.op(0x22);
                b.u(self.remain.into());
                b.i32(prefix);
                b.op(0x4f);
                b.op(0x04);
                b.byte(0x7f);
                b.local(self.remain);
                b.i32(prefix);
                b.op(0x6b);
                b.i32(period);
                b.op(0x70);
                b.i32(prefix);
                b.op(0x6a);
                b.op(0x05);
                b.local(self.remain);
                b.op(0x0b);
            }
        }
        b.set(self.remain);
    }
}

#[inline(never)]
pub(super) fn module(shape: Shape, ops: &[Operation], payload: &[Operation], steps: &[Step])
    -> Option<Vec<u8>>
{
    let width = i32::try_from(ops.len()).ok()?;
    let pc = ops.first()?.pc;
    let dec = ops.get(steps.len())?.pc.checked_sub(pc)?;
    let branch = ops.last()?.pc.checked_sub(pc)?;
    let exit = shape.exit.checked_sub(pc)?;
    let mut ints = 0;
    for step in steps {
        if let Step::FromI32 {src,..} = *step && src != shape.counter { ints |= 1 << src; }
    }
    let cursor = Position::new(shape,ints);
    let mut b = Bytes::default();
    b.u(5);
    for (n,ty) in [(4,0x7f),(2,0x7e),(shape.live.count_ones(),0x7b),
                        (4+ints.count_ones(),0x7f),(3,0x7e)] {
        b.u(n.into());
        b.byte(ty);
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
    load(&mut b,CPU,0x29,3,core::mem::offset_of!(Cpu,flags) as u64);
    b.i64(1 << 8);
    b.op(0x83);
    b.op(0x50);
    b.op(0x45);
    b.op(0x72);
    small_block(&mut b,0x04);
    b.i32(0);
    b.op(0x0f);
    b.op(0x0b);

    load(&mut b,CPU,0x29,3,core::mem::offset_of!(Cpu,pc) as u64);
    load(&mut b,FRAME,0x35,2,u64::from(frame_offset::SCRATCH)+4);
    b.op(0x7d);
    b.set(cursor.entry);
    load(&mut b,CPU,0x29,3,8*u64::from(shape.counter));
    b.mask(shape.width);
    b.set(COUNT);
    b.local(BUDGET);
    b.set(cursor.left);
    load_vectors(&mut b,shape);
    for reg in 0..16 {
        if ints & (1 << reg) != 0 {
            load(&mut b,CPU,0x28,2,8*u64::from(reg));
            b.set(cursor.integer(reg));
        }
    }

    // At most an incoming partial lap, a run of complete laps and a
    // closing partial lap. All stages retain one uncommitted local state.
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
    full_laps(&mut b,cursor.left,width);
    cursor.orbit(&mut b,payload);
    small_block(&mut b,0x03);
    if let Some(folded) = xmm_bitlap::Lap::recognize(payload) {
        folded.emit(&mut b, |r| local(shape,r));
    } else {
        for &op in steps { cursor.step(&mut b,shape,op,true); }
    }
    b.local(cursor.remain);
    b.i32(1);
    b.op(0x6b);
    b.op(0x22);
    b.u(cursor.remain.into());
    b.op(0x0d);
    b.u(0);
    b.op(0x0b);
    b.local(COUNT);
    b.local(TRIPS);
    b.op(0xad);
    cursor.subtract(&mut b,shape);
    b.local(cursor.left);
    b.local(TRIPS);
    b.i32(width);
    b.op(0x6c);
    b.op(0x6b);
    b.set(cursor.left);
    cursor.branch(&mut b,width,branch,exit,true);

    b.op(0x05);
    b.i32(width);
    b.local(cursor.ordinal);
    b.op(0x6b);
    b.op(0x22);
    b.u(TRIPS.into());
    b.local(cursor.left);
    b.local(TRIPS);
    b.local(cursor.left);
    b.op(0x49);
    b.op(0x1b); // min(left, width − ordinal)
    b.set(TRIPS);
    b.local(cursor.left);
    b.local(TRIPS);
    b.op(0x6b);
    b.set(cursor.left);
    b.local(cursor.ordinal);
    b.local(TRIPS);
    b.op(0x6a);
    b.set(cursor.end);
    for (i,&op) in steps.iter().enumerate() {
        cursor.includes(&mut b,i as i32);
        cursor.step(&mut b,shape,op,false);
        cursor.mark(&mut b,ops[i].pc.checked_sub(pc)?,ops[i+1].pc.checked_sub(pc)?);
        b.op(0x0b);
    }
    cursor.includes(&mut b,width-2);
    b.local(COUNT);
    b.i64(1);
    cursor.subtract(&mut b,shape);
    cursor.mark(&mut b,dec,branch);
    b.op(0x0b);
    b.local(cursor.end);
    b.i32(width);
    b.op(0x46);
    small_block(&mut b,0x04);
    cursor.branch(&mut b,width,branch,exit,false);
    b.op(0x05);
    b.local(cursor.end);
    b.set(cursor.ordinal);
    b.op(0x0b);
    b.op(0x0b);
    b.op(0x0c);
    b.u(0);
    b.op(0x0b);
    b.op(0x0b);

    store_vectors(&mut b,shape);
    b.local(REASON);
    small_block(&mut b,0x04);
    publish_dec(&mut b,shape,COUNT);
    b.op(0x0b);
    b.local(FRAME);
    b.local(cursor.entry);
    b.local(cursor.last);
    b.op(0x7c);
    store_i64(&mut b,frame_offset::LAST_PC as usize);
    b.local(CPU);
    b.local(cursor.entry);
    b.local(cursor.next);
    b.op(0x7c);
    store_i64(&mut b,core::mem::offset_of!(Cpu,pc));
    b.local(BUDGET);
    b.local(cursor.left);
    b.op(0x6b);
    b.op(0x0b);
    Some(Plan::module_bytes(Bytes::default(), b, Default::default(), Default::default(), true))
}
