//! Record local accesses during emission. At an alternate entry, a fault or
//! a short grant, even a write-only destination may retain its old value.
use super::{Bytes, CPU, FLAGS, LAST, LEFT, MEMORY, PC, REGS, SCRATCH, START};
use crate::{exec::blocks::frame_offset, arch::x86::Cpu};
use core::mem::{offset_of, size_of};

const FRAME: u32 = 0;
const GRANT: u32 = 1;
const PC_OFFSET: u32 = offset_of!(Cpu, pc) as u32;
pub(super) const FLAG_OFFSET: u32 = offset_of!(Cpu, flags) as u32;
const _: () = {
    assert!(FLAGS - REGS == 16 && offset_of!(Cpu, registers) == 0);
    assert!(PC_OFFSET == 128 && FLAG_OFFSET == 136);
};

fn store(b: &mut Bytes, base: u32, offset: u32, src: u32) {
    b.local(base);
    b.local(src);
    b.op(0x37);
    b.u(3);
    b.u(offset.into());
}

pub(super) fn emit(header: &mut Bytes, body: &mut Bytes) {
    let used = body.1;
    for (offset, local) in [(frame_offset::CPU, CPU), (frame_offset::MEMORY, MEMORY)] {
        if local == MEMORY && used.read & (1 << MEMORY) == 0 { continue; }
        header.local(FRAME);
        header.op(0x28);
        header.u(2);
        header.u(offset.into());
        header.set(local);
    }
    if used.read & (1 << SCRATCH) != 0 {
        header.local(FRAME);
        header.i32(frame_offset::SCRATCH as i32);
        header.op(0x6a);
        header.set(SCRATCH);
    }

    for r in REGS..=FLAGS {
        let offset = if r == FLAGS { FLAG_OFFSET } else { (r - REGS) * size_of::<u64>() as u32 };
        if (used.read | used.written) & (1 << r) != 0 {
            header.load(offset);
            header.set(r);
        }
        if used.written & (1 << r) != 0 {
            store(body, CPU, offset, r);
        }
    }
    header.load(PC_OFFSET);
    header.set(START);
    header.local(START);
    header.set(PC);
    header.local(GRANT);
    header.set(LEFT);
    store(body, CPU, PC_OFFSET, PC);
    store(body, FRAME, frame_offset::LAST_PC, LAST);
    if let Some((flag, resolve)) = used.tail {
        transfer(body, flag, resolve);
    }
    body.local(GRANT);
    body.local(LEFT);
    body.op(0x6b);
    body.op(0x0b);
}

// A string instruction shares the ordinary effect, but is charged by
// elements. A partial transfer leaves its PC and the prior LAST intact.
pub(super) fn string(
    b: &mut Bytes, prefix: super::Prefix<'_>, i: usize, suffix: usize, effect: u64, depth: u32,
) {
    use super::INDEX;
    let op = &prefix.plan.operations[i];
    let bias = prefix.offset + prefix.done.len();
    use crate::arch::x86::decode::{Instruction, StringOp::*};
    let Instruction::String { op: kind, .. } = op.rule.instruction else { unreachable!() };
    let indices = [(1, true), (6, matches!(kind, Move | Compare | Load)), (7, !matches!(kind, Load))];
    if matches!(kind, Store | Scan | Load) { store(b, CPU, 0, REGS); }
    for (r, used) in indices {
        if used { store(b, CPU, r * 8, REGS + r); }
    }
    b.local(FRAME);
    b.i32(i as i32);
    b.credit();
    b.i32(bias as i32);
    b.op(0x6b);
    b.op(0xad);
    b.i64(suffix as u64);
    b.local(FLAGS);
    b.op(0x10);
    b.u(effect);
    b.op(0x22);
    b.u(INDEX.into());
    prefix.require(b, op.pc, depth);
    for (r, used) in indices {
        if used { b.load(r * 8); b.set(REGS + r); }
    }
    if kind == Load { b.load(0); b.set(REGS); }
    if matches!(kind, Scan | Compare) { b.load(FLAG_OFFSET); b.set(FLAGS); }
    b.credit();
    b.local(FRAME);
    b.memarg(0x28, 2, frame_offset::SCRATCH);
    b.op(0x6b);
    b.set(LEFT);
    if let Some(batch) = b.1.batch {
        b.local(INDEX);
        b.i32(1);
        b.0.extend([0x46, 0x04, 0x40]);
        batch.retain(b, bias + 1 + suffix);
        b.i32(1);
        b.set(INDEX);
        b.op(0x05);
        b.i32(0);
        b.set(batch.turns);
        b.op(0x0b);
    }
    b.local(INDEX);
    b.i32(3);
    b.op(0x46);
    prefix.reject_if(b, op.pc, depth);
}

// The ordinary taken edge just executed one complete lap. Share the
// live register tuple with the transfer proof and keep LEFT biased.
// A zero debit is a refusal and leaves even a delayed status intact.
pub(super) fn repeat(
    b: &mut Bytes, tail: usize, bias: usize, suffix: usize, effect: u64,
    offer: &crate::exec::stream::Offer, retry: u32,
    depth: u32, fallthrough: impl FnOnce(&mut Bytes),
) {
    use super::INDEX;
    const MIN_LAPS: u64 = 2;
    use crate::exec::stream::Bound;
    match offer.distance {
        Bound::Counter(width, hi, lo, step) => {
            b.value(hi, width);
            b.value(lo, width);
            b.op(0x7d);
            b.i64(MIN_LAPS * step);
            b.op(0x59); // i64.ge_s
        }
        Bound::Scan(cost) => {
            b.credit();
            if bias != 0 { b.i32(bias as i32); b.op(0x6b); }
            b.i32(MIN_LAPS as i32 * cost as i32);
            b.op(0x4f);
        }
    }
    if suffix != 0 {
        b.credit();
        if bias != 0 { b.i32(bias as i32); b.op(0x6b); }
        b.i32(suffix as i32);
        b.0.extend([0x4b, 0x71]); // credit > suffix
    }
    if offer.register_only {
        b.local(retry);
        b.i32(tail as i32 + 1);
        b.0.extend([0x47, 0x71]); // last unsuccessful latch != this one
    }
    b.0.extend([0x04, 0x40]);
    let input = u32::from(offer.input) << REGS;
    let output = u32::from(offer.output) << REGS;
    for r in REGS..FLAGS {
        if input & (1 << r) != 0 { store(b, CPU, (r - REGS) * 8, r); }
    }
    b.local(FRAME);
    b.i32(tail as i32);
    b.credit();
    if bias + suffix != 0 { b.i32((bias + suffix) as i32); b.op(0x6b); }
    b.op(0xad);
    b.local(super::LOADED);
    b.local(FLAGS);
    b.op(0x10);
    b.u(effect);
    b.op(0x22);
    b.u(INDEX.into());
    b.0.extend([0x04, 0x40]);
    for r in REGS..FLAGS {
        if output & (1 << r) != 0 { b.load((r - REGS) * 8); b.set(r); }
    }
    b.load(FLAG_OFFSET);
    b.set(FLAGS);
    if let Some((flag, _)) = b.1.tail { b.i32(0); b.set(flag + 1); }
    b.credit();
    b.local(INDEX);
    b.op(0x6b);
    b.set(LEFT);
    b.local(LEFT);
    // A rotated loop can take a forward edge. The owner may spend
    // its entire offer on a partial lap. Resume at the reported PC
    // with the untouched suffix, never at the presumed loop header.
    b.i32((bias + suffix) as i32);
    b.0.extend([0x46, 0x04, 0x40]);
    for (field, dst) in [(frame_offset::SCRATCH, LAST), (frame_offset::NEXT, PC)] {
        b.local(FRAME);
        b.memarg(0x29, 3, field);
        b.set(dst);
    }
    if let Some(batch) = b.1.batch { b.i32(0); b.set(batch.turns); }
    b.i32(suffix as i32);
    b.set(LEFT);
    b.op(0x0c);
    b.u(u64::from(depth) + 5); // branch, distance, paid, exhausted, loop
    b.op(0x0b);
    if let Some(batch) = b.1.batch { batch.retain(b, bias + suffix); }
    fallthrough(b);
    if offer.register_only {
        b.op(0x05);
        b.i32(tail as i32 + 1);
        b.set(retry);
    }
    b.op(0x0b);
    b.op(0x0b);
}

/// Only a real edge with budget left reaches a successor. An immutable
/// owner ticket covers publication and both executable epochs. On a hit
/// there is no callback, search, permission walk or native stack growth.
// A transfer has one of three effects. Positive tags 1..3 suspend
// a caller, negative tags try to return, and TAIL replaces the frame.
pub(super) const TAIL: i32 = 4;
const RETURNED: i32 = 0xffff;
const MAX_DEPTH: i32 = 32;

#[derive(Clone, Copy)]
pub(super) struct Continuation {
    kind: i32,
    pc: u64,
    selector: u64,
}

impl super::Labels {
    pub(super) fn caller(&self, op: &crate::jit::region::Operation, plan: &crate::jit::region::Plan) -> Option<Continuation> {
        use crate::{jit::region::Target, arch::x86::decode::{Instruction::*, System as S}};
        let (kind, edge) = match op.rule.instruction {
            Call(_) if matches!(op.taken, Target::Inside(_)) => return None,
            Call(_) | Indirect(true, _) => (1, op.fallthrough),
            Syscall => (2, op.taken),
            System(S::Breakpoint) => (3, op.taken),
            _ => return None,
        };
        let Target::Inside(j) = edge else { return None };
        let j = j as usize;
        let pc = op.pc.wrapping_add(u64::from(op.rule.length));
        if plan.operations[j].pc != pc || self.selectors[j] == u32::MAX { return None; }
        let offset = self.starts[self.rank[j] as usize] as u64;
        Some(Continuation { kind, pc, selector: offset << 16 | u64::from(self.selectors[j]) })
    }
}

impl Bytes {
    pub(super) fn control_transfer(&mut self, ins: crate::arch::x86::decode::Instruction, call: Option<Continuation>, base: u64) {
        use crate::arch::x86::decode::{Instruction::*, System as S};
        let Some((flag, _)) = self.1.tail else { return };
        let tag = if let Some(site) = call {
            self.1.calls = true;
            self.location(site.pc, base);
            self.set(super::A);
            self.i64(site.selector);
            self.set(super::B);
            site.kind
        } else {
            match ins {
                Return(_) => -1,
                System(S::Sysret) => -2,
                System(S::InterruptReturn) => -3,
                _ => TAIL,
            }
        };
        self.1.returns |= tag < 0;
        self.i32(tag);
        self.set(flag);
    }
}

fn transfer(b: &mut Bytes, flag: u32, resolve: u64) {
    use super::{INDEX, LOADED};
    use crate::exec::blocks::{Resolution as R, SLOT_MASK, frame_offset as f};
    let load = |b: &mut Bytes, base, field, wide| {
        b.local(base);
        b.memarg(if wide { 0x29 } else { 0x28 }, if wide { 3 } else { 2 }, field as u32);
    };
    b.0.extend([0x02, 0x40]);
    b.local(flag);
    b.op(0x45);
    b.reject();
    b.local(LEFT);
    b.op(0x45);
    b.reject();
    load(b, FRAME, f::TICKET as usize, true);
    b.op(0x22);
    b.u(LOADED.into());
    b.op(0x50); // i64.eqz
    b.reject();

    if b.1.returns {
        // Only unwind a matching class of return. An unpaired RET in
        // a kernel, for example, still uses normal tail resolution.
        b.local(FRAME);
        b.memarg(0x2f, 1, f::CONTINUATION);
        b.i32(3);
        b.op(0x71);
        b.local(flag);
        b.0.extend([0x6a, 0x45]);
        b.local(FRAME);
        b.memarg(0x29, 3, f::EXPECTED_PC);
        b.local(PC);
        b.0.extend([0x51, 0x71, 0x04, 0x40]);
        b.local(FRAME);
        b.i32(RETURNED);
        b.memarg(0x3b, 1, f::CONTINUATION);
        b.local(FRAME);
        b.local(LEFT);
        b.memarg(0x36, 2, f::DST);
        b.0.extend([0x0c, 1, 0x0b]); // return this binding's charge
    }
    // One generated dispatcher. A positive link leaves the loop. On a
    // negative link a prepared prefix can advance PC within this grant.
    b.0.extend([0x02, 0x40, 0x03, 0x40, 0x02, 0x40]); // ready, retry, missing
    // Same slot as Code::resolve. Always compare the entire 64-bit PC.
    load(b, FRAME, f::SLOTS as usize, false);
    b.local(PC);
    b.op(0xa7);
    b.local(PC);
    b.op(0xa7);
    b.i32(crate::exec::blocks::SLOT_BITS as i32);
    b.op(0x76);
    b.op(0x73);
    b.i32(SLOT_MASK as i32);
    b.op(0x71);
    b.op(0x22);
    b.u(SCRATCH.into());
    b.i32(size_of::<R>() as i32);
    b.op(0x6c);
    b.op(0x6a);
    b.set(INDEX);
    load(b, INDEX, offset_of!(R, pc), true);
    b.local(PC);
    b.op(0x52);
    load(b, INDEX, offset_of!(R, ticket), true);
    b.local(LOADED);
    b.op(0x52);
    b.op(0x72);
    b.0.extend([0x04, 0x40]);
    b.local(FRAME);
    b.local(SCRATCH);
    b.op(0x10);
    b.u(resolve);
    b.op(0x45);
    b.0.extend([0x0d, 1, 0x05]); // try the same missing-link policy as a cached miss
    // A hit with no version is a known missing PC. The owner can
    // enter the precise instruction without a second binding search.
    load(b, INDEX, offset_of!(R, version), false);
    b.op(0x45);
    b.0.extend([0x04, 0x40]);
    b.local(FRAME);
    b.i32(1);
    b.memarg(0x3a, 0, f::MISSING);
    b.0.extend([0x0c, 2, 0x0b, 0x0b]);
    b.0.extend([0x0c, 2, 0x0b]); // br ready, end missing
    b.local(FRAME);
    b.local(LEFT);
    b.memarg(0x36, 2, f::DST);
    b.local(FRAME);
    b.i32(crate::exec::blocks::NO_LINK as i32);
    b.op(0x10);
    b.u(resolve);
    b.0.extend([0x45, 0x0d, 2]); // no checked step: exit grant
    load(b, FRAME, f::DST as usize, false);
    b.set(LEFT);
    b.load(PC_OFFSET);
    b.set(PC);
    load(b, FRAME, f::LAST_PC as usize, true);
    b.set(LAST);
    b.i32(TAIL);
    b.set(flag);
    b.local(LEFT);
    b.op(0x45);
    load(b, FRAME, f::TICKET as usize, true);
    b.0.extend([0x50, 0x72, 0x0d, 2, 0x0c, 0, 0x0b, 0x0b]);

    if b.1.calls {
        // Keep the immutable binding and the parent token in Wasm locals.
        b.local(FRAME);
        b.memarg(0x2f, 1, f::CONTINUATION);
        b.set(SCRATCH);
        b.local(SCRATCH);
        b.i32(MAX_DEPTH * 4);
        b.op(0x4f);
        b.reject();
        b.local(FRAME);
        b.memarg(0x29, 2, f::VERSION); // adjacent version pointer and entry ID
        b.set(super::RESULT);
    }
    store(b, FRAME, f::PRIOR, LAST);
    b.local(FRAME);
    load(b, FRAME, f::PAID as usize, false);
    b.local(GRANT);
    b.local(LEFT);
    b.op(0x6b);
    b.op(0x6a);
    b.memarg(0x36, 2, f::PAID);
    for (to, from) in [(f::ENTRY, offset_of!(R, id)), (f::VERSION, offset_of!(R, version))] {
        b.local(FRAME);
        load(b, INDEX, from, false);
        b.memarg(0x36, 2, to);
    }
    b.local(FRAME);
    b.local(INDEX);
    b.memarg(0x35, 2, offset_of!(R, selector) as u32);
    b.memarg(0x37, 3, f::SCRATCH);
    b.local(FRAME);
    load(b, INDEX, offset_of!(R, base), true);
    b.memarg(0x37, 3, f::LAST_PC);
    // Entering another window's code continues with its links and ticket.
    load(b, INDEX, offset_of!(R, next_slots), false);
    b.0.extend([0x04, 0x40]);
    b.local(FRAME);
    load(b, INDEX, offset_of!(R, next_slots), false);
    b.memarg(0x36, 2, f::SLOTS);
    b.local(FRAME);
    load(b, INDEX, offset_of!(R, next_ticket), true);
    b.memarg(0x37, 3, f::TICKET);
    b.op(0x0b);
    if b.1.calls {
        b.local(flag);
        b.i32(TAIL);
        b.0.extend([0x49, 0x04, 0x40]);
        b.local(FRAME);
        b.local(SCRATCH);
        b.i32(!3);
        b.op(0x71);
        b.i32(4);
        b.op(0x6a);
        b.local(flag);
        b.op(0x72);
        b.memarg(0x3b, 1, f::CONTINUATION);
        b.local(FRAME);
        b.memarg(0x29, 3, f::EXPECTED_PC);
        b.set(LOADED);
        store(b, FRAME, f::EXPECTED_PC, super::A);
        b.local(FRAME);
        b.local(LEFT);
        load(b, INDEX, offset_of!(R, function), false);
        b.0.extend([0x11, 0, 0]); // call_indirect
        b.set(INDEX);
        // A cut, a changed destination or a different execution identity
        // unwinds all predictions. The guest state is already precise.
        b.local(FRAME);
        b.memarg(0x2f, 1, f::CONTINUATION);
        b.i32(RETURNED);
        b.op(0x47);
        store(b, FRAME, f::EXPECTED_PC, LOADED);
        b.local(FRAME);
        b.memarg(0x29, 3, f::TICKET);
        b.local(super::CARRY);
        b.0.extend([0x52, 0x72, 0x04, 0x40]);
        b.local(FRAME);
        b.i32(0);
        b.memarg(0x3b, 1, f::CONTINUATION);
        b.local(INDEX);
        b.0.extend([0x0f, 0x0b]);
        b.local(FRAME);
        b.local(SCRATCH);
        b.memarg(0x3b, 1, f::CONTINUATION);
        // Charge the last binding exactly once and re-enter at the
        // known selector with the actual, possibly modified registers.
        b.local(FRAME);
        load(b, FRAME, f::PAID as usize, false);
        b.local(INDEX);
        b.op(0x6a);
        b.memarg(0x36, 2, f::PAID);
        b.local(FRAME);
        b.local(FRAME);
        b.memarg(0x29, 3, f::LAST_PC);
        b.memarg(0x37, 3, f::PRIOR);
        b.local(FRAME);
        b.local(super::RESULT);
        b.memarg(0x37, 2, f::VERSION);
        store(b, FRAME, f::SCRATCH, super::B);
        store(b, FRAME, f::LAST_PC, START);
        b.local(FRAME);
        load(b, FRAME, f::DST as usize, false);
        b.op(0x12); // return_call self
        b.u(resolve + 1);
        b.op(0x0b);
    }
    b.local(FRAME);
    b.local(LEFT);
    load(b, INDEX, offset_of!(R, function), false);
    b.0.extend([0x13, 0, 0, 0x0b]); // return_call_indirect (frame, left) -> i32
}
