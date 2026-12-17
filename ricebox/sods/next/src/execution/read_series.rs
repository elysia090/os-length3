//! One owner data query followed by checked rank/prefix application. The
//! scanner probes demanded memory words, never per-lap guest states.
use crate::{
    compiler::x86::{WORDS as GPRS,WORDS_WITH_FLAGS,read_series::{ADVANCE,BODY,INSERT_LAST,SAMPLE,WORDS}},
    model::Cursor,
    verifieder::read_series::Checked,
};

use super::{Execution,ExecutionError,Work,memory::{Fault,Memory},x86::{State,flag_effect}};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Stop { Budget, Fallthrough, Memory(Fault) }

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BindError { WrongCodeOwner, OutsideEntries{rip:u64}, OutsideDebugProfile, Checked(ExecutionError) }

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Cut {
    pub used:u64,
    pub retired:u64,
    pub stop:Stop,
    /// Ordered read attempts, including a first denied read.
    pub probes:u64,
    pub data:DataWork,
    pub work:Work,
    pub undefined_rflags:u64,
}

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct DataWork {
    /// Actual calls that request or attempt to request a full owner word.
    pub owner_reads:u64,
    pub index_queries:u64,
    /// Logical observations decided by the index, not bytes copied.
    pub indexed_words:u64,
}

struct Scan {
    complete:u64,
    tail:u64,
    last:Option<u64>,
    current:Option<u64>,
    data:DataWork,
    stop:Stop,
}

fn scan(
    memory:&Memory<'_>,mut address:u64,stride:u64,trips:u64,tail:u64,zero_stops:bool,
)->Scan {
    let mut data=DataWork::default();
    let mut last=None;
    let mut start=0;
    let attempted=trips+u64::from(tail!=0);
    if stride==8&&zero_stops {
        data.index_queries+=1;
        if let Some(summary)=memory.first_indexed_zero(address,attempted) {
            let mut observed=|at:u64|{
                data.owner_reads+=1;
                u64::from_le_bytes(memory.read::<8>(address+8*at)
                    .expect("owned index only covers readable full words"))
            };
            if let Some(rank)=summary.first {
                data.indexed_words=rank+1;
                if rank<trips {
                    return Scan{complete:rank+1,tail:0,last:Some(0),current:None,data,stop:Stop::Fallthrough};
                }
                last=rank.checked_sub(1).map(&mut observed);
                return Scan{complete:trips,tail,last,current:Some(0),data,stop:Stop::Budget};
            }
            data.indexed_words=summary.covered;
            start=summary.covered;
            last=start.min(trips).checked_sub(1).map(&mut observed);
            if start>trips {
                let current=Some(observed(trips));
                return Scan{complete:trips,tail,last,current,data,stop:Stop::Budget};
            }
            address+=8*start;
        }
    }
    for rank in start..attempted {
        data.owner_reads+=1;
        let word=match memory.read::<8>(address) {
            Ok(bytes)=>u64::from_le_bytes(bytes),
            Err(fault)=>return Scan{complete:rank,tail:0,last,current:None,data,stop:Stop::Memory(fault)},
        };
        if rank==trips {
            // The data read is funded, the final branch is not.
            return Scan{complete:trips,tail,last,current:Some(word),data,stop:Stop::Budget};
        }
        last=Some(word);
        if (word==0)==zero_stops {
            return Scan{complete:rank+1,tail:0,last,current:None,data,stop:Stop::Fallthrough};
        }
        // A successful read is low-user, as is stride.
        address=address.checked_add(stride).expect("admitted user address and stride");
    }
    Scan{complete:trips,tail:0,last,current:None,data,stop:Stop::Budget}
}

fn initial(state:&State)->Vec<u64> {
    let mut words=vec![0;WORDS];
    words[..GPRS].copy_from_slice(&state.gpr);
    words
}

fn take(
    checked:&Checked<'_>, phase:usize, at:usize, words:&[u64], fuel:u64, work:&mut Work,
)->Result<Vec<u64>,BindError> {
    if fuel==0 {return Ok(words.to_vec());}
    let out=Execution::new(checked.plan.clone(),words,Cursor{phase,at})
        .map_err(BindError::Checked)?.grant(fuel);
    debug_assert_eq!((out.used,out.retired),(fuel,fuel));
    *work+=out.work;
    Ok(out.words)
}

fn publish(state:&mut State,words:&[u64],rip:u64,unknown:u64)->u64 {
    let (flags,mask)=flag_effect(state.rflags,&words[GPRS..WORDS_WITH_FLAGS]);
    state.gpr.copy_from_slice(&words[..GPRS]);
    state.rflags=flags;
    state.rip=rip;
    mask.unknown_after(unknown)
}

/// Any declared interior PC can start a quiet suffix with its own live
/// prestate/flags. Only the next head opens a new owner read demand.
pub fn grant(
    checked:&Checked<'_>,memory:&Memory<'_>,state:&mut State,budget:u64,
)->Result<Cut,BindError> {
    grant_owned(checked,memory,state,budget,0)
}

pub(super) fn grant_owned(
    checked:&Checked<'_>,memory:&Memory<'_>,state:&mut State,budget:u64,unknown:u64,
)->Result<Cut,BindError> {
    if !memory.belongs_to(checked.image) {return Err(BindError::WrongCodeOwner);}
    let at=checked.entries().binary_search(&state.rip)
        .map_err(|_|BindError::OutsideEntries{rip:state.rip})?;
    let mut result=Cut{used:0,retired:0,stop:Stop::Budget,probes:0,
        data:DataWork::default(),work:Work::default(),undefined_rflags:unknown};
    if budget==0 {return Ok(result);}
    const TF_RF_AC:u64=(1<<8)|(1<<16)|(1<<18);
    if (state.rflags|unknown)&TF_RF_AC!=0 {return Err(BindError::OutsideDebugProfile);}
    // A raw caller supplies fully known flags. The owning adapter
    // checks the restored interior's needed ZF before entering here.
    debug_assert!(at==0 || unknown&(1<<6)==0);
    let count=checked.entries().len();
    let mut next=state.clone();
    if at!=0 {
        let length=(count-at) as u64;
        let fuel=length.min(budget);
        let suffix=take(checked,BODY,at,&initial(&next),fuel,&mut result.work)?;
        result.undefined_rflags=publish(&mut next,&suffix,checked.pcs[at+fuel as usize],result.undefined_rflags);
        result.used=fuel;
        result.retired=fuel;
        if fuel==length {
            if checked.condition.holds(next.rflags) {next.rip=checked.pcs[0];}
            else {result.stop=Stop::Fallthrough;}
        }
        if fuel==budget||result.stop==Stop::Fallthrough {
            *state=next;
            return Ok(result);
        }
        debug_assert_eq!(next.rip,checked.pcs[0]);
    }
    let available=budget-result.used;
    let input=initial(&next);
    let lap=count as u64;
    let address=checked.address[..WORDS].iter().zip(&input)
        .fold(checked.address[WORDS],|x,(&a,&b)|x.wrapping_add(a.wrapping_mul(b)));
    result.work.guard_terms+=(WORDS+1) as u128;
    let s=scan(memory,address,checked.stride,available/lap,available%lap,checked.zero_stops);
    result.probes=s.complete+u64::from(s.current.is_some()||matches!(s.stop,Stop::Memory(_)));
    result.data=s.data;
    result.stop=s.stop;
    result.retired+=s.complete*lap+s.tail;
    result.used=result.retired+u64::from(matches!(s.stop,Stop::Memory(_)));

    let mut endpoint=take(checked,ADVANCE,0,&input,s.complete,&mut result.work)?;
    if let Some(last)=s.last {
        endpoint[SAMPLE]=last;
        endpoint=take(checked,INSERT_LAST,0,&endpoint,1,&mut result.work)?;
    }
    if let Some(current)=s.current {
        endpoint[SAMPLE]=current;
        endpoint=take(checked,BODY,0,&endpoint,s.tail,&mut result.work)?;
    }
    let rip=if s.stop==Stop::Fallthrough {checked.pcs[count]} else {checked.pcs[s.tail as usize]};
    // A denied first read carries the identity snapshot and preserves
    // any mask already produced by the funded interior suffix.
    result.undefined_rflags=publish(&mut next,&endpoint,rip,result.undefined_rflags);
    *state=next;
    Ok(result)
}
