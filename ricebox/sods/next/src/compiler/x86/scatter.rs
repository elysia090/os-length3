//! Derive interval-labelled paths from the normalized memory/control
//! meanings. Encodings and loop addresses are not part of the family rule.
use crate::{
    compiler::{self,CompileError},
    model::{Algebra,Artifact,Cell,Matrix,Phase,Row,Source},
};

use super::{Condition,DecodeError,FLAGS_LEFT,FLAGS_RIGHT,FLAGS_WIDTH,Flags,Flow,LOGICAL_FLAG,
    Meaning,WORDS_WITH_FLAGS,Width,affine,decode,profile};

pub(crate) const KEY:usize=WORDS_WITH_FLAGS;
pub(crate) const VALUE:usize=KEY+1;
pub(crate) const WORDS:usize=VALUE+1;
pub(crate) const D:usize=WORDS+1;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) struct Interval {pub low:u64,pub high:u64}

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum ScatterError {
    Decode(DecodeError), Compile(CompileError), InvalidPath {rip:u64},
    UnclosedGuard {rip:u64}, UnsupportedAction {rip:u64}, UnclosedPayload {lane:usize},
    Shape, PreparationBudget,
}

#[derive(Clone)]
pub(crate) struct Read {pub at:usize,pub address:Row,pub width:Width}

#[derive(Clone)]
pub(crate) struct Write {pub at:usize,pub address:Row,pub value:Row}

#[derive(Clone)]
pub(crate) struct Arm {
    pub keys:Interval,
    pub pcs:Vec<u64>,
    pub cells:Vec<Cell>,
    pub words:Matrix,
    pub exit:bool,
    pub key:Option<Read>,
    pub value:Option<Read>,
    pub store:Option<Write>,
}

pub(crate) struct Normalized {
    pub source:Source,
    pub arms:Vec<Arm>,
    pub power:usize,
    pub updates:Vec<Vec<Option<usize>>>,
}

pub fn compile(bytes:&[u8],lo:u64,entry:u64)->Result<Artifact,ScatterError> {
    compiler::compile(&normalize(bytes,lo,entry)?.source).map_err(ScatterError::Compile)
}

pub(crate) fn normalize(bytes:&[u8],lo:u64,entry:u64)->Result<Normalized,ScatterError> {
    let end=profile::scope_end(lo,bytes.len()).map_err(ScatterError::Decode)?;
    let mut dec=decode::Reader::new(bytes,lo);
    let mut code=Vec::new();
    while let Some(m)=dec.read().map_err(ScatterError::Decode)? {code.push(m);}
    let lookup=|pc|code.binary_search_by_key(&pc,|m|m.pc).ok().map(|i|code[i]);
    let a=Algebra::Affine;
    let id=compiler::identity(D,&a);
    let first=Arm{keys:Interval{low:0,high:u64::MAX},pcs:Vec::new(),cells:Vec::new(),
        words:id.clone(),exit:false,key:None,value:None,store:None};
    let mut pending=vec![(entry,first)];
    let mut done=Vec::new();
    // This is a source-size materialization limit, not a guest budget nor
    // a claim of incompressibility. It bounds duplicated path evidence.
    let mut room=code.len().checked_mul(code.len()).ok_or(ScatterError::PreparationBudget)?;
    while let Some((pc,mut path))=pending.pop() {
        if !path.cells.is_empty()&&(pc==entry||pc==end) {
            path.exit=pc==end;
            path.pcs.push(pc);
            if path.key.is_none() {
                return Err(ScatterError::Shape);
            }
            done.push(path);
            continue;
        }
        room=room.checked_sub(1).ok_or(ScatterError::PreparationBudget)?;
        let m=lookup(pc).ok_or(ScatterError::InvalidPath{rip:pc})?;
        if path.pcs.contains(&pc) {return Err(ScatterError::InvalidPath{rip:pc});}
        append(&mut path,m,entry,&id)?;
        match m.flow {
            Flow::Continue=>pending.push((m.next_rip,path)),
            Flow::Direct(to)=>pending.push((to,path)),
            Flow::IndirectNear(_)|Flow::Return { .. }=>return Err(ScatterError::UnsupportedAction{rip:pc}),
            Flow::Conditional{target,condition}=>{
                let pieces=partition(&path,condition).ok_or(ScatterError::UnclosedGuard{rip:pc})?;
                for (keys,taken) in pieces {
                    let mut clone=path.clone();
                    clone.keys=keys;
                    pending.push((if taken {target} else {m.next_rip},clone));
                }
            }
        }
    }
    done.sort_by_key(|arm|arm.keys.low);
    if done.first().is_none_or(|arm|arm.keys.low!=0)
        ||done.last().is_none_or(|arm|arm.key.as_ref().is_none_or(|k|arm.keys.high!=k.width.mask()))
        ||done.windows(2).any(|w|w[0].keys.high.checked_add(1)!=Some(w[1].keys.low))
    {return Err(ScatterError::Shape);}
    let (quiet,updates)=payload(&done,id)?;
    let mut phases=done.iter().map(|arm|Phase{next:None,cells:arm.cells.clone()}).collect::<Vec<_>>();
    let power=phases.len();
    phases.push(Phase{next:Some(power),cells:vec![Cell::Transfer{matrix:quiet}]});
    let source=Source{words:WORDS,algebra:a,phases};
    Ok(Normalized{source,arms:done,power,updates})
}

fn append(path:&mut Arm,mut m:Meaning,entry:u64,id:&Matrix)->Result<(),ScatterError> {
    let pc=m.pc;
    let at=path.cells.len();
    let mut slot=None;
    if let Some(l)=m.load {
        if m.flow!=Flow::Continue||m.store.is_some()||m.flags!=Flags::Preserve {
            return Err(ScatterError::UnsupportedAction{rip:pc});
        }
        let address=pull(&affine::address(WORDS,l.address,m.next_rip),&path.words,D);
        if at==0&&pc==entry {
            if l.width!=Width::Qword {
                let [Some(w),None]=&mut m.writes else {return Err(ScatterError::UnsupportedAction{rip:pc});};
                if w.value!=super::Value::Loaded || !matches!(w.width,Width::Dword|Width::Qword)
                    || l.width.bits()>w.width.bits() {return Err(ScatterError::UnsupportedAction{rip:pc});}
                w.width=Width::Qword;
            }
            path.keys.high=l.width.mask();
            path.key=Some(Read{at,address,width:l.width});slot=Some(KEY);
        } else if l.width==Width::Qword&&path.key.is_some()&&path.value.is_none()&&path.store.is_none() {
            path.value=Some(Read{at,address,width:l.width});slot=Some(VALUE);
        } else {return Err(ScatterError::UnsupportedAction{rip:pc});}
    } else if at==0 {return Err(ScatterError::UnsupportedAction{rip:pc});}
    if let Some(s)=m.store {
        if s.width!=Width::Qword||path.key.is_none()||m.flow!=Flow::Continue||path.store.is_some() {
            return Err(ScatterError::UnsupportedAction{rip:pc});
        }
        let address=pull(&affine::address(WORDS,s.address,m.next_rip),&path.words,D);
        let value=affine::scalar(WORDS,s.value,m.next_rip).ok_or(ScatterError::UnsupportedAction{rip:pc})?;
        let value=pull(&value,&path.words,D);
        path.store=Some(Write{at,address,value});
    }
    let cell=match slot {
        Some(slot)=>affine::lower_sample(m,WORDS,slot),
        None=>affine::lower(m,WORDS,Algebra::Affine),
    }.map_err(ScatterError::Decode)?;
    let leaf=compiler::leaf(&cell,id,D,&Algebra::Affine).map_err(ScatterError::Compile)?;
    path.words=compiler::compose(&path.words,&leaf,D,&Algebra::Affine);
    path.pcs.push(pc);
    path.cells.push(cell);
    Ok(())
}

pub(crate) fn row(m:&Matrix,r:usize)->&[u64] {&m[r*D..(r+1)*D]}

fn pull(input:&[u64],matrix:&Matrix,d:usize)->Row {
    let mut result=vec![0u64;d];
    for (&k,inner) in input.iter().zip(matrix.chunks_exact(d)) {
        if k==0 {continue;}
        for (a,&x) in result.iter_mut().zip(inner) {*a=a.wrapping_add(k.wrapping_mul(x));}
    }
    result
}

pub(crate) fn unit(row:&[u64],at:usize)->bool {
    row.iter().enumerate().all(|(i,&x)|x==u64::from(i==at))
}

fn literal(row:&[u64])->Option<u64> {
    row[..WORDS].iter().all(|&x|x==0).then_some(row[WORDS])
}

fn partition(path:&Arm,condition:Condition)->Option<Vec<(Interval,bool)>> {
    let tag=literal(row(&path.words,FLAGS_WIDTH))?;
    let test=row(&path.words,FLAGS_LEFT);
    let rhs=row(&path.words,FLAGS_RIGHT);
    let width=Width::from_bits(tag&!LOGICAL_FLAG)?;
    if width.bits()<path.key.as_ref()?.width.bits() {return None;}
    let (pivot,reverse,logic)=if tag&LOGICAL_FLAG!=0&&unit(test,KEY) {
        (0,false,true)
    } else if tag&LOGICAL_FLAG==0&&unit(test,KEY) {
        (literal(rhs)?&width.mask(),false,false)
    } else if tag&LOGICAL_FLAG==0&&unit(rhs,KEY) {
        (literal(test)?&width.mask(),true,false)
    } else {return None;};
    let mut bounds=vec![path.keys.low];
    for b in [Some(pivot),pivot.checked_add(1)].into_iter().flatten() {
        if b>path.keys.low&&b<=path.keys.high {bounds.push(b);}
    }
    bounds.sort_unstable();
    bounds.dedup();
    let mut out:Vec<(Interval,bool)>=Vec::new();
    for (i,&low) in bounds.iter().enumerate() {
        let high=bounds.get(i+1).map_or(path.keys.high,|b|b-1);
        let (cf,zf)=if logic {(false,low==0)}
            else {(if reverse {pivot<low} else {low<pivot},low==pivot)};
        let fixed=u64::from(cf)|(u64::from(zf)<<6);
        let first=condition.holds(fixed);
        // All uncertain PF/SF/OF combinations, bounded by the x86 flags
        // predicate's exact declared dependency. This is not a SAT query.
        for k in 0..8u64 {
            if logic&&k&4!=0 {continue;}
            let unknown=((k&1)<<2)|((k&2)<<6)|((k&4)<<9);
            if condition.holds(fixed|unknown)!=first {return None;}
        }
        if let Some((previous,taken))=out.last_mut()
            && *taken==first && previous.high.checked_add(1)==Some(low)
        {previous.high=high;}
        else {out.push((Interval{low,high},first));}
    }
    Some(out)
}

fn payload(arms:&[Arm],identity:Matrix)->Result<(Matrix,Vec<Vec<Option<usize>>>),ScatterError> {
    let mut powers=identity;
    let mut updates=vec![vec![None;WORDS_WITH_FLAGS];arms.len()];
    let mut recorded=[false;WORDS_WITH_FLAGS];
    let first=arms.iter().find(|a|!a.exit).ok_or(ScatterError::Shape)?;
    for lane in 0..WORDS_WITH_FLAGS {
        let l=row(&first.words,lane);
        if l[KEY]==0&&l[VALUE]==0
            && arms.iter().filter(|a|!a.exit).all(|arm|row(&arm.words,lane)==l) {
            powers[lane*D..(lane+1)*D].copy_from_slice(l);
            continue;
        }
        recorded[lane]=true;
        for (i,arm) in arms.iter().enumerate().filter(|(_,a)|!a.exit) {
            let l=row(&arm.words,lane);
            if unit(l,lane) {continue;}
            if unit(l,KEY) {updates[i][lane]=Some(KEY);}
            else if arm.value.is_some()&&unit(l,VALUE) {updates[i][lane]=Some(VALUE);}
            else {return Err(ScatterError::UnclosedPayload{lane});}
        }
    }
    for lane in 0..WORDS_WITH_FLAGS {
        if recorded[lane] {continue;}
        let l=row(&powers,lane);
        if recorded.iter().zip(l).any(|(&recorded,&a)|recorded&&a!=0) {
            return Err(ScatterError::UnclosedPayload{lane});
        }
    }
    Ok((powers,updates))
}
