//! Acquire the ordered live owner inputs, then apply one checked interval
//! cut. No architectural register state is computed between the reads.
use crate::{
    compiler::x86::{WORDS as GPRS,WORDS_WITH_FLAGS,read_window::FIRST_REPLY},
    model::Cursor,
    verifieder::read_window::Checked,
};

use super::{Execution,ExecutionError,Work,dot,memory::{Fault,Memory},x86::{State,project_flags}};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Stop { Budget, ScopeEnd, Memory(Fault) }

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Error { WrongOwner, OutsideEntry{rip:u64}, OutsideDebugProfile, Checked(ExecutionError) }

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Cut {
    pub used:u64,
    pub retired:u64,
    pub read_attempts:u64,
    pub read_bytes:u64,
    pub stop:Stop,
    pub work:Work,
    pub undefined_rflags:u64,
}

pub fn grant(
    checked:&Checked<'_>,memory:&Memory<'_>,state:&mut State,budget:u64,
)->Result<Cut,Error> {
    if !memory.belongs_to(checked.origin) {return Err(Error::WrongOwner);}
    let entries=checked.entries();
    let from=entries.binary_search(&state.rip).map_err(|_|Error::OutsideEntry{rip:state.rip})?;
    let mut cut=Cut{used:0,retired:0,read_attempts:0,read_bytes:0,stop:Stop::Budget,
        work:Work::default(),undefined_rflags:0};
    if budget==0 {return Ok(cut);}
    if state.rflags&((1<<8)|(1<<16)|(1<<18))!=0 {return Err(Error::OutsideDebugProfile);}
    let end=from+(entries.len()-from).min(usize::try_from(budget).unwrap_or(usize::MAX));
    let mut out_end=end;
    let mut words=vec![0;checked.words];
    words[..GPRS].copy_from_slice(&state.gpr);
    let read_from=checked.reads.partition_point(|r|r.at<from);
    let read_to=checked.reads.partition_point(|r|r.at<end);
    for (sample,r) in (read_from..read_to).zip(&checked.reads[read_from..read_to]) {
        let addr=dot(&r.entry_address[from],&words,&mut cut.work);
        let width=(r.width.bits()/8) as usize;
        cut.read_attempts+=1;
        let mut value=[0;8];
        match memory.read_into(addr,&mut value[..width]) {
            Ok(())=>{
                words[FIRST_REPLY+sample]=u64::from_le_bytes(value);
                cut.read_bytes+=width as u64;
            }
            Err(fault)=>{
                out_end=r.at;
                cut.stop=Stop::Memory(fault);
                break;
            }
        }
    }
    cut.retired=(out_end-from) as u64;
    cut.used=cut.retired+u64::from(matches!(cut.stop,Stop::Memory(_)));
    if cut.stop==Stop::Budget&&out_end==entries.len() {cut.stop=Stop::ScopeEnd;}
    if cut.retired!=0 {
        let out=Execution::new(checked.plan.clone(),&words,Cursor{phase:0,at:from})
            .map_err(Error::Checked)?.grant(cut.retired);
        debug_assert_eq!(out.pc.at,out_end);
        cut.work+=out.work;
        let (flags,undefined)=project_flags(state.rflags,&out.words[GPRS..WORDS_WITH_FLAGS]);
        cut.undefined_rflags=undefined;
        state.gpr.copy_from_slice(&out.words[..GPRS]);
        state.rflags=flags;
        state.rip=checked.pcs[out_end];
    }
    Ok(cut)
}
