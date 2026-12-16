//! Check a finite scatter observation from normalized exact branch arms.
use crate::{
    compiler::{
        elf::{Image,RangeError,USER_END},
        x86::{WORDS_WITH_FLAGS,scatter::{self,D,KEY,Normalized,ScatterError,VALUE,WORDS}},
    },
    model::{Algebra,Artifact,Row},
    execution::scatter_data as data,
};
use super::{CheckedPlan,VerificationError};

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Verification {
    Authority(RangeError), Translation(ScatterError), Transfer(VerificationError),
    Address, Payload, Data(data::PlanError),
}

#[derive(Clone,Debug)]
pub(crate) enum StoreValue {Key,Value,Constant(u64),SourceOffset(i64)}

#[derive(Clone,Debug)]
pub(crate) struct Record {
    pub low:u64,
    pub high:u64,
    pub pcs:Vec<u64>,
    pub terminal:bool,
    pub value:Option<(usize,u64)>,
    pub store:Option<(usize,StoreValue)>,
}

pub struct Checked<'a> {
    pub(crate) image:&'a Image,
    pub(crate) entry:u64,
    pub(crate) plan:CheckedPlan,
    pub(crate) power:usize,
    pub(crate) records:Vec<Record>,
    pub(crate) read:Row,
    pub(crate) stride:u64,
    pub(crate) key_width:std::num::NonZeroU8,
    pub(crate) write:Row,
    pub(crate) data:data::Plan,
    pub(crate) updates:Vec<Vec<Option<usize>>>,
}

impl Checked<'_> {
    pub fn wasm_bytes(&self)->&[u8] {self.plan.wasm_bytes()}
    pub fn entry(&self)->u64 {self.entry}
    pub fn domains(&self)->impl Iterator<Item=(u64,u64,usize,bool)>+'_ {
        self.records.iter().map(|r|(r.low,r.high,r.pcs.len()-1,r.terminal))
    }
}

pub fn verify<'a>(image:&'a Image,lo:u64,n:usize,entry:u64,candidate:&Artifact)->Result<Checked<'a>,Verification> {
    let bytes=image.executable(lo,n).map_err(Verification::Authority)?.bytes();
    let Normalized{source,arms,power,updates}=scatter::normalize(bytes,lo,entry)
        .map_err(Verification::Translation)?;
    let plan=super::verify(&source,candidate).map_err(Verification::Transfer)?;
    let trees=&plan.inspect().trees;
    let key=arms[0].key.as_ref().ok_or(Verification::Address)?;
    let read=key.address.clone();
    let key_width=std::num::NonZeroU8::new((key.width.bits()/8) as u8).unwrap();
    let mut stride=None;
    let mut dest=None;
    let mut scale=None;
    let mut records=Vec::new();
    let power_rows=&trees[power].nodes[1];
    for (i,arm) in arms.into_iter().enumerate() {
        let m=&trees[i].nodes[1];
        if m!=&arm.words {return Err(Verification::Payload);}
        let key=arm.key.as_ref().ok_or(Verification::Address)?;
        if key.at!=0||key.address!=read||read[KEY]!=0||read[VALUE]!=0
            ||key.width.bits()/8!=u64::from(key_width.get()) {return Err(Verification::Address);}
        if !arm.exit {
            let next=super::after_row(&read,m,D,Algebra::Affine);
            let delta=drift(&read,&next).ok_or(Verification::Address)?;
            if !(u64::from(key_width.get())..USER_END).contains(&delta)||*stride.get_or_insert(delta)!=delta {
                return Err(Verification::Address);
            }
            for r in 0..WORDS_WITH_FLAGS {
                let expected=scatter::row(power_rows,r);
                let actual=scatter::row(m,r);
                if let Some(slot)=updates[i][r] {
                    if !scatter::unit(expected,r)||!scatter::unit(actual,slot) {
                        return Err(Verification::Payload);
                    }
                } else if expected!=actual {return Err(Verification::Payload);}
            }
        }
        let value=if let Some(value)=&arm.value {
            Some((value.at,drift(&read,&value.address).ok_or(Verification::Address)?))
        } else {None};
        let store=if let Some(store)=arm.store {
            let mut base=store.address;
            let step=std::mem::take(&mut base[KEY]);
            if (step!=0&&!(8..USER_END).contains(&step))||base[VALUE]!=0
                ||*scale.get_or_insert(step)!=step||dest.get_or_insert_with(||base.clone())!=&base {
                return Err(Verification::Address);
            }
            let source=if scatter::unit(&store.value,VALUE) {StoreValue::Value}
            else if scatter::unit(&store.value,KEY) {StoreValue::Key}
            else if store.value[..WORDS].iter().all(|&c|c==0) {StoreValue::Constant(store.value[WORDS])}
            else if let Some(offset)=drift(&read,&store.value) {StoreValue::SourceOffset(offset as i64)}
            else {return Err(Verification::Payload);};
            Some((store.at,source))
        } else {None};
        records.push(Record{low:arm.keys.low,high:arm.keys.high,pcs:arm.pcs,terminal:arm.exit,value,store});
    }
    let stride=stride.ok_or(Verification::Address)?;
    if records.iter().filter_map(|r|r.value).any(|(_,o)|stride.checked_sub(8).is_none_or(|last|o>last)) {
        return Err(Verification::Address);
    }
    let write=dest.ok_or(Verification::Address)?;
    let scale=scale.ok_or(Verification::Address)?;
    for (i,arm) in records.iter().enumerate() {
        if !arm.terminal&&write!=super::after_row(&write,&trees[i].nodes[1],D,Algebra::Affine) {
            return Err(Verification::Address);
        }
    }
    let observations=records.iter().map(|r|data::Arm{
        keys:r.low..=r.high,cost:(r.pcs.len()-1) as u64,terminal:r.terminal,
        value:r.value.map(|(at,offset)|data::Read{at:at as u64,offset}),
        store:r.store.as_ref().map(|(at,v)|data::Store{at:*at as u64,value:match v {
            StoreValue::Key=>data::StoreValue::Key,
            StoreValue::Value=>data::StoreValue::Read,
            StoreValue::Constant(c)=>data::StoreValue::Constant(*c),
            StoreValue::SourceOffset(offset)=>data::StoreValue::SourceOffset(*offset),
        }}),
    }).collect();
    let data=data::Plan::sized(stride,key_width,Some(data::Scatter{scale,offset:0}),observations)
        .map_err(Verification::Data)?;
    Ok(Checked{image,entry,plan,power,records,read,stride,key_width,write,data,updates})
}

fn drift(a:&Row,b:&Row)->Option<u64> {
    (a[..WORDS]==b[..WORDS]).then_some(b[WORDS].wrapping_sub(a[WORDS]))
}
