//! First denied whole write of a checked geometric stripe, then one data
//! publication and one ranked architectural cut. No per-lap guest states.
use std::borrow::Cow;
use crate::{
    compiler::x86::{WORDS as GPRS,write_series::WORDS},
    model::Cursor,
    verifieder::write_series::Checked,
};

use super::{
    Execution,ExecutionError,Work,dot,memory::{Access,Chunk,Data,Fault,Memory,Pattern,WriteError},
    rank::first_zero,x86::{State,flag_effect},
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

pub(super) struct OwnerCut {
    pub cut:Cut,
    pub first_unbacked:Option<u64>,
    pub backing_pages:u64,
}

#[derive(Clone,Copy,PartialEq,Eq)]
enum Backing { Reserve, Existing }

fn before_store(checked:&Checked<'_>,lap:u64,stripe:u64,offset:u64)->(u64,u64) {
    let (period,within)=(offset/stripe,(offset%stripe) as usize);
    let j=checked.stores.partition_point(|s|s.end<=within);
    let store=&checked.stores[j];
    (period*lap+store.at as u64,period*stripe+store.offset as u64)
}

fn x86_words(state:&State)->[u64;WORDS] {
    let mut words=[0;WORDS];
    words[..GPRS].copy_from_slice(&state.gpr);
    words
}

fn state_cut(
    checked:&Checked<'_>,state:&mut State,at:usize,retired:u64,work:&mut Work,unknown:u64,
)->Result<u64,BindError> {
    if retired==0 {return Ok(unknown);}
    let input=x86_words(state);
    let out=Execution::new(checked.plan.clone(),&input,Cursor{phase:0,at})
        .map_err(BindError::Checked)?.grant(retired);
    debug_assert_eq!((out.used,out.retired),(retired,retired));
    *work+=out.work;
    state.gpr.copy_from_slice(&out.words[..GPRS]);
    let (flags,mask)=flag_effect(state.rflags,&out.words[GPRS..]);
    state.rflags=flags;
    state.rip=checked.pcs[out.pc.at];
    Ok(mask.unknown_after(unknown))
}

struct Explicit {
    address:u64,
    data:[u8;8],
    width:usize,
}

struct Span<'a> {
    address:u64,
    length:u64,
    pattern:Cow<'a,[u8]>,
}

/// Binding is after permission and backing have selected the prefix.
/// Each covered dynamic store is evaluated at most once, from this lap's
/// actual header state. Nothing past the first selected stripe is bound.
fn bind_pattern<'a>(checked:&'a Checked<'_>,input:&[u64],length:u64,work:&mut Work)
    ->Result<Cow<'a,[u8]>,BindError>
{
    let stripe=&checked.stripe;
    if stripe.bind.is_empty() {return Ok(Cow::Borrowed(&stripe.bytes));}
    let end=length.min(stripe.bytes.len() as u64) as usize;
    let seed=&stripe.bytes[..end];
    let paid=stripe.bind.partition_point(|&i|checked.stores[i].end<=end);
    if paid==0 {return Ok(Cow::Borrowed(seed));}
    let mut bytes=Vec::new();
    bytes.try_reserve_exact(end).map_err(|_|BindError::Capacity)?;
    bytes.extend_from_slice(seed);
    for &i in &stripe.bind[..paid] {
        let s=&checked.stores[i];
        let value=dot(&s.from[0].1,input,work).to_le_bytes();
        bytes[s.offset..s.end].copy_from_slice(&value[..s.end-s.offset]);
    }
    Ok(Cow::Owned(bytes))
}

fn publish(
    memory:&mut Memory<'_>, explicit:&[Explicit], span:Option<Span<'_>>,cut:&mut Cut,
)->Result<(),BindError> {
    let mut chunks=Vec::with_capacity(explicit.len()+usize::from(span.is_some()));
    for store in explicit {
        cut.published_bytes+=store.width as u64;
        chunks.push(Chunk{address:store.address,data:Data::Bytes(&store.data[..store.width])});
    }
    if let Some(s)=&span {
        let pattern=Pattern::new(&s.pattern,0).expect("verified nonempty stripe");
        cut.published_bytes+=s.length;
        chunks.push(Chunk{address:s.address,data:Data::Pattern{pattern,length:s.length}});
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
    grant_with_backing(checked,memory,state,budget,0,Backing::Reserve).map(|x|x.cut)
}

pub(super) fn grant_owned(
    checked:&Checked<'_>,memory:&mut Memory<'_>,state:&mut State,budget:u64,unknown:u64,
)->Result<OwnerCut,BindError> {
    grant_with_backing(checked,memory,state,budget,unknown,Backing::Existing)
}

fn grant_with_backing(
    checked:&Checked<'_>,memory:&mut Memory<'_>,state:&mut State,budget:u64,unknown:u64,backing:Backing,
)->Result<OwnerCut,BindError> {
    if !memory.belongs_to(checked.image) {return Err(BindError::WrongCodeOwner);}
    let at=checked.entries().binary_search(&state.rip).map_err(|_|BindError::OutsideEntries{rip:state.rip})?;
    let mut cut=Cut{used:0,retired:0,stop:Stop::Budget,work:Work::default(),undefined_rflags:unknown,
        published_bytes:0,checked_spans:0,published_chunks:0};
    let (mut first_unbacked,mut backing_pages)=(None,0);
    if budget==0 {return Ok(OwnerCut{cut,first_unbacked,backing_pages});}
    const TF_RF_AC:u64=(1<<8)|(1<<16)|(1<<18);
    if (state.rflags|unknown)&TF_RF_AC!=0 {return Err(BindError::OutsideDebugProfile);}
    // The owner checks known ZF if entering a preserving branch suffix.
    debug_assert!(at==0 || unknown&(1<<6)==0);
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
            if backing==Backing::Existing {
                let (missing,checked)=memory.first_unbacked_byte(address,width as u64);
                backing_pages+=checked;
                if let Some(missing)=missing {
                    first_unbacked=Some(missing);
                    cut.retired=(store.at-at) as u64;
                    continues=false;
                    break;
                }
            }
            explicit.push(Explicit{address,data:dot(v,&input,&mut cut.work).to_le_bytes(),width});
        }
        cut.undefined_rflags=state_cut(checked,&mut next,at,cut.retired,&mut cut.work,cut.undefined_rflags)?;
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
        let stripe=checked.stripe.bytes.len() as u64;
        let width_in_tail=|tail:u64|checked.stores.iter().rev().find(|s|(s.at as u64)<tail)
            .map_or(0u64,|s|s.end as u64);
        let total=u128::from(retired/lap)*u128::from(stripe)+u128::from(width_in_tail(retired%lap));
        if total!=0 {
            let address=dot(&checked.head_address,&input,&mut cut.work);
            // An admitted owner address space is strictly smaller than
            // u64::MAX, so clipping only the probe cannot miss its denial.
            let probe=total.min(u128::from(u64::MAX)) as u64;
            cut.checked_spans+=1;
            let mut allowed=match memory.check_span(address,probe,Access::Write) {
                Ok(())=>probe,
                Err(fault)=>{
                    let (rank,prefix)=before_store(checked,lap,stripe,fault.address-address);
                    // Bytes of this store are not published at all.
                    retired=rank;
                    cut.stop=Stop::Memory(fault);
                    prefix
                }
            };
            if backing==Backing::Existing && allowed!=0 {
                // This prefix contains only complete permission-successful
                // stores. Thus a missing page here is an *earlier* store;
                // a permission failure wins at the same store rank.
                let (missing,checked_pages)=memory.first_unbacked_byte(address,allowed);
                backing_pages+=checked_pages;
                if let Some(missing)=missing {
                    (retired,allowed)=before_store(checked,lap,stripe,missing-address);
                    cut.stop=Stop::Budget;
                    first_unbacked=Some(missing);
                }
            }
            if allowed!=0 {
                let pattern=bind_pattern(checked,&input,allowed,&mut cut.work)?;
                span=Some(Span{address,length:allowed,pattern});
            }
        }
        if retired!=0 {
            cut.undefined_rflags=state_cut(checked,&mut next,0,retired,&mut cut.work,cut.undefined_rflags)?;
        }
        if event==Some(retired)&&cut.stop==Stop::Budget&&first_unbacked.is_none() {
            cut.stop=Stop::Fallthrough;
            next.rip=checked.pcs[slots];
        }
        cut.retired+=retired;
    }
    cut.used=cut.retired+u64::from(matches!(cut.stop,Stop::Memory(_)));
    debug_assert!(cut.used<=budget);
    publish(memory,&explicit,span,&mut cut)?;
    *state=next;
    Ok(OwnerCut{cut,first_unbacked,backing_pages})
}
