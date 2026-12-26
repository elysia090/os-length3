//! Spending a grant: the guest loop over reached instructions, bound code
//! and solved loops, and the exact settlement at every stop.
use super::*;

impl Engine {
    pub(crate) fn resume_batch(&mut self) {
        if self.replays.number() > 1 && self.replays.reviews(self.work.units) {
            let earned = self.replays.earned();
            self.window.graph.redeem(earned);
            for window in &mut self.recent { window.graph.redeem(earned); }
        }
        self.terminal = None;
        self.repeat_flags = None;
        self.stream = None;
        self.cold_entry = None;
        self.resident_once = None;
        self.hot.leave();
        self.window.graph.leave();
    }

    pub(crate) fn expect_copies(&mut self) { self.replays.expect_copies(); }

    /// Start counting anew what no review has translated. Every copy of a
    /// saved machine would otherwise reach a threshold that only the
    /// original's requests paid for: `Execution.copy_quiet` in the proof.
    /// The observed graph and the placements of starts serve only that, and
    /// they are most of the engine's memory. Both fill again on demand.
    pub(crate) fn forget_evidence(&mut self) {
        if self.replays.number() == 0 { return; }
        self.code.forget_evidence();
        for window in std::iter::once(&mut self.window).chain(&mut self.recent) {
            window.graph.forget_evidence();
            window.placements = RelImage::new_adaptive(window.placements.extent());
            if let Some((code, _)) = &mut window.cached { code.forget_evidence(); }
        }
    }

    // One full control-flow graph fits in the lazy placement budget.
    // All windows and page leases share it. Eviction revokes the handle.
    pub(crate) const SPAN_CAPACITY: usize = crate::support::limits::START_LIMIT;

    /// Spends up to `budget` work units and reports why the run stopped.
    pub fn run(&mut self, budget: u32, io: &mut impl Io) -> Stop {
        self.enter_guest(budget, io).err().unwrap_or(Stop::Budget)
    }

    /// The grant belongs to the guest. Linked code keeps control until it
    /// needs an event, a new binding or an instruction without a live link.
    pub(crate) fn enter_guest(&mut self, mut budget: u32, io: &mut impl Io) -> Result<(), Stop> {
        if self.call_pending || self.acknowledged_waiting() {
            return Err(Stop::Syscall);
        }
        if let Some(stop) = &self.terminal {
            return Err(stop.clone());
        }
        if budget != 0 && self.handoff_lap.is_some()
            && !self.entry_code.as_ref().is_some_and(|e| e.has_checked_cut(self.cpu.pc))
            && let Some(stop) = self.resume_handoff()
        {
            return Err(stop);
        }
        let left = &mut budget;
        let mut deadline: Option<u32> = None;
        let mut handoff = None;
        let mut declined = None;
        self.recur.granted = true;
        while *left != 0 {
            let mut floor = deadline.take();
            if floor.is_none() && matches!(self.environment, Environment::Guest(_)) {
                use crate::system::pc::Boundary;
                match self.boundary(*left) {
                    Err(stop) => return Err(stop),
                    Ok(Boundary::Elapsed(paid)) => {
                        PaidWork { paid, retired: 0 }.record(left, &mut self.work);
                        continue;
                    }
                    Ok(Boundary::Ready(mode)) => {
                        if self.rules.mode != mode || self.relative_pc(self.cpu.pc).is_none() {
                            self.rebase(mode);
                        }
                    }
                }
            }
            let previous_starts = self.work.unique_starts;
            let pc = self.cpu.pc;
            let checked = self.entry_code.as_ref().is_some_and(|e| e.has_checked_cut(pc));
            if checked && !self.checked_cut_mode() {
                return Err(Stop::CutRefused(CutRefusal::Mode));
            }

            let offset = self.relative_pc(pc);
            if self.catalog.consumes() && let Some(at) = offset && self.catalog.next(at) {
                return Err(Stop::Catalog);
            }
            if self.entry_code.is_some() && self.run_entry(left, checked)? { continue; }

            if self.stream.is_some() && self.run_stream(left).is_some() {
                declined = None;
                continue;
            }
            // While it walks to a loop's head, each step is one instruction.
            let seeking = match self.run_recurring(left) {
                stream::recur::Step::Advanced => continue,
                stream::recur::Step::Seeking => true,
                stream::recur::Step::Ordinary => false,
            };
            let previous_decline = declined.take();
            let (rule, node, linked) = if let Some(rule) = self.resident_host() {
                (rule, None, false)
            } else {
                let resident_once = self.resident_once == Some(self.cpu.pc);
                if let Some(entry) = self.cold_entry.take().filter(|&at| at == self.cpu.pc && !resident_once) {
                    if self.acquire_cold_entry(entry) {
                        return Err(Stop::PreparationRequested { header: entry, backedge: entry });
                    }
                    if self.catalog.request().is_some() {
                        self.cold_entry = Some(entry);
                        return Err(Stop::Catalog);
                    }
                }
                let linked = self.linked.as_ref().is_some_and(|h| h.at == Some(self.cpu.pc));
                let mut restore = true;
                if let Some(start) = self.code.dispatch(pc).filter(|_| !seeking) {
                    let limit = floor.map_or_else(|| self.execution_limit(*left), |end| *left - end);
                    let group = !linked && !self.protected() && self.can_continue();
                    let limit = if group && self.memory.has_word_pages() { limit.min(self.code.until_sample()) } else { limit };
                    // Review completed observations only on a live grant. A cut at
                    // precisely zero remaining work must not discard or starve them.
                    if group
                        && let Some(plan) = self.code.close_returns(&mut self.window.graph, &self.index, &self.memory, &self.recent,
                            self.replays.number(), self.replays.reviews(self.work.units))
                    {
                        let header = plan.entry;
                        let prepared = if self.memory.has_word_pages() && self.code.entry(header).is_some() {
                            self.code.prepare_trace(plan, &self.index, &self.memory)
                        } else { self.offer_observed(plan) };
                        if prepared {
                            self.work.promoted += 1;
                            return Err(Stop::PreparationRequested { header, backedge: header });
                        }
                    }
                    let flags = self.cpu.flags;
                    let entry = self.entry_code.as_deref().filter(|e| e.has_protected_starts());
                    if let Some(execution) = self.code.run(
                        start,
                        crate::exec::interp::Core {
                            cpu: &mut self.cpu, memory: &mut self.memory, index: &mut self.index,
                            hot: &mut self.hot, environment: &mut self.environment, static_process: self.static_process,
                        }, limit,
                        linked || self.entry_proof == EntryProofState::Bound,
                        self.linked.as_deref_mut().filter(|_| linked),
                        entry, group, &self.recent, &mut self.window.graph, &self.work, &mut self.repeat_flags,
                    ) {
                        if execution.retired != 0 {
                            self.window.graph.compiled_exit(execution.last_pc, self.cpu.pc);
                        }
                        restore = self.account_compiled(&execution, left, linked)?;
                        if group && self.static_process && execution.detour && self.code.outgrown(pc) {
                            self.forget_plan(pc);
                        }
                        if let Some((cc, lap)) = execution.review {
                            if let Some(stop) = self.review_return(execution.last_pc, self.cpu.pc, cc, lap) {
                                return Err(stop);
                            }
                            continue;
                        }
                        if restore {
                            handoff = Some(self.cpu.pc);
                            if let Some((entry, generation)) = execution.closing_handoff {
                                if *left == 0 {
                                    self.retain_handoff(entry, generation, execution.last_pc);
                                } else if let Some(stop) =
                                    self.prepare_joined_lap_at_exit(entry, generation, execution.last_pc)
                                { return Err(stop); }
                                continue;
                            }
                            if execution.fault.is_some() || !group || execution.paid >= limit
                                || !self.can_group() || (flags ^ self.cpu.flags) & 512 != 0
                                || self.relative_pc(self.cpu.pc).is_none()
                            { continue; }
                            // A generated miss already checked the actual PC.
                            // Keep the deadline, including across a cold fetch.
                            floor = Some(*left - (limit - execution.paid));
                            if !execution.missing {
                                deadline = floor;
                                continue;
                            }
                        }
                    } else {
                        handoff = Some(pc);
                    }
                }
                if restore && !resident_once
                    && self.code.has_preparations()
                    && self.restore_observed(self.cpu.pc)
                {
                    self.entry_proof = match self.entry_proof {
                        EntryProofState::Watch | EntryProofState::Confirm { .. } => EntryProofState::Bound,
                        _ => EntryProofState::Off,
                    };
                    return Err(Stop::PreparationRequested { header: self.cpu.pc, backedge: self.cpu.pc });
                }
                if self.catalog.request().is_some() {
                    return Err(Stop::Catalog);
                }

                // A changed PC needs its own checked offset.
                let at = if self.cpu.pc == pc { offset } else { self.relative_pc(self.cpu.pc) };
                let offset = at.ok_or(Stop::Unsupported)?;
                let pc = self.cpu.pc;
                let found = self.window.graph.locate(pc, offset);
                let fresh = found.is_none();
                let stamp = Stamp::current(&self.memory, &self.index, pc);
                // A valid, already admitted start needs no placement search
                // or re-admission. Stale handles go through the normal fetch.
                let (rule, node) = if let Some(id) = found
                    && let Some(rule) = self.window.graph.resume(id, stamp, &self.index)
                {
                    self.work.placement_hits += 1;
                    (rule, id)
                } else {
                    let (rule, handle) = match self.resolve_at(pc, offset, stamp.epoch, found) {
                        Ok(pair) => pair,
                        Err(stop) if self.deliver_exception(&stop) => {
                            let _ = PaidAttempt::start(left, &mut self.work);
                            continue;
                        }
                        Err(stop) => return Err(stop),
                    };
                    let now = Stamp::current(&self.memory, &self.index, pc);
                    let graph = &mut self.window.graph;
                    let id = graph.admit_located(pc, offset, found, rule, handle, now).or_else(|| {
                        graph.renew();
                        graph.admit_at(pc, offset, rule, handle, now)
                    }).ok_or(Stop::Capacity)?;
                    (rule, id)
                };
                let (_retry, exiting) = if handoff.take() == Some(pc) && restore && !linked
                    && !resident_once && self.memory.has_word_pages()
                {
                    self.window.graph.observe_exit(node)
                } else { (false, false) };
                if (fresh || _retry) && !resident_once && restore && self.bind_image(pc) {
                    continue;
                }
                let terminal = fresh && !linked && !resident_once
                    && matches!(&self.environment, Environment::Guest(board) if board.batch_enabled())
                    && (matches!(rule.instruction, Instruction::Syscall)
                        || rule.can_chain() && rule.flags & crate::arch::x86::decode::RULE_SEQ != 0)
                    && self.extend_image(node, rule);
                if !resident_once
                    && (terminal || (exiting || self.window.graph.bridge_due(node))
                        && !self.window.graph.hold(node, self.replays.number(), self.replays.reviews(self.work.units)))
                    && !self.code.ready(pc, &self.index, &self.memory)
                {
                    self.window.graph.requested(node);
                    if self.prepare_region(pc, None, false) {
                        self.work.promoted += 1;
                        return Err(Stop::PreparationRequested { header: pc, backedge: pc });
                    }
                    self.window.graph.declined(node);
                }
                self.resident_once = None;
                if self.can_prepare_reached(previous_starts) {
                    if let Some(stop) = self.prepare_reached_word_fold(rule.instruction) {
                        return Err(stop);
                    }
                    match self.admit_reached_span(rule.instruction, node) {
                        Err(reason) => return Err(Stop::CutRefused(reason)),
                        Ok(true) => continue,
                        Ok(false) => {}
                    }
                }
                (rule, Some(node), linked)
            };
            let pc = self.cpu.pc;
            let next = pc.wrapping_add(rule.length as u64);
            // Only uninterrupted cuts in the selected bound loop use
            // its cursor. A scalar operation leaves that origin behind.
            if self.entry_proof == EntryProofState::Bound {
                self.entry_proof = EntryProofState::Off;
            }
            self.watch_prefix(rule.instruction);
            if let Some(node) = node {
                if self.acknowledged_enabled() && matches!(rule.instruction, Instruction::Syscall) {
                    if let Some(stop) = self.acknowledged_checkpoint(rule.instruction, next, node) {
                        return Err(stop);
                    }
                }
                if matches!(rule.instruction, Instruction::String { repeat: 1.., .. }) {
                    let prior = previous_decline.filter(|&(at, until, rev)| {
                        at == pc && until < *left && rev == self.index.work().invalidated
                    });
                    if prior.is_some() {
                        declined = prior;
                    } else {
                        match self.try_repeated(rule.instruction, floor.map_or_else(|| self.execution_limit(*left), |end| *left - end), next) {
                            Ok(n) => {
                                let attempt = PaidAttempt::elements(n, left, &mut self.work);
                                if self.cpu.pc != pc {
                                    if linked {
                                        self.after_scalar_linked(rule.instruction, next);
                                    }
                                    attempt.retire(&mut self.work);
                                    self.window.graph.retired(node, self.cpu.pc);
                                }
                                continue;
                            }
                            Err(n) if n > 1 => {
                                debug_assert!(n <= *left);
                                declined = Some((pc, *left - n, self.index.work().invalidated));
                            }
                            Err(_) => {}
                        }
                    }
                }
            }
            let grant = if !seeking && node.is_some() && !linked && rule.can_continue()
                && self.can_continue()
            {
                floor.map_or_else(|| self.execution_limit(*left), |end| *left - end)
            } else {
                1
            };
            deadline = self.execute_grant(io, left, node, rule, linked, grant)?;
        }
        Ok(())
    }

    // The deadline is fixed. Only remaining changes on forward edges.
    // Keep the selected row and its stamp live until the next real cut.
    pub(super) fn execute_grant(&mut self, io: &mut impl Io, left: &mut u32,
        root: Option<NodeId>, rule: crate::exec::rules::Rule, linked: bool, grant: u32,
    ) -> Result<Option<u32>, Stop> {
        let entry = self.cpu.pc;
        let floor = *left - grant;
        let _ = PaidAttempt::start(left, &mut self.work);
        let mut remaining = grant;
        let mut start = root.unwrap_or(NodeId::MAX);
        let mut active = root.map_or_else(Stamp::default, |id| self.window.graph.stamp(id));
        // The next instruction needs a new look at interrupts and deadlines.
        let mut ended = false;
        let outcome = 'slice: loop {
            let extend = remaining > 1 && !self.protected()
                && self.cpu.flags & (1 << 16) == 0 && active == Stamp::current(&self.memory, &self.index, self.cpu.pc);
            let end = if extend {
                self.window.graph.end(start, active, remaining)
            } else {
                start
            };
            // Time is exact when a system instruction runs.
            let system = self.window.graph.system(start);
            if system.is_some() { self.settle_to(left, floor + remaining - 1); }
            let Endpoint { flow, at, pc, next, flags, step } =
                self.execute_prefix(&rule, start, end, active, io);
            let completed = at - start;
            remaining -= completed + 1;
            let stop = match step {
                Ok(stop) => stop,
                Err(fault) => {
                    self.work.retired += u64::from(completed);
                    break 'slice Some(fault);
                }
            };
            if flags & crate::arch::x86::decode::RULE_SYSCALL != 0 && matches!(stop, None | Some(Stop::Budget))
                && self.cpu.pc == next && self.code.uses_resident_entries()
                && let Some(entry) = &mut self.entry_code
            {
                entry.completed_syscall(pc, next);
            }
            // A link always ends the initial step.
            if linked {
                self.after_scalar_linked(rule.instruction, next);
            }
            if flags & crate::arch::x86::decode::RULE_STRING != 0 && self.cpu.pc == pc && stop.is_none() {
                break 'slice None;
            }
            self.work.retired += u64::from(completed) + 1;
            if self.cpu.flags & (1 << 16) != 0 && matches!(self.environment, Environment::Guest(_))
                && !matches!(rule.instruction, Instruction::System(crate::arch::x86::decode::System::InterruptReturn))
            {
                self.cpu.flags &= !(1 << 16);
            }
            if let Some(stop) = stop {
                match stop {
                    Stop::Budget => if at != NodeId::MAX { self.window.graph.retired(at, self.cpu.pc); },
                    Stop::Exit(_) | Stop::Halt => self.terminal = Some(stop.clone()),
                    _ => {}
                }
                break 'slice Some(stop);
            }
            if at == NodeId::MAX { break 'slice None; }
            let dest = self.cpu.pc;
            let edge = if matches!(flow, Flow::Boundary) {
                self.window.graph.reach(at, dest, &mut self.stream)
            } else {
                let second = matches!(flow, Flow::Branch { target, .. } if target != dest);
                self.window.graph.reach_arm(at, dest, second, &mut self.stream)
            };
            // A call through a slot into compiled code the graph has not
            // admitted admits its start now, so the graph still observes
            // the callee.
            let edge = if matches!(flow, Flow::Indirect) && !edge.known()
                && matches!(rule.instruction, Instruction::Indirect(true, _))
                && self.code.ready(dest, &self.index, &self.memory)
                && self.admit_callee(dest)
            {
                self.window.graph.reach(at, dest, &mut self.stream)
            } else { edge };
            match flow {
                // A forward branch can leave an active loop or an entry
                // proof, but cannot open a loop or start a proof.
                Flow::Branch { cc, target } if self.entry_proof != EntryProofState::Off
                    || self.hot.observes(pc, target) => {
                    if let Some(stop) = self.after_branch(pc, target, cc) {
                        self.window.graph.defer(edge);
                        break 'slice Some(stop);
                    }
                }
                Flow::Indirect if self.compile_entries
                    && !self.entry_code.as_ref().is_some_and(|entry| entry.has_checked_cut(dest)) =>
                {
                    self.cold_entry = Some(dest);
                }
                _ => {}
            }
            let pc = self.cpu.pc;
            ended = system.is_some_and(|rule| !self.outlives(rule, remaining));
            if ended || remaining == 0 || self.cold_entry.is_some()
                || self.entry_code.as_ref().is_some_and(|entry| entry.claims(pc))
                || self.code.has_preparations() && self.restorable(pc)
                || self.catalog.consumes() && self.relative_pc(pc).is_some_and(|at| self.catalog.next(at))
            {
                self.window.graph.defer(edge);
                break 'slice None;
            }
            // A refused batch spent nothing. Keep the same edge and grant.
            // A successful batch records its own actual successor.
            if self.stream.is_some() {
                self.settle_to(left, floor + remaining);
                if self.run_stream(left).is_some() { break 'slice None; }
            }
            // The instruction at `pc` runs next, so its fetch may be committed.
            let mut now = Stamp::current(&self.memory, &self.index, pc);
            if self.memory.has_word_pages() && let Some(handle) = self.window.graph.expired(edge, now) {
                self.index.refresh(handle, now.epoch, &mut self.memory);
                now = Stamp::current(&self.memory, &self.index, pc);
            }
            let Some(id) = self.window.graph.arrive(
                edge, active, now, &self.index,
                |h, epoch| self.index.fetched(h, epoch, &self.memory),
                || self.code.covers(pc, 0, pc),
            ) else {
                self.window.graph.defer(edge);
                break 'slice None;
            };
            start = id;
            active = now;
        };
        self.settle_to(left, floor + remaining);
        if outcome.is_none() && let Some(root) = root {
            let paid = grant - remaining;
            self.window.graph.completed_grant(root, paid);
            if paid >= 96 && let Environment::Guest(board) = &self.environment
                && let Some(handle) = self.window.graph.dependency_at(root, entry)
                && let Some(key) = board.image_start(entry, handle, &self.index)
            {
                let cost = self.rules.image_work.get(key).unwrap_or(0)
                    + paid.min(crate::jit::region::OBSERVED_LIMIT as u32);
                if cost >= crate::exec::profile::COLD_WORK as u32 {
                    self.rules.image_work.set(key, 0);
                    self.window.graph.promote(root);
                } else {
                    self.rules.image_work.set(key, cost);
                }
            }
        }
        if let Some(stop) = outcome {
            if !self.deliver_exception(&stop) { return Err(stop); }
        } else if !ended && *left > floor && self.stream.is_none()
            && !self.protected() && self.can_continue()
            && self.relative_pc(self.cpu.pc).is_some()
        {
            return Ok(Some(floor));
        }
        Ok(None)
    }

    // The initial attempt is paid before any I/O. Each additional
    // attempted start is a placement hit. Settle those together at
    // dispatch or before asking the memory owner to consume time.
    #[inline]
    pub(super) fn settle_to(&mut self, left: &mut u32, target: u32) {
        // A stream may have spent its own units after the last settlement.
        let paid = left.saturating_sub(target);
        PaidWork { paid, retired: 0 }.record(left, &mut self.work);
        self.work.placement_hits += u64::from(paid);
        #[cfg(test)]
        { self.window.graph.work.followed += u64::from(paid); }
    }

    /// May a grant with `left` units go on after this system instruction?
    /// Interrupts that STI enables must have nothing to deliver in it.
    fn outlives(&mut self, rule: crate::exec::rules::Rule, left: u32) -> bool {
        use crate::arch::x86::decode::System::Interrupt;
        let now = self.work.units;
        rule.can_continue() && match &mut self.environment {
            Environment::Guest(board) =>
                !matches!(rule.instruction, Instruction::System(Interrupt(true))) || board.check_unmask(now, left),
            _ => false,
        }
    }

    /// Would the dispatcher restore known code at this start?
    fn restorable(&self, pc: u64) -> bool {
        self.code.learned(pc) || self.code.has_templates() && self.relative_pc(pc)
            .is_some_and(|at| self.code.template_for(pc, self.catalog.plan_at(at)).is_some())
    }

    /// Does the image reserve starts that only its own checked code may cross?
    fn protected(&self) -> bool {
        self.entry_code.as_ref().is_some_and(|entry| entry.has_protected_starts())
    }

    #[inline]
    pub(crate) fn can_continue(&self) -> bool {
        self.can_group() && self.entry_proof == EntryProofState::Off
            && self.cold_entry.is_none() && self.resident_once.is_none()
            && !self.linked.as_ref().is_some_and(|link| link.at.is_some())
    }

    // Reuse a live terminal decode for an admitted pure prefix. The
    // instruction itself follows exactly the same step and settlement.
    pub(super) fn resident_host(&self) -> Option<crate::exec::rules::Rule> {
        if self.work.unique_starts != 0 || !matches!(self.cpu.registers[0] as u32, 1 | 60 | 231) {
            return None;
        }
        let entry = self.entry_code.as_ref()?;
        if self.cold_entry.is_some() || self.resident_once.is_some()
            || self.code.has_entries() || self.code.has_preparations()
            || self.linked.as_ref().is_some_and(|l| l.at.is_some())
            || self.catalog.consumes() || self.catalog.publishes_rules() || self.catalog.request().is_some()
            || self.entry_proof == EntryProofState::Bound || !self.static_process
            || self.acknowledged_enabled() || !self.environment.local() || self.memory.is_external()
            || self.cpu.flags & (1 << 8) != 0 || !self.code.uses_resident_entries()
            || entry.has_protected_starts() || !entry.has_certified_span(self.cpu.pc)
        {
            return None;
        }
        let next = entry.host_next(&self.memory, self.cpu.pc)?;
        Some(crate::exec::rules::Rule::new(Instruction::Syscall, (next - self.cpu.pc) as u8))
    }

    // A mode change invalidates decoding. Changing only the upper PC
    // bits keeps checked entries in their original window. A hit still
    // goes through the same generation and mapping checks as any other.
    pub(super) fn rebase(&mut self, mode: crate::arch::x86::decode::Mode) {
        let base = self.cpu.pc & !0xffff_ffff;
        let work = self.window.graph.work;
        self.stream = None;
        if self.rules.mode != mode {
            self.index.clear_placements();
            self.rules = RuleStore::default();
            self.rules.mode = mode;
            for old in self.recent.drain(..) {
                if let Some((code, _)) = old.cached { self.code.retire(code); }
            }
            let old = self.code.switch(base, None);
            self.code.retire(old);
            self.window = Window::new(base, u32::MAX);
            self.hot = HotLoops::new(base, u32::MAX);
        } else {
            let mut next = if let Some(i) = self.recent.iter().position(|w| w.base == base) {
                self.recent.remove(i)
            } else if self.recent.len() == Window::PARKED {
                // Each position toward the oldest halves the weight of
                // cached work. Empty windows still keep recent observations.
                let victim = self.recent.iter().enumerate().min_by_key(|(i, w)| {
                    let active = w.cached.as_ref().map_or(0, |(code, _)| code.live_entries());
                    (active + 1) << i
                }).unwrap().0;
                let mut reuse = self.recent.remove(victim);
                let next = reuse.cached.take().map(|(old, hot)| {
                    (self.code.recycle_window(old, base), hot.recycle(base))
                });
                if reuse.placements.extent() == u32::MAX {
                    reuse.cached = next;
                    reuse.base = base;
                    reuse.placements.recycle();
                    reuse.graph.recycle(base);
                    reuse
                } else {
                    Window::new(base, u32::MAX)
                }
            } else {
                Window::new(base, u32::MAX)
            };
            self.window.graph.leave();
            self.hot.leave();
            let (code, hot) = match next.cached.take() {
                Some((code, hot)) => (Some(code), hot),
                None => (None, HotLoops::new(base, u32::MAX)),
            };
            self.window.cached = Some((self.code.switch(base, code), std::mem::replace(&mut self.hot, hot)));
            self.recent.push(std::mem::replace(&mut self.window, next));
        }
        self.window.graph.work = work;
    }
}
