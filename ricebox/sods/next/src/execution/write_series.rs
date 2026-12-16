//! First denied whole write of a checked geometric stripe, then one data
//! publication and one ranked architectural cut. No per-lap guest states.
use crate::{
    compiler::x86::{WORDS as GPRS,write_series::WORDS},
    model::Cursor,
    verifieder::write_series::Checked,
};

use super::{
    Execution,ExecutionError,Work,dot,memory::{Access,Chunk,Data,Fault,Memory,Pattern,WriteError},
    rank::first_zero,x86::{State,project_flags},
};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Stop { Budget, Fallthrough, Memory(Fault) }

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BindError {
    WrongCodeOwner, OutsideEntries{rip:u64}, OutsideDebugProfile, Checked(ExecutionError),
    Capacity, InconsistentAuthority(Fault),
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Cut {
    pub used:u64,
    pub retired:u64,
    pub stop:Stop,
    pub published_bytes:u64,
    /// Authority range queries used to choose the first denied effect.
    /// Commit validates and reserves the resulting segments independently.
    pub checked_spans:usize,
    pub published_chunks:usize,
    pub work:Work,
    pub undefined_rflags:u64,
}

fn x86_words(state:&State)->[u64;WORDS] {
    let mut words=[0;WORDS];
    words[..GPRS].copy_from_slice(&state.gpr);
    words
}

fn state_cut(
    checked:&Checked<'_>,state:&mut State,at:usize,retired:u64,work:&mut Work,
)->Result<u64,BindError> {
    if retired==0 {return Ok(0);}
    let input=x86_words(state);
    let out=Execution::new(checked.plan.clone(),&input,Cursor{phase:0,at})
        .map_err(BindError::Checked)?.grant(retired);
    debug_assert_eq!((out.used,out.retired),(retired,retired));
    *work+=out.work;
    state.gpr.copy_from_slice(&out.words[..GPRS]);
    let (flags,undefined)=project_flags(state.rflags,&out.words[GPRS..]);
    state.rflags=flags;
    state.rip=checked.pcs[out.pc.at];
    Ok(undefined)
}

struct Explicit {
    address:u64,
    data:[u8;8],
    width:usize,
}

fn publish(
    checked:&Checked<'_>, memory:&mut Memory<'_>, explicit:&[Explicit], span:Option<(u64,u64)>,cut:&mut Cut,
)->Result<(),BindError> {
    let mut chunks=Vec::with_capacity(explicit.len()+usize::from(span.is_some()));
    for store in explicit {
        cut.published_bytes+=store.width as u64;
        chunks.push(Chunk{address:store.address,data:Data::Bytes(&store.data[..store.width])});
    }
    if let Some((address,length))=span {
        let pattern=Pattern::new(&checked.pattern,0).expect("verified nonempty stripe");
        cut.published_bytes+=length;
        chunks.push(Chunk{address,data:Data::Pattern{pattern,length}});
    }
    cut.published_chunks=chunks.len();
    memory.write_chunks(&chunks).map_err(|e|match e {
        WriteError::Capacity=>BindError::Capacity,
        WriteError::Fault(fault)=>BindError::InconsistentAuthority(fault),
    })
}

/// The bounded interior remainder can have arbitrary live address inputs.
/// Thereafter the checked head stripe takes all further funded laps at once.
pub fn grant(
    checked:&Checked<'_>,memory:&mut Memory<'_>,state:&mut State,budget:u64,
)->Result<Cut,BindError> {
    if !memory.belongs_to(checked.image) {return Err(BindError::WrongCodeOwner);}
    let at=checked.entries().binary_search(&state.rip).map_err(|_|BindError::OutsideEntries{rip:state.rip})?;
    let mut cut=Cut{used:0,retired:0,stop:Stop::Budget,work:Work::default(),undefined_rflags:0,
        published_bytes:0,checked_spans:0,published_chunks:0};
    if budget==0 {return Ok(cut);}
    const TF_RF_AC:u64=(1<<8)|(1<<16)|(1<<18);
    if state.rflags&TF_RF_AC!=0 {return Err(BindError::OutsideDebugProfile);}
    let slots=checked.entries().len();
    let mut next=state.clone();
    let mut explicit=Vec::new();
    let mut continues=true;
    if at!=0 {
        let input=x86_words(&next);
        let funded=budget.min((slots-at) as u64);
        cut.retired=funded;
        for store in checked.stores.iter().filter(|s|(at..at+funded as usize).contains(&s.at)) {
            let width=store.end-store.offset;
            let (a,v)=&store.from[at];
            let address=dot(a,&input,&mut cut.work);
            cut.checked_spans+=1;
            if let Err(fault)=memory.check_span(address,width as u64,Access::Write) {
                cut.stop=Stop::Memory(fault);
                cut.retired=(store.at-at) as u64;
                continues=false;
                break;
            }
            explicit.push(Explicit{address,data:dot(v,&input,&mut cut.work).to_le_bytes(),width});
        }
        cut.undefined_rflags=state_cut(checked,&mut next,at,cut.retired,&mut cut.work)?;
        if continues&&at+cut.retired as usize==slots&&!checked.condition.holds(next.rflags) {
            cut.stop=Stop::Fallthrough;
            next.rip=checked.pcs[slots];
            continues=false;
        }
    }

    let mut span=None;
    if continues&&cut.retired<budget {
        let remaining=budget-cut.retired;
        let lap=slots as u64;
        let input=x86_words(&next);
        let rank=if remaining<lap {
            None // No possible funded branch.
        } else {
            let g=dot(&checked.guard,&input,&mut cut.work);
            if checked.zero_stops {
            let root=first_zero(g,checked.drift,0);
            cut.work.root_solves+=1;
            cut.work.root_work+=u128::from(root.work);
            root.at
            } else if g!=0 {Some(0)} else if checked.drift!=0 {Some(1)} else {None}
        };
        let event=rank.and_then(|r|u64::try_from((1+r)*u128::from(lap)).ok())
            .filter(|&n|n<=remaining);
        let mut retired=event.unwrap_or(remaining);
        let stripe=checked.pattern.len() as u64;
        let width_in_tail=|tail:u64|checked.stores.iter().rev().find(|s|(s.at as u64)<tail)
            .map_or(0u64,|s|s.end as u64);
        let total=u128::from(retired/lap)*u128::from(stripe)+u128::from(width_in_tail(retired%lap));
        if total!=0 {
            let address=dot(&checked.head_address,&input,&mut cut.work);
            // An admitted owner address space is strictly smaller than
            // u64::MAX, so clipping only the probe cannot miss its denial.
            let probe=total.min(u128::from(u64::MAX)) as u64;
            cut.checked_spans+=1;
            let allowed=match memory.check_span(address,probe,Access::Write) {
                Ok(())=>probe,
                Err(fault)=>{
                    let denied=fault.address-address;
                    let (period,within)=(denied/stripe,(denied%stripe) as usize);
                    let j=checked.stores.partition_point(|s|s.end<=within);
                    let store=&checked.stores[j];
                    // Bytes of this store are not published at all.
                    retired=period*lap+store.at as u64;
                    cut.stop=Stop::Memory(fault);
                    period*stripe+store.offset as u64
                }
            };
            if allowed!=0 {span=Some((address,allowed));}
        }
        if retired!=0 {
            cut.undefined_rflags=state_cut(checked,&mut next,0,retired,&mut cut.work)?;
        }
        if event==Some(retired)&&cut.stop==Stop::Budget {
            cut.stop=Stop::Fallthrough;
            next.rip=checked.pcs[slots];
        }
        cut.retired+=retired;
    }
    cut.used=cut.retired+u64::from(matches!(cut.stop,Stop::Memory(_)));
    debug_assert!(cut.used<=budget);
    publish(checked,memory,&explicit,span,&mut cut)?;
    *state=next;
    Ok(cut)
}
