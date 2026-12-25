//! Owner-local executable versions. An entry slot is a symbolic guest address,
//! not a naked function pointer. Publication consumes one request identity and
//! revalidates its captured dependencies. Editable CFG views are not guards.
mod byte_copy;
mod word_loop;
mod fp_math;
mod fp_tape;
mod handoff;
mod returns;
pub(crate) use handoff::CompletedReturn;
mod template;
mod resident;
mod frame;
use frame::*;
pub(crate) use frame::{frame_offset, NO_LINK};
use std::rc::Rc;

fn release(queue: &mut Vec<u32>, slot: Rc<u32>) {
    if let Ok(slot) = Rc::try_unwrap(slot) { queue.push(slot); }
}
use crate::jit::template::Shape;
use core::cell::Cell;
use crate::{
    mem::index::{IdImage, RelImage, SpanIndex},
    arch::x86::Cpu,
    mem::Memory,
    jit::region::{Head, Plan},
    jit::SpanKernel,
};
struct PreparationRequest {
    heads: Vec<Head>,
    request: u64,
    trace: bool,
    permissions: Option<crate::mem::index::Permissions>,
    plan: Plan,
    bytes: Vec<u8>,
    artifact: u32,
    shape: Option<Shape>,
    joined_sources: Vec<(u64, (u64, u64))>,
}
struct BoundSpan {
    repeats: crate::exec::stream::Index,
    overlap: crate::jit::entry::Overlap,
    heads: Vec<Head>,
    template: bool,
    function: Rc<u32>,
    artifact: u64,
    plan: Plan,
    permissions: crate::mem::index::Permissions,
    epochs: Cell<(u64, u64)>,
    kernel: Option<SpanKernel>,
    fp_tape: Option<Box<fp_tape::Tape>>,
    joined_lap: bool,
    join_checked_epoch: u64,
    join_minimum_remaining: Option<crate::jit::HandoffCountdown>,
    pc_ordered: bool,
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
enum ResumeScope {
    Disabled,
    Linked,
    Owner,
    RegisterRing,
}

impl ResumeScope {
    fn for_plan(plan: &Plan, enabled: bool, kernel: Option<SpanKernel>) -> Self {
        use crate::{jit::region::Target, arch::x86::decode::Instruction};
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

fn crosses_protected_start(plan: &Plan, protected: Option<&dyn Fn(u64) -> bool>) -> bool {
    protected.is_some_and(|check| plan.operations.iter().any(|op| check(op.pc)))
}

fn register_only(plan: &Plan) -> bool {
    plan.operations.iter().all(|op| crate::jit::register_only(op.rule.instruction))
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
    /// Exits of this version that went back to the dispatcher, because its
    /// body cannot follow a link.
    detours: u32,
    binding: Option<template::Binding>,
    generation: u64,
    version: Option<BoundSpan>,
    // A trace replaces the root only. All original selectors, receipts
    // and table slots keep their identity, even during a chained call.
    trace: Option<Box<Trace>>,
}

struct Trace {
    span: BoundSpan,
    retired: Cell<bool>,
}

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
    // The same for code in the upper half alone. No link from there into a
    // lower window outlives one transfer, so retired lower code leaves
    // every kernel link valid.
    upper_publication: u64,
    /// Candidate checks scheduled on renewal. A refusal may stop a pass early.
    pub dependency_checks: u64,
    /// Links resolved by the owner for generated transfers.
    pub resolutions: u64,
}
impl CompilationCounters {
    fn expire(&mut self, upper: bool) {
        self.publication += 1;
        self.upper_publication += u64::from(upper);
    }
    fn published(&self, upper: bool) -> u64 {
        if upper { self.upper_publication } else { self.publication }
    }
}
pub struct Executed {
    pub paid: u32,
    pub retired: u32,
    pub assisted: u32,
    pub last_pc: u64,
    pub fault: Option<crate::exec::Stop>,
    pub stack_transfer: bool,
    pub outside_direct: bool,
    pub missing: bool,
    /// The body left without asking for a link.
    pub detour: bool,
    pub closing_handoff: Option<(u32, u64)>,
    pub(crate) review: Option<(Option<u8>, crate::exec::profile::LoopReturn)>,
}
struct Cursor {
    entry: u32,
    operation: u32,
    generation: u64,
}
/// A candidate is local to a single dispatch. It carries no permission.
/// Validation still belongs to the version about to execute.
pub(crate) struct Dispatch {
    direct: Option<(u32, u64)>,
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
    // The link function moves this pair to the frame as one word.
    pub(crate) version: u32,
    pub(crate) id: u32,
    // A transfer into another window's code continues with that window's
    // links and ticket. Zero slots keeps the current table.
    pub(crate) next_ticket: u64,
    pub(crate) next_slots: u32,
    _pad: u32,
}

/// A ticket no binding ever carries: the link serves one transfer only.
pub(crate) const ONCE: u64 = 2;

// Exec reaches a few thousand distinct kernel link targets; 4,096
// slots evicted about 900 live links per exec.
pub(crate) const SLOT_BITS: u32 = 14;
pub(crate) const SLOT_MASK: u32 = (1 << SLOT_BITS) - 1;

pub struct Code {
    // A proved exit beyond the last grant asks for this many units.
    pub(super) wanted: Cell<u32>,
    base: u64,
    cursor: Option<Cursor>,
    addresses: RelImage<Start>,
    recent: Vec<Cell<Resolution>>,
    // One-sided membership filter. A collision can only cause an extra
    // exact lookup. No hits or permissions are ever inferred from a bit.
    published: Vec<u64>,
    returns: returns::History,
    stamp: Cell<(u64, (u64, u64))>,
    ticket: Cell<u64>,
    // A published table link may retain a version address while new
    // entries are appended. Only retirement can invalidate that address.
    entries: Vec<Box<Entry>>,
    live_entries: usize,
    pending: Option<PreparationRequest>,
    released: Vec<u32>,
    resident: Vec<Vec<resident::Resident>>,
    pub work: CompilationCounters,
    learned_addresses: Option<IdImage>,
    length: u32,
    retained_preparations: usize,
    direct_loops: bool,
    resident_entries: bool,
    pub(crate) templates_enabled: bool,
    templates: std::collections::BTreeMap<u32, Shape>,
    learned: Vec<Option<(u32, crate::cache::preparation_records::PlanRecord)>>,
}
impl Code {
    pub fn new(base: u64, length: u32) -> Self {
        Self {
            wanted: Cell::new(0),
            base,
            cursor: None,
            addresses: RelImage::new_adaptive(length),
            recent: Vec::new(),
            published: Vec::new(),
            returns: Default::default(),
            stamp: Default::default(),
            ticket: Cell::new(0),
            entries: Vec::new(),
            live_entries: 0,
            pending: None,
            released: Vec::new(),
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
        { self.cursor = None; }
        std::mem::swap(self, &mut previous);
        self.work = std::mem::take(&mut previous.work);
        self.released = std::mem::take(&mut previous.released);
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
        self.work.expire(old.upper());
        for e in old.entries {
            if let Some(v) = e.version { release(&mut self.released, v.function); }
            if let Some(t) = e.trace { release(&mut self.released, t.span.function); }
        }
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
    fn owner<'a>(&'a self, pc: u64, parked: &'a [Box<crate::exec::Window>]) -> Option<&'a Code> {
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
    fn link_generation(&self) -> u64 { self.work.published(self.upper()) + 1 }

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
    // A tree bound at the same root takes nobody in its middle.
    #[inline]
    fn target(&self, pc: u64) -> Option<(u32, u64)> {
        match self.addresses.get(self.offset(pc)?)? {
            Start::Root(id) => Some((id, 0)),
            Start::Block(id, selector) => {
                let v = self.entries[id as usize].version.as_ref()?;
                let head = v.heads.get(usize::from(selector))?;
                let start = u64::from(head.offset) << 16 | u64::from(selector);
                (head.open && v.plan.operations[usize::from(head.ordinal)].pc == pc).then_some((id, start))
            }
        }
    }

    fn ticket(&self, epochs: (u64, u64), memory: &Memory) -> u64 {
        self.ticket_at(&self.work, epochs, memory)
    }

    // Code in the upper half is checked by the upper translation
    // generation only, which a new lower root does not advance.
    fn upper(&self) -> bool { self.base >= crate::mem::UPPER_HALF }

    // The publications are shared by every window: only the active one
    // carries them, so a parked window's ticket takes the active counts.
    fn ticket_at(&self, work: &CompilationCounters, epochs: (u64, u64), memory: &Memory) -> u64 {
        // A return to the same execution context can reuse its exact
        // successor. Only the owner of the clock knows which bits describe
        // reversible switches. All other changes retire the whole family.
        let (generation, context) = memory.execution_identity(epochs.1, self.upper());
        let stamp = (work.published(self.upper()), (SpanIndex::epoch_for(epochs.0, self.upper()), generation));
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
            // A link out of this window names an entry of the other table.
            self.offset(pc)?;
            return (hit.id != u32::MAX).then_some((hit.id, u64::from(hit.selector)));
        }
        let (i, bit) = Self::bit(pc);
        if self.published[i] & bit == 0 { return None; }
        let start = self.target(pc);
        // The hint only saves this lookup. Never evict a live generated
        // link for another PC: its next transfer would resolve it again.
        if hit.publication == publication && hit.ticket != 0 { return start; }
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
        // An entry that is not mapped now cannot run. While every source
        // span is live, keep the binding for the same bytes mapped again;
        // the next entry checks them.
        if SpanIndex::absent(memory, v.plan.entry)
            && v.plan.dependencies.iter().all(|&h| index.get(h).is_some())
        {
            return false;
        }
        self.revoke(id);
        false
    }
    fn revoke(&mut self, id: u32) {
        let upper = self.upper();
        let e = &mut self.entries[id as usize];
        let Some(v) = e.version.take() else { return };
        release(&mut self.released, v.function);
        if let Some(t) = e.trace.take() { release(&mut self.released, t.span.function); }
        self.work.expire(upper);
        e.revoked = true;
        self.live_entries -= 1;
    }
    /// A short body translated on the first arrival returns to the
    /// dispatcher at every exit. Once it keeps coming back, give the start
    /// up: ordinary observation then builds a region that follows links.
    pub(crate) fn outgrown(&mut self, pc: u64) -> bool {
        const DETOURS: u32 = 256;
        let Some(id) = self.root(pc) else { return false };
        let e = &mut self.entries[id as usize];
        if e.trace.is_some() || e.version.as_ref().is_none_or(|v| v.kernel.is_some() || v.plan.has_backedge()) { return false; }
        e.detours += 1;
        if e.detours < DETOURS { return false; }
        e.binding = None;
        self.revoke(id);
        true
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
    pub(crate) fn enable_direct_loops(&mut self, resident_entries: bool) {
        self.direct_loops = true;
        self.resident_entries = resident_entries;
    }

    pub(crate) fn uses_resident_entries(&self) -> bool {
        self.resident_entries
    }
    pub(crate) fn allows_direct_loops(&self) -> bool {
        self.direct_loops && self.pending.is_none()
    }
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
            trace: false,
            plan,
            bytes,
            artifact: 0,
            shape,
            joined_sources: Vec::new(),
        });
        true
    }
    pub fn learn(&mut self, artifact: u32, record: crate::cache::preparation_records::PlanRecord) -> bool {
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
        if self.learned.len() + self.templates.len() >= crate::cache::preparation_records::MAX_PLANS {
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
    /// Is a retained plan for this start waiting to be restored?
    pub(crate) fn learned(&self, pc: u64) -> bool {
        self.learned_addresses.as_ref().zip(self.offset(pc)).and_then(|(a, at)| a.get(at))
            .is_some_and(|i| self.learned[i as usize].is_some())
    }
    pub fn learned_plan(&self, pc: u64) -> Option<(u32, crate::cache::preparation_records::PlanRecord)> {
        let i = self.learned_addresses.as_ref()?.get(self.offset(pc)?)?;
        self.learned[i as usize].clone()
    }
    /// A rejected observation disables only this owner's candidate. The Image's
    /// shared content and other owners are unaffected; ordinary execution remains.
    pub fn forget_learned(&mut self, pc: u64) -> Option<(u32, crate::cache::preparation_records::PlanRecord)> {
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
            trace: false,
            plan,
            artifact,
            bytes: Vec::new(),
            shape: None,
            joined_sources: Vec::new(),
        });
    }
    pub fn pending_artifact(&self) -> u32 {
        self.pending.as_ref().map(|p| p.artifact).unwrap_or(0)
    }
    pub fn pending_record(
        &self,
        index: &SpanIndex,
        rules: &crate::exec::rules::RuleStore,
    ) -> Option<crate::cache::preparation_records::PlanRecord> {
        let pending = self.pending.as_ref()?;
        if !pending.joined_sources.is_empty() {
            return None;
        }
        let plan = &pending.plan;
        // Oversized live laps never enter the receipt store. A future
        // owner must supply its own complete, connected dependency chain.
        if plan.owner_local()
            || plan.operations.len() > crate::jit::region::REGION_LIMIT
            || plan.operations.len() != plan.dependencies.len()
        {
            return None;
        }
        let mut operations = Vec::with_capacity(plan.operations.len());
        for (op, &dependency) in plan.operations.iter().zip(&plan.dependencies) {
            if !crate::jit::region_instruction(op.rule.instruction) { return None; }
            let id = index.get(dependency)?;
            if index.pc(dependency) != Some(op.pc) || rules.rule(id) != op.rule {
                return None;
            }
            operations.push((*op, rules.record_copy(id)));
        }
        Some(crate::cache::preparation_records::PlanRecord {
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
        cursor: bool,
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
        if p.joined_sources.iter().any(|&(pc, identity)| {
            self.entry(pc) != Some(identity) || !self.ready(pc, index, memory)
        }) {
            return false;
        }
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
                detours: 0,
                generation: 0,
                binding: None,
                version: None,
                trace: None,
            }));
            id
        };
        let Some(generation) = self.entries[id as usize].generation.checked_add(1) else {
            return false;
        };
        let overlay = p.trace;
        self.note_head(p.plan.entry);
        for (selector, head) in p.heads.iter().enumerate().skip(1).filter(|(_, h)| !overlay && h.open) {
            let pc = p.plan.operations[usize::from(head.ordinal)].pc;
            if let Some(at) = self.offset(pc)
                && !matches!(self.addresses.get(at), Some(Start::Root(_)))
            {
                self.addresses.set(at, Start::Block(id, selector as u16));
                self.note_head(pc);
            }
        }
        let upper = self.upper();
        let entry = &mut self.entries[id as usize];
        if let Some(t) = entry.trace.take() {
            self.work.expire(upper);
            release(&mut self.released, t.span.function);
        }
        if !overlay {
            if let Some(old) = entry.version.take() {
                self.work.expire(upper);
                release(&mut self.released, old.function);
            } else {
                self.live_entries += 1;
            }
            entry.generation = generation;
            entry.revoked = false;
            entry.detours = 0;
            entry.binding = template::Binding::capture(&p, index);
        }
        let kernel = p.plan.span_kernel(self.direct_loops);
        let function = Rc::new(function);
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
            repeats: Default::default(),
            overlap: Default::default(),
            heads: p.heads,
            template: p.shape.is_some(),
            function,
            artifact: request,
            cursor: ResumeScope::for_plan(&p.plan, cursor && !overlay, kernel),
            kernel,
            fp_tape: match kernel {
                Some(SpanKernel::FloatTape(shape)) if shape.floating => Some(Box::new(fp_tape::Tape::new(&p.plan, shape))),
                _ => None,
            },
            joined_lap: !p.joined_sources.is_empty(),
            join_checked_epoch: 0,
            join_minimum_remaining: None,
            pc_ordered: p.plan.operations.windows(2).all(|w| w[0].pc < w[1].pc),
            plan: p.plan,
            permissions,
            epochs: Cell::new((index.code_epoch(), memory.code_epoch())),
        };
        self.work.bindings += 1;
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
        if !matches!(v.kernel, Some(SpanKernel::FloatTape(_))) && memory.has_word_pages() {
            // The host has already installed the function. Publish the
            // selector and its precise, checked binding in the same turn.
            let ticket = self.ticket(v.epochs.get(), memory);
            let publish = |pc, selector| {
                self.recent[Self::link_slot(pc)].set(Resolution {
                    publication: self.link_generation(), pc, ticket, id, selector,
                    base: v.plan.entry, function: *v.function,
                    version: core::ptr::from_ref(v) as u32, ..Resolution::default()
                });
            };
            for (s, head) in v.heads.iter().enumerate().skip(1).filter(|(_, h)| h.open) {
                let pc = v.plan.operations[head.ordinal as usize].pc;
                if self.offset(pc).is_some() && self.root(pc).is_none() {
                    publish(pc, u32::from(head.offset) << 16 | s as u32);
                }
            }
            publish(v.plan.entry, 0);
        }
        true
    }
    fn publish_root(&self, id: u32, v: &BoundSpan, memory: &Memory) {
        let pc = v.plan.entry;
        self.recent[Self::link_slot(pc)].set(Resolution {
            publication: self.link_generation(), pc, ticket: self.ticket(v.epochs.get(), memory),
            id, selector: 0, base: pc, function: *v.function, version: core::ptr::from_ref(v) as u32,
            ..Resolution::default()
        });
    }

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
    /// What a transfer from here into another window leaves in this table.
    #[cfg(test)]
    pub(crate) fn remember_foreign(&self, pc: u64, id: u32) {
        self.recent[Self::link_slot(pc)].set(Resolution {
            publication: self.link_generation(), pc, ticket: 4, id, ..Resolution::default()
        });
    }
    pub fn released(&mut self) -> Option<u32> {
        self.released.pop()
    }
    /// Resolve before building a call frame or borrowing the machine.
    /// A miss is the ordinary continuation of an uncompiled prefix.
    #[inline(always)]
    pub(crate) fn dispatch(&mut self, pc: u64) -> Option<Dispatch> {
        {
            if !self.has_entries() { return None; }
            let direct = self.resolve(pc);
            let cursor = self.cursor.take();
            (direct.is_some() || cursor.is_some()).then_some(Dispatch { direct, cursor })
        }
    }

    pub(crate) fn run(
        &mut self,
        dispatch: Dispatch,
        core: crate::exec::interp::Core<'_>,
        budget: u32,
        linked: bool,
        link: Option<&mut crate::exec::Linked>,
        protected: Option<&crate::jit::entry::Binding>,
        group: bool,
        parked: &[Box<crate::exec::Window>],
        graph: &mut crate::jit::region::Graph,
        work: &crate::exec::rules::Work,
        repeat_flags: &mut Option<(u64, u64)>,
    ) -> Option<Executed> {
        // The cursor is a separate continuation hint. A budget cut
        // can only select the exact successor in the same bound version.
        // A real entry always wins and both routes revalidate every dependency.
        let crate::exec::interp::Core { cpu, memory, index, hot, environment, static_process: single_mapping } = core;
        let Dispatch { direct, cursor } = dispatch;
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
        let budget = budget.min(crate::jit::frame::MAX_GRANT);
        // Stable addresses still need a live ticket. Revoking a binding
        // or changing its executable context expires the borrowed link.
        let entered = (cpu.pc, core::ptr::from_ref(v));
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
            resumed: false,
            entered,
            dst: 0,
            next: 0,
            // A linked transfer owes a notification to its owner.
            words: if link.is_none() { memory.word_view(v.epochs.get().1, index) } else { Default::default() },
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
                id, paid: 0, last: 0, checks: 0, missing: false, resolutions: 0,
                interrupts_checked: cpu.flags & 512 != 0, epochs: v.epochs.get(),
                graph, hot, assisted: 0,
                continuation: 0, expected_pc: 0, caller: [0; 4], function: *v.function,
            },
        };
        // The embedding only installs the exact requested module's export.
        let run: unsafe extern "C" fn(*mut CallFrame, u32) -> u32 =
            unsafe { crate::jit::compiled(*v.function) };
        let tail = unsafe { run(&mut frame, budget) };
        let direct_paid = frame.chain.paid + tail;
        // An entry ID names an entry of the window whose links the run
        // used last. Only this window's entries can resume a cursor.
        let id = if std::ptr::eq(frame.chain.current(), self) { frame.chain.id } else { u32::MAX };
        let v = frame.version;
        // A backedge can spend the last instruction exactly. Restore the
        // next PC even when there is no remaining prefix to execute.
        if frame.short != 0 && !v.heads.is_empty() {
            let head = v.heads[usize::from(frame.short - 1)];
            frame.short = head.ordinal + 1;
            cpu.pc = v.plan.operations[usize::from(head.ordinal)].pc;
        }
        let paid = if frame.short != 0 && direct_paid < budget {
            let mut core = crate::exec::interp::Core {
                cpu, memory, index, hot, environment, static_process: single_mapping,
            };
            direct_paid + frame.finish(&mut core, budget - direct_paid)
        } else {
            direct_paid
        };
        let retired = paid - frame.unretired;
        // RF suppresses breakpoints for one instruction only: the first
        // completed instruction clears it, as the host step does. Kept, it
        // would end every grant until the next SYSRET.
        if retired != 0 && !frame.resumed { cpu.flags &= !(1 << 16); }
        if paid == frame.chain.paid && retired != 0 {
            frame.last_pc = frame.chain.last;
        }
        // Last-op exits are O(1). An early taken conditional in an ordered
        // cold prefix is identified by binary search in its immutable plan.
        // Don't scan operations, request code on a mere cut, or assume that
        // the branch's unchosen destination is the actual successor.
        use crate::{
            jit::region::{ExitKind, Target},
            arch::x86::decode::Instruction as I,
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
                // A link enters at the head, and only what follows it ran here.
                let (start, retired) = if frame.chain.paid == 0 { (scratch as u32, retired) } else { (0, tail) };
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
            detour: direct_paid == tail && paid < budget && !frame.chain.missing && frame.chain.resolutions == 0,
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
        let (checks, resolutions) = (frame.chain.checks, frame.chain.resolutions);
        self.work.dependency_checks += checks;
        self.work.resolutions += u64::from(resolutions);
        if group { self.returns.charge(transferred, paid); }
        self.cursor = resume;
        Some(execution)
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
#[cfg(test)]
#[path = "../../../test/unit/exec/blocks.rs"]
mod tests;
