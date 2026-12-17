//! Execute a checked weighted record summary through the common Wasm
//! prefix engine. One owner transaction publishes only funded writes.
use crate::{
    compiler::{elf::USER_END,x86::{WORDS as GPR,WORDS_WITH_FLAGS,scatter::{KEY,VALUE,WORDS}}},
    model::Cursor,
    verifieder::scatter::Checked,
};

use super::{Execution,ExecutionError,Work,dot,memory::{Memory,ReadRunError,WriteError},scatter_data as data,
    x86::{State,project_flags}};

pub use data::{SelectError,Stop,Work as DataWork};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Error {
    WrongCodeOwner, OutsideEntry{rip:u64}, OutsideDebugProfile,
    Scope(ExecutionError), Data(SelectError), ReadBound(ReadRunError), Write(WriteError), Inconsistent,
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Cut {
    pub used:u64,
    pub retired:u64,
    pub complete_records:u64,
    pub stop:Stop,
    pub write_words:usize,
    pub data:DataWork,
    pub work:Work,
    pub undefined_rflags:u64,
}

fn transfer(
    checked:&Checked<'_>,phase:usize,input:&[u64],k:u64,work:&mut Work,
)->Result<Vec<u64>,Error> {
    if k==0 {return Ok(input.to_vec());}
    let actual=Execution::new(checked.plan.clone(),input,Cursor{phase,at:0})
        .map_err(Error::Scope)?.grant(k);
    if actual.used!=k||actual.retired!=k {return Err(Error::Inconsistent);}
    *work+=actual.work;
    Ok(actual.words)
}

/// This aperture accepts the authenticated record head. It computes every
/// funded prefix from that head; arbitrary interior re-entry is not yet
/// exposed by this checked capability.
pub fn grant(checked:&Checked<'_>,memory:&mut Memory<'_>,state:&mut State,budget:u64)->Result<Cut,Error> {
    if !memory.belongs_to(checked.image) {return Err(Error::WrongCodeOwner);}
    if state.rip!=checked.entry {return Err(Error::OutsideEntry{rip:state.rip});}
    if budget==0 {
        return Ok(Cut{used:0,retired:0,complete_records:0,stop:Stop::Budget,write_words:0,
            data:DataWork::default(),work:Work::default(),undefined_rflags:0});
    }
    if state.rflags&((1<<8)|(1<<16)|(1<<18))!=0 {return Err(Error::OutsideDebugProfile);}
    let mut input=[0;WORDS];input[..GPR].copy_from_slice(&state.gpr);
    let mut work=Work::default();
    let source=dot(&checked.read,&input,&mut work);
    let dest=dot(&checked.write,&input,&mut work);
    // An admitted interior user address cannot reach wrap without first
    // reaching the denied upper bound. One complete extra record suffices
    // to certify that first possible attempt, not to invent a legal byte.
    let nominal=budget.min(USER_END.saturating_sub(source)/checked.stride+2);
    // Pure immutable permission metadata only. A denied rank excludes
    // the suffix from the independence proof; the real ranked observer
    // still determines if this particular attempt is actually funded.
    let cap=memory.first_denied_read(source,checked.stride,nominal,checked.key_width).map_err(Error::ReadBound)?;
    let max_records=cap.map_or(nominal,|first|first.rank+1);
    let prepared=data::select(memory,&checked.data,data::Query{source,dest,budget,max_records})
        .map_err(Error::Data)?;
    let r=prepared.receipt();
    let mut words=transfer(checked,checked.power,&input,r.complete,&mut work)?;
    let mut latest=[None;WORDS_WITH_FLAGS];
    for hit in r.last_by_arm.iter().flatten() {
        for (i,slot) in checked.updates[hit.arm].iter().enumerate() {
            let Some(slot)=*slot else {continue;};
            if latest[i].is_some_and(|before|before>hit.ordinal) {continue;}
            latest[i]=Some(hit.ordinal);
            words[i]=match slot {
                KEY=>hit.key,
                VALUE=>hit.value.ok_or(Error::Inconsistent)?,
                _=>return Err(Error::Inconsistent),
            };
        }
    }

    let mut next=state.rip;
    if let Some(last)=r.final_record
        && let Some(arm)=last.arm
    {
        words[KEY]=last.key.ok_or(Error::Inconsistent)?;
        words[VALUE]=last.value.unwrap_or(0);
        let record=&checked.records[arm];
        words=transfer(checked,arm,&words,last.successful,&mut work)?;
        next=*record.pcs.get(last.successful as usize).ok_or(Error::Inconsistent)?;
    }
    let (rflags,undefined_rflags)=project_flags(state.rflags,&words[GPR..WORDS_WITH_FLAGS]);
    let paid=prepared.publish().map_err(Error::Write)?;
    let cut=Cut{used:paid.used,retired:paid.retired,complete_records:paid.complete,stop:paid.stop,
        write_words:paid.pending.len(),data:paid.work,work,undefined_rflags};
    state.rflags=rflags;
    state.rip=next;
    state.gpr.copy_from_slice(&words[..GPR]);
    Ok(cut)
}
