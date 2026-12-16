//! Normalize one counted read loop with two external branch outcomes.
//! Its address law, count law and read-dependent stop are not guessed here.
use crate::{
    compiler::{self,CompileError},
    model::{Algebra,Artifact,Cell,Phase,Row,Source},
};

use super::{
    Condition,DecodeError,Flags,Flow,Width,WORDS_WITH_FLAGS,affine,decode,profile,
};

pub(crate) const SAMPLE:usize=WORDS_WITH_FLAGS;
pub(crate) const WORDS:usize=SAMPLE+1;
pub(crate) const DIM:usize=WORDS+1;
pub(crate) const BODY:usize=0;
pub(crate) const ADVANCE:usize=1;

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Error {
    Decode(DecodeError), Compile(CompileError), Shape{pc:u64},
}

#[derive(Clone,Copy,Debug)]
pub(crate) struct Branch {
    pub at:usize,
    pub target:u64,
    pub condition:Condition,
}

pub(crate) struct Normalized {
    pub source:Source,
    pub pcs:Vec<u64>,
    pub count:Branch,
    pub hit:Branch,
    pub read_at:usize,
    pub read_width:Width,
    pub address:Row,
}

pub fn compile(bytes:&[u8],head:u64)->Result<Artifact,Error> {
    compiler::compile(&normalize(bytes,head)?.source).map_err(Error::Compile)
}

pub(crate) fn normalize(bytes:&[u8],head:u64)->Result<Normalized,Error> {
    let end=profile::scope_end(head,bytes.len()).map_err(Error::Decode)?;
    let mut reader=decode::Reader::new(bytes,head);
    let mut pcs=Vec::new();
    let mut cells=Vec::new();
    let mut branches=Vec::new();
    let mut read=None;
    let mut backedge=false;
    while let Some(m)=reader.read().map_err(Error::Decode)? {
        let at=pcs.len();
        pcs.push(m.pc);
        if m.store.is_some() || m.system.is_some() || backedge {
            return Err(Error::Shape{pc:m.pc});
        }
        let cell=if let Some(load)=m.load {
            if read.is_some() || m.flow!=Flow::Continue {return Err(Error::Shape{pc:m.pc});}
            read=Some((at,load.width,affine::address(WORDS,load.address,m.next_rip)));
            affine::lower_sample(m,WORDS,SAMPLE)
        } else {
            if m.flow!=Flow::Continue {
                if m.flags!=Flags::Preserve || m.writes!=[None,None] {return Err(Error::Shape{pc:m.pc});}
                match m.flow {
                    Flow::Conditional{target,condition} if (target<head||target>=end)
                        && condition.zero_stops().is_some() && branches.len()<2 =>
                        branches.push(Branch{at,target,condition}),
                    Flow::Direct(target) if target==head && m.next_rip==end=>backedge=true,
                    _=>return Err(Error::Shape{pc:m.pc}),
                }
            }
            // Control retirement is represented by an identity here.
            // The checked funded controller separately chooses the successor.
            affine::lower(m,WORDS,Algebra::Affine)
        };
        cells.push(cell.map_err(Error::Decode)?);
    }
    pcs.push(end);
    let [count,hit]:[Branch;2]=branches.try_into().map_err(|_|Error::Shape{pc:head})?;
    let (read_at,read_width,address)=read.ok_or(Error::Shape{pc:head})?;
    if !backedge || !(count.at<read_at && read_at<hit.at) || count.condition.zero_stops()!=Some(false) {
        return Err(Error::Shape{pc:head});
    }
    let algebra=Algebra::Affine;
    let identity=compiler::identity(DIM,&algebra);
    let tree=compiler::tree(&cells,&identity,DIM,&algebra).map_err(Error::Compile)?;
    let advance=tree.nodes[1].clone();
    let source=Source{words:WORDS,algebra,phases:vec![
        Phase{next:None,cells},
        Phase{next:Some(ADVANCE),cells:vec![Cell::Transfer{matrix:advance}]},
    ]};
    Ok(Normalized{source,pcs,count,hit,read_at,read_width,address})
}
