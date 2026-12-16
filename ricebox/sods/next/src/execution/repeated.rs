//! Select a first fault over the immutable owned extent, then publish the
//! exact complete-store prefix and the corresponding checked GPR state.
use crate::{
    compiler::x86::{SystemEffect,WORDS,repeated::{CARRIER,COUNT,DELTA}},
    model::Cursor,
    verifieder::repeated::Checked,
};
use super::{
    Execution,ExecutionError,Work,memory::{Memory,Pattern,WriteError},
    x86::{FrontierStop,State},
};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Error { WrongOwner, WrongRip{expected:u64,actual:u64}, DebugProfile, Scope(ExecutionError), Write(WriteError) }

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Cut {
    pub used:u64,
    pub retired:u64,
    pub elements:u64,
    pub bytes:u64,
    pub stop:FrontierStop,
    pub work:Work,
}

/// A grant funds one architectural instruction, not an artificial unit
/// per element. On denial, the PC remains at this REP and only whole
/// preceding elements change RCX/RDI and owner bytes.
pub fn grant(k:&Checked<'_>,memory:&mut Memory<'_>,state:&mut State,budget:u64)->Result<Cut,Error> {
    if !memory.belongs_to(k.image) {return Err(Error::WrongOwner);}
    let m=k.meaning;
    if state.rip!=m.pc {return Err(Error::WrongRip{expected:m.pc,actual:state.rip});}
    let mut out=Cut{used:0,retired:0,elements:0,bytes:0,stop:FrontierStop::Budget,work:Work::default()};
    if budget==0 {return Ok(out);}
    if state.rflags&((1<<8)|(1<<16)|(1<<18))!=0 {return Err(Error::DebugProfile);}
    let Some(SystemEffect::RepeatedStore{first,count,value,width})=m.system else {unreachable!("verified REP meaning");};
    let requested=state.gpr[count.index()];
    let address=state.gpr[first.index()];
    let descending=state.rflags&(1<<10)!=0;
    let cut=memory.repeated_write_prefix(address,width,requested,descending);
    out.used=1;
    out.stop=cut.fault.map_or(FrontierStop::Continue,FrontierStop::Memory);
    out.retired=u64::from(cut.fault.is_none());
    out.elements=cut.complete;
    if cut.complete!=0 {
        let width=u64::from(width.get());
        out.bytes=cut.complete*width; // authorized in one bounded half-space
        let mut words=[0;CARRIER];
        words[..WORDS].copy_from_slice(&state.gpr);
        words[COUNT]=cut.complete;
        words[DELTA]=if descending {out.bytes.wrapping_neg()} else {out.bytes};
        let next=Execution::new(k.plan.clone(),&words,Cursor{phase:0,at:0})
            .map_err(Error::Scope)?.grant(1);
        debug_assert_eq!((next.used,next.retired),(1,1));
        let start=if descending {address-(cut.complete-1)*width} else {address};
        let pattern=state.gpr[value.index()].to_le_bytes();
        let pattern=Pattern::new(&pattern[..width as usize],0).expect("verified nonempty element");
        memory.write_pattern(start,out.bytes,pattern).map_err(Error::Write)?;
        state.gpr.copy_from_slice(&next.words[..WORDS]);
        out.work=next.work;
    }
    if out.retired!=0 {state.rip=m.next_rip;}
    Ok(out)
}
