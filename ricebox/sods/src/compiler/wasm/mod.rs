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
mod bits;
mod direct_dag;
mod frame;
mod words;
mod xmm_bitlap;
pub(crate) mod xmm_loop;
mod register_block;
pub(crate) use register_block::unfinished_register_chain;
#[cfg(target_arch = "wasm32")]
pub(crate) use register_block::CountdownDemand;
#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) use register_block::handoff_lap::join as join_handoff_lap;
#[cfg(target_arch = "wasm32")]
pub(crate) use register_block::HandoffCountdown;
mod scoped_read;
pub(crate) mod template;

use crate::{
    cpu::{AF, ARITHMETIC, CF, OF, PF, SF, ZF},
    region::{Exit, ExitKind, Plan, Target},
    x86::{Address, Alu, BitOp, Instruction, Operand, Register, Width},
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
struct Bytes(Vec<u8>, Locals);

#[derive(Default, Clone, Copy)]
struct Locals {
    read: u32,
    written: u32,
}
impl From<Vec<u8>> for Bytes {
    fn from(bytes: Vec<u8>) -> Self { Self(bytes, Locals::default()) }
}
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
        if i < u32::BITS { self.1.read |= 1 << i; }
        self.op(0x20);
        self.u(i as u64);
    }
    fn set(&mut self, i: u32) {
        if i <= FLAGS { self.1.written |= 1 << i; }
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
    fn sign_extend(&mut self, w: Width) {
        match w {
            Width::Byte => self.op(0xc2),
            Width::Word => self.op(0xc3),
            Width::Dword => self.op(0xc4),
            Width::Qword => {}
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
    fn write_scratch(&mut self, r: Register, w: Width) {
        self.local(SCRATCH);
        self.op(0x29);
        self.u(3);
        self.u(0);
        self.write(r, w);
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
    if op == Alu::Not {
        b.i64(w.mask());
    } else {
        b.value(src, w);
    }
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
        Alu::Xor | Alu::Not => 0x85,
    });
    if matches!(op, Alu::Adc | Alu::Sbb) {
        b.local(CARRY);
        b.op(if op == Alu::Adc { 0x7c } else { 0x7d });
    }
    b.mask(w);
    b.set(RESULT);
    publish_arithmetic(b, op, w, live);
    if let Operand::Register(r) = dst && crate::cpu::effect::writes_destination(op) {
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
            if w != Width::Byte {
                b.i64((w.bits() - 8) as u64);
                b.op(0x88);
            }
            b.i64(SF);
            b.op(0x83);
        });
        b.flag(live & PF, |b| {
            b.local(RESULT);
            b.op(0xa7);
            if w != Width::Byte {
                b.i32(255);
                b.op(0x71);
            }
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
    predicate(b, cc);
    if cc & 1 == 0 {
        b.op(0x45);
        b.op(0x45);
    }
}

fn predicate(b: &mut Bytes, cc: u8) {
    match cc >> 1 {
        0..=5 => {
            b.local(FLAGS);
            b.op(0xa7);
            b.i32(condition_lanes(cc) as i32);
            b.op(0x71);
            // Consumers use the predicate only as a Wasm condition.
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
                b.op(0xa7);
                b.i32(ZF as i32);
                b.op(0x71);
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
fn stack_address(displacement: i32) -> Address {
    Address {
        base: Some(4), index: None, scale: 0, displacement, rip: false,
        segment: crate::x86::Segment::Flat, narrow: false,
    }
}

/// The instruction determines its two inputs and where to commit the
/// result. Selection and emission share this one description. Each memory
/// source still goes through the normal read guard.
#[derive(Clone, Copy)]
enum Effect {
    Register(Width, Register, Operand, Operand),
    Store(Width, Address, Operand),
    StackControl,
}

/// One word, one effective address and one source. The same description
/// is used for selection, a committed page hit and an owner miss.
pub(crate) fn word_store(i: Instruction) -> Option<(Width, Address, Operand)> {
    use Instruction::*;
    use Operand::{Immediate as Imm, Memory as Mem, Register as Reg};
    Some(match i {
        Mov(w, Mem(a), src @ (Reg(_) | Imm(_))) => (w, a, src),
        Set(_, Mem(a)) => (Width::Byte, a, Imm(0)),
        BitTest(op, w, Mem(a), src @ (Reg(_) | Imm(_))) if op != BitOp::Test => (w, a, src),
        Alu(op, w, Mem(a), src @ (Reg(_) | Imm(_))) if crate::cpu::effect::writes_destination(op) =>
            (w, a, src),
        Push(w @ Width::Qword, src @ (Reg(_) | Imm(_))) => (w, stack_address(-8), src),
        PushFlags(w @ Width::Qword) => (w, stack_address(-8), Imm(0)),
        _ => return None,
    })
}

fn owner_effect(i: Instruction) -> Option<Effect> {
    use Instruction::*;
    use Operand::{Immediate as Imm, Memory as Mem, Register as Reg};
    Some(match i {
        Call(_) | Return(_) | Indirect(..) => Effect::StackControl,
        Exchange(w, Mem(a), Reg(src)) | ExchangeAdd(w, Mem(a), src)
        | CompareExchange(w, Mem(a), src) => Effect::Store(w, a, Reg(src)),
        DoubleShift(_, w, Reg(r), src, Imm(n))
            if w != Width::Word || n & 31 <= 16 =>
            Effect::Register(w, r, Reg(r), Reg(src)),
        Divide(_, w, src) | WideMultiply(_, w, src) => {
            let ax = Register { index: 0, high: false };
            Effect::Register(w, ax, Reg(ax), src)
        }
        _ => {
            let (w, a, src) = word_store(i)?;
            Effect::Store(w, a, src)
        }
    })
}

fn single_word(i: Instruction) -> bool {
    matches!(i, Instruction::Call(_) | Instruction::Return(_) | Instruction::Indirect(true, Operand::Register(_)))
        || word_store(i).is_some()
}

impl Effect {
    fn emit(self, b: &mut Bytes, plan: &Plan, i: usize, import: u64, check: impl FnOnce(&mut Bytes), lookup: Option<u64>) {
        let o = &plan.operations[i];
        let instruction = o.rule.instruction;
        let divide = matches!(instruction, Instruction::Divide(..));
        let guarded = lookup.filter(|_| single_word(instruction));
        if let Some(f) = guarded {
            match self {
                Effect::StackControl => b.stack_hit(f, plan, i),
                Effect::Store(w, a, src) => {
                    b.address(a, o, plan.entry);
                    b.set(LOADED);
                    b.store_hit(f, w, src, instruction);
                }
                Effect::Register(..) => unreachable!(),
            }
        }
        if lookup.is_some() && !matches!(self, Effect::Register(..)) { b.forget_words(); }
        b.local(0);
        b.i32(i as i32);
        match self {
            Effect::Register(w, _, a, src) => {
                b.value(a, if divide && w == Width::Byte { Width::Word } else { w });
                b.value(src, w);
            }
            Effect::StackControl => {
                b.local(REGS + 4);
                match instruction {
                    Instruction::Indirect(_, Operand::Memory(a)) =>
                        b.address(a, o, plan.entry),
                    Instruction::Indirect(_, src) => b.value(src, Width::Qword),
                    _ => b.i64(0),
                }
            }
            Effect::Store(w, a, src) => {
                // The ordinary scratch word carries the extra input into
                // CMPXCHG and the previous memory value out of all exchanges.
                if matches!(instruction, Instruction::CompareExchange(..)) {
                    b.local(SCRATCH);
                    b.local(REGS);
                    b.mask(w);
                    b.op(0x37);
                    b.u(3);
                    b.u(0);
                }
                if guarded.is_some() { b.local(LOADED); }
                else { b.address(a, o, plan.entry); }
                b.store_input(instruction, src, w);
            }
        }
        // DIV leaves flags untouched and uses the third input for DX.
        b.local(if divide { REGS + 2 } else { FLAGS });
        b.op(0x10);
        b.u(import);
        if guarded.is_some() { b.op(0x0b); }
        let store = !matches!(self, Effect::Register(..));
        if store || divide {
            if store {
                b.op(0x22); // preserve disposition until retirement
                b.u(INDEX.into());
            }
            check(b);
        } else {
            b.op(0x1a);
        }
        if let Effect::Register(w, r, ..) = self {
            let wide = divide || matches!(instruction, Instruction::WideMultiply(..));
            b.write_scratch(r, if wide && w == Width::Byte { Width::Word } else { w });
            if wide && w != Width::Byte {
                b.local(0);
                b.op(0x29);
                b.u(3);
                b.u(crate::code::frame_offset::NEXT.into());
                b.write(Register { index: 2, high: false }, w);
            }
        } else {
            if matches!(self, Effect::StackControl) {
                b.write_scratch(Register { index: 4, high: false }, Width::Qword);
                return;
            }
            if matches!(instruction, Instruction::Push(..) | Instruction::PushFlags(_)) {
                b.local(REGS + 4);
                b.i64(8);
                b.op(0x7d);
                b.set(REGS + 4);
            }
        }
        if !divide && !matches!(instruction, Instruction::Mov(..) | Instruction::Set(..) | Instruction::Push(..) | Instruction::PushFlags(_)) {
            b.load(frame::FLAG_OFFSET);
            b.set(FLAGS);
        }
        match instruction {
            Instruction::Exchange(w, _, Operand::Register(r)) | Instruction::ExchangeAdd(w, _, r) =>
                b.write_scratch(r, w),
            Instruction::CompareExchange(w, ..) => {
                condition(b, 5); // NZ updates the accumulator only on failure.
                b.op(0x04);
                b.byte(0x40);
                b.write_scratch(Register { index: 0, high: false }, w);
                b.op(0x0b);
            }
            _ => {}
        }
    }
}

/// Linked entry objects have a smaller, read-only import contract.
pub(crate) fn region_instruction(i: Instruction) -> bool {
    use Instruction::*;
    use Operand::{Register as Reg, Memory as Mem, Immediate as Imm};
    supported(i) || owner_effect(i).is_some()
        || matches!(i, Multiply(_, _, a, b) if !matches!((a, b), (Mem(_), Mem(_))))
        || matches!(i,
        Extend(..) | Conditional(..) | Set(_, Reg(_)) | Pop(Width::Qword, Reg(_))
        | Shift(_, _, Reg(_), Reg(_) | Imm(_)) | BitTest(BitOp::Test, _, Mem(_), Reg(_) | Imm(_))
        | BitTest(_, _, Reg(_), Reg(_) | Imm(_))
        | BitScan(..) | PopCount(..)
        | Alu(crate::x86::Alu::Not, _, Reg(_), _)
        | Alu(crate::x86::Alu::Compare | crate::x86::Alu::Test, _, Mem(_), Reg(_) | Imm(_))
    )
}

/// No load, store or stack effect. LEA itself does not dereference memory.
pub(crate) fn register_only(i: Instruction) -> bool {
    supported(i)
        && !matches!(i, Instruction::Push(..) | Instruction::Pop(..))
        && memory_operand(i).is_none()
}
/// Portable records keep their previous terminal-return contract.
pub(crate) fn supported_at(i: Instruction, terminal: bool) -> bool {
    match i {
        Instruction::Return(_) => terminal,
        Instruction::Call(_) | Instruction::Indirect(..) => false,
        _ => region_instruction(i),
    }
}
fn memory_operand(i: Instruction) -> Option<(crate::x86::Address, Width)> {
    match i {
        Instruction::Pop(w @ Width::Qword, Operand::Register(_)) => Some((stack_address(0), w)),
        Instruction::BitTest(BitOp::Test, w, Operand::Memory(a), _)
        | Instruction::BitScan(_, w, _, Operand::Memory(a))
        | Instruction::PopCount(w, _, Operand::Memory(a))
        | Instruction::Divide(_, w, Operand::Memory(a))
        | Instruction::WideMultiply(_, w, Operand::Memory(a))
        | Instruction::Multiply(w, _, Operand::Memory(a), _)
        | Instruction::Multiply(w, _, _, Operand::Memory(a))
        | Instruction::Extend(_, w, _, _, Operand::Memory(a))
        | Instruction::Conditional(_, w, _, Operand::Memory(a))
        | Instruction::Alu(Alu::Compare | Alu::Test, w, Operand::Memory(a), _)
        | Instruction::Mov(w, _, Operand::Memory(a))
        | Instruction::Alu(_, w, _, Operand::Memory(a)) => Some((a, w)),
        _ => None,
    }
}
impl Bytes {
    fn location(&mut self, pc: u64, entry: u64) {
        self.local(START);
        if pc != entry {
            self.i64(pc.wrapping_sub(entry));
            self.op(0x7c);
        }
    }
    fn address(&mut self, a: Address, o: &crate::region::Operation, entry: u64) {
        // Fold instruction-relative constants once. Emit a sum only
        // for the nonempty terms of the effective address.
        let displacement = a.displacement as i64 as u64;
        if a.rip {
            self.location(o.pc.wrapping_add(o.rule.length.into()).wrapping_add(displacement), entry);
        } else if let Some(r) = a.base {
            self.local(REGS + r as u32);
        }
        let base = a.rip || a.base.is_some();
        if let Some(r) = a.index {
            self.local(REGS + r as u32);
            if a.scale != 0 {
                self.i64(a.scale as u64);
                self.op(0x86);
            }
            if base { self.op(0x7c); }
        }
        if !a.rip {
            if !base && a.index.is_none() {
                self.i64(displacement);
            } else if displacement != 0 {
                self.i64(displacement);
                self.op(0x7c);
            }
        }
        // Register bit indices address a signed bit string. Round down
        // to the containing word before address-size wrap and FS/GS.
        // An immediate only selects a bit in the addressed word.
        if let Instruction::BitTest(_, w, _, src @ Operand::Register(_)) = o.rule.instruction {
            self.value(src, w);
            self.sign_extend(w);
            self.i64(3);
            self.op(0x87); // signed bit offset -> byte offset
            self.i64(!(u64::from(w.bits() / 8) - 1));
            self.op(0x83);
            self.op(0x7c);
        }
        if a.narrow {
            self.i64(u32::MAX as u64);
            self.op(0x83);
        }
        if a.segment != crate::x86::Segment::Flat {
            self.load(if a.segment == crate::x86::Segment::Fs { 144 } else { 152 });
            self.op(0x7c);
        }
    }
    fn exit(&mut self, pc: u64, entry: u64, depth: u32) {
        self.location(pc, entry);
        self.set(PC);
        self.op(0x0c);
        self.u(u64::from(depth) + 1);
    }
}

/// The prefix is compile-time information. Only a fault, invalidation or
/// block boundary has to make it visible in the generated function.
#[derive(Clone, Copy)]
struct Prefix<'a> {
    plan: &'a Plan,
    done: &'a [usize],
}

impl Prefix<'_> {
    fn commit(self, b: &mut Bytes) {
        if let Some(&last) = self.done.last() {
            b.location(self.plan.operations[last].pc, self.plan.entry);
            b.set(LAST);
            b.local(LEFT);
            b.i32(self.done.len() as i32);
            b.op(0x6b);
            b.set(LEFT);
        }
    }

    /// The preceding prefix is funded, so a single additional operation
    /// can fail only at equality. A longer grant names its first operation
    /// for the binding to finish if the budget falls inside the block.
    fn fund(self, b: &mut Bytes, pc: u64, ordinal: usize, end: usize, depth: u32) {
        b.local(LEFT);
        if end == self.done.len() + 1 {
            b.i32(self.done.len() as i32);
            b.op(0x46); // i32.eq
            self.reject_if(b, pc, depth);
        } else {
            b.i32(end as i32);
            b.op(0x49); // i32.lt_u
            b.op(0x04);
            b.byte(0x40);
            b.local(0);
            b.i32(ordinal as i32 + 1);
            b.op(0x3b); // i32.store16
            b.u(1);
            b.u(crate::code::frame_offset::SHORT.into());
            self.commit(b);
            b.exit(pc, self.plan.entry, depth + 1);
            b.op(0x0b);
        }
    }

    fn reject_if(self, b: &mut Bytes, pc: u64, depth: u32) {
        b.op(0x04);
        b.byte(0x40);
        self.commit(b);
        b.exit(pc, self.plan.entry, depth + 1);
        b.op(0x0b);
    }

    fn require(self, b: &mut Bytes, pc: u64, depth: u32) {
        b.op(0x45);
        self.reject_if(b, pc, depth);
    }
}

/// Operation ordinals are the stable ABI for callbacks and resumes. Layout
/// is private to this function. Schedule the forward DAG with a LIFO ready
/// list so a newly available continuation normally falls through. Each edge
/// is visited a constant number of times, including at joins and cycles.
struct Labels {
    order: Vec<usize>,
    starts: Vec<usize>,
    rank: Vec<u32>,
    selectors: Vec<u32>,
    table_len: u32,
}

impl Labels {
    fn new(plan: &Plan, cursor: bool, heads: Option<&mut Vec<u16>>) -> Self {
        let n = plan.operations.len();
        let successors = |i: usize| {
            let op = &plan.operations[i];
            let branch = matches!(op.rule.instruction, Instruction::Branch(..));
            [op.taken, op.fallthrough].into_iter().take(if branch { 2 } else { 1 })
                .filter_map(|t| if let Target::Inside(j) = t { Some(j as usize) } else { None })
        };
        let mut pending = vec![0u32; n];
        for i in 0..n {
            for j in successors(i).filter(|&j| j > i) {
                pending[j] += 1;
            }
        }
        let mut head: Vec<_> = pending.iter().map(|&n| cursor || n == 0).collect();
        let mut ready: Vec<_> = (0..n).rev().filter(|&i| pending[i] == 0).collect();
        let mut order = Vec::with_capacity(n);
        let mut rank = vec![0; n];
        while let Some(i) = ready.pop() {
            rank[i] = order.len() as u32;
            order.push(i);
            for j in successors(i).filter(|&j| j > i) {
                pending[j] -= 1;
                if pending[j] == 0 { ready.push(j); }
            }
        }
        // Only a direct continuation with no alternate entry may share
        // a grant. Cursor ordinals are externally reachable entries too.
        for i in 0..n {
            let branch = matches!(plan.operations[i].rule.instruction, Instruction::Branch(..));
            for j in successors(i) {
                head[j] |= branch || rank[j] != rank[i] + 1;
            }
        }
        let mut starts = Vec::new();
        for (pos, &i) in order.iter().enumerate() {
            if head[i] { starts.push(pos); }
            rank[i] = starts.len() as u32 - 1;
        }
        starts.push(n);
        let mut selectors = vec![u32::MAX; n];
        selectors[0] = 0;
        for block in starts.windows(2) {
            let i = order[block[1] - 1];
            for j in successors(i) {
                if rank[j] <= rank[i] { selectors[j] = 0; }
            }
        }
        // Export only real block boundaries. The selector order is the
        // operation order used by the br_table below, not the layout order.
        if let Some(heads) = heads {
            for (i, &start) in head.iter().enumerate() {
                if start {
                    selectors[i] = 0;
                    heads.push(i as u16);
                }
            }
        }
        let mut count = 0;
        for slot in &mut selectors {
            if cursor || *slot == 0 {
                *slot = count;
                count += 1;
            }
        }
        let table_len = if cursor || count > 1 { count } else { 0 };
        Self { order, starts, rank, selectors, table_len }
    }

    fn enter(&self, b: &mut Bytes) {
        b.op(0x02);
        b.byte(0x40); // materialization exit
        b.op(0x03);
        b.byte(0x40); // loop
        b.op(0x02);
        b.byte(0x40); // reject an invalid selector
        for _ in 1..self.starts.len() {
            b.op(0x02);
            b.byte(0x40);
        }
        if self.table_len != 0 {
            b.local(INDEX);
            b.op(0x0e);
            b.u(u64::from(self.table_len));
            for (i, &slot) in self.selectors.iter().enumerate() {
                if slot != u32::MAX {
                    b.u(self.rank[i].into());
                }
            }
            b.u((self.starts.len() - 1) as u64);
        }
    }

    // After the current label closes, the enclosing blocks are the
    // remaining labels, the invalid-selector trap, the loop and the exit.
    fn depth(&self, i: usize) -> u32 {
        (self.starts.len() - 1 - i) as u32
    }

    fn edge(&self, b: &mut Bytes, i: usize, target: Target, entry: u64, nested: u32) {
        let depth = self.depth(i) + nested;
        match target {
            Target::Outside(e) => b.exit(e.pc, entry, depth),
            Target::Inside(j) if self.rank[j as usize] > i as u32 => {
                // A taken branch must also leave the condition's if.
                let skip = self.rank[j as usize] - i as u32 - 1;
                if skip + nested != 0 {
                    b.op(0x0c);
                    b.u(u64::from(skip + nested));
                }
            }
            Target::Inside(j) => {
                if self.table_len != 0 {
                    b.i32(self.selectors[j as usize] as i32);
                    b.set(INDEX);
                }
                b.op(0x0c);
                b.u(u64::from(depth));
            }
        }
    }
}

fn pure_or_guarded(i: Instruction) -> bool {
    supported(i) && !matches!(i, Instruction::Push(..) | Instruction::Pop(..))
}
/// A read can reuse one stable value or an owner's committed address.
/// Both privileges end when the current call returns.
#[derive(Clone, Copy, Default)]
enum ReadGuard {
    #[default]
    Ordinary,
    Invariant(usize),
    Paged(u64),
}

impl ReadGuard {
    fn at(self, i: usize) -> Self {
        match self {
            Self::Invariant(site) if site != i => Self::Ordinary,
            _ => self,
        }
    }
    fn lookup(self) -> Option<u64> {
        if let Self::Paged(f) = self { Some(f) } else { None }
    }
}

#[derive(Default)]
struct Imports {
    read: bool,
    stack: bool,
    effect: bool,
}

impl Imports {
    fn count(&self) -> u64 {
        u64::from(self.read) + u64::from(self.stack) + u64::from(self.effect)
    }
}

fn guarded_operand(
    b: &mut Bytes,
    a: crate::x86::Address,
    w: Width,
    o: &crate::region::Operation,
    entry: u64,
    guard: ReadGuard,
    check: impl FnOnce(&mut Bytes, u32),
) {
    let once = matches!(guard, ReadGuard::Invariant(_));
    let lookup = guard.lookup();
    if once {
        b.local(scoped_read::VALID);
        b.op(0x45);
        b.op(0x04);
        b.byte(0x40);
    }
    if let Some(f) = lookup {
        b.address(a, o, entry);
        b.set(LOADED);
        b.read_hit(f, w);
        b.forget_words();
    }
    b.local(MEMORY);
    if lookup.is_some() { b.local(LOADED); } else { b.address(a, o, entry); }
    b.i32((w.bits() / 8) as i32);
    b.local(SCRATCH);
    b.op(0x10);
    b.u(0);
    if once { b.op(0x22); b.u(scoped_read::VALID.into()); }
    check(b, u32::from(once || lookup.is_some()));
    b.local(SCRATCH);
    b.op(0x29);
    b.u(3);
    b.u(0);
    b.set(LOADED);
    if once {
        b.local(scoped_read::VALID);
        b.i32(2);
        b.op(0x46);
        b.set(scoped_read::VALID);
    }
    if once || lookup.is_some() { b.op(0x0b); }
}
/// A funded block has no interior budget cuts. Start with every flag
/// observable and undo one instruction at a time. A possible fault or
/// transfer exposes the complete input state before that instruction.
fn flags_before(ins: Instruction, live: u64) -> u64 {
    use crate::cpu::effect::{arithmetic_flags_written, PRODUCT_FLAGS};
    if memory_operand(ins).is_some() || owner_effect(ins).is_some() {
        return ARITHMETIC;
    }
    match ins {
        Instruction::Branch(cc, _) | Instruction::Conditional(cc, ..) | Instruction::Set(cc, _) =>
            live | condition_lanes(cc),
        Instruction::Carry(_) => live & !CF,
        Instruction::Alu(Alu::Adc | Alu::Sbb, ..) => CF,
        Instruction::Alu(op, ..) => live & !arithmetic_flags_written(op),
        Instruction::Multiply(..) => live & !PRODUCT_FLAGS,
        Instruction::Nop | Instruction::Jump(_) | Instruction::Mov(..) | Instruction::Extend(..)
        | Instruction::Lea(..) | Instruction::Shift(..) => live,
        _ => ARITHMETIC,
    }
}

/// The ALU inputs and result remain in their locals through a following
/// conditional transfer. If the chosen successor overwrites every produced
/// flag before observation, only an underfunded grant can expose them.
struct BranchFlags {
    op: Alu,
    width: Width,
    written: u64,
    threshold: [i32; 2],
}

impl BranchFlags {
    fn select(plan: &Plan, block: &[usize], labels: &Labels, inputs: &[u64]) -> Option<Self> {
        let [.., producer, branch] = *block else { return None };
        let tail = &plan.operations[branch];
        let Instruction::Branch(cc, _) = tail.rule.instruction else { return None };
        let ins = plan.operations[producer].rule.instruction;
        let Instruction::Alu(op, width, ..) = ins else { return None };
        let written = crate::cpu::effect::arithmetic_flags_written(op);
        if written == 0 || owner_effect(ins).is_some() { return None; }
        match cc {
            4 | 5 => {}
            2 | 3 | 6 | 7 | 12..=15 if matches!(op, Alu::Compare | Alu::Sub) => {}
            _ => return None,
        }
        // A threshold of u32::MAX includes every possible remaining
        // budget, even when the caller started with u32::MAX.
        let threshold = [tail.taken, tail.fallthrough].map(|edge| {
            if let Target::Inside(i) = edge {
                let j = labels.rank[i as usize] as usize;
                if inputs[j] & written == 0 {
                    return (labels.starts[j + 1] - labels.starts[j] - 1) as i32;
                }
            }
            -1
        });
        (threshold != [-1; 2]).then_some(Self { op, width, written, threshold })
    }

    fn emit(self, b: &mut Bytes, cc: u8) {
        if matches!(cc, 4 | 5) {
            b.local(RESULT);
            b.op(0x50);
            if cc == 5 { b.op(0x45); }
        } else {
            for input in [A, B] {
                b.local(input);
                if cc >= 12 { b.sign_extend(self.width); }
            }
            b.op(match cc {
                2 => 0x54, 3 => 0x5a, 6 => 0x58, 7 => 0x56,
                12 => 0x53, 13 => 0x59, 14 => 0x57, 15 => 0x55,
                _ => unreachable!(),
            });
        }
        b.set(INDEX);
        b.local(LEFT);
        b.i32(self.threshold[0]);
        if self.threshold[0] != self.threshold[1] {
            b.i32(self.threshold[1]);
            b.local(INDEX);
            b.op(0x1b);
        }
        b.op(0x4d); // i32.le_u
        b.op(0x04);
        b.byte(0x40);
        publish_arithmetic(b, self.op, self.width, self.written);
        b.op(0x0b);
        b.local(INDEX);
    }
}

fn emit_pure(b: &mut Bytes, o: &crate::region::Operation, entry: u64) {
    emit_value(b, o, entry, ARITHMETIC)
}

fn emit_value(b: &mut Bytes, o: &crate::region::Operation, entry: u64, live: u64) {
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
        Instruction::Extend(w, source, signed, r, v) => {
            b.value(v, source);
            if signed {
                b.sign_extend(source);
            }
            b.write(r, w);
        }
        Instruction::Conditional(cc, w, r, v) => {
            b.value(v, w);
            b.value(Operand::Register(r), w);
            predicate(b, cc);
            b.op(0x1b);
            b.write(r, w);
        }
        Instruction::Multiply(w, r, lhs, rhs) => bits::multiply(b, w, r, lhs, rhs, live),
        Instruction::Shift(op, w, Operand::Register(r), count) => bits::shift(b, op, w, r, count, live),
        Instruction::BitTest(op, w, dst, src) => bits::test(b, op, w, dst, src),
        Instruction::BitScan(back, w, r, src) => bits::scan(b, Some(back), w, r, src),
        Instruction::PopCount(w, r, src) => bits::scan(b, None, w, r, src),
        Instruction::Set(cc, Operand::Register(r)) => {
            condition(b, cc);
            b.op(0xad);
            b.write(r, Width::Byte);
        }
        Instruction::Lea(w, r, mut a) => {
            a.segment = crate::x86::Segment::Flat;
            b.address(a, o, entry);
            b.write(r, w);
        }
        Instruction::Alu(op, w, dst, src) => {
            let flags = live & crate::cpu::effect::arithmetic_flags_written(op);
            if flags != 0 || crate::cpu::effect::writes_destination(op) {
                arithmetic(b, op, w, dst, src, flags);
            }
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
    (a.index.is_none() && a.displacement == displacement && !a.rip && !a.narrow && a.segment == crate::x86::Segment::Flat)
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
    // Estimate the work saved by an open grant. A memory operation
    // includes an address and a checked access. Never bill this estimate
    // to the guest. Only plans shorter than the threshold need a scan.
    pub(crate) fn worth_dispatch(&self) -> bool {
        const MIN_WORK: usize = 11;
        self.operations.len() >= MIN_WORK || self.operations.iter().map(|o| {
            let op = o.rule.instruction;
            // A control transfer also resolves and checks the actual target.
            match owner_effect(op) {
                Some(Effect::StackControl) => 4,
                Some(Effect::Store(..)) => 3,
                _ if memory_operand(op).is_some() => 3,
                _ => 1,
            }
        }).sum::<usize>() >= MIN_WORK
    }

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
        self.compile_for(direct_loops, allow_cursor, false, None)
    }
    pub(crate) fn compile_for(
        &self, direct_loops: bool, allow_cursor: bool, paged: bool, heads: Option<&mut Vec<u16>>,
    ) -> Option<Vec<u8>> {
        if let Some(kernel) = self.span_kernel(direct_loops) {
            return Some(match kernel {
                SpanKernel::ByteCopy(_) => byte_copy::ByteCopy::module(),
                SpanKernel::WordFold(_) | SpanKernel::WordCopy(_) => byte_copy::ByteCopy::span_module(true),
                SpanKernel::FloatTape(shape) => shape.vector_module(&self.operations)
                    .unwrap_or_else(|| byte_copy::ByteCopy::span_module(true)),
            });
        }
        self.compile_region(direct_loops, allow_cursor, paged, heads)
    }

    // Span kernels return their own module without entering the region emitter.
    #[inline(never)]
    fn compile_region(
        &self, direct_loops: bool, allow_cursor: bool, paged: bool, heads: Option<&mut Vec<u16>>,
    ) -> Option<Vec<u8>> {
        let n = self.operations.len();
        if n == 0 {
            return None;
        }
        let local = self.owner_local();
        if local {
            if self.entry != self.operations[0].pc || !xmm_loop::closed(&self.operations) {
                return None;
            }
        } else if self.operations.iter().any(|o| !region_instruction(o.rule.instruction))
        {
            return None;
        }
        let mut imports = Imports::default();
        let mut words = false;
        for o in &self.operations {
            let ins = o.rule.instruction;
            imports.read |= memory_operand(ins).is_some();
            imports.effect |= owner_effect(ins).is_some();
            imports.stack |= matches!(ins, Instruction::Push(Width::Qword, Operand::Memory(_))
                | Instruction::Pop(Width::Qword, Operand::Memory(_)));
            words |= single_word(ins);
        }
        let guard = if paged && (imports.read || words) {
            // run follows the imports, then the module-local word lookup.
            ReadGuard::Paged(imports.count() + 1)
        } else if direct_loops && !local && !imports.effect {
            scoped_read::one_site(self).map_or(ReadGuard::Ordinary, ReadGuard::Invariant)
        } else {
            ReadGuard::Ordinary
        };
        let auxiliary = !matches!(guard, ReadGuard::Ordinary);
        let (block, latch) = if local {
            (None, None)
        } else {
            register_block::RegisterLoop::select(self)
        };
        // Only a proved register lap can exceed a bounded graph walk.

        if n > crate::runtime::Engine::SPAN_CAPACITY
            || (n > crate::region::OBSERVED_LIMIT && block.is_none() && latch.is_none())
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
        let cursor = allow_cursor && self.has_backedge();
        let mut b = Bytes::from(Vec::with_capacity(256));
        b.u(5 + u64::from(auxiliary) + u64::from(guard.lookup().is_some()));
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
        if auxiliary {
            if guard.lookup().is_some() {
                b.0.extend([3, 0x7f, 2, 0x7e]); // pointer, two biases, two virtual page bases
            } else {
                b.0.extend([1, 0x7f]);
            }
        }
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
        // The observed binding owns the operation ordinals and can
        // complete a strict prefix. A standalone export has to materialize
        // every possible cut itself, including before its first read.
        let bound = heads.is_some();
        // Entry labels must be independent of earlier reads and resume state.
        let heads = heads.filter(|_| !cursor && !local && block.is_none() && latch.is_none()
            && dag.is_none() && !matches!(guard, ReadGuard::Invariant(..)));
        let mut header = b;
        let mut b = Bytes::from(Vec::with_capacity(256));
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
        } else if heads.is_some() {
            // PC is the actual destination. Relative offsets use the
            // original base, also for a block located below that base.
            b.local(0);
            b.op(0x29);
            b.u(3);
            b.u(crate::code::frame_offset::LAST_PC.into());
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
            dag.emit(&mut b, self, guard, cursor);
        } else if let Some(latch) = latch {
            latch.emit(&mut b, cursor);
        } else {
            let labels = Labels::new(self, cursor, heads);
            let mut demand = vec![ARITHMETIC; n];
            let mut inputs = Vec::with_capacity(labels.starts.len());
            for range in labels.starts.windows(2) {
                let mut live = ARITHMETIC;
                if bound {
                    for &i in labels.order[range[0]..range[1]].iter().rev() {
                        demand[i] = live;
                        live = flags_before(self.operations[i].rule.instruction, live);
                    }
                }
                inputs.push(live);
            }
            labels.enter(&mut b);
            for (pos, range) in labels.starts.windows(2).enumerate() {
                b.op(0x0b);
                let depth = labels.depth(pos);
                let block = &labels.order[range[0]..range[1]];
                let pending = BranchFlags::select(self, block, &labels, &inputs);
                let prefix = |len| Prefix { plan: self, done: &block[..len] };
                for (k, &i) in block.iter().enumerate() {
                    let o = &self.operations[i];
                    if k == 0 || !bound {
                        let end = if bound { block.len() } else { k + 1 };
                        prefix(k).fund(&mut b, o.pc, i, end, depth);
                    }
                    let check = |b: &mut Bytes, nested| prefix(k).require(b, o.pc, depth + nested);
                    let instruction = o.rule.instruction;
                    if let Some((a, w)) = memory_operand(instruction) {
                        guarded_operand(
                            &mut b,
                            a,
                            w,
                            o,
                            self.entry,
                            guard.at(i),
                            check,
                        );
                    }
                    let effect = owner_effect(instruction);
                    let store = matches!(effect, Some(Effect::Store(..) | Effect::StackControl));
                    if let Some(effect) = effect {
                        let import = u64::from(imports.read) + u64::from(imports.stack);
                        effect.emit(&mut b, self, i, import, |b| check(b, 0), guard.lookup());
                    } else {
                        match instruction {
                            Instruction::Pop(Width::Qword, Operand::Register(r)) => {
                                b.local(REGS + 4);
                                b.i64(8);
                                b.op(0x7c);
                                b.set(REGS + 4);
                                b.local(LOADED); // POP RSP commits the popped value last.
                                b.write(r, Width::Qword);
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
                                    b.address(a, o, self.entry);
                                }
                                if pop {
                                    b.local(B);
                                    b.set(REGS + 4); // effective address uses new RSP
                                    b.address(a, o, self.entry);
                                    b.local(A);
                                    b.set(REGS + 4); // no architectural effect before success
                                } else {
                                    b.local(B);
                                }
                                b.op(0x10);
                                b.u(u64::from(imports.read));
                                check(&mut b, 0);
                                b.local(B);
                                b.set(REGS + 4);
                            }
                            Instruction::VectorBinary(..) | Instruction::VectorShuffle(..) | Instruction::SignedIntToDouble(..) => {
                                xmm_loop::decode(instruction)?.emit(&mut b);
                            }
                            Instruction::Alu(op, w, dst, src) if pending.is_some() && k + 2 == block.len() =>
                                arithmetic(&mut b, op, w, dst, src, 0),
                            _ => emit_value(&mut b, o, self.entry, demand[i]),
                        }
                    }
                    if store {
                        b.local(INDEX);
                        b.i32(1);
                        b.op(0x47); // store committed and invalidated code
                        b.op(0x04);
                        b.byte(0x40);
                        prefix(k + 1).commit(&mut b);
                        if matches!(effect, Some(Effect::StackControl)) {
                            b.local(0);
                            b.op(0x29);
                            b.u(3);
                            b.u(crate::code::frame_offset::NEXT.into());
                            b.set(PC);
                            b.op(0x0c);
                            b.u(u64::from(depth) + 2);
                        } else {
                            let pc = o.pc.wrapping_add(o.rule.length as u64);
                            b.exit(pc, self.entry, depth + 1);
                        }
                        b.op(0x0b);
                    }
                    if matches!(
                        instruction,
                        Instruction::Push(_, Operand::Memory(_)) | Instruction::Pop(_, Operand::Memory(_))
                    ) {
                        // A store may revoke executable dependencies. Re-enter the
                        // dispatcher after this committed instruction, before using any
                        // later captured operation from the current artifact.
                        prefix(k + 1).commit(&mut b);
                        b.exit(o.pc.wrapping_add(o.rule.length as u64), self.entry, depth);
                    }
                }
                prefix(block.len()).commit(&mut b);
                let o = &self.operations[*block.last().unwrap()];
                if let Instruction::Branch(cc, _) = o.rule.instruction {
                    if let Some(flags) = pending { flags.emit(&mut b, cc); }
                    else { predicate(&mut b, cc); }
                    b.op(0x04);
                    b.byte(0x40);
                    labels.edge(&mut b, pos, o.taken, self.entry, 1);
                    b.op(0x0b);
                    labels.edge(&mut b, pos, o.fallthrough, self.entry, 0);
                } else {
                    labels.edge(&mut b, pos, o.taken, self.entry, 0);
                }
            }
            b.op(0x0b);
            b.op(0x00); // invalid dispatch is never a guest side exit
            b.op(0x0b);
            b.op(0x0b);
        }
        frame::emit(&mut header, &mut b);
        Some(Self::module_bytes(header, b, imports, guard, cursor))
    }

    fn module_bytes(header: Bytes, b: Bytes, imports: Imports, guard: ReadGuard, cursor: bool) -> Vec<u8> {
        let function = imports.count();
        let Imports { read: reads_memory, stack: stack_memory, effect: effects } = imports;
        let lookup = guard.lookup().is_some();
        let mut module = Bytes::from(b"\0asm\x01\0\0\0".to_vec());
        if matches!(guard, ReadGuard::Invariant(_)) {
            let mut marker = Bytes::default();
            marker.name("sods.scoped-read.v1");
            module.section(0, marker);
        }
        let mut ty = Bytes::default();
        ty.u(1 + function + u64::from(lookup));
        ty.byte(0x60);
        ty.u(2);
        ty.byte(0x7f);
        ty.byte(0x7f);
        ty.u(1);
        ty.byte(0x7f);
        const WORD: [u8; 8] = [0x60, 4, 0x7f, 0x7e, 0x7f, 0x7f, 1, 0x7f];
        if reads_memory { ty.0.extend(WORD); }
        if stack_memory {
            ty.byte(0x60);
            ty.u(3);
            ty.byte(0x7f);
            ty.byte(0x7e);
            ty.byte(0x7e);
            ty.u(1);
            ty.byte(0x7f);
        }
        if effects {
            // (frame, operation, lhs, rhs, flags) -> disposition
            ty.0.extend([0x60, 5, 0x7f, 0x7f, 0x7e, 0x7e, 0x7e, 1, 0x7f]);
        }
        if lookup {
            ty.0.extend([0x60, 4, 0x7f, 0x7e, 0x7f, 0x7f, 3, 0x7f, 0x7e, 0x7f]);
        }
        module.section(1, ty);
        let mut imports = Bytes::default();
        imports.u(1 + function);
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
        if effects {
            imports.name("engine");
            imports.name("effect");
            imports.byte(0);
            imports.u(function);
        }
        module.section(2, imports);
        let mut functions = Bytes::default();
        functions.u(1 + u64::from(lookup));
        functions.u(0);
        if lookup { functions.u(1 + function); }
        module.section(3, functions);
        let mut exports = Bytes::default();
        exports.u(1 + u64::from(cursor));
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
        code.u(1 + u64::from(lookup));
        code.u((header.0.len() + b.0.len()) as u64);
        code.0.extend(header.0);
        code.0.extend(b.0);
        if lookup {
            let body = words::lookup();
            code.u(body.0.len() as u64);
            code.0.extend(body.0);
        }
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
