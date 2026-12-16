//! Build the same pure transfer for a source-order loop with write effects.
//! This stage identifies effects but does not batched-write any guest memory.
use crate::{
    compiler::{self,CompileError},
    model::{Algebra,Artifact,Phase,Row,Source},
};

use super::{Condition,DecodeError,Flags,Flow,WORDS_WITH_FLAGS,affine,decode,profile};

pub(crate) const WORDS:usize=WORDS_WITH_FLAGS;
pub(crate) const DIMENSION:usize=WORDS+1;

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum CompileSeriesError {
    Decode(DecodeError), Compile(CompileError), NoWrites, Backedge,
    Effect{pc:u64}, StoreValue{pc:u64},
}

pub(crate) struct StoreRow {
    pub at:usize,
    pub width:usize,
    pub address:Row,
    pub value:Row,
}

pub(crate) struct Normalized {
    pub source:Source,
    pub pcs:Vec<u64>,
    pub stores:Vec<StoreRow>,
    pub condition:Condition,
    pub zero_stops:bool,
}

pub fn compile(bytes:&[u8],pc:u64)->Result<Artifact,CompileSeriesError> {
    compiler::compile(&normalize(bytes,pc)?.source).map_err(CompileSeriesError::Compile)
}

pub(crate) fn normalize(bytes:&[u8],pc:u64)->Result<Normalized,CompileSeriesError> {
    let end=profile::scope_end(pc,bytes.len()).map_err(CompileSeriesError::Decode)?;
    let mut reader=decode::Reader::new(bytes,pc);
    let mut pcs=Vec::new();
    let mut cells=Vec::new();
    let mut stores=Vec::new();
    let condition=loop {
        let m=reader.read().map_err(CompileSeriesError::Decode)?.ok_or(CompileSeriesError::Backedge)?;
        if m.load.is_some() {return Err(CompileSeriesError::Effect{pc:m.pc});}
        let at=pcs.len();
        pcs.push(m.pc);
        if let Some(s)=m.store {
            if m.flow!=Flow::Continue || m.system.is_some() {return Err(CompileSeriesError::Effect{pc:m.pc});}
            stores.push(StoreRow {
                at,width:(s.width.bits()/8) as usize,
                address:affine::address(WORDS,s.address,m.next_rip),
                value:affine::scalar(WORDS,s.value,m.next_rip)
                    .ok_or(CompileSeriesError::StoreValue{pc:m.pc})?,
            });
        }
        // A data write does not supply any input to the register transfer.
        cells.push(affine::lower(m,WORDS,Algebra::Affine).map_err(CompileSeriesError::Decode)?);
        match m.flow {
            Flow::Continue=>(),
            Flow::Conditional{target,condition} if target==pc&&m.next_rip==end
                &&m.store.is_none()&&m.flags==Flags::Preserve&&m.writes==[None,None]=>{
                pcs.push(end);
                break condition;
            }
            _=>return Err(CompileSeriesError::Backedge),
        }
    };
    if stores.is_empty() {return Err(CompileSeriesError::NoWrites);}
    let zero_stops=condition.zero_stops().ok_or(CompileSeriesError::Backedge)?;
    let source=Source{words:WORDS,algebra:Algebra::Affine,
        phases:vec![Phase{next:Some(0),cells}]};
    Ok(Normalized{source,pcs,stores,condition,zero_stops})
}
