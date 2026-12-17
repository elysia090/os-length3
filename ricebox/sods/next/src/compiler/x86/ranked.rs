//! Normalize a pure single-header recurrence from its owned bytes. The
//! zero observation comes from semantic flag provenance, not opcode names.
use crate::{compiler::{self,CompileError},model::{Algebra,Artifact,Cell,Phase,Row,Source}};
use super::{Arithmetic,DecodeError,FLAGS_LEFT,FLAGS_RIGHT,Flags,Meaning,WORDS_WITH_FLAGS,affine,decode,profile,word_cut::Limits};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Error {
    Decode(DecodeError),
    Closure,
    MissingProducer,
    Capacity,
    Compile(CompileError),
}

pub(crate) struct Derived {
    pub(crate) source:Source,
    /// Last position is the not-yet-fetched real fall-through.
    pub(crate) pcs:Vec<u64>,
}

/// A miss returns to the same verified entry. True ZF closes the scope.
pub(crate) fn backedge(base:u64,m:Meaning)->bool {
    m.pure_condition().is_some_and(|(target,c)|target==base && c.zero_stops()==Some(true))
}

fn zero_row(flags:Flags)->Option<Row> {
    let (width,subtract,has_right)=match flags {
        Flags::Arithmetic{op,width,..}=>(width,op==Arithmetic::Subtract,true),
        Flags::Logic{width,..}=>(width,false,false),
        Flags::Preserve=>return None,
    };
    let scale=1u64<<(64-width.bits());
    let mut row=vec![0;WORDS_WITH_FLAGS+1];
    row[FLAGS_LEFT]=scale;
    if has_right {row[FLAGS_RIGHT]=if subtract {scale.wrapping_neg()} else {scale};}
    Some(row)
}

pub(crate) fn candidate(bytes:&[u8],base:u64,limits:Limits)->Result<Artifact,Error> {
    let source=derive(bytes,base,limits)?;
    compiler::compile(&source.source).map_err(Error::Compile)
}

pub(crate) fn derive(bytes:&[u8],base:u64,limits:Limits)->Result<Derived,Error> {
    let end=profile::scope_end(base,bytes.len()).map_err(Error::Decode)?;
    if end>=1<<47 {return Err(Error::Closure);}
    let mut reader=decode::Reader::new(bytes,base);
    let (mut cells,mut pcs)=(Vec::new(),Vec::new());
    let (mut producer,mut coefficients)=(Flags::Preserve,0usize);
    let algebra=Algebra::Affine;
    while let Some(m)=reader.read().map_err(Error::Decode)? {
        if cells.len()>=limits.spans {return Err(Error::Capacity);}
        pcs.push(m.pc);
        let cell=if m.is_quiet() {
            if m.flags!=Flags::Preserve {producer=m.flags;}
            affine::lower(m,WORDS_WITH_FLAGS,algebra).map_err(Error::Decode)?
        } else if !cells.is_empty() && backedge(base,m) && m.next_rip==end {
            // This is the same snapshot published at an architectural cut.
            // The last writer's prestate, not the current GPRs, supplies it.
            Cell::CloseWhen{when:zero_row(producer).ok_or(Error::MissingProducer)?}
        } else {return Err(Error::Closure);};
        let count=match &cell {
            Cell::Transfer{matrix}=>matrix.len(),
            Cell::Write{row,..}|Cell::CloseWhen{when:row}=>row.len(),
            _=>unreachable!("pure ranked source"),
        };
        coefficients=coefficients.checked_add(count).filter(|&n|n<=limits.terms).ok_or(Error::Capacity)?;
        cells.push(cell);
    }
    if !matches!(cells.last(),Some(Cell::CloseWhen{..})) {return Err(Error::Closure);}
    let source=Source{words:WORDS_WITH_FLAGS,algebra,phases:vec![Phase{next:Some(0),cells}]};
    pcs.push(end);
    Ok(Derived{source,pcs})
}
