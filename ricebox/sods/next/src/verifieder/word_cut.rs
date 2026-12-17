//! Bind a candidate's exact Wasm word graph to its authorized x86 window.
use crate::{
    compiler::{
        elf::{Image,RangeError},
        x86::{word_cut::{self,Limits},WORDS,WORDS_WITH_FLAGS,XMM_WORDS},
    },
    execution::wasm::word::WordModule,
    model::circuit::Term,
};

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Error {
    Authority(RangeError),
    Source(word_cut::Error),
    Wasm,
    Difference{interval:usize},
    OutsideBankCopy{interval:usize},
}

/// No public constructor: the owner, exact boundaries, and prepared
/// program must match the authenticated bytes in one verification.
#[derive(Debug)]
pub struct Checked<'a> {
    pub(crate) origin:&'a Image,
    pub(crate) pcs:Vec<u64>,
    pub(crate) module:WordModule,
    pub(crate) first_xmm:Vec<usize>,
    pub(crate) first_undefined_flags:Option<u64>,
    pub(crate) terms:usize,
    // For each output lane, retain the exact opaque source if it is
    // a direct XMM copy. Everything else is scalar-known.
    pub(crate) xmm_copies:Option<Vec<[Option<u8>;XMM_WORDS]>>,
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
    let bank=if source.has_xmm {XMM_WORDS} else {0};
    let module=WordModule::load(candidate,source.spans.len(),WORDS+bank,WORDS_WITH_FLAGS+bank,limits.terms)
        .map_err(|_|Error::Wasm)?;
    let mut xmm_copies=source.has_xmm.then(Vec::new);
    for (interval,(parsed,derived)) in module.spans().iter().zip(&source.spans).enumerate() {
        if parsed!=derived {return Err(Error::Difference{interval});}
        if let Some(copies)=xmm_copies.as_mut() {
            // There is no assumed value for an opaque XMM lane. It can
            // reach only a direct copy output in this declared carrier.
            let mut opaque=Vec::with_capacity(parsed.terms.len());
            for &term in &parsed.terms {
                opaque.push(match term {
                    Term::Input(i)=>i as usize>=WORDS,
                    Term::Constant(_)=>false,
                    Term::Binary(_,a,b)=>opaque[a as usize]||opaque[b as usize],
                });
            }
            let mut output=[None;XMM_WORDS];
            for (i,&root) in parsed.outputs.iter().enumerate() {
                if opaque[root as usize] {
                    let (true,Term::Input(slot))=(i>=WORDS_WITH_FLAGS,parsed.terms[root as usize])
                        else {return Err(Error::OutsideBankCopy{interval});};
                    output[i-WORDS_WITH_FLAGS]=Some((slot-WORDS as u32) as u8);
                }
            }
            copies.push(output);
        }
    }
    Ok(Checked{origin:image,pcs:source.pcs,module,first_xmm:source.first_xmm,
        first_undefined_flags:source.first_undefined_flags,terms:source.terms,xmm_copies,code:candidate.into()})
}
