//! Map x86 state to and from the single checked cut execution.
use std::sync::Arc;

use crate::{
    compiler::x86::{ADD_FLAG, AF, Arithmetic, FRONTIER_ADDRESS, FRONTIER_READ, FRONTIER_VALUE, Image, LOGICAL_FLAG,
        Width, WORDS, WORDS_WITH_FLAGS, WORDS_WITH_FRONTIER, arithmetic_flags, frontier_words, logical_flags},
    model::Cursor,
    verifieder::{frontier::Checked as Frontier, x86::VerifiedImage},
};

use super::{Execution, ExecutionError, Stop, Work, memory::{Fault,Memory,WriteError}};

/// Architectural order: RAX, RCX, RDX, RBX, RSP, RBP, RSI, RDI, then R8..R15.
/// A comparison updates only the six arithmetic flags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub rip: u64,
    pub gpr: [u64; WORDS],
    pub rflags: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindError {
    OutsideEntries { rip: u64 },
    OutsideDebugProfile { rip: u64 },
    CheckedExecution(ExecutionError),
}

/// ScopeEnd is an observation, not HLT, a process exit or an x86 exception.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boundary {
    Budget,
    ScopeEnd,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cut {
    pub state: State,
    pub used: u64,
    pub retired: u64,
    pub total_used: u128,
    pub total_retired: u128,
    pub boundary: Boundary,
    pub work: Work,
    pub undefined_rflags: u64,
}

pub struct Run {
    image: Arc<Image>,
    core: Execution,
    entry_flags: u64,
    entry_cell:usize,
}

pub fn bind(image: &VerifiedImage, state: &State) -> Result<Run, BindError> {
    const TF_OR_RF: u64 = (1<<8) | (1<<16);
    if state.rflags & TF_OR_RF != 0 {
        return Err(BindError::OutsideDebugProfile {rip:state.rip});
    }
    let cursor = image.image().entry(state.rip).ok_or(BindError::OutsideEntries { rip: state.rip })?;
    let (image, plan) = image.execution_parts();
    let mut words = [0; WORDS_WITH_FLAGS];
    words[..WORDS].copy_from_slice(&state.gpr);
    let input = &words[..image.source().words];
    let core = Execution::new(plan, input, cursor).map_err(BindError::CheckedExecution)?;
    Ok(Run { image, core, entry_flags: state.rflags,entry_cell:cursor.at })
}

impl Run {
    /// Project the last snapshot once per report. Never re-read the guest
    /// operand registers, re-decode bytes, or dispatch a guest instruction.
    pub fn grant(&mut self, fund: u64) -> Cut {
        let c = self.core.grant(fund);
        let boundary = match c.stop {
            Stop::Budget => Boundary::Budget,
            Stop::Exit => Boundary::ScopeEnd,
            _ => unreachable!("only a closed affine phase was authorized"),
        };
        let rip = self.image.rip(c.pc).expect("checked scope position");
        let gpr = c.words[..WORDS].try_into().expect("source has exactly sixteen GPRs");
        let gpr=self.image.project_gprs(self.entry_cell,c.pc.at,gpr);
        let (rflags,undefined_rflags)=project_flags(self.entry_flags,&c.words[WORDS..]);
        Cut {
            state: State { rip, gpr, rflags },
            used: c.used,
            retired: c.retired,
            total_used: c.total_used,
            total_retired: c.total_retired,
            boundary,
            work: c.work,
            undefined_rflags,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontierGrantError {
    WrongCodeOwner,
    WrongRip { expected:u64, actual:u64 },
    OutsideDebugOrAlignmentProfile,
    OutsideControlTarget { rip:u64 },
    OutsideDataAddressProfile { address:u64 },
    Capacity,
    CheckedExecution(ExecutionError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontierStop {
    Budget,
    Continue,
    /// Exact owner-local protection receipt; no guest exception vector is
    /// inferred from it by this profile.
    Memory(Fault),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrontierCut {
    pub used:u64,
    pub retired:u64,
    pub stop:FrontierStop,
    pub work:Work,
    pub read_bytes:u8,
    pub written_bytes:u8,
    pub undefined_rflags:u64,
}

/// Expose at most the first authorized observable effect. The same kernel
/// used for quiet ranges computes the tentative state and memory operands
/// from one prestate. Only the memory authority and publication stay here.
/// No destination instruction is fetched, decoded, or executed by this call.
pub fn grant_frontier(
    checked:&Frontier, memory:&mut Memory<'_>, state:&mut State, fund:u64,
)->Result<FrontierCut,FrontierGrantError> {
    let (image,effect,plan)=checked.parts();
    if !memory.belongs_to(image) {return Err(FrontierGrantError::WrongCodeOwner);}
    if effect.pc!=state.rip {
        return Err(FrontierGrantError::WrongRip{expected:effect.pc,actual:state.rip});
    }
    if fund==0 {
        return Ok(FrontierCut{used:0,retired:0,stop:FrontierStop::Budget,work:Work::default(),read_bytes:0,written_bytes:0,undefined_rflags:0});
    }
    const TF_RF_AC:u64=(1<<8)|(1<<16)|(1<<18);
    if state.rflags&TF_RF_AC!=0 {
        return Err(FrontierGrantError::OutsideDebugOrAlignmentProfile);
    }
    let fixed_next=effect.successor(state.rflags);
    if let Some(rip)=fixed_next && rip>=1<<47 {
        return Err(FrontierGrantError::OutsideControlTarget{rip});
    }
    let mut input=[0;WORDS_WITH_FRONTIER+3];
    let input=&mut input[..frontier_words(effect)];
    input[..WORDS].copy_from_slice(&state.gpr);
    let apply=|phase,words:&[u64]|->Result<super::Cut,FrontierGrantError>{
        let out=Execution::new(plan.clone(),words,Cursor{phase,at:0})
            .map_err(FrontierGrantError::CheckedExecution)?.grant(1);
        debug_assert_eq!((&out.stop,out.used,out.retired),(&Stop::Exit,1,1));
        Ok(out)
    };
    let mut work=Work::default();
    let mut read_bytes=0;
    let mut written_bytes=0;
    let mut out=FrontierCut{used:1,retired:0,stop:FrontierStop::Continue,work,read_bytes,written_bytes,undefined_rflags:0};
    if let Some(load)=effect.load {
        let address=apply(0,input)?;
        work+=address.work;
        let address=address.words[FRONTIER_ADDRESS];
        let size=checked_bytes(address,load.width)?;
        let mut bytes=[0;8];
        if let Err(fault)=memory.read_into(address,&mut bytes[..size]) {
            out.stop=FrontierStop::Memory(fault);
            out.work=work;
            return Ok(out);
        }
        read_bytes=size as u8;
        input[FRONTIER_READ]=u64::from_le_bytes(bytes);
    }
    let tentative=apply(usize::from(effect.load.is_some()),input)?;
    work+=tentative.work;
    let next_rip=fixed_next.unwrap_or(tentative.words[FRONTIER_VALUE]);
    if next_rip>=1<<47 {return Err(FrontierGrantError::OutsideControlTarget{rip:next_rip});}
    if let Some(store)=effect.store {
        let address=tentative.words[FRONTIER_ADDRESS];
        let size=checked_bytes(address,store.width)?;
        let value=tentative.words[FRONTIER_VALUE].to_le_bytes();
        match memory.write_exact(address,&value[..size]) {
            Ok(())=>written_bytes=size as u8,
            Err(WriteError::Capacity)=>return Err(FrontierGrantError::Capacity),
            Err(WriteError::Fault(fault))=>return Ok(FrontierCut{used:1,retired:0,
                stop:FrontierStop::Memory(fault),work,read_bytes,written_bytes,undefined_rflags:0}),
        }
    }
    let pre=state.gpr;
    for w in effect.writes.into_iter().flatten() {
        let dst=w.register.index();
        state.gpr[dst]=w.merge(pre[dst],tentative.words[dst]);
    }
    let (rflags,undefined_rflags)=project_flags(state.rflags,&tentative.words[WORDS_WITH_FRONTIER..]);
    state.rflags=rflags;
    state.rip=next_rip;
    Ok(FrontierCut{used:1,retired:1,stop:FrontierStop::Continue,work,read_bytes,written_bytes,undefined_rflags})
}

fn checked_bytes(address:u64,width:Width)->Result<usize,FrontierGrantError> {
    let size=(width.bits()/8) as usize;
    if address.checked_add(size as u64).is_none_or(|end|end>1<<47) {
        return Err(FrontierGrantError::OutsideDataAddressProfile{address});
    }
    Ok(size)
}

pub(super) fn project_flags(entry:u64,snapshot:&[u64])->(u64,u64) {
    match *snapshot {
        [] | [0,0,0] => (entry,0),
        [left,0,bits] if bits&LOGICAL_FLAG!=0 => (logical_flags(entry,left,
            Width::from_bits(bits&!LOGICAL_FLAG).expect("checked logical width")),AF),
        [left,right,bits] => (arithmetic_flags(
            if bits&ADD_FLAG!=0 {Arithmetic::Add} else {Arithmetic::Subtract},entry,left,right,
            Width::from_bits(bits&!ADD_FLAG).expect("checked arithmetic width")),0),
        _ => unreachable!("checked snapshot width"),
    }
}
