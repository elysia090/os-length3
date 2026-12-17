//! Select the existing checked cut from this task's current immutable code.
use crate::{
    compiler::{self,elf::{Image,RangeError},x86::{self,DecodeError,word_cut::{self,Edge,Limits}}},
    verifieder::{self,frontier},
    execution::x86::{Boundary,WordBindError},
};
use super::{Life,SyscallError,TaskCut,TaskStop,UserTask,Work};

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum OutsideCurrent {
    /// No admitted startup state, or external mutation/undefined flags.
    EntryKnowledge,
    Code(RangeError),
    Decode(DecodeError),
    OtherEffect,
    UndefinedFlags,
    FileEnd,
    PrepareWords(word_cut::Error),
    CheckWords(verifieder::word_cut::Error),
    BindWords(WordBindError),
    VectorBank,
    PrepareSyscall(DecodeError),
    CompileSyscall(compiler::CompileError),
    CheckSyscall(frontier::FrontierError),
    BindSyscall(SyscallError),
}

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct Preparation {
    /// Bytes taken by the initial Reader, including its first decoded edge.
    pub scanned_bytes:usize,
    pub words:Option<PreparedWords>,
    pub syscall:Option<PreparedSyscall>,
}

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct PreparedWords {
    pub source_bytes:usize,
    pub spans:usize,
    pub terms:usize,
    pub wasm_bytes:usize,
}

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct PreparedSyscall {
    pub source_bytes:usize,
    pub wasm_bytes:usize,
}

pub(super) enum Current<'a> {
    Unavailable,
    Empty,
    Checked(Cover<'a>),
}

pub(super) struct Cover<'a> {
    start:u64,end:u64,
    words:Option<verifieder::word_cut::Checked<'a>>,
    edge:Edge,
}

impl<'a> Cover<'a> {
    fn prepare(image:&'a Image,start:u64,limits:Limits,p:&mut Preparation)
        ->Result<Self,(u64,OutsideCurrent)>
    {
        let code=image.executable_tail(start).map_err(|e|(start,OutsideCurrent::Code(e)))?;
        let discovered=word_cut::discover(code,limits);
        p.scanned_bytes=discovered.scanned_bytes;
        let edge=discovered.edge.map_err(|e|(start,OutsideCurrent::PrepareWords(e)))?;
        let end=discovered.end;
        let words=if end==start {None} else {
            let n=(end-start) as usize;
            let cost=p.words.insert(PreparedWords{source_bytes:n,..PreparedWords::default()});
            let bytes=word_cut::compile(&code.bytes()[..n],start,limits)
                .map_err(|e|(start,OutsideCurrent::PrepareWords(e)))?;
            cost.wasm_bytes=bytes.len();
            let checked=verifieder::word_cut::verify(image,start,n,&bytes,limits)
                .map_err(|e|(start,OutsideCurrent::CheckWords(e)))?;
            if let Some(pc)=checked.first_undefined_flags {
                return Err((pc,OutsideCurrent::UndefinedFlags));
            }
            cost.spans=checked.module.spans().len();
            cost.terms=checked.terms;
            Some(checked)
        };
        Ok(Self{start,end,words,edge})
    }

    fn covers(&self,pc:u64)->bool {self.start<=pc && pc<=self.end}
}

impl<'a> UserTask<'a> {
    /// A grant evaluates at most one existing word interval and one funded
    /// syscall request. It creates no alternate executor and never retries
    /// an over-limit or unrepresentable scope as smaller guest steps.
    /// Limits apply to new preparation, not to a retained checked permit.
    pub fn grant_current(&mut self,fuel:u64,limits:Limits)->TaskCut {
        let mut result=TaskCut{used:0,retired:0,work:Work::default(),
            preparation:Preparation::default(),stop:TaskStop::Budget};
        match self.life {
            Life::Exited(status)=>{result.stop=TaskStop::Exited{status};return result;}
            Life::Waiting(_)=>{result.stop=TaskStop::Awaiting;return result;}
            Life::Running=>{},
        }
        if fuel==0 {return result;}
        let pc=self.state.rip;
        let image=self.memory.origin();
        let prior=std::mem::replace(&mut self.current,Current::Empty);
        let cover=match prior {
            Current::Unavailable=>{
                self.current=Current::Unavailable;
                result.stop=TaskStop::Outside{rip:pc,reason:OutsideCurrent::EntryKnowledge};
                return result;
            }
            Current::Checked(cover) if cover.covers(pc)=>cover,
            _=>match Cover::prepare(image,pc,limits,&mut result.preparation) {
                Ok(cover)=>cover,
                Err((rip,reason))=>{result.stop=TaskStop::Outside{rip,reason};return result;}
            },
        };
        if pc!=cover.end {
            let checked=cover.words.as_ref().expect("checked nonempty quiet range");
            match self.grant_words(checked,fuel) {
                Ok(cut)=>{
                    result.used=cut.used;
                    result.retired=cut.retired;
                    result.work=cut.work;
                    if let Boundary::OutsideXmmBank{rip}=cut.boundary {
                        result.stop=TaskStop::Outside{rip,reason:OutsideCurrent::VectorBank};
                        self.current=Current::Checked(cover);
                        return result;
                    }
                }
                Err(e)=>{
                    result.stop=TaskStop::Outside{rip:pc,reason:OutsideCurrent::BindWords(e)};
                    self.current=Current::Checked(cover);
                    return result;
                }
            }
            if result.used==fuel {
                self.current=Current::Checked(cover);
                return result;
            }
            debug_assert_eq!(self.state.rip,cover.end);
        }
        let rip=cover.end;
        let reason=match cover.edge {
            Edge::Decode(e)=>OutsideCurrent::Decode(e),
            Edge::OtherEffect=>OutsideCurrent::OtherEffect,
            Edge::UndefinedFlags=>OutsideCurrent::UndefinedFlags,
            Edge::FileEnd=>OutsideCurrent::FileEnd,
            Edge::Syscall(m)=>{
                let remaining=fuel-result.used;
                let offered=(|| {
                    let n=(m.next_rip-rip) as usize;
                    let cost=result.preparation.syscall.insert(PreparedSyscall{source_bytes:n,wasm_bytes:0});
                    let source=x86::frontier_source(m).map_err(OutsideCurrent::PrepareSyscall)?;
                    let artifact=compiler::compile(&source).map_err(OutsideCurrent::CompileSyscall)?;
                    cost.wasm_bytes=artifact.kernel.len();
                    let checked=frontier::verify(image,rip,n,m,&artifact).map_err(OutsideCurrent::CheckSyscall)?;
                    self.grant_syscall(&checked,remaining).map_err(OutsideCurrent::BindSyscall)
                })();
                match offered {
                    Ok(cut)=>{
                        result.used+=cut.used; result.retired+=cut.retired;
                        result.work+=cut.work; result.stop=cut.stop;
                        return result;
                    }
                    Err(e)=>e,
                }
            }
        };
        result.stop=TaskStop::Outside{rip,reason};
        self.current=Current::Checked(cover);
        result
    }
}
