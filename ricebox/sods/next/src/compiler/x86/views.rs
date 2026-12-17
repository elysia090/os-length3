//! Derive a closed arithmetic representation up to width-compatible cuts.
//! A raw word may defer zero/sign extension. Low bits stay exact, so a
//! consumer of those bits composes without materializing the register.
use crate::model::{Algebra,Cell};

use super::{Address,Base,DecodeError,Flags,Gpr,Meaning,Operand,Value,WORDS,Width,affine};

#[derive(Clone,Copy,Default,Debug)]
enum View {
    #[default]
    Exact,
    Zero32,
    Signed{from:Width,to:Width},
}

impl View {
    fn available(self)->Width {
        match self {Self::Exact=>Width::Qword, Self::Zero32=>Width::Dword,Self::Signed{from,..}=>from}
    }

    fn project(self,x:u64)->u64 {
        match self {
            Self::Exact=>x,
            Self::Zero32=>x&Width::Dword.mask(),
            Self::Signed{from,to}=>{
                let s=64-from.bits();
                (((x<<s) as i64>>s) as u64)&to.mask()
            }
        }
    }
}

/// Sparse histories independent of run length and repeated grants. An
/// external re-entry sees its own actual GPRs, not a prior producer.
#[derive(Clone,Debug,Default)]
pub(super) struct Projection([Vec<(usize,View)>;WORDS]);

impl Projection {
    pub fn apply(&self,start:usize,cut:usize,mut gpr:[u64;WORDS])->[u64;WORDS] {
        for (i, history) in self.0.iter().enumerate() {
            let j=history.partition_point(|&(at,_)|at<cut);
            if j!=0 {
                let (at,view)=history[j-1];
                if at>=start {gpr[i]=view.project(gpr[i]);}
            }
        }
        gpr
    }
}

pub(super) fn lower(source:&[Meaning],words:usize)->Result<(Vec<Cell>,Projection),DecodeError> {
    let mut cells=Vec::with_capacity(source.len());
    let mut active=[View::Exact;WORDS];
    let mut projection=Projection::default();
    for (at,m) in source.iter().copied().enumerate() {
        let demand=|r:Gpr,width:Width|->Result<(),DecodeError> {
            let available=active[r.index()].available();
            if width.bits()>available.bits() {
                return Err(DecodeError::ViewDependency{pc:m.pc,register:r,required:width,available});
            }
            Ok(())
        };
        let operand=|v:Operand,width|match v {
            Operand::Register(r)=>demand(r,width),Operand::Immediate(_)=>Ok(()),
            Operand::Loaded=>Err(DecodeError::UnrepresentableEffect{pc:m.pc}),
        };
        let values=|v:Value,width|match v {
            Value::Register(r)=>demand(r,width),
            Value::Immediate(_)=>Ok(()),
            Value::SignExtend{register,from}=>demand(register,from),
            Value::Logic{left,right,..}|Value::Arithmetic{left,right,..}=>{
                operand(left,width)?;
                operand(right,width)
            },
            Value::EffectiveAddress(Address{base,index,..})=>{
                if let Base::Register(r)=base {demand(r,width)?;}
                if let Some(index)=index {demand(index.reg,width)?;}
                Ok(())
            },
            Value::Loaded=>Err(DecodeError::UnrepresentableEffect{pc:m.pc}),
        };
        match m.flags {
            Flags::Preserve=>(),
            Flags::Logic{width,value}=>values(value,width)?,
            Flags::Arithmetic{width,left,right,..}=>{
                operand(left,width)?;
                operand(right,width)?;
            },
        }
        let mut row=m;
        let mut changed=[None;2];
        for (slot,w) in row.writes.iter_mut().enumerate() {
            let Some(w)=w else {continue;};
            // Merging a partial Word view with prior high bits needs a
            // different carrier. Never approximate the high bits here.
            if matches!(w.width,Width::Byte|Width::Word) {return Err(DecodeError::OutsideAffine{
                pc:m.pc,register:w.register,width:w.width,
            });}
            values(w.value,w.width)?;
            let view=match w.value {
                Value::SignExtend{register,from}=>{
                    w.value=Value::Register(register);
                    View::Signed{from,to:w.width}
                },
                _ if w.width==Width::Dword=>View::Zero32,
                _=>View::Exact,
            };
            w.width=Width::Qword;
            changed[slot]=Some((w.register.index(),view));
        }
        cells.push(affine::lower(row,words,Algebra::Affine)?);
        for (r,view) in changed.into_iter().flatten() {
            active[r]=view;
            if !matches!(view,View::Exact) || !projection.0[r].is_empty(){
                projection.0[r].push((at,view));
            }
        }
    }
    Ok((cells,projection))
}
