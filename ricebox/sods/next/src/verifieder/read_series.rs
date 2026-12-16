//! Prove a candidate data schedule from the checked, normalized source—not
//! from a mnemonic pattern, a predicted memory value, or an untrusted row.
use crate::{
    compiler::{
        elf::{Image,RangeError,USER_END},
        x86::{Condition,FLAGS_LEFT,FLAGS_WIDTH,LOGICAL_FLAG,read_series::{
            ADVANCE,BODY,CompileSeriesError,DIMENSION,INSERT_LAST,Normalized,SAMPLE,normalize,
        }},
    },
    model::{Algebra,Artifact,Row},
};

use super::{CheckedPlan,VerificationError};

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum SeriesError {
    Authority(RangeError),
    Translation(CompileSeriesError),
    Transfer(VerificationError),
    /// The declared words are affine; these coefficient witnesses exclude
    /// this chosen representation, not all possible acceleration.
    AddressDependsOnState{lane:usize,coefficient:u64},
    AddressDependsOnReply{coefficient:u64},
    LastReadEscapes{lane:usize,coefficient:u64},
    StopDoesNotObserveRead,
    Stride(u64),
    Auxiliary,
}

/// Bound to one immutable executable image. Data is deliberately not
/// cached: each funded call queries the same live memory owner.
pub struct Checked<'a> {
    pub(crate) image:&'a Image,
    pub(crate) plan:CheckedPlan,
    pub(crate) pcs:Vec<u64>,
    pub(crate) address:Row,
    pub(crate) condition:Condition,
    pub(crate) zero_stops:bool,
    pub(crate) stride:u64,
}

impl Checked<'_> {
    pub fn wasm_bytes(&self)->&[u8] {self.plan.wasm_bytes()}
    pub fn entries(&self)->&[u64] { &self.pcs[..self.pcs.len()-1] }
    pub fn stride(&self)->u64 {self.stride}
}

pub fn verify<'a>(image:&'a Image, pc:u64, n:usize, candidate:&Artifact)->Result<Checked<'a>,SeriesError> {
    let bytes=image.executable(pc,n).map_err(SeriesError::Authority)?.bytes();
    let Normalized{source,pcs,address,condition,zero_stops}=normalize(bytes,pc)
        .map_err(SeriesError::Translation)?;
    let plan=super::verify(&source,candidate).map_err(SeriesError::Transfer)?;
    let trees=&plan.inspect().trees;
    let full=&trees[BODY].nodes[1];
    let advance=&trees[ADVANCE].nodes[1];
    let insert=&trees[INSERT_LAST].nodes[1];
    let row=|i|i*DIMENSION;
    let truth=|comparison:&[u64],slot,constant| {
        comparison.iter().enumerate().all(|(i,&a)|a==if i==slot {constant} else {0})
    };
    if !truth(&full[row(FLAGS_LEFT)..row(FLAGS_LEFT+1)],SAMPLE,1)
        || !truth(&full[row(FLAGS_WIDTH)..row(FLAGS_WIDTH+1)],DIMENSION-1,LOGICAL_FLAG|64) {
        return Err(SeriesError::StopDoesNotObserveRead);
    }
    // The coefficient of the actual word in the current read is the only
    // contribution reintroduced after the zero-input power.
    let mut reply=vec![0;DIMENSION];
    for i in 0..SAMPLE {reply[i]=full[row(i)+SAMPLE];}
    for i in 0..DIMENSION {
        for j in 0..DIMENSION {
            let advance_coefficient=if i<SAMPLE&&j==SAMPLE {0} else {full[row(i)+j]};
            let insert_coefficient=if j==SAMPLE&&i<SAMPLE {reply[i]} else {u64::from(i==j)};
            if advance[row(i)+j]!=advance_coefficient||insert[row(i)+j]!=insert_coefficient {
                return Err(SeriesError::Auxiliary);
            }
        }
        let influence=advance[row(i)..row(i+1)].iter().zip(&reply)
            .fold(0u64,|sum,(&a,&b)|sum.wrapping_add(a.wrapping_mul(b)));
        if influence!=0 {return Err(SeriesError::LastReadEscapes{lane:i,coefficient:influence});}
    }
    let pulled=super::after_row(&address,full,DIMENSION,Algebra::Affine);
    let from_reply=pulled[SAMPLE].wrapping_sub(address[SAMPLE]);
    if from_reply!=0 {return Err(SeriesError::AddressDependsOnReply{coefficient:from_reply});}
    for i in 0..DIMENSION-1 {
        let coefficient=pulled[i].wrapping_sub(address[i]);
        if coefficient!=0 {return Err(SeriesError::AddressDependsOnState{lane:i,coefficient});}
    }
    let stride=pulled[DIMENSION-1].wrapping_sub(address[DIMENSION-1]);
    if !(8..USER_END).contains(&stride)||stride%8!=0 {return Err(SeriesError::Stride(stride));}
    Ok(Checked{image,plan,pcs,address,condition,zero_stops,stride})
}
