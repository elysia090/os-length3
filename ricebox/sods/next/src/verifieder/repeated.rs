//! Bind a repeated memory effect and its fixed update projection to the
//! same immutable bytes and actual checked Wasm.
use crate::{
    compiler::{elf::{Image,RangeError},x86::{Meaning,repeated}},
    model::Artifact,
};
use super::{CheckedPlan,VerificationError};

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Error { Authority(RangeError), Translation(repeated::Error), Transfer(VerificationError) }

pub struct Checked<'a> {
    pub(crate) image:&'a Image,
    pub(crate) meaning:Meaning,
    pub(crate) plan:CheckedPlan,
}

impl Checked<'_> {
    pub fn wasm_bytes(&self)->&[u8] {self.plan.wasm_bytes()}
}

pub fn verify<'a>(image:&'a Image,pc:u64,size:usize,candidate:&Artifact)->Result<Checked<'a>,Error> {
    let raw=image.executable(pc,size).map_err(Error::Authority)?;
    let (meaning,source)=repeated::normalize(raw.bytes(),pc).map_err(Error::Translation)?;
    let plan=super::verify(&source,candidate).map_err(Error::Transfer)?;
    Ok(Checked{image,meaning,plan})
}
