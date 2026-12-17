//! Select existing checked cuts from this task's current immutable code.
use crate::{
    compiler::{self,elf::{Image,RangeError},x86::{self,DecodeError,Flow,Meaning,SystemEffect,word_cut::{self,Edge,Limits}}},
    execution::x86::{Boundary,FrontierGrantError,FrontierStop,WordBindError},
    verifieder::{self,frontier},
};
use super::{Life,SyscallError,TaskCut,TaskStop,UserTask,Work};

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum OutsideCurrent {
    /// No admitted startup state or external mutation.
    EntryKnowledge,
    Code(RangeError),
    Decode(DecodeError),
    OtherEffect,
    ConditionalEdge,
    IndirectEdge,
    FileEnd,
    PrepareWords(word_cut::Error),
    CheckWords(verifieder::word_cut::Error),
    BindWords(WordBindError),
    VectorBank,
    PrepareEffect(DecodeError),
    CompileEffect(compiler::CompileError),
    CheckEffect(frontier::FrontierError),
    BindFrontier(FrontierGrantError),
    BindSyscall(SyscallError),
    /// This scope composes an acyclic chain, not arbitrary recurrences.
    RecurringDirect,
    DirectHistoryCapacity,
}

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct Preparation {
    /// Bytes taken by each new Reader, including its first decoded edge.
    pub scanned_bytes:u128,
    pub words:Option<PreparedWords>,
    pub direct:Option<PreparedEffect>,
    pub syscall:Option<PreparedEffect>,
}

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct PreparedWords {
    pub source_bytes:u128,
    pub spans:u128,
    pub terms:u128,
    pub wasm_bytes:u128,
}

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct PreparedEffect {
    pub source_bytes:u128,
    pub wasm_bytes:u128,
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
    effect:Option<frontier::Checked<'a>>,
}

/// Only an immutable successor or an existing typed request enters this
/// outer path. No decision here depends on an opcode or inferred target.
#[derive(Clone,Copy,PartialEq,Eq)]
enum Action { Direct, Request }

impl Action {
    fn at(edge:Edge)->Result<(Self,Meaning),OutsideCurrent> {
        match edge {
            Edge::Decode(e)=>Err(OutsideCurrent::Decode(e)),
            Edge::FileEnd=>Err(OutsideCurrent::FileEnd),
            Edge::Effect(m)=>match (m.system,m.flow) {
                (None,Flow::Direct(_))=>Ok((Self::Direct,m)),
                (Some(SystemEffect::SystemCall64),Flow::Continue)=>Ok((Self::Request,m)),
                (None,Flow::Conditional{..})=>Err(OutsideCurrent::ConditionalEdge),
                (None,Flow::IndirectNear(_)|Flow::Return{..})=>Err(OutsideCurrent::IndirectEdge),
                _=>Err(OutsideCurrent::OtherEffect),
            },
        }
    }
}

impl<'a> Cover<'a> {
    fn prepare(image:&'a Image,start:u64,limits:Limits,p:&mut Preparation)
        ->Result<Self,(u64,OutsideCurrent)>
    {
        let code=image.executable_tail(start).map_err(|e|(start,OutsideCurrent::Code(e)))?;
        let discovered=word_cut::discover(code,limits);
        p.scanned_bytes+=discovered.scanned_bytes as u128;
        let edge=discovered.edge.map_err(|e|(start,OutsideCurrent::PrepareWords(e)))?;
        let end=discovered.end;
        let words=if end==start {None} else {
            let n=(end-start) as usize;
            let cost=p.words.get_or_insert_default();
            cost.source_bytes+=n as u128;
            let bytes=word_cut::compile(&code.bytes()[..n],start,limits)
                .map_err(|e|(start,OutsideCurrent::PrepareWords(e)))?;
            cost.wasm_bytes+=bytes.len() as u128;
            let checked=verifieder::word_cut::verify(image,start,n,&bytes,limits)
                .map_err(|e|(start,OutsideCurrent::CheckWords(e)))?;
            cost.spans+=checked.module.spans().len() as u128;
            cost.terms+=checked.terms as u128;
            Some(checked)
        };
        Ok(Self{start,end,words,edge,effect:None})
    }

    fn covers(&self,pc:u64)->bool {self.start<=pc && pc<=self.end}

    fn checked_effect(&mut self,image:&'a Image,m:Meaning,report:&mut Option<PreparedEffect>)
        ->Result<&frontier::Checked<'a>,OutsideCurrent>
    {
        if self.effect.is_none() {
            let n=(m.next_rip-self.end) as usize;
            let cost=report.get_or_insert_default();
            cost.source_bytes+=n as u128;
            let source=x86::frontier_source(m).map_err(OutsideCurrent::PrepareEffect)?;
            let artifact=compiler::compile(&source).map_err(OutsideCurrent::CompileEffect)?;
            cost.wasm_bytes+=artifact.kernel.len() as u128;
            self.effect=Some(frontier::verify(image,self.end,n,m,&artifact).map_err(OutsideCurrent::CheckEffect)?);
        }
        Ok(self.effect.as_ref().expect("effect just checked"))
    }
}

impl<'a> UserTask<'a> {
    /// Continue through verified quiet intervals and fresh internal direct
    /// effects until a real observation, refusal, or the remaining fuel is
    /// zero. The effect does not fetch its destination. The next iteration
    /// starts from its published RIP, only if that fetch is funded.
    /// Limits apply to each new quiet cover, not a retained checked permit.
    pub fn grant_current(&mut self,fuel:u64,limits:Limits)->TaskCut {
        let mut result=TaskCut{used:0,retired:0,work:Work::default(),
            preparation:Preparation::default(),stop:TaskStop::Budget};
        match self.life {
            Life::Exited(status)=>{result.stop=TaskStop::Exited{status};return result;}
            Life::Waiting(_)=>{result.stop=TaskStop::Awaiting;return result;}
            Life::Running=>{},
        }
        let image=self.memory.origin();
        while result.used<fuel {
            let pc=self.state.rip;
            let prior=std::mem::replace(&mut self.current,Current::Empty);
            let mut cover=match prior {
                Current::Unavailable=>{
                    self.current=Current::Unavailable;
                    result.stop=TaskStop::Outside{rip:pc,reason:OutsideCurrent::EntryKnowledge};
                    break;
                }
                Current::Checked(cover) if cover.covers(pc)=>cover,
                _=>match Cover::prepare(image,pc,limits,&mut result.preparation) {
                    Ok(cover)=>cover,
                    Err((rip,reason))=>{result.stop=TaskStop::Outside{rip,reason};break;}
                },
            };
            if pc!=cover.end {
                let checked=cover.words.as_ref().expect("checked nonempty quiet range");
                match self.grant_words(checked,fuel-result.used) {
                    Ok(cut)=>{
                        result.used+=cut.used;
                        result.retired+=cut.retired;
                        result.work+=cut.work;
                        if let Boundary::OutsideXmmBank{rip}=cut.boundary {
                            result.stop=TaskStop::Outside{rip,reason:OutsideCurrent::VectorBank};
                            self.current=Current::Checked(cover);
                            break;
                        }
                    }
                    Err(e)=>{
                        result.stop=TaskStop::Outside{rip:pc,reason:OutsideCurrent::BindWords(e)};
                        self.current=Current::Checked(cover);
                        break;
                    }
                }
                if result.used==fuel {
                    self.current=Current::Checked(cover);
                    break;
                }
                debug_assert_eq!(self.state.rip,cover.end);
            }
            let rip=cover.end;
            result.stop=match self.grant_edge(image,&mut cover,fuel-result.used,&mut result) {
                Ok(None)=>continue,
                Ok(Some(stop))=>stop,
                Err(reason)=>TaskStop::Outside{rip,reason},
            };
            if !matches!(result.stop,TaskStop::Offer(_)) {self.current=Current::Checked(cover);}
            break;
        }
        result
    }

    // None means an internal transition, never a public stop or hidden replay.
    fn grant_edge(&mut self,image:&'a Image,cover:&mut Cover<'a>,fund:u64,result:&mut TaskCut)
        ->Result<Option<TaskStop>,OutsideCurrent>
    {
        debug_assert!(fund>0);
        let (action,meaning)=Action::at(cover.edge)?;
        let rip=cover.end;
        let cost=match action {
            Action::Direct=>{
                if self.direct_pcs.contains(&rip) {return Err(OutsideCurrent::RecurringDirect);}
                &mut result.preparation.direct
            }
            Action::Request=>{
                // Exact R11 is required before preparing a raw flag save.
                self.saved_flags().map_err(OutsideCurrent::BindSyscall)?;
                &mut result.preparation.syscall
            }
        };
        let effect=cover.checked_effect(image,meaning,cost)?;
        match action {
            Action::Direct=>{
                // Reserve before the transaction, publish history only with retirement.
                self.direct_pcs.try_reserve(1).map_err(|_|OutsideCurrent::DirectHistoryCapacity)?;
                let cut=self.grant_frontier(effect,fund).map_err(OutsideCurrent::BindFrontier)?;
                result.used+=cut.used;
                result.retired+=cut.retired;
                result.work+=cut.work;
                match cut.stop {
                    FrontierStop::Continue=>{
                        debug_assert_eq!((cut.used,cut.retired),(1,1));
                        self.direct_pcs.insert(rip);
                        Ok(None)
                    }
                    FrontierStop::Memory(fault)=>Ok(Some(TaskStop::Memory{rip,fault})),
                    FrontierStop::Budget=>unreachable!("funded frontier"),
                }
            }
            Action::Request=>{
                let cut=self.grant_syscall(effect,fund).map_err(OutsideCurrent::BindSyscall)?;
                result.used+=cut.used;
                result.retired+=cut.retired;
                result.work+=cut.work;
                Ok(Some(cut.stop))
            }
        }
    }
}
