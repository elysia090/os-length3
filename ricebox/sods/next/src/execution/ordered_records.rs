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
pub enum Stop {
    Budget, ScopeEnd, Memory(Fault),
    /// A resumed remainder reached the record head without spending the
    /// next record's grant. No data work from that next record occurred.
    Head,
}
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

fn range(k:&Checked<'_>,phase:usize,at:usize,words:&[u64],paid:u64,work:&mut Work)
    ->Result<Vec<u64>,Error>
{
    if paid==0 {return Ok(words.to_vec());}
    let out=Execution::new(k.checked.clone(),words,Cursor{phase,at})
        .map_err(Error::Checked)?.grant(paid);
    if out.used!=paid||out.retired!=paid {return Err(Error::Inconsistent);}
    *work+=out.work;
    Ok(out.words)
}

fn transfer(k:&Checked<'_>,phase:usize,words:&[u64],paid:u64,work:&mut Work)
    ->Result<Vec<u64>,Error>
{
    range(k,phase,0,words,paid,work)
}

fn sample(k:&Checked<'_>,arm:usize,words:&mut [u64],observed:[Option<u64>;REPLIES]) {
    for (i,value) in observed.iter().enumerate() {words[KEY+i]=value.unwrap_or(0);}
    words[FILTERED]=observed[0].unwrap_or(0)&k.arms[arm].filter.map_or(u64::MAX,|f|f.mask);
}

/// The aperture is the authenticated record head. The funded cut may end
/// anywhere inside a record. Independent interior admission is not claimed.
pub fn grant(k:&Checked<'_>,memory:&mut Memory<'_>,state:&mut State,budget:u64)->Result<Cut,Error> {
    grant_head(k,memory,state,budget).map(|(cut,_)|cut)
}

enum PaidTail {
    Record {key_start:u64, record:data::Record, bases:Vec<u64>},
    Terminal {at:u64},
}

/// Seal paid metadata and the published CPU cut to the original mutable
/// owner. A caller cannot supply a new interior state or change the owner
/// while this continuation is alive.
pub struct Run<'k,'m,'image> {
    checked:&'k Checked<'image>,
    memory:&'m mut Memory<'image>,
    state:State,
    tail:Option<PaidTail>,
}

pub fn bind<'k,'m,'image>(
    k:&'k Checked<'image>,memory:&'m mut Memory<'image>,state:State,
)->Result<Run<'k,'m,'image>,Error> {
    if !memory.belongs_to(k.origin) {return Err(Error::WrongOwner);}
    if state.rip!=k.head() {return Err(Error::OutsideEntry{rip:state.rip});}
    Ok(Run{checked:k,memory,state,tail:None})
}

impl Run<'_,'_,'_> {
    pub fn state(&self)->&State {&self.state}
    pub fn into_state(self)->State {self.state}

    pub fn grant(&mut self,budget:u64)->Result<Cut,Error> {
        if budget==0 {return Ok(empty());}
        let (cut,tail)=match &self.tail {
            None=>grant_head(self.checked,self.memory,&mut self.state,budget)?,
            Some(PaidTail::Terminal{at})=>resume_terminal(self.checked,&mut self.state,*at,budget)?,
            Some(PaidTail::Record{key_start,record,bases})=>
                resume_record(self.checked,self.memory,&mut self.state,*key_start,*record,bases,budget)?,
        };
        self.tail=tail;
        Ok(cut)
    }
}

fn empty()->Cut {
    Cut{used:0,retired:0,records:0,reads:0,writes:0,unique_writes:0,
        work:Work::default(),stop:Stop::Budget,undefined_rflags:0}
}

fn grant_head(k:&Checked<'_>,memory:&mut Memory<'_>,state:&mut State,budget:u64)
    ->Result<(Cut,Option<PaidTail>),Error>
{
    if !memory.belongs_to(k.origin) {return Err(Error::WrongOwner);}
    if state.rip!=k.head() {return Err(Error::OutsideEntry{rip:state.rip});}
    if budget==0 {return Ok((empty(),None));}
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
    let stop=classify(paid.stop);
    state.rflags=rflags;
    state.rip=rip;
    state.gpr.copy_from_slice(&words[..GPR]);
    let continuation=if let Some(record)=paid.tail {
        Some(PaidTail::Record{key_start:key,record,bases})
    } else if paid.terminal_paid!=0 && stop!=Stop::ScopeEnd {
        Some(PaidTail::Terminal{at:paid.terminal_paid})
    } else {None};
    Ok((receipt(&paid,work,stop,undefined_rflags),continuation))
}

fn classify(stop:data::Stop)->Stop {
    match stop {
        data::Stop::Budget=>Stop::Budget,data::Stop::Terminal=>Stop::ScopeEnd,
        data::Stop::Memory(fault)=>Stop::Memory(fault),
    }
}

fn receipt(paid:&data::Receipt,work:Work,stop:Stop,undefined_rflags:u64)->Cut {
    Cut{used:paid.used,retired:paid.retired,records:paid.complete,reads:paid.reads,
        writes:paid.writes,unique_writes:paid.stored_words,work,stop,undefined_rflags}
}

fn restore_from(
    k:&Checked<'_>,state:&State,phase:usize,at:u64,paid:u64,observed:[Option<u64>;REPLIES],
)->Result<(State,Work,u64),Error> {
    let mut x=[0;WORDS];x[..GPR].copy_from_slice(&state.gpr);
    sample(k,phase,&mut x,observed);
    let mut work=Work::default();
    let y=range(k,phase,at as usize,&x,paid,&mut work)?;
    let rip=*k.arms[phase].pcs.get((at+paid) as usize).ok_or(Error::Inconsistent)?;
    let (rflags,undefined)=project_flags(state.rflags,&y[GPR..WORDS_WITH_FLAGS]);
    let mut state=State{rip,rflags,gpr:[0;GPR]};
    state.gpr.copy_from_slice(&y[..GPR]);
    Ok((state,work,undefined))
}

fn resume_record(k:&Checked<'_>,memory:&mut Memory<'_>,state:&mut State,
    key_start:u64,record:data::Record,bases:&[u64],budget:u64,
)->Result<(Cut,Option<PaidTail>),Error> {
    let pending=data::select_tail(memory,&k.data,data::TailQuery{key_start,record,bases,budget})
        .map_err(|e|Error::Data(e.into()))?;
    let paid=pending.receipt();
    let after=paid.tail.or_else(||paid.last_by_arm.iter().flatten().next().copied())
        .ok_or(Error::Inconsistent)?;
    let phase=after.arm.unwrap_or(0);
    if k.arms[phase].pcs.get(record.successful as usize)!=Some(&state.rip) {
        return Err(Error::Inconsistent);
    }
    let (next,work,undefined)=restore_from(k,state,phase,record.successful,paid.retired,after.replies)?;
    let paid=pending.publish().map_err(Error::Write)?;
    *state=next;
    let stop=if paid.complete==1 && paid.used<budget {Stop::Head} else {classify(paid.stop)};
    let tail=paid.tail.map(|record|PaidTail::Record{key_start,record,bases:bases.to_vec()});
    Ok((receipt(&paid,work,stop,undefined),tail))
}

fn resume_terminal(k:&Checked<'_>,state:&mut State,at:u64,budget:u64)
    ->Result<(Cut,Option<PaidTail>),Error>
{
    let end=k.arms[EMPTY].cells.len() as u64;
    let n=(end-at).min(budget);
    let (next,work,undefined_rflags)=restore_from(k,state,EMPTY,at,n,[None;REPLIES])?;
    *state=next;
    let finished=at+n==end;
    let cut=Cut{used:n,retired:n,work,undefined_rflags,
        stop:if finished {Stop::ScopeEnd} else {Stop::Budget},..empty()};
    Ok((cut,(!finished).then_some(PaidTail::Terminal{at:at+n})))
}
