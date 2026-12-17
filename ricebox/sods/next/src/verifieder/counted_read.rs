//! Reconstruct source, verify actual Wasm, and prove the finite coefficient
//! equalities selecting this effect representation. No instruction names
//! are used for the recurrence or the first-event condition.
use crate::{
    compiler::{
        elf::{Image,RangeError,USER_END},
        x86::{ADD_FLAG,FLAGS_LEFT,FLAGS_RIGHT,FLAGS_WIDTH,LOGICAL_FLAG,Width,
            counted_read::{self,ADVANCE, BODY, Branch, DIM, INSERT_LAST, Normalized, SAMPLE, WORDS}},
    },
    model::{Algebra,Artifact,Matrix,Row},
};

use super::{CheckedPlan,VerificationError,after_row};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Law { Advance, InsertLast, Carry, Count, AddressReply, Stride, Compare, ReadValue }

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Error {
    Authority(RangeError), Translation(counted_read::Error), Transfer(VerificationError),
    ExitRange{target:u64}, UnknownFlagShape{pc:u64},
    Difference{law:Law,lane:usize,coefficient:u64},
}

pub(crate) struct Exit {
    pub(crate) branch:Branch,
    pub(crate) observation:Row,
    pub(crate) mask:u64,
    pub(crate) reply_coefficient:u64,
}

pub struct Checked<'a> {
    pub(crate) origin:&'a Image,
    pub(crate) plan:CheckedPlan,
    pub(crate) pcs:Vec<u64>,
    pub(crate) count:Branch,
    pub(crate) exits:Vec<Exit>,
    pub(crate) read_at:usize,
    pub(crate) read_width:Width,
    pub(crate) addresses:Vec<Row>,
    pub(crate) advance_by:Row,
    pub(crate) remaining:Row,
    pub(crate) last_effect:bool,
    entries_by_rip:Vec<(u64,usize)>,
}

impl Checked<'_> {
    pub fn wasm_bytes(&self)->&[u8] {self.plan.wasm_bytes()}
    pub fn entries(&self)->&[u64] {&self.pcs[..self.pcs.len()-1]}
    pub fn entry(&self,rip:u64)->Option<usize> {
        let slot=self.entries_by_rip.binary_search_by_key(&rip,|&(pc,_)|pc).ok()?;
        Some(self.entries_by_rip[slot].1)
    }
}

pub fn verify<'a>(origin:&'a Image,pc:u64,n:usize,candidate:&Artifact)->Result<Checked<'a>,Error> {
    verify_at(origin,pc,n,pc,candidate)
}

pub fn verify_at<'a>(
    origin:&'a Image,lo:u64,n:usize,head:u64,candidate:&Artifact,
)->Result<Checked<'a>,Error> {
    let bytes=origin.executable(lo,n).map_err(Error::Authority)?.bytes();
    let Normalized{source,pcs,count,exits,read_at,read_width,address}=counted_read::normalize(bytes,lo,head)
        .map_err(Error::Translation)?;
    let plan=super::verify(&source,candidate).map_err(Error::Transfer)?;
    for target in std::iter::once(count.target).chain(exits.iter().map(|b|b.target)) {
        if target>=USER_END {return Err(Error::ExitRange{target});}
    }
    let trees=&plan.inspect().trees;
    let full=&trees[BODY].nodes[1];
    let advance=&trees[ADVANCE].nodes[1];
    let insert=&trees[INSERT_LAST].nodes[1];
    // On live lanes a full lap is A x + B reply. Check the exact
    // prepared A and insertion map; A B = 0 makes every older reply
    // irrelevant after one more complete lap, not before it.
    let mut reply=[0u64;DIM];
    for lane in 0..SAMPLE {reply[lane]=full[lane*DIM+SAMPLE];}
    for lane in 0..DIM {
        for column in 0..DIM {
            let i=lane*DIM+column;
            let sample_column=column==SAMPLE && lane<SAMPLE;
            let expected_advance=if sample_column {0} else {full[i]};
            let expected_insert=if sample_column {reply[lane]} else {u64::from(lane==column)};
            for (law,actual,wanted) in [
                (Law::Advance,advance[i],expected_advance),(Law::InsertLast,insert[i],expected_insert),
            ] {
                let coefficient=actual.wrapping_sub(wanted);
                if coefficient!=0 {return Err(Error::Difference{law,lane:i,coefficient});}
            }
        }
        let row=&advance[lane*DIM..(lane+1)*DIM];
        let coefficient=row.iter().zip(reply)
            .fold(0u64,|sum,(&a,b)|sum.wrapping_add(a.wrapping_mul(b)));
        if coefficient!=0 {return Err(Error::Difference{law:Law::Carry,lane,coefficient});}
    }
    let last_effect=reply.iter().any(|&coefficient|coefficient!=0);
    let leaf=|i:usize|&trees[BODY].nodes[trees[BODY].size+i];
    let after=|row:&[u64],m:&Matrix|after_row(row,m,DIM,Algebra::Affine);
    let pull=|mut row:Row,end| {
        for i in (0..end).rev() {row=after(&row,leaf(i));}
        row
    };
    let test=|branch:Branch|->Result<(Row,u64),Error> {
        let unit=|i| {let mut a=vec![0;DIM];a[i]=1;a};
        let (tag,mask)={
            let r=pull(unit(FLAGS_WIDTH),branch.at);
            let tag=r[WORDS];
            if r[..WORDS].iter().any(|&a|a!=0) || (tag&(ADD_FLAG|LOGICAL_FLAG))==(ADD_FLAG|LOGICAL_FLAG) {
                return Err(Error::UnknownFlagShape{pc:pcs[branch.at]});
            }
            let width=Width::from_bits(tag&!(ADD_FLAG|LOGICAL_FLAG))
                .ok_or(Error::UnknownFlagShape{pc:pcs[branch.at]})?;
            (tag,width.mask())
        };
        let mut result=pull(unit(FLAGS_LEFT),branch.at);
        if tag&LOGICAL_FLAG==0 {
            let rhs=pull(unit(FLAGS_RIGHT),branch.at);
            for (a,b) in result.iter_mut().zip(rhs) {
                *a=if tag&ADD_FLAG!=0 {a.wrapping_add(b)} else {a.wrapping_sub(b)};
            }
        }
        Ok((result,mask))
    };
    let (remaining,count_mask)=test(count)?;
    if count_mask!=u64::MAX || remaining[SAMPLE]!=0 {
        return Err(Error::UnknownFlagShape{pc:pcs[count.at]});
    }
    let mut decrement=remaining.clone();
    decrement[WORDS]=decrement[WORDS].wrapping_sub(1);
    same(Law::Count,&after(&remaining,full),&decrement,u64::MAX)?;
    // Pull through FULL, not the erased advance: a previous reply must
    // not change the next test's baseline, even if its other effects
    // legitimately remain visible at a budget boundary.
    let mut checked_exits=Vec::with_capacity(exits.len());
    for branch in exits {
        let (mut observation,mask)=test(branch)?;
        let reply_coefficient=std::mem::take(&mut observation[SAMPLE])&mask;
        if reply_coefficient==0 {
            return Err(Error::Difference{law:Law::ReadValue,lane:SAMPLE,coefficient:0});
        }
        same(Law::Compare,&after(&observation,full),&observation,mask)?;
        checked_exits.push(Exit{branch,observation,mask,reply_coefficient});
    }
    let mut addresses=vec![address];
    for i in (0..read_at).rev() {addresses.push(after(addresses.last().unwrap(),leaf(i)));}
    addresses.reverse();
    for addr in &addresses {
        if addr[SAMPLE]!=0 {
            return Err(Error::Difference{law:Law::AddressReply,lane:SAMPLE,coefficient:addr[SAMPLE]});
        }
    }
    let advance_by=after(&addresses[0],full).into_iter().zip(&addresses[0])
        .map(|(a,&b)|a.wrapping_sub(b)).collect::<Row>();
    if advance_by[SAMPLE]!=0 {
        return Err(Error::Difference{law:Law::AddressReply,lane:SAMPLE,coefficient:advance_by[SAMPLE]});
    }
    same(Law::Stride,&after(&advance_by,full),&advance_by,u64::MAX)?;
    let mut entries_by_rip=pcs[..pcs.len()-1].iter().copied().enumerate()
        .map(|(i,rip)|(rip,i)).collect::<Vec<_>>();
    entries_by_rip.sort_unstable();
    Ok(Checked{origin,plan,pcs,count,exits:checked_exits,read_at,read_width,addresses,advance_by,remaining,
        last_effect,entries_by_rip})
}

fn same(law:Law,actual:&[u64],wanted:&[u64],mask:u64)->Result<(),Error> {
    for (lane,(&a,&b)) in actual.iter().zip(wanted).enumerate() {
        let coefficient=a.wrapping_sub(b)&mask;
        if coefficient!=0 {return Err(Error::Difference{law,lane,coefficient});}
    }
    Ok(())
}
