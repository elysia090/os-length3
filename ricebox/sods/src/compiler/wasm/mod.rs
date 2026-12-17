//! Compiles an immutable observed region to Wasm. Closed register loops and
//! admitted acyclic loop bodies can bypass the dense dispatch. Cold entries,
//! effects and failed read guards still leave before the next instruction.
//! Both paths return the exact completed prefix for every finite budget.
pub(crate) mod byte_copy;
pub(crate) mod word_fold;
pub(crate) mod word_copy;
pub(crate) mod fp_tape;
#[cfg_attr(not(target_arch="wasm32"), allow(dead_code))]
#[path = "../../execution/entry/mod.rs"]
pub(crate) mod entry;
mod direct_dag;
mod frame;
mod xmm_bitlap;
pub(crate) mod xmm_loop;
mod register_block;
pub(crate) use register_block::unfinished_register_chain;
#[cfg(target_arch = "wasm32")]
pub(crate) use register_block::CountdownDemand;
#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) use register_block::handoff_lap::join as join_handoff_lap;
#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) use register_block::HandoffCountdown;
mod scoped_read;
pub(crate) mod template;

use crate::{
    cpu::{AF, ARITHMETIC, CF, OF, PF, SF, ZF},
    region::{Exit, ExitKind, Plan, Target},
    x86::{Address, Alu, Instruction, Operand, Register, Width},
};
const REGS: u32 = 2;
const FLAGS: u32 = 18;
const LEFT: u32 = 19;
const A: u32 = 20;
const B: u32 = 21;
const RESULT: u32 = 22;
const CARRY: u32 = 23;
const START: u32 = 24;
const PC: u32 = 25;
const LOADED: u32 = 26;
const INDEX: u32 = 27;
const CPU: u32 = 28;
const MEMORY: u32 = 29;
const SCRATCH: u32 = 30;
const LAST: u32 = 31;
#[derive(Default)]
struct Bytes(Vec<u8>);
impl Bytes {
    #[inline(never)]
    fn byte(&mut self, n: u8) {
        self.0.push(n);
    }
    fn u(&mut self, mut v: u64) {
        loop {
            let byte = (v & 127) as u8;
            v >>= 7;
            self.byte(byte | if v == 0 { 0 } else { 128 });
            if v == 0 {
                break;
            }
        }
    }
    fn s(&mut self, mut v: i64) {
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
    fn name(&mut self, s: &str) {
        self.u(s.len() as u64);
        self.0.extend_from_slice(s.as_bytes());
    }
    fn section(&mut self, id: u8, b: Bytes) {
        self.byte(id);
        self.u(b.0.len() as u64);
        self.0.extend_from_slice(&b.0);
    }
    fn op(&mut self, opcode: u8) {
        self.byte(opcode);
    }
    fn local(&mut self, i: u32) {
        self.op(0x20);
        self.u(i as u64);
    }
    fn set(&mut self, i: u32) {
        self.op(0x21);
        self.u(i as u64);
    }
    fn i32(&mut self, v: i32) {
        self.op(0x41);
        self.s(v as i64);
    }
    fn i64(&mut self, v: u64) {
        self.op(0x42);
        self.s(v as i64);
    }
    fn mask(&mut self, w: Width) {
        if w != Width::Qword {
            self.i64(w.mask());
            self.op(0x83);
        }
    }
    fn load(&mut self, offset: u32) {
        self.local(CPU);
        self.op(0x29);
        self.u(3);
        self.u(offset as u64);
    }
    fn value(&mut self, o: Operand, w: Width) {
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
    fn write(&mut self, r: Register, w: Width) {
        self.mask(w);
        if matches!(w, Width::Byte | Width::Word) {
            self.set(RESULT);
            self.local(REGS + r.index as u32);
            let shift = if r.high { 8 } else { 0 };
            self.i64(!(w.mask() << shift));
            self.op(0x83);
            self.local(RESULT);
            if shift != 0 {
                self.i64(shift);
                self.op(0x86);
            }
            self.op(0x84);
        }
        self.set(REGS + r.index as u32);
    }
    fn flag(&mut self, mask: u64, build: impl FnOnce(&mut Self)) {
        if mask != 0 {
            build(self);
            self.op(0x84);
        }
    }
}
/// Complete DEC/JNZ laps for an independent Dword or Qword counter.
/// For q = LEFT / cost, c - 1 <u q iff 1 <= c <= q. A zero counter
/// denotes 2^width laps, beyond every possible u32 grant.
fn countdown_trips(b: &mut Bytes, counter: u32, width: Width, cost: i32) -> u32 {
    // Pure GPR operations need neither the read slot nor its scratch
    // pointer. Preserve INDEX for the exact dispatch of a short tail.
    const TRIPS: u32 = LOADED;
    b.local(counter);
    if width == Width::Dword {
        b.op(0xa7);
        b.op(0xad);
    }
    b.op(0x22); // local.tee A = c
    b.u(A.into());
    b.local(LEFT);
    b.i32(cost);
    b.op(0x6e); // i32.div_u
    b.op(0xad);
    b.op(0x22); // local.tee TRIPS = q
    b.u(TRIPS.into());
    b.local(A);
    b.i64(1);
    b.op(0x7d);
    b.local(TRIPS);
    b.op(0x54);
    b.op(0x1b); // select c or q
    b.set(TRIPS);
    TRIPS
}

fn arithmetic(b: &mut Bytes, op: Alu, w: Width, dst: Operand, src: Operand, live: u64) {
    b.value(dst, w);
    b.set(A);
    b.value(src, w);
    b.set(B);
    if matches!(op, Alu::Adc | Alu::Sbb) {
        b.local(FLAGS);
        b.i64(1);
        b.op(0x83);
        b.set(CARRY);
    }
    if op == Alu::Neg {
        b.local(A);
        b.set(B);
        b.i64(0);
        b.set(A);
    }
    b.local(A);
    b.local(B);
    b.op(match op {
        Alu::Add | Alu::Adc | Alu::Inc => 0x7c,
        Alu::Sub | Alu::Sbb | Alu::Compare | Alu::Dec | Alu::Neg => 0x7d,
        Alu::And | Alu::Test => 0x83,
        Alu::Or => 0x84,
        Alu::Xor => 0x85,
        Alu::Not => unreachable!(),
    });
    if matches!(op, Alu::Adc | Alu::Sbb) {
        b.local(CARRY);
        b.op(if op == Alu::Adc { 0x7c } else { 0x7d });
    }
    b.mask(w);
    b.set(RESULT);
    publish_arithmetic(b, op, w, live);
    if !matches!(op, Alu::Compare | Alu::Test) {
        let Operand::Register(r) = dst else {
            unreachable!()
        };
        b.local(RESULT);
        b.write(r, w);
    }
}
/// Publish only the demanded status lanes. A, B, RESULT and (for ADC/SBB)
/// CARRY still hold this producer's values; they are not guest-register aliases.
/// Bits outside the mask, including the carry preserved by INC/DEC, stay intact.
fn publish_arithmetic(b: &mut Bytes, op: Alu, w: Width, live: u64) {
    if live != 0 {
        b.local(FLAGS);
        b.i64(!live);
        b.op(0x83);
        let sub = matches!(op, Alu::Sub | Alu::Sbb | Alu::Compare | Alu::Dec | Alu::Neg);
        let logical = matches!(op, Alu::And | Alu::Or | Alu::Xor | Alu::Test);
        if !logical {
            b.flag(live & CF, |b| {
                if sub {
                    b.local(A);
                    b.local(B);
                    b.op(0x54);
                } else {
                    b.local(RESULT);
                    b.local(A);
                    b.op(0x54);
                }
                if matches!(op, Alu::Adc | Alu::Sbb) {
                    b.local(if sub { A } else { RESULT });
                    b.local(if sub { B } else { A });
                    b.op(0x51);
                    b.local(CARRY);
                    b.op(0xa7);
                    b.op(0x71);
                    b.op(0x72);
                }
                b.op(0xad);
            });
            b.flag(live & OF, |b| {
                b.local(A);
                b.local(B);
                b.op(0x85);
                if !sub {
                    b.i64(u64::MAX);
                    b.op(0x85);
                }
                b.local(A);
                b.local(RESULT);
                b.op(0x85);
                b.op(0x83);
                b.i64((w.bits() - 1) as u64);
                b.op(0x88);
                b.i64(1);
                b.op(0x83);
                b.i64(11);
                b.op(0x86);
            });
            b.flag(live & AF, |b| {
                b.local(A);
                b.local(B);
                b.op(0x85);
                b.local(RESULT);
                b.op(0x85);
                b.i64(16);
                b.op(0x83);
            });
        }
        b.flag(live & ZF, |b| {
            b.local(RESULT);
            b.op(0x50);
            b.op(0xad);
            b.i64(6);
            b.op(0x86);
        });
        b.flag(live & SF, |b| {
            b.local(RESULT);
            b.i64((w.bits() - 1) as u64);
            b.op(0x88);
            b.i64(7);
            b.op(0x86);
        });
        b.flag(live & PF, |b| {
            b.local(RESULT);
            b.i64(255);
            b.op(0x83);
            b.op(0xa7);
            b.op(0x69);
            b.i32(1);
            b.op(0x71);
            b.op(0x45);
            b.op(0xad);
            b.i64(2);
            b.op(0x86);
        });
        b.set(FLAGS);
    }
}

fn condition_lanes(cc: u8) -> u64 {
    match cc >> 1 {
        0 => OF,
        1 => CF,
        2 => ZF,
        3 => CF | ZF,
        4 => SF,
        5 => PF,
        6 => SF | OF,
        _ => SF | OF | ZF,
    }
}
fn condition(b: &mut Bytes, cc: u8) {
    match cc >> 1 {
        0..=5 => {
            b.local(FLAGS);
            b.i64(condition_lanes(cc));
            b.op(0x83);
            b.i64(0);
            b.op(0x52);
        }
        _ => {
            b.local(FLAGS);
            b.i64(7);
            b.op(0x88);
            b.local(FLAGS);
            b.i64(11);
            b.op(0x88);
            b.op(0x85);
            b.i64(1);
            b.op(0x83);
            b.op(0xa7);
            if cc >> 1 == 7 {
                b.local(FLAGS);
                b.i64(ZF);
                b.op(0x83);
                b.i64(0);
                b.op(0x52);
                b.op(0x72);
            }
        }
    }
    if cc & 1 != 0 {
        b.op(0x45);
    }
}

pub fn supported(i: Instruction) -> bool {
    match i {
        Instruction::Nop
        | Instruction::Carry(_)
        | Instruction::Branch(_, _)
        | Instruction::Jump(_)
        | Instruction::Lea(_, _, _) => true,
        Instruction::Push(Width::Qword, Operand::Memory(_))
        | Instruction::Pop(Width::Qword, Operand::Memory(_)) => true,
        Instruction::Mov(_, Operand::Register(_), _) => true,
        Instruction::Alu(op, _, Operand::Register(_), _) if op != Alu::Not => true,
        _ => false,
    }
}
/// No load, store or stack effect. LEA itself does not dereference memory.
pub(crate) fn register_only(i: Instruction) -> bool {
    supported(i)
        && !matches!(i, Instruction::Push(..) | Instruction::Pop(..))
        && memory_operand(i).is_none()
}
/// A RET inside an arbitrary plan is not a fallthrough. Only a terminal
/// operation can reuse the normal precise return implementation.
pub(crate) fn supported_at(i: Instruction, terminal: bool) -> bool {
    supported(i) || (terminal && matches!(i, Instruction::Return(_)))
}
fn memory_operand(i: Instruction) -> Option<(crate::x86::Address, Width)> {
    match i {
        Instruction::Mov(w, _, Operand::Memory(a))
        | Instruction::Alu(_, w, _, Operand::Memory(a)) => Some((a, w)),
        _ => None,
    }
}
impl Bytes {
    fn location(&mut self, pc: u64, entry: u64) {
        self.local(START);
        self.i64(pc.wrapping_sub(entry));
        self.op(0x7c);
    }
    fn address(&mut self, a: crate::x86::Address, next: u64, entry: u64) {
        if a.rip {
            self.location(next, entry);
        } else if let Some(r) = a.base {
            self.local(REGS + r as u32);
        } else {
            self.i64(0);
        }
        if let Some(r) = a.index {
            self.local(REGS + r as u32);
            self.i64(a.scale as u64);
            self.op(0x86);
            self.op(0x7c);
        }
        self.i64(a.displacement as i64 as u64);
        self.op(0x7c);
        if a.narrow {
            self.i64(u32::MAX as u64);
            self.op(0x83);
        }
        if a.fs {
            self.load(144);
            self.op(0x7c);
        }
    }
    fn go(&mut self, target: Target, plan: &Plan, depth: u32) {
        let pc = match target {
            Target::Inside(n) => plan.operations[n as usize].pc,
            Target::Outside(e) => e.pc,
        };
        self.location(pc, plan.entry);
        self.set(PC);
        match target {
            Target::Inside(n) => {
                self.i32(n as i32);
                self.set(INDEX);
                self.op(0x0c);
                self.u(depth as u64);
            }
            Target::Outside(_) => {
                self.op(0x0c);
                self.u(depth as u64 + 1);
            }
        }
    }
}
fn pure_or_guarded(i: Instruction) -> bool {
    supported(i) && !matches!(i, Instruction::Push(..) | Instruction::Pop(..))
}
fn guarded_operand(
    b: &mut Bytes,
    a: crate::x86::Address,
    w: Width,
    next: u64,
    entry: u64,
    once: bool,
    fail: impl FnOnce(&mut Bytes),
) {
    if once {b.local(scoped_read::VALID);b.op(0x45);b.op(0x04);b.byte(0x40);}
    b.local(MEMORY);
    b.address(a, next, entry);
    b.i32((w.bits() / 8) as i32);
    b.local(SCRATCH);
    b.op(0x10);
    b.u(0);
    if once {b.op(0x22);b.u(scoped_read::VALID.into());}
    b.op(0x45);
    b.op(0x04);
    b.byte(0x40);
    fail(b);
    b.op(0x0b);
    b.local(SCRATCH);
    b.op(0x29);
    b.u(3);
    b.u(0);
    b.set(LOADED);
    if once { b.local(scoped_read::VALID);b.i32(2);b.op(0x46);b.set(scoped_read::VALID);b.op(0x0b);}
}
fn emit_pure(b: &mut Bytes, o: &crate::region::Operation, entry: u64) {
    match o.rule.instruction {
        Instruction::Nop | Instruction::Branch(_, _) | Instruction::Jump(_) => {}
        Instruction::Carry(on) => {
            b.local(FLAGS);
            b.i64(!CF);
            b.op(0x83);
            if on {
                b.i64(CF);
                b.op(0x84);
            }
            b.set(FLAGS);
        }
        Instruction::Mov(w, Operand::Register(r), source) => {
            b.value(source, w);
            b.write(r, w);
        }
        Instruction::Lea(w, r, mut a) => {
            a.fs = false;
            b.address(a, o.pc.wrapping_add(o.rule.length as u64), entry);
            b.write(r, w);
        }
        Instruction::Alu(op, w, dst, src) => {
            let live = if matches!(op, Alu::Inc | Alu::Dec) {
                ARITHMETIC & !CF
            } else {
                ARITHMETIC
            };
            arithmetic(b, op, w, dst, src, live);
        }
        _ => unreachable!(),
    }
}
/// Exactly one span operation is authorized by a bound plan. Its shape
/// selects the meaning of the existing stack import, never a guest operand.
#[derive(Clone, Copy)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) enum SpanKernel {
    ByteCopy(byte_copy::ByteCopy),
    WordFold(word_fold::WordFold),
    WordCopy(word_copy::WordCopy),
    FloatTape(fp_tape::Shape),
}

// Decode the forms common to word loops, not their alias or exit proofs.
fn word_base(a: Address, displacement: i32) -> Option<u8> {
    (a.index.is_none() && a.displacement == displacement && !a.rip && !a.narrow && !a.fs)
        .then_some(a.base?)
}

fn word_load(i: Instruction) -> Option<(Register, u8)> {
    let Instruction::Mov(Width::Qword, Operand::Register(r), Operand::Memory(a)) = i else { return None };
    (!r.high).then_some((r, word_base(a, 0)?))
}

fn word_advance(i: Instruction) -> Option<(u8, bool)> {
    match i {
        Instruction::Alu(Alu::Add, Width::Qword, Operand::Register(r), Operand::Immediate(8))
            if !r.high => Some((r.index, true)),
        Instruction::Lea(Width::Qword, r, a) if !r.high && word_base(a, 8)? == r.index =>
            Some((r.index, false)),
        _ => None,
    }
}

fn word_countdown(dec: Instruction, branch: Instruction) -> Option<(u8, Width, i64)> {
    let Instruction::Alu(Alu::Dec, w @ (Width::Dword | Width::Qword),
        Operand::Register(r), Operand::Immediate(1)) = dec else { return None };
    let Instruction::Branch(5, displacement) = branch else { return None };
    (!r.high).then_some((r.index, w, displacement))
}

pub(crate) fn owner_local_instruction(instruction: Instruction) -> bool {
    xmm_loop::decode(instruction).is_some() || fp_tape::Step::decode_scalar(instruction).is_some()
}

impl Plan {
    fn starts_vector_tape(&self) -> bool {
        self.operations.iter()
            .find(|op| !matches!(op.rule.instruction, Instruction::Nop))
            .is_some_and(|op| owner_local_instruction(op.rule.instruction))
    }

    pub(crate) fn owner_local(&self) -> bool {
        self.starts_vector_tape()
            || word_copy::WordCopy::recognize(&self.operations).is_some()
    }

    pub(crate) fn span_kernel(&self, direct_loops: bool) -> Option<SpanKernel> {
        if direct_loops && let Some(shape) = word_fold::WordFold::recognize(&self.operations) {
            return Some(SpanKernel::WordFold(shape));
        }
        if let Some(shape) = word_copy::WordCopy::recognize(&self.operations) {
            return Some(SpanKernel::WordCopy(shape));
        }
        if let Some(copy) = byte_copy::ByteCopy::from_operations(&self.operations) {
            return Some(SpanKernel::ByteCopy(copy));
        }
        // Neither ordinary memory nor general register plans pay for the
        // owner-private tape. Packed countdowns already support SIMD even
        // without the opt-in FP admission used by a direct SDK owner.
        if self.starts_vector_tape() {
            return fp_tape::Shape::recognize(&self.operations)
                .filter(|shape| if shape.floating {
                    direct_loops
                } else {
                    self.entry == self.operations[0].pc
                })
                .map(SpanKernel::FloatTape);
        }
        None
    }
    #[cfg(test)]
    pub fn compile(&self) -> Option<Vec<u8>> {
        self.compile_with_loops(false, false)
    }
    pub(crate) fn compile_with_loops(&self, direct_loops: bool, allow_cursor: bool) -> Option<Vec<u8>> {
        if let Some(kernel) = self.span_kernel(direct_loops) {
            return Some(match kernel {
                SpanKernel::ByteCopy(_) => byte_copy::ByteCopy::module(),
                SpanKernel::WordFold(_) | SpanKernel::WordCopy(_) => byte_copy::ByteCopy::span_module(true),
                SpanKernel::FloatTape(shape) => shape.vector_module(&self.operations)
                    .unwrap_or_else(|| byte_copy::ByteCopy::span_module(true)),
            });
        }
        self.compile_region(direct_loops, allow_cursor)
    }

    // Span kernels return their own module without entering the region emitter.
    #[inline(never)]
    fn compile_region(&self, direct_loops: bool, allow_cursor: bool) -> Option<Vec<u8>> {
        let n = self.operations.len();
        if n == 0 {
            return None;
        }
        let local = self.owner_local();
        if local {
            if self.entry != self.operations[0].pc || !xmm_loop::closed(&self.operations) {
                return None;
            }
        } else if self.operations.iter().enumerate()
            .any(|(i, o)| !supported_at(o.rule.instruction, i + 1 == n))
        {
            return None;
        }
        let reads_memory = self.operations.iter().any(|o| {
            memory_operand(o.rule.instruction).is_some()
                || matches!(o.rule.instruction, Instruction::Return(_))
        });
        let stack_memory = self.operations.iter().any(|o| {
            matches!(
                o.rule.instruction,
                Instruction::Push(Width::Qword, Operand::Memory(_))
                    | Instruction::Pop(Width::Qword, Operand::Memory(_))
            )
        });
        let scoped = if direct_loops && !local {
            scoped_read::one_site(self)
        } else {
            None
        };
        let (block, latch) = if local {
            (None, None)
        } else {
            register_block::RegisterLoop::select(self)
        };
        // Only a verified straight closed register lap can exceed a
        // transportable region. Never emit a giant general dispatch.
        if n > crate::runtime::Engine::SPAN_CAPACITY
            || (n > crate::region::REGION_LIMIT && block.is_none() && latch.is_none())
        {
            return None;
        }
        // Schedule by the proved control flow. Read authorization stays
        // with each guarded operand in the current owner.
        let dag = if !local && block.is_none() && latch.is_none() {
            direct_dag::Dag::recognize(self)
        } else {
            None
        };
        // An authorized cursor can start at a validated operation index.
        let cursor = allow_cursor
            && self.operations.iter().enumerate().any(|(i, op)| {
                matches!(op.taken, Target::Inside(j) if j as usize <= i)
            });
        let mut b = Bytes(Vec::with_capacity(256));
        b.u(if scoped.is_some() { 6 } else { 5 });
        b.u(17);
        b.byte(0x7e);
        b.u(1);
        b.byte(0x7f);
        b.u(7);
        b.byte(0x7e);
        b.u(4);
        b.byte(0x7f);
        b.u(1);
        b.byte(0x7e);
        if scoped.is_some(){b.u(1);b.byte(0x7f);}
        if block.is_some() || latch.is_some() || dag.is_some() {
            // A zero grant has no effect: return before reading even a valid frame.
            b.local(1);
            b.op(0x45);
            b.op(0x04);
            b.byte(0x40);
            b.i32(0);
            b.op(0x0f);
            b.op(0x0b);
        }
        b.0.extend_from_slice(&frame::ENTER);
        if cursor {
            // The owner supplies (entry-relative displacement, op index)
            // once. After these loads SCRATCH is free for guarded reads.
            b.local(START);
            b.local(SCRATCH);
            b.op(0x35); // i64.load32_u
            b.u(2);
            b.u(4);
            b.op(0x7d);
            b.set(START);
            b.local(SCRATCH);
            b.op(0x28);
            b.u(2);
            b.u(0);
        } else {
            b.i32(0);
        }
        b.set(INDEX);
        if let Some(block) = block {
            block.emit(&mut b, cursor);
        } else if let Some(dag) = dag {
            dag.emit(&mut b, self, scoped, cursor);
        } else if let Some(latch) = latch {
            latch.emit(&mut b, cursor);
        } else {
            b.op(0x02);
            b.byte(0x40); // materialization exit
            b.op(0x03);
            b.byte(0x40); // dispatch
            b.local(LEFT);
            b.op(0x45);
            b.op(0x0d);
            b.u(1);
            b.op(0x02);
            b.byte(0x40); // invalid dispatch
            for _ in 0..n {
                b.op(0x02);
                b.byte(0x40);
            }
            b.local(INDEX);
            b.op(0x0e);
            b.u(n as u64);
            for i in 0..n {
                b.u(i as u64);
            }
            b.u(n as u64);
            for (i, o) in self.operations.iter().enumerate() {
                b.op(0x0b);
                let depth = (n - i) as u32;
                let instruction = o.rule.instruction;
                if let Some((a, w)) = memory_operand(instruction) {
                    guarded_operand(
                        &mut b,
                        a,
                        w,
                        o.pc.wrapping_add(o.rule.length as u64),
                        self.entry,
                        scoped==Some(i),
                        |b| {
                            b.go(
                                Target::Outside(Exit {
                                    pc: o.pc,
                                    kind: ExitKind::ReadGuard,
                                }),
                                self,
                                depth + 1 + u32::from(scoped==Some(i)),
                            );
                        },
                    );
                }
                match instruction {
                    Instruction::Return(extra) => {
                        // The exact stack word is read before RSP or the dynamic
                        // PC is committed. A refusal materializes the unchanged
                        // RET so resident execution, not preparation, owns it.
                        b.local(MEMORY);
                        b.local(REGS + 4);
                        b.i32(8);
                        b.local(SCRATCH);
                        b.op(0x10);
                        b.u(0);
                        b.op(0x45);
                        b.op(0x04);
                        b.byte(0x40);
                        b.go(
                            Target::Outside(Exit {
                                pc: o.pc,
                                kind: ExitKind::ReadGuard,
                            }),
                            self,
                            depth + 1,
                        );
                        b.op(0x0b);
                        b.local(SCRATCH);
                        b.op(0x29);
                        b.u(3);
                        b.u(0);
                        b.set(PC);
                        b.local(REGS + 4);
                        b.i64(8 + u64::from(extra));
                        b.op(0x7c);
                        b.set(REGS + 4);
                    }
                    Instruction::Push(Width::Qword, Operand::Memory(a))
                    | Instruction::Pop(Width::Qword, Operand::Memory(a)) => {
                        let pop = matches!(instruction, Instruction::Pop(_, _));
                        b.local(REGS + 4);
                        b.set(A); // old RSP, also the rollback value
                        b.local(A);
                        b.i64(8);
                        b.op(if pop { 0x7c } else { 0x7d });
                        b.set(B);
                        b.local(0); // owner-local call frame
                        if pop {
                            b.local(A);
                        } else {
                            b.address(a, o.pc.wrapping_add(o.rule.length as u64), self.entry);
                        }
                        if pop {
                            b.local(B);
                            b.set(REGS + 4); // effective address uses new RSP
                            b.address(a, o.pc.wrapping_add(o.rule.length as u64), self.entry);
                            b.local(A);
                            b.set(REGS + 4); // no architectural effect before success
                        } else {
                            b.local(B);
                        }
                        b.op(0x10);
                        b.u(u64::from(reads_memory));
                        b.op(0x45);
                        b.op(0x04);
                        b.byte(0x40);
                        b.go(
                            Target::Outside(Exit {
                                pc: o.pc,
                                kind: ExitKind::ReadGuard,
                            }),
                            self,
                            depth + 1,
                        );
                        b.op(0x0b);
                        b.local(B);
                        b.set(REGS + 4);
                    }
                    Instruction::VectorBinary(..) | Instruction::VectorShuffle(..) | Instruction::SignedIntToDouble(..) => {
                        xmm_loop::decode(instruction)?.emit(&mut b);
                    }
                    _ => emit_pure(&mut b, o, self.entry),
                }
                b.location(o.pc, self.entry);
                b.set(LAST);
                b.local(LEFT);
                b.i32(1);
                b.op(0x6b);
                b.set(LEFT);
                if matches!(
                    instruction,
                    Instruction::Push(_, _) | Instruction::Pop(_, _)
                ) {
                    // A store may revoke executable dependencies. Re-enter the
                    // dispatcher after this committed instruction, before using any
                    // later captured operation from the current artifact.
                    b.go(
                        Target::Outside(Exit {
                            pc: o.pc.wrapping_add(o.rule.length as u64),
                            kind: ExitKind::Cold,
                        }),
                        self,
                        depth,
                    );
                } else if matches!(instruction, Instruction::Return(_)) {
                    b.op(0x0c);
                    b.u(u64::from(depth) + 1);
                } else if let Instruction::Branch(cc, _) = instruction {
                    condition(&mut b, cc);
                    b.op(0x04);
                    b.byte(0x40);
                    b.go(o.taken, self, depth + 1);
                    b.op(0x05);
                    b.go(o.fallthrough, self, depth + 1);
                    b.op(0x0b);
                } else {
                    b.go(o.taken, self, depth);
                }
            }
            b.op(0x0b);
            b.op(0x00); // invalid dispatch is never a guest side exit
            b.op(0x0b);
            b.op(0x0b);
        }
        b.0.extend_from_slice(&frame::LEAVE);
        Some(Self::module_bytes(
            b,
            scoped.is_some(),
            reads_memory,
            stack_memory,
            cursor,
        ))
    }

    fn module_bytes(
        b: Bytes,
        scoped: bool,
        reads_memory: bool,
        stack_memory: bool,
        cursor: bool,
    ) -> Vec<u8> {
        let mut module = Bytes(b"\0asm\x01\0\0\0".to_vec());
        if scoped {
            let mut marker = Bytes::default();
            marker.name("sods.scoped-read.v1");
            module.section(0, marker);
        }
        let mut ty = Bytes::default();
        ty.u(1 + u64::from(reads_memory) + u64::from(stack_memory));
        ty.byte(0x60);
        ty.u(2);
        ty.byte(0x7f);
        ty.byte(0x7f);
        ty.u(1);
        ty.byte(0x7f);
        if reads_memory {
            ty.byte(0x60);
            ty.u(4);
            ty.byte(0x7f);
            ty.byte(0x7e);
            ty.byte(0x7f);
            ty.byte(0x7f);
            ty.u(1);
            ty.byte(0x7f);
        }
        if stack_memory {
            ty.byte(0x60);
            ty.u(3);
            ty.byte(0x7f);
            ty.byte(0x7e);
            ty.byte(0x7e);
            ty.u(1);
            ty.byte(0x7f);
        }
        module.section(1, ty);
        let mut imports = Bytes::default();
        imports.u(1 + u64::from(reads_memory) + u64::from(stack_memory));
        imports.name("engine");
        imports.name("memory");
        imports.byte(2);
        imports.byte(0);
        imports.u(0);
        if reads_memory {
            imports.name("engine");
            imports.name("read");
            imports.byte(0);
            imports.u(1);
        }
        if stack_memory {
            imports.name("engine");
            imports.name("stack");
            imports.byte(0);
            imports.u(1 + u64::from(reads_memory));
        }
        module.section(2, imports);
        let mut functions = Bytes::default();
        functions.u(1);
        functions.u(0);
        module.section(3, functions);
        let mut exports = Bytes::default();
        exports.u(1 + u64::from(cursor));
        let function = u64::from(reads_memory) + u64::from(stack_memory);
        exports.name("run");
        exports.byte(0);
        exports.u(function);
        if cursor {
            exports.name("resume");
            exports.byte(0);
            exports.u(function);
        }
        module.section(7, exports);
        let mut code = Bytes::default();
        code.u(1);
        code.u(b.0.len() as u64);
        code.0.extend(b.0);
        module.section(10, code);
        module.0
    }
}

#[cfg(test)]
#[path = "../../../test/unit/compiler/wasm/register_loop.rs"]
mod register_loop;

#[cfg(test)]
#[path = "../../../test/unit/compiler/wasm/frame.rs"]
mod frame_encoding;
