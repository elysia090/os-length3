//! Owner-local executable versions. An entry slot is a symbolic guest address,
//! not a naked function pointer. Publication consumes one request identity and
//! revalidates its captured dependencies. Editable CFG views are not guards.
#[cfg(any(target_arch = "wasm32", test))]
mod byte_copy;
#[cfg(target_arch = "wasm32")]
mod word_fold;
#[cfg(any(target_arch = "wasm32", test))]
mod word_copy;
#[cfg(any(test, target_arch = "wasm32"))]
mod fp_math;
#[cfg(target_arch = "wasm32")]
mod fp_tape;
#[cfg(any(target_arch = "wasm32", test))]
mod handoff;
#[cfg(any(test, target_arch = "wasm32"))]
mod returns;
#[cfg(target_arch = "wasm32")]
pub(crate) use handoff::CompletedReturn;
mod template;
#[cfg(target_arch = "wasm32")]
mod resident;
use std::rc::Rc;

fn release(queue: &mut Vec<u32>, slot: Rc<u32>) {
    if let Ok(slot) = Rc::try_unwrap(slot) { queue.push(slot); }
}
use crate::compiler::wasm::template::Shape;
use core::cell::Cell;
use crate::{
    memory::index::{IdImage, RelImage, SpanIndex},
    cpu::Cpu,
    memory::Memory,
    compiler::region::{Head, Plan},
    compiler::wasm::SpanKernel,
};
#[repr(C)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
struct CallFrame<'a> {
    cpu: *mut Cpu,
    memory: *mut Memory,
    scratch: u64,
    last_pc: u64,
    index: *mut SpanIndex,
    dst: u32,
    next: u64,
    #[cfg(target_arch = "wasm32")]
    words: crate::memory::pages::WordView,
    stack_transfer: bool,
    // One-based continuation. Labelled graphs use their selector table,
    // unlabelled plans use the operation ordinal directly.
    short: u16,
    // Each transfer selects the next authorized executable version.
    version: &'a BoundSpan,
    #[cfg(target_arch = "wasm32")]
    chain: Chain<'a>,
    #[cfg(target_arch = "wasm32")]
    repeat_flags: &'a mut Option<(u64, u64)>,
    #[cfg(target_arch = "wasm32")]
    unretired: u32,
    environment: *mut crate::execution::runtime::Environment,
    link: Option<&'a mut crate::execution::runtime::Linked>,
    fault: Option<crate::execution::runtime::Stop>,
    single_mapping: bool,
}

/// A grant borrows its window. Nothing can publish, move or retire a
/// binding until it returns. Keep the prefix and the last actual edge
/// even when the following binding refuses its very first operation.
#[cfg(target_arch = "wasm32")]
#[repr(C)]
struct Chain<'a> {
    id: u32,
    paid: u32,
    last: u64,
    ticket: u64,
    slots: *const Cell<Resolution>,
    window: &'a Code,
    parked: &'a [Box<crate::execution::runtime::Window>],
    end: u64,
    checks: u64,
    missing: bool,
    interrupts_checked: bool,
    // Low two bits identify the expected return, upper bits bound nesting.
    // The saved labels and enclosing tokens live on the Wasm stack.
    continuation: u16,
    expected_pc: u64,
    epochs: (u64, u64),
    graph: &'a mut crate::compiler::region::Graph,
    hot: *mut crate::execution::loop_observation::HotLoops,
    assisted: u32,
    retire_end: u64,
    review: Option<(Option<u8>, crate::execution::loop_observation::LoopReturn)>,
}

pub(crate) const NO_LINK: u32 = u32::MAX;

/// A cold edge resolves its link. A negative link requests a borrowed
/// prefix with NO_LINK. A ready entry is usable for
/// *exactly* this publication and pair of executable epochs. The next
/// visit reads the same resolution directly from generated code.
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
unsafe extern "C" fn sods_region_target(frame: *mut CallFrame, slot: u32) -> u32 {
    let f = unsafe { &mut *frame };
    if slot == NO_LINK {
        return u32::from(f.chain.missing && f.advance_prepared());
    }
    let code = f.chain.window;
    let pc = unsafe { (*f.cpu).pc };
    // The whole grant borrows the active window and the parked ones.
    // A foreign PC uses the same lookup and checks, but its entry index
    // must never be interpreted as a cursor in the active window.
    let target = code.owner(pc, f.chain.parked).and_then(|owner| {
        let start = if std::ptr::eq(owner, code) { code.resolve(pc) } else { owner.target(pc) };
        start.map(|start| (owner, start))
    });
    let cell = &code.recent[slot as usize];
    // An observation has no authority. A sample deliberately misses the
    // ticket comparison, then uses exactly the normal validation below.
    let ticket = if f.chain.ticket == returns::SAMPLE {
        let actual = code.ticket(f.chain.epochs, unsafe { &*f.memory });
        if target.is_some() {
            code.returns.observe(f.version.plan.entry, f.last_pc, pc);
        }
        if code.returns.push((f.last_pc, pc)) { f.chain.ticket = actual; }
        actual
    } else { f.chain.ticket };
    let Some((owner, (id, selector))) = target else {
        // A real absence is stable until publication. Never cache a
        // refused permission or an effect that must return to the owner.
        cell.set(Resolution {
            pc, publication: code.link_generation(), ticket,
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
    cell.set(Resolution {
        publication: code.link_generation(),
        pc, selector: selector as u32,
        id: if std::ptr::eq(owner, code) { id } else { u32::MAX },
        ticket,
        base: next.plan.entry,
        function: *next.function,
        version: core::ptr::from_ref(next) as u32,
    });
    1
}

#[cfg(target_arch = "wasm32")]
impl CallFrame<'_> {
    /// All committed writes invalidate the same cached translations. A
    /// change can cut the old plan while allowing a fresh transfer to the
    /// actual next PC. It never permits a jump inside the stale version.
    fn committed(&mut self, index: &SpanIndex, memory: &Memory) -> u32 {
        let now = (index.code_epoch(), memory.code_epoch());
        // This version may have been checked most recently in another
        // reversible context. Compare with the actual borrowed grant.
        if now == self.chain.epochs { return 1; }
        self.chain.epochs = now;
        if self.chain.ticket != 0 {
            self.chain.ticket = self.chain.window.ticket(now, memory);
            self.words = memory.word_view(now.1);
        }
        3
    }

    /// On a negative link, borrow one checked prefix without leaving
    /// the generated dispatcher. No decoding, graph walk or publication.
    /// Only the next generated transfer chooses another target.
    fn advance_prepared(&mut self) -> bool {
        use crate::{cpu::step::Step, compiler::region::Stamp, execution::runtime::Environment};
        let (cpu, memory, index, hot, environment) = unsafe {
            (&mut *self.cpu, &mut *self.memory, &mut *self.index, &mut *self.chain.hot, &mut *self.environment)
        };
        let Environment::Guest(board) = environment else { return false };
        if !memory.has_word_pages() || self.dst == 0 || self.fault.is_some() { return false; }
        let Some(rows) = self.chain.graph.prepared(cpu.pc, index, memory, board, self.dst) else { return false };
        let stamp = Stamp::current(memory, index);
        let mut core = crate::execution::interpreter::Core { cpu, memory, index, hot, environment, static_process: self.single_mapping };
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
            if dest != row.next() || Stamp::current(core.memory, core.index) != stamp { break; }
        }
        if done == 0 { return false; }
        self.dst -= done;
        self.chain.assisted += done;
        self.chain.missing = false;
        if self.fault.is_some() || stamp != Stamp::current(core.memory, core.index)
            || core.cpu.flags & ((1 << 8) | (1 << 16) | (1 << 18)) != 0 {
            self.chain.ticket = 0;
        }
        true
    }

    /// Finish the last funded instructions of this binding with the ordinary
    /// actions. The ordinal is local to this call. Never fetch, learn a new
    /// edge, or follow a prediction past a changed target or generation.
    #[cold]
    fn finish(&mut self, core: &mut crate::execution::interpreter::Core, count: u32) -> u32 {
        use crate::{cpu::step::Step, compiler::region::{Stamp, Target}, cpu::decode::Instruction};
        let mut ordinal = usize::from(self.short - 1);
        let mut done = 0;
        let stamp = Stamp::current(core.memory, core.index);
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
                if self.link.as_mut().is_some_and(|h| !h.advance(ins, next, dest)) { break; }
            }
            if stamp != Stamp::current(core.memory, core.index) { break; }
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
        assert!(offset_of!(CallFrame, chain.continuation) == CONTINUATION as usize);
        assert!(offset_of!(CallFrame, chain.expected_pc) == EXPECTED_PC as usize);
    };
}
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
struct PreparationRequest {
    heads: Vec<Head>,
    request: u64,
    #[cfg(target_arch = "wasm32")]
    trace: bool,
    permissions: Option<crate::memory::index::Permissions>,
    plan: Plan,
    bytes: Vec<u8>,
    artifact: u32,
    shape: Option<Shape>,
    #[cfg(any(test, target_arch = "wasm32"))]
    joined_sources: Vec<(u64, (u64, u64))>,
}
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
struct BoundSpan {
    #[cfg(target_arch = "wasm32")]
    repeats: crate::execution::runtime::stream::Index,
    overlap: crate::compiler::wasm::entry::Overlap,
    heads: Vec<Head>,
    template: bool,
    function: Rc<u32>,
    artifact: u64,
    plan: Plan,
    permissions: crate::memory::index::Permissions,
    epochs: Cell<(u64, u64)>,
    kernel: Option<SpanKernel>,
    #[cfg(target_arch = "wasm32")]
    fp_tape: Option<Box<fp_tape::Tape>>,
    #[cfg(target_arch = "wasm32")]
    joined_lap: bool,
    #[cfg(target_arch = "wasm32")]
    join_checked_epoch: u64,
    #[cfg(target_arch = "wasm32")]
    join_minimum_remaining: Option<crate::compiler::wasm::HandoffCountdown>,
    pc_ordered: bool,
    #[cfg(target_arch = "wasm32")]
    cursor: ResumeScope,
}

impl BoundSpan {
    #[inline]
    fn authorized(&self, index: &SpanIndex, memory: &Memory, checks: &mut u64) -> bool {
        let now = (index.code_epoch(), memory.code_epoch());
        let (placement, mapping) = self.epochs.get();
        if now == (placement, mapping) { return true; }
        if !self.permissions.recheck(index, memory, &self.plan.dependencies,
            now.1 != mapping, now.0 != placement, checks)
        {
            return false;
        }
        self.epochs.set(now);
        true
    }
}

// The same owner can resume an exact cut in a register-only plan without
// an active linked chain. Side effects keep their original binding scope.
#[cfg(target_arch = "wasm32")]
enum ResumeScope {
    Disabled,
    Linked,
    Owner,
    RegisterRing,
}

#[cfg(target_arch = "wasm32")]
impl ResumeScope {
    fn for_plan(plan: &Plan, enabled: bool, kernel: Option<SpanKernel>) -> Self {
        use crate::{compiler::region::Target, cpu::decode::Instruction};
        if !enabled {
            return Self::Disabled;
        }
        // A tape proves the same ordinal successor at every interior PC,
        // including padding. On a precise refusal no cursor is published.
        if matches!(kernel, Some(SpanKernel::FloatTape(_))) {
            return Self::RegisterRing;
        }
        if !register_only(plan) {
            return if plan.owner_local() { Self::Owner } else { Self::Linked };
        }
        // Each interior instruction has exactly one successor, the next
        // ordinal. Only the terminal branch may exit or wrap to the head.
        if let Some((last, body)) = plan.operations.split_last()
            && matches!(last.rule.instruction, Instruction::Branch(..))
            && matches!(last.taken, Target::Inside(0))
            && matches!(last.fallthrough, Target::Outside(_))
            && body.iter().enumerate().all(|(i, op)| {
                matches!(op.rule.instruction, Instruction::Alu(..) | Instruction::Mov(..) | Instruction::Jump(_) | Instruction::Nop)
                    && matches!(op.taken, Target::Inside(j) if j as usize == i + 1)
            })
        {
            return Self::RegisterRing;
        }
        Self::Owner
    }

    fn allows(&self, linked: bool) -> bool {
        match self {
            Self::Disabled => false,
            Self::Linked => linked,
            Self::Owner | Self::RegisterRing => true,
        }
    }
}

#[cfg(any(target_arch = "wasm32", test))]
fn crosses_protected_start(plan: &Plan, protected: Option<&dyn Fn(u64) -> bool>) -> bool {
    protected.is_some_and(|check| plan.operations.iter().any(|op| check(op.pc)))
}

fn register_only(plan: &Plan) -> bool {
    plan.operations.iter().all(|op| crate::compiler::wasm::register_only(op.rule.instruction))
}

// One relative index for both original entries and their block starts.
// Only the root owns a function, a generation and its permission proof.
#[derive(Clone, Copy)]
enum Start {
    Root(u32),
    Block(u32, u16),
}

struct Entry {
    revoked: bool,
    binding: Option<template::Binding>,
    generation: u64,
    version: Option<BoundSpan>,
    // A trace replaces the root only. All original selectors, receipts
    // and table slots keep their identity, even during a chained call.
    #[cfg(target_arch = "wasm32")]
    trace: Option<Box<Trace>>,
}

#[cfg(target_arch = "wasm32")]
struct Trace {
    span: BoundSpan,
    retired: Cell<bool>,
}

#[cfg(target_arch = "wasm32")]
impl Entry {
    fn trace(&self, index: &SpanIndex, memory: &Memory, checks: &mut u64) -> Option<&BoundSpan> {
        let t = self.trace.as_ref()?;
        if t.retired.get() { return None; }
        if t.span.authorized(index, memory, checks) { return Some(&t.span); }
        // A continuation may still borrow this body. Only retire the
        // selection here. Release the slot at an exclusive boundary.
        t.retired.set(true);
        None
    }
}
#[derive(Default, Clone, Copy, Debug)]
pub struct CompilationCounters {
    pub requests: u64,
    pub builds: u64,
    pub emitted: u64,
    pub bytes: u64,
    pub bindings: u64,
    // Includes retirement and revocation in every window. Bindings alone
    // cannot protect a cached address into a parked arena.
    publication: u64,
    /// Candidate checks scheduled on renewal. A refusal may stop a pass early.
    pub dependency_checks: u64,
}
pub struct Executed {
    pub paid: u32,
    pub retired: u32,
    pub assisted: u32,
    pub last_pc: u64,
    pub fault: Option<crate::execution::runtime::Stop>,
    pub stack_transfer: bool,
    pub outside_direct: bool,
    pub missing: bool,
    #[cfg(target_arch = "wasm32")]
    pub closing_handoff: Option<(u32, u64)>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) review: Option<(Option<u8>, crate::execution::loop_observation::LoopReturn)>,
}
#[cfg(target_arch = "wasm32")]
struct Cursor {
    entry: u32,
    operation: u32,
    generation: u64,
}
/// A candidate is local to a single dispatch. It carries no permission.
/// Validation still belongs to the version about to execute.
pub(crate) struct Dispatch {
    #[cfg(target_arch = "wasm32")]
    direct: Option<(u32, u64)>,
    #[cfg(target_arch = "wasm32")]
    cursor: Option<Cursor>,
}

/// Resolution is per address window. A publication can replace a root
/// or any interior selector. Revocation still goes through validate.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub(crate) struct Resolution {
    pub(crate) pc: u64,
    publication: u64,
    pub(crate) ticket: u64,
    pub(crate) base: u64,
    pub(crate) selector: u32,
    pub(crate) function: u32,
    pub(crate) id: u32,
    pub(crate) version: u32,
}

pub(crate) const SLOT_BITS: u32 = 12;
pub(crate) const SLOT_MASK: u32 = (1 << SLOT_BITS) - 1;

pub struct Code {
    base: u64,
    #[cfg(target_arch = "wasm32")]
    cursor: Option<Cursor>,
    addresses: RelImage<Start>,
    recent: Vec<Cell<Resolution>>,
    // One-sided membership filter. A collision can only cause an extra
    // exact lookup. No hits or permissions are ever inferred from a bit.
    published: Vec<u64>,
    #[cfg(target_arch = "wasm32")]
    returns: returns::History,
    #[cfg(target_arch = "wasm32")]
    stamp: Cell<(u64, (u64, u64))>,
    #[cfg(target_arch = "wasm32")]
    ticket: Cell<u64>,
    // A published table link may retain a version address while new
    // entries are appended. Only retirement can invalidate that address.
    entries: Vec<Box<Entry>>,
    live_entries: usize,
    pending: Option<PreparationRequest>,
    released: Vec<u32>,
    #[cfg(target_arch = "wasm32")]
    resident: Vec<Vec<resident::Resident>>,
    pub work: CompilationCounters,
    learned_addresses: Option<IdImage>,
    length: u32,
    retained_preparations: usize,
    direct_loops: bool,
    resident_entries: bool,
    pub(crate) templates_enabled: bool,
    templates: std::collections::BTreeMap<u32, Shape>,
    learned: Vec<Option<(u32, crate::catalog::preparation_records::PlanRecord)>>,
}
impl Code {
    pub fn new(base: u64, length: u32) -> Self {
        Self {
            base,
            #[cfg(target_arch = "wasm32")]
            cursor: None,
            addresses: RelImage::new_adaptive(length),
            recent: Vec::new(),
            published: Vec::new(),
            #[cfg(target_arch = "wasm32")]
            returns: Default::default(),
            #[cfg(target_arch = "wasm32")]
            stamp: Default::default(),
            #[cfg(target_arch = "wasm32")]
            ticket: Cell::new(0),
            entries: Vec::new(),
            live_entries: 0,
            pending: None,
            released: Vec::new(),
            #[cfg(target_arch = "wasm32")]
            resident: Vec::new(),
            work: CompilationCounters::default(),
            learned_addresses: None,
            length,
            retained_preparations: 0,
            direct_loops: false,
            resident_entries: false,
            templates_enabled: false,
            templates: Default::default(),
            learned: Vec::new(),
        }
    }
    // Only the active window owns the cumulative counters and the queue
    // of slots returned to the host. A cursor never crosses a switch.
    pub(crate) fn switch(self: &mut Box<Self>, base: u64, cached: Option<Box<Self>>) -> Box<Self> {
        let mut previous = cached.unwrap_or_else(|| Box::new(Self::new(base, u32::MAX)));
        debug_assert_eq!(previous.base, base);
        #[cfg(target_arch = "wasm32")]
        { self.cursor = None; }
        std::mem::swap(self, &mut previous);
        self.work = std::mem::take(&mut previous.work);
        self.released = std::mem::take(&mut previous.released);
        #[cfg(target_arch = "wasm32")]
        { self.resident = std::mem::take(&mut previous.resident); }
        previous
    }

    // A new address window can take the storage, never an old link.
    pub(crate) fn recycle_window(&mut self, mut old: Box<Self>, base: u64) -> Box<Self> {
        let mut fresh = Box::new(Self::new(base, u32::MAX));
        if old.length == u32::MAX {
            std::mem::swap(&mut fresh.addresses, &mut old.addresses);
            fresh.addresses.recycle();
            fresh.recent = std::mem::take(&mut old.recent);
            fresh.recent.clear();
        }
        self.retire(old);
        fresh
    }

    pub(crate) fn retire(&mut self, old: Box<Self>) {
        self.work.publication += 1;
        for e in old.entries {
            if let Some(v) = e.version { release(&mut self.released, v.function); }
            #[cfg(target_arch = "wasm32")]
            if let Some(t) = e.trace { release(&mut self.released, t.span.function); }
        }
        #[cfg(target_arch = "wasm32")]
        for body in old.resident.into_iter().flatten() { release(&mut self.released, body.slot); }
    }

    fn offset(&self, pc: u64) -> Option<u32> {
        u32::try_from(pc.checked_sub(self.base)?).ok()
    }
    fn root(&self, pc: u64) -> Option<u32> {
        match self.addresses.get(self.offset(pc)?)? {
            Start::Root(id) => Some(id),
            Start::Block(..) => None,
        }
    }

    // Discovery and dispatch must see the same windows. Local entry
    // numbers are meaningful only with the code table that assigned them.
    #[cfg(target_arch = "wasm32")]
    fn owner<'a>(&'a self, pc: u64, parked: &'a [Box<crate::execution::runtime::Window>]) -> Option<&'a Code> {
        if self.offset(pc).is_some() { Some(self) } else { parked.iter().find_map(|w| w.code_at(pc)) }
    }

    #[inline]
    fn bit(pc: u64) -> (usize, u64) {
        let key = (pc ^ (pc >> 16)) as u16;
        (usize::from(key >> 6), 1 << (key & 63))
    }

    fn note_head(&mut self, pc: u64) {
        if self.published.is_empty() { self.published.resize(1024, 0); }
        let (i, bit) = Self::bit(pc);
        self.published[i] |= bit;
    }

    #[inline]
    fn link_generation(&self) -> u64 { self.work.publication + 1 }

    #[inline]
    fn link_slot(pc: u64) -> usize {
        (pc ^ (pc >> SLOT_BITS)) as usize & SLOT_MASK as usize
    }

    // Each published head can replace an absent or interior target. Only
    // that PC's incoming link is affected, even in a different window.
    pub(crate) fn unlink(&self, pc: u64) {
        if let Some(cell) = self.recent.get(Self::link_slot(pc))
            && cell.get().pc == pc
        { cell.set(Resolution::default()); }
    }

    // A label is only a hint. A rebound root may have a different
    // layout, so resolve against its current selector table and exact PC.
    #[inline]
    fn target(&self, pc: u64) -> Option<(u32, u64)> {
        match self.addresses.get(self.offset(pc)?)? {
            Start::Root(id) => Some((id, 0)),
            Start::Block(id, selector) => {
                let v = self.entries[id as usize].version.as_ref()?;
                let head = v.heads.get(usize::from(selector))?;
                let start = u64::from(head.offset) << 16 | u64::from(selector);
                (v.plan.operations[usize::from(head.ordinal)].pc == pc).then_some((id, start))
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn ticket(&self, epochs: (u64, u64), memory: &Memory) -> u64 {
        // A return to the same execution context can reuse its exact
        // successor. Only the owner of the clock knows which bits describe
        // reversible switches. All other changes retire the whole family.
        let (generation, context) = memory.execution_identity(epochs.1);
        let stamp = (self.work.publication, (epochs.0, generation));
        if self.stamp.get() != stamp || self.ticket.get() == 0 {
            self.ticket.set(self.ticket.get().checked_add(4).expect("exhausted binding stamps"));
            self.stamp.set(stamp);
        }
        self.ticket.get() | context
    }

    /// Keep the actual successor, including a miss. The hint only
    /// replaces the address lookup. Permissions are checked on every hit.
    #[inline(always)]
    fn resolve(&self, pc: u64) -> Option<(u32, u64)> {
        if self.entries.is_empty() { return None; }
        let slot = Self::link_slot(pc);
        let publication = self.link_generation();
        let hit = self.recent[slot].get();
        if hit.pc == pc && hit.publication == publication && publication != 0
        {
            return (hit.id != u32::MAX).then_some((hit.id, u64::from(hit.selector)));
        }
        let (i, bit) = Self::bit(pc);
        if self.published[i] & bit == 0 { return None; }
        let start = self.target(pc);
        self.recent[slot].set(Resolution {
            publication, pc,
            id: start.map_or(u32::MAX, |t| t.0),
            selector: start.map_or(0, |t| t.1 as u32),
            ..Resolution::default()
        });
        start
    }

    /// No CFG generation participates in this check. All executable dependencies
    /// are captured instruction authorizations, including every spanned page.
    fn validate(&mut self, id: u32, index: &SpanIndex, memory: &Memory) -> bool {
        let e = &mut self.entries[id as usize];
        let Some(v) = e.version.as_mut() else {
            return false;
        };
        if v.authorized(index, memory, &mut self.work.dependency_checks) { return true; }
        release(&mut self.released, e.version.take().unwrap().function);
        #[cfg(target_arch = "wasm32")]
        if let Some(t) = e.trace.take() { release(&mut self.released, t.span.function); }
        self.work.publication += 1;
        e.revoked = true;
        self.live_entries -= 1;
        false
    }
    pub(crate) fn take_revocation(&mut self, pc: u64) -> bool {
        let Some(id) = self.root(pc) else { return false; };
        std::mem::take(&mut self.entries[id as usize].revoked)
    }
    pub fn ready(&mut self, pc: u64, index: &SpanIndex, memory: &Memory) -> bool {
        self.resolve(pc).is_some_and(|(id, _)| self.validate(id, index, memory))
    }
    #[inline]
    pub(crate) fn live_entries(&self) -> usize { self.live_entries }
    #[inline]
    pub(crate) fn has_entries(&self) -> bool {
        self.live_entries != 0
    }
    #[inline]
    pub(crate) fn has_preparations(&self) -> bool {
        self.retained_preparations != 0 || !self.templates.is_empty()
    }
    pub(crate) fn has_templates(&self) -> bool {
        !self.templates.is_empty()
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn pending_trace(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| p.trace)
    }
    pub fn pending_entry(&self) -> Option<u64> {
        self.pending.as_ref().map(|p| p.plan.entry)
    }
    /// Selection only. Execution still validates the captured dependencies.
    #[inline]
    pub(crate) fn covers(&self, entry: u64, position: usize, pc: u64) -> bool {
        if !self.has_entries() { return false; }
        if position == 0 && entry == pc {
            return self.resolve(pc).is_some_and(|(id, _)| self.entries[id as usize].version.is_some());
        }
        self.plan(entry)
            .and_then(|p| p.operations.get(position))
            .is_some_and(|op| op.pc == pc)
    }
    pub fn plan(&self, pc: u64) -> Option<&Plan> {
        let id = self.root(pc)?;
        Some(&self.entries[id as usize].version.as_ref()?.plan)
    }

    pub(crate) fn bound_plan(&self, pc: u64) -> Option<(&Plan, &[Head])> {
        let v = self.entries[self.root(pc)? as usize].version.as_ref()?;
        Some((&v.plan, &v.heads))
    }
    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn enable_direct_loops(&mut self, resident_entries: bool) {
        self.direct_loops = true;
        self.resident_entries = resident_entries;
    }

    pub(crate) fn uses_resident_entries(&self) -> bool {
        self.resident_entries
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn allows_direct_loops(&self) -> bool {
        self.direct_loops && self.pending.is_none()
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn reuse_observed(&mut self, plan: Plan, index: &SpanIndex, memory: &Memory) -> Result<(u64,u32,bool), Plan> {
        if self.pending.is_some() || self.entry(plan.entry).is_some() { return Err(plan); }
        let Some(saved) = self.resident.get(resident::Resident::bucket(&plan))
            .and_then(|set| set.iter().rev().find(|saved| saved.accepts(&plan, self.direct_loops)))
            else { return Err(plan) };
        let Some(proof) = index.permissions(&plan.dependencies, memory) else { return Err(plan) };
        let Some(request) = next_request() else { return Err(plan) };
        let (slot, cursor, heads) = (*saved.slot, saved.cursor, saved.heads.clone());
        self.request_reuse(plan, 0, request);
        let pending = self.pending.as_mut().unwrap();
        pending.heads = heads;
        pending.permissions = Some(proof);
        Ok((request, slot, cursor))
    }

    /// Keep the checked cover with the immutable plan until publication.
    pub(crate) fn prepare_observed(&mut self, plan: Plan, index: &SpanIndex, memory: &Memory) -> bool {
        let Some(proof) = index.permissions(&plan.dependencies, memory) else { return false };
        let cursor = register_only(&plan);
        let mut heads = Vec::new();
        let Some(bytes) = plan.compile_for(self.direct_loops, cursor, memory.has_word_pages(), Some(&mut heads))
            else { return false };
        if !self.request_build(plan, bytes, None) { return false; }
        let request = self.pending.as_mut().unwrap();
        request.permissions = Some(proof);
        request.heads = heads;
        true
    }

    pub fn prepare(&mut self, plan: Plan) -> bool {
        let cursor = register_only(&plan);
        self.prepare_with_cursor(plan, cursor)
    }
    pub(crate) fn prepare_with_cursor(&mut self, plan: Plan, cursor: bool) -> bool {
        let Some(bytes) = plan.compile_with_loops(self.direct_loops, cursor) else {
            return false;
        };
        self.request_build(plan, bytes, None)
    }
    fn request_build(&mut self, plan: Plan, bytes: Vec<u8>, shape: Option<Shape>) -> bool {
        let Some(request) = next_request() else {
            return false;
        };
        self.work.requests += 1;
        self.work.builds += 1;
        self.work.emitted += plan.operations.len() as u64;
        self.work.bytes += bytes.len() as u64;
        self.pending = Some(PreparationRequest {
            heads: Vec::new(),
            request,
            permissions: None,
            #[cfg(target_arch = "wasm32")]
            trace: false,
            plan,
            bytes,
            artifact: 0,
            shape,
            #[cfg(any(test, target_arch = "wasm32"))]
            joined_sources: Vec::new(),
        });
        true
    }
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn learn(&mut self, artifact: u32, record: crate::catalog::preparation_records::PlanRecord) -> bool {
        let Some(offset) = self.offset(record.entry) else {
            return false;
        };
        if artifact == 0 {
            return false;
        }
        // This is an unbound content candidate, not a live executable version.
        // A newer recipe at the same entry replaces its slot; exact bytes and
        // current-owner authorization are still checked when that entry is used.
        if let Some(id) = self.learned_addresses.as_ref().and_then(|a| a.get(offset)) {
            let slot = &mut self.learned[id as usize];
            if slot.is_none() {
                self.retained_preparations += 1;
            }
            *slot = Some((artifact, record));
            return true;
        }
        if self.learned.len() + self.templates.len() >= crate::catalog::preparation_records::MAX_PLANS {
            return false;
        }
        if !self
            .learned_addresses
            .get_or_insert_with(|| IdImage::new(self.length))
            .set(offset, self.learned.len() as u32)
        {
            return false;
        }
        self.learned.push(Some((artifact, record)));
        self.retained_preparations += 1;
        true
    }
    /// Immutable content survives successful binding and placement eviction.
    /// It does not itself confer permission or hold a live subscription.
    pub fn learned(&self, pc: u64) -> Option<(u32, crate::catalog::preparation_records::PlanRecord)> {
        let i = self.learned_addresses.as_ref()?.get(self.offset(pc)?)?;
        self.learned[i as usize].clone()
    }
    /// A rejected observation disables only this owner's candidate. The Image's
    /// shared content and other owners are unaffected; ordinary execution remains.
    pub fn forget_learned(&mut self, pc: u64) -> Option<(u32, crate::catalog::preparation_records::PlanRecord)> {
        let i = self.learned_addresses.as_ref()?.get(self.offset(pc)?)?;
        let record = self.learned[i as usize].take()?;
        self.retained_preparations -= 1;
        if self.retained_preparations == 0 {
            self.learned_addresses = None;
            self.learned.clear();
        }
        Some(record)
    }
    pub fn reuse(&mut self, plan: Plan, artifact: u32) -> bool {
        let Some(request) = next_request() else { return false };
        self.request_reuse(plan, artifact, request);
        true
    }

    fn request_reuse(&mut self, plan: Plan, artifact: u32, request: u64) {
        self.work.requests += 1;
        self.pending = Some(PreparationRequest {
            heads: Vec::new(),
            request,
            permissions: None,
            #[cfg(target_arch = "wasm32")]
            trace: false,
            plan,
            artifact,
            bytes: Vec::new(),
            shape: None,
            #[cfg(any(test, target_arch = "wasm32"))]
            joined_sources: Vec::new(),
        });
    }
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn pending_artifact(&self) -> u32 {
        self.pending.as_ref().map(|p| p.artifact).unwrap_or(0)
    }
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn pending_record(
        &self,
        index: &SpanIndex,
        rules: &crate::execution::instruction_rules::RuleStore,
    ) -> Option<crate::catalog::preparation_records::PlanRecord> {
        let pending = self.pending.as_ref()?;
        #[cfg(target_arch = "wasm32")]
        if !pending.joined_sources.is_empty() {
            return None;
        }
        let plan = &pending.plan;
        // Oversized live laps never enter the receipt store. A future
        // owner must supply its own complete, connected dependency chain.
        if plan.owner_local()
            || plan.operations.len() > crate::compiler::region::REGION_LIMIT
            || plan.operations.len() != plan.dependencies.len()
        {
            return None;
        }
        let mut operations = Vec::with_capacity(plan.operations.len());
        for (op, &dependency) in plan.operations.iter().zip(&plan.dependencies) {
            if crate::compiler::wasm::observed_only(op.rule.instruction) { return None; }
            let id = index.get(dependency)?;
            if index.pc(dependency) != Some(op.pc) || rules.rule(id) != op.rule {
                return None;
            }
            operations.push((*op, rules.record_copy(id)));
        }
        Some(crate::catalog::preparation_records::PlanRecord {
            entry: plan.entry,
            operations,
            handoffs: plan.handoffs,
        })
    }
    pub fn bytes(&self) -> &[u8] {
        self.pending
            .as_ref()
            .map(|p| p.bytes.as_slice())
            .unwrap_or(&[])
    }
    pub(crate) fn decline(&mut self, request: u64) -> bool {
        if request == 0 || self.request() != request {
            return false;
        }
        self.pending = None;
        true
    }
    pub fn request(&self) -> u64 {
        self.pending.as_ref().map(|p| p.request).unwrap_or(0)
    }
    pub fn bind(
        &mut self,
        request: u64,
        function: u32,
        index: &mut SpanIndex,
        memory: &Memory,
        #[cfg(target_arch = "wasm32")] cursor: bool,
    ) -> bool {
        // Code content is shareable; permission to call it is not. The
        // request selects this owner's pending plan, and all its captured
        // byte and mapping dependencies must still authorize execution.
        if request == 0 || self.request() != request {
            return false;
        }
        let Some(mut p) = self.pending.take() else {
            return false;
        };
        #[cfg(any(test, target_arch = "wasm32"))]
        if p.joined_sources.iter().any(|&(pc, identity)| {
            self.entry(pc) != Some(identity) || !self.ready(pc, index, memory)
        }) {
            return false;
        }
        #[cfg(target_arch = "wasm32")]
        let keep = !p.trace && p.permissions.is_some() && p.shape.is_none() && memory.has_word_pages()
            && p.joined_sources.is_empty();
        let permissions = match p.permissions.take() {
            Some(proof) => {
                if !index.publish(&p.plan.dependencies, memory, &proof) { return false; }
                proof
            }
            None => {
                let Some(proof) = index.bind(&p.plan.dependencies, memory) else { return false };
                proof
            }
        };
        #[cfg(target_arch = "wasm32")]
        if p.trace && !self.ready(p.plan.entry, index, memory) { return false; }
        let Some(offset) = self.offset(p.plan.entry) else {
            return false;
        };
        if self.recent.is_empty() {
            self.recent.resize_with(SLOT_MASK as usize + 1, Default::default);
        }
        let id = if let Some(Start::Root(id)) = self.addresses.get(offset) {
            id
        } else {
            let id = self.entries.len() as u32;
            if !self.addresses.set(offset, Start::Root(id)) {
                return false;
            }
            self.entries.push(Box::new(Entry {
                revoked: false,
                generation: 0,
                binding: None,
                version: None,
                #[cfg(target_arch = "wasm32")]
                trace: None,
            }));
            id
        };
        let Some(generation) = self.entries[id as usize].generation.checked_add(1) else {
            return false;
        };
        #[cfg(target_arch = "wasm32")]
        let overlay = p.trace;
        #[cfg(not(target_arch = "wasm32"))]
        let overlay = false;
        self.note_head(p.plan.entry);
        for (selector, head) in p.heads.iter().enumerate().skip(1).take_while(|_| !overlay) {
            let pc = p.plan.operations[usize::from(head.ordinal)].pc;
            if let Some(at) = self.offset(pc)
                && !matches!(self.addresses.get(at), Some(Start::Root(_)))
            {
                self.addresses.set(at, Start::Block(id, selector as u16));
                self.note_head(pc);
            }
        }
        let entry = &mut self.entries[id as usize];
        #[cfg(target_arch = "wasm32")]
        if let Some(t) = entry.trace.take() {
            self.work.publication += 1;
            release(&mut self.released, t.span.function);
        }
        if !overlay {
            if let Some(old) = entry.version.take() {
                self.work.publication += 1;
                release(&mut self.released, old.function);
            } else {
                self.live_entries += 1;
            }
            entry.generation = generation;
            entry.revoked = false;
            entry.binding = template::Binding::capture(&p, index);
        }
        let kernel = p.plan.span_kernel(self.direct_loops);
        let function = Rc::new(function);
        #[cfg(target_arch = "wasm32")]
        let function = if keep {
            let i = resident::Resident::bucket(&p.plan);
            if self.resident.len() <= i { self.resident.resize_with(i + 1, Vec::new); }
            let set = &mut self.resident[i];
            // A newly bound trace must not evict another active trace on
            // every address-space switch. Keep the last four uses per set.
            if let Some(pos) = set.iter().position(|saved| *saved.slot == *function) {
                set[pos..].rotate_left(1);
                set.last().unwrap().slot.clone()
            } else {
                if set.len() == 4 { release(&mut self.released, set.remove(0).slot); }
                set.push(resident::Resident::new(&p.plan, self.direct_loops, &p.heads, function.clone(), cursor));
                function
            }
        } else { function };
        let span = BoundSpan {
            #[cfg(target_arch = "wasm32")]
            repeats: Default::default(),
            overlap: Default::default(),
            heads: p.heads,
            template: p.shape.is_some(),
            function,
            artifact: request,
            #[cfg(target_arch = "wasm32")]
            cursor: ResumeScope::for_plan(&p.plan, cursor && !overlay, kernel),
            kernel,
            #[cfg(target_arch = "wasm32")]
            fp_tape: match kernel {
                Some(SpanKernel::FloatTape(shape)) if shape.floating => Some(Box::new(fp_tape::Tape::new(&p.plan, shape))),
                _ => None,
            },
            #[cfg(target_arch = "wasm32")]
            joined_lap: !p.joined_sources.is_empty(),
            #[cfg(target_arch = "wasm32")]
            join_checked_epoch: 0,
            #[cfg(target_arch = "wasm32")]
            join_minimum_remaining: None,
            pc_ordered: p.plan.operations.windows(2).all(|w| w[0].pc < w[1].pc),
            plan: p.plan,
            permissions,
            epochs: Cell::new((index.code_epoch(), memory.code_epoch())),
        };
        self.work.bindings += 1;
        #[cfg(target_arch = "wasm32")]
        if overlay {
            let t = entry.trace.insert(Box::new(Trace { span, retired: Cell::new(false) }));
            let pc = t.span.plan.entry;
            self.publish_root(id, &self.entries[id as usize].trace.as_ref().unwrap().span, memory);
            debug_assert_eq!(self.root(pc), Some(id));
            return true;
        }
        entry.version = Some(span);
        let v = self.entries[id as usize].version.as_ref().unwrap();
        self.unlink(v.plan.entry);
        for h in v.heads.iter().skip(1) {
            self.unlink(v.plan.operations[h.ordinal as usize].pc);
        }
        #[cfg(target_arch = "wasm32")]
        if !matches!(v.kernel, Some(SpanKernel::FloatTape(_))) && memory.has_word_pages() {
            // The host has already installed the function. Publish the
            // selector and its precise, checked binding in the same turn.
            let ticket = self.ticket(v.epochs.get(), memory);
            let publish = |pc, selector| {
                self.recent[Self::link_slot(pc)].set(Resolution {
                    publication: self.link_generation(), pc, ticket, id, selector,
                    base: v.plan.entry, function: *v.function,
                    version: core::ptr::from_ref(v) as u32,
                });
            };
            for (s, head) in v.heads.iter().enumerate().skip(1) {
                let pc = v.plan.operations[head.ordinal as usize].pc;
                if self.offset(pc).is_some() && self.root(pc).is_none() {
                    publish(pc, u32::from(head.offset) << 16 | s as u32);
                }
            }
            publish(v.plan.entry, 0);
        }
        true
    }
    #[cfg(target_arch = "wasm32")]
    fn publish_root(&self, id: u32, v: &BoundSpan, memory: &Memory) {
        let pc = v.plan.entry;
        self.recent[Self::link_slot(pc)].set(Resolution {
            publication: self.link_generation(), pc, ticket: self.ticket(v.epochs.get(), memory),
            id, selector: 0, base: pc, function: *v.function, version: core::ptr::from_ref(v) as u32,
        });
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn prepare_trace(&mut self, plan: Plan, index: &SpanIndex, memory: &Memory) -> bool {
        if !memory.has_word_pages() || !self.ready(plan.entry, index, memory)
            || self.root(plan.entry).is_none() || plan.span_kernel(self.direct_loops).is_some()
            || !self.prepare_observed(plan, index, memory) { return false; }
        self.pending.as_mut().unwrap().trace = true;
        true
    }

    pub fn entry(&self, pc: u64) -> Option<(u64, u64)> {
        let id = self.root(pc)?;
        let e = &self.entries[id as usize];
        Some((e.generation, e.version.as_ref()?.artifact))
    }
    pub fn released(&mut self) -> Option<u32> {
        self.released.pop()
    }
    /// Resolve before building a call frame or borrowing the machine.
    /// A miss is the ordinary continuation of an uncompiled prefix.
    #[inline(always)]
    pub(crate) fn dispatch(&mut self, pc: u64) -> Option<Dispatch> {
        #[cfg(not(target_arch = "wasm32"))]
        { let _ = pc; None }
        #[cfg(target_arch = "wasm32")]
        {
            if !self.has_entries() { return None; }
            let direct = self.resolve(pc);
            let cursor = self.cursor.take();
            (direct.is_some() || cursor.is_some()).then_some(Dispatch { direct, cursor })
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn run(
        &mut self,
        dispatch: Dispatch,
        core: crate::execution::interpreter::Core<'_>,
        budget: u32,
        linked: bool,
        link: Option<&mut crate::execution::runtime::Linked>,
        protected: Option<&crate::compiler::wasm::entry::Binding>,
        group: bool,
        parked: &[Box<crate::execution::runtime::Window>],
        graph: &mut crate::compiler::region::Graph,
        work: &crate::execution::instruction_rules::Work,
        repeat_flags: &mut Option<(u64, u64)>,
    ) -> Option<Executed> {
        // The cursor is a separate continuation hint. A budget cut
        // can only select the exact successor in the same bound version.
        // A real entry always wins and both routes revalidate every dependency.
        let crate::execution::interpreter::Core { cpu, memory, index, hot, environment, static_process: single_mapping } = core;
        let Dispatch { direct, cursor } = dispatch;
        #[cfg(target_arch = "wasm32")]
        let resume_joined_lap = cursor.as_ref().is_some_and(|c| {
            self.entries.get(c.entry as usize).is_some_and(|e| {
                e.generation == c.generation && e.version.as_ref().is_some_and(|v| {
                    v.joined_lap && v.plan.operations.get(c.operation as usize).is_some_and(|op| op.pc == cpu.pc)
                })
            })
        }) && linked && self.validate(cursor.as_ref().unwrap().entry, index, memory);
        let (id, scratch) = if let Some(start) = direct.filter(|&(id, _)| !resume_joined_lap && self.validate(id, index, memory)) {
            start
        } else {
            let c = cursor?;
            let e = &self.entries[c.entry as usize];
            let version = e.version.as_ref()?;
            let plan = &version.plan;
            // Only an exact cut in the same live generation is resumable.
            if e.generation != c.generation || !version.cursor.allows(linked)
                || plan.operations.get(c.operation as usize)?.pc != cpu.pc
            {
                return None;
            }
            let delta = u32::try_from(cpu.pc.checked_sub(plan.entry)?).ok()?;
            if !resume_joined_lap && !self.validate(c.entry, index, memory) {
                return None;
            }
            (c.entry, u64::from(delta) << 32 | u64::from(c.operation))
        };
        let entry = &self.entries[id as usize];
        let v = entry.version.as_ref().unwrap();
        let v = if scratch == 0 && group && !linked && protected.is_none()
            && entry.trace.as_ref().is_some_and(|t| !t.retired.get())
        {
            entry.trace(index, memory, &mut self.work.dependency_checks).unwrap_or_else(|| {
                self.publish_root(id, v, memory);
                v
            })
        } else { v };
        // The emitted plan may take nonmonotone control and batch laps.
        // Reject an intersecting placement before handing it the CPU; the
        // central dispatcher can still advance the unprotected next start.
        if let Some(owner) = protected
            && v.overlap.check(owner.protection_revision(), || {
                crosses_protected_start(&v.plan, Some(&|pc| owner.has_checked_cut(pc)))
            })
        {
            return None;
        }
        if matches!(v.kernel,Some(SpanKernel::FloatTape(_))) && !memory.local_read_scope() {
            return None;
        }
        // Stable addresses still need a live ticket. Revoking a binding
        // or changing its executable context expires the borrowed link.
        let mut frame = CallFrame {
            cpu,
            memory,
            scratch,
            // The entry base is consumed before the first instruction.
            // A nonempty prefix overwrites it with the actual last PC.
            last_pc: v.plan.entry,
            index,
            fault: None,
            single_mapping,
            dst: 0,
            next: 0,
            // A linked transfer owes a notification to its owner.
            words: if link.is_none() { memory.word_view(v.epochs.get().1) } else { Default::default() },
            version: v,
            environment,
            link,
            stack_transfer: false,
            short: 0,
            repeat_flags, unretired: 0,
            chain: Chain {
                window: self, parked, end: work.units.wrapping_add(u64::from(budget)), slots: self.recent.as_ptr(),
                retire_end: work.retired.wrapping_add(u64::from(budget)), review: None,
                ticket: if group && !linked && protected.is_none() {
                    if self.returns.due() { returns::SAMPLE } else { self.ticket(v.epochs.get(), memory) }
                } else { 0 },
                id, paid: 0, last: 0, checks: 0, missing: false,
                interrupts_checked: cpu.flags & 512 != 0, epochs: v.epochs.get(),
                graph, hot, assisted: 0,
                continuation: 0, expected_pc: 0,
            },
        };
        // The embedding only installs the exact requested module's export.
        let run: unsafe extern "C" fn(*mut CallFrame, u32) -> u32 =
            unsafe { std::mem::transmute(*v.function) };
        let tail = unsafe { run(&mut frame, budget) };
        let direct_paid = frame.chain.paid + tail;
        let id = frame.chain.id;
        let v = frame.version;
        // A backedge can spend the last instruction exactly. Restore the
        // next PC even when there is no remaining prefix to execute.
        if frame.short != 0 && !v.heads.is_empty() {
            let head = v.heads[usize::from(frame.short - 1)];
            frame.short = head.ordinal + 1;
            cpu.pc = v.plan.operations[usize::from(head.ordinal)].pc;
        }
        let paid = if frame.short != 0 && direct_paid < budget {
            let mut core = crate::execution::interpreter::Core {
                cpu, memory, index, hot, environment, static_process: single_mapping,
            };
            direct_paid + frame.finish(&mut core, budget - direct_paid)
        } else {
            direct_paid
        };
        let retired = paid - frame.unretired;
        if paid == frame.chain.paid && retired != 0 {
            frame.last_pc = frame.chain.last;
        }
        // Last-op exits are O(1). An early taken conditional in an ordered
        // cold prefix is identified by binary search in its immutable plan.
        // Don't scan operations, request code on a mere cut, or assume that
        // the branch's unchosen destination is the actual successor.
        use crate::{
            compiler::region::{ExitKind, Target},
            cpu::decode::Instruction as I,
        };
        let last = v.plan.operations.last();
        let completed = retired != 0 && last.is_some_and(|op| op.pc == frame.last_pc);
        let ring = matches!(v.cursor, ResumeScope::RegisterRing);
        let outside_direct = linked
            && retired != 0
            && (completed || !ring)
            && {
                let selected = if completed {
                    last
                } else if v.pc_ordered {
                    v.plan
                        .operations
                        .binary_search_by_key(&frame.last_pc, |op| op.pc)
                        .ok()
                        .map(|i| &v.plan.operations[i])
                } else {
                    None
                };
                selected.is_some_and(|op|matches!(op.rule.instruction,I::Branch(..)|I::Jump(_)) &&
                [op.taken,op.fallthrough].iter().any(|t|matches!(t,Target::Outside(e) if e.kind==ExitKind::Cold && e.pc==cpu.pc)))
            };
        let mut resume = None;
        if id != u32::MAX && v.cursor.allows(linked) && paid == budget && !frame.stack_transfer && !outside_direct
            && frame.fault.is_none() && v.pc_ordered && cpu.pc > v.plan.entry
        {
            let ops = &v.plan.operations;
            let next = if ring {
                // The low word of the entry scratch holds the starting
                // ordinal. Subtract the first suffix before wrapping; even
                // a u32::MAX grant cannot overflow. Check the actual PC.
                let start = scratch as u32;
                let n = ops.len() as u32;
                let suffix = n - start;
                let i = if retired < suffix { start + retired } else { (retired - suffix) % n };
                (ops[i as usize].pc == cpu.pc).then_some(i)
            } else {
                ops.binary_search_by_key(&cpu.pc, |op| op.pc).ok().map(|i| i as u32)
            };
            if let Some(operation) = next {
                resume = Some(Cursor {
                    entry: id,
                    operation,
                    generation: self.entries[id as usize].generation,
                });
            }
        }
        let execution = Executed {
            #[cfg(target_arch = "wasm32")]
            closing_handoff: (linked && completed && frame.fault.is_none() && !v.joined_lap
                && (v.join_checked_epoch != self.work.bindings || v.join_minimum_remaining.is_some_and(|countdown| {
                    countdown.should_compile(&cpu.registers)
                })) && last.is_some_and(|op| {
                matches!(op.rule.instruction, I::Branch(5, ..))
                    && matches!(op.taken, Target::Outside(e) if e.pc == cpu.pc && matches!(e.kind, ExitKind::Handoff | ExitKind::Cold))
                    && matches!(op.fallthrough, Target::Outside(e) if e.pc != cpu.pc)
            })).then(|| (id, self.entries[id as usize].generation)),
            review: frame.chain.review,
            missing: frame.chain.missing,
            assisted: frame.chain.assisted,
            stack_transfer: frame.stack_transfer,
            outside_direct,
            paid,
            retired,
            last_pc: frame.last_pc,
            fault: frame.fault,
        };
        // At the exact end of a grant transfer() cannot call the resolver.
        // Count the real exit once, even for a one-instruction budget.
        if frame.chain.ticket == returns::SAMPLE && paid == budget && paid > frame.chain.paid && retired != 0
            && execution.fault.is_none()
        {
            self.returns.push((execution.last_pc, cpu.pc));
        }
        let transferred = frame.chain.paid;
        self.work.dependency_checks += frame.chain.checks;
        if group { self.returns.charge(transferred, paid); }
        self.cursor = resume;
        Some(execution)
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn run(
        &mut self,
        _: Dispatch,
        _: crate::execution::interpreter::Core<'_>,
        _: u32,
        _: bool,
        _: Option<&mut crate::execution::runtime::Linked>,
        _: Option<&crate::compiler::wasm::entry::Binding>,
        _: bool,
        _: &[Box<crate::execution::runtime::Window>],
        _: &mut crate::compiler::region::Graph,
        _: &crate::execution::instruction_rules::Work,
        _: &mut Option<(u64, u64)>,
    ) -> Option<Executed> {
        None
    }
}
fn next_request() -> Option<u64> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_update(
        std::sync::atomic::Ordering::Relaxed,
        std::sync::atomic::Ordering::Relaxed,
        |n| n.checked_add(1),
    )
    .ok()
}
/// The generated module calls this Wasm export directly, not through a JS guest
/// semantics callback. A failure deoptimizes before the attempted load; resident
/// execution reports the precise fault using the same memory implementation.
#[cfg(target_arch = "wasm32")]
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
    match unsafe { &*memory }.read(address, length as usize) {
        Ok(value) => {
            unsafe { *out = value };
            1
        }
        Err(_) => 0,
    }
}
/// Opt-in success value 2 promises stable RAM only until this generated call
/// returns, subject to the emitter's no-store, invariant-address proof. The
/// ordinary export retains its 0/1 ABI for old code and for direct consumers.
#[cfg(target_arch = "wasm32")]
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
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
unsafe extern "C" fn sods_region_effect(
    frame: *mut CallFrame, ordinal: u32, a: u64, b: u64, flags: u64,
) -> u32 {
    use crate::cpu::decode::{Instruction, Operand};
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
            let mut stream = crate::execution::interpreter::Repetition {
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
        Instruction::Branch(..) => {
            let tail = ordinal as usize;
            let plan = &version.plan;
            let Some(lap) = version.repeats.get(plan, tail) else { return 0 };
            let (cpu, memory) = unsafe { (&mut *frame.cpu, &mut *frame.memory) };
            cpu.flags = flags;
            let Some((paid, last, next)) = lap.apply(plan, tail, cpu, memory, a as u32, b) else { return 0 };
            if paid == a as u32 {
                frame.scratch = last;
                frame.next = next;
            }
            return paid;
        }
        ins @ (Instruction::VectorLoad(..) | Instruction::VectorStore(..)
        | Instruction::VectorBinary(..) | Instruction::VectorHalf(..)) => {
            let (cpu, memory, index) = unsafe { (&mut *frame.cpu, &mut *frame.memory, &mut *frame.index) };
            if let Err(fault) = ins.vector_memory(cpu, memory, index, a) {
                frame.fault = Some(fault);
                return 0;
            }
            return frame.committed(index, memory);
        }
        Instruction::Syscall => {
            let crate::execution::runtime::Environment::Guest(board) = (unsafe { &mut *frame.environment }) else { return 0 };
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
            return 2;
        }
        Instruction::System(control) => {
            use crate::cpu::decode::System;
            let crate::execution::runtime::Environment::Guest(board) = (unsafe { &mut *frame.environment }) else { return 0 };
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
                        (sp, flags)
                    })
                }
                System::Interrupt(true) => board.enable_interrupts(flags, now).map(|f| (0, f)),
                System::SwapGs => board.swap_gs(unsafe { &mut (*frame.cpu).gs_base }).map(|()| (0, flags)),
                System::CpuId => {
                    crate::machine::Board::cpuid(unsafe { &mut *frame.cpu }, a as u32);
                    Ok((0, flags))
                }
                System::Msr(write) => board.msr(unsafe { &mut *frame.cpu }, a as u32, write, b)
                    .map(|value| (value, flags)),
                System::Tsc => Ok((now, flags)),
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
                    if enable && !frame.chain.interrupts_checked
                        || (next ^ flags) & ((1 << 8) | (1 << 16) | (1 << 18)) != 0
                    {
                        frame.chain.ticket = 0;
                        return 2;
                    }
                    if matches!(control, System::Breakpoint | System::InterruptReturn | System::Sysret | System::Msr(true) | System::Control(true, ..) | System::VerifySegment(..)) {
                        let state = frame.committed(unsafe { &*frame.index }, unsafe { &*frame.memory });
                        return if matches!(control, System::Breakpoint | System::InterruptReturn | System::Sysret) { 2 } else { state };
                    }
                }
                Err(fault) => { frame.fault = Some(fault); return 0; }
            }
        }
        ins @ (Instruction::Call(_) | Instruction::Return(_) | Instruction::Indirect(..)) => {
            let memory = unsafe { &mut *frame.memory };
            let index = unsafe { &mut *frame.index };
            let next = op.pc.wrapping_add(u64::from(op.rule.length));
            let pair = memory.stack_control(ins, next, a, b, crate::cpu::decode::Width::Qword, index);
            let (sp, target) = match pair {
                Ok(pair) => pair,
                Err(fault) => { frame.fault = Some(crate::execution::runtime::Stop::Fault(fault)); return 0; }
            };
            frame.scratch = sp;
            frame.next = target;
            frame.stack_transfer = true;
            // Only a clean target mismatch may stay inside this plan.
            let committed = frame.committed(index, memory);
            if frame.link.as_mut().is_some_and(|h| !h.advance(ins, next, target))
                || committed != 1
            { return 3; }
            if !matches!(op.taken, crate::compiler::region::Target::Inside(i)
                    if version.plan.operations[i as usize].pc == target)
            {
                return 2;
            }
        }
        ins @ (Instruction::Exchange(w, Operand::Memory(_), _)
        | Instruction::ExchangeAdd(w, Operand::Memory(_), _)
        | Instruction::CompareExchange(w, Operand::Memory(_), _)) => {
            let memory = unsafe { &mut *frame.memory };
            let index = unsafe { &mut *frame.index };
            match memory.exchange_word(ins, w, a, b, frame.scratch, flags, index) {
                Ok((old, next)) => {
                    frame.scratch = old;
                    unsafe { (*frame.cpu).flags = next; }
                }
                Err(fault) => { frame.fault = Some(crate::execution::runtime::Stop::Fault(fault)); return 0; }
            }
            return frame.committed(index, memory);
        }
        Instruction::Divide(signed, w, _) => {
            // The final input carries DX. DIV preserves our incoming flags.
            let Some((q, r)) = Cpu::divide(signed, w, a, flags, b) else {
                frame.fault = Some(crate::execution::runtime::Stop::DivideError);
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
            let Some((w, _, _)) = crate::compiler::wasm::word_store(ins) else { return 0 };
            let memory = unsafe { &mut *frame.memory };
            let index = unsafe { &mut *frame.index };
            let bytes = (w.bits() / 8) as usize;
            let update = if matches!(ins, Instruction::Alu(..) | Instruction::BitTest(..) | Instruction::Shift(..)) {
                let old = match memory.read_for_update(a, bytes) {
                    Ok(v) => v,
                    Err(fault) => { frame.fault = Some(crate::execution::runtime::Stop::Fault(fault)); return 0; }
                };
                Some(match ins {
                    Instruction::Alu(kind, ..) => Cpu::arithmetic_result(flags, kind, w, old, b),
                    Instruction::BitTest(kind, ..) => Cpu::bit_test(kind, w, flags, old, b),
                    Instruction::Shift(kind, ..) => Cpu::shift_result(flags, kind, w, old, b),
                    _ => unreachable!(),
                })
            } else { None };
            let value = match op.rule.instruction {
                Instruction::PushFlags(_) => flags & crate::cpu::PUSHF_MASK,
                _ => update.map_or(b, |(v, _)| v),
            };
            if let Err(fault) = memory.write(a, bytes, value, index) {
                frame.fault = Some(crate::execution::runtime::Stop::Fault(fault));
                return 0;
            }
            if let Some((_, next)) = update {
                unsafe { (*frame.cpu).flags = next; }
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
/// A negotiated short template can stage operands only from its own plan.
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
unsafe extern "C" fn sods_region_stack(frame: *mut CallFrame, first: u64, second: u64) -> u32 {
    let frame = unsafe { &mut *frame };
    if frame.version.template {
        return u32::from(template::stage(frame, first, second).is_some());
    }
    if let Some(kernel) = frame.version.kernel {
        let Ok(budget) = u32::try_from(first) else { return 0 };
        if second != 0 {
            return 0;
        }
        return match kernel {
            SpanKernel::ByteCopy(shape) => byte_copy::execute(frame, budget, shape),
            SpanKernel::WordFold(shape) => word_fold::execute(frame, budget, shape),
            SpanKernel::WordCopy(shape) => word_copy::execute(frame, budget, shape),
            SpanKernel::FloatTape(_) => fp_tape::execute(frame, budget),
        };
    }
    let memory = unsafe { &mut *frame.memory };
    let index = unsafe { &mut *frame.index };
    match memory.stack_word(first, second, frame.single_mapping, index) {
        Ok(()) => frame.committed(index, memory),
        Err(fault) => {
            frame.fault = Some(crate::execution::runtime::Stop::Fault(fault));
            0
        }
    }
}
#[cfg(test)]
#[path = "../../../test/unit/execution/compiled_code.rs"]
mod tests;
