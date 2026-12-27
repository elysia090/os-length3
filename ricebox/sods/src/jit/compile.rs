//! A plan becomes one module: a span kernel, or a region of blocks with
//! exact exits for every finite budget.
use super::*;
use crate::{
    arch::x86::ARITHMETIC,
    exec::stream::cells::count::Counted,
    jit::region::{Head, Plan, Target},
    arch::x86::decode::{Instruction, Operand, Register, Width},
};

pub(crate) fn owner_local_instruction(instruction: Instruction) -> bool {
    xmm_loop::decode(instruction).is_some() || fp_tape::Step::decode_scalar(instruction).is_some()
}

enum RegionPass {
    Complete(Vec<u8>),
    NeedsMasks(u32, u32),
}

impl Plan {
    // Estimate the work saved by an open grant. A memory operation
    // includes an address and a checked access. Never bill this estimate
    // to the guest. Only plans shorter than the threshold need a scan.
    pub(crate) fn worth_dispatch(&self) -> bool {
        // Heuristic score for an open fragment without a paid handoff.
        // A checked access adds address calculation and validation,
        // and a control transfer or repeat adds a next-PC decision.
        const START: usize = 1;
        const CHECKED_ACCESS: usize = START + 2;
        const TRANSFER: usize = CHECKED_ACCESS + 1;
        const MIN_WORK: usize = 11;
        self.operations.len() >= MIN_WORK || self.operations.iter().map(|o| {
            let op = o.rule.instruction;
            // A control transfer also resolves and checks the actual target.
            match owner_effect(op) {
                Some(Effect::StackControl | Effect::Control | Effect::Repeat | Effect::Step) => TRANSFER,
                Some(Effect::Store(..) | Effect::Vector(_)) => CHECKED_ACCESS,
                _ if memory_operand(op).is_some() => CHECKED_ACCESS,
                _ => START,
            }
        }).sum::<usize>() >= MIN_WORK
    }

    pub(super) fn starts_vector_tape(&self) -> bool {
        self.operations.iter()
            .find(|op| !matches!(op.rule.instruction, Instruction::Nop))
            .is_some_and(|op| owner_local_instruction(op.rule.instruction))
    }

    pub(crate) fn owner_local(&self) -> bool {
        self.starts_vector_tape() && (xmm_loop::closed(&self.operations)
            || fp_tape::Shape::recognize(&self.operations).is_some())
            || word_loop::WordLoop::copy(&self.operations).is_some()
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
            return Some(kernel.module(&self.operations));
        }
        self.compile_region(direct_loops, allow_cursor, paged, heads)
    }

    // Span kernels return their own module without entering the region emitter.
    #[inline(never)]
    pub(super) fn compile_region(
        &self, direct_loops: bool, allow_cursor: bool, paged: bool, heads: Option<&mut Vec<Head>>,
    ) -> Option<Vec<u8>> {
        let mut heads = heads;
        let mut masks = None;
        loop {
            match self.compile_pass(direct_loops, allow_cursor, paged, heads.as_deref_mut(), masks)? {
                RegionPass::Complete(bytes) => return Some(bytes),
                RegionPass::NeedsMasks(read, written) => {
                    if let Some(h) = &mut heads { h.clear(); }
                    masks = Some((read, written));
                }
            }
        }
    }

    fn compile_pass(
        &self, direct_loops: bool, allow_cursor: bool, paged: bool, heads: Option<&mut Vec<Head>>, masks: Option<(u32, u32)>,
    ) -> Option<RegionPass> {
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
        // A frame lends the page grants. A standalone module has none.
        let granted = paged || heads.is_some();
        let mut words = false;
        let mut repeats = false;
        let mut strings = false;
        for o in &self.operations {
            let ins = o.rule.instruction;
            let read = memory_operand(ins);
            if matches!(ins, Instruction::Syscall | Instruction::System(crate::arch::x86::decode::System::Breakpoint)) && (!paged || heads.is_none()) { return None; }
            repeats |= matches!(ins, Instruction::String { repeat: 1.., .. });
            imports.read |= read.is_some();
            imports.effect |= owner_effect(ins).is_some();
            imports.stack |= matches!(ins, Instruction::Push(Width::Qword, Operand::Memory(_))
                | Instruction::Pop(Width::Qword, Operand::Memory(_)));
            strings |= words::repeats(ins).is_some();
            words |= granted && (read.is_some() || single_word(ins) || string_word(ins).is_some() || float::known(ins) || imports.stack || strings
                || matches!(ins, Instruction::System(crate::arch::x86::decode::System::Interrupt(_) | crate::arch::x86::decode::System::SwapGs
                    | crate::arch::x86::decode::System::Control(false, 2, _)
                    | crate::arch::x86::decode::System::Control(_, 3, _))));
        }
        // A standalone module has no owner to settle element charges.
        if repeats && heads.is_none() { return None; }
        let (block, latch) = if local {
            (None, None)
        } else {
            register_block::RegisterLoop::select(self)
        };
        // A loop that needs nothing of its owner leaves once, and one whose
        // load is invariant would lose that to the owner's calls. Neither
        // gains from following a link.
        imports.tail = heads.is_some() && (paged || !local && block.is_none() && latch.is_none()
            && (imports.read || imports.effect || imports.stack || !self.has_backedge())
            && !(direct_loops && scoped_read::one_site(self).is_some()));
        imports.strings = granted && strings;
        if imports.tail {
            // Linked regions share one import layout, so the host can
            // place their bodies side by side in one module.
            (imports.read, imports.stack, imports.effect) = (true, true, true);
        }
        // Select one paid edge per latch before scheduling blocks. A
        // standalone module has no owner to validate or apply a summary.
        // Bound per-module summary code. Once all slots are filled,
        // later latches cannot contribute an offer.
        const OFFERS: usize = 16;
        let (mut offers, mut closed) = (Vec::new(), Vec::new());
        if heads.is_some() && !local && block.is_none() && latch.is_none()
            && n <= crate::jit::region::OBSERVED_LIMIT {
            for (i, op) in self.operations.iter().enumerate() {
                if offers.len() == OFFERS { break; }
                if matches!(op.rule.instruction, Instruction::Branch(..) | Instruction::Jump(_))
                    && let Some(lap) = crate::exec::stream::Lap::at(self, i)
                    && let Some(offer) = lap.offer(paged)
                    // A lap that only exits at its arm does not replace a
                    // load the whole region can keep invariant.
                    && !(lap.exits_at_arm() && direct_loops && scoped_read::one_site(self).is_some())
                {
                    offers.push((i, offer));
                    closed.push(Counted::at(self, i));
                }
            }
        }
        let spans = offers.iter().any(|(_, offer)| offer.span.is_some());
        let counts = offers.len() as u32;
        let closes = closed.iter().any(Option::is_some);
        imports.effect |= !offers.is_empty();
        // Reading an unchanged word once is cheaper than checking its page
        // on every lap, where the owner has no other observer.
        let once = if direct_loops && !paged && !local && !imports.effect { scoped_read::one_site(self) } else { None };
        let guard = if let Some(site) = once {
            ReadGuard::Invariant(site)
        } else if words {
            // run follows the imports, then the link, word lookup and string functions.
            ReadGuard::Paged(imports.count() + 2 * u64::from(imports.tail) + 1)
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
                + counts + 3 * u32::from(spans);
        } else {
            windows.dynamic = 0;
        }
        let mut b = Bytes::from(Vec::with_capacity(256));
        let inlines = imports.tail && self.operations.iter().any(|op| matches!(op.taken, Target::Inside(_))
            && matches!(op.rule.instruction, Instruction::Call(_) | Instruction::Indirect(true, _)));
        b.u(5 + u64::from(imports.tail) + u64::from(inlines) + u64::from(windows.dynamic != 0) + u64::from(spans) + u64::from(auxiliary) + u64::from(guard.lookup().is_some())
            + 2 * u64::from(imports.tail) + u64::from(counts != 0) + u64::from(closes));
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
        // Each offer counts the laps its loop ran since the last one.
        let first_ran = if counts != 0 {
            b.u(counts.into());
            b.byte(0x7f);
            let first = if words { words::ANCHOR } else { LAST + 1 };
            first + if imports.tail { 2 + u32::from(windows.locals()) + u32::from(cyclic_region) } else { 0 }
        } else { 0 };
        // Scratch for a page-bounded transfer only lives inside its block.
        let span_locals = words::ANCHOR + 2 + u32::from(windows.locals())
            + u32::from(cyclic_region) + counts;
        if spans { b.0.extend([3, 0x7f]); }
        if windows.dynamic != 0 { b.0.extend([windows.dynamic.count_ones() as u8, 0x7e]); }
        if imports.tail { b.0.extend([shared::SLOTS as u8, 0x7f, 1, 0x7e]); }
        if inlines { b.0.extend([1, 0x7e]); }
        if closes { b.0.extend([1, 0x7e]); }
        b.1.extra = extra_locals(&b.0);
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
        let entry = header.0.len();
        if guard.lookup().is_some() { words::enter(&mut header); }
        let mut b = Bytes::from(Vec::with_capacity(256));
        b.1.projected = projection.is_some();
        b.1.masks = masks;
        let mut needs_masks = false;
        b.1.absolute = imports.tail && bound && Plan::absolute(self.entry)
            && self.operations.iter().all(|op| (op.pc.wrapping_sub(self.entry) as i64).unsigned_abs() < 1 << 27);
        b.1.extra = header.1.extra;
        b.1.again = imports.tail.then_some(LAST + header.1.extra.0 - u32::from(inlines) - u32::from(closes));
        b.1.inlined = inlines.then_some(LAST + header.1.extra.0 - u32::from(closes));
        let laps = LAST + header.1.extra.0;
        if let Some(again) = b.1.again { b.1.pointers = again - shared::SLOTS; }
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
            let labels = Labels::new(self, cursor, heads, b.1.projected, offers.iter().map(|o| o.0));
            if labels.reserve == 0 { b.1.masks = None; }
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
                    for j in self.fanout(*block.last().unwrap()) { live |= outgoing(Target::Inside(j)); }
                    for &i in block.iter().rev() {
                        demand[i] = live;
                        live = flags_before(self.operations[i].rule.instruction, live);
                    }
                    inputs[pos] = live;
                }
            }
            let offered = |i| offers.binary_search_by_key(&i, |&(index, _)| index).is_ok();
            let deferred = if bound_labels && projection.is_none() && guard.lookup().is_some()
                && let Some((flag, _)) = b.1.tail {
                Some(deferred::Status::analyze(self, &labels, &demand, &inputs, flag + 1, offered))
            } else { None };
            // A window has its own pointers.
            // Operations a bulk copy skips cannot open a group.
            let shared = (deferred.is_some() && windows.locals() == 0 && !spans)
                .then(|| shared::Shared::analyze(self, &labels, offered));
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
                let closed = offers.binary_search_by_key(&tail, |&(index, _)| index).ok().and_then(|i| closed[i].as_ref());
                let ran = first_ran + offers.iter().filter(|(i, _)| *i < tail).count() as u32;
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
                if let Some(batch) = b.1.batch && guard.lookup().is_some()
                    && matches!(self.operations[tail].taken, Target::Inside(j) if j as usize == block[0])
                {
                    b.table_laps(batch, self, block);
                }
                let pending = if deferred.is_some() { None } else { BranchFlags::select(self, block, &labels, &inputs) };
                let offset = if labels.reserve == 0 { 0 } else { range[0] };
                let prefix = |len| Prefix { plan: self, done: &block[..len], offset };
                let mut grouped = 0;
                let mut replay = false;
                // A failed stack or vector range check replays the original operations.
                let mut run_end = 0;
                for (k, &i) in block.iter().enumerate() {
                    if k < grouped { continue; }
                    if run_end != 0 && k == run_end {
                        b.op(0x0b);
                        run_end = 0;
                    }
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
                    if bound && copied.is_none() && run_end == 0 && let Some(f) = guard.lookup()
                        && let Some(count) = stack_run(self, &block[k..block.len() - 1])
                    {
                        let run = &block[k..k + count];
                        // Every push of a run is at a lower address.
                        b.1.site = shared.as_ref().and_then(|s| s.run(run.iter().copied()));
                        b.1.shared = shared.as_ref().map_or(0, |s| run.iter().fold(0, |live, &i| live | s.live[i]));
                        if b.1.site.is_none() && let Some(shared) = &shared { shared.skip(&mut b, run); }
                        b.stack_run(self, run, f);
                        run_end = k + count;
                    }
                    if bound && copied.is_none() && run_end == 0 && let Some(f) = guard.lookup() {
                        let rest = &block[k..block.len() - 1];
                        if let Some(count) = xmm_loop::packed_run(&mut b, self, rest) {
                            grouped = k + count;
                            continue;
                        }
                        if let Some(count) = b.vector_run(self, rest, f)
                            .or_else(|| b.half_loads(self, rest, f, shared.as_ref()))
                        {
                            run_end = k + count;
                        }
                    }
                    let depth = depth + u32::from(run_end != 0);
                    let check = |b: &mut Bytes, nested| prefix(k).require(b, o.pc, depth + nested);
                    let instruction = o.rule.instruction;
                    if bound && !replay && let Some(f) = guard.lookup()
                        && let Some(end) = b.read_fields(prefix(k), block, depth, f, shared.as_ref())
                    {
                        grouped = end;
                        continue;
                    }
                    if let Some(shared) = &shared {
                        b.1.site = shared.sites[i];
                        b.1.shared = shared.live[i];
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
                    needs_masks |= labels.reserve != 0 && imports.tail && call.is_some_and(|site| site.near());
                    if call.is_some_and(|c| !c.near()) {
                        // A privilege transition changes the ticket during the effect.
                        b.local(0);
                        b.memarg(0x29, 3, crate::exec::blocks::frame_offset::TICKET);
                        b.set(CARRY);
                    }
                    let retired = |b: &mut Bytes| {
                        if let Some(d) = &deferred { d.record(b, i); }
                        if let Some(inlined) = b.1.inlined && matches!(instruction, Instruction::Return(_)) {
                            b.i64(0);
                            b.set(inlined);
                        }
                    };
                    if let Some(d) = &deferred { d.prepare(&mut b, i); }
                    let mut joined = false;
                    if let Some(effect) = effect {
                        let import = u64::from(imports.read) + u64::from(imports.stack);
                        let bound = if labels.reserve == 0 { block.len() } else { labels.longest[pos] };
                        joined = effect.emit(&mut b, prefix(k), i, bound - k - 1, import, depth, guard.lookup(), retired);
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
                                let lookup = guard.lookup();
                                if let Some(f) = lookup {
                                    // Both words resolve through live grants
                                    // before the store; a miss takes the owner.
                                    let sp = REGS + 4;
                                    if pop { b.local(sp); } else { b.address(a, o, self.entry); }
                                    b.set(LOADED);
                                    b.read_if(f, Width::Qword);
                                    b.local(LOADED);
                                    b.set(A);
                                    if pop {
                                        // The destination uses the new RSP.
                                        b.local(sp); b.i64(8); b.op(0x7c); b.set(sp);
                                        b.address(a, o, self.entry);
                                        b.set(LOADED);
                                        b.local(sp); b.i64(8); b.op(0x7d); b.set(sp);
                                    } else {
                                        b.local(sp); b.i64(8); b.op(0x7d); b.set(LOADED);
                                    }
                                    b.write_pointer(f, Width::Qword);
                                    b.local(A);
                                    b.memarg(0x37, 0, 0);
                                    b.local(sp); b.i64(8); b.op(if pop { 0x7c } else { 0x7d }); b.set(sp);
                                    b.i32(1);
                                    b.set(INDEX);
                                    b.read_miss();
                                }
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
                                b.op(0x22);
                                b.u(INDEX.into());
                                check(&mut b, u32::from(lookup.is_some()));
                                b.local(B);
                                b.set(REGS + 4);
                                if lookup.is_some() { b.op(0x0b); }
                            }
                            Instruction::ByteSwap(w, r) => xmm_loop::byte_swap(&mut b, w, r),
                            Instruction::Direction(on) => {
                                // CLD and STD only change DF, which no status recipe holds.
                                b.local(FLAGS);
                                b.i64(!crate::arch::x86::DF);
                                b.op(0x83);
                                if on { b.i64(crate::arch::x86::DF); b.op(0x84); }
                                b.set(FLAGS);
                            }
                            Instruction::VectorLoad(..) | Instruction::VectorStore(..) => {
                                let (dst, src) = instruction.vector_copy()?;
                                xmm_loop::copy(&mut b, dst, src);
                            }
                            Instruction::VectorMask(r, v) => xmm_loop::mask(&mut b, r, v),
                            Instruction::VectorLow(..) | Instruction::VectorScalar(..) => xmm_loop::scalar(&mut b, instruction),
                            Instruction::VectorBinary(op @ (crate::arch::x86::decode::VectorOp::UnpackLow(_) | crate::arch::x86::decode::VectorOp::UnpackHigh(_)), dst, Operand::Register(src)) =>
                                xmm_loop::unpack(&mut b, op, dst, src.index),
                            Instruction::VectorBinary(..) | Instruction::VectorShift(..) => xmm_loop::binary(instruction)?.emit(&mut b),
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
                            _ if deferred.as_ref().is_some_and(|d| d.delayed(i)) => deferred::Status::leave(&mut b, instruction),
                            Instruction::Alu(op, w, dst, src) if pending.is_some() && k + 2 == block.len() =>
                                arithmetic(&mut b, op, w, dst, src, 0),
                            _ => emit_value(&mut b, o, self.entry, demand[i]),
                        }
                        retired(&mut b);
                    }
                    debug_assert!(b.1.site.is_none());
                    if checked {
                        let depth = depth + u32::from(joined);
                        b.local(INDEX);
                        b.i32(1);
                        b.op(0x47); // effect committed and ended the grant
                        if !matches!(effect, Some(Effect::StackControl)) { b.likely(false); }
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
                                // The privilege may have changed, and each
                                // has its own page grants.
                                if guard.lookup().is_some() { words::enter(&mut b); }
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
                                labels.edge(&mut b, pos, o.fallthrough, prefix(k + 1), 2 + u32::from(joined));
                                b.op(0x0b);
                            }
                            for j in self.fanout(i) {
                                b.local(INDEX);
                                b.i32(2);
                                b.op(0x46);
                                b.local(PC);
                                b.location(self.operations[j as usize].pc, self.entry);
                                b.op(0x51);
                                b.op(0x71);
                                b.0.extend([0x04, 0x40]);
                                labels.edge(&mut b, pos, Target::Inside(j), prefix(k + 1), 2 + u32::from(joined));
                                b.op(0x0b);
                            }
                            if labels.reserve != 0 { prefix(k + 1).commit(&mut b); }
                            b.control_transfer(instruction, call, self.entry);
                            if let Some(site) = call { labels.resume(&mut b, site, pos, prefix(k + 1), depth, guard.lookup().is_some()); }
                            b.op(0x0c);
                            b.u(u64::from(depth) + 2);
                        } else {
                            if labels.reserve != 0 { prefix(k + 1).commit(&mut b); }
                            b.transfer();
                            let pc = o.pc.wrapping_add(o.rule.length as u64);
                            b.exit(pc, self.entry, depth + 1);
                        }
                        b.op(0x0b);
                        if joined { b.op(0x0b); }
                    }
                }
                let end = prefix(block.len());
                if labels.reserve == 0 { end.commit(&mut b); }
                let o = &self.operations[*block.last().unwrap()];
                if bound_labels { labels.inline(&mut b, o, self); }
                if let Instruction::Branch(cc, _) = o.rule.instruction {
                    if let Some(flags) = pending { flags.emit(&mut b, cc); }
                    else { predicate(&mut b, cc); }
                    b.1.status = None;
                    if let Some(d) = &deferred { d.edge(&mut b, tail, None); }
                    b.op(0x04);
                    b.byte(0x40);
                    if let Some(d) = &deferred { d.edge(&mut b, tail, Some(0)); }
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
                        // A loop of additions closes in place. Only one longer
                        // than the credit is worth a call.
                        let within = closed.map_or(0, |c| { counted::begin(&mut b, c, laps, bias + suffix); 2 });
                        frame::repeat(&mut b, tail, bias, suffix, imports.count() - 1, offer, ran, depth + within, |b, nested| {
                            let nested = nested + within;
                            predicate(b, cc);
                            b.0.extend([0x45, 0x04, 0x40]);
                            // A final branch can spend the original forward
                            // reservation. Re-enter with the actual credit.
                            if labels.reserve != 0 && let Target::Inside(j) = o.fallthrough {
                                labels.restart(b, j, end, depth + 4 + nested, 4 + nested);
                            } else {
                                labels.edge(b, pos, o.fallthrough, end, 4 + nested);
                            }
                            b.op(0x0b);
                        });
                        if closed.is_some() { b.0.extend([0x0b, 0x0b]); }
                    }
                    labels.edge(&mut b, pos, o.taken, end, 1);
                    b.op(0x0b);
                    if let Some(d) = &deferred { d.edge(&mut b, tail, Some(1)); }
                    labels.edge(&mut b, pos, o.fallthrough, end, 0);
                } else if let Instruction::Jump(_) = o.rule.instruction
                    && projection.is_none() && let Some(offer) = offer
                {
                    // A loop closed by JMP: the same latch under an always-taken edge.
                    if let Some(d) = &deferred { d.edge(&mut b, tail, None); }
                    b.i32(1);
                    b.op(0x04);
                    b.byte(0x40);
                    let bias = if labels.reserve == 0 { 0 } else { range[1] };
                    let suffix = match o.taken {
                        Target::Inside(j) if labels.rank[j as usize] > pos as u32 => labels.reserve,
                        _ => 0,
                    };
                    frame::repeat(&mut b, tail, bias, suffix, imports.count() - 1, offer, ran, depth, |_, _| {});
                    b.op(0x0b);
                    labels.edge(&mut b, pos, o.taken, end, 0);
                } else {
                    if let Some(d) = &deferred { d.edge(&mut b, tail, Some(0)); }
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
        // Only an in-place resume after a near call needs the final
        // register set. Skip the frame and shared helpers on its dry run.
        if needs_masks && masks.is_none() {
            return Some(RegionPass::NeedsMasks(b.1.read, b.1.written));
        }
        // Append scratch after the scalar frame locals. It is always
        // defined before use, so a resumed call need not clear it.
        let entry = if b.1.vectors != 0 {
            header.0[0] += 1;
            header.0.splice(entry..entry, [b.1.vectors, 0x7b]);
            entry + 2
        } else { entry };
        frame::emit(&mut header, &mut b, entry);
        Some(RegionPass::Complete(Self::module_bytes(header, b, imports, guard, cursor)))
    }

    pub(super) fn module_bytes(header: Bytes, b: Bytes, imports: Imports, guard: ReadGuard, cursor: bool) -> Vec<u8> {
        let helpers = imports.count();
        let Imports { read: reads_memory, stack: stack_memory, effect: effects, tail, strings } = imports;
        let function = helpers + u64::from(tail);
        let lookup = guard.lookup().is_some();
        let mut module = Bytes::from(b"\0asm\x01\0\0\0".to_vec());
        if matches!(guard, ReadGuard::Invariant(_)) {
            let mut marker = Bytes::default();
            marker.name("sods.scoped-read.v1");
            module.section(0, marker);
        }
        let mut ty = Bytes::default();
        ty.u(1 + helpers + u64::from(tail) + u64::from(lookup) + u64::from(strings));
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
        if tail { ty.0.extend([0x60, 5, 0x7f, 0x7f, 0x7f, 0x7f, 0x7e, 1, 0x7f]); }
        if lookup {
            ty.0.extend([0x60, 5, 0x7f, 0x7e, 0x7f, 0x7f, 0x7f, 1, 0x7f]);
        }
        if strings { ty.0.extend([0x60, 8, 0x7f, 0x7f, 0x7f, 0x7e, 0x7e, 0x7e, 0x7e, 0x7e, 1, 0x7f]); }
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
        functions.u(1 + u64::from(tail) + u64::from(lookup) + u64::from(strings));
        functions.u(0);
        if tail { functions.u(1 + helpers); }
        if lookup { functions.u(1 + helpers + u64::from(tail)); }
        if strings { functions.u(2 + helpers + u64::from(tail)); }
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
        let shift = header.0.len() as u32;
        let hints: Hints = header.2.iter().copied()
            .chain(b.2.iter().map(|&(at, taken)| (at + shift, taken))).collect();
        if !hints.is_empty() {
            let mut section = Bytes::default();
            section.name("metadata.code.branch_hint");
            section.u(1);
            section.u(function);
            section.u(hints.len() as u64);
            for (at, taken) in hints {
                section.u(at.into());
                section.0.extend([1, u8::from(taken)]);
            }
            module.section(0, section);
        }
        if tail {
            let mut section = Bytes::default();
            section.name("sods.linked.v1");
            module.section(0, section);
        }
        let mut code = Bytes::default();
        code.u(1 + u64::from(tail) + u64::from(lookup) + u64::from(strings));
        code.u((header.0.len() + b.0.len()) as u64);
        code.0.extend(header.0);
        code.0.extend(b.0);
        // Linked regions have fixed function indices. These bodies contain
        // no guest state or addresses, so encode them once per compiler.
        use std::sync::OnceLock;
        static LINK: OnceLock<Vec<u8>> = OnceLock::new();
        static LOOKUP: OnceLock<Vec<u8>> = OnceLock::new();
        static STRINGS: OnceLock<Vec<u8>> = OnceLock::new();
        let mut helper = |cache: &OnceLock<Vec<u8>>, build: fn(u64) -> Bytes, index: u64| {
            let fresh;
            let body = if tail {
                cache.get_or_init(|| build(index).0)
            } else {
                fresh = build(index).0;
                &fresh
            };
            code.u(body.len() as u64);
            code.0.extend_from_slice(body);
        };
        if tail {
            debug_assert_eq!(helpers, 3);
            helper(&LINK, frame::link, helpers);
        }
        if let Some(index) = guard.lookup() {
            debug_assert!(!tail || index == 6);
            helper(&LOOKUP, words::lookup, index);
            if strings { helper(&STRINGS, words::strings, index); }
        }
        module.section(10, code);
        module.0
    }
}

/// Two or more adjacent pushes, or pops, of whole registers or immediates.
/// RSP itself is excluded: its value would move inside the run.
fn stack_run(plan: &Plan, ops: &[usize]) -> Option<usize> {
    let kind = |i: usize| match plan.operations[i].rule.instruction {
        Instruction::Push(Width::Qword, Operand::Register(r)) if r.index != 4 && !r.high => Some(false),
        Instruction::Push(Width::Qword, Operand::Immediate(_)) => Some(false),
        Instruction::Pop(Width::Qword, Operand::Register(r)) if r.index != 4 && !r.high => Some(true),
        _ => None,
    };
    let first = kind(*ops.first()?)?;
    let count = ops.iter().take_while(|&&i| kind(i) == Some(first)).count().min(crate::mem::PAGE / 8);
    (count >= 2).then_some(count)
}

/// How many locals follow LAST in a declaration, and which are i64.
fn extra_locals(bytes: &[u8]) -> (u32, u64) {
    // Every count is below 128: one byte each.
    let (mut at, mut wide) = (0, 0u128);
    for group in bytes[1..].chunks_exact(2) {
        for _ in 0..group[0] {
            if group[1] == 0x7e { wide |= 1 << at; }
            at += 1;
        }
    }
    let first = LAST + 1 - 2; // two parameters precede the declaration
    (at - first, (wide >> first) as u64)
}
