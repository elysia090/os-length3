//! Building an engine and the calls its host makes between grants: loading,
//! mapping memory, external calls, binding prepared code and statistics.
use super::*;
use crate::exec::programs::Programs;
use crate::system::linux::random::Random;

impl Engine {
    pub fn mapped(entry: u64, stack: u64, memory: Box<dyn crate::mem::ExternalMemory>) -> Self {
        let mut engine = Self::with_memory(entry & !0xffff_ffff, u32::MAX, Memory::external(memory));
        engine.cpu.pc = entry;
        engine.cpu.registers[4] = stack;
        engine.environment = crate::exec::Environment::Delegated;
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
        e.processes.programs = Programs::first(image);
        e.memory.loaded(e.processes.programs.kept());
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
            checked_entry_activated: false,
            cpu: Cpu::default(),
            work: Work::default(),
            replays: Default::default(),
            load_work: crate::system::linux::elf::LoadWork::default(),
            window: Window::new(base, length),
            recent: Vec::new(),
            stream: None,
            recur: Default::default(),
            hot: HotLoops::new(base, length),
            terminal: None,
            code: Box::new(Code::new(base, length)),
            handoff_lap: None,
            compile_entries: false,
            serviced: false,
            shared_fallthrough: false,
            entry_proof: EntryProofState::Off,
            linked: None,
            cold_pending: false,
            static_process: false,
            cold_entry: None,
            resident_once: None,
            learning_rejected: 0,
            catalog: crate::cache::Owner::new(length),
            entry: base,
            phdr: 0,
            phnum: 0,
            repeat_flags: None,
            process: crate::system::linux::syscalls::LinuxProcessState::new(base + length as u64),
            processes: Default::default(),
            followed: FOLLOWED,
            environment: Environment::Local,
            call_pending: false,
            call_sequence: 0,
            #[cfg(feature = "acknowledged-output")]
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
        self.seed(random);
        self.start_slices(argv.len(), &args, random)
    }

    /// The host's bytes are the first image's `AT_RANDOM`, as the launch
    /// promises, and the key of all that `getrandom` returns.
    pub(crate) fn seed(&mut self, entropy: [u8; 16]) { self.processes.random = Random::new(entropy); }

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
        if matches!(self.handoff_lap, Some(Handoff::Completed { .. })) {
            self.handoff_lap = None;
        }
        self.terminal = None;
        self.call_pending = false;
        Ok(())
    }
    #[cold]
    #[inline(never)]
    pub(super) fn write_observed_stack(&mut self, stack: &InitialStack<'_>) -> Result<(), Stop> {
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
        self.process.namespace(entries)?;
        self.add_programs()
    }
    pub fn grant(&mut self, path: &[u8], mode: u32, bytes: Vec<u8>) -> Result<(), i64> {
        self.process.grant(path, mode, bytes)
    }
    pub fn new_frame(&mut self, bytes: &[u8]) -> crate::mem::FrameHandle {
        self.memory.new_frame(bytes)
    }
    pub fn map(
        &mut self,
        address: u64,
        frame: crate::mem::FrameHandle,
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
    pub fn invalidation_work(&self) -> crate::mem::index::InvalidationWork {
        self.index.work()
    }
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
    /// Is this process still in the part that mostly runs once?
    pub(super) fn follows(&self) -> bool { self.work.units < self.followed }
    pub(super) fn after_scalar_linked(&mut self, op: Instruction, next: u64) {
        let target = self.cpu.pc;
        if !self.follows() {
            if let Some(h) = self.linked.as_mut() { h.at = None; }
            return;
        }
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
    pub(crate) fn compile_program_entries(&mut self) -> bool {
        if !self.compile_entries() {
            return false;
        }
        self.shared_fallthrough = self.catalog.is_enabled();
        self.serviced = false;
        true
    }
    pub fn compile_entries(&mut self) -> bool {
        if self.work.units != 0 || self.call_pending {
            return false;
        }
        self.compile_entries = true;
        self.serviced = true;
        true
    }
    pub(crate) fn static_process(&mut self) {
        self.static_process = true;
    }
    /// Allow closed loops in the direct launch profile.
    pub(crate) fn enable_direct_loops(&mut self, resident_entries: bool) {
        self.code.enable_direct_loops(resident_entries);
    }
}
