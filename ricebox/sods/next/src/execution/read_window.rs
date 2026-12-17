//! Acquire the ordered live owner inputs, then apply one checked interval
//! cut. An optional trailing store publishes only with a writable owner.
use crate::{
    compiler::x86::{WORDS as GPRS,WORDS_WITH_FLAGS,read_window::FIRST_REPLY},
    model::Cursor,
    verifieder::read_window::Checked,
};

use super::{Execution,ExecutionError,Work,dot,memory::{Fault,Memory,WriteError},x86::{FlagFacts,State,flag_effect}};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Stop { Budget, ScopeEnd, Memory(Fault) }

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Error { WrongOwner, OutsideEntry{rip:u64}, OutsideDebugProfile, RequiresWritableOwner,
    OutsideStoreAddress{address:u64}, Capacity, Checked(ExecutionError) }

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Cut {
    pub used:u64,
    pub retired:u64,
    pub read_attempts:u64,
    pub read_bytes:u64,
    pub written_bytes:u8,
    pub stop:Stop,
    pub work:Work,
    pub undefined_rflags:u64,
}

struct Prefix {
    cut:Cut,
    state:State,
    store:Option<(u64,u64,usize,u64)>, // address, value, width, exact store RIP
}

pub fn grant(
    checked:&Checked<'_>,memory:&Memory<'_>,state:&mut State,budget:u64,
)->Result<Cut,Error> {
    grant_owned(checked,memory,state,budget,0)
}

pub(super) fn grant_owned(
    checked:&Checked<'_>,memory:&Memory<'_>,state:&mut State,budget:u64,unknown:u64,
)->Result<Cut,Error> {
    if checked.store.is_some() {return Err(Error::RequiresWritableOwner);}
    let prefix=acquire(checked,memory,state,budget,unknown,None)?;
    *state=prefix.state;
    Ok(prefix.cut)
}

pub fn grant_with_store(
    checked:&Checked<'_>,memory:&mut Memory<'_>,state:&mut State,budget:u64,
)->Result<Cut,Error> {
    let mut prefix=acquire(checked,memory,state,budget,0,None)?;
    if let Some((address,word,size,pc))=prefix.store {
        if address.checked_add(size as u64).is_none_or(|end|end>1<<47) {
            return Err(Error::OutsideStoreAddress{address});
        }
        match memory.write_exact(address,&word.to_le_bytes()[..size]) {
            Ok(())=>prefix.cut.written_bytes=size as u8,
            Err(WriteError::Capacity)=>return Err(Error::Capacity),
            Err(WriteError::Fault(fault))=>{
                // The checked last store has no GPR or flag update.
                // Its address/value projection is internal only.
                prefix.state.rip=pc;
                prefix.cut.retired-=1;
                prefix.cut.stop=Stop::Memory(fault);
            }
        }
    }
    *state=prefix.state;
    Ok(prefix.cut)
}

/// Private resumed authority, moved only inside the same task's current
/// cover. Other owner publications discard it; the public read grant
/// never accepts a root-only certificate or a caller's saved registers.
pub(super) struct Seal<'a> {
    checked:Checked<'a,true>,
    root:[u64;GPRS],
    next:u64,
}

impl<'a> Seal<'a> {
    pub(super) fn start(checked:Checked<'a,true>,at:&State)->Result<Self,Error> {
        if checked.entries()[0]!=at.rip {return Err(Error::OutsideEntry{rip:at.rip});}
        Ok(Self{checked,root:at.gpr,next:at.rip})
    }

    pub(super) fn grant(&mut self,memory:&Memory<'_>,state:&mut State,budget:u64,unknown:u64)
        ->Result<Cut,Error>
    {
        if state.rip!=self.next {return Err(Error::OutsideEntry{rip:state.rip});}
        let p=acquire(&self.checked,memory,state,budget,unknown,Some(&self.root))?;
        self.next=p.state.rip;
        *state=p.state;
        Ok(p.cut)
    }
}

fn acquire<const ROOT:bool>(
    checked:&Checked<'_,ROOT>,memory:&Memory<'_>,entry:&State,budget:u64,unknown:u64,
    root:Option<&[u64;GPRS]>,
)->Result<Prefix,Error> {
    let mut state=entry.clone();
    if !memory.belongs_to(checked.origin) {return Err(Error::WrongOwner);}
    let entries=checked.entries();
    let from=entries.binary_search(&state.rip).map_err(|_|Error::OutsideEntry{rip:state.rip})?;
    let mut cut=Cut{used:0,retired:0,read_attempts:0,read_bytes:0,written_bytes:0,stop:Stop::Budget,
        work:Work::default(),undefined_rflags:unknown};
    if budget==0 {return Ok(Prefix{cut,state,store:None});}
    const TF_RF_AC:u64=(1<<8)|(1<<16)|(1<<18);
    if FlagFacts::from_raw(state.rflags,unknown).read(TF_RF_AC)!=Some(0) {
        return Err(Error::OutsideDebugProfile);
    }
    let end=from+(entries.len()-from).min(usize::try_from(budget).unwrap_or(usize::MAX));
    let mut out_end=end;
    let mut words=vec![0;checked.words];
    words[..GPRS].copy_from_slice(&state.gpr);
    let read_from=checked.reads.partition_point(|r|r.at<from);
    let read_to=checked.reads.partition_point(|r|r.at<end);
    for (sample,r) in (read_from..read_to).zip(&checked.reads[read_from..read_to]) {
        let addr=if ROOT {
            dot(&r.entry_address[0],root.expect("sealed root projection"),&mut cut.work)
        } else {dot(&r.entry_address[from],&words,&mut cut.work)};
        let width=(r.width.bits()/8) as usize;
        cut.read_attempts+=1;
        let mut value=[0;8];
        match memory.read_into(addr,&mut value[..width]) {
            Ok(())=>{
                words[FIRST_REPLY+sample]=u64::from_le_bytes(value);
                cut.read_bytes+=width as u64;
            }
            Err(fault)=>{
                out_end=r.at;
                cut.stop=Stop::Memory(fault);
                break;
            }
        }
    }
    cut.retired=(out_end-from) as u64;
    cut.used=cut.retired+u64::from(matches!(cut.stop,Stop::Memory(_)));
    if cut.stop==Stop::Budget&&out_end==entries.len() {cut.stop=Stop::ScopeEnd;}
    let mut store=None;
    if cut.retired!=0 {
        let out=Execution::new(checked.plan.clone(),&words,Cursor{phase:0,at:from})
            .map_err(Error::Checked)?.grant(cut.retired);
        debug_assert_eq!(out.pc.at,out_end);
        cut.work+=out.work;
        let (flags,mask)=flag_effect(state.rflags,&out.words[GPRS..WORDS_WITH_FLAGS]);
        cut.undefined_rflags=mask.unknown_after(unknown);
        state.gpr.copy_from_slice(&out.words[..GPRS]);
        state.rflags=flags;
        state.rip=checked.pcs[out_end];
        if let Some(last)=checked.store.filter(|last|from<=last.at && last.at<out_end) {
            store=Some((out.words[last.address],out.words[last.value],
                (last.width.bits()/8) as usize,checked.pcs[last.at]));
        }
    }
    Ok(Prefix{cut,state,store})
}
