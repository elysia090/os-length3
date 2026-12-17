//! Select existing checked cuts from this task's current immutable code.
use crate::{
    compiler::{self,elf::{Executable,Image,RangeError},x86::{self,DecodeError,Flow,Meaning,SystemEffect,read_series,read_window,ranked,write_series,word_cut::{self,Edge,Limits}}},
    execution::{read_series as observe,read_window as acquire,write_series as publish,memory::Memory,x86::{BindError,Boundary,FrontierGrantError,FrontierStop,RankedRun,State,WordBindError}},
    verifieder::{self,frontier},
};
use super::{Life,ReadSeriesWork,ReadWork,SyscallError,TaskCut,TaskStop,UserTask,Work,WriteSeriesWork};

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
    PrepareRanked(ranked::Error),
    CheckRanked(verifieder::ranked::Error),
    BindRanked(BindError),
    VectorBank,
    PrepareReads(read_window::WindowError),
    CheckReads(verifieder::read_window::Verification),
    BindReads(acquire::Error),
    BindReadSeries(observe::BindError),
    ReadSeriesConditionUnknown,
    PrepareWriteSeries(write_series::CompileSeriesError),
    CheckWriteSeries(verifieder::write_series::SeriesError),
    BindWriteSeries(publish::BindError),
    WriteSeriesUnbacked{address:u64},
    WriteSeriesConditionUnknown,
    // Nonzero in the declared reply-class certificate. Finer snapshot
    // relations can still admit a different certificate.
    ReadNeedsReply{producer:u64,coefficient:u64},
    PrepareEffect(DecodeError),
    CompileEffect(compiler::CompileError),
    CheckEffect(frontier::FrontierError),
    BindFrontier(FrontierGrantError),
    BindSyscall(SyscallError),
    /// This scope composes an acyclic chain, not arbitrary recurrences.
    RecurringDirect,
    RecurringConditional,
    ControlHistoryCapacity,
}

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct Preparation {
    /// Bytes taken by each new Reader, including its first decoded edge.
    pub scanned_bytes:u128,
    pub words:Option<PreparedWords>,
    pub ranked:Option<PreparedEffect>,
    pub reads:Option<PreparedReadWindow>,
    pub series:Option<PreparedEffect>,
    pub writes:Option<PreparedEffect>,
    /// Prepared internal transfer effects, including pure conditionals.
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

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct PreparedReadWindow {
    pub source_bytes:u128,
    pub wasm_bytes:u128,
    pub verified_windows:u128,
    /// Exact key lookup attempts in delayed root classes; zero for a free window.
    pub key_lookups:u128,
    pub rooted_windows:u128,
    /// Terms in forward recognition (not the independent verification).
    pub coefficient_terms:u128,
}

pub(super) enum Current<'a> {
    Unavailable,
    Empty,
    Checked(Cover<'a>),
}

pub(super) struct Cover<'a> {
    start:u64,end:u64,
    body:Option<Interval<'a>>,
    tail:Tail,
    effect:Option<frontier::Checked<'a>>,
}

enum Interval<'a> {
    Words(verifieder::word_cut::Checked<'a>),
    Ranked(Box<RankedRun>),
    Series(Box<verifieder::read_series::Checked<'a>>),
    Stripes(Box<verifieder::write_series::Checked<'a>>),
    Reads(verifieder::read_window::Checked<'a>),
    RootedReads(Box<acquire::Seal<'a>>),
}

enum Tail {
    Code(Edge),
    Reads(read_window::End),
    /// The verified scope already published its next RIP. That RIP's
    /// fresh authority is checked only with another funded instruction.
    Renew,
    Refused(OutsideCurrent),
}

/// The same checked frontier publishes direct and resolved conditional
/// edges. The outer path never decodes or runs an unselected successor.
#[derive(Clone,Copy,PartialEq,Eq)]
enum Action { Control, Request }

impl Action {
    fn at(edge:Edge)->Result<(Self,Meaning),OutsideCurrent> {
        match edge {
            Edge::Decode(e)=>Err(OutsideCurrent::Decode(e)),
            Edge::FileEnd=>Err(OutsideCurrent::FileEnd),
            Edge::Effect(m)=>match (m.system,m.flow) {
                (None,Flow::Direct(_))=>Ok((Self::Control,m)),
                (None,Flow::Conditional{..}) if m.pure_condition().is_some()=>Ok((Self::Control,m)),
                (Some(SystemEffect::SystemCall64),Flow::Continue)=>Ok((Self::Request,m)),
                (None,Flow::Conditional{..})=>Err(OutsideCurrent::ConditionalEdge),
                (None,Flow::IndirectNear(_)|Flow::Return{..})=>Err(OutsideCurrent::IndirectEdge),
                _=>Err(OutsideCurrent::OtherEffect),
            },
        }
    }
}

impl<'a> Cover<'a> {
    fn prepare(memory:&Memory<'a>,state:&State,unknown_flags:u64,limits:Limits,p:&mut Preparation)
        ->Result<Self,(u64,OutsideCurrent)>
    {
        let image=memory.origin();
        let start=state.rip;
        let code=image.executable_tail(start).map_err(|e|(start,OutsideCurrent::Code(e)))?;
        let discovered=word_cut::discover(code,limits);
        p.scanned_bytes+=discovered.scanned_bytes as u128;
        let edge=discovered.edge.map_err(|e|(start,OutsideCurrent::PrepareWords(e)))?;
        let end=discovered.end;
        if end==start && matches!(edge,Edge::Effect(m) if read_window::automatic_root(m)) {
            return Self::prepare_reads(image,state,code,limits,p);
        }
        if let Edge::Effect(m)=edge && end==start && write_series::head_store(m) {
            let (exit,scanned)=write_series::discover_after_head(code,m,limits);
            p.scanned_bytes+=scanned as u128;
            if let Some(exit)=exit {
                let n=(exit-start) as usize;
                let cost=p.writes.get_or_insert_default();
                cost.source_bytes+=n as u128;
                let artifact=write_series::compile(&code.bytes()[..n],start)
                    .map_err(|e|(start,OutsideCurrent::PrepareWriteSeries(e)))?;
                cost.wasm_bytes+=artifact.kernel.len() as u128;
                let checked=verifieder::write_series::verify(image,start,n,&artifact)
                    .map_err(|e|(start,OutsideCurrent::CheckWriteSeries(e)))?;
                return Ok(Self{start,end:exit,body:Some(Interval::Stripes(Box::new(checked))),
                    tail:Tail::Renew,effect:None});
            }
        }
        let mut tail=Tail::Code(edge);
        if let Edge::Effect(m)=edge && end>start && ranked::backedge(start,m) {
            let exit=m.next_rip;
            let n=(exit-start) as usize;
            let cost=p.ranked.get_or_insert_default();
            cost.source_bytes+=n as u128;
            let trial=(|| {
                let artifact=ranked::candidate(&code.bytes()[..n],start,limits)
                    .map_err(OutsideCurrent::PrepareRanked)?;
                cost.wasm_bytes+=artifact.kernel.len() as u128;
                let checked=verifieder::ranked::check(image,start,n,&artifact,limits)
                    .map_err(OutsideCurrent::CheckRanked)?;
                RankedRun::bind(checked,memory,state,unknown_flags).map_err(OutsideCurrent::BindRanked)
            })();
            match trial {
                Ok(run)=>return Ok(Self{start,end:exit,body:Some(Interval::Ranked(Box::new(run))),
                    tail:Tail::Renew,effect:None}),
                // Earlier quiet retirements still have their ordinary
                // proof. Do not execute a rejected recurrence one lap
                // at a time or reinterpret the refusal as an x86 fault.
                Err(reason)=>tail=Tail::Refused(reason),
            }
        }
        let body=if end==start {None} else {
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
            Some(Interval::Words(checked))
        };
        Ok(Self{start,end,body,tail,effect:None})
    }

    fn prepare_reads(image:&'a Image,state:&State,code:Executable<'a>,limits:Limits,p:&mut Preparation)
        ->Result<Self,(u64,OutsideCurrent)>
    {
        let start=code.base();
        let free=read_window::discover(code,limits);
        p.scanned_bytes+=free.scanned_bytes as u128;
        let report=p.reads.get_or_insert_default();
        report.coefficient_terms+=free.coefficient_terms;
        // Two earlier replies are necessary for an equality cancellation.
        // Failure or a capacity limit does not shrink the earlier free prefix.
        let alias=(free.logical_reads>=2 && matches!(&free.stop,Ok(read_window::End::NeedsReply{..}))).then(||{
            let rooted=read_window::discover_rooted(code,limits);
            p.scanned_bytes+=rooted.scanned_bytes as u128;
            report.coefficient_terms+=rooted.coefficient_terms;
            report.key_lookups+=rooted.key_lookups;
            rooted
        }).filter(|r|r.stop.is_ok() && r.end>free.end);
        let rooted=alias.is_some();
        let found=alias.unwrap_or(free);
        let tail=found.stop.map_err(|e|(start,OutsideCurrent::PrepareReads(e)))?;
        if let read_window::End::Series{exit}=tail {
            let n=(exit-start) as usize;
            let cost=p.series.get_or_insert_default();
            cost.source_bytes+=n as u128;
            if let Ok(artifact)=read_series::compile(&code.bytes()[..n],start) {
                cost.wasm_bytes+=artifact.kernel.len() as u128;
                if let Ok(checked)=verifieder::read_series::verify(image,start,n,&artifact) {
                    return Ok(Self{start,end:exit,body:Some(Interval::Series(Box::new(checked))),
                        tail:Tail::Renew,effect:None});
                }
            }
            // An unavailable series proof does not invalidate the same
            // finite read window or give it new recurrence authority.
        }
        let n=(found.end-start) as usize;
        if n==0 {
            let why=if let read_window::End::Outside(e)=tail {e} else {read_window::WindowError::NoReads};
            return Err((start,OutsideCurrent::PrepareReads(why)));
        }
        report.source_bytes+=n as u128;
        let artifact=read_window::compile(&code.bytes()[..n],start)
            .map_err(|e|(start,OutsideCurrent::PrepareReads(e)))?;
        report.wasm_bytes+=artifact.kernel.len() as u128;
        let fail=|e|(start,OutsideCurrent::CheckReads(e));
        let body=if rooted {
            let checked=verifieder::read_window::verify_rooted(image,start,n,&artifact).map_err(fail)?;
            let seal=acquire::Seal::start(checked,state).map_err(|e|(start,OutsideCurrent::BindReads(e)))?;
            report.rooted_windows+=1;
            Interval::RootedReads(Box::new(seal))
        } else {
            Interval::Reads(verifieder::read_window::verify(image,start,n,&artifact).map_err(fail)?)
        };
        report.verified_windows+=1;
        Ok(Self{start,end:found.end,body:Some(body),tail:Tail::Reads(tail),effect:None})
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
    /// Continue through verified intervals and fresh internal direct
    /// effects until a real observation, refusal, or the remaining fuel is
    /// zero. The effect does not fetch its destination. The next iteration
    /// starts from its published RIP, only if that fetch is funded.
    /// Limits apply to each new quiet cover, not a retained checked permit.
    pub fn grant_current(&mut self,fuel:u64,limits:Limits)->TaskCut {
        let mut result=TaskCut{used:0,retired:0,work:Work::default(),reads:ReadWork::default(),
            series:ReadSeriesWork::default(),writes:WriteSeriesWork::default(),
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
                _=>match Cover::prepare(&self.memory,&self.state,self.undefined_flags,limits,&mut result.preparation) {
                    Ok(cover)=>cover,
                    Err((rip,reason))=>{result.stop=TaskStop::Outside{rip,reason};break;}
                },
            };
            if pc!=cover.end {
                let checked=cover.body.as_mut().expect("checked nonempty interval");
                let observed=match self.grant_interval(checked,fuel-result.used,&mut result) {
                    Ok(stop)=>stop,
                    Err(reason)=>Some(TaskStop::Outside{rip:pc,reason}),
                };
                if let Some(stop)=observed {
                    result.stop=stop;
                    self.current=Current::Checked(cover);
                    break;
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

    fn grant_interval(&mut self,checked:&mut Interval<'a>,fund:u64,result:&mut TaskCut)
        ->Result<Option<TaskStop>,OutsideCurrent>
    {
        match checked {
            Interval::Words(words)=>{
                let cut=self.grant_words(words,fund).map_err(OutsideCurrent::BindWords)?;
                result.charge(cut.used,cut.retired,cut.work);
                Ok(match cut.boundary {
                    Boundary::OutsideXmmBank{rip}=>Some(TaskStop::Outside{rip,reason:OutsideCurrent::VectorBank}),
                    _=>None,
                })
            }
            Interval::Stripes(checked)=>{
                if self.state.rip!=checked.entries()[0] && self.undefined_flags&(1<<6)!=0 {
                    return Err(OutsideCurrent::WriteSeriesConditionUnknown);
                }
                let owned=publish::grant_owned(checked,&mut self.memory,&mut self.state,fund,self.undefined_flags)
                    .map_err(OutsideCurrent::BindWriteSeries)?;
                let cut=owned.cut;
                self.undefined_flags=cut.undefined_rflags;
                result.charge(cut.used,cut.retired,cut.work);
                result.writes.checked_spans+=cut.checked_spans as u128;
                result.writes.backing_pages+=owned.backing_pages as u128;
                result.writes.published_chunks+=cut.published_chunks as u128;
                result.writes.published_bytes+=cut.published_bytes as u128;
                if let Some(address)=owned.first_unbacked {
                    return Ok(Some(TaskStop::Outside{rip:self.state.rip,
                        reason:OutsideCurrent::WriteSeriesUnbacked{address}}));
                }
                Ok(match cut.stop {
                    publish::Stop::Memory(fault)=>Some(TaskStop::Memory{rip:self.state.rip,fault}),
                    _=>None,
                })
            }
            Interval::Series(checked)=>{
                // Starting at the header produces ZF before observing it;
                // an interior cut may already sit on its preserving branch.
                if self.state.rip!=checked.entries()[0] && self.undefined_flags&(1<<6)!=0 {
                    return Err(OutsideCurrent::ReadSeriesConditionUnknown);
                }
                let cut=observe::grant_owned(checked,&self.memory,&mut self.state,fund,self.undefined_flags)
                    .map_err(OutsideCurrent::BindReadSeries)?;
                self.undefined_flags=cut.undefined_rflags;
                result.charge(cut.used,cut.retired,cut.work);
                result.series.logical_attempts+=cut.probes as u128;
                result.series.index_queries+=cut.data.index_queries as u128;
                result.series.indexed_words+=cut.data.indexed_words as u128;
                result.series.owner_reads+=cut.data.owner_reads as u128;
                let fault=match cut.stop {observe::Stop::Memory(f)=>Some(f),_=>None};
                result.reads.windows+=1;
                result.reads.attempts+=cut.data.owner_reads as u128;
                result.reads.bytes+=8*(cut.data.owner_reads as u128-u128::from(fault.is_some()));
                Ok(fault.map(|fault|TaskStop::Memory{rip:self.state.rip,fault}))
            }
            Interval::Ranked(ranked)=>{
                let cut=ranked.grant(fund);
                self.state=cut.state;
                self.undefined_flags=cut.undefined_rflags;
                result.charge(cut.used,cut.retired,cut.work);
                Ok(None)
            }
            Interval::Reads(reads)=>{
                let cut=acquire::grant_owned(reads,&self.memory,&mut self.state,fund,self.undefined_flags)
                    .map_err(OutsideCurrent::BindReads)?;
                Ok(self.publish_read_cut(cut,result))
            }
            Interval::RootedReads(seal)=>{
                let cut=seal.grant(&self.memory,&mut self.state,fund,self.undefined_flags)
                    .map_err(OutsideCurrent::BindReads)?;
                Ok(self.publish_read_cut(cut,result))
            }
        }
    }

    fn publish_read_cut(&mut self,cut:acquire::Cut,result:&mut TaskCut)->Option<TaskStop> {
        self.undefined_flags=cut.undefined_rflags;
        result.charge(cut.used,cut.retired,cut.work);
        result.reads.windows+=1;
        result.reads.attempts+=cut.read_attempts as u128;
        result.reads.bytes+=cut.read_bytes as u128;
        match cut.stop {
            acquire::Stop::Memory(fault)=>Some(TaskStop::Memory{rip:self.state.rip,fault}),
            _=>None,
        }
    }

    // None passes to another verified interval, never a public stop or replay.
    fn grant_edge(&mut self,image:&'a Image,cover:&mut Cover<'a>,fund:u64,result:&mut TaskCut)
        ->Result<Option<TaskStop>,OutsideCurrent>
    {
        debug_assert!(fund>0);
        let edge=match &cover.tail {
            Tail::Renew=>return Ok(None),
            Tail::Refused(reason)=>return Err(reason.clone()),
            Tail::Code(Edge::Effect(m)) if read_window::automatic_root(*m)
                || (cover.start!=cover.end && write_series::head_store(*m))=>return Ok(None),
            Tail::Code(edge)=>*edge,
            Tail::Reads(end)=>return match end {
                read_window::End::Next|read_window::End::Series{..}=>Ok(None),
                read_window::End::FileEnd=>Err(OutsideCurrent::FileEnd),
                read_window::End::Decode(e)=>Err(OutsideCurrent::Decode(*e)),
                read_window::End::Outside(e)=>Err(OutsideCurrent::PrepareReads(e.clone())),
                read_window::End::NeedsReply{producer,coefficient}=>
                    Err(OutsideCurrent::ReadNeedsReply{producer:*producer,coefficient:*coefficient}),
            },
        };
        let (action,meaning)=Action::at(edge)?;
        let rip=cover.end;
        let cost=match action {
            Action::Control=>{
                if self.control_pcs.contains(&rip) {
                    return Err(if meaning.pure_condition().is_some() {OutsideCurrent::RecurringConditional}
                        else {OutsideCurrent::RecurringDirect});
                }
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
            Action::Control=>{
                // Reserve before the transaction, publish history only with retirement.
                self.control_pcs.try_reserve(1).map_err(|_|OutsideCurrent::ControlHistoryCapacity)?;
                let cut=self.grant_frontier(effect,fund).map_err(OutsideCurrent::BindFrontier)?;
                result.charge(cut.used,cut.retired,cut.work);
                match cut.stop {
                    FrontierStop::Continue=>{
                        debug_assert_eq!((cut.used,cut.retired),(1,1));
                        self.control_pcs.insert(rip);
                        Ok(None)
                    }
                    FrontierStop::Memory(fault)=>Ok(Some(TaskStop::Memory{rip,fault})),
                    FrontierStop::Budget=>unreachable!("funded frontier"),
                }
            }
            Action::Request=>{
                let cut=self.grant_syscall(effect,fund).map_err(OutsideCurrent::BindSyscall)?;
                result.charge(cut.used,cut.retired,cut.work);
                Ok(Some(cut.stop))
            }
        }
    }
}

impl TaskCut {
    fn charge(&mut self,used:u64,retired:u64,work:Work) {
        self.used+=used;
        self.retired+=retired;
        self.work+=work;
    }
}
