//! Seal a first observable control/store effect to its actual executable bytes.
use crate::{
    compiler::{elf::{Image,RangeError},x86::{self,DecodeError,Flags,Flow,Meaning}},
    model::Artifact,
};
use super::{CheckedPlan,VerificationError};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrontierError {
    Authority(RangeError),
    Translation(DecodeError),
    Candidate,
    OutsideControlledEffect,
    Transfer(VerificationError),
}

/// This capability owns no mutable guest state. Its image witness must
/// match the memory owner before evaluating a funded effect.
pub struct Checked<'a> {
    image:&'a Image,
    meaning:Meaning,
    plan:CheckedPlan,
}

impl<'a> Checked<'a> {
    pub(crate) fn parts(&self)->(&'a Image,Meaning,CheckedPlan) {
        (self.image,self.meaning,self.plan.clone())
    }
    pub fn meaning(&self)->Meaning {self.meaning}
    pub fn wasm_bytes(&self)->&[u8] {self.plan.wasm_bytes()}
}

pub fn verify<'a>(
    image:&'a Image,pc:u64,length:usize,claim:Meaning,candidate:&Artifact,
)->Result<Checked<'a>,FrontierError> {
    let bytes=image.executable(pc,length).map_err(FrontierError::Authority)?.bytes();
    let m=x86::meaning(bytes,pc).map_err(FrontierError::Translation)?;
    if m!=claim || m.next_rip-pc!=length as u64 {return Err(FrontierError::Candidate);}
    if m.is_quiet() || m.flags!=Flags::Preserve || matches!(m.flow,Flow::Direct(t) if t>=1<<47)
        || matches!(m.flow,Flow::Return { .. })
    {
        return Err(FrontierError::OutsideControlledEffect);
    }
    let source=x86::frontier_source(m).map_err(FrontierError::Translation)?;
    let plan=super::verify(&source,candidate).map_err(FrontierError::Transfer)?;
    Ok(Checked {image,meaning:m,plan})
}
