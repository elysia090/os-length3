//! Compiles an immutable observed region to Wasm. Closed register loops and
//! admitted acyclic loop bodies can bypass the dense dispatch. Cold entries,
//! effects and failed read guards still leave before the next instruction.
//! Both paths return the exact completed prefix for every finite budget.
pub mod region;
pub(crate) mod witness;
pub(crate) mod byte_copy;
pub(crate) mod word_fold;
pub(crate) mod word_copy;
pub(crate) mod fp_tape;
pub(crate) mod entry;
mod bits;
mod deferred;
mod direct_dag;
mod frame;
mod words;
mod xmm_bitlap;
pub(crate) mod xmm_loop;
mod register_block;
pub(crate) use register_block::unfinished_register_chain;

/// The compiled function at Wasm table index `index`, as `F`. Only the Wasm
/// build installs compiled modules, so elsewhere no index ever reaches here.
pub(crate) unsafe fn compiled<F: Copy>(index: u32) -> F {
    #[cfg(target_arch = "wasm32")]
    return unsafe { core::mem::transmute_copy(&(index as usize)) };
    #[cfg(not(target_arch = "wasm32"))]
    unreachable!("compiled function {index} outside WebAssembly")
}
pub(crate) use register_block::CountdownDemand;
pub(crate) use register_block::handoff_lap::join as join_handoff_lap;
pub(crate) use register_block::HandoffCountdown;
mod scoped_read;
pub(crate) mod template;

use crate::{
    arch::x86::{AF, ARITHMETIC, CF, OF, PF, SF, ZF},
    jit::region::{Exit, ExitKind, Head, Plan, Target},
    arch::x86::decode::{Address, Alu, BitOp, Instruction, Operand, Register, Width},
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
    tail: Option<(u32, u64)>,
    calls: bool,
    returns: bool,
    cyclic: bool,
    windows: words::Windows,
    projected: bool,
    batch: Option<Batch>,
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
        if w == Width::Dword {
            self.0.extend([0xa7, 0xad]); // wrap to i32, then zero-extend
        } else if w != Width::Qword {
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
        self.write_lane(r, w);
    }
    // The value on the operand stack already fits in its guest lane.
    fn write_lane(&mut self, r: Register, w: Width) {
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
    alu_result(b, op, w, dst, src, true);
    b.set(RESULT);
    publish_arithmetic(b, op, w, live);
    if let Operand::Register(r) = dst && crate::arch::x86::effect::writes_destination(op) {
        b.local(RESULT);
        b.write_lane(r, w);
    }
}
fn alu_result(b: &mut Bytes, op: Alu, w: Width, dst: Operand, src: Operand, retain: bool) {
    // Logical status depends on the result alone. Pure destinations
    // with no status consumer can stay on the Wasm operand stack.
    let inputs = retain && !matches!(op, Alu::Test | Alu::And | Alu::Or | Alu::Xor | Alu::Not);
    let capture = |b: &mut Bytes, slot: u32| {
        if !inputs { return; }
        b.op(0x22); // local.tee
        b.u(slot.into());
    };
    if op == Alu::Neg { b.i64(0); } else { b.value(dst, w); }
    capture(b, A);
    match op {
        Alu::Neg => b.value(dst, w),
        Alu::Not => b.i64(w.mask()),
        _ => b.value(src, w),
    }
    capture(b, B);
    b.op(match op {
        Alu::Add | Alu::Adc | Alu::Inc => 0x7c,
        Alu::Sub | Alu::Sbb | Alu::Compare | Alu::Dec | Alu::Neg => 0x7d,
        Alu::And | Alu::Test => 0x83,
        Alu::Or => 0x84,
        Alu::Xor | Alu::Not => 0x85,
    });
    if matches!(op, Alu::Adc | Alu::Sbb) {
        b.local(FLAGS);
        b.i64(CF);
        b.op(0x83);
        capture(b, CARRY);
        b.op(if op == Alu::Adc { 0x7c } else { 0x7d });
    }
    b.mask(w);
}
/// Publish only the demanded status lanes. Logical operations use RESULT.
/// Arithmetic also retains A, B and the carry input for ADC/SBB.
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
                // Move just the sign bit to the overflow lane.
                b.i64(u64::from(w.bits().abs_diff(12)));
                b.op(if w == Width::Byte { 0x86 } else { 0x88 });
                b.i64(OF);
                b.op(0x83);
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
        segment: crate::arch::x86::decode::Segment::Flat, narrow: false,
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
    Repeat,
    Control,
    Vector(Address),
}

/// One word, one effective address and one source. The same description
/// is used for selection, a committed page hit and an owner miss.
pub(crate) fn word_store(i: Instruction) -> Option<(Width, Address, Operand)> {
    use Instruction::*;
    use Operand::{Immediate as Imm, Memory as Mem, Register as Reg};
    Some(match i {
        Mov(w, Mem(a), src @ (Reg(_) | Imm(_)))
        | Shift(_, w, Mem(a), src @ (Reg(_) | Imm(_))) => (w, a, src),
        Set(_, Mem(a)) => (Width::Byte, a, Imm(0)),
        VectorLow(false, 0..=15, Mem(a)) => (Width::Qword, a, Imm(0)),
        VectorScalar(false, w @ (Width::Dword | Width::Qword), 0..=15, Mem(a)) => (w, a, Imm(0)),
        BitTest(op, w, Mem(a), src @ (Reg(_) | Imm(_))) if op != BitOp::Test => (w, a, src),
        Alu(op, w, Mem(a), src @ (Reg(_) | Imm(_))) if crate::arch::x86::effect::writes_destination(op) =>
            (w, a, src),
        Push(w @ Width::Qword, src @ (Reg(_) | Imm(_))) => (w, stack_address(-8), src),
        PushFlags(w @ Width::Qword) => (w, stack_address(-8), Imm(0)),
        _ => return None,
    })
}

fn owner_effect(i: Instruction) -> Option<Effect> {
    use Instruction::*;
    use Operand::{Memory as Mem, Register as Reg};
    Some(match i {
        Call(_) | Return(_) | Indirect(..) => Effect::StackControl,
        String { repeat: 1.., .. } => Effect::Repeat,
        Syscall | System(crate::arch::x86::decode::System::ReadSegment(_, _, Reg(_)) | crate::arch::x86::decode::System::PopFlags(_)
            | crate::arch::x86::decode::System::Interrupt(_) | crate::arch::x86::decode::System::Tsc
            | crate::arch::x86::decode::System::VerifySegment(_, Reg(_) | Mem(_)) | crate::arch::x86::decode::System::Sysret
            | crate::arch::x86::decode::System::Breakpoint | crate::arch::x86::decode::System::InterruptReturn | crate::arch::x86::decode::System::SwapGs
            | crate::arch::x86::decode::System::CpuId | crate::arch::x86::decode::System::Msr(_)
            | crate::arch::x86::decode::System::Invalidate(_) | crate::arch::x86::decode::System::Control(_, 3, _)) => Effect::Control,
        Exchange(w, Mem(a), Reg(src)) | ExchangeAdd(w, Mem(a), src)
        | CompareExchange(w, Mem(a), src) => Effect::Store(w, a, Reg(src)),
        Divide(_, w, src) | WideMultiply(_, w, src) => {
            let ax = Register { index: 0, high: false };
            Effect::Register(w, ax, Reg(ax), src)
        }
        _ => {
            if let Some(a) = i.vector_address() { return Some(Effect::Vector(a)); }
            let (w, a, src) = word_store(i)?;
            Effect::Store(w, a, src)
        }
    })
}

fn pushes_return_address(i: Instruction) -> bool {
    matches!(i, Instruction::Call(_) | Instruction::Indirect(true, Operand::Register(_)))
}

fn single_word(i: Instruction) -> bool {
    pushes_return_address(i) || matches!(i, Instruction::Return(_)) || word_store(i).is_some()
}

impl Effect {
    fn checked(self) -> bool { !matches!(self, Effect::Register(..)) }

    fn emit(
        self, b: &mut Bytes, prefix: Prefix<'_>, i: usize, suffix: usize,
        import: u64, depth: u32, lookup: Option<u64>,
    ) {
        let plan = prefix.plan;
        let o = &plan.operations[i];
        let instruction = o.rule.instruction;
        let divide = matches!(instruction, Instruction::Divide(..));
        let guarded = lookup.filter(|_| single_word(instruction));
        let mut window = None;
        if let Some(f) = guarded {
            match self {
                Effect::StackControl => b.stack_hit(f, plan, i),
                Effect::Store(w, a, src) => {
                    window = b.1.windows.store(a, w, instruction);
                    if window.is_none() {
                        b.address(a, o, plan.entry);
                        b.set(LOADED);
                    }
                    b.store_hit(f, window, w, src, instruction);
                }
                Effect::Register(..) | Effect::Control | Effect::Repeat | Effect::Vector(_) => unreachable!(),
            }
        }
        if lookup.is_some() && self.checked() { b.forget_words(); }
        if matches!(self, Effect::Repeat) {
            return frame::string(b, prefix, i, suffix, import, depth);
        }
        b.local(0);
        b.i32(i as i32);
        match self {
            Effect::Repeat => unreachable!(),
            Effect::Register(w, _, a, src) => {
                b.value(a, if divide && w == Width::Byte { Width::Word } else { w });
                b.value(src, w);
            }
            Effect::Vector(a) => {
                b.address(a, o, plan.entry);
                b.i64(0);
            }
            Effect::Control => {
                use crate::arch::x86::decode::System;
                if matches!(instruction, Instruction::System(System::Sysret | System::InterruptReturn)) {
                    // The returning context may unmask interrupts. Give
                    // the owner the exact credit after this instruction.
                    b.local(0);
                    b.credit();
                    b.i32((prefix.offset + prefix.done.len() + 1) as i32);
                    b.op(0x6b);
                    b.memarg(0x36, 2, crate::exec::blocks::frame_offset::DST);
                }
                match instruction {
                    Instruction::System(System::VerifySegment(_, selector)) => b.value(selector, Width::Word),
                    Instruction::Syscall => b.location(o.pc.wrapping_add(u64::from(o.rule.length)), plan.entry),
                    Instruction::System(System::CpuId) => b.local(REGS),
                    Instruction::System(System::Msr(_) | System::Sysret) => b.local(REGS + 1),
                    Instruction::System(System::Invalidate(a)) => b.address(a, o, plan.entry),
                    Instruction::System(System::Control(_, _, r)) => b.local(REGS + u32::from(r)),
                    Instruction::System(System::Tsc | System::Interrupt(true)) => {
                        // What remains after this instruction, including
                        // its exact position inside the prepaid block.
                        b.credit();
                        b.i32((prefix.offset + prefix.done.len() + 1) as i32);
                        b.op(0x6b);
                        b.op(0xad);
                    }
                    _ => b.local(REGS + 4),
                }
                if matches!(instruction, Instruction::System(System::Breakpoint)) {
                    b.location(o.pc.wrapping_add(u64::from(o.rule.length)), plan.entry);
                } else if matches!(instruction, Instruction::System(System::Sysret)) {
                    b.local(REGS + 11);
                } else if matches!(instruction, Instruction::System(System::Msr(true))) {
                    b.local(REGS + 2);
                    b.i64(32);
                    b.op(0x86);
                    b.local(REGS);
                    b.mask(Width::Dword);
                    b.op(0x84);
                } else {
                    b.i64(0);
                }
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
                if guarded.is_some() && window.is_none() { b.local(LOADED); }
                else { b.address(a, o, plan.entry); }
                b.store_input(instruction, src, w);
            }
        }
        // DIV leaves flags untouched and uses the third input for DX.
        b.local(if divide { REGS + 2 } else { FLAGS });
        b.op(0x10);
        b.u(import);
        let stack = matches!(self, Effect::StackControl) && guarded.is_some();
        if guarded.is_some() && !stack { b.op(0x0b); }
        if self.checked() || divide {
            if self.checked() {
                b.op(0x22); // preserve disposition until retirement
                b.u(INDEX.into());
            }
            prefix.require(b, o.pc, depth + u32::from(stack));
        } else {
            b.op(0x1a);
        }
        if matches!(self, Effect::Vector(_)) { return; }
        if let Effect::Register(w, r, ..) = self {
            let wide = divide || matches!(instruction, Instruction::WideMultiply(..));
            b.write_scratch(r, if wide && w == Width::Byte { Width::Word } else { w });
            if wide && w != Width::Byte {
                b.local(0);
                b.op(0x29);
                b.u(3);
                b.u(crate::exec::blocks::frame_offset::NEXT.into());
                b.write(Register { index: 2, high: false }, w);
            }
        } else {
            if matches!(instruction, Instruction::Syscall) {
                b.write_scratch(Register { index: 1, high: false }, Width::Qword);
                b.local(FLAGS);
                b.i64(!0x10000);
                b.op(0x83);
                b.set(REGS + 11);
            }
            if let Instruction::System(control) = instruction {
                use crate::arch::x86::decode::System;
                match control {
                    System::ReadSegment(_, w, Operand::Register(r)) => b.write_scratch(r, w),
                    System::Control(false, _, index) =>
                        b.write_scratch(Register { index, high: false }, Width::Qword),
                    System::CpuId => for i in 0..4 {
                        b.load(i * 8);
                        b.set(REGS + i);
                    },
                    System::Msr(false) | System::Tsc => {
                        b.write_scratch(Register { index: 0, high: false }, Width::Dword);
                        b.local(SCRATCH);
                        b.memarg(0x35, 2, 4);
                        b.set(REGS + 2);
                    }
                    System::PopFlags(_) | System::Breakpoint | System::InterruptReturn => b.write_scratch(Register { index: 4, high: false }, Width::Qword),
                    _ => {}
                }
            }
            if matches!(self, Effect::StackControl) {
                b.write_scratch(Register { index: 4, high: false }, Width::Qword);
                b.local(0);
                b.memarg(0x29, 3, crate::exec::blocks::frame_offset::NEXT);
                b.set(PC);
                if stack { b.op(0x0b); }
                return;
            }
            if matches!(instruction, Instruction::Push(..) | Instruction::PushFlags(_)) {
                b.local(REGS + 4);
                b.i64(8);
                b.op(0x7d);
                b.set(REGS + 4);
            }
        }
        if !divide && !matches!(instruction, Instruction::Mov(..) | Instruction::VectorScalar(..) | Instruction::VectorLow(..) | Instruction::Set(..) | Instruction::Push(..) | Instruction::PushFlags(_)) {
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
    supported(i) || owner_effect(i).is_some() || xmm_loop::binary(i).is_some()
        || i.vector_copy().is_some()
        // The CPU leaves a 16-bit count above 16 undefined. Only
        // the immediate form can rule this out when building a plan.
        || matches!(i, DoubleShift(_, Width::Dword | Width::Qword, Reg(_), _, Reg(_) | Imm(_)))
        || matches!(i, DoubleShift(_, Width::Word, Reg(_), _, Imm(n)) if n & 31 <= 16)
        || matches!(i, VectorMask(_, 0..=15) | ByteSwap(Width::Dword | Width::Qword, _)
            | VectorScalar(_, Width::Dword | Width::Qword, 0..=15, Reg(_))
            | VectorLow(true, 0..=15, Mem(_)) | VectorLow(_, 0..=15, Reg(Register { index: 0..=15, high: false }))
            | VectorScalar(true, Width::Dword | Width::Qword, 0..=15, Mem(_))
            | VectorShuffle(0, 0..=15, 0..=15, _)
            | VectorBinary(crate::arch::x86::decode::VectorOp::UnpackLow(1|2|4|8) | crate::arch::x86::decode::VectorOp::UnpackHigh(1|2|4|8),
                0..=15, Reg(Register { index: 0..=15, high: false }))
            | ExtendHigh(Width::Word | Width::Dword | Width::Qword))
        || matches!(i, Multiply(_, _, a, b) if !matches!((a, b), (Mem(_), Mem(_))))
        || matches!(i,
        Extend(..) | Conditional(..) | Set(_, Reg(_)) | Pop(Width::Qword, Reg(_)) | Leave(Width::Qword)
        | Exchange(_, Reg(_), Reg(_))
        | Shift(_, _, Reg(_), Reg(_) | Imm(_)) | BitTest(BitOp::Test, _, Mem(_), Reg(_) | Imm(_))
        | BitTest(_, _, Reg(_), Reg(_) | Imm(_))
        | BitScan(..) | PopCount(..)
        | Alu(crate::arch::x86::decode::Alu::Not, _, Reg(_), _)
        | Alu(crate::arch::x86::decode::Alu::Compare | crate::arch::x86::decode::Alu::Test, _, Mem(_), Reg(_) | Imm(_))
    )
}

/// No load, store or stack effect. LEA itself does not dereference memory.
pub(crate) fn register_only(i: Instruction) -> bool {
    supported(i)
        && !matches!(i, Instruction::Push(..) | Instruction::Pop(..))
        && memory_operand(i).is_none()
}
/// Keep instructions added to live observed plans out of portable recipes.
pub(crate) fn observed_only(i: Instruction) -> bool {
    use Instruction::*;
    matches!(i, Exchange(_, Operand::Register(_), _) | Shift(_, _, Operand::Memory(_), _)
        | DoubleShift(_, _, _, _, Operand::Register(_))
        | String { .. } | Syscall | System(_) | Leave(_) | VectorScalar(..) | VectorLow(..) | VectorShuffle(..) | ExtendHigh(..) | ByteSwap(..) | VectorLoad(..) | VectorStore(..)
        | VectorHalf(..) | VectorBinary(..) | VectorMask(..))
}

/// Portable records keep their previous terminal-return contract.
pub(crate) fn supported_at(i: Instruction, terminal: bool) -> bool {
    match i {
        Instruction::Return(_) => terminal,
        Instruction::Call(_) | Instruction::Indirect(..) => false,
        _ => !observed_only(i) && region_instruction(i),
    }
}
fn memory_operand(i: Instruction) -> Option<(crate::arch::x86::decode::Address, Width)> {
    match i {
        Instruction::System(crate::arch::x86::decode::System::VerifySegment(_, Operand::Memory(a))) => Some((a, Width::Word)),
        Instruction::Pop(w @ Width::Qword, Operand::Register(_)) => Some((stack_address(0), w)),
        Instruction::VectorLow(true, _, Operand::Memory(a)) => Some((a, Width::Qword)),
        Instruction::Leave(w @ Width::Qword) => Some((Address { base: Some(5), ..stack_address(0) }, w)),
        Instruction::BitTest(BitOp::Test, w, Operand::Memory(a), _)
        | Instruction::VectorScalar(true, w, _, Operand::Memory(a))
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
    fn address(&mut self, a: Address, o: &crate::jit::region::Operation, entry: u64) {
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
        if a.segment != crate::arch::x86::decode::Segment::Flat {
            self.load(if a.segment == crate::arch::x86::decode::Segment::Fs { 144 } else { 152 });
            self.op(0x7c);
        }
    }
    // Only an actual outgoing edge may use the next binding. Faults,
    // prefix cuts and committed changes to the owner leave this unset.
    fn transfer(&mut self) {
        if let Some((flag, _)) = self.1.tail {
            self.i32(frame::TAIL);
            self.set(flag);
        }
    }
    fn exit(&mut self, pc: u64, entry: u64, depth: u32) {
        self.location(pc, entry);
        self.set(PC);
        self.op(0x0c);
        self.u(u64::from(depth) + 1);
    }
}

/// One division reserves a run of arbitrary forward paths. Every return
/// closes one path, including a return to an inner loop. The first backward
/// span in layout supplies a reference stride, never a bound on the path.
/// At position p the remaining credit is LEFT + turns * stride - p (mod 2^32).
#[derive(Clone, Copy)]
struct Batch {
    turns: u32,
    bound: usize,
    stride: usize,
}

impl Batch {
    fn reserve(self, b: &mut Bytes, short: bool) {
        // A renewal can have less than the global bound, but the exact
        // bound from the destination has already been checked.
        b.local(LEFT);
        b.local(LEFT);
        b.i32(self.bound as i32);
        b.op(0x6e); // div_u
        b.op(0x22);
        b.u(self.turns.into());
        if short {
            b.op(0x45);
            b.0.extend([0x04, 0x40]);
            b.i32(1);
            b.set(self.turns);
            b.op(0x0b);
            b.local(self.turns);
        }
        self.prepay(b);
    }

    // A transfer can run across many prepaid paths. Keep the current
    // path plus as many of the original future paths as still fit.
    // INDEX is free once the actual debit has been subtracted.
    fn retain(self, b: &mut Bytes, bias: usize) {
        b.local(LEFT);
        b.local(self.turns);
        b.local(LEFT);
        b.i32(bias as i32);
        b.op(0x6b);
        b.i32(self.bound as i32);
        b.op(0x6e);
        b.i32(1);
        b.0.extend([0x6a, 0x22]); // 1 + floor(remaining / bound)
        b.u(INDEX.into());
        b.local(self.turns);
        b.local(INDEX);
        b.0.extend([0x49, 0x1b, 0x22]); // min_u, tee turns
        b.u(self.turns.into());
        self.prepay(b);
    }

    // Operand stack contains the biased credit and path count.
    fn prepay(self, b: &mut Bytes) {
        b.i32(self.stride as i32);
        b.0.extend([0x6c, 0x6b]); // prepay the reference spans
        b.set(LEFT);
    }
}

impl Bytes {
    fn credit(&mut self) {
        self.local(LEFT);
        if let Some(batch) = self.1.batch {
            self.local(batch.turns);
            self.i32(batch.stride as i32);
            self.0.extend([0x6c, 0x6a]);
        }
    }
}

/// Consecutive instructions are paid by position. Only skips and returns
/// adjust LEFT. An exit removes its position, then settles unused spans
/// once at the common materialization point.
#[derive(Clone, Copy)]
struct Prefix<'a> {
    plan: &'a Plan,
    done: &'a [usize],
    offset: usize,
}

impl Prefix<'_> {
    fn mark(self, b: &mut Bytes) {
        if let Some(&last) = self.done.last() {
            b.location(self.plan.operations[last].pc, self.plan.entry);
            b.set(LAST);
        }
    }

    // Before the first instruction only a fault can expose LAST.
    fn observes_last(self, j: usize) -> bool {
        let first = self.plan.operations[j].rule.instruction;
        memory_operand(first).is_some() || owner_effect(first).is_some()
            || matches!(first, Instruction::Push(..) | Instruction::Pop(..))
    }

    fn skip(b: &mut Bytes, count: i32) {
        if count != 0 {
            b.local(LEFT);
            b.i32(count);
            b.op(0x6a);
            b.set(LEFT);
        }
    }

    fn commit(self, b: &mut Bytes) {
        self.mark(b);
        let count = self.offset + self.done.len();
        if count != 0 {
            b.local(LEFT);
            b.i32(count as i32);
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
            b.u(crate::exec::blocks::frame_offset::SHORT.into());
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
/// is private to this function. Schedule the graph in reverse postorder. Each edge
/// is visited a constant number of times, including at joins and cycles.
struct Labels {
    order: Vec<usize>,
    starts: Vec<usize>,
    rank: Vec<u32>,
    selectors: Vec<u32>,
    table_len: u32,
    repeats: Vec<bool>,
    // A transparent, single-operation predecessor can share the loop
    // label of its only successor. Alternate entries remain callable.
    rotated: Vec<bool>,
    // Zero for exports that have no binding to finish a short grant.
    reserve: usize,
    longest: Vec<usize>,
    stride: usize,
}

impl crate::jit::region::Operation {
    fn has_two_targets(&self) -> bool {
        matches!(self.rule.instruction, Instruction::Branch(..))
            || matches!(self.rule.instruction, Instruction::Call(_) | Instruction::Return(_) | Instruction::Indirect(..))
                && matches!(self.fallthrough, Target::Inside(_))
    }
}

impl Labels {
    fn new(plan: &Plan, cursor: bool, heads: Option<&mut Vec<Head>>, projected: bool) -> Self {
        let n = plan.operations.len();
        let successors = |i: usize| {
            let op = &plan.operations[i];
            let branch = op.has_two_targets();
            [op.taken, op.fallthrough].into_iter().take(if branch { 2 } else { 1 })
                .filter_map(|t| if let Target::Inside(j) = t { Some(j as usize) } else { None })
        };
        // Discovery order interleaves sibling paths. Reverse postorder
        // makes every acyclic join a forward br, including the return
        // from an inlined call to its continuation. No recursive walk.
        let mut head = vec![cursor; n];
        let mut order = Vec::with_capacity(n);
        let mut rank = vec![u32::MAX; n];
        let mut stack = Vec::new();
        for root in 0..n {
            if rank[root] != u32::MAX { continue; }
            head[root] = true;
            let first = order.len();
            stack.push((root, false));
            while let Some((i, done)) = stack.pop() {
                if done {
                    order.push(i);
                } else if rank[i] == u32::MAX {
                    rank[i] = 0;
                    stack.push((i, true));
                    stack.extend(successors(i).map(|j| (j, false)));
                }
            }
            order[first..].reverse();
        }
        for (pos, &i) in order.iter().enumerate() { rank[i] = pos as u32; }
        // A linear run has no alternate entry. A grant may cover many
        // such runs. Cursor ordinals are externally reachable entries too.
        for i in 0..n {
            // Every dynamic decision ends a linear run, even when
            // a successor happens to be next in layout order.
            let branch = matches!(plan.operations[i].rule.instruction,
                Instruction::Branch(..) | Instruction::Return(_) | Instruction::Indirect(..)
                | Instruction::Call(_) | Instruction::Syscall | Instruction::System(crate::arch::x86::decode::System::Breakpoint));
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
        // The selector identifies a real block head in operation order.
        // The table recovers its layout rank. A packed entry also holds
        // its instruction offset, which may differ from both indices.
        // A one-block cycle has exactly the same funding rule as a
        // branching one. A projection already owns its complete lap price.
        let fused = heads.is_some() && !projected && (starts.len() > 2 || plan.returns_to_entry());
        if let Some(heads) = heads {
            for (i, &start) in head.iter().enumerate() {
                if start {
                    selectors[i] = 0;
                    heads.push(Head { ordinal: i as u16, offset: starts[rank[i] as usize] as u16 });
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
        let rotated: Vec<_> = starts.windows(2).map(|r| {
            if !fused || r[0] == 0 { return false; }
            let head = &plan.operations[order[r[0] - 1]];
            let ins = head.rule.instruction;
            matches!(head.taken, Target::Inside(k) if k as usize == order[r[0]]) && matches!(ins,
                Instruction::Nop | Instruction::Jump(_)
                | Instruction::Mov(Width::Dword | Width::Qword, Operand::Register(_),
                    Operand::Register(_) | Operand::Immediate(_))
                | Instruction::Extend(Width::Dword | Width::Qword, _, _, _, Operand::Register(_))
                | Instruction::Lea(Width::Dword | Width::Qword, ..))
        }).collect();
        let repeats = starts.windows(2).enumerate().map(|(pos, range)| {
            let last = order[range[1] - 1];
            table_len != 0 && successors(last).any(|j| rank[j] == pos as u32
                || (rotated[pos] && j == order[range[0] - 1]))
        }).collect();
        // Compute forward bounds and the first closing span together.
        // Descending order leaves the earliest closing block in stride.
        let mut stride = 0;
        let mut reserve = 0;
        let mut longest = Vec::new();
        if fused {
            longest.resize(starts.len() - 1, 0);
            for (i, r) in starts.windows(2).enumerate().rev() {
                let tail = order[r[1] - 1];
                let mut rest = 0;
                for j in successors(tail) {
                    let next = rank[j] as usize;
                    if next > i { rest = rest.max(longest[next]); }
                    else { stride = r[1] - starts[next]; }
                }
                longest[i] = r[1] - r[0] + rest;
                reserve = reserve.max(longest[i]);
            }
        }
        Self { order, starts, rank, selectors, table_len, repeats, rotated, reserve, longest, stride }
    }

    fn enter(&self, b: &mut Bytes) {
        b.op(0x02);
        b.byte(0x40); // materialization exit
        // Only an external entry has a packed selector. A return
        // inside the batch already knows both its offset and bound.
        if self.reserve != 0 {
            // Packed entry (layout offset, selector). No memory lookup
            // on entry or on a backedge. Only the short exit needs a PC.
            b.local(LEFT);
            b.i32(self.reserve as i32);
            b.0.extend([0x49, 0x04, 0x40]); // i32.lt_u, if
            b.local(0);
            b.local(INDEX);
            b.i32(1);
            b.op(0x6a);
            b.memarg(0x3b, 1, crate::exec::blocks::frame_offset::SHORT);
            b.0.extend([0x0c, 1, 0x0b]); // materialization exit
            if let Some(batch) = b.1.batch { batch.reserve(b, false); }
            b.local(LEFT);
            b.local(INDEX);
            b.i32(16);
            b.0.extend([0x76, 0x6a]); // i32.shr_u, i32.add
            b.set(LEFT);
            b.local(INDEX);
            b.i32(0xffff);
            b.op(0x71);
            b.set(INDEX);
        }
        b.0.extend([0x03, 0x40]); // funded variable-length traversals
        b.op(0x02);
        b.byte(0x40); // reject an invalid selector
        for _ in 1..self.starts.len() {
            b.op(0x02);
            b.byte(0x40);
        }
        if self.table_len != 0 {
            // The first operation has no earlier predecessor. Its
            // selector and layout rank are both zero, even for cursors.
            if self.table_len > 1 {
                b.local(INDEX);
                b.0.extend([0x45, 0x0d, 0]); // common entry
            }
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
        (self.starts.len() - 1 - i) as u32 + u32::from(self.repeats[i])
    }

    fn edge(&self, b: &mut Bytes, i: usize, target: Target, prefix: Prefix<'_>, nested: u32) {
        let depth = self.depth(i) + nested;
        let entry = prefix.plan.entry;
        if self.reserve != 0 {
            if let Target::Inside(j) = target {
                if self.rank[j as usize] > i as u32 {
                    let to = self.starts[self.rank[j as usize] as usize];
                    Prefix::skip(b, (to - self.starts[i + 1]) as i32);
                    if prefix.observes_last(j as usize) { prefix.mark(b); }
                }
            } else {
                prefix.commit(b);
            }
        }
        match target {
            Target::Outside(e) => { b.transfer(); b.exit(e.pc, entry, depth); }
            Target::Inside(j) if self.rank[j as usize] > i as u32 => {
                // A taken branch must also leave the condition's if.
                let skip = self.rank[j as usize] - i as u32 - 1;
                if skip + nested != 0 {
                    b.op(0x0c);
                    b.u(u64::from(skip + nested + u32::from(self.repeats[i])));
                }
            }
            Target::Inside(j) => {
                self.restart(b, j, prefix, depth, nested);
            }
        }
    }

    fn restart(&self, b: &mut Bytes, j: u32, prefix: Prefix<'_>, depth: u32, nested: u32) {
        let j = j as usize;
        let rank = self.rank[j] as usize;
        if self.reserve != 0 {
            let offset = self.starts[rank] as i32;
            let start = Prefix { done: &[], offset: 0, ..prefix };
            let renew = |b: &mut Bytes, depth| {
                start.fund(b, prefix.plan.operations[j].pc, self.selectors[j] as usize, self.longest[rank], depth);
                if let Some(batch) = b.1.batch { batch.reserve(b, true); }
                Prefix::skip(b, offset);
            };
            if let Some(batch) = b.1.batch {
                let end = (prefix.offset + prefix.done.len()) as i32;
                Prefix::skip(b, batch.stride as i32 + offset - end);
                let observe = prefix.observes_last(j);
                if observe { prefix.mark(b); }
                b.local(batch.turns);
                b.i32(1);
                b.0.extend([0x6b, 0x22]); // last prepaid traversal?
                b.u(batch.turns.into());
                b.0.extend([0x45, 0x04, 0x40]);
                if !observe { prefix.mark(b); }
                Prefix::skip(b, -offset);
                renew(b, depth + 1);
                b.op(0x0b);
            } else {
                prefix.commit(b);
                renew(b, depth);
            }
        }
        // A self-edge returns directly to its body. Other heads share
        // one selector without reloading the frame or unpacking a cursor.
        let this = self.rank[*prefix.done.last().unwrap()] as usize;
        // The same reservation covers the transparent prefix. Execute it
        // only after funding, so a cut before it retains the original PC.
        let first = self.starts[this];
        let rotated = self.rotated[this] && self.order[first - 1] == j;
        if rotated {
            let op = &prefix.plan.operations[j];
            emit_value(b, op, prefix.plan.entry, 0);
            if prefix.observes_last(self.order[first]) {
                b.location(op.pc, prefix.plan.entry);
                b.set(LAST);
            }
        }
        if self.repeats[this] && (rank == this || rotated) {
            b.op(0x0c);
            b.u(nested.into());
        } else {
            if self.table_len != 0 {
                b.i32(self.selectors[j] as i32);
                b.set(INDEX);
            }
            b.op(0x0c);
            b.u(depth.into());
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
    tail: bool,
}

impl Imports {
    fn count(&self) -> u64 {
        u64::from(self.read) + u64::from(self.stack) + u64::from(self.effect)
    }
}

fn guarded_operand(
    b: &mut Bytes,
    a: crate::arch::x86::decode::Address,
    w: Width,
    o: &crate::jit::region::Operation,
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
    let window = b.1.windows.read.and_then(|win| win.offset(a, w));
    if let Some(f) = lookup {
        if let Some((win, disp)) = window {
            win.begin(b, disp, w, f);
        } else {
            b.address(a, o, entry);
            b.set(LOADED);
            b.read_window(f, a, w);
        }
        b.read_miss();
    }
    b.local(MEMORY);
    if lookup.is_some() && window.is_none() { b.local(LOADED); } else { b.address(a, o, entry); }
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
/// Undo one operation of a paid path. A possible fault or transfer
/// exposes the complete input state before that instruction.
fn flags_before(ins: Instruction, live: u64) -> u64 {
    use crate::arch::x86::effect::{arithmetic_flags_written, PRODUCT_FLAGS};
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
        | Instruction::Lea(..) | Instruction::Shift(..) | Instruction::DoubleShift(..) => live,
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
    publish: [Publish; 2],
    offset: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Publish {
    Always,
    Short(usize),
    Never,
}

impl BranchFlags {
    fn supports(op: Alu, cc: u8) -> bool {
        matches!(cc, 4 | 5) || matches!(cc, 2 | 3 | 6 | 7 | 12..=15)
            && matches!(op, Alu::Compare | Alu::Sub)
    }

    fn select(plan: &Plan, block: &[usize], labels: &Labels, inputs: &[u64], delayed: bool) -> Option<Self> {
        let [.., producer, branch] = *block else { return None };
        let tail = &plan.operations[branch];
        let Instruction::Branch(cc, _) = tail.rule.instruction else { return None };
        let ins = plan.operations[producer].rule.instruction;
        let Instruction::Alu(op, width, ..) = ins else { return None };
        let written = crate::arch::x86::effect::arithmetic_flags_written(op);
        if written == 0 || owner_effect(ins).is_some() { return None; }
        if !Self::supports(op, cc) { return None; }
        let pos = labels.rank[branch] as usize;
        let offset = if labels.reserve == 0 { 0 } else { labels.starts[pos + 1] };
        let publish = [tail.taken, tail.fallthrough].map(|edge| {
            let Target::Inside(i) = edge else { return Publish::Always };
            let j = labels.rank[i as usize] as usize;
            if inputs[j] & written != 0 { return Publish::Always; }
            if labels.reserve == 0 {
                Publish::Short(labels.starts[j + 1] - labels.starts[j])
            } else if j > pos {
                Publish::Never
            } else {
                Publish::Short(labels.longest[j])
            }
        });
        (delayed || publish != [Publish::Always; 2]).then_some(Self { op, width, written, publish, offset })
    }

    fn emit(self, b: &mut Bytes, cc: u8, delayed: bool) {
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
        if delayed || self.publish == [Publish::Never; 2] { return; }
        b.set(INDEX);
        match self.publish {
            [Publish::Always, Publish::Never] => b.local(INDEX),
            [Publish::Never, Publish::Always] => { b.local(INDEX); b.op(0x45); }
            [taken, other] => {
                // The current branch consumed at least one instruction.
                // Once unbiased, remaining credit is strictly below u32::MAX.
                let limit = |p| match p {
                    Publish::Short(n) => n as i32,
                    Publish::Always => -1,
                    Publish::Never => 0,
                };
                b.credit();
                if self.offset != 0 {
                    b.i32(self.offset as i32);
                    b.op(0x6b);
                }
                b.i32(limit(taken));
                if taken != other {
                    b.i32(limit(other));
                    b.local(INDEX);
                    b.op(0x1b);
                }
                b.op(0x49); // i32.lt_u
            }
        }
        b.op(0x04);
        b.byte(0x40);
        publish_arithmetic(b, self.op, self.width, self.written);
        b.op(0x0b);
        b.local(INDEX);
    }
}

fn emit_pure(b: &mut Bytes, o: &crate::jit::region::Operation, entry: u64) {
    emit_value(b, o, entry, ARITHMETIC)
}

fn emit_value(b: &mut Bytes, o: &crate::jit::region::Operation, entry: u64, live: u64) {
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
            if matches!(source, Operand::Memory(_)) { b.mask(w); }
            b.write_lane(r, w);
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
            if matches!(v, Operand::Memory(_)) { b.mask(w); }
            b.write_lane(r, w);
        }
        Instruction::Multiply(w, r, lhs, rhs) => bits::multiply(b, w, r, lhs, rhs, live),
        Instruction::Exchange(w, Operand::Register(dst), Operand::Register(src)) => {
            // Read both operands before the first write, including AH/AL aliases.
            b.value(Operand::Register(src), w);
            b.value(Operand::Register(dst), w);
            b.write_lane(src, w);
            b.write_lane(dst, w);
        }
        Instruction::Shift(op, w, dst, count) => bits::shift(b, op, w, dst, count, None, live),
        Instruction::DoubleShift(right, w, dst, src, count) => {
            let op = if right { crate::arch::x86::decode::Shift::Right } else { crate::arch::x86::decode::Shift::Left };
            bits::shift(b, op, w, dst, count, Some(src), live);
        }
        Instruction::BitTest(op, w, dst, src) => bits::test(b, op, w, dst, src),
        Instruction::BitScan(back, w, r, src) => bits::scan(b, Some(back), w, r, src),
        Instruction::PopCount(w, r, src) => bits::scan(b, None, w, r, src),
        Instruction::Set(cc, Operand::Register(r)) => {
            condition(b, cc);
            b.op(0xad);
            b.write(r, Width::Byte);
        }
        Instruction::Lea(w, r, mut a) => {
            a.segment = crate::arch::x86::decode::Segment::Flat;
            b.address(a, o, entry);
            b.write(r, w);
        }
        Instruction::Alu(op, w, dst, src) => {
            let flags = live & crate::arch::x86::effect::arithmetic_flags_written(op);
            if flags != 0 {
                arithmetic(b, op, w, dst, src, flags);
            } else if let Operand::Register(dst) = dst && crate::arch::x86::effect::writes_destination(op) {
                alu_result(b, op, w, Operand::Register(dst), src, false);
                b.write_lane(dst, w);
            }
        }
        _ => unreachable!(),
    }
}
/// Exactly one span operation is authorized by a bound plan. Its shape
/// selects the meaning of the existing stack import, never a guest operand.
#[derive(Clone, Copy)]
pub(crate) enum SpanKernel {
    ByteCopy(byte_copy::ByteCopy),
    WordFold(word_fold::WordFold),
    WordCopy(word_copy::WordCopy),
    FloatTape(fp_tape::Shape),
}

// Decode the forms common to word loops, not their alias or exit proofs.
fn word_base(a: Address, displacement: i32) -> Option<u8> {
    (a.index.is_none() && a.displacement == displacement && !a.rip && !a.narrow && a.segment == crate::arch::x86::decode::Segment::Flat)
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
                Some(Effect::StackControl | Effect::Control | Effect::Repeat) => 4,
                Some(Effect::Store(..) | Effect::Vector(_)) => 3,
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
        self.starts_vector_tape() && (xmm_loop::closed(&self.operations)
            || fp_tape::Shape::recognize(&self.operations).is_some())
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
        &self, direct_loops: bool, allow_cursor: bool, paged: bool, heads: Option<&mut Vec<Head>>,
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
        &self, direct_loops: bool, allow_cursor: bool, paged: bool, heads: Option<&mut Vec<Head>>,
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
        let mut repeats = false;
        for o in &self.operations {
            let ins = o.rule.instruction;
            let read = memory_operand(ins);
            if matches!(ins, Instruction::Syscall | Instruction::System(crate::arch::x86::decode::System::Breakpoint)) && (!paged || heads.is_none()) { return None; }
            repeats |= matches!(ins, Instruction::String { .. });
            imports.read |= read.is_some();
            imports.effect |= owner_effect(ins).is_some();
            imports.stack |= matches!(ins, Instruction::Push(Width::Qword, Operand::Memory(_))
                | Instruction::Pop(Width::Qword, Operand::Memory(_)));
            words |= paged && (read.is_some() || word_store(ins).is_some()
                || matches!(ins, Instruction::Return(_)) || pushes_return_address(ins));
        }
        // A standalone module has no owner to settle element charges.
        if repeats && heads.is_none() { return None; }
        imports.tail = paged && heads.is_some();
        let (block, latch) = if local {
            (None, None)
        } else {
            register_block::RegisterLoop::select(self)
        };
        // Select one paid edge per latch before scheduling blocks. A
        // standalone module has no owner to validate or apply a summary.
        let mut offers = Vec::new();
        if heads.is_some() && !local && block.is_none() && latch.is_none()
            && n <= crate::jit::region::OBSERVED_LIMIT {
            for (i, op) in self.operations.iter().enumerate() {
                if matches!(op.rule.instruction, Instruction::Branch(..))
                    && let Some(lap) = crate::exec::stream::Lap::at(self, i)
                    && let Some(offer) = lap.offer(paged)
                {
                    offers.push((i, offer));
                }
            }
        }
        let spans = offers.iter().any(|(_, offer)| offer.span.is_some());
        let registers = offers.iter().any(|(_, offer)| offer.register_only);
        imports.effect |= !offers.is_empty();
        let guard = if words {
            // run follows the imports, then the module-local word lookup.
            ReadGuard::Paged(imports.count() + u64::from(imports.tail) + 1)
        } else if direct_loops && !local && !imports.effect {
            scoped_read::one_site(self).map_or(ReadGuard::Ordinary, ReadGuard::Invariant)
        } else {
            ReadGuard::Ordinary
        };
        let auxiliary = !matches!(guard, ReadGuard::Ordinary);
        // Only a proved register lap can exceed a bounded graph walk.

        if n > crate::exec::Engine::SPAN_CAPACITY
            || (n > crate::jit::region::OBSERVED_LIMIT && block.is_none() && latch.is_none())
        {
            return None;
        }
        // Schedule by the proved control flow. Read authorization stays
        // with each guarded operand in the current owner.
        let dag = if offers.is_empty() && !local && block.is_none() && latch.is_none() {
            direct_dag::Dag::recognize(self)
        } else {
            None
        };
        // An authorized cursor can start at a validated operation index.
        let cursor = allow_cursor && self.has_backedge();

        let projection = if imports.tail && guard.lookup().is_some() && self.returns_to_entry() {
            words::Projection::new(self)
        } else { None };
        let cyclic = projection.as_ref().is_some_and(words::Projection::cyclic);
        let mut windows = if imports.tail && guard.lookup().is_some() && block.is_none()
            && dag.is_none() && latch.is_none() && projection.is_none() {
            words::Windows::plan(self, words::ANCHOR + 2)
        } else { words::Windows::default() };
        let cyclic_region = imports.tail && projection.is_none();
        if cyclic_region {
            windows.tag_base = words::ANCHOR + 3 + u32::from(windows.locals())
                + u32::from(registers) + 3 * u32::from(spans);
        } else {
            windows.dynamic = 0;
        }
        let mut b = Bytes::from(Vec::with_capacity(256));
        b.u(5 + u64::from(windows.dynamic != 0) + u64::from(spans) + u64::from(auxiliary) + u64::from(guard.lookup().is_some())
            + u64::from(imports.tail) + u64::from(registers));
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
                // Word pointer, grant slot, owner grants and optional cycle anchor.
                b.0.extend([3, 0x7f, u8::from(cyclic), 0x7e]);
            } else {
                b.0.extend([1, 0x7f]);
            }
        }
        if imports.tail {
            // Tail-transfer flag, status tag, live range pointers and turns.
            b.0.extend([2 + u8::from(cyclic) + windows.locals() + u8::from(cyclic_region), 0x7f]);
        }
        // Do not repeatedly ask a failed register proof inside one
        // activation. The next grant starts with fresh operands.
        let retry = if registers {
            b.0.extend([1, 0x7f]);
            let first = if words { words::ANCHOR } else { LAST + 1 };
            first + if imports.tail { 2 + u32::from(windows.locals()) + u32::from(cyclic_region) } else { 0 }
        } else { 0 };
        // Scratch for a page-bounded transfer only lives inside its block.
        let span_locals = words::ANCHOR + 2 + u32::from(windows.locals())
            + u32::from(cyclic_region) + u32::from(registers);
        if spans { b.0.extend([3, 0x7f]); }
        if windows.dynamic != 0 { b.0.extend([windows.dynamic.count_ones() as u8, 0x7e]); }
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
        // The binding owns the operation ordinals and can complete the
        // actual short path. A standalone export has to materialize
        // every possible cut itself, including before its first read.
        let bound = heads.is_some();
        // Entry labels must be independent of earlier reads and resume state.
        let heads = heads.filter(|_| !cursor && !local && block.is_none() && latch.is_none()
            && dag.is_none() && !matches!(guard, ReadGuard::Invariant(..)));
        let mut header = b;
        if guard.lookup().is_some() { words::enter(&mut header); }
        let mut b = Bytes::from(Vec::with_capacity(256));
        b.1.projected = projection.is_some();
        if imports.tail {
            b.1.cyclic = cyclic;
            b.1.windows = windows;
            let flag = if guard.lookup().is_some() {
                words::ANCHOR + 2 * u32::from(cyclic)
            } else { LAST + 1 };
            b.1.tail = Some((flag, imports.count()));
        }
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
            b.u(crate::exec::blocks::frame_offset::LAST_PC.into());
            b.set(START);
            b.local(SCRATCH);
            b.op(0x28);
            b.u(2);
            b.u(0);
        } else {
            b.i32(0);
        }
        b.set(INDEX);
        if repeats {
            // A partial REP can consume the entire tail without retiring
            // its first operation. Keep the last real edge of the chain.
            b.local(0);
            b.memarg(0x29, 3, crate::exec::blocks::frame_offset::PRIOR);
            b.set(LAST);
        }
        if let Some(block) = block {
            // A register lap can only finish on an edge or with an empty
            // grant. The common transfer checks the remaining budget.
            block.emit(&mut b, cursor);
            b.transfer();
        } else if let Some(dag) = dag {
            dag.emit(&mut b, self, guard, cursor);
        } else if let Some(latch) = latch {
            latch.emit(&mut b, cursor);
            b.transfer();
        } else {
            let bound_labels = heads.is_some();
            let labels = Labels::new(self, cursor, heads, b.1.projected);
            let mut demand = vec![ARITHMETIC; n];
            // A forward successor is paid, so only the bits it observes
            // can be live here. Every other edge may expose all flags.
            let mut inputs = vec![ARITHMETIC; labels.starts.len() - 1];
            if bound {
                for (pos, range) in labels.starts.windows(2).enumerate().rev() {
                    let block = &labels.order[range[0]..range[1]];
                    let tail = &self.operations[*block.last().unwrap()];
                    let outgoing = |target| match target {
                        Target::Inside(j) if labels.reserve != 0 && labels.rank[j as usize] > pos as u32 =>
                            inputs[labels.rank[j as usize] as usize],
                        _ => ARITHMETIC,
                    };
                    let mut live = outgoing(tail.taken);
                    if tail.has_two_targets() { live |= outgoing(tail.fallthrough); }
                    for &i in block.iter().rev() {
                        demand[i] = live;
                        live = flags_before(self.operations[i].rule.instruction, live);
                    }
                    inputs[pos] = live;
                }
            }
            let deferred = if bound_labels && projection.is_none() && guard.lookup().is_some()
                && let Some((flag, _)) = b.1.tail {
                Some(deferred::Status::analyze(self, &labels, &demand, flag + 1))
            } else { None };
            if labels.stride != 0 && let Some((flag, _)) = b.1.tail {
                debug_assert!(cyclic_region);
                let turns = flag + 2 + u32::from(windows.locals());
                b.1.batch = Some(Batch { turns, bound: labels.reserve, stride: labels.stride });
            }
            labels.enter(&mut b);
            for (pos, range) in labels.starts.windows(2).enumerate() {
                b.op(0x0b);
                if labels.repeats[pos] { b.0.extend([0x03, 0x40]); }
                let depth = labels.depth(pos);
                let block = &labels.order[range[0]..range[1]];
                let tail = *block.last().unwrap();
                let mut offer = offers.binary_search_by_key(&tail, |&(index, _)| index).ok()
                    .map(|i| &offers[i].1);
                // A failed range check leaves the original operations
                // intact. Success returns the last committed group.
                let copied = if let Some(batch) = b.1.batch
                    && let Some(o) = offer && let Some(span) = &o.span
                    && span.cost as usize == block.len()
                    && matches!(self.operations[tail].taken, Target::Inside(j) if j as usize == block[0])
                {
                    let last = b.copy_laps(batch, o, span, span_locals, self, block);
                    offer = None;
                    Some(last)
                } else { None };
                let delayed = matches!(block, [.., i, _] if deferred.as_ref().is_some_and(|d| d.delayed(*i)));
                let pending = BranchFlags::select(self, block, &labels, &inputs, delayed);
                let offset = if labels.reserve == 0 { 0 } else { range[0] };
                let prefix = |len| Prefix { plan: self, done: &block[..len], offset };
                let mut grouped = 0;
                let mut replay = false;
                for (k, &i) in block.iter().enumerate() {
                    if k < grouped { continue; }
                    let o = &self.operations[i];
                    if let Some(last) = copied {
                        let data = matches!(o.rule.instruction, Instruction::Mov(..) | Instruction::Extend(..));
                        if data && !replay {
                            b.local(last);
                            b.0.extend([0x45, 0x04, 0x40]);
                        } else if !data && replay { b.op(0x0b); }
                        replay = data;
                    }
                    let depth = depth + u32::from(replay);
                    if labels.reserve == 0 && (k == 0 || !bound) {
                        let end = if bound { block.len() } else { k + 1 };
                        prefix(k).fund(&mut b, o.pc, i, end, depth);
                    }
                    let check = |b: &mut Bytes, nested| prefix(k).require(b, o.pc, depth + nested);
                    let instruction = o.rule.instruction;
                    if bound && !replay && let Some(f) = guard.lookup()
                        && let Some(end) = b.read_fields(prefix(k), block, depth, f)
                    {
                        grouped = end;
                        continue;
                    }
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
                    let checked = effect.is_some_and(Effect::checked) || matches!(instruction,
                        Instruction::Push(_, Operand::Memory(_)) | Instruction::Pop(_, Operand::Memory(_)));
                    let call = bound_labels.then(|| labels.caller(o, self)).flatten();
                    if call.is_some() {
                        // A privilege transition changes the ticket during the effect.
                        b.local(0);
                        b.memarg(0x29, 3, crate::exec::blocks::frame_offset::TICKET);
                        b.set(CARRY);
                    }
                    if let Some(effect) = effect {
                        let import = u64::from(imports.read) + u64::from(imports.stack);
                        let bound = if labels.reserve == 0 { block.len() } else { labels.longest[pos] };
                        effect.emit(&mut b, prefix(k), i, bound - k - 1, import, depth, guard.lookup());
                    } else {
                        match instruction {
                            Instruction::Pop(Width::Qword, Operand::Register(_)) | Instruction::Leave(Width::Qword) => {
                                // Both instructions commit RSP only after a successful read.
                                let (base, r) = match instruction {
                                    Instruction::Pop(_, Operand::Register(r)) => (4, r),
                                    _ => (5, Register { index: 5, high: false }),
                                };
                                b.local(REGS + base);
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
                                if guard.lookup().is_some() { b.forget_words(); }
                                b.op(0x10);
                                b.u(u64::from(imports.read));
                                b.op(0x22);
                                b.u(INDEX.into());
                                check(&mut b, 0);
                                b.local(B);
                                b.set(REGS + 4);
                            }
                            Instruction::ByteSwap(w, r) => xmm_loop::byte_swap(&mut b, w, r),
                            Instruction::VectorLoad(..) | Instruction::VectorStore(..) => {
                                let (dst, src) = instruction.vector_copy()?;
                                xmm_loop::copy(&mut b, dst, src);
                            }
                            Instruction::VectorMask(r, v) => xmm_loop::mask(&mut b, r, v),
                            Instruction::VectorLow(..) | Instruction::VectorScalar(..) => xmm_loop::scalar(&mut b, instruction),
                            Instruction::VectorBinary(op @ (crate::arch::x86::decode::VectorOp::UnpackLow(_) | crate::arch::x86::decode::VectorOp::UnpackHigh(_)), dst, Operand::Register(src)) =>
                                xmm_loop::unpack(&mut b, op, dst, src.index),
                            Instruction::VectorBinary(..) => xmm_loop::binary(instruction)?.emit(&mut b),
                            Instruction::ExtendHigh(w) => {
                                b.local(REGS);
                                b.sign_extend(w);
                                b.i64(63);
                                b.op(0x87);
                                b.write(Register { index: 2, high: false }, w);
                            }
                            Instruction::VectorShuffle(..) | Instruction::SignedIntToDouble(..) => {
                                xmm_loop::decode(instruction)?.emit(&mut b);
                            }
                            Instruction::Alu(op, w, dst, src) if deferred.as_ref().is_some_and(|d| d.delayed(i))
                                || pending.is_some() && k + 2 == block.len() =>
                                arithmetic(&mut b, op, w, dst, src, 0),
                            _ => emit_value(&mut b, o, self.entry, demand[i]),
                        }
                    }
                    if let Some(d) = &deferred { d.record(&mut b, i); }
                    if checked {
                        b.local(INDEX);
                        b.i32(1);
                        b.op(0x47); // effect committed and ended the grant
                        b.op(0x04);
                        b.byte(0x40);
                        if labels.reserve == 0 { prefix(k + 1).commit(&mut b); }
                        if matches!(effect, Some(Effect::StackControl))
                            || matches!(instruction, Instruction::Syscall | Instruction::System(crate::arch::x86::decode::System::Breakpoint | crate::arch::x86::decode::System::InterruptReturn | crate::arch::x86::decode::System::Sysret))
                        {
                            if !matches!(effect, Some(Effect::StackControl)) {
                                b.local(0);
                                b.memarg(0x29, 3, crate::exec::blocks::frame_offset::NEXT);
                                b.set(PC);
                            }
                            if !matches!(instruction, Instruction::Call(_)) && o.has_two_targets()
                                && let Target::Inside(j) = o.fallthrough {
                                // Only an ordinary destination mismatch (2)
                                // can stay inside this already funded plan.
                                b.local(INDEX);
                                b.i32(2);
                                b.op(0x46);
                                b.local(PC);
                                b.location(self.operations[j as usize].pc, self.entry);
                                b.op(0x51);
                                b.op(0x71);
                                b.0.extend([0x04, 0x40]);
                                labels.edge(&mut b, pos, o.fallthrough, prefix(k + 1), 2);
                                b.op(0x0b);
                            }
                            if labels.reserve != 0 { prefix(k + 1).commit(&mut b); }
                            b.control_transfer(instruction, call, self.entry);
                            b.op(0x0c);
                            b.u(u64::from(depth) + 2);
                        } else {
                            if labels.reserve != 0 { prefix(k + 1).commit(&mut b); }
                            b.transfer();
                            let pc = o.pc.wrapping_add(o.rule.length as u64);
                            b.exit(pc, self.entry, depth + 1);
                        }
                        b.op(0x0b);
                    }
                }
                let end = prefix(block.len());
                if labels.reserve == 0 { end.commit(&mut b); }
                let o = &self.operations[*block.last().unwrap()];
                if let Instruction::Branch(cc, _) = o.rule.instruction {
                    if let Some(flags) = pending { flags.emit(&mut b, cc, delayed); }
                    else { predicate(&mut b, cc); }
                    b.op(0x04);
                    b.byte(0x40);
                    if let Some(projection) = &projection { projection.emit(&mut b); }
                    if projection.is_none() && let Some(offer) = offer {
                        let bias = if labels.reserve == 0 { 0 } else { range[1] };
                        // A guest backedge can run forward in a rotated trace.
                        // Only restart() funds the next path. A forward edge
                        // must keep its existing reservation through the call.
                        let suffix = match o.taken {
                            Target::Inside(j) if labels.rank[j as usize] > pos as u32 => labels.reserve,
                            _ => 0,
                        };
                        frame::repeat(&mut b, tail, bias, suffix, imports.count() - 1, offer, retry, depth, |b| {
                            predicate(b, cc);
                            b.0.extend([0x45, 0x04, 0x40]);
                            // A final branch can spend the original forward
                            // reservation. Re-enter with the actual credit.
                            if labels.reserve != 0 && let Target::Inside(j) = o.fallthrough {
                                labels.restart(b, j, end, depth + 4, 4);
                            } else {
                                labels.edge(b, pos, o.fallthrough, end, 4);
                            }
                            b.op(0x0b);
                        });
                    }
                    labels.edge(&mut b, pos, o.taken, end, 1);
                    b.op(0x0b);
                    labels.edge(&mut b, pos, o.fallthrough, end, 0);
                } else {
                    labels.edge(&mut b, pos, o.taken, end, 0);
                }
                if labels.repeats[pos] { b.op(0x0b); }
            }
            b.op(0x0b);
            b.op(0x00); // invalid dispatch is never a guest side exit
            b.op(0x0b);
            b.op(0x0b);
            if b.1.batch.is_some() {
                b.credit();
                b.set(LEFT);
            }
            if let Some(d) = deferred { d.finish(&mut b); }
        }
        frame::emit(&mut header, &mut b);
        Some(Self::module_bytes(header, b, imports, guard, cursor))
    }

    fn module_bytes(header: Bytes, b: Bytes, imports: Imports, guard: ReadGuard, cursor: bool) -> Vec<u8> {
        let helpers = imports.count();
        let Imports { read: reads_memory, stack: stack_memory, effect: effects, tail } = imports;
        let function = helpers + u64::from(tail);
        let lookup = guard.lookup().is_some();
        let mut module = Bytes::from(b"\0asm\x01\0\0\0".to_vec());
        if matches!(guard, ReadGuard::Invariant(_)) {
            let mut marker = Bytes::default();
            marker.name("sods.scoped-read.v1");
            module.section(0, marker);
        }
        let mut ty = Bytes::default();
        ty.u(1 + helpers + u64::from(lookup));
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
            ty.0.extend([0x60, 5, 0x7f, 0x7e, 0x7f, 0x7f, 0x7f, 1, 0x7f]);
        }
        module.section(1, ty);
        let mut imports = Bytes::default();
        imports.u(1 + function + u64::from(tail));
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
            imports.u(helpers);
        }
        if tail {
            imports.name("engine");
            imports.name("target");
            imports.byte(0);
            imports.u(0);
            imports.name("engine");
            imports.name("table");
            imports.0.extend([1, 0x70, 0, 0]);
        }
        module.section(2, imports);
        let mut functions = Bytes::default();
        functions.u(1 + u64::from(lookup));
        functions.u(0);
        if lookup { functions.u(1 + helpers); }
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
#[path = "../../test/unit/jit/register_loop.rs"]
mod register_loop;

#[cfg(test)]
#[path = "../../test/unit/jit/frame.rs"]
mod frame_encoding;
