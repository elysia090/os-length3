//! One checked quiet power, latest rank-sensitive lane updates, and the
//! terminal/partial checked interval. The data scheduler owns observations
//! and publishes exactly one owner-local write transaction.
use crate::{
    compiler::x86::{WORDS as GPR,WORDS_WITH_FLAGS,
        ordered_records::{EMPTY,FILTERED,KEY,POWER,REPLIES,WORDS}},
    model::Cursor,
    verifieder::ordered_records::Checked,
};

use super::{
    Execution,ExecutionError,Work,dot,memory::{Fault,Memory,WriteError},
    ordered_record_data as data,x86::{State,project_flags},
};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum DataScope { Shape, Bases, Wrap, WritableSource(u64), Capacity }
impl From<data::Error> for DataScope {
    fn from(e:data::Error)->Self {
        match e {
            data::Error::Shape=>Self::Shape,data::Error::Bases=>Self::Bases,
            data::Error::Wrap=>Self::Wrap,data::Error::WritableSource(addr)=>Self::WritableSource(addr),
            data::Error::Capacity=>Self::Capacity,
        }
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Error {
    WrongOwner, OutsideEntry{rip:u64}, OutsideDebugProfile, OutsideCount{value:u64,step:u64},
    Checked(ExecutionError), Data(DataScope), Write(WriteError), Inconsistent,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Stop { Budget, ScopeEnd, Memory(Fault) }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Cut {
    pub used:u64,
    pub retired:u64,
    pub records:u64,
    pub reads:u64,
    pub writes:u64,
    pub unique_writes:usize,
    pub work:Work,
    pub stop:Stop,
    pub undefined_rflags:u64,
}

fn transfer(k:&Checked<'_>,phase:usize,words:&[u64],paid:u64,work:&mut Work)
    ->Result<Vec<u64>,Error>
{
    if paid==0 {return Ok(words.to_vec());}
    let out=Execution::new(k.checked.clone(),words,Cursor{phase,at:0})
        .map_err(Error::Checked)?.grant(paid);
    if out.used!=paid||out.retired!=paid {return Err(Error::Inconsistent);}
    *work+=out.work;
    Ok(out.words)
}

fn sample(k:&Checked<'_>,arm:usize,words:&mut [u64],observed:[Option<u64>;REPLIES]) {
    for (i,value) in observed.iter().enumerate() {words[KEY+i]=value.unwrap_or(0);}
    words[FILTERED]=observed[0].unwrap_or(0)&k.arms[arm].filter.map_or(u64::MAX,|f|f.mask);
}

/// The aperture is the authenticated record head. The funded cut may end
/// anywhere inside a record. Independent interior admission is not claimed.
pub fn grant(k:&Checked<'_>,memory:&mut Memory<'_>,state:&mut State,budget:u64)->Result<Cut,Error> {
    if !memory.belongs_to(k.origin) {return Err(Error::WrongOwner);}
    if state.rip!=k.head() {return Err(Error::OutsideEntry{rip:state.rip});}
    if budget==0 {
        return Ok(Cut{used:0,retired:0,records:0,reads:0,writes:0,unique_writes:0,
            work:Work::default(),stop:Stop::Budget,undefined_rflags:0});
    }
    if state.rflags&((1<<8)|(1<<16)|(1<<18))!=0 {return Err(Error::OutsideDebugProfile);}
    let mut start=[0;WORDS];
    start[..GPR].copy_from_slice(&state.gpr);
    let mut work=Work::default();
    let count=dot(&k.count,&start,&mut work);
    if count%k.decrement!=0 {return Err(Error::OutsideCount{value:count,step:k.decrement});}
    let key=dot(&k.source_address,&start,&mut work);
    let bases=k.bases.iter().map(|row|dot(row,&start,&mut work)).collect::<Vec<_>>();
    let query=data::Query{key,records:count/k.decrement,budget,bases:&bases};
    let pending=data::select(memory,&k.data,query).map_err(|e|Error::Data(e.into()))?;
    let observed=pending.receipt();
    let mut words=transfer(k,POWER,&start,observed.complete,&mut work)?;
    let mut latest=[None;WORDS_WITH_FLAGS];
    for (i,record) in observed.last_by_arm.iter().enumerate() {
        let Some(record)=record else {continue;};
        if !k.update[i].iter().any(|&needed|needed) {continue;}
        let mut there=transfer(k,POWER,&start,record.rank,&mut work)?;
        sample(k,i,&mut there,record.replies);
        let updated=transfer(k,i,&there,k.arms[i].cells.len() as u64,&mut work)?;
        for (lane,&needed) in k.update[i].iter().enumerate() {
            if needed && latest[lane].is_none_or(|old|old<record.rank) {
                latest[lane]=Some(record.rank);
                words[lane]=updated[lane];
            }
        }
    }
    let mut rip=k.head();
    if let Some(tail)=observed.tail {
        let i=tail.arm.unwrap_or(0);
        sample(k,i,&mut words,tail.replies);
        words=transfer(k,i,&words,tail.successful,&mut work)?;
        rip=*k.arms[i].pcs.get(tail.successful as usize).ok_or(Error::Inconsistent)?;
    } else if observed.terminal_paid!=0 {
        let paid=observed.terminal_paid;
        words=transfer(k,EMPTY,&words,paid,&mut work)?;
        rip=*k.arms[EMPTY].pcs.get(paid as usize).ok_or(Error::Inconsistent)?;
    }
    let (rflags,undefined_rflags)=project_flags(state.rflags,&words[GPR..WORDS_WITH_FLAGS]);
    let paid=pending.publish().map_err(Error::Write)?;
    let stop=match paid.stop {
        data::Stop::Budget=>Stop::Budget,data::Stop::Terminal=>Stop::ScopeEnd,
        data::Stop::Memory(fault)=>Stop::Memory(fault),
    };
    state.rflags=rflags;
    state.rip=rip;
    state.gpr.copy_from_slice(&words[..GPR]);
    Ok(Cut{used:paid.used,retired:paid.retired,records:paid.complete,reads:paid.reads,
        writes:paid.writes,unique_writes:paid.stored_words,work,stop,undefined_rflags})
}
