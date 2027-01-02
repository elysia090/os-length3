//! The frame compiled code runs on, and the engine functions it calls:
//! successor lookup, checked reads, effects and span kernels.
use super::*;

#[repr(C)]
pub(super) struct CallFrame<'a> {
    pub(super) cpu: *mut Cpu,
    pub(super) memory: *mut Memory,
    pub(super) scratch: u64,
    pub(super) last_pc: u64,
    pub(super) index: *mut SpanIndex,
    pub(super) dst: u32,
    pub(super) next: u64,
    pub(super) words: crate::mem::pages::WordView,
    pub(super) stack_transfer: bool,
    // One-based continuation. Labelled graphs use their selector table,
    // unlabelled plans use the operation ordinal directly.
    pub(super) short: u16,
    // Each transfer selects the next authorized executable version.
    pub(super) version: &'a BoundSpan,
    pub(super) chain: Chain<'a>,
    pub(super) repeat_flags: &'a mut Option<(u64, u64)>,
    pub(super) unretired: u32,
    pub(super) environment: *mut crate::exec::Environment,
    pub(super) link: Option<&'a mut crate::exec::Linked>,
    pub(super) fault: Option<crate::exec::Stop>,
    pub(super) single_mapping: bool,
    // The run ended with an IRETQ that restored RF for its target.
    pub(super) resumed: bool,
    // Where a sampled transfer entered which binding. A resumed caller is
    // not that binding: its evidence belongs to its own entry.
    pub(super) entered: (u64, *const BoundSpan),
}

/// A grant borrows its window. Nothing can publish, move or retire a
/// binding until it returns. Keep the prefix and the last actual edge
/// even when the following binding refuses its very first operation.
#[repr(C)]
pub(super) struct Chain<'a> {
    pub(super) id: u32,
    pub(super) paid: u32,
    pub(super) last: u64,
    pub(super) ticket: u64,
    pub(super) slots: *const Cell<Resolution>,
    pub(super) window: &'a Code,
    pub(super) parked: &'a [Box<crate::exec::Window>],
    pub(super) end: u64,
    pub(super) checks: u64,
    pub(super) missing: bool,
    pub(super) interrupts_checked: bool,
    // Low two bits identify the expected return, upper bits bound nesting.
    // The saved labels and enclosing tokens live on the Wasm stack.
    pub(super) continuation: u16,
    pub(super) expected_pc: u64,
    // Expected return address and, for a privilege change, the old ticket.
    pub(super) caller: [u64; 2],
    pub(super) epochs: (u64, u64),
    pub(super) graph: &'a mut crate::jit::region::Graph,
    pub(super) hot: *mut crate::exec::profile::HotLoops,
    pub(super) assisted: u32,
    pub(super) retire_end: u64,
    pub(super) review: Option<(Option<u8>, crate::exec::profile::LoopReturn)>,
    pub(super) resolutions: u32,
}

impl<'a> Chain<'a> {
    /// The window whose links and ticket the run uses now: generated code
    /// moves to the owner's table when a transfer enters another window.
    pub(super) fn current(&self) -> &'a Code {
        if core::ptr::eq(self.window.recent.as_ptr(), self.slots) { return self.window; }
        self.parked.iter().filter_map(|w| w.code())
            .find(|c| core::ptr::eq(c.recent.as_ptr(), self.slots))
            .unwrap_or(self.window)
    }
}

pub(crate) const NO_LINK: u32 = u32::MAX;

/// A cold edge resolves its link. A negative link requests a borrowed
/// prefix with NO_LINK. A ready entry is usable for
/// *exactly* this publication and pair of executable epochs. The next
/// visit reads the same resolution directly from generated code.
#[unsafe(no_mangle)]
pub(super) unsafe extern "C" fn sods_region_target(frame: *mut CallFrame, slot: u32) -> u32 {
    let f = unsafe { &mut *frame };
    if slot == NO_LINK {
        return u32::from(f.chain.missing && f.advance_prepared());
    }
    f.chain.resolutions += 1;
    let (active, code) = (f.chain.window, f.chain.current());
    let pc = unsafe { (*f.cpu).pc };
    // The whole grant borrows the active window and the parked ones.
    // A foreign PC uses the same lookup and checks; its entry index
    // only has meaning in the owner's table.
    let target = code.owner(pc, f.chain.parked)
        .or_else(|| active.offset(pc).is_some().then_some(active))
        .and_then(|owner| {
            let start = if std::ptr::eq(owner, active) { active.resolve(pc) } else { owner.target(pc) };
            start.map(|start| (owner, start))
        });
    let cell = &code.recent[slot as usize];
    // An observation has no authority. A sample deliberately misses the
    // ticket comparison, then uses exactly the normal validation below.
    let ticket = if f.chain.ticket == returns::SAMPLE {
        let actual = code.ticket_at(&active.work, f.chain.epochs, unsafe { &*f.memory });
        if target.is_some() {
            let (at, version) = f.entered;
            let entry = if core::ptr::eq(version, f.version) { at } else { f.version.plan.entry };
            // The tree is built by the window that owns its root.
            code.owner(entry, f.chain.parked).unwrap_or(code).returns
                .observe(entry, f.last_pc, pc, active.returns.replay);
        }
        if code.returns.push((f.last_pc, pc), f.chain.paid) { f.chain.ticket = actual; }
        actual
    } else { f.chain.ticket };
    let Some((owner, (id, selector))) = target else {
        // A real absence is stable until publication. Never cache a
        // refused permission or an effect that must return to the owner.
        cell.set(Resolution {
            pc, publication: active.work.published(code.upper()) + 1, ticket,
            id: u32::MAX, ..Resolution::default()
        });
        f.chain.missing = true;
        return 0;
    };
    let (memory, index) = unsafe { (&*f.memory, &*f.index) };
    let entry = &owner.entries[id as usize];
    let next = if selector == 0 && let Some(trace) = entry.trace(index, memory, &mut f.chain.checks) {
        trace
    } else {
        let Some(v) = entry.version.as_ref() else { return 0 };
        if matches!(v.kernel, Some(SpanKernel::FloatTape(_)))
            || !v.authorized(index, memory, &mut f.chain.checks) { return 0; }
        v
    };
    f.entered = (pc, next);
    let link = Resolution {
        publication: active.work.published(owner.upper()) + 1,
        pc, selector: selector as u32, id, ticket,
        base: next.plan.entry,
        function: *next.function,
        version: core::ptr::from_ref(next) as u32,
        ..Resolution::default()
    };
    if std::ptr::eq(owner, code) {
        cell.set(link);
        return 1;
    }
    // A crossing link is checked by the source ticket. It stays valid only
    // if the source ticket expires whenever the owner's does: everywhere
    // but from upper-half code into a lower window, whose generation a new
    // lower root advances without touching the upper one.
    let lasting = !(code.upper() && !owner.upper());
    let ticket = if lasting { ticket } else { ONCE };
    if f.chain.ticket == returns::SAMPLE || owner.recent.is_empty() {
        // Stay in this table; a foreign entry ID has no meaning here.
        cell.set(Resolution { ticket, id: u32::MAX, ..link });
        return 1;
    }
    // Continue in the owner's table under the owner's ticket, which then
    // survives every change of the context that reached it.
    let owned = owner.ticket_at(&active.work, f.chain.epochs, unsafe { &*f.memory });
    owner.recent[slot as usize].set(Resolution { ticket: owned, ..link });
    cell.set(Resolution {
        ticket, next_ticket: owned, next_slots: owner.recent.as_ptr() as u32, ..link
    });
    f.chain.slots = owner.recent.as_ptr();
    f.chain.ticket = owned;
    1
}

impl CallFrame<'_> {
    /// A privilege transition knows its target before the transfer looks
    /// it up. Continue in the table of the window that owns the target,
    /// under that window's ticket: the link then depends only on the
    /// target's own context, not on the context that reached it.
    fn enter_owner(&mut self) {
        let ticket = self.chain.ticket;
        if ticket == 0 || ticket == returns::SAMPLE { return; }
        let (active, code, pc) = (self.chain.window, self.chain.current(), self.next);
        let Some(owner) = code.owner(pc, self.chain.parked)
            .or_else(|| active.offset(pc).is_some().then_some(active)) else { return };
        if std::ptr::eq(owner, code) || owner.recent.is_empty() { return; }
        self.chain.slots = owner.recent.as_ptr();
        self.chain.ticket = owner.ticket_at(&active.work, self.chain.epochs, unsafe { &*self.memory });
    }

    /// All committed writes invalidate the same cached translations. A
    /// change can cut the old plan while allowing a fresh transfer to the
    /// actual next PC. It never permits a jump inside the stale version.
    pub(super) fn committed(&mut self, index: &SpanIndex, memory: &Memory) -> u32 {
        let now = (index.code_epoch(), memory.code_epoch());
        // This version may have been checked most recently in another
        // reversible context. Compare with the actual borrowed grant.
        if now == self.chain.epochs { return 1; }
        self.chain.epochs = now;
        if self.chain.ticket != 0 {
            self.chain.ticket = self.chain.current().ticket_at(&self.chain.window.work, now, memory);
        }
        // The view also selects the grants of the current privilege.
        if self.link.is_none() { self.words = memory.word_view(now.1, index); }
        3
    }

    /// Run one sequential instruction as the interpreter does. The generated
    /// code has stored the registers it names.
    fn step(&mut self, op: &crate::jit::region::Operation, flags: u64) -> u32 {
        use crate::arch::x86::{decode::Instruction, step::Step};
        let (cpu, memory, index, hot, environment) = unsafe {
            (&mut *self.cpu, &mut *self.memory, &mut *self.index, &mut *self.chain.hot, &mut *self.environment)
        };
        cpu.flags = flags;
        let mut core = crate::exec::interp::Core { cpu, memory, index, hot, environment, static_process: self.single_mapping };
        let next = op.pc.wrapping_add(u64::from(op.rule.length));
        let result = match op.rule.instruction {
            Instruction::String { op, width, repeat: 0, narrow, segment } =>
                core.string_step(op, width, 0, narrow, segment).map(|_| ()),
            Instruction::X87(op) => core.step_x87(op, next),
            _ => match Step::new(op.pc, &op.rule).apply_prepared(&mut core, next) {
                Some(result) => result.map(|_| ()),
                None => return 0,
            },
        };
        if let Err(stop) = result {
            self.fault = Some(stop);
            return 0;
        }
        let (index, memory) = unsafe { (&*self.index, &*self.memory) };
        self.committed(index, memory)
    }

    /// On a negative link, borrow one checked prefix without leaving
    /// the generated dispatcher. No decoding, graph walk or publication.
    /// Only the next generated transfer chooses another target.
    pub(super) fn advance_prepared(&mut self) -> bool {
        use crate::{arch::x86::step::Step, jit::region::Stamp, exec::Environment};
        let (cpu, memory, index, hot, environment) = unsafe {
            (&mut *self.cpu, &mut *self.memory, &mut *self.index, &mut *self.chain.hot, &mut *self.environment)
        };
        let Environment::Guest(board) = environment else { return false };
        if !memory.has_word_pages() || self.dst == 0 || self.fault.is_some() { return false; }
        let Some(rows) = self.chain.graph.prepared(cpu.pc, index, memory, board, self.dst) else { return false };
        let stamp = Stamp::current(memory, index, cpu.pc);
        let mut core = crate::exec::interp::Core { cpu, memory, index, hot, environment, static_process: self.single_mapping };
        let mut done = 0;
        for row in rows {
            if row.pc != core.cpu.pc { break; }
            let Some(result) = row.step.apply_prepared(&mut core, row.next()) else { break };
            let dest = match result {
                Ok((pc, _)) => pc,
                Err(stop) => { self.fault = Some(stop); break; }
            };
            core.cpu.pc = dest;
            self.last_pc = row.pc;
            done += 1;
            // Use the actual arm and retirement count. Only a due review
            // needs the owner. An untaken backedge stays in this grant.
            if let Step::Branch { cc, target } = row.step
                && core.hot.observes(row.pc, target)
            {
                let remaining = self.dst - done + self.unretired;
                let retired = self.chain.retire_end.wrapping_sub(u64::from(remaining));
                if let Some(lap) = core.hot.observe_branch(row.pc, target, dest == target, retired)
                    && (lap.first || lap.review || lap.ordinary || lap.recurring || lap.evaluate_reached)
                {
                    self.chain.review = Some((cc, lap));
                    self.chain.ticket = 0;
                    break;
                }
            }
            if dest != row.next() || Stamp::current(core.memory, core.index, row.pc) != stamp { break; }
        }
        if done == 0 { return false; }
        self.dst -= done;
        self.chain.assisted += done;
        self.chain.missing = false;
        if self.fault.is_some() || stamp != Stamp::current(core.memory, core.index, self.last_pc)
            || core.cpu.flags & ((1 << 8) | (1 << 16) | (1 << 18)) != 0 {
            self.chain.ticket = 0;
        }
        true
    }

    /// Finish the last funded instructions of this binding with the ordinary
    /// actions. The ordinal is local to this call. Never fetch, learn a new
    /// edge, or follow a prediction past a changed target or generation.
    #[cold]
    pub(super) fn finish(&mut self, core: &mut crate::exec::interp::Core, count: u32) -> u32 {
        use crate::{arch::x86::step::Step, jit::region::{Stamp, Target}, arch::x86::decode::Instruction};
        let mut ordinal = usize::from(self.short - 1);
        let mut done = 0;
        let stamp = Stamp::current(core.memory, core.index, core.cpu.pc);
        while done < count {
            let op = &self.version.plan.operations[ordinal];
            if core.cpu.pc != op.pc { break; }
            let ins = op.rule.instruction;
            let next = op.pc.wrapping_add(u64::from(op.rule.length));
            let action = Step::new(op.pc, &op.rule);
            let Some(result) = action.apply_prepared(core, next) else { break };
            let (dest, other) = match result {
                Ok(pair) => pair,
                Err(fault) => {
                    self.fault = Some(fault);
                    break;
                }
            };
            core.cpu.pc = dest;
            self.last_pc = op.pc;
            done += 1;
            if matches!(ins, Instruction::Call(..) | Instruction::Return(..) | Instruction::Indirect(..)) {
                self.stack_transfer = true;
            }
            if stamp != Stamp::current(core.memory, core.index, op.pc) { break; }
            let edge = if other { op.fallthrough } else { op.taken };
            let Target::Inside(i) = edge else { break };
            ordinal = i as usize;
        }
        done
    }
}

/// The emitted region always addresses a wasm32 frame, even in native tests.
pub(crate) mod frame_offset {
    pub(crate) const CPU: u32 = 0;
    pub(crate) const MEMORY: u32 = 4;
    pub(crate) const SCRATCH: u32 = 8;
    pub(crate) const LAST_PC: u32 = 16;
    pub(crate) const DST: u32 = 28;
    pub(crate) const NEXT: u32 = 32;
    pub(crate) const WORDS: u32 = 40;
    pub(crate) const SHORT: u32 = 66;
    pub(crate) const STACK_TRANSFER: u32 = 64;
    pub(crate) const VERSION: u32 = 68;
    pub(crate) const ENTRY: u32 = 72;
    pub(crate) const PAID: u32 = 76;
    pub(crate) const PRIOR: u32 = 80;
    pub(crate) const TICKET: u32 = 88;
    pub(crate) const SLOTS: u32 = 96;
    pub(crate) const MISSING: u32 = 128;
    pub(crate) const CONTINUATION: u32 = 130;
    pub(crate) const EXPECTED_PC: u32 = 136;
    pub(crate) const CALLER: u32 = 144;
    pub(crate) const UNRETIRED: u32 = 228;
    pub(crate) const INTERRUPTS_CHECKED: u32 = 129;
    pub(crate) const END: u32 = 112;

    // The generated code addresses the frame with 32-bit Wasm pointers.
    #[cfg(target_arch = "wasm32")]
    const _: () = {
        use super::CallFrame;
        use core::mem::offset_of;
        assert!(offset_of!(CallFrame, cpu) == CPU as usize);
        assert!(offset_of!(CallFrame, memory) == MEMORY as usize);
        assert!(offset_of!(CallFrame, scratch) == SCRATCH as usize);
        assert!(offset_of!(CallFrame, dst) == DST as usize);
        assert!(offset_of!(CallFrame, next) == NEXT as usize);
        assert!(offset_of!(CallFrame, words) == WORDS as usize);
        assert!(offset_of!(CallFrame, short) == SHORT as usize);
        assert!(offset_of!(CallFrame, stack_transfer) == STACK_TRANSFER as usize);
        assert!(offset_of!(CallFrame, last_pc) == LAST_PC as usize);
        assert!(offset_of!(CallFrame, version) == VERSION as usize);
        assert!(offset_of!(CallFrame, chain.id) == ENTRY as usize);
        assert!(offset_of!(CallFrame, chain.paid) == PAID as usize);
        assert!(offset_of!(CallFrame, chain.last) == PRIOR as usize);
        assert!(offset_of!(CallFrame, chain.ticket) == TICKET as usize);
        assert!(offset_of!(CallFrame, chain.slots) == SLOTS as usize);
        assert!(offset_of!(CallFrame, chain.missing) == MISSING as usize);
        assert!(offset_of!(CallFrame, chain.interrupts_checked) == INTERRUPTS_CHECKED as usize);
        assert!(offset_of!(CallFrame, chain.end) == END as usize);
        assert!(offset_of!(CallFrame, chain.continuation) == CONTINUATION as usize);
        assert!(offset_of!(CallFrame, chain.expected_pc) == EXPECTED_PC as usize);
        assert!(offset_of!(CallFrame, chain.caller) == CALLER as usize);
        assert!(offset_of!(CallFrame, unretired) == UNRETIRED as usize);
    };
}

/// The generated module calls this Wasm export directly, not through a JS guest
/// semantics callback. A failure deoptimizes before the attempted load; resident
/// execution reports the precise fault using the same memory implementation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sods_region_read(
    memory: *mut Memory,
    address: u64,
    length: u32,
    out: *mut u64,
) -> u32 {
    if memory.is_null() || out.is_null() || length > 8 {
        return 0;
    }
    let memory = unsafe { &*memory };
    match memory.read(address, length as usize) {
        Ok(value) => {
            memory.grant_load(address);
            unsafe { *out = value };
            1
        }
        Err(_) => 0,
    }
}
/// Opt-in success value 2 promises stable RAM only until this generated call
/// returns, subject to the emitter's no-store, invariant-address proof. The
/// ordinary export retains its 0/1 ABI for old code and for direct consumers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sods_region_scoped_read(
    memory: *mut Memory, address: u64, length: u32, out: *mut u64,
) -> u32 {
    let success = unsafe { sods_region_read(memory, address, length, out) };
    if success != 0 && unsafe { &*memory }.local_read_scope() { 2 } else { success }
}
/// Execute one operation of this immutable plan without leaving the
/// generated grant. Registers and flags stay local except the explicit
/// operands. A committed store that revokes code ends the current grant.
#[unsafe(no_mangle)]
pub(super) unsafe extern "C" fn sods_region_effect(
    frame: *mut CallFrame, ordinal: u32, a: u64, b: u64, flags: u64,
) -> u32 {
    use crate::arch::x86::decode::Instruction;
    let frame = unsafe { &mut *frame };
    let version = frame.version;
    let Some(op) = version.plan.operations.get(ordinal as usize) else { return 0 };
    match op.rule.instruction {
        ins @ Instruction::String { repeat: 1.., .. } => {
            // The transfer gets the actual credit, including the slot
            // reserved for this operation. Keep the prepaid suffix only
            // when it still fits after the variable cost is known.
            if frame.chain.ticket == 0 { return 0; }
            let (cpu, memory, index) = unsafe { (&mut *frame.cpu, &mut *frame.memory, &mut *frame.index) };
            cpu.flags = flags;
            cpu.pc = op.pc;
            let next = op.pc.wrapping_add(u64::from(op.rule.length));
            let mut stream = crate::exec::interp::Repetition {
                cpu, memory, index, static_process: frame.single_mapping, repeat_flags: frame.repeat_flags,
            };
            let Ok(paid) = stream.run(ins, a as u32, next, true) else { return 0 };
            let complete = cpu.pc == next;
            let extra = paid - u32::from(complete);
            frame.unretired += extra;
            frame.scratch = u64::from(extra);
            let state = frame.committed(index, memory);
            if !complete { return 3; } // Resume at the same instruction.
            if state != 1 || a - u64::from(paid) < b { return 2; }
            return 1;
        }
        Instruction::Branch(..) | Instruction::Jump(_) => {
            let tail = ordinal as usize;
            let plan = &version.plan;
            // How many times the offered laps to run before the next look.
            frame.scratch = 1;
            if version.repeats.owes(tail) { return 0; }
            let Some(lap) = version.repeats.get(plan, tail) else { return 0 };
            let (cpu, memory, index) = unsafe { (&mut *frame.cpu, &mut *frame.memory, &mut *frame.index) };
            cpu.flags = flags;
            let Some((paid, last, next)) =
                lap.apply(plan, tail, cpu, memory, index, frame.single_mapping, a as u32, b) else {
                    frame.chain.window.wanted.set(lap.wanted());
                    version.repeats.settle(tail, 0);
                    return 0;
                };
            frame.committed(index, memory);
            if let crate::exec::stream::Lap::Whole(whole) = lap && whole.wanted() != 0 {
                frame.chain.window.wanted.set(whole.wanted());
            }
            let worth = version.repeats.settle(tail, paid);
            if paid == a as u32 {
                frame.scratch = last;
                frame.next = next;
            } else {
                frame.scratch = u64::from(!worth);
            }
            return paid;
        }
        ins if ins.vector_address().is_some() => {
            let (cpu, memory, index) = unsafe { (&mut *frame.cpu, &mut *frame.memory, &mut *frame.index) };
            if let Err(fault) = ins.vector_memory(cpu, memory, index, a) {
                frame.fault = Some(fault);
                return 0;
            }
            return frame.committed(index, memory);
        }
        Instruction::Syscall => {
            let crate::exec::Environment::Guest(board) = (unsafe { &mut *frame.environment }) else { return 0 };
            let (pc, next) = match board.enter_kernel(flags) {
                Ok(pair) => pair,
                Err(fault) => { frame.fault = Some(fault); return 0; }
            };
            frame.next = pc;
            frame.scratch = a;
            unsafe { (*frame.cpu).flags = next; }
            frame.committed(unsafe { &*frame.index }, unsafe { &*frame.memory });
            if (flags ^ next) & ((1 << 8) | (1 << 16) | (1 << 18)) != 0 {
                frame.chain.ticket = 0;
            }
            frame.enter_owner();
            return 2;
        }
        Instruction::System(control) => {
            use crate::arch::x86::decode::System;
            let crate::exec::Environment::Guest(board) = (unsafe { &mut *frame.environment }) else { return 0 };
            let now = frame.chain.end.wrapping_sub(a);
            let result = match control {
                System::Sysret => board.sysret(a, b).map(|(pc, flags)| {
                    frame.next = pc;
                    (0, flags)
                }),
                System::Breakpoint => {
                    let (memory, index) = unsafe { (&mut *frame.memory, &mut *frame.index) };
                    board.enter_gate(memory, index, 3, None, (a, b, flags)).map(|(sp, pc, flags)| {
                        frame.next = pc;
                        (sp, flags)
                    })
                }
                System::InterruptReturn => {
                    let (memory, index) = unsafe { (&mut *frame.memory, &mut *frame.index) };
                    board.interrupt_return(memory, index, a).map(|(pc, sp, flags)| {
                        frame.next = pc;
                        frame.resumed = flags & (1 << 16) != 0;
                        (sp, flags)
                    })
                }
                System::Interrupt(true) => board.enable_interrupts(flags, now).map(|f| (0, f)),
                System::SwapGs => board.swap_gs(unsafe { &mut *frame.cpu }).map(|()| (0, flags)),
                System::FxState(restore, _) => {
                    let (cpu, memory, index) = unsafe { (&mut *frame.cpu, &mut *frame.memory, &mut *frame.index) };
                    board.fx_state(cpu, memory, index, a, restore).map(|()| (0, flags))
                }
                System::CpuId => {
                    unsafe { &mut *frame.cpu }.identify(a as u32, true);
                    Ok((0, flags))
                }
                System::Msr(write) => board.msr(unsafe { &mut *frame.cpu }, a as u32, write, b)
                    .map(|value| (value, flags)),
                System::Tsc => Ok((now, flags)),
                System::Control(false, 2, _) => if board.user() { Err(crate::exec::Stop::GeneralProtection) }
                    else { Ok((unsafe { (*frame.cpu).cr2 }, flags)) },
                _ => board.control_value(control, unsafe { &*frame.memory }, a, flags),
            };
            match result {
                Ok((value, next)) => {
                    frame.scratch = value;
                    unsafe { (*frame.cpu).flags = next; }
                    // Masking cannot shorten the grant. Restoring IF inside
                    // the same checked interval keeps its original deadline.
                    // A grant that began masked still needs its first poll.
                    let enable = next & !flags & 512 != 0;
                    if enable && !frame.chain.interrupts_checked
                        && matches!(control, System::Sysret | System::InterruptReturn)
                    {
                        let now = frame.chain.end.wrapping_sub(u64::from(frame.dst));
                        frame.chain.interrupts_checked = board.check_unmask(now, frame.dst);
                    }
                    // STI receives the credit after itself.
                    if enable && !frame.chain.interrupts_checked && control == System::Interrupt(true) {
                        frame.chain.interrupts_checked = board.check_unmask(now, a as u32);
                    }
                    if enable && !frame.chain.interrupts_checked
                        || (next ^ flags) & ((1 << 8) | (1 << 16) | (1 << 18)) != 0
                    {
                        frame.chain.ticket = 0;
                        return 2;
                    }
                    if matches!(control, System::Breakpoint | System::InterruptReturn | System::Sysret | System::Msr(true) | System::Control(true, ..) | System::VerifySegment(..) | System::FxState(false, _)) {
                        let state = frame.committed(unsafe { &*frame.index }, unsafe { &*frame.memory });
                        if !matches!(control, System::Breakpoint | System::InterruptReturn | System::Sysret) { return state; }
                        frame.enter_owner();
                        return 2;
                    }
                }
                Err(fault) => { frame.fault = Some(fault); return 0; }
            }
        }
        ins @ (Instruction::Call(_) | Instruction::Return(_) | Instruction::Indirect(..)) => {
            let memory = unsafe { &mut *frame.memory };
            let index = unsafe { &mut *frame.index };
            let next = op.pc.wrapping_add(u64::from(op.rule.length));
            let pair = memory.stack_control(ins, next, a, b, crate::arch::x86::decode::Width::Qword, index);
            let (sp, target) = match pair {
                Ok(pair) => pair,
                Err(fault) => { frame.fault = Some(crate::exec::Stop::Fault(fault)); return 0; }
            };
            frame.scratch = sp;
            frame.next = target;
            frame.stack_transfer = true;
            // Only a clean target mismatch may stay inside this plan.
            if frame.committed(index, memory) != 1 { return 3; }
            if !matches!(op.taken, crate::jit::region::Target::Inside(i)
                    if version.plan.operations[i as usize].pc == target)
            {
                return 2;
            }
        }
        Instruction::Divide(signed, w, _) => {
            // The final input carries DX. DIV preserves our incoming flags.
            let Some((q, r)) = Cpu::divide(signed, w, a, flags, b) else {
                frame.fault = Some(crate::exec::Stop::DivideError);
                return 0;
            };
            frame.scratch = q;
            frame.next = r;
        }
        Instruction::WideMultiply(signed, w, _) => {
            let cpu = unsafe { &mut *frame.cpu };
            (frame.scratch, frame.next, cpu.flags) = Cpu::product(flags, signed, w, a, b);
        }
        ins => {
            let Some((w, _, _)) = crate::jit::word_store(ins) else { return frame.step(op, flags) };
            let memory = unsafe { &mut *frame.memory };
            let index = unsafe { &mut *frame.index };
            let stored = if let Some((update, ..)) = crate::ir::Update::memory(ins) {
                memory.update(update, w, a, b, frame.scratch, flags, index).map(|(old, flags)| {
                    if update.exchanges() { frame.scratch = old; }
                    unsafe { (*frame.cpu).flags = flags; }
                })
            } else {
                let value = if matches!(ins, Instruction::PushFlags(_)) {
                    flags & crate::arch::x86::PUSHF_MASK
                } else { b };
                memory.write(a, (w.bits() / 8) as usize, value, index)
            };
            if let Err(fault) = stored {
                frame.fault = Some(crate::exec::Stop::Fault(fault));
                return 0;
            }
            return frame.committed(index, memory);
        }
    }
    1
}

/// Stable generated-code import: existing hosts link this same owner export.
/// A copy region instead enters its verified span runner through this same
/// type. Its bound plan, not a reserved guest address or an operand tag,
/// determines which meaning is valid for this frame.
/// A stack plan uses the original operand semantics and exact guest faults.
#[unsafe(no_mangle)]
pub(super) unsafe extern "C" fn sods_region_stack(frame: *mut CallFrame, first: u64, second: u64) -> u32 {
    let frame = unsafe { &mut *frame };
    if let Some(kernel) = frame.version.kernel {
        let Ok(budget) = u32::try_from(first) else { return 0 };
        if second != 0 {
            return 0;
        }
        return match kernel {
            SpanKernel::ByteCopy(shape) => byte_copy::execute(frame, budget, shape),
            SpanKernel::Words(shape) => word_loop::execute(frame, budget, shape),
            SpanKernel::FloatTape(_) => fp_tape::execute(frame, budget),
        };
    }
    let memory = unsafe { &mut *frame.memory };
    let index = unsafe { &mut *frame.index };
    match memory.stack_word(first, second, frame.single_mapping, index) {
        Ok(()) => frame.committed(index, memory),
        Err(fault) => {
            frame.fault = Some(crate::exec::Stop::Fault(fault));
            0
        }
    }
}
