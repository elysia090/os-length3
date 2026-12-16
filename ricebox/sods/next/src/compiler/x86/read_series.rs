//! Candidate for a cyclic source with one data demand at the entry. The
//! existence and independence of its address series are verified separately.
use crate::{
    compiler::{self,CompileError},
    model::{Algebra,Artifact,Cell,Matrix,Phase,Row,Source},
};

use super::{Condition,DecodeError,Flags,Flow,WORDS_WITH_FLAGS,Width,affine,decode,profile};

pub(crate) const SAMPLE:usize=WORDS_WITH_FLAGS;
pub(crate) const WORDS:usize=SAMPLE+1;
pub(crate) const DIMENSION:usize=WORDS+1;
pub(crate) const BODY:usize=0;
pub(crate) const ADVANCE:usize=1;
pub(crate) const INSERT_LAST:usize=2;

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum CompileSeriesError {
    Decode(DecodeError),
    EntryRead,
    ExtraEffect{pc:u64},
    Backedge,
    Compile(CompileError),
}

pub(crate) struct Normalized {
    pub source:Source,
    pub pcs:Vec<u64>,
    pub address:Row,
    pub condition:Condition,
    pub zero_stops:bool,
}

pub fn compile(bytes:&[u8],base:u64)->Result<Artifact,CompileSeriesError> {
    let normalized=normalize(bytes,base)?;
    compiler::compile(&normalized.source).map_err(CompileSeriesError::Compile)
}

pub(crate) fn normalize(bytes:&[u8],base:u64)->Result<Normalized,CompileSeriesError> {
    let end=profile::scope_end(base,bytes.len()).map_err(CompileSeriesError::Decode)?;
    let mut dec=decode::Reader::new(bytes,base);
    let first=dec.read().map_err(CompileSeriesError::Decode)?.ok_or(CompileSeriesError::EntryRead)?;
    let load=first.load.filter(|l|l.width==Width::Qword).ok_or(CompileSeriesError::EntryRead)?;
    if first.flow!=Flow::Continue || first.store.is_some() || first.flags!=Flags::Preserve || first.system.is_some() {
        return Err(CompileSeriesError::EntryRead);
    }
    let address=affine::address(WORDS,load.address,first.next_rip);
    let mut pcs=vec![base];
    let mut cells=vec![affine::lower_sample(first,WORDS,SAMPLE).map_err(CompileSeriesError::Decode)?];
    let condition=loop {
        let m=dec.read().map_err(CompileSeriesError::Decode)?.ok_or(CompileSeriesError::Backedge)?;
        pcs.push(m.pc);
        if m.is_quiet() {
            cells.push(affine::lower(m,WORDS,Algebra::Affine).map_err(CompileSeriesError::Decode)?);
            continue;
        }
        let Flow::Conditional{target,condition}=m.flow else {
            return Err(CompileSeriesError::ExtraEffect{pc:m.pc});
        };
        if m.load.is_some() || m.store.is_some() || m.flags!=Flags::Preserve || m.writes!=[None,None] || m.system.is_some() {
            return Err(CompileSeriesError::ExtraEffect{pc:m.pc});
        }
        if target!=base || m.next_rip!=end {return Err(CompileSeriesError::Backedge);}
        // For data transfer only; control retirement is verified separately.
        cells.push(affine::lower(m,WORDS,Algebra::Affine).map_err(CompileSeriesError::Decode)?);
        pcs.push(end);
        break condition;
    };
    let zero_stops=condition.zero_stops().ok_or(CompileSeriesError::Backedge)?;
    let algebra=Algebra::Affine;
    let id=compiler::identity(DIMENSION,&algebra);
    let tree=compiler::tree(&cells,&id,DIMENSION,&algebra).map_err(CompileSeriesError::Compile)?;
    let (advance,insert)=derive_auxiliary(&tree.nodes[1],id);
    let source=Source{words:WORDS,algebra,phases:vec![
        Phase{next:None,cells},
        Phase{next:Some(ADVANCE),cells:vec![Cell::Transfer{matrix:advance}]},
        Phase{next:None,cells:vec![Cell::Transfer{matrix:insert}]},
    ]};
    Ok(Normalized{source,pcs,address,condition,zero_stops})
}

fn derive_auxiliary(full:&Matrix,id:Matrix)->(Matrix,Matrix) {
    let mut advance=full.clone();
    let mut insert=id;
    for row in 0..SAMPLE {
        let col=row*DIMENSION+SAMPLE;
        insert[col]=std::mem::take(&mut advance[col]);
    }
    (advance,insert)
}
