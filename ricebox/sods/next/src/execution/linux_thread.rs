//! Bounded Linux user services and their checked request owner.
//! Service state publishes only with the one authenticated core reply.
//! No host syscall is made by the modeled owner.
use crate::compiler::elf::USER_END;
use std::collections::HashSet;

pub const ARCH_PRCTL: i32 = 158;
pub const ARCH_SET_FS: i32 = 0x1002;
pub const SET_TID_ADDRESS: i32 = 218;
const WRITE:i32=1;
const EXIT:i32=60;
const EXIT_GROUP:i32=231;

mod current;
pub use current::{OutsideCurrent,Preparation,PreparedWords,PreparedEffect,PreparedReadWindow};
use current::Current;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    SetFsBase { base: u64 },
    SetTidAddress { address: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outside {
    Syscall(i32),
    ArchOperation(i32),
}

impl Call {
    /// The x86-64 Linux syscall number and the C `int` arch_prctl operation
    /// use the low 32 bits. Addresses remain full words.
    pub fn from_registers(rax: u64, rdi: u64, rsi: u64) -> Result<Self, Outside> {
        match rax as i32 {
            ARCH_PRCTL => match rdi as i32 {
                ARCH_SET_FS => Ok(Self::SetFsBase { base: rsi }),
                other => Err(Outside::ArchOperation(other)),
            },
            SET_TID_ADDRESS => Ok(Self::SetTidAddress { address: rdi }),
            other => Err(Outside::Syscall(other)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tid(u32);

impl Tid {
    pub fn new(value: u32) -> Option<Self> {
        (value != 0 && value <= i32::MAX as u32).then_some(Self(value))
    }

    pub fn get(self) -> u32 { self.0 }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThreadState {
    pub fs_base: u64,
    pub clear_child_tid: u64,
}

/// The containing process gives each service instance its own virtual identity.
#[derive(Debug)]
pub struct Thread {
    tid: Tid,
    state: ThreadState,
}

impl Thread {
    pub fn new(tid: Tid) -> Self {
        Self { tid, state: ThreadState::default() }
    }

    pub fn state(&self) -> ThreadState { self.state }

    /// Preparing is side-effect free. The borrow ties the tentative update
    /// to this owner and forbids parallel tentative updates on the same one.
    pub fn prepare(&mut self, call: Call) -> Prepared<'_> {
        let mut next = self.state;
        let reply = match call {
            Call::SetFsBase { base } if base < USER_END => {
                next.fs_base = base;
                0
            }
            Call::SetFsBase { .. } => -1, // EPERM in the declared LA48 user window
            Call::SetTidAddress { address } => {
                // Registration does not read, write or validate this pointer.
                // The later clear/wake on thread exit is a separate service.
                next.clear_child_tid = address;
                i64::from(self.tid.get())
            }
        };
        Prepared { owner: self, call, next, reply }
    }
}

/// A tentative result for exactly one owner. Dropping it does nothing.
#[must_use = "unacknowledged operations do not change the owner"]
pub struct Prepared<'owner> {
    owner: &'owner mut Thread,
    call: Call,
    next: ThreadState,
    reply: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Acknowledged {
    pub call: Call,
    pub value: i64,
    pub state: ThreadState,
}

impl Prepared<'_> {
    pub fn value(&self) -> i64 { self.reply }

    /// This consumes the unique tentative effect. It has no second execution
    /// ticket, scheduler, memory transfer, or callback.
    pub fn acknowledge(self) -> Acknowledged {
        self.owner.state = self.next;
        Acknowledged { call: self.call, value: self.reply, state: self.next }
    }
}

use crate::{
    compiler::x86::{SystemEffect,WORDS,syscall::{REQUEST_WORDS,SAVED_FLAGS,SERVICE}},
    model::Cursor,
    verifieder::frontier::Checked,
};
use super::{Execution,ExecutionError,Scope,Stop,Ticket,Work,initial_stack::Request,
    memory::{Fault,MapError,Memory},
    x86::{Cut,FrontierCut,FrontierGrantError,State,WordBindError,XmmBank,bind_word_with_flags,grant_frontier_with_owner}};

/// Signed Linux x86-64 syscall number and exact captured argument words.
/// The sole authentication is the existing Execution request ticket.
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Offer {
    number_word:u64,
    arguments:[u64;6],
    ticket:Ticket,
}

impl Offer {
    pub fn number(&self)->i32 {self.number_word as i32}
    pub fn arguments(&self)->[u64;6] {self.arguments}
}

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum TaskStop {
    Budget, Awaiting, Offer(Offer), Exited { status:u8 },
    /// The owner denied the funded access without retiring the effect.
    Memory { rip:u64, fault:Fault },
    Outside { rip:u64, reason:OutsideCurrent },
}

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct ReadWork {
    pub windows:u128,
    pub attempts:u128,
    pub bytes:u128,
}

/// Paid logical schedule observations and actual owner/index activity.
/// Byte copies (if any) still appear in `reads`; they do not count every
/// predicate proved by an index summary.
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct ReadSeriesWork {
    pub logical_attempts:u128,
    pub owner_reads:u128,
    pub index_queries:u128,
    pub indexed_words:u128,
}

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct WriteSeriesWork {
    pub checked_spans:u128,
    pub backing_pages:u128,
    pub published_chunks:u128,
    pub published_bytes:u128,
}

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct TaskCut {
    pub used:u64,
    pub retired:u64,
    pub work:Work,
    pub reads:ReadWork,
    pub series:ReadSeriesWork,
    pub writes:WriteSeriesWork,
    pub preparation:Preparation,
    pub stop:TaskStop,
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Stream { Stdout, Stderr }

/// A write returns owned bytes, never a live guest view or a host descriptor.
/// A process exit has no return value or subsequent user-mode PC.
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Completion {
    Returned(i64),
    Output { stream:Stream, bytes:Vec<u8> },
    Exit { status:u8 },
}

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct SyscallAck {
    pub used:u64,
    pub retired:u64,
    pub completion:Completion,
    pub thread:ThreadState,
    pub work:Work,
}

impl SyscallAck {
    pub fn reply(&self)->Option<i64> {
        match &self.completion {
            Completion::Returned(value)=>Some(*value),
            Completion::Output{bytes,..}=>Some(bytes.len() as i64),
            Completion::Exit{..}=>None,
        }
    }
}

pub use super::x86::FlagFacts;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct TaskState {
    pub rip:u64,
    pub gpr:[u64;WORDS],
    pub rflags:FlagFacts,
}

impl TaskState {
    pub fn exact(&self)->Option<State> {
        Some(State{rip:self.rip,gpr:self.gpr,rflags:self.rflags.read(u64::MAX)?})
    }
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum SyscallError {
    WrongOwner, WrongRip{expected:u64,actual:u64}, WrongEffect,
    OutsideFlags, UnknownFlags{missing:u64}, OutsideReturnAddress{rip:u64}, Ticket,
    Unsupported(Outside), Execution(ExecutionError),
    NoProcess, OutputDescriptor { fd:i32 }, ZeroWrite,
    OutputLimit { count:u64, remaining:usize }, OutputCapacity,
    OutputRead(Fault), ExitRequiresClearTid { address:u64 }, Exited { status:u8 },
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum StartError {
    Memory(MapError),
}

struct Pending {
    core:Execution,
    offer:Offer,
    next_rip:u64,
}

enum Life {
    Running,
    Waiting(Pending),
    Exited(u8),
}

enum Resolution<'a> {
    Thread(Prepared<'a>),
    Output(Stream,Vec<u8>),
    Exit(u8),
}

impl Resolution<'_> {
    fn reply(&self)->Option<u64> {
        match self {
            Self::Thread(r)=>Some(r.value() as u64),
            Self::Output(_,bytes)=>Some(bytes.len() as u64),
            Self::Exit(_)=>None,
        }
    }
}

/// The live memory, architectural state, and Linux thread move to one
/// owner. No mutable CPU/memory borrow escapes while waiting or after exit.
pub struct UserTask<'a> {
    memory:Memory<'a>,
    state:State,
    undefined_flags:u64,
    xmm:XmmBank,
    thread:Thread,
    life:Life,
    current:Current<'a>,
    // One entry per retired internal control edge in the current observation epoch.
    // Budget splits preserve it; only successful external completion clears it.
    control_pcs:HashSet<u64>,
    // None describes a live thread witness, not a launched single process.
    output_left:Option<usize>,
}

impl<'a> UserTask<'a> {
    /// Start at the ELF-owned entry and stack, with only captured stdout
    /// and stderr. A verified static PIE starts with original PT_LOAD bytes
    /// and zero fill, without applying any relative relocation.
    pub fn prepare(
        image:&'a crate::compiler::elf::Image, input:Request<'_>, tid:Tid,
        dirty_limit:usize, output_limit:usize,
    )->Result<Self,StartError> {
        let memory=Memory::prepare(image,input,dirty_limit).map_err(StartError::Memory)?;
        let entry=memory.initial_state();
        let mut task=Self::from_live(memory,entry,tid);
        task.output_left=Some(output_limit);
        task.current=Current::Empty;
        Ok(task)
    }

    pub fn from_live(memory:Memory<'a>,state:State,tid:Tid)->Self {
        Self{memory,state,undefined_flags:0,xmm:XmmBank::Unavailable,thread:Thread::new(tid),
            life:Life::Running,current:Current::Unavailable,control_pcs:HashSet::new(),output_left:None}
    }

    fn flag_facts(&self)->FlagFacts {
        FlagFacts::from_raw(self.state.rflags,self.undefined_flags)
    }

    pub fn state(&self)->TaskState {
        TaskState{rip:self.state.rip,gpr:self.state.gpr,rflags:self.flag_facts()}
    }
    pub fn thread_state(&self)->ThreadState {self.thread.state()}
    pub fn memory(&self)->&Memory<'a> {&self.memory}

    pub fn xmm(&self)->&XmmBank {&self.xmm}

    /// Attach the caller's declared vector resource once, never during
    /// an outstanding request and never by advertising a CPU feature.
    pub fn attach_xmm(&mut self,bank:XmmBank)->bool {
        if !matches!(self.life,Life::Running) || !matches!(self.xmm,XmmBank::Unavailable)
            || matches!(bank,XmmBank::Unavailable) {return false;}
        self.xmm=bank;
        true
    }

    // Public state publication outside the currently held transaction
    // cannot prove its private continuation. Unavailable provenance is
    // never upgraded. During grant_current, the active cover is detached.
    fn leave_current(&mut self) {
        if !matches!(self.current,Current::Unavailable) {self.current=Current::Empty;}
    }

    pub fn grant_words(
        &mut self,checked:&crate::verifieder::word_cut::Checked<'a>,fund:u64,
    )->Result<Cut<TaskState>,WordBindError> {
        match self.life {
            Life::Waiting(_)=>return Err(WordBindError::RequestPending),
            Life::Exited(status)=>return Err(WordBindError::TaskExited{status}),
            Life::Running=>{},
        }
        let mut run=bind_word_with_flags(checked,&self.memory,&self.state,self.xmm.clone(),self.undefined_flags)?;
        let cut=run.grant(fund);
        self.state=cut.state.clone();
        self.undefined_flags=cut.undefined_rflags;
        self.xmm=run.xmm().clone();
        if cut.retired!=0 {self.leave_current();}
        Ok(cut.project(self.state()))
    }

    pub fn grant_frontier(&mut self,checked:&Checked<'_>,fund:u64)->Result<FrontierCut,FrontierGrantError> {
        match self.life {
            Life::Waiting(_)=>return Err(FrontierGrantError::RequestRequiresOwner),
            Life::Exited(status)=>return Err(FrontierGrantError::TaskExited{status}),
            Life::Running=>{},
        }
        let cut=grant_frontier_with_owner(checked,&mut self.memory,&mut self.state,fund,
            &self.xmm,Some(self.thread.state().fs_base),self.undefined_flags)?;
        if cut.retired!=0 {
            self.undefined_flags=cut.undefined_rflags;
            self.leave_current();
        }
        Ok(cut)
    }

    pub fn live_mut(&mut self)->Option<(&mut Memory<'a>,&mut State)> {
        if !matches!(self.life,Life::Running) || self.undefined_flags!=0 {return None;}
        self.current=Current::Unavailable;
        Some((&mut self.memory,&mut self.state))
    }

    fn saved_flags(&self)->Result<u64,SyscallError> {
        self.flag_facts().read(u64::MAX)
            .ok_or(SyscallError::UnknownFlags{missing:self.undefined_flags})
    }

    /// Fuel first. Capture one authenticated core request and withhold
    /// the complete architectural publication on the wait boundary.
    pub fn grant_syscall(&mut self,checked:&Checked<'_>,fund:u64)->Result<TaskCut,SyscallError> {
        let empty=|stop|TaskCut{used:0,retired:0,work:Work::default(),reads:ReadWork::default(),series:ReadSeriesWork::default(),writes:WriteSeriesWork::default(),preparation:Preparation::default(),stop};
        if let Life::Exited(status)=self.life {return Ok(empty(TaskStop::Exited{status}));}
        let (image,effect,plan)=checked.parts();
        if !self.memory.belongs_to(image) {return Err(SyscallError::WrongOwner);}
        if self.state.rip!=effect.pc {
            return Err(SyscallError::WrongRip{expected:effect.pc,actual:self.state.rip});
        }
        if effect.system!=Some(SystemEffect::SystemCall64) {return Err(SyscallError::WrongEffect);}
        if matches!(self.life,Life::Waiting(_)) {return Ok(empty(TaskStop::Awaiting));}
        if fund==0 {return Ok(empty(TaskStop::Budget));}
        if effect.next_rip>=USER_END {return Err(SyscallError::OutsideReturnAddress{rip:effect.next_rip});}
        // This user ABI profile omits debug, virtual-8086, alignment
        // traps and privilege transitions. The supported preserved flags
        // are the ordinary arithmetic flags plus IF and DF.
        const USER_FLAGS:u64=0xed7;
        let saved_flags=self.saved_flags()?;
        if saved_flags&!USER_FLAGS!=0 || saved_flags&2==0 {
            return Err(SyscallError::OutsideFlags);
        }
        let mut input=[0;REQUEST_WORDS];
        input[..WORDS].copy_from_slice(&self.state.gpr);
        input[SAVED_FLAGS]=saved_flags;
        let mut work=Work::default();
        let scope=Scope{plan};
        let save=&scope.plan.inspect().trees[0].nodes[1];
        let entry=scope.apply(save,&input,&mut work);
        let mut core=Execution::new(scope.plan,&entry,Cursor{phase:1,at:0}).map_err(SyscallError::Execution)?;
        let request=core.grant(fund);
        let Stop::Request{service,argument,ticket}=request.stop else {
            unreachable!("checked unconditional request");
        };
        debug_assert_eq!((&*service,request.used,request.retired),(SERVICE,1,0));
        let [rdi,rsi,rdx,r10,r8,r9]=[7,6,2,10,8,9].map(|index|request.words[index]);
        let offer=Offer{number_word:argument,arguments:[rdi,rsi,rdx,r10,r8,r9],ticket};
        self.leave_current();
        self.life=Life::Waiting(Pending{core,next_rip:effect.next_rip,offer:offer.clone()});
        work+=request.work;
        Ok(TaskCut{used:request.used,retired:request.retired,work,reads:ReadWork::default(),series:ReadSeriesWork::default(),
            writes:WriteSeriesWork::default(),
            preparation:Preparation::default(),stop:TaskStop::Offer(offer)})
    }

    /// Plan using the frozen owner and its authenticated arguments.
    /// Failed preparation does not consume the offer, fuel or a single byte.
    pub fn ack_syscall(&mut self,offer:&Offer)->Result<SyscallAck,SyscallError> {
        let pending=match &mut self.life {
            Life::Waiting(pending)=>pending,
            Life::Running=>return Err(SyscallError::Ticket),
            Life::Exited(status)=>return Err(SyscallError::Exited{status:*status}),
        };
        if offer!=&pending.offer {return Err(SyscallError::Ticket);}
        let captured=&pending.offer;
        let [a,b,c,..]=captured.arguments;
        let resolution=match captured.number() {
            WRITE=>{
                let remaining=self.output_left.ok_or(SyscallError::NoProcess)?;
                let stream=match a as i32 {
                    1=>Stream::Stdout,
                    2=>Stream::Stderr,
                    fd=>return Err(SyscallError::OutputDescriptor{fd}),
                };
                if c==0 {return Err(SyscallError::ZeroWrite);}
                let length=usize::try_from(c).ok().filter(|&n|n<=remaining)
                    .ok_or(SyscallError::OutputLimit{count:c,remaining})?;
                let mut bytes=Vec::new();
                bytes.try_reserve_exact(length).map_err(|_|SyscallError::OutputCapacity)?;
                bytes.resize(length,0);
                self.memory.read_into(b,&mut bytes).map_err(SyscallError::OutputRead)?;
                Resolution::Output(stream,bytes)
            }
            EXIT|EXIT_GROUP=>{
                let _=self.output_left.ok_or(SyscallError::NoProcess)?;
                let address=self.thread.state().clear_child_tid;
                if address!=0 {return Err(SyscallError::ExitRequiresClearTid{address});}
                Resolution::Exit(a as u8)
            }
            _=>{
                let call=Call::from_registers(captured.number_word,a,b)
                    .map_err(SyscallError::Unsupported)?;
                Resolution::Thread(self.thread.prepare(call))
            }
        };

        let reply=resolution.reply();
        if !pending.core.complete_request(&captured.ticket,reply) {return Err(SyscallError::Ticket);}
        let done=pending.core.grant(0);
        debug_assert_eq!((done.stop,done.total_used,done.total_retired),(Stop::Exit,1,1));
        // Everything fallible precedes this publication. A nonreturning
        // completion never commits the projected RCX/R11/RIP or a fake RAX.
        if reply.is_some() {
            self.state.gpr.copy_from_slice(&done.words[..WORDS]);
            self.state.rip=pending.next_rip;
            self.state.rflags=done.words[SAVED_FLAGS];
        }
        let (life,completion,thread)=match resolution {
            Resolution::Thread(prepared)=>{
                let ack=prepared.acknowledge();
                (Life::Running,Completion::Returned(ack.value),ack.state)
            }
            Resolution::Output(stream,bytes)=>{
                *self.output_left.as_mut().expect("prepared output limit")-=bytes.len();
                (Life::Running,Completion::Output{stream,bytes},self.thread.state())
            }
            Resolution::Exit(status)=>{
                (Life::Exited(status),Completion::Exit{status},self.thread.state())
            }
        };
        // Successful external completion starts a new epoch without
        // retaining the allocation size of the previous chain.
        if self.control_pcs.capacity()!=0 {
            self.control_pcs=HashSet::with_hasher(self.control_pcs.hasher().clone());
        }
        self.life=life;
        Ok(SyscallAck{used:0,retired:1,completion,thread,work:done.work})
    }
}
