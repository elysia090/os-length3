//! Resident Tier-0 runs first-hit instructions in Wasm without compiling a new
//! module. Observable state is committed per instruction and retained at Stop.
use crate::{
    cache::{RelImage, SpanHandle, SpanIndex},
    code::Code,
    cpu::Cpu,
    elf::{ElfError, Image},
    hot::HotLoops,
    memory::{Fault, Memory, READ, WRITE},
    region::{Exit, ExitKind, Graph, NodeId, Operation, Plan, Target},
    rule::{DecodeError, RuleStore, Work},
    x86::Instruction,
};
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    Budget,
    Syscall,
    Exit(u8),
    Fault(Fault),
    Unsupported,
    TooLong,
    GeneralProtection,
    DivideError,
    Capacity,
    Catalog,
    Hot { header: u64, backedge: u64 },
}
#[derive(Clone, Copy, Debug)]
pub struct TimeSample {
    pub seconds: i64,
    pub nanoseconds: u32,
}
pub use crate::fs::InputEntry;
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
struct Linked {
    at: Option<u64>,
    // This is a hint for nested normal return *origins*, not a shadow
    // guest stack: a changed return still goes wherever the guest requested.
    returns: Vec<u64>,
    // requests, actual builds, actual cold decodes, emitted instructions, binds.
    meter: Option<[u64; 5]>,
    prepared_decodes: u64,
}
pub struct Engine {
    pub(crate) memory: Memory,
    pub(crate) index: SpanIndex,
    rules: RuleStore,
    pub cpu: Cpu,
    pub work: Work,
    pub(crate) load_work: crate::elf::LoadWork,
    placements: RelImage<(SpanHandle, u64)>,
    base: u64,
    pub(crate) hot: HotLoops,
    terminal: Option<Stop>,
    code: Code,
    compile_entries: bool,
    // Only the source-owning Image enables cold successor acquisition. A
    // resident CPU or externally owned syscall engine keeps its older mode.
    linked: Option<Box<Linked>>,

    pub(crate) cold_pending: bool,
    pub(crate) static_process: bool,
    cold_entry: Option<u64>,
    resident_once: Option<u64>,
    learning_rejected: u64,
    catalog: crate::catalog::Owner,
    graph: Graph,
    #[cfg(all(target_arch = "wasm32", feature = "fusion-observation"))]
    observation: Option<Box<crate::fusion::Recorder>>,
    #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
    fusion: crate::fusion::Upgrade,
    entry: u64,
    phdr: u64,
    phnum: u16,
    pub(crate) repeat_flags: Option<(u64, u64)>,
    pub(crate) process: crate::linux::Process,
    pub(crate) external_calls: bool,
    pub(crate) call_pending: bool,
    pub(crate) call_sequence: u64,
    #[cfg(all(target_arch = "wasm32", feature = "acknowledged-output"))]
    pub(crate) acknowledged: Option<acknowledged::Output>,
}
impl Engine {
    pub fn mapped(entry: u64, stack: u64, memory: Box<dyn crate::memory::ExternalMemory>) -> Self {
        let mut engine = Self::new(entry & !0xffff_ffff, u32::MAX); // Mapped starts share a 4-GiB window.
        engine.memory = Memory::external(memory);
        engine.cpu.pc = entry;
        engine.cpu.registers[4] = stack;
        engine.external_calls = true;
        engine
    }
    pub fn enter(&mut self, cpu: Cpu) -> bool {
        if !self.memory.is_external()
            || cpu
                .pc
                .checked_sub(self.base)
                .is_none_or(|n| n >= u32::MAX as u64)
        {
            return false;
        }
        self.cpu = cpu;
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
        Self {
            memory: Memory::default(),
            index: SpanIndex::new(8192),
            rules: RuleStore::default(),
            cpu: Cpu::default(),
            work: Work::default(),
            load_work: crate::elf::LoadWork::default(),
            placements: RelImage::new_adaptive(length),
            base,
            hot: HotLoops::new(base, length),
            terminal: None,
            code: Code::new(base, length),
            compile_entries: false,
            linked: None,
            cold_pending: false,
            static_process: false,
            cold_entry: None,
            resident_once: None,
            learning_rejected: 0,
            catalog: crate::catalog::Owner::new(length),
            graph: Graph::new(base, length),
            #[cfg(all(target_arch = "wasm32", feature = "fusion-observation"))]
            observation: None,
            #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
            fusion: crate::fusion::Upgrade::default(),
            entry: base,
            phdr: 0,
            phnum: 0,
            repeat_flags: None,
            process: crate::linux::Process::new(base + length as u64),
            external_calls: false,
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
        if argv.is_empty() || argv.len() + env.len() > 4096 {
            return Err(Stop::Capacity);
        }
        let total = argv.iter().chain(env)
            .try_fold(0usize, |n, s| n.checked_add(s.len() + 1))
            .ok_or(Stop::Capacity)?;
        if total > 128 * 1024 || argv.iter().chain(env).any(|s| s.contains(&0)) {
            return Err(Stop::Capacity);
        }
        self.map_stack(0x7fff_ff00_0000, 64)?;
        let mut cursor = self.cpu.registers[4];
        let mut pointers = Vec::new();
        for string in argv.iter().chain(env) {
            cursor = cursor
                .checked_sub(string.len() as u64 + 1)
                .ok_or(Stop::Capacity)?;
            for (i, &b) in string.iter().enumerate() {
                self.write_memory(cursor + i as u64, 1, b as u64)
                    .map_err(Stop::Fault)?;
            }
            self.write_memory(cursor + string.len() as u64, 1, 0)
                .map_err(Stop::Fault)?;
            pointers.push(cursor);
        }
        cursor -= 16;
        let random_address = cursor;
        for (i, &b) in random.iter().enumerate() {
            self.write_memory(cursor + i as u64, 1, b as u64)
                .map_err(Stop::Fault)?;
        }
        let aux = [
            (3, self.phdr),
            (4, 56),
            (5, self.phnum as u64),
            (6, 4096),
            (7, 0),
            (8, 0),
            (9, self.entry),
            (11, 65534),
            (12, 65534),
            (13, 65534),
            (14, 65534),
            (16, 0),
            (17, 100),
            (23, 0),
            (25, random_address),
            (31, pointers[0]),
            (0, 0),
        ];
        let mut words = vec![argv.len() as u64];
        words.extend_from_slice(&pointers[..argv.len()]);
        words.push(0);
        words.extend_from_slice(&pointers[argv.len()..]);
        words.push(0);
        for (k, v) in aux {
            words.push(k);
            words.push(v);
        }
        cursor = cursor
            .checked_sub(words.len() as u64 * 8)
            .ok_or(Stop::Capacity)?
            & !15;
        for (i, &v) in words.iter().enumerate() {
            self.write_memory(cursor + i as u64 * 8, 8, v)
                .map_err(Stop::Fault)?;
        }
        self.cpu = Cpu {
            pc: self.entry,
            ..Cpu::default()
        };
        self.cpu.registers[4] = cursor;
        self.terminal = None;
        self.call_pending = false;
        #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
        self.abandon_fusion();
        Ok(())
    }
    /// Select the external process owner before execution. A pending call
    /// cannot change owners or be replayed by another run invocation.
    pub fn external_calls(&mut self) -> bool {
        if self.work.retired != 0 || self.call_pending || self.acknowledged_enabled() {
            return false;
        }
        self.external_calls = true;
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
    pub fn invalidation_work(&self) -> crate::cache::InvalidationWork {
        self.index.work()
    }
    /// Enable host-serviced cold entry compilation before this owner executes.
    /// The same backend and dependency validation are used for heated regions.
    pub fn linked_entries(&mut self) -> bool {
        if self.external_calls || self.memory.is_external() || !self.compile_entries() {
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
    fn linked_return(&mut self, target: u64) {
        if let Some(h) = self.linked.as_mut() {
            h.at = if h.returns.last() == Some(&target) {
                h.returns.pop();
                Some(target)
            } else {
                h.returns.clear();
                None
            };
        }
    }
    fn after_scalar_linked(&mut self, op: Instruction, next: u64) {
        let target = self.cpu.pc;
        if matches!(op, Instruction::Return(_)) {
            self.linked_return(target);
        } else if let Some(h) = self.linked.as_mut() {
            h.at = Some(target);
            if matches!(op, Instruction::Call(_) | Instruction::Indirect(true, _)) {
                h.returns.push(next);
            }
            if matches!(
                op,
                Instruction::Jump(_) | Instruction::Branch(_, _) | Instruction::Call(_)
            ) {
                self.cold_entry = Some(target);
            }
        }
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
    /// New-style direct launches never inherit raw wrapper recipe heuristics.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn enable_direct_loops(&mut self) {
        self.code.enable_direct_loops();
    }
    fn resolve(&mut self, pc: u64) -> Result<(crate::rule::Rule, SpanHandle), Stop> {
        let offset = self.relative_pc(pc).ok_or(Stop::Unsupported)?;
        self.resolve_at(pc, offset)
    }
    #[inline]
    fn relative_pc(&self, pc: u64) -> Option<u32> {
        pc.checked_sub(self.base).and_then(|n| u32::try_from(n).ok())
    }
    #[inline(never)]
    fn resolve_at(&mut self, pc: u64, offset: u32) -> Result<(crate::rule::Rule, SpanHandle), Stop> {
        let epoch = self.memory.code_epoch();
        let placement = self.placements.get(offset);
        if let Some((handle, previous)) = placement {
            if let Some(id) = self.refresh_placement_cold(offset, handle, previous, epoch) {
                return self.finish_resolved(id, handle);
            }
        }
        let resolved = self.rules.resolve(&self.memory, pc, &mut self.work).map_err(|e| match e {
            DecodeError::Fault(f) => Stop::Fault(f),
            DecodeError::TooLong => Stop::TooLong,
            DecodeError::Unsupported => Stop::Unsupported,
        })?;
        let handle = self.index.insert_fast(pc, &resolved).ok_or(Stop::Capacity)?;
        if !self.placements.set(offset, (handle, epoch)) {
            self.discard_unplaceable(handle);
            return Err(Stop::Unsupported);
        }
        if placement.is_none() {
            self.work.unique_starts += 1;
        }
        // Observe-only owners still export discoveries; "consumes" is not
        // an observation permission. Disabled owners need no record copy.
        if self.catalog.is_enabled() {
            self.catalog.observe(offset, resolved.id, self.rules.record_copy(resolved.id));
        }
        self.finish_resolved(resolved.id, handle)
    }
    #[inline]
    fn finish_resolved(&self, id: u32, handle: SpanHandle) -> Result<(crate::rule::Rule, SpanHandle), Stop> {
        let rule = self.rules.rule(id);
        if self.static_process && rule.flags & crate::x86::RULE_STATIC_FORBIDDEN != 0 {
            return Err(Stop::Unsupported);
        }
        Ok((rule, handle))
    }
    #[cold]
    #[inline(never)]
    fn discard_unplaceable(&mut self, handle: SpanHandle) {
        self.index.invalidate(handle);
    }

    // A first-seen PC need not compile the already-placed authorization
    // and invalidation paths. Neither success nor failure trusts the hint.
    #[cold]
    #[inline(never)]
    fn refresh_placement_cold(
        &mut self, offset: u32, handle: SpanHandle, previous: u64, epoch: u64,
    ) -> Option<u32> {
        let id = self.index.get(handle)?;
        if previous != epoch {
            if !self.index.authorize(handle, |a, s| self.memory.authorized(a, s)) {
                self.index.invalidate(handle);
                return None;
            }
            self.placements.set(offset, (handle, epoch));
        }
        self.work.placement_hits += 1;
        Some(id)
    }

    fn prepare(&mut self, offset: Option<u32>) -> Result<(crate::rule::Rule, NodeId), Stop> {
        let pc = self.cpu.pc;
        let offset=offset.ok_or(Stop::Unsupported)?;
        let (rule, handle) = self.resolve_at(pc,offset)?;
        let node=self.graph.admit_at(pc,offset,rule,handle).ok_or(Stop::Capacity)?;
        Ok((rule, node))
    }
    /// Build only a bounded straight-line prefix of the newly selected entry.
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
        for _ in 0..64 {
            if pc != entry && self.code.ready(pc, &self.index, &self.memory) {
                let last = operations.last_mut().unwrap();
                let handoff = Target::Outside(Exit {
                    pc,
                    kind: ExitKind::Handoff,
                });
                if !matches!(last.rule.instruction, Instruction::Branch(..))
                    || matches!(last.taken,Target::Outside(e) if e.pc==pc)
                {
                    last.taken = handoff;
                }
                last.fallthrough = handoff;
                handoffs = 1;
                break;
            }
            let Ok((rule, dependency)) = self.resolve(pc) else {
                break;
            };
            if !crate::tier::supported(rule.instruction)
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
            if let Some(last) = operations.last_mut() {
                let inside = Target::Inside(position);
                // The fallthrough is already part of this real module. Keep a
                // conditional's other target as its own dynamic outside edge.
                if !matches!(last.rule.instruction, Instruction::Branch(..))
                    || matches!(last.taken,Target::Outside(e) if e.pc==pc)
                {
                    last.taken = inside;
                }
                last.fallthrough = inside;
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
            if (self.linked.is_none() && matches!(rule.instruction, Instruction::Branch(..)))
                || matches!(
                    rule.instruction,
                    Instruction::Jump(_)
                        | Instruction::Return(_)
                        | Instruction::Push(_, _)
                        | Instruction::Pop(_, _)
                )
            {
                break;
            }
            pc = next;
        }
        if operations.is_empty() {
            return false;
        }
        self.code.prepare(Plan {
            entry,
            operations,
            dependencies,
            handoffs,
        })
    }
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn observe_learning(&mut self, consume: bool) -> bool {
        if self.memory.is_external() || self.work.units != 0 {
            return false;
        }
        self.catalog.enable(consume)
    }
    /// Import only the private preparation channel of this owned Image. Rule
    /// records confer content knowledge, not placement or executable authority.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn import_learning(&mut self, artifact: u32, bytes: &[u8]) -> bool {
        if self.memory.is_external() || self.work.units != 0 {
            return false;
        }
        let accepted = if artifact == 0 {
            if let Some(records) = crate::learning::read_rules(bytes) {
                records.into_iter().all(|record| self.rules.learn(record))
            } else {
                false
            }
        } else if let Some(record) = crate::learning::read_plan(bytes) {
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
        let Some((rules, plans)) = crate::learning::read_bundle(bytes) else {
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
        self.code
            .pending_record(&self.index, &self.rules)
            .map(|record| crate::learning::plan_bytes(&record))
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
            return false;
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
        u32::try_from(self.code.pending_entry()?.checked_sub(self.base)?).ok()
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
                let ok = if let Some(record) = crate::learning::read_plan(&bytes) {
                    if record.entry != self.base + u64::from(offset) {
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
    pub fn run(&mut self,budget:u32,io:&mut impl Io)->Stop{
        // Each field is owned by its original subsystem; do not maintain a
        // second mutable mask that could survive reset, rebind or guest exit.
        if self.scalar_blockers()!=0 {return self.run_full(budget,io,None);}
        self.run_scalar_fast(budget,io)
    }
    #[inline]
    fn scalar_blockers(&self)->u16 {
        u16::from(self.call_pending || self.terminal.is_some())
          | (u16::from(self.acknowledged_enabled() || self.acknowledged_waiting())<<1)
          | (u16::from(self.cold_entry.is_some() || self.resident_once.is_some())<<2)
          | (u16::from(self.code.has_entries() || self.code.has_preparations())<<3)
          | (u16::from(self.linked.as_ref().is_some_and(|h|h.at.is_some()))<<4)
          | (u16::from(self.catalog.consumes())<<5)
          | (u16::from(cfg!(all(target_arch="wasm32",feature="fusion-observation")))<<6)
    }
    #[inline(never)]
    fn run_scalar_fast(&mut self,mut left:u32,io:&mut impl Io)->Stop {
        while left>0 {
            let pc=self.cpu.pc;
            let (rule,node)=match self.prepare(self.relative_pc(pc)) {Ok(v)=>v,Err(s)=>return s};
            // Full continuation uses this admitted record once: replaying
            // resolve/admit would duplicate placement and graph observations.
            if self.graph.bridge_due(node) || rule.flags & crate::x86::RULE_REP_MOVS!=0 {
                return self.run_full(left,io,Some((rule,node)));
            }
            let next=pc.wrapping_add(u64::from(rule.length));
            left-=1;self.work.units+=1;
            match self.step(&rule.instruction,next,io){
                Err(s)=>return s,
                Ok(Some(s))=>{
                    self.work.retired+=1;
                    if matches!(s,Stop::Budget){self.graph.retired(node,self.cpu.pc);}
                    if matches!(s,Stop::Exit(_)){self.terminal=Some(s.clone());}
                    return s;
                }
                Ok(None)=>{
                    if rule.flags & crate::x86::RULE_STRING==0 || self.cpu.pc!=pc {
                        self.work.retired+=1;self.graph.retired(node,self.cpu.pc);
                    }
                }
            }
            if rule.flags & crate::x86::RULE_CTRL !=0 {
                if let Some(s)=self.after_fast_control(pc,next,&rule.instruction){return s;}
            }
            if left!=0 && self.scalar_blockers()!=0{return self.run_full(left,io,None);}
        }
        Stop::Budget
    }
    #[cold] #[inline(never)]
    fn after_fast_control(&mut self,pc:u64,next:u64,ins:&Instruction)->Option<Stop>{
        if self.compile_entries && matches!(ins,Instruction::Indirect(..)){self.cold_entry=Some(self.cpu.pc);}
        if let Instruction::Branch(_,d)|Instruction::Jump(d)=*ins{
            let target=next.wrapping_add(d as u64);
            if self.hot.branch(pc,target,self.cpu.pc==target,self.work.retired) && self.prepare_region(target,false){
                self.work.promoted+=1;return Some(Stop::Hot{header:target,backedge:pc});
            }
        }
        None
    }
    #[cold] #[inline(never)]
    fn run_full(&mut self, budget:u32, io:&mut impl Io,
        mut admitted:Option<(crate::rule::Rule,NodeId)>)->Stop {
        if self.call_pending || self.acknowledged_waiting() {
            return Stop::Syscall;
        }
        if let Some(stop) = &self.terminal {
            return stop.clone();
        }
        #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
        if budget != 0 {
            // A new positive run before settlement abandons the optional
            // request rather than pausing an already runnable version.
            if let Some(request) = self.fusion.awaiting() {
                self.decline_fusion(request);
            }
        }
        let mut left = budget;
        #[cfg(all(target_arch = "wasm32", feature = "fusion-observation"))]
        let mut observation_grant = self
            .observation
            .as_mut()
            .and_then(|r| r.begin(budget, self.work.units));
        // A refusal grants no authority. Reconsider after a page/index/budget
        // boundary, a different PC, an observed code invalidation, or leaving
        // this synchronous run. Scalar memory checks still run every time.
        let mut declined: Option<(u64, u32, u64)> = None;
        while left > 0 {
            let (previous_decline,resident_once,linked,rule,node)=if let Some((r,n))=admitted.take(){
                (None,false,false,r,n)
            }else{
            let dispatch_pc = self.cpu.pc;
            let offset = self.catalog.consumes().then(|| self.relative_pc(dispatch_pc));
            if let Some(Some(offset)) = offset {
                if self.catalog.next(offset) {
                    return Stop::Catalog;
                }
            }
            let previous_decline = declined.take();
            let resident_once = self.resident_once == Some(self.cpu.pc);
            if let Some(entry) = self
                .cold_entry
                .take()
                .filter(|&pc| pc == self.cpu.pc && !resident_once)
            {
                if self.acquire_cold_entry(entry) {
                    return Stop::Hot { header: entry, backedge: entry };
                }
            }
            #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
            if !resident_once
                && matches!(&self.fusion, crate::fusion::Upgrade::Armed(p) if p.root() == self.cpu.pc)
                && self.try_fusion(self.cpu.pc)
            {
                let pc = self.cpu.pc;
                return Stop::Hot { header: pc, backedge: pc };
            }
            let linked = self
                .linked
                .as_ref()
                .is_some_and(|h| h.at == Some(self.cpu.pc));
            let executed = if self.code.has_entries() {
                self.code.run(
                    &mut self.cpu,
                    left,
                    &mut self.memory,
                    &mut self.index,
                    self.static_process,
                    linked,
                    #[cfg(all(target_arch = "wasm32", feature = "fusion-observation"))]
                    observation_grant.is_some(),
                )
            } else {
                None
            };
            if let Some(ref execution) = executed {
                #[cfg(all(target_arch = "wasm32", feature = "fusion-observation"))]
                if let (Some(recorder), Some(grant)) = (&mut self.observation, &mut observation_grant) {
                    recorder.dispatched(grant, self.work.units, execution.observed);
                }
                match self.account_compiled(execution, &mut left, linked) {
                    Ok(true) => continue,
                    Ok(false) => (),
                    Err(stop) => return stop,
                }
                // A live compiled entry that declined a guarded operation must
                // use precise resident execution, not repeatedly rebind itself.
            }
            if !resident_once
                && executed.is_none()
                // Native Code::run is a stub. Preserve its historical
                // dependency validation of bound entries in restore_entry.
                && (self.code.has_preparations()
                    || cfg!(not(target_arch = "wasm32")) && self.code.has_entries())
                && self.restore_observed(self.cpu.pc)
            {
                return Stop::Hot {
                    header: self.cpu.pc,
                    backedge: self.cpu.pc,
                };
            }
            // Reuse a checked offset only for the exact same PC.
            let offset = if self.cpu.pc == dispatch_pc {
                offset.unwrap_or_else(|| self.relative_pc(dispatch_pc))
            } else {
                self.relative_pc(self.cpu.pc)
            };
            let (rule, node) = match self.prepare(offset) {
                Ok(rule) => rule,
                Err(stop) => return stop,
            };
                (previous_decline,resident_once,linked,rule,node)
            };
            let pc = self.cpu.pc;
            if !resident_once
                && self.graph.bridge_due(node)
                && !self.code.ready(pc, &self.index, &self.memory)
            {
                self.graph.requested(node);
                if self.prepare_region(pc, true) {
                    self.work.promoted += 1;
                    return Stop::Hot {
                        header: pc,
                        backedge: pc,
                    };
                }
            }
            self.resident_once = None;
            let next = pc.wrapping_add(rule.length as u64);
            if self.acknowledged_enabled() && matches!(rule.instruction, Instruction::Syscall) {
                if let Some(stop) = self.acknowledged_checkpoint(rule.instruction, next, node) {
                    return stop;
                }
            }
            if let Instruction::String {
                op: crate::x86::StringOp::Move,
                width,
                repeat: 0xf3,
                narrow,
                fs,
            } = rule.instruction
            {
                let prior = previous_decline.filter(|&(at, until, rev)| {
                    at == pc && until < left && rev == self.index.work().invalidated
                });
                if prior.is_some() {
                    declined = prior;
                } else {
                    match self.try_repeated_move(width, narrow, fs, left, next) {
                        Ok(n) => {
                            left -= n;
                            self.work.units += u64::from(n);
                            if self.cpu.pc != pc {
                                if linked {
                                    self.after_scalar_linked(rule.instruction, next);
                                }
                                self.work.retired += 1;
                                self.graph.retired(node, self.cpu.pc);
                            }
                            continue;
                        }
                        Err(n) if n > 1 => {
                            debug_assert!(n <= left);
                            declined = Some((pc, left - n, self.index.work().invalidated));
                        }
                        Err(_) => {}
                    }
                }
            }
            left -= 1;
            self.work.units += 1;
            let step = self.step(&rule.instruction, next, io);
            // Propagate origin only after an actually committed scalar
            // operation (including a syscall yielding at its I/O checkpoint).
            if linked && step.is_ok() {
                self.after_scalar_linked(rule.instruction, next);
            }
            let retires = !matches!(rule.instruction, Instruction::String { .. }) || self.cpu.pc != pc;
            match step {
                Err(stop) => return stop,
                Ok(Some(stop)) => {
                    self.work.retired += 1;
                    if matches!(stop, Stop::Budget) {
                        self.graph.retired(node, self.cpu.pc);
                    }
                    if matches!(stop, Stop::Exit(_)) {
                        self.terminal = Some(stop.clone());
                    }
                    return stop;
                }
                Ok(None) => {
                    // A REP instruction may be stopped at an iteration boundary.
                    // Its architectural retirement occurs only on its final iteration.
                    if retires {
                        self.work.retired += 1;
                    }
                }
            }
            if retires {
                self.graph.retired(node, self.cpu.pc);
            }
            if self.compile_entries && matches!(rule.instruction, Instruction::Indirect(_, _)) {
                self.cold_entry = Some(self.cpu.pc);
            }
            if let Instruction::Branch(_, d) | Instruction::Jump(d) = rule.instruction {
                let target = next.wrapping_add(d as u64);
                let taken = self.cpu.pc == target;
                if self.hot.branch(pc, target, taken, self.work.retired)
                    && self.prepare_region(target, false)
                {
                    self.work.promoted += 1;
                    return Stop::Hot {
                        header: target,
                        backedge: pc,
                    };
                }
            }
        }
        Stop::Budget
    }
    #[cold]
    #[inline(never)]
    fn acquire_cold_entry(&mut self, entry: u64) -> bool {
        if let Some(h) = self.linked.as_mut() {
            h.at = Some(entry);
        }
        let before = (self.code.work, self.work.decoded);
        let prepared = self.restore_entry(entry) || self.prepare_entry(entry);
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
        if prepared {
            self.cold_pending = true;
        }
        prepared
    }

    // Only an attempted optimized region enters this path. It is hot once
    // that region is installed, so keep the body separate, not marked cold.
    #[inline(never)]
    fn account_compiled(
        &mut self, execution: &crate::code::Executed, left: &mut u32, linked: bool,
    ) -> Result<bool, Stop> {
        let ran = execution.retired;
        let last_pc = execution.last_pc;
        if ran > 0 {
            self.graph.compiled_exit(last_pc, self.cpu.pc);
            *left -= ran;
            self.work.units += ran as u64;
            self.work.retired += ran as u64;
            self.work.tier1_retired += ran as u64;
            self.work.tier1_entries += 1;
        }
        if let Some(fault) = execution.fault {
            self.work.units += 1;
            return Err(Stop::Fault(fault));
        }
        if ran > 0 {
            if execution.returned {
                self.hot.leave();
            }
            if linked {
                if execution.returned {
                    self.linked_return(self.cpu.pc);
                } else {
                    self.linked.as_mut().unwrap().at = Some(self.cpu.pc);
                    if execution.outside_direct {
                        self.cold_entry = Some(self.cpu.pc);
                    }
                }
            }
            return Ok(true);
        }
        Ok(false)
    }

    #[cold]
    #[inline(never)]
    fn prepare_region(&mut self, entry: u64, bridge: bool) -> bool {
        if self.code.ready(entry, &self.index, &self.memory) {
            return false;
        }
        let code = &mut self.code;
        let Some(plan) = self.graph.plan(entry, &self.index, |pc| {
            code.ready(pc, &self.index, &self.memory)
        }) else {
            return false;
        };
        if bridge && plan.handoffs == 0 {
            return false;
        }
        self.code.prepare(plan)
    }
    /// A synchronous raw owner may decline optional hot compilation. Progress
    /// then comes from one real resident operation, not repeated preparation at
    /// the same PC. A zero budget preserves this one-operation choice.
    pub(crate) fn decline_preparation(&mut self, request: u64) -> bool {
        #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
        if self.fusion.awaiting() == Some(request) {
            return self.decline_fusion(request);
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
        #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
        if self.fusion.awaiting() == Some(request) {
            return false;
        }
        let Some(record) = self.code.pending_record(&self.index, &self.rules) else {
            return false;
        };
        self.code.learn(artifact, record)
    }
    /// The owner has filled a private Wasm slot. Only Code::bind may publish
    /// it after rechecking this pending ticket and every live dependency.
    /// An immutable shared recipe is a candidate, never execution permission.
    pub fn bind(&mut self, request: u64, slot: u32) -> bool {
        #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
        let fused = if let Some(attempt) = self.fusion.settle(request) {
            if attempt.units != self.work.units
                || attempt.proposal.root() != self.cpu.pc
                || !self.fusion_authorized(&attempt.proposal)
                || !self.code.upgrade_sources_live(&attempt.proposal, &self.index, &self.memory)
            {
                self.code.decline(request);
                return false;
            }
            true
        } else {
            false
        };
        #[cfg(not(all(target_arch = "wasm32", feature = "fragment-fusion")))]
        let fused = false;
        let entry = self.code.pending_entry();
        let was_cold = self.cold_pending;
        self.cold_pending = false;
        let current = request != 0 && self.code.request() == request;
        if !self.code.bind(
            request,
            slot,
            &self.index,
            &self.memory,
            #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
            fused,
        ) {
            if current && !fused {
                if let Some(pc) = entry {
                    self.code.forget_learned(pc);
                }
            }
            return false;
        }
        if was_cold {
            if let Some(m) = self.linked.as_mut().and_then(|h| h.meter.as_mut()) {
                m[4] += 1;
            }
        }
        if let Some(plan) = entry.and_then(|pc| self.code.plan(pc)) {
            self.graph.compiled(request, plan);
        }
        true
    }
    #[cfg(all(target_arch = "wasm32", feature = "fusion-observation"))]
    pub(crate) fn install_observation(&mut self, entries: Vec<Vec<u64>>) -> bool {
        if self.memory.is_external() {
            return false;
        }
        let paths = entries
            .into_iter()
            .map(|path| {
                path.into_iter()
                    .map(|pc| self.code.observation_fragment(pc))
                    .collect::<Option<Vec<_>>>()
            })
            .collect::<Option<Vec<_>>>();
        let Some(policy) = paths.and_then(crate::fusion::Policy::new) else {
            return false;
        };
        let installed = if let Some(recorder) = &mut self.observation {
            recorder.install(policy)
        } else {
            self.observation = Some(Box::new(crate::fusion::Recorder::new(policy)));
            true
        };
        #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
        if installed {
            self.abandon_fusion();
        }
        installed
    }
    #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
    fn can_fuse(&self) -> bool {
        // An internal edge must not hide a required host preparation or
        // a catalog delivery. Linked cold acquisition also stays on its
        // ordinary dispatcher. The diagnostic splice cannot alter either.
        !self.memory.is_external() && !self.catalog.is_enabled()
            && self.linked.is_none() && !self.static_process && !self.external_calls
    }
    #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
    fn fusion_authorized(&self, proposal: &crate::fusion::Proposal) -> bool {
        self.can_fuse() && self.observation.as_ref().is_some_and(|r| r.authorizes(proposal))
    }
    #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
    pub(crate) fn arm_fusion(&mut self, candidate: usize) -> bool {
        if !matches!(self.fusion, crate::fusion::Upgrade::Idle)
            || self.code.request() != 0 || self.terminal.is_some() || !self.can_fuse()
        {
            return false;
        }
        let Some(proposal) = self.observation.as_ref().and_then(|r| r.proposal(candidate)) else {
            return false;
        };
        self.fusion = crate::fusion::Upgrade::Armed(proposal);
        true
    }
    #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
    pub(crate) fn decline_fusion(&mut self, request: u64) -> bool {
        self.fusion.settle(request).is_some() && self.code.decline(request)
    }
    #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
    fn abandon_fusion(&mut self) {
        self.fusion.invalidate_arm();
        if let Some(request) = self.fusion.awaiting() {
            self.decline_fusion(request);
        }
    }
    #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
    #[cold]
    #[inline(never)]
    fn try_fusion(&mut self, pc: u64) -> bool {
        if !matches!(&self.fusion, crate::fusion::Upgrade::Armed(p) if p.root() == pc)
            || self.code.request() != 0
        {
            return false;
        }
        let Some(proposal) = self.fusion.capture_at(pc) else {
            return false;
        };
        if !self.fusion_authorized(&proposal)
            || !self.code.prepare_upgrade(&proposal, &self.index, &self.memory)
        {
            return false;
        }
        self.cold_pending = false;
        self.fusion = crate::fusion::Upgrade::Awaiting(crate::fusion::Attempt {
            proposal,
            request: self.code.request(),
            units: self.work.units,
        });
        true
    }
    #[cfg(all(target_arch = "wasm32", feature = "fusion-observation"))]
    pub(crate) fn observation_snapshot(&self) -> Option<Vec<u64>> {
        Some(self.observation.as_ref()?.snapshot())
    }
    pub fn released_slot(&mut self) -> Option<u32> {
        self.code.released()
    }
    pub fn entry_version(&self, pc: u64) -> Option<(u64, u64)> {
        self.code.entry(pc)
    }
    pub fn region_work(&self) -> crate::region::Work {
        self.graph.work
    }
    pub fn code_work(&self) -> crate::code::Work {
        self.code.work
    }
    pub fn map_stack(&mut self, base: u64, pages: u32) -> Result<(), Stop> {
        let end = base
            .checked_add(pages as u64 * 4096)
            .ok_or(Stop::Capacity)?;
        let frames = self.memory.new_frame_run(&vec![&[][..]; pages as usize]);
        for (i, f) in frames.into_iter().enumerate() {
            self.memory
                .map(base + i as u64 * 4096, f, READ | WRITE, &mut self.index)
                .map_err(|_| Stop::Capacity)?;
        }
        self.memory.address_range(base, pages as u64 * 4096);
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
