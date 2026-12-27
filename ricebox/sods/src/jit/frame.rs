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

pub(super) fn emit(header: &mut Bytes, body: &mut Bytes, entry: usize) {
    let used = body.1;
    if used.suspends { header.0.splice(entry..entry, [0x03, 0x40]); }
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
    if used.stacked {
        // Whether a run moved a word of the stack is only a hint for loop
        // profiling. Say so once instead of at every CALL and RET.
        header.local(FRAME);
        header.i32(1);
        header.memarg(0x3a, 0, frame_offset::STACK_TRANSFER);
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
        if used.suspends { suspend(body, flag, resolve); }
        transfer(body, flag, resolve);
    }
    body.local(GRANT);
    body.local(LEFT);
    body.op(0x6b);
    if used.suspends { body.0.extend([0x0f, 0x0b, 0x00]); } // return, end loop
    body.op(0x0b);
}

/// Lend the owner the registers one instruction names and take back those
/// it changes. A fault leaves with everything as it was.
pub(super) fn step(b: &mut Bytes, prefix: super::Prefix<'_>, i: usize, effect: u64, depth: u32) {
    let op = &prefix.plan.operations[i];
    let traffic = super::traffic(op.rule.instruction);
    for r in (0..16).filter(|r| traffic.input >> r & 1 != 0) { store(b, CPU, r * 8, REGS + r); }
    b.local(FRAME);
    b.i32(i as i32);
    b.i64(0);
    b.i64(0);
    b.local(FLAGS);
    b.op(0x10);
    b.u(effect);
    b.op(0x22);
    b.u(super::INDEX.into());
    prefix.require(b, op.pc, depth);
    for r in (0..16).filter(|r| traffic.output >> r & 1 != 0) { b.load(r * 8); b.set(REGS + r); }
    if traffic.status { b.load(FLAG_OFFSET); b.set(FLAGS); }
}

// A string instruction shares the ordinary effect, but is charged by
// elements. A partial transfer leaves its PC and the prior LAST intact.
pub(super) fn string(
    b: &mut Bytes, prefix: super::Prefix<'_>, i: usize, suffix: usize, effect: u64, depth: u32,
    lookup: Option<u64>,
) {
    use super::{INDEX, LOADED};
    let op = &prefix.plan.operations[i];
    let bias = prefix.offset + prefix.done.len();
    use crate::arch::x86::decode::{Instruction, StringOp::*};
    let Instruction::String { op: kind, .. } = op.rule.instruction else { unreachable!() };
    let indices = [(1, true), (6, matches!(kind, Move | Compare | Load)), (7, !matches!(kind, Load))];
    let shared = lookup.zip(super::words::repeats(op.rule.instruction));
    if let Some((lookup, (copy, w))) = shared {
        let scale = (w.bits() / 8).ilog2();
        b.local(FRAME);
        b.i32((u32::from(copy) | scale << 1) as i32);
        b.credit();
        b.i32(bias as i32);
        b.op(0x6b);
        for r in [FLAGS, REGS, REGS + 1, REGS + 6, REGS + 7] { b.local(r); }
        b.op(0x10);
        b.u(lookup + 1);
        b.op(0x22);
        b.u(INDEX.into());
        b.likely(true);
        b.0.extend([0x04, 0x40]);
        // INDEX counts paid units. A zero-count REP pays one unit but
        // moves no elements. Only a partial REP leaves a nonzero RCX.
        b.local(REGS + 1);
        b.local(INDEX);
        b.0.extend([0xad, 0x56, 0x04, 0x40]);
        b.local(REGS + 1);
        b.local(INDEX);
        b.0.extend([0xad, 0x22]);
        b.u(LOADED.into());
        b.op(0x7d);
        b.set(REGS + 1);
        b.op(0x05);
        b.local(REGS + 1);
        b.set(LOADED);
        b.i64(0);
        b.set(REGS + 1);
        b.op(0x0b);
        b.local(FLAGS);
        b.op(0xa7);
        b.i32(crate::arch::x86::DF as i32);
        b.0.extend([0x71, 0x04, 0x40]);
        b.i64(0);
        b.local(LOADED);
        b.op(0x7d);
        b.set(LOADED);
        b.op(0x0b);
        for r in [6, 7] {
            if r == 6 && !copy { continue; }
            b.local(REGS + r);
            b.local(LOADED);
            b.i64(scale.into());
            b.0.extend([0x86, 0x7c]);
            b.set(REGS + r);
        }
        // The same dispositions as sods_region_effect. Retain prepaid
        // paths only if the complete suffix still fits in the grant.
        b.local(REGS + 1);
        b.0.extend([0x50, 0x04, 0x40]);
        b.local(INDEX);
        b.i32(1);
        b.0.extend([0x6b, 0xad]);
        b.set(LOADED);
        b.i32(1);
        if suffix != 0 {
            b.credit();
            b.i32(bias as i32);
            b.op(0x6b);
            b.local(INDEX);
            b.op(0x6b);
            b.i32(suffix as i32);
            b.0.extend([0x49, 0x6a]); // 2 if the suffix must be refunded
        }
        b.set(INDEX);
        b.op(0x05);
        b.local(INDEX);
        b.op(0xad);
        b.set(LOADED);
        b.i32(3);
        b.set(INDEX);
        b.0.extend([0x0b, 0x05]);
    }
    let depth = depth + u32::from(shared.is_some());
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
    b.local(FRAME);
    b.memarg(0x29, 3, frame_offset::SCRATCH);
    b.set(LOADED);
    if shared.is_some() { b.op(0x0b); }
    let depth = depth - u32::from(shared.is_some());
    b.credit();
    b.local(LOADED);
    b.op(0xa7);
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
    offer: &crate::exec::stream::Offer, ran: u32,
    depth: u32, fallthrough: impl FnOnce(&mut Bytes, u32),
) {
    use super::INDEX;
    use crate::exec::stream::Bound;
    // A distance known here answers at once whether a look pays. The laps of
    // an unknown one are its own prediction: it asks after as many of them.
    let due = if matches!(offer.distance, Bound::Counter(..)) { 1 } else { offer.laps as i32 };
    b.local(ran);
    b.i32(1);
    b.op(0x6a);
    b.op(0x22);
    b.u(ran.into());
    b.i32(due);
    b.op(0x4e); // i32.ge_s
    b.0.extend([0x04, 0x40]);
    match offer.distance {
        Bound::Counter(width, hi, lo, step) => {
            b.value(hi, width);
            b.value(lo, width);
            b.op(0x7d);
            b.i64(u64::from(offer.laps).saturating_mul(step).min(i64::MAX as u64));
            b.op(0x59); // i64.ge_s
        }
        Bound::Scan(cost) => {
            b.credit();
            if bias != 0 { b.i32(bias as i32); b.op(0x6b); }
            b.i32((offer.laps * cost) as i32);
            b.op(0x4f);
        }
    }
    if suffix != 0 {
        b.credit();
        if bias != 0 { b.i32(bias as i32); b.op(0x6b); }
        b.i32(suffix as i32);
        b.0.extend([0x4b, 0x71]); // credit > suffix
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
    // The owner names the laps to run before the next look.
    b.i32(due);
    b.local(FRAME);
    b.memarg(0x28, 2, frame_offset::SCRATCH);
    b.i32(offer.laps as i32);
    b.op(0x6c);
    b.op(0x6b);
    b.set(ran);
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
    b.i32(0);
    b.set(ran);
    if let Some(batch) = b.1.batch { b.i32(0); b.set(batch.turns); }
    b.i32(suffix as i32);
    b.set(LEFT);
    b.op(0x0c);
    b.u(u64::from(depth) + 6); // branch, distance, paid, exhausted, loop
    b.op(0x0b);
    if let Some(batch) = b.1.batch { batch.retain(b, bias + suffix); }
    fallthrough(b, 1);
    b.0.extend([0x0b; 3]);
}

// A transfer has one of three effects. Positive tags 1..3 suspend
// a caller, negative tags try to return, and TAIL replaces the frame.
pub(super) const TAIL: i32 = 4;
const RETURNED: i32 = 0xffff;
const MAX_DEPTH: i32 = 32;

#[derive(Clone, Copy)]
pub(super) struct Continuation {
    kind: i32,
    operation: u32,
    pc: u64,
    selector: u64,
}

impl Continuation {
    /// A call within one privilege keeps the ticket of its caller.
    pub(super) fn near(&self) -> bool { self.kind == 1 }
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
        let pc = op.pc.wrapping_add(u64::from(op.rule.length));
        if plan.operations[j as usize].pc != pc { return None; }
        Some(Continuation { kind, operation: j, pc, selector: self.selector(j as usize)? })
    }

    /// Call the link function where a near call stands and go on behind it.
    /// Everything falls back to the common exit, whose dispatcher finds
    /// the same continuation through its selector.
    pub(super) fn resume(&self, b: &mut Bytes, site: Continuation, i: usize, prefix: super::Prefix<'_>,
        depth: u32, words: bool) {
        let (Some((read, written)), Some((flag, resolve))) = (b.1.masks, b.1.tail) else { return };
        if !site.near() { return; }
        // A call is not transparent to a delayed status: none is pending.
        if let Some(batch) = b.1.batch {
            // Hand back the prepaid turns, as the common exit does.
            b.credit();
            b.set(LEFT);
            b.i32(0);
            b.set(batch.turns);
        }
        for r in REGS..=FLAGS {
            if written & (1 << r) != 0 { store(b, CPU, if r == FLAGS { FLAG_OFFSET } else { (r - REGS) * 8 }, r); }
        }
        store(b, CPU, PC_OFFSET, PC);
        store(b, FRAME, frame_offset::LAST_PC, LAST);
        for local in [FRAME, LEFT, GRANT, flag, PC] { b.local(local); }
        b.op(0x10);
        b.u(resolve + LINK);
        b.op(0x22);
        b.u(super::INDEX.into());
        b.i32(RESUME);
        b.op(0x47);
        b.likely(false);
        b.0.extend([0x04, 0x40]);
        b.local(super::INDEX);
        b.i32(MISSED);
        b.0.extend([0x47, 0x04, 0x40]);
        b.local(super::INDEX);
        b.0.extend([0x0f, 0x0b]);
        b.i32(TAIL);
        b.set(flag);
        b.op(0x0c);
        b.u(u64::from(depth) + 3);
        b.op(0x0b);
        b.local(FRAME);
        b.memarg(0x28, 2, frame_offset::DST);
        b.op(0x22);
        b.u(GRANT.into());
        b.set(LEFT);
        forget(b);
        b.i64(0);
        b.set(LAST);
        for r in REGS..=FLAGS {
            if (read | written) & (1 << r) != 0 {
                b.load(if r == FLAGS { FLAG_OFFSET } else { (r - REGS) * 8 });
                // Not a write of the region: the callee stored it.
                b.op(0x21);
                b.u(r.into());
            }
        }
        if words { super::words::enter(b); }
        let j = site.operation as usize;
        let rank = self.rank[j] as usize;
        self.resume_credit(b, j, prefix, depth + 1);
        if rank > i {
            b.op(0x0c);
            b.u((rank - i) as u64 + u64::from(self.repeats[i]) + u64::from(depth - self.depth(i)));
        } else {
            b.i32(self.selectors[j] as i32);
            b.set(super::INDEX);
            b.op(0x0c);
            b.u(u64::from(depth) + 1);
        }
    }

    /// The packed entry of an operation: its layout offset and selector.
    fn selector(&self, j: usize) -> Option<u64> {
        if self.selectors[j] == u32::MAX || !self.enters[j] { return None; }
        Some((self.starts[self.rank[j] as usize] as u64) << 16 | u64::from(self.selectors[j]))
    }

    /// Note where a call returns to when its callee runs inside this
    /// region. If the callee then leaves through another region, the exit
    /// suspends this one like any caller.
    pub(super) fn inline(&self, b: &mut Bytes, op: &crate::jit::region::Operation, plan: &crate::jit::region::Plan) {
        use crate::{jit::region::Target, arch::x86::decode::Instruction::*};
        let Some(inlined) = b.1.inlined else { return };
        if !matches!(op.rule.instruction, Call(_) | Indirect(true, _)) || !matches!(op.taken, Target::Inside(_)) { return; }
        let pc = op.pc.wrapping_add(u64::from(op.rule.length));
        let site = plan.operations.iter().position(|o| o.pc == pc).and_then(|j| self.selector(j));
        // The displacement of the return address above its packed entry.
        // Zero is no site.
        let site = site.and_then(|selector| {
            let distance = i32::try_from(pc.wrapping_sub(plan.entry) as i64).ok()?;
            Some((distance as u32 as u64) << 32 | selector)
        }).unwrap_or(0);
        b.1.suspends |= site != 0;
        b.i64(site);
        b.set(inlined);
    }
}

impl Bytes {
    pub(super) fn control_transfer(&mut self, ins: crate::arch::x86::decode::Instruction, call: Option<Continuation>, base: u64) {
        use crate::arch::x86::decode::{Instruction::*, System as S};
        let Some((flag, _)) = self.1.tail else { return };
        let tag = if let Some(site) = call {
            // The link function keeps these while the callee runs.
            use frame_offset::CALLER;
            self.1.suspends = true;
            self.local(FRAME);
            self.location(site.pc, base);
            self.memarg(0x37, 3, CALLER);
            if !site.near() { store(self, FRAME, CALLER + 8, super::CARRY); }
            // A call that goes on in place needs no packed entry.
            if (self.1.masks.is_none() || !site.near()) && let Some(again) = self.1.again {
                self.i64(site.selector);
                self.set(again);
            }
            site.kind
        } else {
            match ins {
                Return(_) => -1,
                System(S::Sysret) => -2,
                System(S::InterruptReturn) => -3,
                _ => TAIL,
            }
        };
        self.i32(tag);
        self.set(flag);
    }
}

/// Hand a real edge to the shared link function; other exits fall through.
fn transfer(b: &mut Bytes, flag: u32, resolve: u64) {
    b.local(flag);
    b.likely(true);
    b.0.extend([0x04, 0x40]);
    for local in [FRAME, LEFT, GRANT, flag, PC] { b.local(local); }
    b.op(0x12); // return_call
    b.u(resolve + LINK);
    b.op(0x0b);
}

/// A call keeps its caller on the native stack. When the matching return
/// comes back under the same ticket, the caller starts over in place: the
/// frame then holds what a new entry finds there.
fn suspend(b: &mut Bytes, flag: u32, resolve: u64) {
    if let Some(inlined) = b.1.inlined {
        // An exit in the middle of an inlined callee.
        b.local(flag);
        b.i32(TAIL);
        b.op(0x46);
        b.local(inlined);
        b.i64(0);
        b.0.extend([0x52, 0x71, 0x04, 0x40]);
        use frame_offset::CALLER;
        b.local(FRAME);
        b.local(super::START);
        b.local(inlined);
        b.i64(32);
        b.0.extend([0x87, 0x7c]);
        b.memarg(0x37, 3, CALLER);
        b.local(inlined);
        b.i64(u32::MAX.into());
        b.op(0x83);
        b.set(b.1.again.unwrap());
        b.i64(0);
        b.set(inlined);
        b.i32(1);
        b.set(flag);
        b.op(0x0b);
    }
    b.local(flag);
    b.i32(1);
    b.op(0x6b);
    b.i32(TAIL - 1);
    b.0.extend([0x49, 0x04, 0x40]); // flag - 1 <u TAIL - 1
    for local in [FRAME, LEFT, GRANT, flag, PC] { b.local(local); }
    b.op(0x10);
    b.u(resolve + LINK);
    b.op(0x22);
    b.u(super::INDEX.into());
    b.i32(RESUME);
    b.op(0x47);
    b.likely(false);
    b.0.extend([0x04, 0x40]);
    b.local(super::INDEX);
    b.i32(MISSED);
    b.0.extend([0x47, 0x04, 0x40]);
    b.local(super::INDEX);
    b.0.extend([0x0f, 0x0b]);
    // Nothing was suspended: leave like any other exit.
    b.i32(TAIL);
    b.set(flag);
    b.0.extend([0x0c, 1, 0x0b]);
    b.local(FRAME);
    b.memarg(0x28, 2, frame_offset::DST);
    b.set(GRANT);
    store(b, FRAME, frame_offset::SCRATCH, b.1.again.unwrap());
    store(b, FRAME, frame_offset::LAST_PC, super::START);
    forget(b);
    b.0.extend([0x0c, 1, 0x0b]);
}

/// Everything cached from memory is void after a callee.
fn forget(b: &mut Bytes) {
    let (extra, wide) = b.1.extra;
    for i in 0..extra {
        if b.1.inlined == Some(LAST + 1 + i) { continue; } // still inside that callee
        // No group reaches past an entry.
        if (b.1.pointers..b.1.pointers + super::shared::SLOTS).contains(&(LAST + 1 + i)) { continue; }
        if wide >> i & 1 != 0 { b.i64(0); } else { b.i32(0); }
        b.set(LAST + 1 + i);
    }
}

/// Whether a call that found no compiled target returned to its region.
/// Only a suspended caller counts against the nesting bound, so a region
/// must not wait on the native stack for anything else.
const MISSED: i32 = -2;
/// The largest grant: no paid count can equal RESUME or MISSED.
pub(crate) const MAX_GRANT: u32 = MISSED as u32 - 1;

/// What the link function returns to a caller that has to resume. No run
/// pays this many units.
const RESUME: i32 = -1;

/// The link function stands two after the target import, behind the region.
pub(super) const LINK: u64 = 2;

/// Only a real edge with budget left reaches a successor. An immutable
/// owner ticket covers publication and both executable epochs. On a hit
/// there is no callback, search, permission walk or native stack growth.
/// Every region of a module ends in this one function, so its code stays
/// in the instruction cache while the regions come and go.
/// (frame, left, grant, flag, pc) -> units paid by the last binding
pub(super) fn link(resolve: u64) -> Bytes {
    use crate::exec::blocks::{Resolution as R, SLOT_BITS, SLOT_MASK, frame_offset as f};
    const FLAG: u32 = 3;
    const PC: u32 = 4;
    const LEFT: u32 = 1;
    const GRANT: u32 = 2;
    const TICKET: u32 = 5;
    const EXPECTED: u32 = 6;
    const VERSION: u32 = 7;
    const CALLER: u32 = 8; // the return address and its ticket
    const BINDING: u32 = 10; // destination version and entry ID
    const INDEX: u32 = 11;
    const TOKEN: u32 = 12;
    const CALLEE: u32 = 13;
    let mut out = Bytes::default();
    let b = &mut out;
    b.0.extend([2, 6, 0x7e, 3, 0x7f]);
    let load = |b: &mut Bytes, base, field, wide| {
        b.local(base);
        b.memarg(if wide { 0x29 } else { 0x28 }, if wide { 3 } else { 2 }, field as u32);
    };
    let paid = |b: &mut Bytes| {
        b.local(GRANT);
        b.local(LEFT);
        b.op(0x6b);
    };
    b.0.extend([0x02, 0x40]);
    b.local(LEFT);
    b.op(0x45);
    b.likely(false);
    b.reject();
    load(b, FRAME, f::TICKET as usize, true);
    b.op(0x22);
    b.u(TICKET.into());
    b.op(0x50); // i64.eqz
    b.likely(false);
    b.reject();

    // Only unwind a matching class of return. An unpaired RET in
    // a kernel, for example, still uses normal tail resolution.
    b.local(FLAG);
    b.i32(0);
    b.0.extend([0x48, 0x04, 0x40]); // i32.lt_s, the tags of returns
    b.local(FRAME);
    b.memarg(0x2f, 1, f::CONTINUATION);
    b.i32(3);
    b.op(0x71);
    b.local(FLAG);
    b.0.extend([0x6a, 0xad]); // zero only for the expected return class
    load(b, FRAME, f::EXPECTED_PC as usize, true);
    b.local(PC);
    b.0.extend([0x85, 0x84, 0x50, 0x04, 0x40]); // matching class and full PC
    b.local(FRAME);
    b.i32(RETURNED);
    b.memarg(0x3b, 1, f::CONTINUATION);
    b.local(FRAME);
    b.local(LEFT);
    b.memarg(0x36, 2, f::DST);
    b.0.extend([0x0c, 2, 0x0b, 0x0b]); // return this binding's charge

    // Keep the common hit outside a retry loop. Only a missing target
    // followed by a successful prepared step needs a second lookup.
    b.0.extend([0x02, 0x40]); // ready
    // Fold the stride into Code::link_slot. The two shifts can run
    // independently and only the slow path needs the slot number.
    const SHIFT: u32 = size_of::<R>().ilog2();
    const {
        assert!(size_of::<R>().is_power_of_two());
        assert!(SHIFT <= SLOT_BITS && 2 * SLOT_BITS <= 32);
    }
    load(b, FRAME, f::SLOTS as usize, false);
    b.local(PC);
    b.op(0xa7);
    b.i32(SHIFT as i32);
    b.op(0x74);
    b.local(PC);
    b.op(0xa7);
    b.i32((SLOT_BITS - SHIFT) as i32);
    b.0.extend([0x76, 0x73]); // shr_u, xor
    b.i32((SLOT_MASK << SHIFT) as i32);
    b.0.extend([0x71, 0x6a]); // mask the byte offset, add the table base
    b.set(INDEX);
    // Subtract from the loaded operands so V8 can use each load once.
    // Wrapping differences are zero exactly on full 64-bit equality.
    load(b, INDEX, offset_of!(R, pc), true);
    b.local(PC);
    b.op(0x7d);
    load(b, INDEX, offset_of!(R, ticket), true);
    b.local(TICKET);
    b.0.extend([0x7d, 0x84, 0x50]); // sub, or, i64.eqz
    b.0.extend([0x04, 0x40]);
    // The low word alone determines validity. A miss can have a nonzero ID.
    load(b, INDEX, offset_of!(R, version), true);
    b.op(0x22);
    b.u(BINDING.into());
    b.0.extend([0xa7, 0x0d, 1]); // positive hit
    // A hit with no version is a known missing PC. The owner can
    // enter the precise instruction without a second binding search.
    b.local(FRAME);
    b.i32(1);
    b.memarg(0x3a, 0, f::MISSING);
    b.op(0x05);
    // Recover the slot before the owner can change the active table.
    b.local(FRAME);
    b.local(INDEX);
    load(b, FRAME, f::SLOTS as usize, false);
    b.op(0x6b);
    b.i32(SHIFT as i32);
    b.op(0x76);
    b.op(0x10);
    b.u(resolve);
    b.0.extend([0x04, 0x40]);
    load(b, INDEX, offset_of!(R, version), true);
    b.set(BINDING);
    b.0.extend([0x0c, 2, 0x0b, 0x0b]); // newly resolved, else use the same missing policy
    b.local(FLAG);
    b.i32(1);
    b.op(0x6b);
    b.i32(TAIL - 1);
    b.0.extend([0x49, 0x04, 0x40]); // a call
    b.i32(MISSED);
    b.0.extend([0x0f, 0x0b]);
    b.local(FRAME);
    b.local(LEFT);
    b.memarg(0x36, 2, f::DST);
    b.local(FRAME);
    b.i32(crate::exec::blocks::NO_LINK as i32);
    b.op(0x10);
    b.u(resolve);
    b.0.extend([0x45, 0x0d, 1]); // no checked step: exit grant
    // Retry with the actual destination and remaining budget. Keep the
    // original grant so the last binding pays for the entire prefix.
    // The entry checks LEFT and the live ticket again without nesting.
    b.local(FRAME);
    load(b, FRAME, f::DST as usize, false);
    b.local(GRANT);
    b.i32(TAIL);
    load(b, FRAME, f::CPU as usize, false);
    b.memarg(0x29, 3, PC_OFFSET);
    b.op(0x12); // return_call
    b.u(resolve + LINK);
    b.op(0x0b); // ready

    // A call suspends its caller here, unless too many already wait.
    b.local(FLAG);
    b.i32(TAIL);
    b.0.extend([0x49, 0x04, 0x40]); // positive tags below TAIL
    b.local(FRAME);
    b.memarg(0x2f, 1, f::CONTINUATION);
    b.op(0x22);
    b.u(TOKEN.into());
    b.i32(MAX_DEPTH * 4);
    b.op(0x4f);
    b.likely(false);
    b.0.extend([0x0d, 1]);
    load(b, FRAME, f::VERSION as usize, true); // adjacent version pointer and entry ID
    b.set(VERSION);
    b.op(0x0b);
    b.local(FRAME);
    load(b, FRAME, f::LAST_PC as usize, true);
    b.memarg(0x37, 3, f::PRIOR);
    b.local(FRAME);
    load(b, FRAME, f::PAID as usize, false);
    paid(b);
    b.op(0x6a);
    b.memarg(0x36, 2, f::PAID);
    const { assert!(offset_of!(R, id) == offset_of!(R, version) + 4 && f::ENTRY == f::VERSION + 4) };
    b.local(FRAME);
    b.local(BINDING);
    b.memarg(0x37, 2, f::VERSION);
    // A suspended caller resumes in place. Only the outgoing indirect
    // call needs its callee's table slot.
    load(b, INDEX, offset_of!(R, function), false);
    b.set(CALLEE);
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

    b.local(FLAG);
    b.i32(TAIL);
    b.0.extend([0x49, 0x04, 0x40]);
    // Keep the immutable binding and the parent token in Wasm locals.
    load(b, FRAME, f::CALLER as usize, true);
    b.set(CALLER);
    // A privilege transition has already changed the ticket.
    load(b, FRAME, f::CALLER as usize + 8, true);
    b.local(TICKET);
    b.local(FLAG);
    b.i32(1);
    b.0.extend([0x47, 0x1b]); // select
    b.set(CALLER + 1);
    b.local(FRAME);
    b.local(TOKEN);
    b.i32(!3);
    b.op(0x71);
    b.i32(4);
    b.op(0x6a);
    b.local(FLAG);
    b.op(0x72);
    b.memarg(0x3b, 1, f::CONTINUATION);
    load(b, FRAME, f::EXPECTED_PC as usize, true);
    b.set(EXPECTED);
    b.local(FRAME);
    b.local(CALLER);
    b.memarg(0x37, 3, f::EXPECTED_PC);
    b.local(FRAME);
    b.local(LEFT);
    b.local(CALLEE);
    b.0.extend([0x11, 0, 0]); // call_indirect
    b.set(INDEX);
    // A cut, a changed destination or a different execution identity
    // unwinds all predictions. The guest state is already precise.
    b.local(FRAME);
    b.memarg(0x2f, 1, f::CONTINUATION);
    b.i32(RETURNED);
    b.0.extend([0x73, 0xad]); // widen the token mismatch
    b.local(FRAME);
    b.local(EXPECTED);
    b.memarg(0x37, 3, f::EXPECTED_PC);
    load(b, FRAME, f::TICKET as usize, true);
    b.local(CALLER + 1);
    b.0.extend([0x85, 0x84, 0x50, 0x45]); // either token or ticket differs
    b.likely(false);
    b.0.extend([0x04, 0x40]);
    b.local(FRAME);
    b.i32(0);
    b.memarg(0x3b, 1, f::CONTINUATION);
    b.local(INDEX);
    b.0.extend([0x0f, 0x0b]);
    b.local(FRAME);
    b.local(TOKEN);
    b.memarg(0x3b, 1, f::CONTINUATION);
    // Charge the last binding exactly once and re-enter at the
    // known selector with the actual, possibly modified registers.
    b.local(FRAME);
    load(b, FRAME, f::PAID as usize, false);
    b.local(INDEX);
    b.op(0x6a);
    b.memarg(0x36, 2, f::PAID);
    b.local(FRAME);
    load(b, FRAME, f::LAST_PC as usize, true);
    b.memarg(0x37, 3, f::PRIOR);
    b.local(FRAME);
    b.local(VERSION);
    b.memarg(0x37, 2, f::VERSION);
    b.i32(RESUME);
    b.0.extend([0x0f, 0x0b]); // return, end if
    b.local(FRAME);
    b.local(LEFT);
    b.local(CALLEE);
    b.0.extend([0x13, 0, 0, 0x0b]); // return_call_indirect (frame, left) -> i32
    paid(b);
    b.op(0x0b);
    out
}
