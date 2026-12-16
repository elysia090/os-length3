//! Translate an ordered finite read window with an optional trailing store.
use crate::{compiler::{self,CompileError},model::{Algebra,Artifact,Phase,Row,Source,WASM_PAGE}};
use super::{DecodeError,Flags,Value,WORDS_WITH_FLAGS,Width,affine,decode,profile};

pub(crate) const FIRST_REPLY:usize=WORDS_WITH_FLAGS;

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum WindowError { Decode(DecodeError), Compile(CompileError), Effect{pc:u64}, NoReads }

pub(crate) struct SourceRead {
    pub at:usize,
    pub width:Width,
    pub address:Row,
}

#[derive(Clone,Copy)]
pub(crate) struct TrailingStore {
    pub at:usize,
    pub width:Width,
    pub address:usize,
    pub value:usize,
}

pub(crate) struct Normalized {
    pub source:Source,
    pub pcs:Vec<u64>,
    pub reads:Vec<SourceRead>,
    pub store:Option<TrailingStore>,
}

pub fn compile(bytes:&[u8],base:u64)->Result<Artifact,WindowError> {
    compiler::compile(&normalize(bytes,base)?.source).map_err(WindowError::Compile)
}

pub(crate) fn normalize(bytes:&[u8],base:u64)->Result<Normalized,WindowError> {
    let end=profile::scope_end(base,bytes.len()).map_err(WindowError::Decode)?;
    let mut parser=decode::Reader::new(bytes,base);
    let mut semantics=Vec::new();
    let mut num_reads=0usize;
    let mut trailing=None;
    while let Some(m)=parser.read().map_err(WindowError::Decode)? {
        let mut quiet=m;
        quiet.load=None;quiet.store=None;
        if trailing.is_some() || !quiet.is_quiet() {
            return Err(WindowError::Effect{pc:m.pc});
        }
        if let Some(store)=m.store {
            if m.load.is_some() || m.writes!=[None,None] || m.flags!=Flags::Preserve {
                return Err(WindowError::Effect{pc:m.pc});
            }
            let address=FIRST_REPLY+num_reads;
            trailing=Some(TrailingStore{at:semantics.len(),width:store.width,address,value:address+1});
        }
        if m.load.is_some() {num_reads+=1;}
        semantics.push(m);
    }
    if num_reads==0 {return Err(WindowError::NoReads);}
    let extras=num_reads.checked_add(if trailing.is_some(){2}else{0})
        .ok_or(WindowError::Compile(CompileError::Workspace))?;
    let words=FIRST_REPLY.checked_add(extras).ok_or(WindowError::Compile(CompileError::Workspace))?;
    let d=words.checked_add(1).ok_or(WindowError::Compile(CompileError::Workspace))?;
    if d.checked_add(2).and_then(|n|d.checked_mul(n)).and_then(|n|n.checked_mul(8)).is_none_or(|m|m>WASM_PAGE) {
        return Err(WindowError::Compile(CompileError::Workspace));
    }
    let mut reads=Vec::with_capacity(num_reads);
    let mut pcs=Vec::with_capacity(semantics.len()+1);
    let mut cells=Vec::with_capacity(semantics.len());
    for (at,mut m) in semantics.into_iter().enumerate() {
        pcs.push(m.pc);
        let cell=if let Some(load)=m.load {
            // The owner zero-extends its reply. A partial destination
            // merge needs a different view, not this proof.
            if m.flags!=Flags::Preserve {
                return Err(WindowError::Effect{pc:m.pc});
            }
            let [Some(w),None]=&mut m.writes else {return Err(WindowError::Effect{pc:m.pc});};
            if w.value!=Value::Loaded||!matches!(w.width,Width::Dword|Width::Qword)
                ||load.width.bits()>w.width.bits() {
                return Err(WindowError::Effect{pc:m.pc});
            }
            w.width=Width::Qword;
            let slot=FIRST_REPLY+reads.len();
            reads.push(SourceRead{at,width:load.width,address:affine::address(words,load.address,m.next_rip)});
            affine::lower_sample(m,words,slot)
        } else if let Some(store)=trailing.filter(|s|s.at==at) {
            affine::trailing_store(m,words,[store.address,store.value])
        } else {affine::lower(m,words,Algebra::Affine)};
        cells.push(cell.map_err(WindowError::Decode)?);
    }
    pcs.push(end);
    Ok(Normalized{source:Source{words,algebra:Algebra::Affine,phases:vec![Phase{next:None,cells}]},pcs,reads,store:trailing})
}
