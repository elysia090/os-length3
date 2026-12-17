//! Authenticate normalized paths and independently check that their quiet
//! carry, data demands and scatter expressions close at the same head.
use crate::{
    compiler::{
        elf::{Image,RangeError,USER_END},
        x86::{WORDS_WITH_FLAGS,ordered_records::{
            self as source,Arm,DIM,EMPTY,FILTERED,KEY,Normalized,POWER,REPLIES,WORDS,row,unit,
        }},
    },
    execution::ordered_record_data as data,
    model::{Algebra,Artifact,Matrix,Row},
};
use super::{CheckedPlan,VerificationError,after_row};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Law { Address, Count, Drift, Carry, FinalUpdate, Store }

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Error {
    Authority(RangeError), Translation(source::Error), Transfer(VerificationError),
    Evidence {law:Law,lane:usize,coefficient:u64},
    Shape,
}

pub struct Checked<'a> {
    pub(crate) origin:&'a Image,
    pub(crate) checked:CheckedPlan,
    pub(crate) arms:[Arm;3],
    pub(crate) source_address:Row,
    pub(crate) count:Row,
    pub(crate) decrement:u64,
    pub(crate) data:data::Plan,
    pub(crate) bases:Vec<Row>,
    pub(crate) update:[[bool;WORDS_WITH_FLAGS];2],
}

impl Checked<'_> {
    pub fn head(&self)->u64 {self.arms[EMPTY].pcs[0]}
    pub fn wasm_bytes(&self)->&[u8] {self.checked.wasm_bytes()}
    pub fn count_step(&self)->u64 {self.decrement}
}

pub fn verify<'a>(image:&'a Image,lo:u64,n:usize,head:u64,candidate:&Artifact)
    ->Result<Checked<'a>,Error>
{
    let bytes=image.executable(lo,n).map_err(Error::Authority)?.bytes();
    let Normalized{source,arms,update}=source::normalize(bytes,lo,head).map_err(Error::Translation)?;
    let checked=super::verify(&source,candidate).map_err(Error::Transfer)?;
    let trees=&checked.inspect().trees;
    for (i,path) in arms.iter().enumerate() {
        same(Law::Carry,&path.map,&trees[i].nodes[1])?;
    }
    let full=&trees[POWER].nodes[1];
    let recorded:[bool;WORDS_WITH_FLAGS]=std::array::from_fn(|i| update[0][i]||update[1][i]);
    for i in 0..WORDS_WITH_FLAGS {
        let q=row(full,i);
        for j in 0..2 {
            let actual=row(&trees[j].nodes[1],i);
            if !recorded[i] {same(Law::Carry,q,actual)?;}
            else if !unit(q,i) || !update[j][i]&&!unit(actual,i) {return Err(Error::Shape);}
            if update[j][i] {independent(Law::FinalUpdate,actual,&recorded,true)?;}
        }
        if !recorded[i] {independent(Law::Carry,q,&recorded,false)?;}
    }
    let count=arms[EMPTY].count.clone().ok_or(Error::Shape)?;
    let first=arms[0].reads.first().ok_or(Error::Shape)?;
    let key_at=first.at;
    let source_address=first.address.clone();
    for (a,b) in [(Law::Count,&count),(Law::Address,&source_address)] {
        independent(a,b,&recorded,false)?;
    }
    let decrement=drift(Law::Count,&after(&count,full),&count)?;
    let stride=drift(Law::Address,&source_address,&after(&source_address,full))?;
    if !(1..USER_END).contains(&decrement)||!(1..USER_END).contains(&stride) {
        return Err(Error::Shape);
    }
    let test=arms[0].data.as_ref().ok_or(Error::Shape)?;
    let terminal_cost=arms[EMPTY].cells.len() as u64;
    let mut bases=Vec::new();
    let mut rules=Vec::with_capacity(2);
    for arm in &arms[..2] {
        let read=arm.reads.first().ok_or(Error::Shape)?;
        if arm.count.as_ref()!=Some(&count)||arm.data.as_ref()!=Some(test)
            ||arm.filter!=arms[0].filter||read.address!=source_address||read.at!=key_at
        {return Err(Error::Shape);}
        let mut actions=Vec::new();
        for (i,r) in arm.reads.iter().enumerate().skip(1) {
            let offset=drift(Law::Address,&source_address,&r.address)? as i64;
            actions.push(data::Action::Read{at:r.at as u64,offset,slot:i});
        }
        if let Some(w)=&arm.write {
            let address=seal_projection(&w.address,full,&recorded,&mut bases)?;
            let value=seal_projection(&w.value,full,&recorded,&mut bases)?;
            actions.push(data::Action::Store{at:w.at as u64,address,value});
        }
        rules.push(data::Arm{cost:arm.cells.len() as u64,actions});
    }
    let data=data::Plan::new(stride,terminal_cost,key_at as u64,test.mask,test.pivot,
        rules.try_into().map_err(|_|Error::Shape)?).map_err(|_|Error::Shape)?;
    Ok(Checked{origin:image,checked,arms,source_address,count,decrement,data,bases,update})
}

fn seal_projection(row:&Row,quiet:&Matrix,recorded:&[bool;WORDS_WITH_FLAGS],bases:&mut Vec<Row>)
    ->Result<data::Projection,Error>
{
    independent(Law::Store,row,recorded,true)?;
    if row[FILTERED]!=0 {return Err(Error::Evidence{law:Law::Store,lane:FILTERED,coefficient:row[FILTERED]});}
    let mut basis=row.clone();
    basis[KEY..WORDS].fill(0);
    same(Law::Store,&basis,&after(&basis,quiet))?;
    let weights:[u64;REPLIES]=std::array::from_fn(|i|row[KEY+i]);
    let base=bases.len();
    bases.push(basis);
    Ok(data::Projection{base,weights})
}

fn after(row:&Row,earlier:&Matrix)->Row {after_row(row,earlier,DIM,Algebra::Affine)}

fn same(law:Law,actual:&[u64],wanted:&[u64])->Result<(),Error> {
    for (lane,(&a,&b)) in actual.iter().zip(wanted).enumerate() {
        let coefficient=a.wrapping_sub(b);
        if coefficient!=0 {return Err(Error::Evidence{law,lane,coefficient});}
    }
    Ok(())
}

fn drift(law:Law,a:&Row,b:&Row)->Result<u64,Error> {
    same(law,&a[..WORDS],&b[..WORDS])?;
    Ok(b[WORDS].wrapping_sub(a[WORDS]))
}

fn independent(law:Law,r:&[u64],recorded:&[bool;WORDS_WITH_FLAGS],samples:bool)->Result<(),Error> {
    for lane in 0..WORDS {
        if (lane<KEY&&recorded[lane] || lane>=KEY&&!samples) && r[lane]!=0 {
            return Err(Error::Evidence{law,lane,coefficient:r[lane]});
        }
    }
    Ok(())
}
