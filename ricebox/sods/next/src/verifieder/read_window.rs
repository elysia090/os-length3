//! Pull every requested address to every legal window entry, using the
//! actual candidate's independently checked transfer leaves.
use crate::{
    compiler::{elf::{Image,RangeError},x86::{Width,read_window::{self,FIRST_REPLY,Normalized,TrailingStore,WindowError}}},
    model::{Algebra,Artifact,Row},
};

use super::{CheckedPlan,VerificationError};

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Verification {
    Authority(RangeError), Translation(WindowError), Transfer(VerificationError),
    DependsOnEarlierInput{entry:u64,read:u64,sample:usize,coefficient:u64},
}

pub(crate) struct Read {
    pub at:usize,
    pub width:Width,
    pub entry_address:Vec<Row>,
}

pub struct Checked<'a> {
    pub(crate) origin:&'a Image,
    pub(crate) plan:CheckedPlan,
    pub(crate) pcs:Vec<u64>,
    pub(crate) reads:Vec<Read>,
    pub(crate) words:usize,
    pub(crate) store:Option<TrailingStore>,
}

impl Checked<'_> {
    pub fn wasm_bytes(&self)->&[u8] {self.plan.wasm_bytes()}
    pub fn entries(&self)->&[u64] {&self.pcs[..self.pcs.len()-1]}
    pub fn read_sites(&self)->impl Iterator<Item=u64>+'_ {self.reads.iter().map(|r|self.pcs[r.at])}
}

pub fn verify<'a>(origin:&'a Image,pc:u64,n:usize,candidate:&Artifact)->Result<Checked<'a>,Verification> {
    let bytes=origin.executable(pc,n).map_err(Verification::Authority)?.bytes();
    let Normalized{source,pcs,reads,store}=read_window::normalize(bytes,pc).map_err(Verification::Translation)?;
    let plan=super::verify(&source,candidate).map_err(Verification::Transfer)?;
    let t=&plan.inspect().trees[0];
    let words=source.words;
    let mut result=Vec::with_capacity(reads.len());
    let reply_end=FIRST_REPLY+reads.len();
    for r in reads {
        let mut addresses=vec![r.address];
        for from in (0..r.at).rev() {
            let leaf=&t.nodes[t.size+from];
            let address=super::after_row(addresses.last().unwrap(),leaf,words+1,Algebra::Affine);
            if let Some((sample,&coefficient))=address[FIRST_REPLY..reply_end].iter().enumerate().find(|(_,x)|**x!=0) {
                return Err(Verification::DependsOnEarlierInput{entry:pcs[from],read:pcs[r.at],sample,coefficient});
            }
            addresses.push(address);
        }
        addresses.reverse();
        result.push(Read{at:r.at,width:r.width,entry_address:addresses});
    }
    Ok(Checked{origin,plan,pcs,reads:result,words,store})
}
