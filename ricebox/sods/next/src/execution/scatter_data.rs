//! Local observations and one publication for a verified bounded record shape.
//! No x86 recognition, guest register state, or host service is implemented here.
use std::{collections::HashMap,num::NonZeroU8,ops::RangeInclusive};

use super::memory::{Access,Chunk,Data,Fault,Memory,WriteError};

const WORD: u64 = 8;

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Arm {
    pub keys:RangeInclusive<u64>,
    pub cost:u64,
    pub terminal:bool,
    pub value:Option<Read>,
    pub store:Option<Store>,
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Read { pub at:u64, pub offset:u64 }

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Store { pub at:u64, pub value:StoreValue }

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum StoreValue { Key, Read, Constant(u64), SourceOffset(i64) }

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Scatter { pub scale:u64, pub offset:i64 }

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum PlanError {
    Stride,
    KeyWidth,
    Partition { arm:usize },
    Cost { arm:usize },
    Read { arm:usize },
    Store { arm:usize },
    Scatter,
}

#[derive(Clone,Debug)]
pub struct Plan {
    stride:u64,
    key_width:NonZeroU8,
    arms:Vec<Arm>,
    min_cost:u64,
    source_bytes:u64,
    scatter:Option<Geometry>,
}

#[derive(Clone,Copy,Debug)]
struct Geometry { shape:Scatter, first:u64, last:u64 }

impl Plan {
    /// The little-endian key is at the record start, at paid position 0.
    /// Optional operations are after it, and a qword value read precedes a
    /// store if both are present in one arm.
    pub fn sized(stride:u64, key_width:NonZeroU8, scatter:Option<Scatter>, arms:Vec<Arm>)
        -> Result<Self,PlanError>
    {
        if stride==0 {return Err(PlanError::Stride);}
        let width=key_width.get();
        if !matches!(width,1|2|4|8) {return Err(PlanError::KeyWidth);}
        let mask=u64::MAX>>(64-8*width);
        let mut next=Some(0u64);
        let mut min_cost=u64::MAX;
        let mut source_bytes=u64::from(width);
        let mut keys=None::<(u64,u64)>;
        for (i,arm) in arms.iter().enumerate() {
            let (low,high)=(*arm.keys.start(),*arm.keys.end());
            if next!=Some(low)||low>high||high>mask {return Err(PlanError::Partition{arm:i});}
            next=if high==mask {None} else {Some(high+1)};
            if arm.cost==0 {return Err(PlanError::Cost{arm:i});}
            min_cost=min_cost.min(arm.cost);
            if let Some(read)=arm.value {
                if !(1..arm.cost).contains(&read.at) {return Err(PlanError::Read{arm:i});}
                let end=read.offset.checked_add(WORD).ok_or(PlanError::Read{arm:i})?;
                source_bytes=source_bytes.max(end);
            }
            if let Some(store)=arm.store {
                if !(1..arm.cost).contains(&store.at)
                    || arm.value.is_some_and(|v| v.at>=store.at)
                    || (store.value==StoreValue::Read && arm.value.is_none())
                {
                    return Err(PlanError::Store{arm:i});
                }
                keys=Some((keys.map_or(low,|r|r.0),high));
            }
        }
        if next.is_some() {return Err(PlanError::Partition{arm:arms.len()});}
        let scatter=match (scatter,keys) {
            (None,None)=>None,
            (Some(shape),Some((first,last))) if shape.scale==0||shape.scale>=WORD => Some(Geometry{shape,first,last}),
            _=>return Err(PlanError::Scatter),
        };
        Ok(Self {stride,key_width,arms,min_cost,source_bytes,scatter})
    }

    fn arm(&self,key:u64)->usize {
        self.arms.partition_point(|a| *a.keys.end()<key)
    }

    fn envelope(&self,q:Query) -> Result<(u64,Option<u64>),SelectError> {
        let attempts=q.budget.div_ceil(self.min_cost).min(q.max_records);
        if attempts==0 {return Err(SelectError::Horizon);}
        // The last completed nonterminal record also computes its next input
        // address, even when the following read is not funded.
        q.source.checked_add(attempts.checked_mul(self.stride).ok_or(SelectError::Wrap)?)
            .ok_or(SelectError::Wrap)?;
        let source_end=q.source.checked_add((attempts-1).checked_mul(self.stride).ok_or(SelectError::Wrap)?)
            .and_then(|x|x.checked_add(self.source_bytes)).ok_or(SelectError::Wrap)?;
        let Some(g)=self.scatter else {return Ok((attempts,None));};
        let base=q.dest.checked_add_signed(g.shape.offset).ok_or(SelectError::Wrap)?;
        let first=destination(base,g.first,g.shape.scale).ok_or(SelectError::Wrap)?;
        let end=destination(base,g.last,g.shape.scale)
            .and_then(|x|x.checked_add(WORD)).ok_or(SelectError::Wrap)?;
        if q.source<end && first<source_end {return Err(SelectError::Alias);}
        Ok((attempts,Some(base)))
    }
}

fn destination(base:u64,key:u64,scale:u64)->Option<u64> {base.checked_add(key.checked_mul(scale)?)}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Query {
    pub source:u64,
    pub dest:u64,
    pub budget:u64,
    /// Maximum source records for which this caller supplies geometry.
    pub max_records:u64,
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum SelectError { Wrap, Alias, Horizon, Capacity }

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Stop { Budget, Terminal, Memory(Fault) }

/// A completed nonterminal record; previous reads themselves are not replayed.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Record {
    pub ordinal:u64,
    pub source:u64,
    pub arm:usize,
    pub key:u64,
    pub value:Option<u64>,
}

/// Terminal or partial record at the first boundary. Failed actions are
/// excluded from the successful count but consume one unit.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Final {
    pub ordinal:u64,
    pub source:u64,
    pub arm:Option<usize>,
    pub key:Option<u64>,
    pub value:Option<u64>,
    pub successful:u64,
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Pending {
    pub key:u64,
    pub address:u64,
    pub bytes:[u8;8],
    /// Absolute order within this paid prefix, starting at zero.
    pub first_paid:u64,
    pub last_paid:u64,
}

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct Work {
    pub key_reads:u64,
    pub value_reads:u64,
    pub store_checks:u64,
}

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Receipt {
    pub complete:u64,
    pub used:u64,
    pub retired:u64,
    pub next_source:u64,
    pub last:Option<Record>,
    pub last_by_arm:Vec<Option<Record>>,
    pub last_with_value:Option<Record>,
    pub final_record:Option<Final>,
    pub stop:Stop,
    /// Each destination once, in chronological order of its last authorized store.
    pub pending:Vec<Pending>,
    pub work:Work,
}

/// The borrow keeps the observed owner and its permissions unchanged until
/// the caller either drops this receipt or publishes its one transaction.
pub struct Prepared<'m,'image> {
    memory:&'m mut Memory<'image>,
    receipt:Receipt,
}

impl Prepared<'_, '_> {
    pub fn receipt(&self)->&Receipt {&self.receipt}

    pub fn publish(self) -> Result<Receipt,WriteError> {
        publish(&mut *self.memory,&self.receipt.pending)?;
        Ok(self.receipt)
    }
}

/// One owner transaction for the final chronology of complete writes.
pub(super) fn publish(memory:&mut Memory<'_>,pending:&[Pending])->Result<(),WriteError> {
    let mut chunks=Vec::new();
    chunks.try_reserve_exact(pending.len()).map_err(|_|WriteError::Capacity)?;
    chunks.extend(pending.iter().map(|p|Chunk {address:p.address,data:Data::Bytes(&p.bytes)}));
    memory.write_chunks(&chunks)
}

/// All source reads are local copies. Store permissions are checked in
/// encounter order, even when a later store shadows that same destination.
pub fn select<'m,'image>(
    memory:&'m mut Memory<'image>, plan:&Plan, query:Query,
) -> Result<Prepared<'m,'image>,SelectError> {
    let mut last_by_arm=Vec::new();
    last_by_arm.try_reserve_exact(plan.arms.len()).map_err(|_|SelectError::Capacity)?;
    last_by_arm.resize(plan.arms.len(),None);
    let mut r=Receipt {
        complete:0,used:0,retired:0,next_source:query.source,last:None,last_by_arm,
        last_with_value:None,final_record:None,stop:Stop::Budget,pending:Vec::new(),work:Work::default(),
    };
    if query.budget==0 {return Ok(Prepared {memory,receipt:r});}
    let (attempts,base)=plan.envelope(query)?;
    let mut staged=PendingWrites::default();
    loop {
        let position=r.next_source;
        let mut final_record=Final {ordinal:r.complete,source:position,arm:None,key:None,value:None,successful:0};
        r.work.key_reads+=1;
        let mut key_bytes=[0;8];
        let key=match memory.read_into(position,&mut key_bytes[..usize::from(plan.key_width.get())]) {
            Ok(())=>u64::from_le_bytes(key_bytes),
            Err(fault)=>{ deny(&mut r,final_record,0,fault);break; }
        };
        let index=plan.arm(key);
        let arm=&plan.arms[index];
        final_record.arm=Some(index);
        final_record.key=Some(key);
        let local=(query.budget-r.used).min(arm.cost);
        if let Some(read)=arm.value.filter(|x|x.at<local) {
            r.work.value_reads+=1;
            match memory.read::<8>(position+read.offset) {
                Ok(bytes)=>final_record.value=Some(u64::from_le_bytes(bytes)),
                Err(fault)=>{ deny(&mut r,final_record,read.at,fault);break; }
            }
        }
        if let Some(store)=arm.store.filter(|x|x.at<local) {
            let addr=destination(base.expect("shape supplies destination"),key,
                plan.scatter.expect("shape validates scatter").shape.scale).expect("proved geometry");
            r.work.store_checks+=1;
            if let Err(fault)=memory.check_span(addr,WORD,Access::Write) {
                deny(&mut r,final_record,store.at,fault);
                break;
            }
            let value=match store.value {
                StoreValue::Key=>key,
                StoreValue::Read=>final_record.value.expect("funded earlier read"),
                StoreValue::Constant(v)=>v,
                StoreValue::SourceOffset(offset)=>position.wrapping_add_signed(offset),
            };
            let paid=r.used+store.at;
            staged.add(Pending{key,address:addr,bytes:value.to_le_bytes(),first_paid:paid,last_paid:paid})?;
        }
        r.used+=local;
        r.retired+=local;
        if local<arm.cost || arm.terminal {
            final_record.successful=local;
            r.final_record=Some(final_record);
            if local==arm.cost {r.stop=Stop::Terminal;}
            break;
        }
        let current=Record {ordinal:r.complete,source:position,arm:index,key,value:final_record.value};
        r.last=Some(current);
        r.last_by_arm[index]=Some(current);
        if current.value.is_some() {r.last_with_value=Some(current);}
        r.complete+=1;
        r.next_source+=plan.stride;
        if r.used==query.budget {break;}
        if r.complete==attempts {return Err(SelectError::Horizon);}
    }
    r.pending=staged.finish()?;
    Ok(Prepared {memory,receipt:r})
}

fn deny(r:&mut Receipt, mut final_record:Final, successful:u64, fault:Fault) {
    r.used+=successful+1;
    r.retired+=successful;
    final_record.successful=successful;
    r.final_record=Some(final_record);
    r.stop=Stop::Memory(fault);
}

#[derive(Default)]
pub(super) struct PendingWrites {
    by_address:HashMap<u64,usize>,
    slots:Vec<Entry>,
    oldest:Option<usize>,
    newest:Option<usize>,
}

struct Entry { pending:Pending, before:Option<usize>, after:Option<usize> }

impl PendingWrites {
    pub(super) fn add(&mut self, mut pending:Pending)->Result<(),SelectError> {
        let i=if let Some(&i)=self.by_address.get(&pending.address) {
            pending.first_paid=self.slots[i].pending.first_paid;
            self.slots[i].pending=pending;
            if self.newest==Some(i) {return Ok(());}
            let Entry{before,after,..}=self.slots[i];
            if let Some(b)=before {self.slots[b].after=after;} else {self.oldest=after;}
            if let Some(a)=after {self.slots[a].before=before;}
            i
        } else {
            self.by_address.try_reserve(1).map_err(|_|SelectError::Capacity)?;
            self.slots.try_reserve(1).map_err(|_|SelectError::Capacity)?;
            let i=self.slots.len();
            self.by_address.insert(pending.address,i);
            self.slots.push(Entry{pending,before:None,after:None});
            i
        };
        self.slots[i].before=self.newest;
        self.slots[i].after=None;
        if let Some(n)=self.newest {self.slots[n].after=Some(i);} else {self.oldest=Some(i);}
        self.newest=Some(i);
        Ok(())
    }

    pub(super) fn finish(self)->Result<Vec<Pending>,SelectError> {
        let mut ordered=Vec::new();
        ordered.try_reserve_exact(self.slots.len()).map_err(|_|SelectError::Capacity)?;
        let mut next=self.oldest;
        while let Some(at)=next {
            ordered.push(self.slots[at].pending);
            next=self.slots[at].after;
        }
        Ok(ordered)
    }
}

#[cfg(test)]
mod fixture {
    use crate as sods_verifieder;
    include!("../../tests/scatter_fixture/mod.rs");
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::initial_stack::{AuxInputs,Request};
    use std::num::NonZeroU64;

    fn plan(width:u8)->Result<Plan,PlanError> {
        let arm=|keys,cost,terminal,store|Arm{keys,cost,terminal,value:None,store};
        Plan::sized(1,NonZeroU8::new(width).unwrap(),Some(Scatter{scale:0,offset:0}),vec![
            arm(0..=0,2,true,None),
            arm(1..=46,3,false,None),
            arm(47..=47,5,false,Some(Store{at:3,value:StoreValue::SourceOffset(1)})),
            arm(48..=91,3,false,None),
            arm(92..=92,5,false,Some(Store{at:3,value:StoreValue::SourceOffset(1)})),
            arm(93..=255,3,false,None),
        ])
    }

    #[test]
    fn fixed_destination_scalar_key_exact_paid_prefixes() {
        let image=fixture::fixture(&fixture::BYTES);
        let mut memory=Memory::prepare(&image,Request{stack:0x70000000..0x70002000,argv:&[b"scan"],
            environment:&[],executable_name:b"test",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,
                secure:false,clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},2).unwrap();
        let source=0x70000100u64;
        let dest=0x70000200;
        let bytes=b"a/b\\\0/";
        memory.write_exact(source,bytes).unwrap();
        let p=plan(1).unwrap();
        for budget in 0..=21 {
            let mut used=0u64;
            let mut complete=0u64;
            let mut reads=0;
            let mut stores=0;
            let mut expected=0;
            let mut first_paid=None;
            let mut last_paid=None;
            let mut last_key=None;
            let mut stop=Stop::Budget;
            for (i,&key) in bytes.iter().enumerate() {
                if used==budget {break;}
                reads+=1;
                let separator=matches!(key,b'/'|b'\\');
                let cost=if key==0 {2} else if separator {5} else {3};
                let paid=(budget-used).min(cost);
                if separator && paid>3 {
                    stores+=1;
                    expected=source+i as u64+1;
                    first_paid.get_or_insert(used+3);
                    last_paid=Some(used+3);
                    last_key=Some(u64::from(key));
                }
                used+=paid;
                if paid<cost {break;}
                if key==0 {stop=Stop::Terminal;break;}
                complete+=1;
            }
            memory.write_exact(dest,&[0;8]).unwrap();
            let r=select(&mut memory,&p,Query{source,dest,budget,max_records:8}).unwrap().publish().unwrap();
            assert_eq!((r.used,r.retired,r.complete,r.stop),(used,used,complete,stop));
            assert_eq!((r.work.key_reads,r.work.value_reads,r.work.store_checks),(reads,0,stores));
            assert_eq!(u64::from_le_bytes(memory.read::<8>(dest).unwrap()),expected);
            assert_eq!(r.pending.len(),usize::from(stores!=0));
            if let Some(w)=r.pending.first() {
                assert_eq!((w.address,Some(w.key),Some(w.first_paid),Some(w.last_paid)),(dest,last_key,first_paid,last_paid));
            }
        }

        let boundary=0x70001fffu64;
        memory.write_exact(boundary,&[0]).unwrap();
        let r=select(&mut memory,&p,Query{source:boundary,dest,budget:3,max_records:2}).unwrap().publish().unwrap();
        assert_eq!((r.used,r.retired,r.work.key_reads,r.stop),(2,2,1,Stop::Terminal));
        assert_eq!(plan(3).unwrap_err(),PlanError::KeyWidth);
        assert!(matches!(plan(2),Err(PlanError::Partition{..})));
    }
}
