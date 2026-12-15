//! Owner-local executable versions. An entry slot is a symbolic guest address,
//! not a naked function pointer. Publication consumes one request identity and
//! revalidates its captured dependencies. Editable CFG views are not guards.
#[cfg(any(target_arch = "wasm32", test))]
mod byte_copy;
mod template;
use crate::tier::template::Shape;
use crate::{
    cache::{RelImage, SpanIndex},
    cpu::Cpu,
    memory::Memory,
    region::Plan,
    tier::byte_copy::ByteCopy,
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
    operands: &'a [crate::region::Operation],
    fault: Option<crate::memory::Fault>,
    single_mapping: bool,
    // Set only from the exact plan of the bound entry, never from the
    // memory helper's operands. Ordinary stack calls carry no copy shape.
    byte_copy: Option<ByteCopy>,
}
/// The emitted region always addresses a wasm32 frame, even in native tests.
pub(crate) mod frame_offset {
    pub(crate) const CPU: u32 = 0;
    pub(crate) const MEMORY: u32 = 4;
    pub(crate) const SCRATCH: u32 = 8;
    pub(crate) const LAST_PC: u32 = 16;
    pub(crate) const DST: u32 = 28;
    pub(crate) const NEXT: u32 = 32;

    #[cfg(target_arch = "wasm32")]
    const _: () = {
        use super::CallFrame;
        use core::mem::offset_of;
        assert!(offset_of!(CallFrame, cpu) == CPU as usize);
        assert!(offset_of!(CallFrame, memory) == MEMORY as usize);
        assert!(offset_of!(CallFrame, scratch) == SCRATCH as usize);
        assert!(offset_of!(CallFrame, dst) == DST as usize);
        assert!(offset_of!(CallFrame, next) == NEXT as usize);
        assert!(offset_of!(CallFrame, last_pc) == LAST_PC as usize);
    };
}
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
struct Pending {
    request: u64,
    plan: Plan,
    bytes: Vec<u8>,
    artifact: u32,
    shape: Option<Shape>,
    #[cfg(any(test, target_arch = "wasm32"))]
    sources: Vec<(u64, (u64, u64))>,
}
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
struct Version {
    template: bool,
    function: u32,
    artifact: u64,
    plan: Plan,
    epoch: (u64, u64),
    memory_epoch: u64,
    byte_copy: Option<ByteCopy>,
    #[cfg(target_arch = "wasm32")]
    joined: bool,
    #[cfg(target_arch = "wasm32")]
    splice_checked: u64,
    #[cfg(target_arch = "wasm32")]
    splice_short: Option<(usize, u32)>,
    pc_ordered: bool,
    #[cfg(target_arch = "wasm32")]
    cursor: bool,
    #[cfg(all(target_arch = "wasm32", feature = "fusion-observation"))]
    observed_end: Option<crate::fusion::LinearEnd>,
}
struct Entry {
    binding: Option<template::Binding>,
    generation: u64,
    version: Option<Version>,
}
#[derive(Default, Clone, Copy, Debug)]
pub struct Work {
    pub requests: u64,
    pub builds: u64,
    pub emitted: u64,
    pub bytes: u64,
    pub bindings: u64,
    pub dependency_checks: u64,
}
pub struct Executed {
    pub retired: u32,
    pub last_pc: u64,
    pub fault: Option<crate::memory::Fault>,
    pub returned: bool,
    pub outside_direct: bool,
    #[cfg(target_arch = "wasm32")]
    pub closing_handoff: Option<(u32, u64)>,
    #[cfg(all(target_arch = "wasm32", feature = "fusion-observation"))]
    pub observed: Option<crate::fusion::Invocation>,
}
#[cfg(target_arch = "wasm32")]
struct Cursor {
    entry: u32,
    operation: u32,
    generation: u64,
}
pub struct Code {
    base: u64,
    #[cfg(target_arch = "wasm32")]
    cursor: Option<Cursor>,
    addresses: RelImage<u32>,
    entries: Vec<Entry>,
    live_entries: usize,
    pending: Option<Pending>,
    released: Vec<u32>,
    pub work: Work,
    learned_addresses: Option<RelImage<u32>>,
    length: u32,
    retained_preparations: usize,
    direct_loops: bool,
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
            entries: Vec::new(),
            live_entries: 0,
            pending: None,
            released: Vec::new(),
            work: Work::default(),
            learned_addresses: None,
            length,
            retained_preparations: 0,
            direct_loops: false,
            templates_enabled: false,
            templates: Default::default(),
            learned: Vec::new(),
        }
    }
    fn offset(&self, pc: u64) -> Option<u32> {
        u32::try_from(pc.checked_sub(self.base)?).ok()
    }
    /// No CFG generation participates in this check. All executable dependencies
    /// are captured instruction authorizations, including every spanned page.
    fn validate(&mut self, id: u32, index: &SpanIndex, memory: &Memory) -> bool {
        let e = &mut self.entries[id as usize];
        let Some(v) = e.version.as_mut() else {
            return false;
        };
        let memory_epoch = memory.code_epoch();
        if memory_epoch != v.memory_epoch {
            self.work.dependency_checks += v.plan.dependencies.len() as u64;
            if v.plan
                .dependencies
                .iter()
                .any(|&h| !index.authorize(h, |a, s| memory.authorized(a, s)))
            {
                self.released.push(v.function);
                e.version = None;
                self.live_entries -= 1;
                return false;
            }
            v.memory_epoch = memory_epoch;
        }
        let w = index.work();
        let epoch = (w.invalidated, w.evictions);
        if epoch != v.epoch {
            self.work.dependency_checks += v.plan.dependencies.len() as u64;
            if v.plan.dependencies.iter().any(|&h| index.get(h).is_none()) {
                self.released.push(v.function);
                e.version = None;
                self.live_entries -= 1;
                return false;
            }
            v.epoch = epoch;
        }
        true
    }
    pub fn ready(&mut self, pc: u64, index: &SpanIndex, memory: &Memory) -> bool {
        self.offset(pc)
            .and_then(|o| self.addresses.get(o))
            .is_some_and(|id| self.validate(id, index, memory))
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
    pub fn plan(&self, pc: u64) -> Option<&Plan> {
        let id = self.addresses.get(self.offset(pc)?)?;
        Some(&self.entries[id as usize].version.as_ref()?.plan)
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn enable_direct_loops(&mut self) {
        self.direct_loops = true;
    }
    pub fn prepare(&mut self, plan: Plan) -> bool {
        self.prepare_with_cursor(plan, false)
    }
    pub(crate) fn prepare_with_cursor(&mut self, plan: Plan, cursor: bool) -> bool {
        let Some(bytes) = plan.compile_with_loops(self.direct_loops, cursor) else {
            return false;
        };
        self.request_build(plan, bytes, None)
    }
    // This request keeps the exact source versions through publication.
    // A compiled object by itself grants nothing.
    #[cfg(any(test, target_arch = "wasm32"))]
    pub(crate) fn prepare_handoff_lap(&mut self, root: u64, closing_pc: Option<u64>, index: &SpanIndex, memory: &Memory,
        cpu: Option<&Cpu>, source: Option<u32>) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        let _ = source;
        if self.pending.is_some() || memory.is_external() {
            return false;
        }
        let Some((plan, entries, (counter, threshold))) = crate::tier::join_handoff_lap(root, closing_pc, |pc| self.plan(pc)) else {
            return false;
        };
        if let Some(cpu) = cpu {
            let laps = cpu.registers[counter] as u32;
            if laps != 0 && laps <= threshold {
                #[cfg(target_arch = "wasm32")]
                if let Some(v) = source.and_then(|id| self.entries[id as usize].version.as_mut()) {
                    v.splice_short = Some((counter, threshold));
                }
                return false;
            }
        }
        let mut sources = Vec::with_capacity(entries.len());
        for pc in entries {
            if !self.ready(pc, index, memory) {
                return false;
            }
            sources.push((pc, self.entry(pc).unwrap()));
        }
        let Some(bytes) = plan.compile_with_loops(true, true) else {
            return false;
        };
        if !self.request_build(plan, bytes, None) {
            return false;
        }
        self.pending.as_mut().unwrap().sources = sources;
        true
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn mark_splice_attempt(&mut self, id: u32, generation: u64) -> bool {
        let Some(e) = self.entries.get_mut(id as usize) else { return false };
        if e.generation != generation { return false; }
        let Some(v) = e.version.as_mut() else { return false };
        v.splice_checked = self.work.bindings;
        v.splice_short = None;
        true
    }

    fn request_build(&mut self, plan: Plan, bytes: Vec<u8>, shape: Option<Shape>) -> bool {
        let Some(request) = next_request() else {
            return false;
        };
        self.work.requests += 1;
        self.work.builds += 1;
        self.work.emitted += plan.operations.len() as u64;
        self.work.bytes += bytes.len() as u64;
        self.pending = Some(Pending {
            request,
            plan,
            bytes,
            artifact: 0,
            shape,
            #[cfg(any(test, target_arch = "wasm32"))]
            sources: Vec::new(),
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
            .get_or_insert_with(|| RelImage::new_adaptive(self.length))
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
        self.pending = Some(Pending {
            request,
            plan,
            artifact,
            bytes: Vec::new(),
            shape: None,
            #[cfg(any(test, target_arch = "wasm32"))]
            sources: Vec::new(),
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
        if !pending.sources.is_empty() {
            return None;
        }
        let plan = &pending.plan;
        if plan.owner_local() || plan.operations.len() != plan.dependencies.len() {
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
        index: &SpanIndex,
        memory: &Memory,
        #[cfg(target_arch = "wasm32")] cursor: bool,
        #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))] fused: bool,
    ) -> bool {
        // Code content is shareable; permission to call it is not. The
        // request selects this owner's pending plan, and all its captured
        // byte and mapping dependencies must still authorize execution.
        if request == 0 || self.request() != request {
            return false;
        }
        let Some(p) = self.pending.take() else {
            return false;
        };
        #[cfg(any(test, target_arch = "wasm32"))]
        if p.sources.iter().any(|&(pc, identity)| {
            self.entry(pc) != Some(identity) || !self.ready(pc, index, memory)
        }) {
            return false;
        }
        if p.plan
            .dependencies
            .iter()
            .any(|&h| !index.authorize(h, |a, s| memory.authorized(a, s)))
        {
            return false;
        }
        let Some(offset) = self.offset(p.plan.entry) else {
            return false;
        };
        let id = if let Some(id) = self.addresses.get(offset) {
            id
        } else {
            let id = self.entries.len() as u32;
            if !self.addresses.set(offset, id) {
                return false;
            }
            self.entries.push(Entry {
                generation: 0,
                binding: None,
                version: None,
            });
            id
        };
        let entry = &mut self.entries[id as usize];
        let Some(generation) = entry.generation.checked_add(1) else {
            return false;
        };
        if let Some(old) = entry.version.take() {
            self.released.push(old.function);
        } else {
            self.live_entries += 1;
        }
        let w = index.work();
        entry.generation = generation;
        entry.binding = template::Binding::capture(&p, index);
        entry.version = Some(Version {
            template: p.shape.is_some(),
            function,
            artifact: request,
            #[cfg(target_arch = "wasm32")]
            cursor,
            byte_copy: p.plan.byte_copy(),
            #[cfg(target_arch = "wasm32")]
            joined: !p.sources.is_empty(),
            #[cfg(target_arch = "wasm32")]
            splice_checked: 0,
            #[cfg(target_arch = "wasm32")]
            splice_short: None,
            pc_ordered: p.plan.operations.windows(2).all(|w| w[0].pc < w[1].pc),
            #[cfg(all(target_arch = "wasm32", feature = "fusion-observation"))]
            observed_end: {
                #[cfg(feature = "fragment-fusion")]
                let ordinary = !fused;
                #[cfg(not(feature = "fragment-fusion"))]
                let ordinary = true;
                ordinary.then(|| crate::fusion::LinearEnd::certify(&p.plan)).flatten()
            },
            plan: p.plan,
            epoch: (w.invalidated, w.evictions),
            memory_epoch: memory.code_epoch(),
        });
        self.work.bindings += 1;
        true
    }
    pub fn entry(&self, pc: u64) -> Option<(u64, u64)> {
        let id = self.addresses.get(self.offset(pc)?)?;
        let e = &self.entries[id as usize];
        Some((e.generation, e.version.as_ref()?.artifact))
    }
    pub fn released(&mut self) -> Option<u32> {
        self.released.pop()
    }
    #[cfg(all(target_arch = "wasm32", feature = "fusion-observation"))]
    fn fragment(pc: u64, slot: u32, entry: &Entry, version: &Version) -> crate::fusion::Fragment {
        crate::fusion::Fragment {
            pc,
            slot,
            revision: entry.generation,
            request: version.artifact,
        }
    }
    #[cfg(all(target_arch = "wasm32", feature = "fusion-observation"))]
    pub fn observation_fragment(
        &self,
        pc: u64,
    ) -> Option<(crate::fusion::Fragment, crate::fusion::LinearEnd)> {
        let id = self.addresses.get(self.offset(pc)?)?;
        let entry = &self.entries[id as usize];
        let version = entry.version.as_ref()?;
        // Pure metadata lookup. The actual dispatch still validates the version.
        Some((Self::fragment(pc, id, entry, version), version.observed_end?))
    }
    #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
    pub(crate) fn upgrade_sources_live(
        &mut self,
        proposal: &crate::fusion::Proposal,
        index: &SpanIndex,
        memory: &Memory,
    ) -> bool {
        proposal.versions().all(|expected| {
            self.observation_fragment(expected.pc)
                .is_some_and(|(live, _)| live == expected)
                && self.ready(expected.pc, index, memory)
        })
    }
    #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
    pub(crate) fn prepare_upgrade(
        &mut self,
        proposal: &crate::fusion::Proposal,
        index: &SpanIndex,
        memory: &Memory,
    ) -> bool {
        if self.pending.is_some() || !self.upgrade_sources_live(proposal, index, memory) {
            return false;
        }
        let plan = proposal.assemble(proposal.versions().map(|fragment| {
            // All exact versions were checked above under this same borrow.
            let (_, end) = self.observation_fragment(fragment.pc).unwrap();
            (self.plan(fragment.pc).unwrap(), end)
        }));
        plan.is_some_and(|plan| self.prepare(plan))
    }
    #[cfg(target_arch = "wasm32")]
    pub fn run(
        &mut self,
        cpu: &mut Cpu,
        budget: u32,
        memory: &mut Memory,
        index: &mut SpanIndex,
        single_mapping: bool,
        linked: bool,
        #[cfg(feature = "fusion-observation")] observing: bool,
    ) -> Option<Executed> {
        // One owner-local hint, not a second address index. A budget cut
        // can only select the exact successor in the same bound version.
        // A real entry always wins and both routes revalidate every dependency.
        let cursor = self.cursor.take();
        let direct = self.addresses.get(self.offset(cpu.pc)?);
        #[cfg(target_arch = "wasm32")]
        let resumes_join = cursor.as_ref().is_some_and(|c| {
            self.entries.get(c.entry as usize).is_some_and(|e| {
                e.generation == c.generation && e.version.as_ref().is_some_and(|v| {
                    v.joined && v.plan.operations.get(c.operation as usize).is_some_and(|op| op.pc == cpu.pc)
                })
            })
        }) && linked && self.validate(cursor.as_ref().unwrap().entry, index, memory);
        let (id, scratch) = if let Some(id) = direct.filter(|&id| !resumes_join && self.validate(id, index, memory)) {
            (id, 0)
        } else {
            let c = cursor.filter(|_| linked)?;
            let e = &self.entries[c.entry as usize];
            let plan = &e.version.as_ref()?.plan;
            if e.generation != c.generation || plan.operations[c.operation as usize].pc != cpu.pc {
                return None;
            }
            let delta = u32::try_from(cpu.pc.checked_sub(plan.entry)?).ok()?;
            if !resumes_join && !self.validate(c.entry, index, memory) {
                return None;
            }
            (c.entry, u64::from(delta) << 32 | u64::from(c.operation))
        };
        let v = self.entries[id as usize].version.as_ref().unwrap();
        #[cfg(feature = "fusion-observation")]
        let pc_before = cpu.pc;
        let mut frame = CallFrame {
            cpu,
            memory,
            scratch,
            last_pc: 0,
            index,
            fault: None,
            single_mapping,
            byte_copy: v.byte_copy,
            dst: 0,
            next: 0,
            operands: if v.template { &v.plan.operations } else { &[] },
        };
        // The embedding only installs the exact requested module's export.
        let run: unsafe extern "C" fn(*mut CallFrame, u32) -> u32 =
            unsafe { std::mem::transmute(v.function) };
        let retired = unsafe { run(&mut frame, budget) };
        // Last-op exits are O(1). An early taken conditional in an ordered
        // cold prefix is identified by binary search in its immutable plan.
        // Don't scan operations, request code on a mere cut, or assume that
        // the branch's unchosen destination is the actual successor.
        // This is cold acquisition metadata, not a fusion crossing witness.
        use crate::{
            region::{ExitKind, Target},
            x86::Instruction as I,
        };
        let last = v.plan.operations.last();
        let completed = retired != 0 && last.is_some_and(|op| op.pc == frame.last_pc);
        let returned =
            completed && last.is_some_and(|op| matches!(op.rule.instruction, I::Return(_)));
        let outside_direct = linked
            && retired != 0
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
        if linked && v.cursor && retired == budget && !returned && !outside_direct
            && frame.fault.is_none() && v.pc_ordered && cpu.pc > v.plan.entry
        {
            if let Ok(i) = v.plan.operations.binary_search_by_key(&cpu.pc, |op| op.pc) {
                self.cursor = Some(Cursor {
                    entry: id,
                    operation: i as u32,
                    generation: self.entries[id as usize].generation,
                });
            }
        }
        Some(Executed {
            #[cfg(target_arch = "wasm32")]
            closing_handoff: (completed && frame.fault.is_none() && !v.joined
                && (v.splice_checked != self.work.bindings || v.splice_short.is_some_and(|(reg, threshold)| {
                    let laps = cpu.registers[reg] as u32;
                    laps == 0 || laps > threshold
                })) && last.is_some_and(|op| {
                matches!(op.rule.instruction, I::Branch(5, ..))
                    && matches!(op.taken, Target::Outside(e) if e.pc == cpu.pc && matches!(e.kind, ExitKind::Handoff | ExitKind::Cold))
                    && matches!(op.fallthrough, Target::Outside(e) if e.pc != cpu.pc)
            })).then_some((id, self.entries[id as usize].generation)),
            returned,
            outside_direct,
            retired,
            last_pc: frame.last_pc,
            fault: frame.fault,
            #[cfg(feature = "fusion-observation")]
            observed: if observing && frame.fault.is_none() {
                v.observed_end.and_then(|end| {
                    let fragment = Self::fragment(pc_before, id, &self.entries[id as usize], v);
                    end.invocation(fragment, budget, retired, frame.last_pc, cpu.pc)
                })
            } else {
                None
            },
        })
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn run(
        &mut self,
        _: &mut Cpu,
        _: u32,
        _: &mut Memory,
        _: &mut SpanIndex,
        _: bool,
        _: bool,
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
    if !frame.operands.is_empty() {
        return u32::from(template::stage(frame, first, second).is_some());
    }
    if let Some(shape) = frame.byte_copy {
        let Ok(budget) = u32::try_from(first) else {
            return 0;
        };
        if second != 0 {
            return 0;
        }
        return byte_copy::execute(frame, budget, shape);
    }
    let memory = unsafe { &mut *frame.memory };
    let result = memory.stack_word(first, second, frame.single_mapping, unsafe {
        &mut *frame.index
    });
    match result {
        Ok(()) => 1,
        Err(fault) => {
            frame.fault = Some(fault);
            0
        }
    }
}
#[cfg(test)]
#[path = "../test/unit/code.rs"]
mod tests;
