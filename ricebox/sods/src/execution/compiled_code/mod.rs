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
#[cfg(target_arch = "wasm32")]
pub(crate) use handoff::CompletedReturn;
mod template;
use crate::tier::template::Shape;
use crate::{
    cache::{IdImage, RelImage, SpanIndex},
    cpu::Cpu,
    memory::Memory,
    region::Plan,
    tier::SpanKernel,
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
    // One-based ordinal of a final, strictly partial block. This uses
    // wasm32 frame padding, leaving all earlier field offsets intact.
    short: u16,
    // Every helper reads the same authorized executable version. Do not
    // copy its kernel, operand slice and private tape at each grant.
    version: &'a BoundSpan,
    link: Option<&'a mut crate::runtime::Linked>,
    fault: Option<crate::runtime::Stop>,
    single_mapping: bool,
}

#[cfg(target_arch = "wasm32")]
impl CallFrame<'_> {
    /// Finish the last funded instructions of this binding with the ordinary
    /// actions. The ordinal is local to this call. Never fetch, learn a new
    /// edge, or follow a prediction past a changed target or generation.
    #[cold]
    fn finish(&mut self, core: &mut crate::execute::Core, count: u32) -> u32 {
        use crate::{cpu::step::Step, region::{Stamp, Target}, x86::Instruction};
        let mut ordinal = usize::from(self.short - 1);
        let mut done = 0;
        let stamp = Stamp::current(core.memory, core.index);
        while done < count {
            let op = &self.version.plan.operations[ordinal];
            if core.cpu.pc != op.pc { break; }
            let ins = op.rule.instruction;
            let next = op.pc.wrapping_add(u64::from(op.rule.length));
            let action = Step::new(op.pc, &op.rule);
            // A conditional branch or a boundary ends its block, so it
            // cannot be in a strict prefix. Direct jumps can be interior.
            let result = match action {
                Step::Branch { cc: None, target, .. } => Ok(target),
                Step::Branch { .. } | Step::Boundary => break,
                _ => core.apply_step(action, &ins, next),
            };
            let dest = match result {
                Ok(pc) => pc,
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
            let Target::Inside(i) = op.taken else { break };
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
    };
}
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
struct PreparationRequest {
    heads: Vec<u16>,
    request: u64,
    permissions: Option<crate::cache::Permissions>,
    plan: Plan,
    bytes: Vec<u8>,
    artifact: u32,
    shape: Option<Shape>,
    #[cfg(any(test, target_arch = "wasm32"))]
    joined_sources: Vec<(u64, (u64, u64))>,
}
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
struct BoundSpan {
    heads: Vec<u16>,
    template: bool,
    function: u32,
    artifact: u64,
    plan: Plan,
    permissions: crate::cache::Permissions,
    placement_epoch: u64,
    memory_epoch: u64,
    kernel: Option<SpanKernel>,
    #[cfg(target_arch = "wasm32")]
    fp_tape: Option<Box<fp_tape::Tape>>,
    #[cfg(target_arch = "wasm32")]
    joined_lap: bool,
    #[cfg(target_arch = "wasm32")]
    join_checked_epoch: u64,
    #[cfg(target_arch = "wasm32")]
    join_minimum_remaining: Option<crate::tier::HandoffCountdown>,
    pc_ordered: bool,
    closes: bool,
    #[cfg(target_arch = "wasm32")]
    cursor: ResumeScope,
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
        use crate::{region::Target, x86::Instruction};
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
    plan.operations.iter().all(|op| crate::tier::register_only(op.rule.instruction))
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
}
#[derive(Default, Clone, Copy, Debug)]
pub struct CompilationCounters {
    pub requests: u64,
    pub builds: u64,
    pub emitted: u64,
    pub bytes: u64,
    pub bindings: u64,
    /// Candidate checks scheduled on renewal. A refusal may stop a pass early.
    pub dependency_checks: u64,
}
pub struct Executed {
    pub retired: u32,
    pub last_pc: u64,
    pub fault: Option<crate::runtime::Stop>,
    pub stack_transfer: bool,
    pub outside_direct: bool,
    #[cfg(target_arch = "wasm32")]
    pub closing_handoff: Option<(u32, u64)>,
}
#[cfg(target_arch = "wasm32")]
struct Cursor {
    entry: u32,
    operation: u32,
    generation: u64,
}
/// Resolution is per address window. A publication can replace a root
/// or any interior selector. Revocation still goes through validate.
#[derive(Clone, Copy, Default)]
struct Resolution {
    publication: u64,
    pc: u64,
    start: Option<(u32, u16)>,
}

pub struct Code {
    base: u64,
    #[cfg(target_arch = "wasm32")]
    cursor: Option<Cursor>,
    addresses: RelImage<Start>,
    recent: Vec<Resolution>,
    entries: Vec<Entry>,
    live_entries: usize,
    pending: Option<PreparationRequest>,
    released: Vec<u32>,
    pub work: CompilationCounters,
    learned_addresses: Option<IdImage>,
    length: u32,
    retained_preparations: usize,
    direct_loops: bool,
    resident_entries: bool,
    pub(crate) templates_enabled: bool,
    templates: std::collections::BTreeMap<u32, Shape>,
    learned: Vec<Option<(u32, crate::learning::PlanRecord)>>,
}
impl Code {
    pub fn new(base: u64, length: u32) -> Self {
        Self {
            base,
            #[cfg(target_arch = "wasm32")]
            cursor: None,
            addresses: RelImage::new_adaptive(length),
            recent: Vec::new(),
            entries: Vec::new(),
            live_entries: 0,
            pending: None,
            released: Vec::new(),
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
        previous
    }

    pub(crate) fn retire(&mut self, old: Box<Self>) {
        self.released.extend(old.entries.into_iter().filter_map(|e| e.version.map(|v| v.function)));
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

    // A label is only a hint. A rebound root may have a different
    // layout, so resolve against its current selector table and exact PC.
    #[inline]
    fn target(&self, pc: u64) -> Option<(u32, u64)> {
        match self.addresses.get(self.offset(pc)?)? {
            Start::Root(id) => Some((id, 0)),
            Start::Block(id, selector) => {
                let v = self.entries[id as usize].version.as_ref()?;
                let ordinal = *v.heads.get(usize::from(selector))?;
                (v.plan.operations[usize::from(ordinal)].pc == pc).then_some((id, u64::from(selector)))
            }
        }
    }

    /// Keep the actual successor, including a miss. The hint only
    /// replaces the address lookup. Permissions are checked on every hit.
    #[inline(always)]
    fn resolve(&mut self, pc: u64) -> Option<(u32, u64)> {
        if self.entries.is_empty() { return None; }
        const SLOTS: usize = 1024;
        let slot = (pc ^ (pc >> 11)) as usize & (SLOTS - 1);
        let publication = self.work.bindings;
        if let Some(hit) = self.recent.get(slot)
            && hit.pc == pc && hit.publication == publication && publication != 0
        {
            return hit.start.map(|(id, selector)| (id, u64::from(selector)));
        }
        let start = self.target(pc);
        if self.recent.is_empty() {
            self.recent.resize(SLOTS, Resolution::default());
        }
        self.recent[slot] = Resolution {
            publication, pc, start: start.map(|(id, selector)| (id, selector as u16)),
        };
        start
    }

    /// No CFG generation participates in this check. All executable dependencies
    /// are captured instruction authorizations, including every spanned page.
    fn validate(&mut self, id: u32, index: &SpanIndex, memory: &Memory) -> bool {
        let e = &mut self.entries[id as usize];
        let Some(v) = e.version.as_mut() else {
            return false;
        };
        let placement_epoch = index.code_epoch();
        let memory_epoch = memory.code_epoch();
        let remapped = memory_epoch != v.memory_epoch;
        let replaced = placement_epoch != v.placement_epoch;
        if !remapped && !replaced {
            return true;
        }
        if v.permissions.recheck(
            index, memory, &v.plan.dependencies, remapped, replaced,
            &mut self.work.dependency_checks,
        ) {
            v.placement_epoch = placement_epoch;
            v.memory_epoch = memory_epoch;
            return true;
        }
        self.released.push(v.function);
        e.version = None;
        e.revoked = true;
        self.live_entries -= 1;
        false
    }
    pub(crate) fn take_revocation(&mut self, pc: u64) -> bool {
        let Some(id) = self.root(pc) else { return false; };
        std::mem::take(&mut self.entries[id as usize].revoked)
    }
    /// Only a live loop can keep a grant at its own header. An open
    /// prefix stays independently callable, but is not a reason to split
    /// another observed region at that address.
    pub(crate) fn loop_ready(&mut self, pc: u64, index: &SpanIndex, memory: &Memory) -> bool {
        let Some(id) = self.root(pc) else { return false };
        self.entries[id as usize].version.as_ref().is_some_and(|v| v.closes)
            && self.validate(id, index, memory)
    }

    pub fn ready(&mut self, pc: u64, index: &SpanIndex, memory: &Memory) -> bool {
        self.resolve(pc).is_some_and(|(id, _)| self.validate(id, index, memory))
    }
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
    pub fn pending_entry(&self) -> Option<u64> {
        self.pending.as_ref().map(|p| p.plan.entry)
    }
    /// Selection only. Execution still validates the captured dependencies.
    #[inline]
    pub(crate) fn covers(&self, entry: u64, position: usize, pc: u64) -> bool {
        if !self.has_entries() { return false; }
        if position == 0 && entry == pc {
            return self.target(pc).is_some_and(|(id, _)| self.entries[id as usize].version.is_some());
        }
        self.plan(entry)
            .and_then(|p| p.operations.get(position))
            .is_some_and(|op| op.pc == pc)
    }
    pub fn plan(&self, pc: u64) -> Option<&Plan> {
        let id = self.root(pc)?;
        Some(&self.entries[id as usize].version.as_ref()?.plan)
    }

    pub(crate) fn bound_plan(&self, pc: u64) -> Option<(&Plan, &[u16])> {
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
    pub fn learn(&mut self, artifact: u32, record: crate::learning::PlanRecord) -> bool {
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
        if self.learned.len() + self.templates.len() >= crate::learning::MAX_PLANS {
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
    pub fn learned(&self, pc: u64) -> Option<(u32, crate::learning::PlanRecord)> {
        let i = self.learned_addresses.as_ref()?.get(self.offset(pc)?)?;
        self.learned[i as usize].clone()
    }
    /// A rejected observation disables only this owner's candidate. The Image's
    /// shared content and other owners are unaffected; ordinary execution remains.
    pub fn forget_learned(&mut self, pc: u64) -> Option<(u32, crate::learning::PlanRecord)> {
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
        let Some(request) = next_request() else {
            return false;
        };
        self.work.requests += 1;
        self.pending = Some(PreparationRequest {
            heads: Vec::new(),
            request,
            permissions: None,
            plan,
            artifact,
            bytes: Vec::new(),
            shape: None,
            #[cfg(any(test, target_arch = "wasm32"))]
            joined_sources: Vec::new(),
        });
        true
    }
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn pending_artifact(&self) -> u32 {
        self.pending.as_ref().map(|p| p.artifact).unwrap_or(0)
    }
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn pending_record(
        &self,
        index: &SpanIndex,
        rules: &crate::rule::RuleStore,
    ) -> Option<crate::learning::PlanRecord> {
        let pending = self.pending.as_ref()?;
        #[cfg(target_arch = "wasm32")]
        if !pending.joined_sources.is_empty() {
            return None;
        }
        let plan = &pending.plan;
        // Oversized live laps never enter the receipt store. A future
        // owner must supply its own complete, connected dependency chain.
        if plan.owner_local()
            || plan.operations.len() > crate::region::REGION_LIMIT
            || plan.operations.len() != plan.dependencies.len()
        {
            return None;
        }
        let mut operations = Vec::with_capacity(plan.operations.len());
        for (op, &dependency) in plan.operations.iter().zip(&plan.dependencies) {
            let id = index.get(dependency)?;
            if index.pc(dependency) != Some(op.pc) || rules.rule(id) != op.rule {
                return None;
            }
            operations.push((*op, rules.record_copy(id)));
        }
        Some(crate::learning::PlanRecord {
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
        let Some(offset) = self.offset(p.plan.entry) else {
            return false;
        };
        let id = if let Some(Start::Root(id)) = self.addresses.get(offset) {
            id
        } else {
            let id = self.entries.len() as u32;
            if !self.addresses.set(offset, Start::Root(id)) {
                return false;
            }
            self.entries.push(Entry {
                revoked: false,
                generation: 0,
                binding: None,
                version: None,
            });
            id
        };
        let Some(generation) = self.entries[id as usize].generation.checked_add(1) else {
            return false;
        };
        for (selector, &ordinal) in p.heads.iter().enumerate().skip(1) {
            let pc = p.plan.operations[usize::from(ordinal)].pc;
            if let Some(at) = self.offset(pc)
                && !matches!(self.addresses.get(at), Some(Start::Root(_)))
            {
                self.addresses.set(at, Start::Block(id, selector as u16));
            }
        }
        let entry = &mut self.entries[id as usize];
        if let Some(old) = entry.version.take() {
            self.released.push(old.function);
        } else {
            self.live_entries += 1;
        }
        entry.generation = generation;
        entry.revoked = false;
        entry.binding = template::Binding::capture(&p, index);
        let kernel = p.plan.span_kernel(self.direct_loops);
        entry.version = Some(BoundSpan {
            heads: p.heads,
            template: p.shape.is_some(),
            function,
            artifact: request,
            #[cfg(target_arch = "wasm32")]
            cursor: ResumeScope::for_plan(&p.plan, cursor, kernel),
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
            closes: p.plan.returns_to_entry(),
            pc_ordered: p.plan.operations.windows(2).all(|w| w[0].pc < w[1].pc),
            plan: p.plan,
            permissions,
            placement_epoch: index.code_epoch(),
            memory_epoch: memory.code_epoch(),
        });
        self.work.bindings += 1;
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
    #[cfg(target_arch = "wasm32")]
    pub fn run(
        &mut self,
        core: crate::execute::Core<'_>,
        budget: u32,
        linked: bool,
        link: Option<&mut crate::runtime::Linked>,
        protected: Option<&dyn Fn(u64) -> bool>,
    ) -> Option<Executed> {
        // The cursor is a separate continuation hint. A budget cut
        // can only select the exact successor in the same bound version.
        // A real entry always wins and both routes revalidate every dependency.
        let crate::execute::Core { cpu, memory, index, hot, environment, static_process: single_mapping } = core;
        let cursor = self.cursor.take();
        let direct = self.resolve(cpu.pc);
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
        let v = self.entries[id as usize].version.as_ref().unwrap();
        // The emitted plan may take nonmonotone control and batch laps.
        // Reject an intersecting placement before handing it the CPU; the
        // central dispatcher can still advance the unprotected next start.
        if crosses_protected_start(&v.plan, protected) { return None; }
        if matches!(v.kernel,Some(SpanKernel::FloatTape(_))) && !memory.local_read_scope() {
            return None;
        }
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
            words: if link.is_none() { memory.word_view(v.memory_epoch) } else { Default::default() },
            version: v,
            link,
            stack_transfer: false,
            short: 0,
        };
        // The embedding only installs the exact requested module's export.
        let run: unsafe extern "C" fn(*mut CallFrame, u32) -> u32 =
            unsafe { std::mem::transmute(v.function) };
        let direct_retired = unsafe { run(&mut frame, budget) };
        let retired = if frame.short != 0 && direct_retired < budget {
            let mut core = crate::execute::Core {
                cpu, memory, index, hot, environment, static_process: single_mapping,
            };
            direct_retired + frame.finish(&mut core, budget - direct_retired)
        } else {
            direct_retired
        };
        // Last-op exits are O(1). An early taken conditional in an ordered
        // cold prefix is identified by binary search in its immutable plan.
        // Don't scan operations, request code on a mere cut, or assume that
        // the branch's unchosen destination is the actual successor.
        use crate::{
            region::{ExitKind, Target},
            x86::Instruction as I,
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
        if v.cursor.allows(linked) && retired == budget && !frame.stack_transfer && !outside_direct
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
                self.cursor = Some(Cursor {
                    entry: id,
                    operation,
                    generation: self.entries[id as usize].generation,
                });
            }
        }
        Some(Executed {
            #[cfg(target_arch = "wasm32")]
            closing_handoff: (completed && frame.fault.is_none() && !v.joined_lap
                && (v.join_checked_epoch != self.work.bindings || v.join_minimum_remaining.is_some_and(|countdown| {
                    countdown.should_compile(&cpu.registers)
                })) && last.is_some_and(|op| {
                matches!(op.rule.instruction, I::Branch(5, ..))
                    && matches!(op.taken, Target::Outside(e) if e.pc == cpu.pc && matches!(e.kind, ExitKind::Handoff | ExitKind::Cold))
                    && matches!(op.fallthrough, Target::Outside(e) if e.pc != cpu.pc)
            })).then_some((id, self.entries[id as usize].generation)),
            stack_transfer: frame.stack_transfer,
            outside_direct,
            retired,
            last_pc: frame.last_pc,
            fault: frame.fault,
        })
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn run(
        &mut self,
        _: crate::execute::Core<'_>,
        _: u32,
        _: bool,
        _: Option<&mut crate::runtime::Linked>,
        _: Option<&dyn Fn(u64) -> bool>,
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
    use crate::x86::{Instruction, Operand};
    let frame = unsafe { &mut *frame };
    let version = frame.version;
    let Some(op) = version.plan.operations.get(ordinal as usize) else { return 0 };
    match op.rule.instruction {
        ins @ (Instruction::Call(_) | Instruction::Return(_) | Instruction::Indirect(..)) => {
            let memory = unsafe { &mut *frame.memory };
            let index = unsafe { &mut *frame.index };
            let next = op.pc.wrapping_add(u64::from(op.rule.length));
            let pair = memory.stack_control(ins, next, a, b, crate::x86::Width::Qword, index);
            let (sp, target) = match pair {
                Ok(pair) => pair,
                Err(fault) => { frame.fault = Some(crate::runtime::Stop::Fault(fault)); return 0; }
            };
            frame.scratch = sp;
            frame.next = target;
            frame.stack_transfer = true;
            // Predictions grant no authority. A changed target or
            // mapping ends this grant at the already committed destination.
            if frame.link.as_mut().is_some_and(|h| !h.advance(ins, next, target))
                || !matches!(op.taken, crate::region::Target::Inside(i)
                    if version.plan.operations[i as usize].pc == target)
                || memory.code_epoch() != version.memory_epoch || index.code_epoch() != version.placement_epoch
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
                Err(fault) => { frame.fault = Some(crate::runtime::Stop::Fault(fault)); return 0; }
            }
            if memory.code_epoch() != version.memory_epoch || index.code_epoch() != version.placement_epoch {
                return 2;
            }
        }
        Instruction::Divide(signed, w, _) => {
            // The final input carries DX. DIV preserves our incoming flags.
            let Some((q, r)) = Cpu::divide(signed, w, a, flags, b) else {
                frame.fault = Some(crate::runtime::Stop::DivideError);
                return 0;
            };
            frame.scratch = q;
            frame.next = r;
        }
        Instruction::WideMultiply(signed, w, _) => {
            let cpu = unsafe { &mut *frame.cpu };
            (frame.scratch, frame.next, cpu.flags) = Cpu::product(flags, signed, w, a, b);
        }
        Instruction::DoubleShift(right, w, _, _, Operand::Immediate(count)) => {
            let cpu = unsafe { &mut *frame.cpu };
            cpu.flags = flags;
            // Selection accepts only defined immediate counts.
            frame.scratch = cpu.double_shift(right, w, a, b, count).unwrap();
        }
        ins => {
            let Some((w, _, _)) = crate::tier::word_store(ins) else { return 0 };
            let memory = unsafe { &mut *frame.memory };
            let index = unsafe { &mut *frame.index };
            let bytes = (w.bits() / 8) as usize;
            let update = if matches!(ins, Instruction::Alu(..) | Instruction::BitTest(..)) {
                let old = match memory.read_for_update(a, bytes) {
                    Ok(v) => v,
                    Err(fault) => { frame.fault = Some(crate::runtime::Stop::Fault(fault)); return 0; }
                };
                Some(match ins {
                    Instruction::Alu(kind, ..) => Cpu::arithmetic_result(flags, kind, w, old, b),
                    Instruction::BitTest(kind, ..) => Cpu::bit_test(kind, w, flags, old, b),
                    _ => unreachable!(),
                })
            } else { None };
            let value = match op.rule.instruction {
                Instruction::PushFlags(_) => flags & crate::cpu::PUSHF_MASK,
                _ => update.map_or(b, |(v, _)| v),
            };
            if let Err(fault) = memory.write(a, bytes, value, index) {
                frame.fault = Some(crate::runtime::Stop::Fault(fault));
                return 0;
            }
            if let Some((_, next)) = update {
                unsafe { (*frame.cpu).flags = next; }
            }
            if memory.code_epoch() != version.memory_epoch || index.code_epoch() != version.placement_epoch {
                return 2;
            }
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
    let result = memory.stack_word(first, second, frame.single_mapping, unsafe {
        &mut *frame.index
    });
    match result {
        Ok(()) => 1,
        Err(fault) => {
            frame.fault = Some(crate::runtime::Stop::Fault(fault));
            0
        }
    }
}
#[cfg(test)]
#[path = "../../../test/unit/execution/compiled_code.rs"]
mod tests;
