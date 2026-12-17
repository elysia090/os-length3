//! Build the same pure transfer for a source-order loop with write effects.
//! This stage identifies effects but does not batched-write any guest memory.
use crate::{
    compiler::{self,CompileError,elf::Executable},
    model::{Algebra,Artifact,Phase,Row,Source},
};

use super::{Condition,DecodeError,Flags,Flow,Meaning,WORDS_WITH_FLAGS,affine,decode,profile,word_cut::Limits};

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

pub(crate) fn head_store(m:Meaning)->bool {
    m.store.is_some() && m.load.is_none() && m.system.is_none() && m.flow==Flow::Continue
}

/// Look only for a bounded same-header candidate. The first store was
/// already decoded by ordinary current discovery. This reads code, not
/// data permissions, reserves no pages, and approves no writes.
pub(crate) fn discover_after_head(code:Executable<'_>,head:Meaning,limits:Limits)->(Option<u64>,usize) {
    let from=(head.next_rip-head.pc) as usize;
    let mut reader=decode::Reader::new(&code.bytes()[from..],head.next_rip);
    let (mut cells,mut terms)=(1usize,DIMENSION*DIMENSION+2*DIMENSION);
    let exit=loop {
        if cells>=limits.spans || terms>limits.terms {break None;}
        let Ok(Some(m))=reader.read() else {break None;};
        let prefix=if head_store(m) {(cells+1).checked_mul(2*DIMENSION)} else {Some(0)};
        let Some(next)=prefix.and_then(|n|terms.checked_add(n))
            .and_then(|n|n.checked_add(DIMENSION*DIMENSION)).filter(|&n|n<=limits.terms) else {break None;};
        terms=next;
        if m.is_quiet() || head_store(m) {cells+=1;continue;}
        break m.pure_condition().filter(|(to,c)|*to==code.base() && c.zero_stops().is_some())
            .map(|_|m.next_rip);
    };
    (exit,reader.consumed())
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
