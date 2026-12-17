//! Map x86 state to and from the single checked cut execution.
use std::sync::Arc;

use crate::{
    compiler::x86::{ADD_FLAG, Arithmetic, Condition, FRONTIER_ADDRESS, FRONTIER_READ, FRONTIER_VALUE, Image, LOGICAL_FLAG, SystemEffect,
        Width, WORDS, WORDS_WITH_FLAGS, WORDS_WITH_FRONTIER, XMM_WORDS, arithmetic_flags, frontier_words, logical_flags},
    model::Cursor,
    verifieder::{frontier::Checked as Frontier, x86::VerifiedImage},
};

use super::{Execution, ExecutionError, Stop, Work, memory::{Access,Fault,Memory,WriteError}};

/// Architectural order: RAX, RCX, RDX, RBX, RSP, RBP, RSI, RDI, then R8..R15.
/// A comparison updates only the six arithmetic flags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub rip: u64,
    pub gpr: [u64; WORDS],
    pub rflags: u64,
}

/// A flags word is observable only through its proven bits.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct FlagFacts {
    bits:u64,
    known:u64,
}

impl FlagFacts {
    pub(super) fn from_raw(bits:u64, unknown:u64)->Self {
        Self{bits:bits&!unknown,known:!unknown}
    }
    pub fn known(&self)->u64 {self.known}
    pub fn read(&self,mask:u64)->Option<u64> {
        (mask&!self.known==0).then(|| self.bits&mask)
    }

    fn choose(self,condition:Condition,taken:u64,fallthrough:u64)->Result<u64,FrontierGrantError> {
        if taken==fallthrough {return Ok(taken);}
        let taken_now=condition.decide(self.bits,!self.known)
            .map_err(|(false_flags,true_flags)|FrontierGrantError::ConditionUndetermined{false_flags,true_flags})?;
        Ok(if taken_now {taken} else {fallthrough})
    }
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
    /// The caller has not supplied a vector bank. Not a guest exception.
    OutsideXmmBank{rip:u64},
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cut<S=State> {
    pub state: S,
    pub used: u64,
    pub retired: u64,
    pub total_used: u128,
    pub total_retired: u128,
    pub boundary: Boundary,
    pub work: Work,
    pub undefined_rflags: u64,
}

impl<S> Cut<S> {
    pub(super) fn project<T>(self, state: T) -> Cut<T> {
        Cut{state,used:self.used,retired:self.retired,total_used:self.total_used,
            total_retired:self.total_retired,boundary:self.boundary,work:self.work,
            undefined_rflags:self.undefined_rflags}
    }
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

/// An owned closed cycle starts at its verified header. Interior
/// re-entry is the continuation retained by the same UserTask, not a
/// new seed with zeroed producer snapshots.
pub(super) struct RankedRun {
    pcs:Vec<u64>,
    core:Execution,
    flags:u64,
    unknown:u64,
}

impl RankedRun {
    pub(super) fn bind(checked:crate::verifieder::ranked::Checked<'_>,memory:&Memory<'_>,
        entry:&State,unknown:u64)->Result<Self,BindError>
    {
        if !memory.belongs_to(checked.origin) || checked.pcs.first()!=Some(&entry.rip) {
            return Err(BindError::OutsideEntries{rip:entry.rip});
        }
        const TF_RF_AC:u64=(1<<8)|(1<<16)|(1<<18);
        if (entry.rflags|unknown)&TF_RF_AC!=0 {
            return Err(BindError::OutsideDebugProfile{rip:entry.rip});
        }
        let mut words=[0;WORDS_WITH_FLAGS];
        words[..WORDS].copy_from_slice(&entry.gpr);
        let core=Execution::new(checked.plan,&words,Cursor{phase:0,at:0})
            .map_err(BindError::CheckedExecution)?;
        Ok(Self{pcs:checked.pcs,core,flags:entry.rflags,unknown})
    }

    pub(super) fn grant(&mut self,fund:u64)->Cut {
        let out=self.core.grant(fund);
        let boundary=match out.stop {
            Stop::Budget=>Boundary::Budget,
            Stop::Exit=>Boundary::ScopeEnd,
            _=>unreachable!("closed owned recurrence cannot offer a request"),
        };
        let (rflags,mask)=flag_effect(self.flags,&out.words[WORDS..]);
        let rip=self.pcs[out.pc.at];
        let gpr=out.words[..WORDS].try_into().expect("checked GPR snapshot");
        Cut{state:State{rip,gpr,rflags},used:out.used,retired:out.retired,
            total_used:out.total_used,total_retired:out.total_retired,
            boundary,work:out.work,undefined_rflags:mask.unknown_after(self.unknown)}
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontierGrantError {
    WrongCodeOwner,
    WrongRip { expected:u64, actual:u64 },
    OutsideDebugOrAlignmentProfile,
    UnknownFlags{missing:u64},
    ConditionUndetermined{false_flags:u64,true_flags:u64},
    RequestRequiresOwner,
    TaskExited{status:u8},
    OutsideXmmBank{rip:u64},
    UnresolvedXmm{word:usize},
    MissingFsBase{rip:u64},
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
    /// Unknown flags at this cut, including incoming unknowns on a stop.
    pub undefined_rflags:u64,
}

/// Expose at most the first authorized observable effect. The same kernel
/// used for quiet ranges computes the tentative state and memory operands
/// from one prestate. Only the memory authority and publication stay here.
/// No destination instruction is fetched, decoded, or executed by this call.
pub fn grant_frontier(
    checked:&Frontier, memory:&mut Memory<'_>, state:&mut State, fund:u64,
)->Result<FrontierCut,FrontierGrantError> {
    grant_frontier_with_owner(checked,memory,state,fund,&XmmBank::Unavailable,None,0)
}

pub(super) fn grant_frontier_with_owner(
    checked:&Frontier,memory:&mut Memory<'_>,state:&mut State,fund:u64,xmm:&XmmBank,
    fs:Option<u64>,unknown_flags:u64,
)->Result<FrontierCut,FrontierGrantError> {
    let (image,effect,plan)=checked.parts();
    if !memory.belongs_to(image) {return Err(FrontierGrantError::WrongCodeOwner);}
    if effect.pc!=state.rip {
        return Err(FrontierGrantError::WrongRip{expected:effect.pc,actual:state.rip});
    }
    if fund==0 {
        return Ok(FrontierCut{used:0,retired:0,stop:FrontierStop::Budget,work:Work::default(),read_bytes:0,written_bytes:0,undefined_rflags:unknown_flags});
    }
    const TF_RF_AC:u64=(1<<8)|(1<<16)|(1<<18);
    // Raw saves retain their original requirement. A pure conditional
    // chooses on the legal projection below, never on a raw unknown bit.
    let condition=effect.pure_condition();
    let demand=if effect.frontier_has_no_flag_input() || condition.is_some() {TF_RF_AC} else {u64::MAX};
    let facts=FlagFacts::from_raw(state.rflags,unknown_flags);
    let observed=facts.read(demand)
        .ok_or(FrontierGrantError::UnknownFlags{missing:demand&unknown_flags})?;
    let wide=match effect.system {
        Some(SystemEffect::XmmStore{low,..})=>Some(low.index()),
        Some(SystemEffect::FsQualifiedLoad)|None=>None,
        Some(_)=>return Err(FrontierGrantError::RequestRequiresOwner),
    };
    if observed&TF_RF_AC!=0 {
        return Err(FrontierGrantError::OutsideDebugOrAlignmentProfile);
    }
    let fixed_next=match condition {
        Some((target,predicate))=>Some(facts.choose(predicate,target,effect.next_rip)?),
        None=>effect.successor(observed),
    };
    if let Some(rip)=fixed_next && rip>=1<<47 {
        return Err(FrontierGrantError::OutsideControlTarget{rip});
    }
    let mut input=[0;WORDS_WITH_FRONTIER+3];
    let input=&mut input[..frontier_words(effect)];
    input[..WORDS].copy_from_slice(&state.gpr);
    if effect.system==Some(SystemEffect::FsQualifiedLoad) {
        input[FRONTIER_VALUE]=fs.ok_or(FrontierGrantError::MissingFsBase{rip:state.rip})?;
    }
    let mut unresolved=None;
    if let Some(low)=wide {
        for (slot,i) in [(FRONTIER_VALUE,low),(FRONTIER_READ,low+1)] {
            match xmm.word(i) {
                Some(XmmValue::Known(word))=>input[slot]=word,
                Some(XmmValue::Origin(_))=>{unresolved.get_or_insert(i);}
                None=>return Err(FrontierGrantError::OutsideXmmBank{rip:state.rip}),
            }
        }
    }
    let apply=|phase,words:&[u64]|->Result<super::Cut,FrontierGrantError>{
        let out=Execution::new(plan.clone(),words,Cursor{phase,at:0})
            .map_err(FrontierGrantError::CheckedExecution)?.grant(1);
        debug_assert_eq!((&out.stop,out.used,out.retired),(&Stop::Exit,1,1));
        Ok(out)
    };
    let mut work=Work::default();
    let mut read_bytes=0;
    let mut written_bytes=0;
    let mut out=FrontierCut{used:1,retired:0,stop:FrontierStop::Continue,work,read_bytes,written_bytes,undefined_rflags:unknown_flags};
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
    let mut store_bytes=[0;16];
    let mut store_size=0;
    if let Some(store)=effect.store {
        store_size=checked_bytes(tentative.words[FRONTIER_ADDRESS],store.width)?;
        store_bytes[..8].copy_from_slice(&tentative.words[FRONTIER_VALUE].to_le_bytes());
    } else if wide.is_some() {
        let address=tentative.words[FRONTIER_ADDRESS];
        store_size=16;
        checked_span(address,store_size)?;
        if let Some(word)=unresolved {
            // A denied address determines this event even when the
            // payload is unobserved. Never publish a placeholder.
            if let Err(fault)=memory.check_span(address,16,Access::Write) {
                return Ok(FrontierCut{used:1,retired:0,stop:FrontierStop::Memory(fault),
                    work,read_bytes,written_bytes:0,undefined_rflags:unknown_flags});
            }
            return Err(FrontierGrantError::UnresolvedXmm{word});
        }
        store_bytes[..8].copy_from_slice(&tentative.words[FRONTIER_VALUE].to_le_bytes());
        store_bytes[8..].copy_from_slice(&tentative.words[FRONTIER_READ].to_le_bytes());
    }
    if store_size!=0 {
        match memory.write_exact(tentative.words[FRONTIER_ADDRESS],&store_bytes[..store_size]) {
            Ok(())=>written_bytes=store_size as u8,
            Err(WriteError::Capacity)=>return Err(FrontierGrantError::Capacity),
            Err(WriteError::Fault(fault))=>return Ok(FrontierCut{used:1,retired:0,
                stop:FrontierStop::Memory(fault),work,read_bytes,written_bytes:0,undefined_rflags:unknown_flags}),
        }
    }
    let pre=state.gpr;
    for w in effect.writes.into_iter().flatten() {
        let dst=w.register.index();
        state.gpr[dst]=w.merge(pre[dst],tentative.words[dst]);
    }
    let (rflags,mask)=flag_effect(state.rflags,&tentative.words[WORDS_WITH_FRONTIER..]);
    debug_assert_eq!(mask,effect.flags.mask());
    let undefined_rflags=mask.unknown_after(unknown_flags);
    state.rflags=rflags;
    state.rip=next_rip;
    Ok(FrontierCut{used:1,retired:1,stop:FrontierStop::Continue,work,read_bytes,written_bytes,undefined_rflags})
}

fn checked_bytes(address:u64,width:Width)->Result<usize,FrontierGrantError> {
    checked_span(address,(width.bits()/8) as usize)
}

fn checked_span(address:u64,size:usize)->Result<usize,FrontierGrantError> {
    if address.checked_add(size as u64).is_none_or(|end|end>1<<47) {
        return Err(FrontierGrantError::OutsideDataAddressProfile{address});
    }
    Ok(size)
}

pub(super) fn project_flags(entry:u64,snapshot:&[u64])->(u64,u64) {
    let (value,mask)=flag_effect(entry,snapshot);
    (value,mask.undefined)
}

pub(super) fn flag_effect(entry:u64,snapshot:&[u64])->(u64,crate::compiler::x86::FlagMask) {
    use crate::compiler::x86::FlagMask;
    match *snapshot {
        [] | [0,0,0] => (entry,FlagMask::PRESERVE),
        [left,0,bits] if bits&LOGICAL_FLAG!=0 => (logical_flags(entry,left,
            Width::from_bits(bits&!LOGICAL_FLAG).expect("checked logical width")),FlagMask::LOGIC),
        [left,right,bits] => (arithmetic_flags(
            if bits&ADD_FLAG!=0 {Arithmetic::Add} else {Arithmetic::Subtract},entry,left,right,
            Width::from_bits(bits&!ADD_FLAG).expect("checked arithmetic width")),FlagMask::ARITHMETIC),
        _ => unreachable!("checked snapshot width"),
    }
}

/// An opaque value has a distinct entry origin, not a guessed numeric
/// value. It can be transferred through any number of verified copies.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum XmmValue { Known(u64), Origin(u8) }

/// Availability is supplied by the owner profile, independently of CPU
/// feature advertisement. Upper lanes beyond XMM are not modeled here.
#[derive(Clone,Debug,Default,PartialEq,Eq)]
pub enum XmmBank {
    #[default]
    Unavailable,
    Available([XmmValue;XMM_WORDS]),
}

impl XmmBank {
    pub fn unobserved()->Self {
        Self::Available(std::array::from_fn(|i|XmmValue::Origin(i as u8)))
    }

    pub fn word(&self,i:usize)->Option<XmmValue> {
        match self {Self::Unavailable=>None,Self::Available(words)=>words.get(i).copied()}
    }
}

/// Consecutive grants choose the still-unpaid interval of the same exact
/// word cover. The actual checked Wasm body supplies the transfer; an
/// interval never fetches bytes or replays an earlier paid source cell.
pub struct WordRun<'c,'a> {
    checked:&'c crate::verifieder::word_cut::Checked<'a>,
    state:State,
    xmm:XmmBank,
    at:usize,
    total:u128,
    undefined:u64,
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum WordBindError {
    WrongCodeOwner,
    RequestPending,
    TaskExited{status:u8},
    OutsideEntries{rip:u64},
    OutsideDebugProfile{rip:u64},
}

pub fn bind_word<'c,'a>(
    checked:&'c crate::verifieder::word_cut::Checked<'a>,owner:&Memory<'a>,state:&State,
)->Result<WordRun<'c,'a>,WordBindError> {
    bind_word_with_xmm(checked,owner,state,XmmBank::Unavailable)
}

pub fn bind_word_with_xmm<'c,'a>(
    checked:&'c crate::verifieder::word_cut::Checked<'a>,owner:&Memory<'a>,state:&State,xmm:XmmBank,
)->Result<WordRun<'c,'a>,WordBindError> {
    bind_word_with_flags(checked,owner,state,xmm,0)
}

pub(super) fn bind_word_with_flags<'c,'a>(
    checked:&'c crate::verifieder::word_cut::Checked<'a>,owner:&Memory<'a>,state:&State,xmm:XmmBank,
    undefined:u64,
)->Result<WordRun<'c,'a>,WordBindError> {
    if !owner.belongs_to(checked.origin) {return Err(WordBindError::WrongCodeOwner);}
    if (state.rflags|undefined)&((1<<8)|(1<<16))!=0 {
        return Err(WordBindError::OutsideDebugProfile{rip:state.rip});
    }
    let at=checked.entries().binary_search(&state.rip)
        .map_err(|_|WordBindError::OutsideEntries{rip:state.rip})?;
    Ok(WordRun {checked,state:state.clone(),xmm,at,total:0,undefined})
}

impl WordRun<'_, '_> {
    pub fn xmm(&self)->&XmmBank {&self.xmm}

    /// O(live nodes + output words); no per-retired-instruction dispatch.
    pub fn grant(&mut self,fund:u64)->Cut {
        let len=self.checked.entries().len();
        let wanted=self.at+usize::try_from(fund).unwrap_or(usize::MAX).min(len-self.at);
        let first_xmm=self.checked.first_xmm[self.at];
        let unavailable=matches!(self.xmm,XmmBank::Unavailable) && first_xmm<wanted;
        let end=if unavailable {first_xmm}else{wanted};
        let paid=end-self.at;
        let mut work=Work::default();
        if paid!=0 {
            let interval=crate::model::circuit::interval_index(len,self.at,end);
            let mut input=[0;WORDS+XMM_WORDS];
            input[..WORDS].copy_from_slice(&self.state.gpr);
            let copies=self.checked.xmm_copies.as_ref().map(|c|&c[interval]);
            if let (Some(_),XmmBank::Available(words))=(copies,&self.xmm) {
                for (out,word) in input[WORDS..].iter_mut().zip(words) {
                    if let XmmValue::Known(v)=word {*out=*v;}
                }
            }
            // Opaque input placeholders reach no scalar observer and
            // only direct copy outputs, which publish the exact origin.
            let width=if copies.is_some() {input.len()}else{WORDS};
            let result=self.checked.module.apply(interval,&input[..width]);
            let snapshot=&result[WORDS..WORDS_WITH_FLAGS];
            if snapshot!=[0,0,0] {
                // The checked scalar graph uses only GPRs for its defining
                // operands. Both arithmetic and logic overwrite all the
                // arithmetic-status positions, so the last snapshot suffices.
                let (flags,mask)=flag_effect(self.state.rflags,snapshot);
                self.undefined=mask.unknown_after(self.undefined);
                self.state.rflags=flags;
            }
            self.state.gpr.copy_from_slice(&result[..WORDS]);
            self.state.rip=self.checked.pcs[end];
            work.range_lookups=1;
            work.wasm_calls=1;
            work.wasm_terms=self.checked.module.spans()[interval].terms.len() as u128;
            work.publication_words=WORDS as u128;
            if let (Some(copies),XmmBank::Available(words))=(copies,&mut self.xmm) {
                let prior=*words;
                for (i,word) in words.iter_mut().enumerate() {
                    *word=match copies[i].map(|src|prior[usize::from(src)]) {
                        Some(opaque @ XmmValue::Origin(_))=>opaque,
                        _=>XmmValue::Known(result[WORDS_WITH_FLAGS+i]),
                    };
                }
                work.publication_words+=XMM_WORDS as u128;
            }
            self.at=end;
            self.total+=paid as u128;
        }
        Cut {
            state:self.state.clone(),used:paid as u64,retired:paid as u64,total_used:self.total,total_retired:self.total,
            boundary:if unavailable {Boundary::OutsideXmmBank{rip:self.state.rip}}
                else if self.at==len {Boundary::ScopeEnd} else {Boundary::Budget},
            work,undefined_rflags:self.undefined,
        }
    }
}

#[cfg(test)]
mod projected_branch_tests {
    use super::*;

    #[test]
    fn unknown_condition_must_be_irrelevant_to_the_successor() {
        let m=crate::compiler::x86::meaning(&[0x76,2],0x401000).unwrap();
        let (taken,predicate)=m.pure_condition().unwrap();
        let unknown=0x50; // AF and ZF
        for af in [0,0x10] {
            let decisive=FlagFacts::from_raw(1|af,unknown);
            assert_eq!(decisive.choose(predicate,taken,m.next_rip),Ok(taken));
            assert_eq!(decisive.read(0x40),None);
            let ambiguous=FlagFacts::from_raw(af,unknown);
            assert_eq!(ambiguous.choose(predicate,m.next_rip,m.next_rip),Ok(m.next_rip));
            assert_eq!(ambiguous.choose(predicate,taken,m.next_rip),Err(
                FrontierGrantError::ConditionUndetermined{false_flags:0,true_flags:0x40}));
            assert_eq!(ambiguous.read(unknown),None);
        }
    }
}

#[cfg(test)]
mod ranked_binding_tests {
    use super::*;
    use crate::{compiler::x86::{ranked::candidate,word_cut::Limits},
        execution::initial_stack::{AuxInputs,Request},verifieder::ranked::check};
    mod elf_bytes {
        use crate as sods_verifieder;
        include!(concat!(env!("CARGO_MANIFEST_DIR"),"/tests/x86_owner_fixture/mod.rs"));
    }

    #[test]
    fn ranked_permit_requires_its_owner_and_header_not_an_arbitrary_interior() {
        let code=[0x48,0x83,0xe8,1,0x75,0xfa];
        let original=elf_bytes::fixture(&code);
        let foreign=elf_bytes::fixture(&code);
        let pc=0x401000;
        let limits=Limits{spans:8,terms:1024};
        let claim=candidate(&code,pc,limits).unwrap();
        let p=||check(&original,pc,code.len(),&claim,limits).unwrap();
        let make_memory=|image|Memory::prepare(image,Request{stack:0x7000_0000..0x7000_2000,
            argv:&[b"rank-binding"],environment:&[],executable_name:b"/rank-binding",
            aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,
                clock_ticks:std::num::NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},1).unwrap();
        let memory=make_memory(&original);
        let other=make_memory(&foreign);
        let state=memory.initial_state();
        assert!(matches!(RankedRun::bind(p(),&other,&other.initial_state(),0),Err(BindError::OutsideEntries{..})));
        // These are refusal arguments, never injected into either owner.
        for offset in [1,4] {
            let at=State{rip:pc+offset,..state.clone()};
            assert!(matches!(RankedRun::bind(p(),&memory,&at,0),Err(BindError::OutsideEntries{..})));
        }
        assert!(matches!(RankedRun::bind(p(),&memory,&state,1<<8),Err(BindError::OutsideDebugProfile{..})));
        assert_eq!(memory.initial_state(),state);
    }
}
