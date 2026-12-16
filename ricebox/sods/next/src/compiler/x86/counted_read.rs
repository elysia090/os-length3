//! Walk the normalized repeat path, keeping its ordered side exits.
//! Exit laws, reply erasure and rank restoration are verified separately.
use crate::{
    compiler::{self,CompileError},
    model::{Algebra,Artifact,Cell,Phase,Row,Source},
};

use super::{
    Condition,DecodeError,Flags,Flow,Value,Width,WORDS_WITH_FLAGS,affine,decode,profile,
};

pub(crate) const SAMPLE:usize=WORDS_WITH_FLAGS;
pub(crate) const WORDS:usize=SAMPLE+1;
pub(crate) const DIM:usize=WORDS+1;
pub(crate) const BODY:usize=0;
pub(crate) const ADVANCE:usize=1;
pub(crate) const INSERT_LAST:usize=2;

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Error {
    Decode(DecodeError), Compile(CompileError), Shape{pc:u64},
}

#[derive(Clone,Copy,Debug)]
pub(crate) struct Branch {
    pub at:usize,
    pub target:u64,
    pub condition:Condition,
    pub exit_when_taken:bool,
}
impl Branch {
    pub(crate) fn exits(self,rflags:u64)->bool {
        self.condition.holds(rflags)==self.exit_when_taken
    }
}

pub(crate) struct Normalized {
    pub source:Source,
    pub pcs:Vec<u64>,
    pub count:Branch,
    pub exits:Vec<Branch>,
    pub read_at:usize,
    pub read_width:Width,
    pub address:Row,
}

pub fn compile(bytes:&[u8],head:u64)->Result<Artifact,Error> {
    compile_at(bytes,head,head)
}

pub fn compile_at(bytes:&[u8],lo:u64,head:u64)->Result<Artifact,Error> {
    compiler::compile(&normalize(bytes,lo,head)?.source).map_err(Error::Compile)
}

pub(crate) fn normalize(bytes:&[u8],lo:u64,head:u64)->Result<Normalized,Error> {
    let end=profile::scope_end(lo,bytes.len()).map_err(Error::Decode)?;
    let mut reader=decode::Reader::new(bytes,lo);
    let mut code=Vec::new();
    while let Some(m)=reader.read().map_err(Error::Decode)? {code.push(m);}
    let internal=|pc| (lo..end).contains(&pc);
    let lookup=|pc|code.binary_search_by_key(&pc,|m|m.pc).ok().map(|i|(i,code[i]));
    let mut seen=vec![false;code.len()];
    let mut pcs=Vec::new();
    let mut cells=Vec::new();
    let mut branches=Vec::new();
    let mut read=None;
    let mut pc=head;
    loop {
        let (index,mut m)=lookup(pc).ok_or(Error::Shape{pc})?;
        if std::mem::replace(&mut seen[index],true) || m.store.is_some() || m.system.is_some() {
            return Err(Error::Shape{pc});
        }
        let at=cells.len();
        pcs.push(pc);
        let cell=if let Some(load)=m.load {
            if read.is_some() || m.flow!=Flow::Continue {return Err(Error::Shape{pc});}
            // A pure owner load already produces the zero-extended reply.
            // Do not widen actual byte/word merges or narrow arithmetic.
            if m.flags==Flags::Preserve
                && let [Some(w),None]=&mut m.writes
                && w.value==Value::Loaded && matches!(w.width,Width::Dword|Width::Qword)
                && load.width.bits()<=w.width.bits()
            {w.width=Width::Qword;}
            read=Some((at,load.width,affine::address(WORDS,load.address,m.next_rip)));
            affine::lower_sample(m,WORDS,SAMPLE)
        } else {
            if m.flow!=Flow::Continue && (m.flags!=Flags::Preserve || m.writes!=[None,None]) {
                return Err(Error::Shape{pc});
            }
            // Control retirement is an identity in the data transfer.
            affine::lower(m,WORDS,Algebra::Affine)
        };
        cells.push(cell.map_err(Error::Decode)?);
        let next=match m.flow {
            Flow::Continue=>m.next_rip,
            Flow::Direct(target) if internal(target)=>target,
            Flow::Conditional{target,condition} if condition.zero_stops().is_some()=>{
                match (internal(target),internal(m.next_rip)) {
                    (true,false)=>{
                        branches.push(Branch{at,target:m.next_rip,condition,exit_when_taken:false});
                        target
                    }
                    (false,true)=>{
                        branches.push(Branch{at,target,condition,exit_when_taken:true});
                        m.next_rip
                    }
                    _=>return Err(Error::Shape{pc}),
                }
            }
            _=>return Err(Error::Shape{pc}),
        };
        if next==head {break;}
        pc=next;
    }
    pcs.push(head);
    let Some((&count,exits))=branches.split_first() else {return Err(Error::Shape{pc:head});};
    let (read_at,read_width,address)=read.ok_or(Error::Shape{pc:head})?;
    if exits.is_empty() || count.at>=read_at || exits.iter().any(|b|b.at<=read_at) || !count.exits(1<<6) {
        return Err(Error::Shape{pc:head});
    }
    let algebra=Algebra::Affine;
    let identity=compiler::identity(DIM,&algebra);
    let tree=compiler::tree(&cells,&identity,DIM,&algebra).map_err(Error::Compile)?;
    let (advance,insert)=affine::split_reply(&tree.nodes[1],identity,DIM,SAMPLE);
    let source=Source{words:WORDS,algebra,phases:vec![
        Phase{next:None,cells},
        Phase{next:Some(ADVANCE),cells:vec![Cell::Transfer{matrix:advance}]},
        Phase{next:None,cells:vec![Cell::Transfer{matrix:insert}]},
    ]};
    Ok(Normalized{source,pcs,count,exits:exits.to_vec(),read_at,read_width,address})
}
