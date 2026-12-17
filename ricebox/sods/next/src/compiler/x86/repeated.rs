//! A repeated store has one architectural retirement. Its successfully
//! written element count is an owner reply, not a guest loop evaluation.
use crate::{compiler::{self,CompileError},model::{Algebra,Artifact,Cell,Phase,Source}};
use super::{DecodeError,Flags,Flow,Meaning,SystemEffect,WORDS};

pub(crate) const COUNT:usize=WORDS;
pub(crate) const DELTA:usize=WORDS+1;
pub(crate) const CARRIER:usize=WORDS+2;

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Error { Decode(DecodeError), Shape, Compile(CompileError) }

pub fn compile(bytes:&[u8],pc:u64)->Result<Artifact,Error> {
    let (_,source)=normalize(bytes,pc)?;
    compiler::compile(&source).map_err(Error::Compile)
}

pub(crate) fn normalize(bytes:&[u8],pc:u64)->Result<(Meaning,Source),Error> {
    let m=super::meaning(bytes,pc).map_err(Error::Decode)?;
    let Some(SystemEffect::RepeatedStore{first,count,width,..})=m.system else {return Err(Error::Shape);};
    if m.next_rip-pc!=bytes.len() as u64 || m.writes!=[None,None] || m.flags!=Flags::Preserve
        || m.load.is_some() || m.store.is_some() || m.flow!=Flow::Continue
        || !matches!(width.get(),1|2|4|8) || first==count
    {return Err(Error::Shape);}
    let d=CARRIER+1;
    let algebra=Algebra::Affine;
    let mut complete=compiler::identity(d,&algebra);
    complete[first.index()*d+DELTA]=1;
    complete[count.index()*d+COUNT]=u64::MAX;
    Ok((m,Source{words:CARRIER,algebra,phases:vec![
        Phase{next:None,cells:vec![Cell::Transfer{matrix:complete}]}
    ]}))
}
