//! Bind a candidate's exact Wasm word graph to its authorized x86 window.
use crate::{
    compiler::{
        elf::{Image,RangeError},
        x86::{word_cut::{self,Limits},WORDS,WORDS_WITH_FLAGS},
    },
    execution::wasm::word::WordModule,
};

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Error {
    Authority(RangeError),
    Source(word_cut::Error),
    Wasm,
    Difference{interval:usize},
}

/// No public constructor: the owner, exact boundaries, and prepared
/// program must match the authenticated bytes in one verification.
#[derive(Debug)]
pub struct Checked<'a> {
    pub(crate) origin:&'a Image,
    pub(crate) pcs:Vec<u64>,
    pub(crate) module:WordModule,
    code:Box<[u8]>,
}

impl Checked<'_> {
    pub fn wasm_bytes(&self)->&[u8] {&self.code}
    pub fn entries(&self)->&[u64] {&self.pcs[..self.pcs.len()-1]}
    pub fn end(&self)->u64 {*self.pcs.last().unwrap()}
}

pub fn verify<'a>(image:&'a Image,pc:u64,n:usize,candidate:&[u8],limits:Limits)->Result<Checked<'a>,Error> {
    let bytes=image.executable(pc,n).map_err(Error::Authority)?.bytes();
    let source=word_cut::derive(bytes,pc,limits).map_err(Error::Source)?;
    let module=WordModule::load(candidate,source.spans.len(),WORDS,WORDS_WITH_FLAGS,limits.terms)
        .map_err(|_|Error::Wasm)?;
    for (interval,(parsed,derived)) in module.spans().iter().zip(&source.spans).enumerate() {
        if parsed!=derived {return Err(Error::Difference{interval});}
    }
    Ok(Checked{origin:image,pcs:source.pcs,module,code:candidate.into()})
}
