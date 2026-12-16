//! Bounded Linux thread services and their checked request owner.
//! Service state publishes only with the one authenticated core reply.
//! No host syscall is made by the modeled owner.
use crate::compiler::elf::USER_END;

pub const ARCH_PRCTL: i32 = 158;
pub const ARCH_SET_FS: i32 = 0x1002;
pub const SET_TID_ADDRESS: i32 = 218;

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
use super::{Execution,ExecutionError,Scope,Stop,Ticket,Work,memory::Memory,
    x86::{Cut,FrontierCut,FrontierGrantError,State,WordBindError,XmmBank,bind_word_with_xmm,grant_frontier_with_owner}};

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
pub enum SyscallStop { Budget, Awaiting, Offer(Offer) }

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct SyscallCut {
    pub used:u64,
    pub retired:u64,
    pub work:Work,
    pub stop:SyscallStop,
}

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct SyscallAck {
    pub used:u64,
    pub retired:u64,
    pub reply:i64,
    pub thread:ThreadState,
    pub work:Work,
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum SyscallError {
    WrongOwner, WrongRip{expected:u64,actual:u64}, WrongEffect,
    OutsideFlags, OutsideReturnAddress{rip:u64}, Ticket,
    Unsupported(Outside), Execution(ExecutionError),
}

struct Pending {
    core:Execution,
    offer:Offer,
    next_rip:u64,
}

/// The live memory, architectural state, and Linux thread move to one
/// owner. No mutable CPU/memory borrow escapes while its request is pending.
pub struct UserTask<'a> {
    memory:Memory<'a>,
    state:State,
    xmm:XmmBank,
    thread:Thread,
    pending:Option<Pending>,
}

impl<'a> UserTask<'a> {
    pub fn from_live(memory:Memory<'a>,state:State,tid:Tid)->Self {
        Self{memory,state,xmm:XmmBank::Unavailable,thread:Thread::new(tid),pending:None}
    }

    pub fn state(&self)->&State {&self.state}
    pub fn thread_state(&self)->ThreadState {self.thread.state()}
    pub fn memory(&self)->&Memory<'a> {&self.memory}

    pub fn xmm(&self)->&XmmBank {&self.xmm}

    /// Attach the caller's declared vector resource once, never during
    /// an outstanding request and never by advertising a CPU feature.
    pub fn attach_xmm(&mut self,bank:XmmBank)->bool {
        if self.pending.is_some() || !matches!(self.xmm,XmmBank::Unavailable)
            || matches!(bank,XmmBank::Unavailable) {return false;}
        self.xmm=bank;
        true
    }

    pub fn grant_words(
        &mut self,checked:&crate::verifieder::word_cut::Checked<'a>,fund:u64,
    )->Result<Cut,WordBindError> {
        if self.pending.is_some() {return Err(WordBindError::RequestPending);}
        let mut run=bind_word_with_xmm(checked,&self.memory,&self.state,self.xmm.clone())?;
        let cut=run.grant(fund);
        self.state=cut.state.clone();
        self.xmm=run.xmm().clone();
        Ok(cut)
    }

    pub fn grant_frontier(&mut self,checked:&Checked<'_>,fund:u64)->Result<FrontierCut,FrontierGrantError> {
        if self.pending.is_some() {return Err(FrontierGrantError::RequestRequiresOwner);}
        grant_frontier_with_owner(checked,&mut self.memory,&mut self.state,fund,&self.xmm,Some(self.thread.state().fs_base))
    }

    pub fn live_mut(&mut self)->Option<(&mut Memory<'a>,&mut State)> {
        self.pending.is_none().then_some((&mut self.memory,&mut self.state))
    }

    /// Fuel first. Capture one authenticated core request and withhold
    /// the complete architectural publication on the wait boundary.
    pub fn grant_syscall(&mut self,checked:&Checked<'_>,fund:u64)->Result<SyscallCut,SyscallError> {
        let (image,effect,plan)=checked.parts();
        if !self.memory.belongs_to(image) {return Err(SyscallError::WrongOwner);}
        if self.state.rip!=effect.pc {
            return Err(SyscallError::WrongRip{expected:effect.pc,actual:self.state.rip});
        }
        if effect.system!=Some(SystemEffect::SystemCall64) {return Err(SyscallError::WrongEffect);}
        let empty=|stop|SyscallCut{used:0,retired:0,work:Work::default(),stop};
        if self.pending.is_some() {return Ok(empty(SyscallStop::Awaiting));}
        if fund==0 {return Ok(empty(SyscallStop::Budget));}
        if effect.next_rip>=USER_END {return Err(SyscallError::OutsideReturnAddress{rip:effect.next_rip});}
        // This user ABI profile omits debug, virtual-8086, alignment
        // traps and privilege transitions. The supported preserved flags
        // are the ordinary arithmetic flags plus IF and DF.
        const USER_FLAGS:u64=0xed7;
        if self.state.rflags&!USER_FLAGS!=0 || self.state.rflags&2==0 {
            return Err(SyscallError::OutsideFlags);
        }
        let mut input=[0;REQUEST_WORDS];
        input[..WORDS].copy_from_slice(&self.state.gpr);
        input[SAVED_FLAGS]=self.state.rflags;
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
        self.pending=Some(Pending{core,next_rip:effect.next_rip,offer:offer.clone()});
        work+=request.work;
        Ok(SyscallCut{used:request.used,retired:request.retired,work,stop:SyscallStop::Offer(offer)})
    }

    /// Resolve only a supported service belonging to this frozen offer.
    /// Wrong/replayed or unresolved offers do not publish any update.
    pub fn ack_syscall(&mut self,offer:&Offer)->Result<SyscallAck,SyscallError> {
        let pending=self.pending.as_mut().ok_or(SyscallError::Ticket)?;
        if offer!=&pending.offer {return Err(SyscallError::Ticket);}
        let captured=&pending.offer;
        let call=Call::from_registers(captured.number_word,captured.arguments[0],captured.arguments[1])
            .map_err(SyscallError::Unsupported)?;
        let prepared=self.thread.prepare(call);
        let reply=prepared.value();
        if !pending.core.reply(&captured.ticket,reply as u64) {return Err(SyscallError::Ticket);}
        let done=pending.core.grant(0);
        debug_assert_eq!((done.stop,done.total_used,done.total_retired),(Stop::Exit,1,1));
        // After validation both publications are infallible, and no
        // external observer can see either half inside this owner method.
        let thread=prepared.acknowledge().state;
        self.state.gpr.copy_from_slice(&done.words[..WORDS]);
        self.state.rip=pending.next_rip;
        self.state.rflags=done.words[SAVED_FLAGS];
        self.pending=None;
        Ok(SyscallAck{used:0,retired:1,reply,thread,work:done.work})
    }
}
