//! The same device grant covers reached instructions and bound code.
//! Every exit records the exact prefix, including a partial first visit.
pub(crate) mod blocks;
pub(crate) mod interp;
pub mod profile;
pub mod rules;
mod template;
mod scalar;
use scalar::{Endpoint, Flow};
pub(crate) mod stream;
mod initial_stack;
pub(crate) mod checked_cut;
pub use crate::solver::CutRefusal;
use initial_stack::InitialStack;
mod handoff;
use handoff::Handoff;
mod api;
mod prepare;
mod processes;
mod programs;
pub(crate) mod replay;
mod run;
use crate::{
    mem::index::{RelImage, SpanHandle, SpanIndex},
    exec::blocks::Code,
    arch::x86::Cpu,
    system::linux::elf::{ElfError, Image},
    exec::profile::HotLoops,
    mem::{Fault, Memory},
    jit::region::{Exit, ExitKind, Graph, NodeId, Operation, Plan, Stamp, Target},
    exec::rules::{DecodeError, RuleStore, Work},
    arch::x86::decode::Instruction,
};
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    Budget,
    Halt,
    /// The guest announced a request to one of its devices.
    Device,
    Syscall,
    Exit(u8),
    Fault(Fault),
    Unsupported,
    CutRefused(CutRefusal),
    TooLong,
    GeneralProtection,
    DivideError,
    /// An unmasked exception: of the vector unit, or else of the x87.
    FloatingPoint(bool),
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
pub use crate::system::linux::files::InputEntry;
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
/// A process translates each start it reaches while this many units are
/// young. Later code has to return before it is worth a region, and the
/// regions then run on without coming back to the dispatcher.
pub(crate) const FOLLOWED: u64 = 1 << 18;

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
    Guest(Box<crate::system::pc::Board>),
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

    pub(crate) fn code(&self) -> Option<&Code> {
        self.cached.as_ref().map(|(code, _)| code.as_ref())
    }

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
    pub(crate) entry_code: Option<Box<crate::jit::entry::Binding>>,
    checked_entry_activated: bool,
    pub cpu: Cpu,
    pub work: Work,
    pub(crate) replays: replay::Replays,
    pub(crate) load_work: crate::system::linux::elf::LoadWork,
    // Park whole address windows. Switching moves only handles, even on a hit.
    window: Box<Window>,
    recent: Vec<Box<Window>>,
    stream: Option<(u64, u64)>,
    recur: Box<stream::recur::Recur>,
    pub(crate) hot: HotLoops,
    terminal: Option<Stop>,
    code: Box<Code>,
    handoff_lap: Option<Handoff>,
    compile_entries: bool,
    // A host compiles the regions this owner asks for. A synchronous
    // program declines them, so its proved loops stay in the entry code.
    serviced: bool,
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
    catalog: crate::cache::Owner,
    entry: u64,
    phdr: u64,
    phnum: u16,
    pub(crate) repeat_flags: Option<(u64, u64)>,
    /// Its last unit as a young process. See `FOLLOWED`.
    followed: u64,
    pub(crate) process: crate::system::linux::syscalls::LinuxProcessState,
    processes: processes::Processes,
    pub(crate) environment: Environment,
    pub(crate) call_pending: bool,
    pub(crate) call_sequence: u64,
    #[cfg(feature = "acknowledged-output")]
    pub(crate) acknowledged: Option<acknowledged::Output>,
}

// Optional checkpointing is compiled out of the standard synchronous artifact.
#[cfg(feature = "acknowledged-output")]
pub(crate) mod acknowledged;

#[cfg(not(feature = "acknowledged-output"))]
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
        use crate::mem::{EXECUTE, READ, WRITE};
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
        let fault = Fault { address: 0x2000, access: crate::mem::READ, present: false };
        // The funded case and the edge of the accounting representation.
        // This is settlement only: it does not bind or execute a callback.
        for (grant, retired) in [(1, 0), (7, 6), (7, 7), (u32::MAX, u32::MAX)] {
            let mut engine = Engine::new(0x1000, 4096);
            let mut left = grant;
            let reported = crate::exec::blocks::Executed {
                paid: retired, retired, assisted: 0, last_pc: 0x1000, fault: Some(Stop::Fault(fault)),
                stack_transfer: false, outside_direct: false, detour: false, missing: false,
                closing_handoff: None, review: None,
            };
            assert_eq!(engine.account_compiled(&reported, &mut left, false), Err(Stop::Fault(fault)));
            assert_eq!(left, grant - retired);
            assert_eq!(engine.work.units, u64::from(retired) + 1);
            assert_eq!(engine.work.retired, u64::from(retired));
            assert_eq!(engine.work.compiled_retired, u64::from(retired));
            assert_eq!(engine.work.compiled_entries, u64::from(retired != 0));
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

        engine.environment = crate::exec::Environment::Delegated;
        assert!(!engine.checked_cut_mode());
        engine.environment = crate::exec::Environment::Local;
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
#[path = "../../test/unit/exec/windows.rs"]
mod window_tests;
