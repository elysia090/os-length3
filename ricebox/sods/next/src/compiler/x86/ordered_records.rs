//! Pull a fixed-width record schedule out of the shared x86 meanings.
//! The typed operations describe the conditions, replies and side effects;
//! no format, absolute address or opcode selects this representation.
use crate::{
    compiler::{self,CompileError},
    model::{Algebra,Artifact,Cell,Matrix,Phase,Row,Source},
};

use super::{
    ADD_FLAG,DecodeError,FLAGS_LEFT,FLAGS_RIGHT,FLAGS_WIDTH,Flags,Flow,LOGICAL_FLAG,
    Logic,Meaning,Operand,Value,Width,WORDS_WITH_FLAGS,affine,decode,profile,
};

pub(crate) const KEY:usize=WORDS_WITH_FLAGS;
pub(crate) const REPLIES:usize=3;
pub(crate) const FILTERED:usize=KEY+REPLIES;
pub(crate) const WORDS:usize=FILTERED+1;
pub(crate) const DIM:usize=WORDS+1;
pub(crate) const EMPTY:usize=2;
pub(crate) const POWER:usize=3;

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Error {
    Decode(DecodeError), Compile(CompileError), Shape{pc:u64}, Condition{pc:u64},
    PreparationBound, CoupledLiveLane{lane:usize,input:usize},
}

#[derive(Clone,Debug)]
pub(crate) struct Read { pub at:usize, pub address:Row }
#[derive(Clone,Debug)]
pub(crate) struct Write { pub at:usize, pub address:Row, pub value:Row }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) struct Filter { pub mask:u64 }
#[derive(Clone,Debug,PartialEq,Eq)]
pub(crate) struct Test { pub mask:u64, pub pivot:u64 }

#[derive(Clone,Debug)]
pub(crate) struct Arm {
    pub pcs:Vec<u64>,
    pub cells:Vec<Cell>,
    pub map:Matrix,
    pub reads:Vec<Read>,
    pub write:Option<Write>,
    pub count:Option<Row>,
    pub filter:Option<Filter>,
    pub data:Option<Test>,
}

pub(crate) struct Normalized {
    pub source:Source,
    pub arms:[Arm;3], // mismatch, match, unsigned count zero
    pub update:[[bool;WORDS_WITH_FLAGS];2],
}

pub fn compile(bytes:&[u8],lo:u64,head:u64)->Result<Artifact,Error> {
    compiler::compile(&normalize(bytes,lo,head)?.source).map_err(Error::Compile)
}

pub(crate) fn normalize(bytes:&[u8],lo:u64,head:u64)->Result<Normalized,Error> {
    let end=profile::scope_end(lo,bytes.len()).map_err(Error::Decode)?;
    let mut reader=decode::Reader::new(bytes,lo);
    let mut code=Vec::new();
    while let Some(m)=reader.read().map_err(Error::Decode)? {code.push(m);}
    let lookup=|pc|code.binary_search_by_key(&pc,|m|m.pc).ok().map(|i|code[i]);
    let identity=compiler::identity(DIM,&Algebra::Affine);
    let empty=Arm{pcs:Vec::new(),cells:Vec::new(),map:identity.clone(),reads:Vec::new(),
        write:None,count:None,filter:None,data:None};
    enum Target { Enter, Recur(usize), Done }
    let mut pending=vec![(head,empty,Target::Enter)];
    let mut arms:[Option<Arm>;3]=[None,None,None];
    let mut room=code.len().checked_mul(4).ok_or(Error::PreparationBound)?;
    while let Some((pc,mut path,stage))=pending.pop() {
        if !path.pcs.is_empty() && (pc==head||pc==end) {
            let index=match stage {
                Target::Done if pc==end && path.reads.is_empty() && path.write.is_none()=>EMPTY,
                Target::Recur(i) if pc==head && !path.reads.is_empty()=>i,
                _=>return Err(Error::Shape{pc}),
            };
            path.pcs.push(pc);
            if arms[index].replace(path).is_some() {return Err(Error::Shape{pc});}
            continue;
        }
        room=room.checked_sub(1).ok_or(Error::PreparationBound)?;
        if path.pcs.contains(&pc) {return Err(Error::Shape{pc});}
        let m=lookup(pc).ok_or(Error::Shape{pc})?;
        if m.system.is_some() || !matches!(m.flow,Flow::Continue) && (m.load.is_some()||m.store.is_some()
            ||m.writes!=[None,None]||m.flags!=Flags::Preserve)
        {return Err(Error::Shape{pc});}
        append(&mut path,m,&identity)?;
        match m.flow {
            Flow::Continue=>pending.push((m.next_rip,path,stage)),
            Flow::Direct(to)=>pending.push((to,path,stage)),
            Flow::Conditional{target,condition}=>{
                let invert=condition.zero_stops().ok_or(Error::Condition{pc})?;
                let (observed,width)=zero_observation(&path.map).ok_or(Error::Condition{pc})?;
                if path.count.is_none() && path.reads.is_empty() && path.write.is_none()
                    && !invert && target==end && width==Width::Qword
                {
                    path.count=Some(observed);
                    pending.push((target,path.clone(),Target::Done));
                    pending.push((m.next_rip,path,Target::Enter));
                } else if matches!(stage,Target::Enter) && path.count.is_some()
                    && path.reads.len()==1 && path.write.is_none()
                {
                    let variable=if path.filter.is_some() {FILTERED} else {KEY};
                    let mask=width.mask();
                    if observed[..WORDS].iter().enumerate().any(|(i,&a)|i!=variable&&a&mask!=0) {
                        return Err(Error::Condition{pc});
                    }
                    let pivot=match observed[variable]&mask {
                        1=>observed[WORDS].wrapping_neg()&mask,
                        c if c==mask=>observed[WORDS]&mask,
                        _=>return Err(Error::Condition{pc}),
                    };
                    // Apply the width and any proved pure reply filter
                    // before the equality. Fixed zero bits cannot match a
                    // one in the demanded constant.
                    let mask=mask&path.filter.map_or(u64::MAX,|f|f.mask);
                    if pivot&!mask!=0 {return Err(Error::Condition{pc});}
                    path.data=Some(Test{mask,pivot});
                    pending.push((if invert {m.next_rip} else {target},path.clone(),Target::Recur(1)));
                    pending.push((if invert {target} else {m.next_rip},path,Target::Recur(0)));
                } else {return Err(Error::Condition{pc});}
            }
            Flow::IndirectNear(_)|Flow::Return{..}=>return Err(Error::Shape{pc}),
        }
    }
    let [Some(miss),Some(hit),Some(terminal)]=arms else {return Err(Error::Shape{pc:head});};
    let arms=[miss,hit,terminal];
    let (quiet,update)=partition_carry(&arms,&identity)?;
    let mut phases=arms.iter().map(|arm|Phase{next:None,cells:arm.cells.clone()}).collect::<Vec<_>>();
    phases.push(Phase{next:Some(POWER),cells:vec![Cell::Transfer{matrix:quiet}]});
    Ok(Normalized{source:Source{words:WORDS,algebra:Algebra::Affine,phases},arms,update})
}

fn append(path:&mut Arm, mut m:Meaning,id:&Matrix)->Result<(),Error> {
    let at=path.pcs.len();
    let pc=m.pc;
    let mut slot=None;
    if let Some(load)=m.load {
        if load.width!=Width::Qword||m.flags!=Flags::Preserve||path.write.is_some()
            ||m.store.is_some()||path.reads.len()>=REPLIES||path.count.is_none()
        {return Err(Error::Shape{pc});}
        let address=pull(&affine::address(WORDS,load.address,m.next_rip),&path.map);
        path.reads.push(Read{at,address});
        slot=Some(KEY+path.reads.len()-1);
    }
    if let Some(store)=m.store {
        if store.width!=Width::Qword||m.flow!=Flow::Continue||path.write.is_some()
            ||path.data.is_none()||m.flags!=Flags::Preserve
        {return Err(Error::Shape{pc});}
        let address=pull(&affine::address(WORDS,store.address,m.next_rip),&path.map);
        let value=affine::scalar(WORDS,store.value,m.next_rip).ok_or(Error::Shape{pc})?;
        path.write=Some(Write{at,address,value:pull(&value,&path.map)});
    }
    // Pull a pure AND-constant of the already obtained key into a typed
    // reply coordinate. The width and the exact full write are part of the
    // rule; this does not rewrite arbitrary memory or bit arithmetic.
    if slot.is_none()&&path.filter.is_none()&&path.reads.len()==1&&path.data.is_none()
        && let Some((destination,mask))=pure_filter(m,&path.map)
    {
        m.writes=[Some(super::RegisterWrite{register:destination,width:Width::Qword,value:Value::Loaded}),None];
        let Flags::Logic{width,..}=m.flags else {unreachable!();};
        m.flags=Flags::Logic{width,value:Value::Loaded};
        path.filter=Some(Filter{mask});
        slot=Some(FILTERED);
    }
    let cell=match slot {
        Some(slot)=>affine::lower_sample(m,WORDS,slot),
        None=>affine::lower(m,WORDS,Algebra::Affine),
    }.map_err(Error::Decode)?;
    let leaf=compiler::leaf(&cell,id,DIM,&Algebra::Affine).map_err(Error::Compile)?;
    path.map=compiler::compose(&path.map,&leaf,DIM,&Algebra::Affine);
    path.pcs.push(pc);
    path.cells.push(cell);
    Ok(())
}

fn pure_filter(m:Meaning,mat:&Matrix)->Option<(super::Gpr,u64)> {
    let [Some(write),None]=m.writes else {return None;};
    if !m.is_quiet() || !matches!(write.width,Width::Dword|Width::Qword)
        || m.flags!=(Flags::Logic{width:write.width,value:write.value})
    {return None;}
    let Value::Logic{op:Logic::And,left,right}=write.value else {return None;};
    let (reg,mask)=match (left,right) {
        (Operand::Register(reg),Operand::Immediate(mask))|
        (Operand::Immediate(mask),Operand::Register(reg))=>(reg,mask),
        _=>return None,
    };
    unit(row(mat,reg.index()),KEY).then_some((write.register,mask&write.width.mask()))
}

pub(crate) fn row(m:&Matrix,lane:usize)->&[u64] {&m[lane*DIM..(lane+1)*DIM]}

pub(crate) fn unit(row:&[u64],lane:usize)->bool {
    row.iter().enumerate().all(|(i,&a)|a==u64::from(i==lane))
}

pub(crate) fn pull(v:&[u64],m:&Matrix)->Row {
    let mut w=vec![0u64;DIM];
    for (&a,rr) in v.iter().zip(m.chunks_exact(DIM)).filter(|(a,_)|**a!=0) {
        for (x,&b) in w.iter_mut().zip(rr) {*x=x.wrapping_add(a.wrapping_mul(b));}
    }
    w
}

fn zero_observation(mat:&Matrix)->Option<(Row,Width)> {
    let flags=row(mat,FLAGS_WIDTH);
    if flags[..WORDS].iter().any(|&a|a!=0) {return None;}
    let tag=flags[WORDS];
    let width=Width::from_bits(tag&!(ADD_FLAG|LOGICAL_FLAG))?;
    let mut test=row(mat,FLAGS_LEFT).to_vec();
    if tag&LOGICAL_FLAG==0 {
        for (a,&b) in test.iter_mut().zip(row(mat,FLAGS_RIGHT)) {
            *a=if tag&ADD_FLAG!=0 {a.wrapping_add(b)} else {a.wrapping_sub(b)};
        }
    }
    Some((test,width))
}

fn partition_carry(
    arms:&[Arm;3],identity:&Matrix,
)->Result<(Matrix,[[bool;WORDS_WITH_FLAGS];2]),Error> {
    let mut quiet=identity.clone();
    let recorded:[bool;WORDS_WITH_FLAGS]=std::array::from_fn(|lane|{
        let f=row(&arms[0].map,lane);
        f!=row(&arms[1].map,lane)||f[KEY..WORDS].iter().any(|&a|a!=0)
    });
    let mut update=[[false;WORDS_WITH_FLAGS];2];
    for lane in 0..WORDS_WITH_FLAGS {
        if recorded[lane] {
            for (i,arm) in arms[..2].iter().enumerate() {
                let r=row(&arm.map,lane);
                if unit(r,lane) {continue;}
                reject_prior_data(r,&recorded,lane)?;
                update[i][lane]=true;
            }
        } else {
            let r=row(&arms[0].map,lane);
            reject_prior_data(r,&recorded,lane)?;
            quiet[lane*DIM..(lane+1)*DIM].copy_from_slice(r);
        }
    }
    Ok((quiet,update))
}

fn reject_prior_data(row:&[u64],recorded:&[bool;WORDS_WITH_FLAGS],lane:usize)->Result<(),Error> {
    for (input,(&a,&tracked)) in row.iter().zip(recorded).enumerate() {
        if tracked&&a!=0 {return Err(Error::CoupledLiveLane{lane,input});}
    }
    Ok(())
}
