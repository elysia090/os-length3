//! x86 semantics as Wasm instructions: arithmetic and flags, conditions,
//! addresses, effects, prepaid batches and the labels of a region's blocks.
use super::*;
use crate::{
    arch::x86::{AF, ARITHMETIC, CF, OF, PF, SF, ZF},
    ir::Update,
    jit::region::{Head, Plan, Target},
    arch::x86::decode::{Address, Alu, BitOp, Instruction, Operand, Register, Width},
};

/// Complete DEC/JNZ laps for an independent Dword or Qword counter.
/// For q = LEFT / cost, c - 1 <u q iff 1 <= c <= q. A zero counter
/// denotes 2^width laps, beyond every possible u32 grant.
pub(super) fn countdown_trips(b: &mut Bytes, counter: u32, width: Width, cost: i32) -> u32 {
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

pub(super) fn arithmetic(b: &mut Bytes, op: Alu, w: Width, dst: Operand, src: Operand, live: u64) {
    alu_result(b, op, w, dst, src, true);
    b.set(RESULT);
    publish_arithmetic(b, op, w, live);
    if let Operand::Register(r) = dst && crate::ir::writes_destination(op) {
        b.local(RESULT);
        b.write_lane(r, w);
    }
}
pub(super) fn alu_result(b: &mut Bytes, op: Alu, w: Width, dst: Operand, src: Operand, retain: bool) {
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
pub(super) fn publish_arithmetic(b: &mut Bytes, op: Alu, w: Width, live: u64) {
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

pub(super) fn condition(b: &mut Bytes, cc: u8) {
    predicate(b, cc);
    if cc & 1 == 0 && b.1.status.is_none() {
        b.op(0x45);
        b.op(0x45);
    }
}

pub(super) fn predicate(b: &mut Bytes, cc: u8) {
    if let Some(form) = b.1.status { return deferred::decide(b, form, cc); }
    match cc >> 1 {
        0..=5 => {
            b.local(FLAGS);
            b.op(0xa7);
            b.i32(crate::arch::x86::FlagTest::for_condition(cc).mask() as i32);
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
pub(super) fn stack_address(displacement: i32) -> Address {
    Address {
        base: Some(4), index: None, scale: 0, displacement, rip: false,
        segment: crate::arch::x86::decode::Segment::Flat, narrow: false,
    }
}

/// The instruction determines its two inputs and where to commit the
/// result. Selection and emission share this one description. Each memory
/// source still goes through the normal read guard.
#[derive(Clone, Copy)]
pub(super) enum Effect {
    Register(Width, Register, Operand, Operand),
    Store(Width, Address, Operand),
    StackControl,
    Repeat,
    Control,
    Vector(Address),
    /// Anything else the interpreter runs in sequence. The owner runs it
    /// too, on the state it touches, and the generated grant goes on.
    Step,
}

/// The state one step reads from the CPU and leaves there. Vectors and the
/// x87 stack always live in the CPU.
#[derive(Clone, Copy)]
pub(super) struct Traffic {
    pub(super) input: u16,
    pub(super) output: u16,
    /// Reads or writes arithmetic flags. DF is current in any case.
    pub(super) status: bool,
}

pub(super) fn traffic(i: Instruction) -> Traffic {
    use crate::arch::x86::{decode::StringOp, sse::{File, Sse}, x87::X87};
    use Instruction::*;
    let address = |a: Address| a.base.map_or(0, |r| 1u16 << r) | a.index.map_or(0, |r| 1 << r);
    let memory = |o: Operand| if let Operand::Memory(a) = o { address(a) } else { 0 };
    let (input, output, status) = match i {
        // A narrow load merges with the rest of RAX.
        String { op, repeat: 0, .. } => match op {
            StringOp::Move => (0xc0, 0xc0, false),
            StringOp::Store => (0x81, 0x80, false),
            StringOp::Load => (0x41, 0x41, false),
            StringOp::Compare => (0xc0, 0xc0, true),
            StringOp::Scan => (0x81, 0x80, true),
        },
        X87(X87::Memory(_, _, a)) | StoreMxcsr(a) | ShuffleMemory(_, _, a, _) => (address(a), 0, false),
        // FNSTSW writes AX, FCMOVcc and FCOMI use the flags.
        X87(X87::Register(7, 0xe0)) => (1, 1, false),
        X87(X87::Register(op, code)) => (0, 0, matches!((op, code), (2 | 3, ..0xe0) | (3 | 7, 0xe8..))),
        X87(X87::Wait) | ScalarFloat(0x10 | 0x11, ..) | VectorSelect(..) | VectorShuffle(..) | VectorShift(..)
            | VectorHalf(_, _, _, Operand::Register(_)) | VectorBinary(_, _, Operand::Register(_)) => (0, 0, false),
        InsertWord(_, Operand::Register(r), _) => (1 << (r.index & 15), 0, false),
        InsertWord(_, o, _) => (memory(o), 0, false),
        _ => match Sse::of(&i) {
            Some(op) => {
                let own = if op.target() == File::General { 1 << (op.register & 15) } else { 0 };
                let source = match op.source {
                    Operand::Register(r) if op.origin() == File::General => 1 << (r.index & 15),
                    o => memory(o),
                };
                let at = if op.masked() { address(op.destination()) } else { 0 };
                (own | source | at, if op.stores() { 0 } else { own }, matches!(op.opcode, 0x2e | 0x2f))
            }
            None => (u16::MAX, u16::MAX, true),
        },
    };
    Traffic { input, output, status }
}

/// Whether a step that has an owner arm also has one of its own.
pub(super) fn has_arm(i: Instruction) -> bool {
    string_word(i).is_some() || float::known(i) || extended::known(i)
}

/// The element and the pointers a page hit of one string step advances.
pub(super) fn string_word(i: Instruction) -> Option<(crate::arch::x86::decode::StringOp, Width)> {
    use crate::arch::x86::decode::Segment;
    match i {
        Instruction::String { op, width, repeat: 0, narrow: false, segment: Segment::Flat } =>
            Some((op, width)),
        _ => None,
    }
}

/// One word, one effective address and one source. The same description
/// is used for selection, a committed page hit and an owner miss.
pub(crate) fn word_store(i: Instruction) -> Option<(Width, Address, Operand)> {
    use Instruction::*;
    use Operand::{Immediate as Imm, Memory as Mem, Register as Reg};
    Some(match i {
        Mov(w, Mem(a), src @ (Reg(_) | Imm(_))) => (w, a, src),
        Set(_, Mem(a)) => (Width::Byte, a, Imm(0)),
        VectorLow(false, 0..=15, Mem(a)) => (Width::Qword, a, Imm(0)),
        VectorScalar(false, w @ (Width::Dword | Width::Qword), 0..=15, Mem(a)) => (w, a, Imm(0)),
        Push(w @ Width::Qword, src @ (Reg(_) | Imm(_))) => (w, stack_address(-8), src),
        PushFlags(w @ Width::Qword) => (w, stack_address(-8), Imm(0)),
        RotateCarry(..) => return None,
        _ => match Update::memory(i)? {
            (_, w, a, src @ (Reg(_) | Imm(_))) => (w, a, src),
            _ => return None,
        },
    })
}

pub(super) fn owner_effect(i: Instruction) -> Option<Effect> {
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
            | crate::arch::x86::decode::System::Invalidate(_) | crate::arch::x86::decode::System::FxState(..) | crate::arch::x86::decode::System::Control(_, 3, _)
            | crate::arch::x86::decode::System::Control(false, 2, _)) => Effect::Control,
        Divide(_, w, src) | WideMultiply(_, w, src) => {
            let ax = Register { index: 0, high: false };
            Effect::Register(w, ax, Reg(ax), src)
        }
        _ => {
            if let Some(a) = i.vector_address() { return Some(Effect::Vector(a)); }
            if let Some((w, a, src)) = word_store(i) { return Some(Effect::Store(w, a, src)); }
            if generated(i) || matches!(i, System(_) | CountBranch(..)) { return None; }
            Effect::Step
        }
    })
}

pub(super) fn pushes_return_address(i: Instruction) -> bool {
    matches!(i, Instruction::Call(_) | Instruction::Indirect(true, Operand::Register(_)))
}

pub(super) fn single_word(i: Instruction) -> bool {
    pushes_return_address(i) || matches!(i, Instruction::Return(_) | Instruction::Indirect(..))
        || word_store(i).is_some()
        || matches!(i, Instruction::VectorLoad(_, Operand::Memory(_), _) | Instruction::VectorStore(Operand::Memory(_), _, _)
            | Instruction::VectorHalf(_, _, _, Operand::Memory(_)))
}

/// The registers a store changes once it has committed. `write` moves the
/// previous value of the memory operand, which an exchange leaves in one.
fn stored(b: &mut Bytes, instruction: Instruction, write: impl Fn(&mut Bytes, Register, Width)) {
    match instruction {
        Instruction::Push(..) | Instruction::PushFlags(_) => {
            b.local(REGS + 4);
            b.i64(8);
            b.op(0x7d);
            b.set(REGS + 4);
        }
        Instruction::Exchange(w, _, Operand::Register(r)) | Instruction::ExchangeAdd(w, _, r) => write(b, r, w),
        Instruction::CompareExchange(w, ..) => {
            condition(b, 5); // NZ updates the accumulator only on failure.
            b.op(0x04);
            b.byte(0x40);
            write(b, Register { index: 0, high: false }, w);
            b.op(0x0b);
        }
        _ => {}
    }
}

impl Effect {
    pub(super) fn checked(self) -> bool { !matches!(self, Effect::Register(..)) }

    /// Returns whether a block stays open around the owner arm. A page hit
    /// has left it already, after `retired`: it committed and has nothing to
    /// check. Only the owner's disposition reaches the code that follows.
    pub(super) fn emit(
        self, b: &mut Bytes, prefix: Prefix<'_>, i: usize, suffix: usize,
        import: u64, depth: u32, lookup: Option<u64>, retired: impl Fn(&mut Bytes),
    ) -> bool {
        let plan = prefix.plan;
        let o = &plan.operations[i];
        let instruction = o.rule.instruction;
        let divide = matches!(instruction, Instruction::Divide(..));
        let guarded = lookup.filter(|_| single_word(instruction));
        let mut window = None;
        let stack = matches!(self, Effect::StackControl) && guarded.is_some();
        if let Some(f) = guarded {
            b.0.extend([0x02, 0x40]); // done
            if stack { b.0.extend([0x02, 0x40]); } // disposition
            b.0.extend([0x02, 0x40]); // owner
            match self {
                Effect::StackControl => b.stack_hit(f, plan, i, &retired),
                Effect::Store(w, a, src) => {
                    window = b.1.windows.store(a, w, instruction);
                    if window.is_none() {
                        b.address(a, o, plan.entry);
                        b.set(LOADED);
                    }
                    b.store_hit(f, window, w, src, instruction);
                }
                Effect::Vector(a) => {
                    b.address(a, o, plan.entry);
                    b.set(LOADED);
                    b.vector_hit(f, instruction);
                }
                Effect::Register(..) | Effect::Control | Effect::Repeat | Effect::Step => unreachable!(),
            }
            if !stack {
                stored(b, instruction, |b, r, w| { b.local(LOADED); b.write(r, w); });
                retired(b);
                b.0.extend([0x0c, 1]);
            }
            b.op(0x0b);
        }
        let mut inline = false;
        if matches!(self, Effect::Control) {
            let at = b.0.len();
            b.0.extend([0x02, 0x40, 0x02, 0x40]); // done, owner
            inline = b.control_hit(instruction, lookup, suffix > 0, prefix);
            if inline {
                retired(b);
                b.0.extend([0x0c, 1, 0x0b]);
            } else {
                b.0.truncate(at);
            }
        }
        let joined = guarded.is_some() || inline;
        if lookup.is_some() && self.checked() { b.forget_words(); }
        if matches!(self, Effect::Repeat) {
            frame::string(b, prefix, i, suffix, import, depth, lookup);
            retired(b);
            return false;
        }
        if matches!(self, Effect::Step) {
            let hit = lookup.filter(|_| has_arm(instruction));
            if let Some(f) = hit {
                b.0.extend([0x02, 0x40, 0x02, 0x40]); // done, owner
                match string_word(instruction) {
                    Some((op, w)) => b.string_hit(f, op, w),
                    None if extended::known(instruction) => b.extended_hit(f, o, plan.entry),
                    None => b.float_hit(f, o, plan.entry),
                }
                retired(b);
                b.0.extend([0x0c, 1, 0x0b]);
                b.forget_words();
            }
            frame::step(b, prefix, i, import, depth + u32::from(hit.is_some()));
            retired(b);
            return hit.is_some();
        }
        let depth = depth + u32::from(joined) + u32::from(stack);
        b.local(0);
        b.i32(i as i32);
        match self {
            Effect::Repeat | Effect::Step => unreachable!(),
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
                    Instruction::System(System::Invalidate(a) | System::FxState(_, a)) => b.address(a, o, plan.entry),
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
        let reload = !divide && !matches!(self, Effect::Vector(_))
            && !matches!(instruction, Instruction::Mov(..) | Instruction::VectorScalar(..) | Instruction::VectorLow(..) | Instruction::Set(..) | Instruction::Push(..) | Instruction::PushFlags(_));
        if self.checked() || divide {
            if self.checked() {
                b.op(0x22); // preserve disposition until retirement
                b.u(INDEX.into());
            }
            prefix.require(b, o.pc, depth);
        } else {
            b.op(0x1a);
        }
        if matches!(self, Effect::Vector(_)) {
            retired(b);
            return guarded.is_some();
        }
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
                retired(b);
                if stack { b.op(0x0b); }
                return stack;
            }
        }
        if reload {
            b.load(frame::FLAG_OFFSET);
            b.set(FLAGS);
        }
        stored(b, instruction, |b, r, w| b.write_scratch(r, w));
        retired(b);
        joined
    }
}

/// Linked entry objects have a smaller, read-only import contract.
pub(crate) fn region_instruction(i: Instruction) -> bool {
    generated(i) || owner_effect(i).is_some()
}

/// The emitter has code of its own for these. Any effect they have on
/// memory is described by `memory_operand` or the stack import.
fn generated(i: Instruction) -> bool {
    use Instruction::*;
    use Operand::{Register as Reg, Memory as Mem, Immediate as Imm};
    supported(i) || xmm_loop::binary(i).is_some()
        || i.vector_copy().is_some()
        // The CPU leaves a 16-bit count above 16 undefined. Only
        // the immediate form can rule this out when building a plan.
        || matches!(i, DoubleShift(_, Width::Dword | Width::Qword, Reg(_), _, Reg(_) | Imm(_)))
        || matches!(i, DoubleShift(_, Width::Word, Reg(_), _, Imm(n)) if n & 31 <= 16)
        || matches!(i, Direction(_) | VectorMask(_, 0..=15) | ByteSwap(Width::Dword | Width::Qword, _)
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
pub(super) fn memory_operand(i: Instruction) -> Option<(crate::arch::x86::decode::Address, Width)> {
    match i {
        Instruction::System(crate::arch::x86::decode::System::VerifySegment(_, Operand::Memory(a))) => Some((a, Width::Word)),
        Instruction::Pop(w @ Width::Qword, Operand::Register(_)) => Some((stack_address(0), w)),
        Instruction::VectorLow(true, _, Operand::Memory(a)) => Some((a, Width::Qword)),
        Instruction::Leave(w @ Width::Qword) => Some((Address { base: Some(5), ..stack_address(0) }, w)),
        Instruction::BitTest(BitOp::Test, w, Operand::Memory(a), _)
        | Instruction::VectorScalar(true, w, _, Operand::Memory(a))
        | Instruction::Divide(_, w, Operand::Memory(a))
        | Instruction::WideMultiply(_, w, Operand::Memory(a))
        | Instruction::Alu(Alu::Compare | Alu::Test, w, Operand::Memory(a), _) => Some((a, w)),
        _ => crate::ir::Op::lower(i)?.load().map(|(w, a)| (a, w)),
    }
}
impl Bytes {
    pub(super) fn location(&mut self, pc: u64, entry: u64) {
        if self.1.absolute { return self.i64(pc); }
        self.local(START);
        if pc != entry {
            self.i64(pc.wrapping_sub(entry));
            self.op(0x7c);
        }
    }
    pub(super) fn address(&mut self, a: Address, o: &crate::jit::region::Operation, entry: u64) {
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
    pub(super) fn transfer(&mut self) {
        if let Some((flag, _)) = self.1.tail {
            self.i32(frame::TAIL);
            self.set(flag);
        }
    }
    pub(super) fn exit(&mut self, pc: u64, entry: u64, depth: u32) {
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
pub(super) struct Batch {
    pub(super) turns: u32,
    pub(super) bound: usize,
    pub(super) stride: usize,
}

impl Batch {
    pub(super) fn reserve(self, b: &mut Bytes, short: bool) {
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
    pub(super) fn retain(self, b: &mut Bytes, bias: usize) {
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
    pub(super) fn prepay(self, b: &mut Bytes) {
        b.i32(self.stride as i32);
        b.0.extend([0x6c, 0x6b]); // prepay the reference spans
        b.set(LEFT);
    }
}

impl Bytes {
    pub(super) fn credit(&mut self) {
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
pub(super) struct Prefix<'a> {
    pub(super) plan: &'a Plan,
    pub(super) done: &'a [usize],
    pub(super) offset: usize,
}

impl Prefix<'_> {
    pub(super) fn mark(self, b: &mut Bytes) {
        if let Some(&last) = self.done.last() {
            b.location(self.plan.operations[last].pc, self.plan.entry);
            b.set(LAST);
        }
    }

    // Before the first instruction only a fault can expose LAST.
    pub(super) fn observes_last(self, j: usize) -> bool {
        let first = self.plan.operations[j].rule.instruction;
        memory_operand(first).is_some() || owner_effect(first).is_some()
            || matches!(first, Instruction::Push(..) | Instruction::Pop(..))
    }

    pub(super) fn skip(b: &mut Bytes, count: i32) {
        if count != 0 {
            b.local(LEFT);
            b.i32(count);
            b.op(0x6a);
            b.set(LEFT);
        }
    }

    pub(super) fn commit(self, b: &mut Bytes) {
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
    pub(super) fn fund(self, b: &mut Bytes, pc: u64, ordinal: usize, end: usize, depth: u32) {
        b.local(LEFT);
        if end == self.done.len() + 1 {
            b.i32(self.done.len() as i32);
            b.op(0x46); // i32.eq
            self.reject_if(b, pc, depth);
        } else {
            b.i32(end as i32);
            b.op(0x49); // i32.lt_u
            b.likely(false);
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

    pub(super) fn reject_if(self, b: &mut Bytes, pc: u64, depth: u32) {
        b.likely(false);
        b.op(0x04);
        b.byte(0x40);
        self.commit(b);
        b.exit(pc, self.plan.entry, depth + 1);
        b.op(0x0b);
    }

    pub(super) fn require(self, b: &mut Bytes, pc: u64, depth: u32) {
        b.op(0x45);
        self.reject_if(b, pc, depth);
    }
}

/// Operation ordinals are the stable ABI for callbacks and resumes. Layout
/// is private to this function. Schedule the graph in reverse postorder. Each edge
/// is visited a constant number of times, including at joins and cycles.
pub(super) struct Labels {
    pub(super) order: Vec<usize>,
    pub(super) starts: Vec<usize>,
    pub(super) rank: Vec<u32>,
    pub(super) selectors: Vec<u32>,
    pub(super) table_len: u32,
    // The heads which the dispatcher reaches: entries from outside, the
    // places behind calls and backward edges without a loop of their own.
    // The rest have only their predecessors, so nothing merges there.
    pub(super) enters: Vec<bool>,
    pub(super) loops: Loops,
    // A transparent, single-operation predecessor can share the loop
    // label of its only successor. Alternate entries remain callable.
    pub(super) rotated: Vec<bool>,
    // Zero for exports that have no binding to finish a short grant.
    pub(super) reserve: usize,
    pub(super) longest: Vec<usize>,
    pub(super) stride: usize,
}

impl crate::jit::region::Operation {
    /// Every operation where this one can go on inside its region.
    pub(super) fn inside(&self) -> impl Iterator<Item = u32> + use<> {
        [Some(self.taken), self.has_two_targets().then_some(self.fallthrough)].into_iter().flatten()
            .filter_map(|t| if let Target::Inside(j) = t { Some(j) } else { None })
    }

    pub(super) fn has_two_targets(&self) -> bool {
        matches!(self.rule.instruction, Instruction::Branch(..))
            || matches!(self.rule.instruction, Instruction::Call(_) | Instruction::Return(_) | Instruction::Indirect(..))
                && matches!(self.fallthrough, Target::Inside(_))
    }
}

impl Labels {
    pub(super) fn new(
        plan: &Plan, cursor: bool, heads: Option<&mut Vec<Head>>, projected: bool,
    ) -> Self {
        let n = plan.operations.len();
        let successors = |i: usize| {
            let op = &plan.operations[i];
            let branch = op.has_two_targets();
            [op.taken, op.fallthrough].into_iter().take(if branch { 2 } else { 1 })
                .filter_map(|t| if let Target::Inside(j) = t { Some(j as usize) } else { None })
                .chain(plan.fanout(i).map(|j| j as usize))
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
        let mut enters = vec![!plan.tree || cursor || heads.is_none(); n];
        enters[0] = true;
        // Behind a near call the region goes on in place. The dispatcher
        // is one more way there, which no loop has to give way to.
        let mut near = Vec::new();
        for op in &plan.operations {
            let behind = match op.rule.instruction {
                Instruction::Call(_) if matches!(op.taken, Target::Inside(_)) => continue,
                Instruction::Call(_) | Instruction::Indirect(true, _) => {
                    if let Target::Inside(j) = op.fallthrough { near.push(j as usize); }
                    continue;
                }
                Instruction::Syscall | Instruction::System(crate::arch::x86::decode::System::Breakpoint) => op.taken,
                _ => continue,
            };
            if let Target::Inside(j) = behind { enters[j as usize] = true; }
        }
        // The selector identifies a real block head in operation order.
        // The table recovers its layout rank. A packed entry also holds
        // its instruction offset, which may differ from both indices.
        // A one-block cycle has exactly the same funding rule as a
        // branching one. A projection already owns its complete lap price.
        let fused = heads.is_some() && !projected && (starts.len() > 2 || plan.returns_to_entry());
        if !fused { for &j in &near { enters[j] = true; } }
        let edges = starts.windows(2).enumerate().flat_map(|(i, block)|
            successors(order[block[1] - 1]).map(|j| (i, rank[j] as usize)).collect::<Vec<_>>()).collect::<Vec<_>>();
        let first: Vec<_> = starts[..starts.len() - 1].iter().map(|&at| order[at]).collect();
        let mut loops = Loops::find(&edges, first.iter().map(|&j| enters[j]).collect());
        for &(i, k) in edges.iter().filter(|(i, k)| k <= i) {
            selectors[first[k]] = 0;
            if !loops.direct(i, k) { enters[first[k]] = true; }
        }
        for (k, &j) in first.iter().enumerate() {
            // Outside every loop an entry costs one merge.
            if fused && loops.owner[k] == Loops::NONE && (loops.ends[k] != 0 || near.contains(&j)) { enters[j] = true; }
        }
        if let Some(heads) = heads {
            for (i, &start) in head.iter().enumerate() {
                if start {
                    selectors[i] = 0;
                    heads.push(Head { ordinal: i as u16, offset: starts[rank[i] as usize] as u16, open: enters[i] });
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
        let rotated: Vec<_> = starts.windows(2).enumerate().map(|(pos, r)| {
            if !fused || r[0] == 0 || loops.direct(pos, pos - 1) { return false; }
            let head = &plan.operations[order[r[0] - 1]];
            let ins = head.rule.instruction;
            matches!(head.taken, Target::Inside(k) if k as usize == order[r[0]]) && matches!(ins,
                Instruction::Nop | Instruction::Jump(_)
                | Instruction::Mov(Width::Dword | Width::Qword, Operand::Register(_),
                    Operand::Register(_) | Operand::Immediate(_))
                | Instruction::Extend(Width::Dword | Width::Qword, _, _, _, Operand::Register(_))
                | Instruction::Lea(Width::Dword | Width::Qword, ..))
        }).collect();
        for (pos, range) in starts.windows(2).enumerate().filter(|&(pos, _)| rotated[pos]) {
            if successors(order[range[1] - 1]).any(|j| j == order[range[0] - 1]) && loops.ends[pos] == 0 {
                loops.ends[pos] = pos + 1;
            }
        }
        // The only block needs no loop within the outer one.
        if table_len == 0 { loops.ends.fill(0); }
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
        Self { order, starts, rank, selectors, table_len, enters, loops, rotated, reserve, longest, stride }
    }

    pub(super) fn enter(&self, b: &mut Bytes) {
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
        self.labels(b, Loops::NONE);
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
                    b.u(self.loops.entry(if self.enters[i] { self.rank[i] as usize } else { self.starts.len() - 1 }));
                }
            }
            b.u(self.loops.entry(self.starts.len() - 1));
        }
    }

    // One label for each block of this loop which none within it holds.
    fn labels(&self, b: &mut Bytes, owner: usize) {
        for _ in self.loops.owner.iter().filter(|&&o| o == owner) { b.0.extend([0x02, 0x40]); }
    }

    /// Close the label of a block and open the loop it is the head of.
    pub(super) fn begin(&self, b: &mut Bytes, i: usize) {
        b.op(0x0b);
        if self.loops.ends[i] != 0 {
            b.0.extend([0x03, 0x40]);
            self.labels(b, i);
        }
    }

    /// Close every loop whose last block this is.
    pub(super) fn finish(&self, b: &mut Bytes, i: usize) {
        for _ in self.loops.around(i).filter(|&h| self.loops.ends[h] == i + 1) { b.op(0x0b); }
    }

    /// The scopes a block stands in: labels, loops and the invalid-selector
    /// trap. The outer loop and then the exit follow.
    pub(super) fn depth(&self, i: usize) -> u32 {
        (self.loops.labels(i, self.starts.len() - 1) + self.loops.around(i).count()) as u32 + 1
    }

    /// Go on at another block, whose path is paid for.
    pub(super) fn go(&self, b: &mut Bytes, i: usize, j: usize, nested: u32) {
        let to = self.rank[j] as usize;
        let depth = if let Some(depth) = self.loops.to(i, to) { depth as u32 } else {
            if self.table_len != 0 {
                b.i32(self.selectors[j] as i32);
                b.set(INDEX);
            }
            self.depth(i)
        };
        // The next block follows.
        if to == i + 1 && nested == 0 { return; }
        b.op(0x0c);
        b.u(u64::from(depth + nested));
    }

    pub(super) fn edge(&self, b: &mut Bytes, i: usize, target: Target, prefix: Prefix<'_>, nested: u32) {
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
            Target::Inside(j) if self.rank[j as usize] > i as u32 => self.go(b, i, j as usize, nested),
            Target::Inside(j) => self.restart(b, j, prefix, nested),
        }
    }

    /// Reserve the longest path from an operation out of the actual credit.
    pub(super) fn renew(&self, b: &mut Bytes, j: usize, prefix: Prefix<'_>, depth: u32) {
        let rank = self.rank[j] as usize;
        let start = Prefix { done: &[], offset: 0, ..prefix };
        start.fund(b, prefix.plan.operations[j].pc, self.selectors[j] as usize, self.longest[rank], depth);
        if let Some(batch) = b.1.batch { batch.reserve(b, true); }
        Prefix::skip(b, self.starts[rank] as i32);
    }

    /// The same behind a call, where one prepaid traversal is enough: the
    /// next backedge settles the rest of the grant.
    pub(super) fn resume_credit(&self, b: &mut Bytes, j: usize, prefix: Prefix<'_>, depth: u32) {
        let Some(batch) = b.1.batch else { return self.renew(b, j, prefix, depth) };
        let rank = self.rank[j] as usize;
        let start = Prefix { done: &[], offset: 0, ..prefix };
        start.fund(b, prefix.plan.operations[j].pc, self.selectors[j] as usize, self.longest[rank], depth);
        b.i32(1);
        b.set(batch.turns);
        Prefix::skip(b, self.starts[rank] as i32 - batch.stride as i32);
    }

    pub(super) fn restart(&self, b: &mut Bytes, j: u32, prefix: Prefix<'_>, nested: u32) {
        let j = j as usize;
        let this = self.rank[*prefix.done.last().unwrap()] as usize;
        let depth = self.depth(this) + nested;
        let rank = self.rank[j] as usize;
        if self.reserve != 0 {
            let offset = self.starts[rank] as i32;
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
                self.renew(b, j, prefix, depth + 1);
                b.op(0x0b);
            } else {
                prefix.commit(b);
                self.renew(b, j, prefix, depth);
            }
        }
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
        self.go(b, this, if rotated { self.order[first] } else { j }, nested);
    }
}

/// The loops of a layout. A backward edge goes straight to the head of its
/// loop if nothing else enters the blocks between them. A register the loop
/// does not write then keeps one value in it. An edge through the outer
/// dispatcher instead merges every register twice in each lap.
pub(super) struct Loops {
    /// Behind the last block of the loop a block is the head of, or zero.
    pub(super) ends: Vec<usize>,
    /// The head of the innermost loop around a block, itself excluded.
    pub(super) owner: Vec<usize>,
}

impl Loops {
    pub(super) const NONE: usize = usize::MAX;

    /// `edges` lead from block to block of the layout. The dispatcher
    /// `enters` some of them.
    pub(super) fn find(edges: &[(usize, usize)], mut enters: Vec<bool>) -> Self {
        let mut ends = vec![0; enters.len()];
        for &(i, h) in edges.iter().filter(|(i, h)| h <= i) { ends[h] = ends[h].max(i + 1); }
        // Inner heads come later in the layout and are settled first.
        for h in (0..ends.len()).rev().filter(|&h| ends[h] != 0).collect::<Vec<_>>() {
            let mut k = h + 1;
            while k < ends[h] {
                ends[h] = ends[h].max(ends[k]);
                k += 1;
            }
            let inside = h + 1..ends[h];
            if inside.clone().any(|k| enters[k]) || edges.iter().any(|&(i, k)| i < h && inside.contains(&k)) {
                // Its latches take the dispatcher. One which is the head
                // itself keeps the loop of one block.
                let alone = edges.contains(&(h, h));
                ends[h] = if alone { h + 1 } else { 0 };
                enters[h] = true;
            }
        }
        let mut owner = vec![Self::NONE; ends.len()];
        for h in 0..ends.len() { for k in h + 1..ends[h] { owner[k] = h; } }
        Self { ends, owner }
    }

    /// The heads of the loops a block is in, the outermost first.
    fn around(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        (0..=i).filter(move |&h| self.ends[h] > i)
    }

    /// The open labels of later blocks up to an exclusive bound.
    fn labels(&self, i: usize, end: usize) -> usize {
        self.owner[(i + 1).min(end)..end].iter().filter(|&&o| o == Self::NONE || o <= i).count()
    }

    /// How many labels the dispatcher leaves for a block outside all loops.
    fn entry(&self, to: usize) -> u64 { self.owner[..to].iter().filter(|&&o| o == Self::NONE).count() as u64 }

    /// Whether a backward edge reaches its head without the dispatcher.
    pub(super) fn direct(&self, i: usize, h: usize) -> bool { self.ends[h] > i }

    /// How many scopes a branch from one block to another leaves.
    fn to(&self, i: usize, to: usize) -> Option<usize> {
        if to > i {
            return Some(self.labels(i, to) + self.around(i).filter(|&h| self.ends[h] <= to).count());
        }
        self.direct(i, to).then(|| self.labels(i, self.ends[to]) + self.around(i).filter(|&h| h > to).count())
    }
}

pub(super) fn pure_or_guarded(i: Instruction) -> bool {
    supported(i) && !matches!(i, Instruction::Push(..) | Instruction::Pop(..))
}
/// A read can reuse one stable value or an owner's committed address.
/// Both privileges end when the current call returns.
#[derive(Clone, Copy, Default)]
pub(super) enum ReadGuard {
    #[default]
    Ordinary,
    Invariant(usize),
    Paged(u64),
}

impl ReadGuard {
    pub(super) fn at(self, i: usize) -> Self {
        match self {
            Self::Invariant(site) if site != i => Self::Ordinary,
            _ => self,
        }
    }
    pub(super) fn lookup(self) -> Option<u64> {
        if let Self::Paged(f) = self { Some(f) } else { None }
    }
}

#[derive(Default)]
pub(super) struct Imports {
    pub(super) read: bool,
    pub(super) stack: bool,
    pub(super) effect: bool,
    pub(super) tail: bool,
    /// Not an import: the module carries the shared string function.
    pub(super) strings: bool,
}

impl Imports {
    pub(super) fn count(&self) -> u64 {
        u64::from(self.read) + u64::from(self.stack) + u64::from(self.effect)
    }
}

pub(super) fn guarded_operand(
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
pub(super) fn flags_before(ins: Instruction, live: u64) -> u64 {
    if memory_operand(ins).is_some() || owner_effect(ins).is_some() {
        return ARITHMETIC;
    }
    match crate::ir::Op::lower(ins) {
        Some(op) => live & !op.written_arithmetic_flags() | op.read_flags(),
        None => match ins {
            // A count of zero keeps the status.
            Instruction::Shift(..) | Instruction::DoubleShift(..) => live,
            _ => ARITHMETIC,
        },
    }
}

/// The ALU inputs and result remain in their locals through a following
/// conditional transfer. If the chosen successor overwrites every produced
/// flag before observation, only an underfunded grant can expose them.
pub(super) struct BranchFlags {
    pub(super) op: Alu,
    pub(super) width: Width,
    pub(super) written: u64,
    pub(super) publish: [Publish; 2],
    pub(super) offset: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Publish {
    Always,
    Short(usize),
    Never,
}

impl BranchFlags {
    pub(super) fn supports(op: Alu, cc: u8) -> bool {
        matches!(cc, 4 | 5) || matches!(cc, 2 | 3 | 6 | 7 | 12..=15)
            && matches!(op, Alu::Compare | Alu::Sub)
    }

    pub(super) fn select(plan: &Plan, block: &[usize], labels: &Labels, inputs: &[u64]) -> Option<Self> {
        let [.., producer, branch] = *block else { return None };
        let tail = &plan.operations[branch];
        let Instruction::Branch(cc, _) = tail.rule.instruction else { return None };
        let ins = plan.operations[producer].rule.instruction;
        let Instruction::Alu(op, width, ..) = ins else { return None };
        let written = crate::ir::arithmetic_flags_written(op);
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
        (publish != [Publish::Always; 2]).then_some(Self { op, width, written, publish, offset })
    }

    pub(super) fn emit(self, b: &mut Bytes, cc: u8) {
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
        if self.publish == [Publish::Never; 2] { return; }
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

pub(super) fn emit_pure(b: &mut Bytes, o: &crate::jit::region::Operation, entry: u64) {
    emit_value(b, o, entry, ARITHMETIC)
}

pub(super) fn emit_value(b: &mut Bytes, o: &crate::jit::region::Operation, entry: u64, live: u64) {
    if let Some(op) = crate::ir::Op::lower(o.rule.instruction) {
        return emit_op(b, op, o, entry, live);
    }
    // The forms outside `ir::Op`.
    match o.rule.instruction {
        Instruction::Shift(op, w, dst, count) => bits::shift(b, op, w, dst, count, None, live),
        Instruction::DoubleShift(right, w, dst, src, count) => {
            let op = if right { crate::arch::x86::decode::Shift::Right } else { crate::arch::x86::decode::Shift::Left };
            bits::shift(b, op, w, dst, count, Some(src), live);
        }
        Instruction::BitTest(op, w, dst, src) => bits::test(b, op, w, dst, src),
        // Only CMP and TEST read a memory destination here.
        Instruction::Alu(op, w, dst, src) => {
            let flags = live & crate::ir::arithmetic_flags_written(op);
            if flags != 0 { arithmetic(b, op, w, dst, src, flags); }
        }
        _ => unreachable!(),
    }
}

/// A register-level operation: the vocabulary the interpreter and the
/// loop solver read too.
fn emit_op(b: &mut Bytes, op: crate::ir::Op, o: &crate::jit::region::Operation, entry: u64, live: u64) {
    use crate::ir::Op;
    let reg = Operand::Register;
    match op {
        Op::Nop | Op::Branch { .. } => {}
        Op::Carry(on) => {
            b.local(FLAGS);
            b.i64(!CF);
            b.op(0x83);
            if on {
                b.i64(CF);
                b.op(0x84);
            }
            b.set(FLAGS);
        }
        Op::Move(w, r, v) => {
            b.value(v, w);
            if matches!(v, Operand::Memory(_)) { b.mask(w); }
            b.write_lane(r, w);
        }
        Op::Address(w, r, mut a) => {
            a.segment = crate::arch::x86::decode::Segment::Flat;
            b.address(a, o, entry);
            b.write(r, w);
        }
        Op::Arithmetic(alu, w, dst, src) => {
            let flags = live & crate::ir::arithmetic_flags_written(alu);
            if flags != 0 {
                arithmetic(b, alu, w, reg(dst), src, flags);
            } else if crate::ir::writes_destination(alu) {
                alu_result(b, alu, w, reg(dst), src, false);
                b.write_lane(dst, w);
            }
        }
        Op::Product(w, r, lhs, rhs) => bits::multiply(b, w, r, lhs, rhs, live),
        Op::Exchange(w, dst, src) => {
            // Read both operands before the first write, including AH/AL aliases.
            b.value(reg(src), w);
            b.value(reg(dst), w);
            b.write_lane(src, w);
            b.write_lane(dst, w);
        }
        Op::Extend { width, from, signed, dst, src } => {
            b.value(src, from);
            if signed {
                b.sign_extend(from);
            }
            b.write(dst, width);
        }
        Op::Shift(kind, w, r, n) => bits::shift(b, kind, w, reg(r), Operand::Immediate(n.into()), None, live),
        Op::ByteSwap(w, r) => xmm_loop::byte_swap(b, w, r),
        Op::Select(cc, w, r, v) => {
            b.value(v, w);
            b.value(reg(r), w);
            predicate(b, cc);
            b.op(0x1b);
            if matches!(v, Operand::Memory(_)) { b.mask(w); }
            b.write_lane(r, w);
        }
        Op::Set(cc, r) => {
            condition(b, cc);
            b.op(0xad);
            b.write(r, Width::Byte);
        }
        Op::BitScan(back, w, r, src) => bits::scan(b, Some(back), w, r, src),
        Op::PopCount(w, r, src) => bits::scan(b, None, w, r, src),
        Op::Jump(_) => unreachable!(),
    }
}
