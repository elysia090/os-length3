//! The same device grant covers reached instructions and bound code.
//! Every exit records the exact prefix, including a partial first visit.
mod template;
mod scalar;
use scalar::{Endpoint, Flow};
pub(crate) mod stream;
mod initial_stack;
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) mod checked_cut;
pub use crate::execution::loop_cut::CutRefusal;
use initial_stack::InitialStack;
#[cfg(target_arch = "wasm32")]
mod handoff;
#[cfg(target_arch = "wasm32")]
use handoff::Handoff;
use crate::{
    memory::index::{RelImage, SpanHandle, SpanIndex},
    execution::compiled_code::Code,
    cpu::Cpu,
    process::elf::{ElfError, Image},
    execution::loop_observation::HotLoops,
    memory::{Fault, Memory},
    compiler::region::{Exit, ExitKind, Graph, NodeId, Operation, Plan, Stamp, Target},
    execution::instruction_rules::{DecodeError, RuleStore, Work},
    cpu::decode::Instruction,
};
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    Budget,
    Halt,
    Syscall,
    Exit(u8),
    Fault(Fault),
    Unsupported,
    CutRefused(CutRefusal),
    TooLong,
    GeneralProtection,
    DivideError,
    InvalidOpcode,
    Capacity,
    Catalog,
    PreparationRequested { header: u64, backedge: u64 },
}
/// Accounting for a prefix already applied by its selected evaluator.
/// This is not entry, code, or memory authority.
struct PaidWork {
    paid: u32,
    retired: u32,
}

impl PaidWork {
    #[inline]
    fn completed(n: u32) -> Self {
        Self { paid: n, retired: n }
    }

    #[inline]
    fn record(self, left: &mut u32, work: &mut Work) {
        debug_assert!(self.retired <= self.paid && self.paid <= *left);
        *left -= self.paid;
        work.units += u64::from(self.paid);
        work.retired += u64::from(self.retired);
    }
}

/// A compiled fault ends the grant. Its attempt counts as work, but only
/// the retired prefix debits the local budget, which is discarded at Stop.
struct TerminalFaultCharge(Stop);
impl TerminalFaultCharge {
    #[inline]
    fn stop(self, work: &mut Work) -> Stop {
        work.units += 1;
        self.0
    }
}

/// A canonical step may perform I/O or unretired REP work. Debit before
/// entering it, then consume the receipt only on architectural retirement.
#[must_use]
struct PaidAttempt;
impl PaidAttempt {
    #[inline]
    fn start(left: &mut u32, work: &mut Work) -> Self {
        Self::elements(1, left, work)
    }

    #[inline]
    fn elements(paid: u32, left: &mut u32, work: &mut Work) -> Self {
        debug_assert!(paid != 0);
        PaidWork { paid, retired: 0 }.record(left, work);
        Self
    }

    #[inline]
    fn retire(self, work: &mut Work) {
        work.retired += 1;
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TimeSample {
    pub seconds: i64,
    pub nanoseconds: u32,
}
pub use crate::process::files::InputEntry;
pub trait Io {
    fn write(&mut self, fd: u32, bytes: &[u8]) -> i64;
    /// Only a transport that synchronously snapshots the entire offered slice
    /// before calling user code may opt in. A raw sender gets owned staging.
    fn snapshot_sink(&self) -> Option<fn(&mut Self, u32, &[u8]) -> i64>
    where
        Self: Sized,
    {
        None
    }
    /// A host adapter may request a task turn after a completed I/O operation.
    /// The CPU calls this only after committing the syscall result.
    fn take_checkpoint(&mut self) -> bool {
        false
    }
    fn clock(&mut self, _kind: u32) -> Option<TimeSample> {
        None
    }
}
#[derive(Default)]
pub(crate) struct Linked {
    at: Option<u64>,
    // This is a hint for nested normal return *origins*, not a shadow
    // guest stack: a changed return still goes wherever the guest requested.
    returns: Vec<u64>,
    // requests, actual builds, actual cold decodes, emitted instructions, binds.
    meter: Option<[u64; 5]>,
    prepared_decodes: u64,
}
impl Linked {
    pub(crate) fn advance(&mut self, op: Instruction, next: u64, target: u64) -> bool {
        if matches!(op, Instruction::Return(_)) && self.returns.pop() != Some(target) {
            self.returns.clear();
            self.at = None;
            return false;
        }
        if matches!(op, Instruction::Call(_) | Instruction::Indirect(true, _)) {
            self.returns.push(next);
        }
        self.at = Some(target);
        true
    }
}

/// Only the first register-only prefix of a hosted static process is
/// eligible. A taken edge queues work for the next positive grant, not
/// the end of the previous lap. No state is shared between owners.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EntryProofState {
    Off,
    Watch,
    Confirm { head: u64, end: u64 },
    Offered { end: u64 },
    Unproved { head: u64, end: u64, epoch: u64 },
    Bound,
}

// Exactly one Linux ABI owner per launch. Mapping authority is orthogonal.
pub(crate) enum Environment {
    Local,
    Delegated,
    Guest(Box<crate::machine::Board>),
}
impl Environment {
    pub(crate) fn local(&self) -> bool { matches!(self, Self::Local) }
}

/// Relative instruction observations live together. Executable authority
/// is always in the engine's single, generation-checked span index.
pub(crate) struct Window {
    base: u64,
    placements: RelImage<SpanHandle>,
    graph: Graph,
    // Keep loop observations with the code they paid for. Only the
    // active window can accumulate work or keep a running streak.
    cached: Option<(Box<Code>, HotLoops)>,
}

impl Window {
    const PARKED: usize = 7;

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn code_at(&self, pc: u64) -> Option<&Code> {
        if pc & !0xffff_ffff == self.base { self.cached.as_ref().map(|(code, _)| code.as_ref()) } else { None }
    }

    fn new(base: u64, length: u32) -> Box<Self> {
        Box::new(Self {
            base, placements: RelImage::new_adaptive(length),
            graph: Graph::new(base, length), cached: None,
        })
    }
}

pub struct Engine {
    pub(crate) memory: Memory,
    pub(crate) index: SpanIndex,
    rules: RuleStore,
    pub(crate) entry_code: Option<Box<crate::compiler::wasm::entry::Binding>>,
    #[cfg(target_arch = "wasm32")]
    checked_entry_activated: bool,
    pub cpu: Cpu,
    pub work: Work,
    pub(crate) load_work: crate::process::elf::LoadWork,
    // Park whole address windows. Switching moves only handles, even on a hit.
    window: Box<Window>,
    recent: Vec<Box<Window>>,
    stream: Option<(u64, u64)>,
    pub(crate) hot: HotLoops,
    terminal: Option<Stop>,
    code: Box<Code>,
    #[cfg(target_arch = "wasm32")]
    handoff_lap: Option<Handoff>,
    compile_entries: bool,
    shared_fallthrough: bool,
    entry_proof: EntryProofState,
    // Only the source-owning Image enables cold successor acquisition. A
    // resident CPU or externally owned syscall engine keeps its older mode.
    linked: Option<Box<Linked>>,

    pub(crate) cold_pending: bool,
    pub(crate) static_process: bool,
    cold_entry: Option<u64>,
    resident_once: Option<u64>,
    learning_rejected: u64,
    catalog: crate::catalog::Owner,
    entry: u64,
    phdr: u64,
    phnum: u16,
    pub(crate) repeat_flags: Option<(u64, u64)>,
    pub(crate) process: crate::process::syscalls::LinuxProcessState,
    pub(crate) environment: Environment,
    pub(crate) call_pending: bool,
    pub(crate) call_sequence: u64,
    #[cfg(all(target_arch = "wasm32", feature = "acknowledged-output"))]
    pub(crate) acknowledged: Option<acknowledged::Output>,
}
impl Engine {
    pub(crate) fn resume_batch(&mut self) {
        self.terminal = None;
        self.repeat_flags = None;
        self.stream = None;
        self.cold_entry = None;
        self.resident_once = None;
        self.hot.leave();
        self.window.graph.leave();
    }

    // One full control-flow graph fits in the lazy placement budget.
    // All windows and page leases share it. Eviction revokes the handle.
    pub(crate) const SPAN_CAPACITY: usize = crate::support::limits::START_LIMIT;

    // Keep the host API for native users. Wasm enters from its ABI.
    #[cfg(not(target_arch = "wasm32"))]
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
        #[cfg(target_arch = "wasm32")]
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
        while *left != 0 {
            let mut floor = deadline.take();
            if floor.is_none() && matches!(self.environment, Environment::Guest(_)) {
                use crate::machine::Boundary;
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
            #[cfg(target_arch = "wasm32")]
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
                if let Some(start) = self.code.dispatch(pc) {
                    let limit = floor.map_or_else(|| self.execution_limit(*left), |end| *left - end);
                    let group = !linked && self.entry_code.is_none() && self.can_continue()
                        && !self.code.has_preparations();
                    // Review completed observations only on a live grant. A cut at
                    // precisely zero remaining work must not discard or starve them.
                    #[cfg(target_arch = "wasm32")]
                    if group
                        && let Some(plan) = self.code.close_returns(&mut self.window.graph, &self.index, &self.memory, &self.recent)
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
                        crate::execution::interpreter::Core {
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
                        #[cfg(target_arch = "wasm32")]
                        if let Some((cc, lap)) = execution.review {
                            if let Some(stop) = self.review_return(execution.last_pc, self.cpu.pc, cc, lap) {
                                return Err(stop);
                            }
                            continue;
                        }
                        if restore {
                            handoff = Some(self.cpu.pc);
                            #[cfg(target_arch = "wasm32")]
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
                    && (self.code.has_preparations() || cfg!(not(target_arch = "wasm32")) && self.code.has_entries())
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
                let stamp = Stamp::current(&self.memory, &self.index);
                // A valid, already admitted start needs no placement search
                // or re-admission. Stale handles go through the normal fetch.
                let (rule, node) = if let Some(id) = found
                    && let Some(rule) = self.window.graph.resume(id, stamp, &self.index)
                    && !(self.static_process && rule.flags & crate::cpu::decode::RULE_STATIC_FORBIDDEN != 0)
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
                    let now = Stamp::current(&self.memory, &self.index);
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
                #[cfg(target_arch = "wasm32")]
                if (fresh || _retry) && !resident_once && restore && self.bind_image(pc) {
                    continue;
                }
                let terminal = fresh && !linked && !resident_once
                    && matches!(&self.environment, Environment::Guest(board) if board.batch_enabled())
                    && (matches!(rule.instruction, Instruction::Syscall)
                        || rule.can_chain() && rule.flags & crate::cpu::decode::RULE_SEQ != 0)
                    && self.extend_image(node, rule);
                if !resident_once
                    && (terminal || exiting || self.window.graph.bridge_due(node))
                    && !self.code.ready(pc, &self.index, &self.memory)
                {
                    self.window.graph.requested(node);
                    if self.prepare_region(pc, None, false) {
                        self.work.promoted += 1;
                        return Err(Stop::PreparationRequested { header: pc, backedge: pc });
                    }
                }
                self.resident_once = None;
                #[cfg(target_arch = "wasm32")]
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
            let grant = if node.is_some() && !linked && rule.can_chain()
                && self.can_continue() && !self.code.has_preparations()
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
    fn execute_grant(&mut self, io: &mut impl Io, left: &mut u32,
        root: Option<NodeId>, rule: crate::execution::instruction_rules::Rule, linked: bool, grant: u32,
    ) -> Result<Option<u32>, Stop> {
        let entry = self.cpu.pc;
        let floor = *left - grant;
        let _ = PaidAttempt::start(left, &mut self.work);
        let mut remaining = grant;
        let mut start = root.unwrap_or(NodeId::MAX);
        let mut active = root.map_or_else(Stamp::default, |id| self.window.graph.stamp(id));
        let outcome = 'slice: loop {
            let extend = remaining > 1 && self.entry_code.is_none()
                && self.cpu.flags & (1 << 16) == 0 && active == Stamp::current(&self.memory, &self.index);
            let end = if extend {
                self.window.graph.end(start, active, remaining)
            } else {
                start
            };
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
            if flags & crate::cpu::decode::RULE_SYSCALL != 0 && matches!(stop, None | Some(Stop::Budget))
                && self.cpu.pc == next && self.code.uses_resident_entries()
                && let Some(entry) = &mut self.entry_code
            {
                entry.completed_syscall(pc, next);
            }
            // Links and system instructions always end the initial step.
            // Only chainable rules can follow a checked edge.
            if linked {
                self.after_scalar_linked(rule.instruction, next);
            }
            if flags & crate::cpu::decode::RULE_STRING != 0 && self.cpu.pc == pc && stop.is_none() {
                break 'slice None;
            }
            self.work.retired += u64::from(completed) + 1;
            if self.cpu.flags & (1 << 16) != 0 && matches!(self.environment, Environment::Guest(_))
                && !matches!(rule.instruction, Instruction::System(crate::cpu::decode::System::InterruptReturn))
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
            if remaining == 0 || self.cold_entry.is_some()
                || self.entry_code.as_ref().is_some_and(|entry| entry.claims(pc))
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
            let now = Stamp::current(&self.memory, &self.index);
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
                    + paid.min(crate::compiler::region::OBSERVED_LIMIT as u32);
                if cost >= crate::execution::loop_observation::COLD_WORK as u32 {
                    self.rules.image_work.set(key, 0);
                    self.window.graph.promote(root);
                } else {
                    self.rules.image_work.set(key, cost);
                }
            }
        }
        if let Some(stop) = outcome {
            if !self.deliver_exception(&stop) { return Err(stop); }
        } else if *left > floor && self.stream.is_none()
            && self.entry_code.is_none() && self.can_continue()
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
    fn settle_to(&mut self, left: &mut u32, target: u32) {
        // A stream may have spent its own units after the last settlement.
        let paid = left.saturating_sub(target);
        PaidWork { paid, retired: 0 }.record(left, &mut self.work);
        self.work.placement_hits += u64::from(paid);
        #[cfg(test)]
        { self.window.graph.work.followed += u64::from(paid); }
    }

    #[inline]
    pub(crate) fn can_continue(&self) -> bool {
        self.can_group() && self.entry_proof == EntryProofState::Off
            && self.cold_entry.is_none() && self.resident_once.is_none()
            && !self.catalog.consumes() && !self.catalog.publishes_rules()
            && !self.linked.as_ref().is_some_and(|link| link.at.is_some())
    }

    // Reuse a live terminal decode for an admitted pure prefix. The
    // instruction itself follows exactly the same step and settlement.
    fn resident_host(&self) -> Option<crate::execution::instruction_rules::Rule> {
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
        Some(crate::execution::instruction_rules::Rule::new(Instruction::Syscall, (next - self.cpu.pc) as u8))
    }

    // A mode change invalidates decoding. Changing only the upper PC
    // bits keeps checked entries in their original window. A hit still
    // goes through the same generation and mapping checks as any other.
    fn rebase(&mut self, mode: crate::cpu::decode::Mode) {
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

    pub fn mapped(entry: u64, stack: u64, memory: Box<dyn crate::memory::ExternalMemory>) -> Self {
        let mut engine = Self::with_memory(entry & !0xffff_ffff, u32::MAX, Memory::external(memory));
        engine.cpu.pc = entry;
        engine.cpu.registers[4] = stack;
        engine.environment = crate::execution::runtime::Environment::Delegated;
        engine
    }
    pub fn enter(&mut self, cpu: Cpu) -> bool {
        if !matches!(self.environment, Environment::Delegated) || !self.memory.is_external()
            || cpu
                .pc
                .checked_sub(self.window.base)
                .is_none_or(|n| n >= u32::MAX as u64)
        {
            return false;
        }
        self.cpu = cpu;
        self.stream = None;
        self.call_pending = false;
        self.terminal = None;
        self.repeat_flags = None;
        self.hot.leave();
        true
    }
    pub fn load(bytes: Vec<u8>) -> Result<Self, ElfError> {
        Self::load_at(bytes, None)
    }
    pub fn load_at(bytes: Vec<u8>, bias: Option<u64>) -> Result<Self, ElfError> {
        Self::from_image(Image::parse_at(bytes, bias)?)
    }
    pub(crate) fn from_image(image: Image) -> Result<Self, ElfError> {
        let mut e = Self::new(image.base, image.length);
        e.load_work = image.map(&mut e.memory, &mut e.index)?;
        e.cpu.pc = image.entry;
        e.entry = image.entry;
        e.phdr = image.phdr;
        e.phnum = image.phnum;
        Ok(e)
    }
    pub fn new(base: u64, length: u32) -> Self {
        Self::with_memory(base, length, Memory::default())
    }
    pub(crate) fn with_memory(base: u64, length: u32, memory: Memory) -> Self {
        Self {
            index: SpanIndex::with_watches(Self::SPAN_CAPACITY, !memory.is_external()),
            memory,
            rules: RuleStore::default(),
            entry_code: None,
            #[cfg(target_arch = "wasm32")]
            checked_entry_activated: false,
            cpu: Cpu::default(),
            work: Work::default(),
            load_work: crate::process::elf::LoadWork::default(),
            window: Window::new(base, length),
            recent: Vec::new(),
            stream: None,
            hot: HotLoops::new(base, length),
            terminal: None,
            code: Box::new(Code::new(base, length)),
            #[cfg(target_arch = "wasm32")]
            handoff_lap: None,
            compile_entries: false,
            shared_fallthrough: false,
            entry_proof: EntryProofState::Off,
            linked: None,
            cold_pending: false,
            static_process: false,
            cold_entry: None,
            resident_once: None,
            learning_rejected: 0,
            catalog: crate::catalog::Owner::new(length),
            entry: base,
            phdr: 0,
            phnum: 0,
            repeat_flags: None,
            process: crate::process::syscalls::LinuxProcessState::new(base + length as u64),
            environment: Environment::Local,
            call_pending: false,
            call_sequence: 0,
            #[cfg(all(target_arch = "wasm32", feature = "acknowledged-output"))]
            acknowledged: None,
        }
    }
    pub fn start(
        &mut self,
        argv: &[Vec<u8>],
        env: &[Vec<u8>],
        random: [u8; 16],
    ) -> Result<(), Stop> {
        InitialStack::check_count(argv.len(), env.len())?;
        let args: Vec<_> = argv.iter().chain(env).map(Vec::as_slice).collect();
        self.start_slices(argv.len(), &args, random)
    }

    pub(crate) fn start_slices(
        &mut self,
        argc: usize,
        args: &[&[u8]],
        random: [u8; 16],
    ) -> Result<(), Stop> {
        if matches!(self.environment, Environment::Guest(_)) { return Err(Stop::Unsupported); }
        let stack = InitialStack::new(self, argc, args, random)?;
        if self.memory.local_read_scope() {
            self.memory.install_stack(
                InitialStack::BASE, InitialStack::PAGES, &mut self.index,
                Some(&|bytes| stack.initialize(bytes)),
            ).map_err(|_| Stop::Capacity)?;
            // These pages contain a fresh frame run. Initializing it never
            // visits a live byte subscription, but consumes the same epochs.
            self.index.advance_unobserved_writes(stack.writes());
        } else {
            self.write_observed_stack(&stack)?;
        }
        self.cpu = Cpu {
            pc: self.entry,
            ..Cpu::default()
        };
        self.cpu.registers[4] = stack.pointer;
        #[cfg(target_arch = "wasm32")]
        if matches!(self.handoff_lap, Some(Handoff::Completed { .. })) {
            self.handoff_lap = None;
        }
        self.terminal = None;
        self.call_pending = false;
        Ok(())
    }
    #[cold]
    #[inline(never)]
    fn write_observed_stack(&mut self, stack: &InitialStack<'_>) -> Result<(), Stop> {
        self.map_stack(InitialStack::BASE, InitialStack::PAGES)?;
        stack.emit(|address, bytes, word| {
            if word {
                let value = u64::from_le_bytes(bytes.try_into().unwrap());
                self.write_memory(address, 8, value).map_err(Stop::Fault)?;
            } else {
                for (i, &byte) in bytes.iter().enumerate() {
                    self.write_memory(address + i as u64, 1, u64::from(byte))
                        .map_err(Stop::Fault)?;
                }
            }
            Ok(())
        })
    }
    /// Select the external process owner before execution. A pending call
    /// cannot change owners or be replayed by another run invocation.
    pub fn external_calls(&mut self) -> bool {
        if !self.environment.local() || self.work.retired != 0 || self.call_pending || self.acknowledged_enabled() {
            return false;
        }
        self.environment = Environment::Delegated;
        true
    }
    pub fn call_ticket(&self) -> Option<u64> {
        self.call_pending.then_some(self.call_sequence)
    }
    pub fn resume_call(&mut self, ticket: u64, value: u64, fs_base: Option<u64>) -> bool {
        if self.call_ticket() != Some(ticket) {
            return false;
        }
        self.cpu.registers[0] = value;
        if let Some(base) = fs_base {
            self.cpu.fs_base = base;
        }
        self.call_pending = false;
        true
    }
    pub fn exit_call(&mut self, ticket: u64, status: u8) -> bool {
        if self.call_ticket() != Some(ticket) {
            return false;
        }
        self.call_pending = false;
        self.terminal = Some(Stop::Exit(status));
        true
    }
    pub fn namespace(&mut self, entries: Vec<InputEntry>) -> Result<(), i64> {
        if self.work.retired != 0 {
            return Err(-22);
        }
        self.process.namespace(entries)
    }
    pub fn grant(&mut self, path: &[u8], mode: u32, bytes: Vec<u8>) -> Result<(), i64> {
        self.process.grant(path, mode, bytes)
    }
    pub fn new_frame(&mut self, bytes: &[u8]) -> crate::memory::FrameHandle {
        self.memory.new_frame(bytes)
    }
    pub fn map(
        &mut self,
        address: u64,
        frame: crate::memory::FrameHandle,
        permissions: u8,
    ) -> Result<(), &'static str> {
        self.memory
            .map(address, frame, permissions, &mut self.index)
    }
    pub fn unmap(&mut self, address: u64) {
        self.memory.unmap(address, &mut self.index);
    }
    pub fn write_memory(&mut self, address: u64, length: usize, value: u64) -> Result<(), Fault> {
        self.memory.write(address, length, value, &mut self.index)
    }
    pub fn read_memory(&self, address: u64, length: usize) -> Result<u64, Fault> {
        self.memory.read(address, length)
    }
    pub fn invalidation_work(&self) -> crate::memory::index::InvalidationWork {
        self.index.work()
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn accepts_portable_entry(&self) -> bool {
        self.static_process && !self.code.uses_resident_entries()
            && self.entry_code.is_none() && self.work.units == 0
    }
    /// Enable host-serviced entries for this owner using the ordinary compiler.
    pub fn linked_entries(&mut self) -> bool {
        if !self.environment.local() || self.memory.is_external() || !self.compile_entries() {
            return false;
        }
        self.linked.get_or_insert_with(Default::default);
        true
    }
    pub fn track_linked_work(&mut self) -> bool {
        if self.work.units != 0 {
            return false;
        }
        let Some(h) = self.linked.as_mut() else {
            return false;
        };
        if h.meter.is_some() {
            return false;
        }
        h.meter = Some([0; 5]);
        true
    }
    pub fn prepared_decodes(&self) -> u64 {
        self.linked.as_ref().map_or(0, |h| h.prepared_decodes)
    }
    pub fn linked_work(&self, field: usize) -> u64 {
        self.linked
            .as_ref()
            .and_then(|x| x.meter.as_ref()?.get(field))
            .copied()
            .unwrap_or(0)
    }
    fn after_scalar_linked(&mut self, op: Instruction, next: u64) {
        let target = self.cpu.pc;
        if let Some(h) = self.linked.as_mut() {
            h.advance(op, next, target);
            if matches!(
                op,
                Instruction::Jump(_) | Instruction::Branch(_, _) | Instruction::Call(_)
            ) {
                self.cold_entry = Some(target);
            }
        }
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn compile_program_entries(&mut self) -> bool {
        if !self.compile_entries() {
            return false;
        }
        self.shared_fallthrough = self.catalog.is_enabled();
        true
    }
    pub fn compile_entries(&mut self) -> bool {
        if self.work.units != 0 || self.call_pending {
            return false;
        }
        self.compile_entries = true;
        true
    }
    #[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
    pub(crate) fn static_process(&mut self) {
        self.static_process = true;
    }
    /// Allow closed loops in the direct launch profile.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn enable_direct_loops(&mut self, resident_entries: bool) {
        self.code.enable_direct_loops(resident_entries);
    }
    fn resolve(&mut self, pc: u64) -> Result<(crate::execution::instruction_rules::Rule, SpanHandle), Stop> {
        let offset = self.relative_pc(pc).ok_or(Stop::Unsupported)?;
        self.resolve_at(pc, offset, self.memory.code_epoch(), None)
    }
    #[inline]
    fn relative_pc(&self, pc: u64) -> Option<u32> {
        pc.checked_sub(self.window.base).and_then(|n| u32::try_from(n).ok())
    }
    #[inline(never)]
    fn resolve_at(
        &mut self, pc: u64, offset: u32, epoch: u64, found: Option<NodeId>,
    ) -> Result<(crate::execution::instruction_rules::Rule, SpanHandle), Stop> {
        if let Some(handle) = found.and_then(|id| self.window.graph.dependency_at(id, pc))
            && let Some(id) = self.index.refresh(handle, epoch, &mut self.memory)
        {
            self.work.placement_hits += 1;
            return self.check_rule(self.rules.rule(id), handle);
        }
        let placement = self.window.placements.get(offset);
        if let Some(handle) = placement
            && let Some(id) = self.index.refresh(handle, epoch, &mut self.memory)
        {
            self.work.placement_hits += 1;
            return self.check_rule(self.rules.rule(id), handle);
        }
        let image = match &self.environment {
            Environment::Guest(board) => board.image_pc(pc),
            _ => None,
        };
        let (id, handle) = if let Some(at) = image && let Some(id) = self.rules.image.get(at) {
            let n = self.rules.rule(id).length;
            let handle = self.index.place_image(pc, at, id, n, epoch).ok_or(Stop::Capacity)?;
            self.work.rule_hits += 1;
            (id, handle)
        } else {
            let resolved = self.rules.resolve_for_placement(&self.memory, pc, &mut self.work).map_err(|e| match e {
                DecodeError::Fault(f) => Stop::Fault(f),
                DecodeError::TooLong => Stop::TooLong,
                DecodeError::Unsupported => Stop::Unsupported,
            })?;
            let handle = self.index.place(pc, &resolved, epoch, &self.memory).ok_or(Stop::Capacity)?;
            if resolved.contiguous && let Environment::Guest(board) = &self.environment
                && let Some(at) = image.or_else(|| board.image_pc(pc))
            {
                self.rules.image.set(at, resolved.id);
            }
            (resolved.id, handle)
        };
        if !self.window.placements.set(offset, handle) {
            self.discard_unplaceable(handle);
            return Err(Stop::Unsupported);
        }
        if placement.is_none() {
            self.work.unique_starts += 1;
        }
        // Observe-only owners still export discoveries; "consumes" is not
        // an observation permission. Disabled owners need no record copy.
        if self.catalog.publishes_rules() {
            self.catalog.observe(offset, id, self.rules.record_copy(id));
        }
        self.check_rule(self.rules.rule(id), handle)
    }
    #[inline]
    fn check_rule(
        &self, rule: crate::execution::instruction_rules::Rule, handle: SpanHandle,
    ) -> Result<(crate::execution::instruction_rules::Rule, SpanHandle), Stop> {
        if self.static_process && rule.flags & crate::cpu::decode::RULE_STATIC_FORBIDDEN != 0 {
            return Err(Stop::Unsupported);
        }
        Ok((rule, handle))
    }
    #[cold]
    #[inline(never)]
    fn discard_unplaceable(&mut self, handle: SpanHandle) {
        self.index.invalidate(handle);
    }

    #[cfg(target_arch = "wasm32")]
    fn bind_image(&mut self, pc: u64) -> bool {
        let Environment::Guest(board) = &self.environment else { return false };
        let Some(plan) = self.code.image_plan(pc, board, &self.rules, &mut self.index,
                                              self.memory.code_epoch()) else { return false };
        let Ok((ticket, slot, cursor)) = self.code.reuse_observed(plan, &self.index, &self.memory)
            else { return false };
        self.bind(ticket, slot, cursor)
    }

    /// A second placement of immutable code can acquire its whole known
    /// prefix at once. At a page boundary require a committed execute
    /// translation for the next immutable frame. Never walk ahead or
    /// acquire a start for an instruction split between two pages.
    fn extend_image(&mut self, mut node: NodeId, first: crate::execution::instruction_rules::Rule) -> bool {
        let Environment::Guest(board) = &self.environment else { return false };
        let mut pc = self.cpu.pc;
        let Some(mut at) = board.image_pc(pc) else { return false };
        let Some(mut handle) = self.window.graph.dependency_at(node, pc) else { return false };
        let stamp = self.window.graph.stamp(node);
        let mut length = first.length;
        let mut terminal = matches!(first.instruction, Instruction::Syscall);
        for _ in 1..64 {
            let next = pc.wrapping_add(u64::from(length));
            let crossing = pc >> 12 != next >> 12;
            if crossing {
                let Some(target) = board.image_pc(next) else { break };
                at = target;
            } else {
                at += u32::from(length);
            }
            #[cfg(target_arch = "wasm32")]
            if self.rules.image_entries.get(at).is_some() { break; }
            let id = if let Some(id) = self.rules.image.get(at) {
                id
            } else if terminal && !crossing && at & 4095 <= 4096 - 15 {
                // A return to an immutable instruction may become a selector
                // on first publication. Never inspect a second page here.
                let Ok(rec) = self.rules.resolve_for_placement(&self.memory, next, &mut self.work)
                    else { break };
                if !rec.contiguous { break; }
                self.rules.image.set(at, rec.id);
                rec.id
            } else {
                break;
            };
            let rule = self.rules.rule(id);
            if (!rule.can_chain() && !matches!(rule.instruction, Instruction::Syscall))
                || self.code.covers(next, 0, next)
            { break; }
            let Some(offset) = self.relative_pc(next) else { break };
            let Some(h) = (if crossing {
                self.index.place_image(next, at, id, rule.length, stamp.epoch)
            } else {
                self.index.on_page(handle, next, at, id, rule.length)
            }) else { break };
            if crossing && stamp != Stamp::current(&self.memory, &self.index) { break; }
            let Some(to) = self.window.graph.extend_linear(node, next, offset, rule, h, stamp) else { break };
            if matches!(rule.instruction, Instruction::Syscall) {
                terminal = true;
            } else if rule.flags & crate::cpu::decode::RULE_SEQ == 0 {
                break;
            }
            length = rule.length;
            (pc, handle, node) = (next, h, to);
        }
        terminal
    }

    /// Only a hosted static launch can service a first-block compile.
    /// Bare synchronous roots and externally owned processes never opt in.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn select_root(&mut self) {
        if self.static_process && self.environment.local() && !self.memory.is_external()
            && !self.acknowledged_enabled()
            && self.cpu.pc == self.entry && self.work.unique_starts == 0
        {
            self.entry_proof = EntryProofState::Watch;
        }
    }

    /// Build a bounded, PC-ordered prefix of the newly selected entry.
    /// Preparation has no guest effects. A later unreadable/unsupported byte
    /// ends the prefix; it does not raise an exception for unexecuted code.
    #[cold]
    #[inline(never)]
    fn prepare_entry(&mut self, entry: u64) -> bool {
        if self.code.ready(entry, &self.index, &self.memory) {
            return false;
        }
        let mut operations: Vec<Operation> = Vec::new();
        let mut dependencies = Vec::new();
        let mut pc = entry;
        let mut handoffs = 0;
        let root = matches!(self.entry_proof, EntryProofState::Offered { .. });
        let link = root || self.linked.is_some();
        let mut edges = 0u64;
        let mut gaps = 0u64;
        // One bit per possible byte in a 64-instruction x86 prefix. A
        // known destination can extend the walk past a jump, but is not
        // an instruction identity: resolve and authorize it as usual.
        let mut destinations = [0u64; 15];
        let bit = |pc: u64| {
            let delta = pc.wrapping_sub(entry);
            (delta < 15 * 64).then_some(((delta >> 6) as usize, 1u64 << (delta & 63)))
        };
        // A taken initial back edge delimits a local interval. Visit both
        // arms in PC order, then link backward edges to exact starts. The
        // two-level set picks the next forward PC in constant time.
        let mut words = 0u16;
        if root {
            words = 1;
            destinations[0] = 1;
        }
        for _ in 0..u64::BITS {
            if root {
                if words == 0 {
                    break;
                }
                let i = words.trailing_zeros() as usize;
                let word = &mut destinations[i];
                pc = entry + (i as u64 * 64 + u64::from(word.trailing_zeros()));
                *word &= *word - 1;
                if *word == 0 {
                    words &= words - 1;
                }
            }
            if let EntryProofState::Offered { end } = self.entry_proof && pc > end {
                break;
            }
            if pc != entry && self.code.ready(pc, &self.index, &self.memory) {
                if root {
                    return false;
                }
                let last = operations.last_mut().unwrap();
                let handoff = Target::Outside(Exit {
                    pc,
                    kind: ExitKind::Handoff,
                });
                if matches!(last.taken, Target::Outside(e) if e.pc == pc) {
                    last.taken = handoff;
                }
                last.fallthrough = handoff;
                handoffs = 1;
                break;
            }
            let Ok((rule, dependency)) = self.resolve(pc) else {
                if root {
                    return false;
                }
                break;
            };
            if root {
                if !crate::compiler::wasm::register_only(rule.instruction) {
                    return false;
                }
            } else if !crate::compiler::wasm::supported(rule.instruction)
                && !(self.linked.is_some() && matches!(rule.instruction, Instruction::Return(_)))
            {
                break;
            }
            let next = pc.wrapping_add(rule.length as u64);
            let target = match rule.instruction {
                Instruction::Branch(_, d) | Instruction::Jump(d) => next.wrapping_add(d as u64),
                _ => next,
            };
            let position = operations.len() as u32;
            // Use the same straight fallthrough as the linked Image after a
            // forward conditional, even if the receipt could not be retained.
            // A raw root still stops at every unconditional transfer or back
            // edge and never acquires the linked driver's RET or call policy.
            let follow = link || (self.shared_fallthrough
                && matches!(rule.instruction, Instruction::Branch(_, d) if d > 0));
            if follow && target != next {
                // Leave an enclosing loop to the ordinary region policy.
                if root && target < entry {
                    return false;
                }
                edges |= 1u64 << position;
                let after = if root { pc } else { next };
                if target > after && let Some((word, mask)) = bit(target) {
                    destinations[word] |= mask;
                    if root {
                        words |= 1 << word;
                    }
                }
            }
            if root && !matches!(rule.instruction, Instruction::Jump(_))
                && let Some((word, mask)) = bit(next)
            {
                destinations[word] |= mask;
                words |= 1 << word;
            }
            if let Some(last) = operations.last_mut() {
                let inside = Target::Inside(position);
                // The fallthrough is now in this module. Resolve any other
                // direct edge only after all authorized starts are known.
                if matches!(last.taken, Target::Outside(e) if e.pc == pc) {
                    last.taken = inside;
                }
                if matches!(last.fallthrough, Target::Outside(e) if e.pc == pc) {
                    last.fallthrough = inside;
                } else {
                    gaps |= 1u64 << (position - 1);
                }
            }
            operations.push(Operation {
                pc,
                rule,
                taken: Target::Outside(Exit {
                    pc: target,
                    kind: ExitKind::Cold,
                }),
                fallthrough: Target::Outside(Exit {
                    pc: next,
                    kind: ExitKind::Cold,
                }),
            });
            dependencies.push(dependency);
            if root {
                continue;
            }
            // The next byte after JMP need not be dead: in a diamond
            // it is the other arm of a preceding conditional. Continue
            // only on a prior edge. A zero-displacement jump by itself
            // remains an independent placement and scheduling boundary.
            let stop = match rule.instruction {
                Instruction::Jump(_) => {
                    self.linked.is_none()
                        || !bit(next).is_some_and(|(word, mask)| destinations[word] & mask != 0)
                }
                Instruction::Branch(..) => !follow,
                Instruction::Return(_) | Instruction::Push(_, _) | Instruction::Pop(_, _) => true,
                _ => false,
            };
            if stop {
                break;
            }
            pc = next;
        }
        if operations.is_empty() {
            return false;
        }
        if let EntryProofState::Offered { end } = self.entry_proof {
            let last = operations.last().unwrap();
            if last.pc != end || !matches!(last.taken, Target::Outside(e) if e.pc == entry) {
                return false;
            }
        }
        // Do not install an incomplete speculative prefix in front of a
        // possible closed register chain. Let the real edge prove its extent
        // instead. A zero-displacement JMP is a placement boundary.
        if !root && self.linked.is_some()
            && (operations.len() == u64::BITS as usize
                || matches!(operations.last().unwrap().rule.instruction,
                    Instruction::Jump(d) if d > 0))
            && handoffs == 0
            && !matches!(operations.last().unwrap().taken, Target::Outside(e)
                if self.code.ready(e.pc, &self.index, &self.memory))
            && crate::compiler::wasm::unfinished_register_chain(&operations, |target| {
                self.resolve(target).ok().map(|(rule, _)| rule.instruction)
            })
            && let Some(link) = self.linked.as_mut()
        {
            // A positive JMP inside the observed chain must not acquire
            // a new speculative entry between the header and the DEC.
            link.at = None;
            return false;
        }
        // Interleaved starts need not be consecutive in byte order.
        while gaps != 0 {
            let i = gaps.trailing_zeros() as usize;
            gaps &= gaps - 1;
            if let Target::Outside(exit) = operations[i].fallthrough
                && let Ok(j) = operations.binary_search_by_key(&exit.pc, |op| op.pc)
            {
                let inside = Target::Inside(j as u32);
                operations[i].fallthrough = inside;
                if matches!(operations[i].taken, Target::Outside(e) if e.pc == exit.pc) {
                    operations[i].taken = inside;
                }
            }
        }
        // The linear prefix is strictly PC-ordered. An exact start has its
        // own checked dependency, not merely an address in another encoding.
        // An overlapping stream must earn its own exact dependencies.
        let mut overlaps = 0u64;
        let has_edges = edges != 0;
        while edges != 0 {
            let i = edges.trailing_zeros() as usize;
            edges &= edges - 1;
            if let Target::Outside(exit) = operations[i].taken {
                if let Ok(j) = operations.binary_search_by_key(&exit.pc, |op| op.pc) {
                    operations[i].taken = Target::Inside(j as u32);
                } else if entry < exit.pc && exit.pc < operations.last().unwrap().pc {
                    overlaps |= 1u64 << i;
                }
            }
        }
        if overlaps != 0 {
            if root {
                return false;
            }
            self.join_overlaps(&mut operations, &mut dependencies, overlaps);
        }
        let plan = Plan {
            entry,
            operations,
            dependencies,
            handoffs,
        };
        // The same immutable plan needs the same bytecode even after the
        // receipt table fills. Admission and prior hits cannot select a body.
        if !root
            && self.code.templates_enabled
            && let Some(shape) = crate::compiler::wasm::template::Shape::of(&plan)
        {
            return self.code.prepare_template(plan, shape);
        }
        if root && !plan.ordered_countdown_work(&self.cpu).is_some_and(|work| self.hot.initial_demand(work)) {
            self.entry_proof = EntryProofState::Unproved {
                head: entry, end: plan.operations.last().unwrap().pc, epoch: self.memory.code_epoch(),
            };
            return false;
        }
        self.code.prepare_with_cursor(plan, has_edges)
    }
    /// Admit an alternate straight stream only if it rejoins an exact
    /// authorized start inside this prefix. A byte offset is a lookup key,
    /// never a decode or an authorization. Keep the terminal operation last.
    #[cold]
    #[inline(never)]
    fn join_overlaps(
        &mut self,
        ops: &mut Vec<Operation>,
        dependencies: &mut Vec<SpanHandle>,
        mut edges: u64,
    ) {
        const LIMIT: usize = u64::BITS as usize;
        const UNKNOWN: u8 = u8::MAX;
        const DECLINED: u8 = LIMIT as u8;
        let entry = ops[0].pc;
        let end = ops.last().unwrap().pc;
        let original = ops.len();
        // At most 15 bytes per original instruction. Only this cold case
        // needs the temporary byte index, not an owner or dispatch table.
        let mut starts = [UNKNOWN; LIMIT * 15];
        let offset = |pc| (pc - entry) as usize;
        for (i, op) in ops.iter().enumerate() {
            starts[offset(op.pc)] = i as u8;
        }
        while edges != 0 {
            let from = edges.trailing_zeros() as usize;
            edges &= edges - 1;
            let Target::Outside(exit) = ops[from].taken else { continue };
            let first = ops.len();
            let mut pc = exit.pc;
            while starts[offset(pc)] == UNKNOWN && ops.len() < LIMIT {
                starts[offset(pc)] = DECLINED;
                if self.code.ready(pc, &self.index, &self.memory) {
                    break;
                }
                let Ok((rule, dependency)) = self.resolve(pc) else { break };
                if !crate::compiler::wasm::supported(rule.instruction)
                    || matches!(rule.instruction, Instruction::Jump(_) | Instruction::Branch(..)
                        | Instruction::Push(..) | Instruction::Pop(..))
                    || u64::from(rule.length) > end - pc
                {
                    break;
                }
                let inside = Target::Inside(ops.len() as u32 + 1);
                ops.push(Operation { pc, rule, taken: inside, fallthrough: inside });
                dependencies.push(dependency);
                pc += u64::from(rule.length);
            }
            let join = starts[offset(pc)];
            if join >= DECLINED {
                ops.truncate(first);
                dependencies.truncate(first);
                continue;
            }
            let target = if first == ops.len() {
                join
            } else {
                let last = ops.last_mut().unwrap();
                last.taken = Target::Inside(join.into());
                last.fallthrough = last.taken;
                for (i, op) in ops.iter().enumerate().skip(first) {
                    starts[offset(op.pc)] = i as u8;
                }
                first as u8
            };
            ops[from].taken = Target::Inside(target.into());
        }
        if ops.len() == original {
            return;
        }
        // Preserve the ordered plan invariant used at early exits and cuts.
        // Renumber only indices, never PCs or their aligned span handles.
        let mut position = [0u8; LIMIT];
        let mut next = 0;
        for &i in &starts[..=offset(end)] {
            if i < DECLINED {
                position[i as usize] = next;
                next += 1;
            }
        }
        for op in ops.iter_mut() {
            for target in [&mut op.taken, &mut op.fallthrough] {
                if let Target::Inside(i) = target {
                    *i = position[*i as usize].into();
                }
            }
        }
        for i in 0..ops.len() {
            while i != position[i] as usize {
                let j = position[i] as usize;
                position.swap(i, j);
                ops.swap(i, j);
                dependencies.swap(i, j);
            }
        }
    }
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn observe_learning(&mut self, consume: bool) -> bool {
        if self.memory.is_external() || self.work.units != 0 {
            return false;
        }
        self.catalog.enable(consume)
    }
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn retain_private_recipes(&mut self) -> bool {
        self.static_process && self.environment.local() && !self.memory.is_external()
            && self.work.units == 0 && self.catalog.enable_recipe_retention()
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn enable_templates(&mut self) -> bool {
        if self.work.units != 0 || !self.catalog.is_enabled() || self.code.templates_enabled {
            return false;
        }
        self.code.templates_enabled = true;
        true
    }
    /// Import only the private preparation channel of this owned Image. Rule
    /// records confer content knowledge, not placement or executable authority.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn import_learning(&mut self, artifact: u32, bytes: &[u8]) -> bool {
        if self.memory.is_external() || self.work.units != 0 {
            return false;
        }
        let accepted = if artifact == 0 {
            if let Some(records) = crate::catalog::preparation_records::read_rules(bytes) {
                records.into_iter().all(|record| self.rules.learn(record))
            } else {
                false
            }
        } else if let Some(record) = crate::catalog::preparation_records::read_plan(bytes) {
            self.code.learn(artifact, record)
        } else {
            false
        };
        if !accepted {
            self.learning_rejected += 1;
        }
        accepted
    }
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn import_bundle(&mut self, bytes: &[u8]) -> bool {
        if self.memory.is_external() || self.work.units != 0 {
            return false;
        }
        let Some((rules, plans)) = crate::catalog::preparation_records::read_bundle(bytes) else {
            self.learning_rejected += 1;
            return false;
        };
        let mut accepted = true;
        for record in rules {
            accepted &= self.rules.learn(record);
        }
        for (id, record) in plans {
            accepted &= self.code.learn(id, record);
        }
        if !accepted {
            self.learning_rejected += 1;
        }
        accepted
    }
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn export_plan(&self) -> Vec<u8> {
        if let Some(shape) = self.code.pending_shape() {
            return shape.receipt();
        }
        self.code
            .pending_record(&self.index, &self.rules)
            .map(|record| crate::catalog::preparation_records::plan_bytes(&record))
            .unwrap_or_default()
    }
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn pending_artifact(&self) -> u32 {
        self.code.pending_artifact()
    }
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn learning_rejected(&self) -> u64 {
        self.learning_rejected
    }
    #[cold]
    #[inline(never)]
    fn restore_observed(&mut self, pc: u64) -> bool {
        let before = self.work.decoded;
        let restored = self.restore_entry(pc);
        if let Some(h) = self.linked.as_mut() {
            h.prepared_decodes += self.work.decoded - before;
        }
        restored
    }
    #[cold]
    #[inline(never)]
    fn restore_entry(&mut self, pc: u64) -> bool {
        if self.code.ready(pc, &self.index, &self.memory) {
            return false;
        }
        let Some((artifact, record)) = self.code.learned(pc) else {
            return self.code.has_templates() && self.restore_template(pc);
        };
        let mut plan = record.plan();
        // A prior owner's byte observations are not present-owner permissions.
        // Rejection here is a cache miss, never an exception for an unvisited PC.
        for (op, expected) in &record.operations {
            let Ok((rule, handle)) = self.resolve(op.pc) else {
                self.learning_rejected += 1;
                self.code.forget_learned(pc);
                return false;
            };
            let id = self
                .index
                .get(handle)
                .expect("newly resolved dependency is live");
            if rule != expected.rule || self.rules.record_copy(id).bytes != expected.bytes {
                self.learning_rejected += 1;
                self.code.forget_learned(pc);
                return false;
            }
            plan.dependencies.push(handle);
        }
        self.code.reuse(plan, artifact)
    }
    pub(crate) fn set_catalog_scope(&mut self, image: u64, reader: u64, incarnation: u64) -> bool {
        self.catalog.set_scope(image, reader, incarnation)
    }
    pub(crate) fn catalog_pause_empty(&mut self, scope: [u64; 3]) -> bool {
        self.work.units == 0 && self.catalog.pause_empty(scope)
    }
    pub(crate) fn catalog_resume_consuming(&mut self, image: u64, reader: u64, incarnation: u64) -> bool {
        self.catalog.resume_consuming(image, reader, incarnation)
    }
    pub(crate) fn catalog_request(&self) -> Option<crate::catalog::Request> {
        self.catalog.request()
    }
    pub(crate) fn catalog_invalidate(&mut self, bucket: u32, slot: u8) {
        self.catalog.invalidate(bucket, slot);
    }
    pub(crate) fn catalog_export(&mut self) -> Vec<u8> {
        self.catalog.export()
    }
    pub(crate) fn catalog_plan_entry(&self) -> Option<u32> {
        u32::try_from(self.code.pending_entry()?.checked_sub(self.window.base)?).ok()
    }
    pub(crate) fn catalog_import(&mut self, token: u64, total: usize, bytes: Vec<u8>) -> bool {
        let Some(imported) = self.catalog.import(token, total, bytes) else {
            return false;
        };
        let accepted = match imported {
            crate::catalog::Imported::None => true,
            crate::catalog::Imported::Rules(chunk, records) => {
                let mut ok = true;
                for (content, record) in records {
                    if let Some(id) = self.rules.learn_id(record) {
                        ok &= self.catalog.installed_rule(content, id);
                    } else {
                        ok = false;
                    }
                }
                self.catalog.complete_chunk(chunk, ok);
                ok
            }
            crate::catalog::Imported::Plan(id, offset, bytes) => {
                let ok = if let Some(shape) = crate::compiler::wasm::template::Shape::read(&bytes) {
                    self.code.learn_shape(id, shape)
                } else if let Some(record) = crate::catalog::preparation_records::read_plan(&bytes) {
                    if record.entry != self.window.base + u64::from(offset) {
                        false
                    } else {
                        let mut ok = true;
                        for (_, rule) in &record.operations {
                            ok &= self.rules.learn(rule.clone());
                        }
                        ok & self.code.learn(id, record)
                    }
                } else {
                    false
                };
                self.catalog.complete_plan(id, ok);
                ok
            }
        };
        if !accepted {
            self.learning_rejected += 1;
        }
        true
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn enable_entry(&mut self) -> bool {
        let enabled = self.static_process && !self.call_pending && self.work.units == 0
            && self.environment.local() && !self.acknowledged_enabled()
            && self.entry_code.as_mut().is_none_or(|entry| entry.activate(&mut self.rules));
        // An owner with no resident prefix can still explicitly activate.
        // Linked-loop permission alone is not this entry contract.
        self.checked_entry_activated |= enabled;
        enabled
    }

    #[inline]
    fn watch_prefix(&mut self, op: Instruction) {
        if matches!(self.entry_proof, EntryProofState::Watch | EntryProofState::Confirm { .. })
            && (self.work.units >= 64 || !crate::compiler::wasm::register_only(op))
        {
            self.entry_proof = EntryProofState::Off;
        }
    }
    /// A scheduler hint never changes an explicit caller grant.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn next_grant(&self) -> u32 {
        if !self.checked_cut_mode() || self.call_pending || self.terminal.is_some() { return 0; }
        self.entry_code.as_ref().map_or(0, |e| e.next_grant(&self.cpu, &self.memory, &self.index))
    }

    fn checked_cut_mode(&self) -> bool {
        self.static_process && self.code.uses_resident_entries() && self.linked.is_some()
            && self.memory.local_read_scope() && self.environment.local()
            && !self.acknowledged_enabled() && self.entry_proof != EntryProofState::Bound
    }

    #[cfg(target_arch = "wasm32")]
    #[inline]
    fn can_prepare_reached(&mut self, previous_starts: u64) -> bool {
        previous_starts != self.work.unique_starts && self.checked_cut_mode()
            && self.cpu.flags & (1 << 8) == 0
            && !self.code.ready(self.cpu.pc, &self.index, &self.memory)
    }

    #[cfg(target_arch = "wasm32")]
    fn admit_reached_span(&mut self, instruction: Instruction, node: NodeId)
        -> Result<bool, CutRefusal>
    {
        let known = self.window.graph.dependency_at(node, self.cpu.pc)
            .and_then(|handle| self.index.get(handle)).map(|id| (&self.rules, id));
        crate::compiler::wasm::entry::Binding::remember_reached_span(
            &mut self.entry_code, &self.memory, &mut self.index, self.cpu.pc, instruction,
            &mut self.work, known, self.checked_entry_activated, &self.cpu.registers,
        )
    }

    #[cfg(target_arch = "wasm32")]
    fn prepare_reached_word_fold(&mut self, instruction: Instruction) -> Option<Stop> {
        use crate::cpu::decode::{Address, Operand, Width};
        if !matches!(instruction, Instruction::Mov(Width::Qword, Operand::Register(_), Operand::Memory(Address {
            base: Some(_), index: None, displacement: 0, rip: false, segment: crate::cpu::decode::Segment::Flat, narrow: false, ..
        }))) {
            return None;
        }
        let pc = self.cpu.pc;
        let plan = crate::compiler::wasm::word_fold::WordFold::at_reached_pc(pc, |address| self.resolve(address).ok())?;
        let backedge = plan.operations.last()?.pc;
        if !self.code.prepare(plan) { return None; }
        // The exact reached entry is also the owning continuation. A
        // grant ending at a word's interior resumes this same version.
        self.linked.as_mut()?.at = Some(pc);
        Some(Stop::PreparationRequested { header: pc, backedge })
    }

    #[cold] #[inline(never)]
    fn after_branch(&mut self, pc: u64, target: u64, cc: Option<u8>) -> Option<Stop> {
        if self.entry_code.as_ref().is_some_and(|entry| entry.has_checked_cut(self.cpu.pc)) {
            // The paid predecessor reached this owner. Do not queue a
            // competing preparation ahead of exact checked dispatch.
            return None;
        }
        if let EntryProofState::Unproved { head, end, epoch } = self.entry_proof {
            if epoch != self.memory.code_epoch() || self.cpu.pc < head || self.cpu.pc > end {
                self.entry_proof = EntryProofState::Off;
            } else if self.cpu.pc == target && target == head && pc == end {
                return None;
            }
        }
        if self.cpu.pc == target && target <= pc
            && matches!(self.entry_proof, EntryProofState::Watch | EntryProofState::Confirm { .. })
        {
            let first = self.entry_proof == EntryProofState::Watch;
            let same = self.entry_proof == EntryProofState::Confirm { head: target, end: pc };
            self.entry_proof = EntryProofState::Off;
            if (first || same) && target >= self.entry && pc - target < 15 * 64
                && let Some((estimate, complete)) = self.window.graph.countdown_work(target, pc, &self.cpu)
                && self.hot.initial_demand(estimate)
            {
                if complete {
                    self.entry_proof = EntryProofState::Offered { end: pc };
                    self.cold_entry = Some(target);
                    return None;
                }
                // One more real lap can expose the alternate arm, without
                // speculative fetch, emission, or an unbounded graph scan.
                if first {
                    self.entry_proof = EntryProofState::Confirm { head: target, end: pc };
                }
            } else if self.code.uses_resident_entries() && (first || same)
                && target >= self.entry && pc - target < 15 * u64::BITS as u64
                && self.window.graph.returned_countdown(target, pc, &self.cpu).is_some_and(|work| self.hot.initial_demand(work))
            {
                // The observed return justifies checking this actual
                // interval. The ordered plan still has to prove every edge.
                self.entry_proof = EntryProofState::Offered { end: pc };
                self.cold_entry = Some(target);
                return None;
            }
        }
        let lap = self.hot.observe_branch(pc, target, self.cpu.pc == target, self.work.retired)?;
        self.review_return(pc, target, cc, lap)
    }

    fn review_return(
        &mut self, pc: u64, target: u64, cc: Option<u8>, returned: crate::execution::loop_observation::LoopReturn,
    ) -> Option<Stop> {
        // An arm in a different page may be the last missing
        // execute grant. Retry once when this edge first returns.
        #[cfg(target_arch = "wasm32")]
        if returned.first && target < pc && pc >> 12 != target >> 12 && self.bind_image(target) {
            return None;
        }
        if returned.review && target < pc && matches!(cc, Some(2..=7)) {
            self.stream = Some((target, pc));
        }
        #[cfg(target_arch = "wasm32")]
        if returned.evaluate_reached && target < pc && self.code.allows_direct_loops()
            && self.prepare_observed_loop(target, pc, cc == Some(5), &returned)
        {
            self.work.promoted += 1;
            return Some(Stop::PreparationRequested { header: target, backedge: pc });
        }
        // A single immutable page can pay for its own lap across
        // short calls. Do not charge the caller or traverse its exits.
        let recurring = returned.recurring && target < pc && target >> 12 == pc >> 12
            && matches!(&self.environment, Environment::Guest(b) if self.window.graph.node_at(target)
                .and_then(|node| self.window.graph.dependency_at(node, target))
                .and_then(|h| b.image_start(target, h, &self.index)).is_some());
        // A removed version can re-enter ordinary planning once,
        // on an actual return in an earned review window.
        if (returned.ordinary || recurring || returned.review && self.code.take_revocation(target))
            && self.prepare_region(target, Some(pc), recurring)
        {
            self.work.promoted += 1;
            return Some(Stop::PreparationRequested { header: target, backedge: pc });
        }
        None
    }
    // Both attempts return true only after consuming work. A refusal at a
    // checked PC stops here, even when another execution path is available.
    fn run_entry(&mut self, left: &mut u32, checked: bool) -> Result<bool, Stop> {
        let pc = self.cpu.pc;
        let ordinary = self.resident_once.is_none() && self.cold_entry.is_none()
            && self.entry_proof != EntryProofState::Bound
            && self.environment.local() && !self.acknowledged_enabled();
        if !checked && !ordinary {
            return Ok(false);
        }
        let Some(entry) = &mut self.entry_code else {
            // The caller tests this very binding before setting checked.
            debug_assert!(!checked);
            return Ok(false);
        };
        let result = entry.run(
            &mut self.cpu, &mut self.memory, &self.index, *left,
            self.entry_proof == EntryProofState::Watch, &mut self.work, &mut self.hot,
        ).map_err(Stop::CutRefused)?;
        let Some((rest, end)) = result.filter(|&(rest, _)| rest < *left) else {
            return if checked { Err(Stop::CutRefused(CutRefusal::Entry)) } else { Ok(false) };
        };

        // Discard hints for this PC only after the checked entry succeeded.
        if checked {
            if self.resident_once == Some(pc) { self.resident_once = None; }
            if self.cold_entry == Some(pc) { self.cold_entry = None; }
        }
        PaidWork::completed(*left - rest).record(left, &mut self.work);
        if self.compile_entries && entry.frontier.binary_search(&self.cpu.pc).is_ok() {
            self.cold_entry = Some(self.cpu.pc);
        }
        if end != 0 || self.work.units >= 64 {
            self.entry_proof = EntryProofState::Off;
            if end != 0 && self.work.units <= 64 && self.cpu.pc >= self.entry
                && let Some(estimate) = entry.demand(&self.cpu, end)
                && self.hot.initial_demand(estimate)
            {
                self.entry_proof = EntryProofState::Offered { end };
                self.cold_entry = Some(self.cpu.pc);
            }
        }
        Ok(true)
    }

    pub(crate) fn can_group(&self) -> bool {
        self.cpu.flags & ((1 << 8) | (1 << 16) | (1 << 18)) == 0
    }

    // Every multi-instruction or multi-element grant ends at the next
    // observable device edge, including an interrupt shadow.
    fn execution_limit(&self, left: u32) -> u32 {
        match &self.environment {
            Environment::Guest(b) => b.grant(self.cpu.flags, self.work.units, left),
            _ => left,
        }
    }

    #[cold]
    #[inline(never)]
    fn acquire_cold_entry(&mut self, entry: u64) -> bool {
        let root = matches!(self.entry_proof, EntryProofState::Offered { .. });
        let before = (self.code.work, self.work.decoded);
        let restored = self.restore_entry(entry);
        if self.catalog.request().is_some() {
            return false;
        }
        if !root && let Some(h) = self.linked.as_mut() {
            h.at = Some(entry);
        }
        let prepared = restored || self.prepare_entry(entry);
        if let Some(h) = self.linked.as_mut() {
            let after = self.code.work;
            let misses = self.work.decoded - before.1;
            h.prepared_decodes += misses;
            if let Some(m) = h.meter.as_mut() {
                m[0] += after.requests - before.0.requests;
                m[1] += after.builds - before.0.builds;
                m[2] += misses;
                m[3] += after.emitted - before.0.emitted;
            }
        }
        if root && !matches!(self.entry_proof, EntryProofState::Unproved { .. }) {
            self.entry_proof = if prepared { EntryProofState::Bound } else { EntryProofState::Off };
        }
        if prepared {
            self.cold_pending = true;
        }
        prepared
    }

    // Only an attempted optimized region enters this path. It is hot once
    // that region is installed, so keep the body separate, not marked cold.
    #[inline(never)]
    fn account_compiled(
        &mut self, execution: &crate::execution::compiled_code::Executed, left: &mut u32, linked: bool,
    ) -> Result<bool, Stop> {
        let ran = execution.retired;
        if execution.paid > 0 {
            PaidWork { paid: execution.paid, retired: ran }.record(left, &mut self.work);
            self.work.tier1_retired += u64::from(ran - execution.assisted);
            self.work.tier1_entries += 1;
        }
        if execution.stack_transfer {
            self.hot.leave();
        }
        if let Some(fault) = &execution.fault {
            if self.deliver_exception(fault) {
                let _ = PaidAttempt::start(left, &mut self.work);
                return Ok(true);
            }
            return Err(TerminalFaultCharge(fault.clone()).stop(&mut self.work));
        }
        if execution.paid > 0 {
            if self.entry_proof == EntryProofState::Bound
                && self.entry_code.as_ref().is_some_and(|entry| entry.has_checked_cut(self.cpu.pc))
            {
                // A compiled grant could not execute a protected member;
                // this was a real outside successor, not its bound cursor.
                self.entry_proof = EntryProofState::Off;
            }
            if linked && let Some(h) = &mut self.linked && h.at.is_some() {
                h.at = Some(self.cpu.pc);
                if execution.outside_direct {
                    self.cold_entry = Some(self.cpu.pc);
                }
            }
            return Ok(true);
        }
        Ok(false)
    }

    #[cfg(target_arch = "wasm32")]
    #[cold]
    #[inline(never)]
    fn prepare_observed_loop(
        &mut self, entry: u64, closing: u64, jnz: bool, returned: &crate::execution::loop_observation::LoopReturn,
    ) -> bool {
        use crate::execution::loop_observation::ReachedLap;
        if !self.static_process || self.linked.is_none() || !self.environment.local()
            || self.acknowledged_enabled() || !self.memory.local_read_scope()
        {
            return false;
        }
        let revisit = if jnz {
            match self.hot.reached_lap(returned, &self.cpu.registers) {
                ReachedLap::Discover => None,
                ReachedLap::Offer(plan) => Some(plan),
                ReachedLap::NoOffer => return false,
            }
        } else if returned.first {
            None
        } else {
            return false;
        };
        let code = &mut self.code;
        if code.ready(entry, &self.index, &self.memory) {
            return false;
        }
        if let Some(plan) = revisit
            && plan.entry == entry
            && self.index.permissions(&plan.dependencies, &self.memory).is_some()
        {
            return code.prepare(plan);
        }
        // Prove the same reached lap before choosing how to execute it.
        // Neither padding nor a long vector body requires an open CFG walk.
        if jnz && let Some(plan) = self.window.graph.observed_register_lap(
            entry, closing, &self.index, true, |pc| code.ready(pc, &self.index, &self.memory),
        ) {
            if let Some(demand) = plan.countdown_demand() {
                if self.hot.initial_demand(demand.work(&self.cpu.registers)) {
                    return code.prepare(plan);
                }
                self.hot.defer_lap(returned, plan, demand);
            }
            return false;
        }
        if !returned.first {
            return false;
        }
        let Some(plan) = self.window.graph.observed_word_copy(
            entry, &self.index, |pc| code.ready(pc, &self.index, &self.memory),
            |shape| {
                // Each of the next complete, taken laps contributes
                // six retirements. Exclude the final untaken branch.
                let count = self.cpu.registers[shape.counter as usize] & shape.width.mask();
                let laps = crate::execution::loop_observation::COLD_WORK.div_ceil(6);
                count > laps && self.cpu.flags & ((1 << 8) | (1 << 18)) == 0
                    && self.memory.stable_copy_prefix(
                        self.cpu.registers[shape.source as usize],
                        self.cpu.registers[shape.destination as usize],
                        laps * 8, &self.index)
            },
        ) else { return false };
        code.prepare(plan)
    }

    // A graph can outlive a page mapping. Discard stale observations
    // before emitting bytes. An asynchronous bind still needs its own
    // check after the host returns the compiled module.
    fn offer_observed(&mut self, plan: crate::compiler::region::Plan) -> bool {
        let entry = plan.entry;
        #[cfg(target_arch = "wasm32")]
        let plan = match self.code.reuse_observed(plan, &self.index, &self.memory) {
            Ok((ticket, slot, cursor)) => {
                self.bind(ticket, slot, cursor);
                return false;
            }
            Err(plan) => plan,
        };
        if !self.code.prepare_observed(plan, &self.index, &self.memory) {
            return false;
        }
        // The same header may also become a bridge while its owner
        // continues resident execution without binding the offer.
        if let Some(id) = self.window.graph.node_at(entry) {
            self.window.graph.requested(id);
        }
        true
    }

    #[cold]
    #[inline(never)]
    fn prepare_region(&mut self, entry: u64, backedge: Option<u64>, local_lap: bool) -> bool {
        if self.rules.mode == crate::cpu::decode::Mode::Protected { return false; }
        let bridge = backedge.is_none();
        // The caller just checked the arriving bridge before recording the offer.
        if !bridge && self.code.ready(entry, &self.index, &self.memory) {
            return false;
        }
        #[cfg(target_arch = "wasm32")]
        let allow_local = !bridge && self.static_process && self.linked.is_some()
            && self.environment.local() && !self.acknowledged_enabled()
            && self.memory.local_read_scope();
        #[cfg(not(target_arch = "wasm32"))]
        let allow_local = false;
        let code = &mut self.code;
        if let Some(end) = backedge
            && let Some(plan) = self.window.graph.observed_register_lap(
                entry, end, &self.index, allow_local,
                |pc| code.ready(pc, &self.index, &self.memory),
            )
            && (plan.owner_local() || plan.is_register_lap())
        {
            return self.offer_observed(plan);
        }
        let Some(plan) = self.window.graph.walk_seen_edges(
            entry, &self.index, allow_local, None, backedge.filter(|_| local_lap), Some(&self.memory),
            |pc| code.ready(pc, &self.index, &self.memory),
        ) else {
            return false;
        };
        if local_lap && !plan.returns_to_entry() { return false; }
        // The walk already stopped at every checked handoff. No need
        // to resolve the final direct branch a second time.
        if plan.handoffs == 0 && !plan.worth_dispatch()
            && !plan.operations.iter().any(|op| matches!(op.rule.instruction, Instruction::Syscall))
            && !plan.returns_to_entry() && (bridge || !plan.has_backedge())
            && !(bridge && self.window.graph.sustained(entry))
        {
            if bridge { self.window.graph.wait_for_edges(&plan); }
            return false;
        }
        self.offer_observed(plan)
    }
    /// A synchronous raw owner may decline optional hot compilation. Progress
    /// then comes from one real resident operation, not repeated preparation at
    /// the same PC. A zero budget preserves this one-operation choice.
    pub fn decline_preparation(&mut self, request: u64) -> bool {
        #[cfg(target_arch = "wasm32")]
        if let Some(declined) = self.decline_handoff(request) {
            return declined;
        }
        if !self.code.decline(request) {
            return false;
        }
        self.cold_pending = false;
        self.resident_once = Some(self.cpu.pc);
        true
    }
    pub fn pending_bytes(&self) -> &[u8] {
        self.code.bytes()
    }
    pub fn pending_request(&self) -> u64 {
        self.code.request()
    }
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn retain_preparation(&mut self, request: u64, artifact: u32) -> bool {
        if request == 0 || self.code.request() != request || artifact == 0 {
            return false;
        }
        if let Some(shape) = self.code.pending_shape() {
            return self.code.retain_shape(artifact, shape);
        }
        let Some(record) = self.code.pending_record(&self.index, &self.rules) else {
            return false;
        };
        self.code.learn(artifact, record)
    }
    /// The owner has filled a private Wasm slot. Only Code::bind may publish
    /// it after rechecking this pending ticket and every live dependency.
    /// An immutable shared recipe is a candidate, never execution permission.
    pub fn bind(
        &mut self,
        request: u64,
        slot: u32,
        #[cfg(target_arch = "wasm32")] cursor: bool,
    ) -> bool {
        #[cfg(target_arch = "wasm32")]
        if !self.validate_handoff_reply(request) {
            return false;
        }
        let entry = self.code.pending_entry();
        let template = self
            .code
            .pending_shape()
            .map(|_| self.code.pending_artifact());
        #[cfg(target_arch = "wasm32")]
        let trace = self.code.pending_trace();
        let was_cold = self.cold_pending;
        self.cold_pending = false;
        let current = request != 0 && self.code.request() == request;
        if !self.code.bind(
            request,
            slot,
            &mut self.index,
            &self.memory,
            #[cfg(target_arch = "wasm32")]
            cursor,
        ) {
            if current {
                if let Some(pc) = entry {
                    self.code.forget_learned(pc);
                    if let Some(id) = template
                        && let Some(offset) = self.relative_pc(pc)
                    {
                        self.code.forget_shape(pc);
                        self.catalog.forget_plan(offset, id);
                    }
                }
            }
            return false;
        }
        if was_cold {
            if let Some(m) = self.linked.as_mut().and_then(|h| h.meter.as_mut()) {
                m[4] += 1;
            }
        }
        #[cfg(target_arch = "wasm32")]
        if trace {
            for window in &self.recent {
                if let Some((code, _)) = &window.cached { code.unlink(entry.unwrap()); }
            }
            return true;
        }
        if let Some((plan, heads)) = entry.and_then(|pc| self.code.bound_plan(pc)) {
            #[cfg(target_arch = "wasm32")]
            if let Environment::Guest(board) = &self.environment
                && let Some(&head) = plan.dependencies.first()
                && let Some(at) = board.image_start(plan.entry, head, &self.index)
            {
                self.rules.image_entries.set(at, Code::image_bucket(plan) as u32);
            }
            for window in &self.recent {
                if let Some((code, _)) = &window.cached {
                    code.unlink(plan.entry);
                    for head in heads.iter().skip(1) {
                        code.unlink(plan.operations[head.ordinal as usize].pc);
                    }
                }
            }
            self.window.graph.compiled(request, plan, heads);
        }
        true
    }
    pub fn released_slot(&mut self) -> Option<u32> {
        self.code.released()
    }
    pub fn entry_version(&self, pc: u64) -> Option<(u64, u64)> {
        self.code.entry(pc)
    }
    pub fn region_work(&self) -> crate::compiler::region::Work {
        self.window.graph.work
    }
    pub fn code_work(&self) -> crate::execution::compiled_code::CompilationCounters {
        self.code.work
    }
    pub fn map_stack(&mut self, base: u64, pages: u32) -> Result<(), Stop> {
        let end = base
            .checked_add(pages as u64 * 4096)
            .ok_or(Stop::Capacity)?;
        self.memory.install_stack(base, pages, &mut self.index, None)
            .map_err(|_| Stop::Capacity)?;
        self.cpu.registers[4] = end;
        Ok(())
    }
}

// Optional checkpointing is compiled out of the standard synchronous artifact.
#[cfg(all(target_arch = "wasm32", feature = "acknowledged-output"))]
pub(crate) mod acknowledged;

#[cfg(not(all(target_arch = "wasm32", feature = "acknowledged-output")))]
impl Engine {
    #[inline(always)]
    fn acknowledged_enabled(&self) -> bool {
        false
    }
    #[inline(always)]
    fn acknowledged_waiting(&self) -> bool {
        false
    }
    #[inline(always)]
    fn acknowledged_checkpoint(&mut self, _: Instruction, _: u64, _: NodeId) -> Option<Stop> {
        None
    }
}


#[cfg(test)]
mod paid_accounting_tests {
    use super::*;

    #[test]
    fn one_grant_or_split_grants_settle_the_same_prefix_before_fault_or_exit() {
        use crate::memory::{EXECUTE, READ, WRITE};
        struct NoOutput;
        impl Io for NoOutput {
            fn write(&mut self, _: u32, _: &[u8]) -> i64 { panic!("unexpected write") }
        }

        for first in [0, 1] {
            // REP STOSB straddles an unmapped page. Retry after mapping it,
            // then exit with the byte just stored (37).
            let mut e = Engine::new(0x1000, 0x3000);
            let code = e.new_frame(&[0xf3, 0xaa, 0x89, 0xc7, 0xb8, 60, 0, 0, 0, 0x0f, 5]);
            e.map(0x1000, code, READ | EXECUTE).unwrap();
            let page = e.new_frame(&[]);
            e.map(0x2000, page, READ | WRITE).unwrap();
            e.cpu.pc = 0x1000;
            e.cpu.registers[0] = 37;
            e.cpu.registers[1] = 2;
            e.cpu.registers[7] = 0x2fff;
            let run = |e: &mut Engine, n| e.run(n, &mut NoOutput);

            assert_eq!(run(&mut e, 0), Stop::Budget);
            if first == 1 {
                assert_eq!(run(&mut e, 1), Stop::Budget);
                assert_eq!((e.cpu.pc, e.work.units, e.work.retired), (0x1000, 1, 0));
            }
            assert!(matches!(run(&mut e, 2 - first), Stop::Fault(Fault { address: 0x3000, .. })));
            assert_eq!(e.memory.read(0x2fff, 1), Ok(37));
            assert_eq!((e.cpu.pc, e.work.units, e.work.retired), (0x1000, 2, 0));
            assert_eq!((e.cpu.registers[1], e.cpu.registers[7]), (1, 0x3000));

            let page = e.new_frame(&[]);
            e.map(0x3000, page, READ | WRITE).unwrap();
            assert_eq!(run(&mut e, 1), Stop::Budget);
            assert_eq!((e.cpu.pc, e.work.units, e.work.retired), (0x1002, 3, 1));
            assert_eq!(e.memory.read(0x3000, 1), Ok(37));
            assert_eq!(run(&mut e, 3), Stop::Exit(37));
            assert_eq!(run(&mut e, 1), Stop::Exit(37));
            assert_eq!((e.work.units, e.work.retired), (6, 4));
        }
    }

    #[test]
    fn terminal_fault_charges_work_without_spending_the_discarded_budget() {
        let fault = Fault { address: 0x2000, access: crate::memory::READ, present: false };
        // The funded case and the edge of the accounting representation.
        // This is settlement only: it does not bind or execute a callback.
        for (grant, retired) in [(1, 0), (7, 6), (7, 7), (u32::MAX, u32::MAX)] {
            let mut engine = Engine::new(0x1000, 4096);
            let mut left = grant;
            let reported = crate::execution::compiled_code::Executed {
                paid: retired, retired, assisted: 0, last_pc: 0x1000, fault: Some(Stop::Fault(fault)),
                stack_transfer: false, outside_direct: false, missing: false,
                #[cfg(target_arch = "wasm32")]
                closing_handoff: None,
            };
            assert_eq!(engine.account_compiled(&reported, &mut left, false), Err(Stop::Fault(fault)));
            assert_eq!(left, grant - retired);
            assert_eq!(engine.work.units, u64::from(retired) + 1);
            assert_eq!(engine.work.retired, u64::from(retired));
            assert_eq!(engine.work.tier1_retired, u64::from(retired));
            assert_eq!(engine.work.tier1_entries, u64::from(retired != 0));
        }
    }
}

#[cfg(test)]
mod checked_cut_mode_tests {
    use super::*;

    #[test]
    fn the_checked_owner_retains_its_effect_and_origin_constraints() {
        let mut engine = Engine::new(0x1000, 4096);
        assert!(!engine.checked_cut_mode());
        engine.static_process();
        engine.code.enable_direct_loops(true);
        assert!(!engine.checked_cut_mode());
        assert!(engine.linked_entries());
        assert!(engine.checked_cut_mode());

        engine.environment = crate::execution::runtime::Environment::Delegated;
        assert!(!engine.checked_cut_mode());
        engine.environment = crate::execution::runtime::Environment::Local;
        engine.memory.address_hook(Some(1));
        assert!(!engine.checked_cut_mode());
        engine.memory.address_hook(None);
        engine.entry_proof = EntryProofState::Bound;
        assert!(!engine.checked_cut_mode());

        // Cold/resident selectors are hints. They are consumed only by a
        // successful checked publication, not by admission or a refusal.
        engine.entry_proof = EntryProofState::Off;
        engine.cold_entry = Some(0x1000);
        engine.resident_once = Some(0x1000);
        assert!(engine.checked_cut_mode());
        assert_eq!(engine.cold_entry, Some(0x1000));
        assert_eq!(engine.resident_once, Some(0x1000));
    }
}

#[cfg(test)]
#[path = "../../../test/unit/execution/runtime/windows.rs"]
mod window_tests;
