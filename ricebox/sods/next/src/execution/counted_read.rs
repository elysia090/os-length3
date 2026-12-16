//! Select the first funded outcome from the proved read/count laws; apply
//! only composed verified Wasm transfers, not intermediate guest states.
use crate::{
    compiler::x86::{WORDS as GPRS,WORDS_WITH_FLAGS,
        counted_read::{ADVANCE,BODY,INSERT_LAST,SAMPLE,WORDS}},
    model::Cursor,
    verifieder::counted_read::Checked,
};
use super::{Execution,ExecutionError,Work,dot,memory::{Fault,Memory},
    x86::{State,project_flags}};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Stop { Budget, Exhausted, Found, Memory(Fault) }

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Error { WrongOwner, OutsideEntry{rip:u64}, OutsideDebugProfile, Checked(ExecutionError) }

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Cut {
    pub used:u64,
    pub retired:u64,
    pub read_attempts:u64,
    pub read_bytes:u128,
    pub owner_reads:u64,
    pub work:Work,
    pub stop:Stop,
    pub undefined_rflags:u64,
}

pub fn grant(checked:&Checked<'_>,memory:&Memory<'_>,state:&mut State,budget:u64)->Result<Cut,Error> {
    if !memory.belongs_to(checked.origin) {return Err(Error::WrongOwner);}
    let at=checked.entry(state.rip).ok_or(Error::OutsideEntry{rip:state.rip})?;
    let cut=Cut{used:0,retired:0,read_attempts:0,read_bytes:0,owner_reads:0,work:Work::default(),stop:Stop::Budget,
        undefined_rflags:0};
    if budget==0 {return Ok(cut);}
    if state.rflags&((1<<8)|(1<<16)|(1<<18))!=0 {return Err(Error::OutsideDebugProfile);}
    let mut words=[0;WORDS];
    words[..GPRS].copy_from_slice(&state.gpr);
    let mut work=Pending{checked,memory,words,entry_flags:state.rflags,rip:state.rip,cut};
    let stop=if at==0 {work.head(budget)?}
        else if let Some(stop)=work.interior(at,budget)? {stop}
        else {work.head(budget-work.cut.used)?};
    let (flags,undefined)=work.flags();
    state.gpr.copy_from_slice(&work.words[..GPRS]);
    state.rflags=flags;
    state.rip=work.rip;
    Ok(Cut{stop,undefined_rflags:undefined,..work.cut})
}

struct Pending<'c,'m,'a> {
    checked:&'c Checked<'a>,
    memory:&'m Memory<'a>,
    words:[u64;WORDS],
    entry_flags:u64,
    rip:u64,
    cut:Cut,
}

impl Pending<'_,'_,'_> {
    fn flags(&self)->(u64,u64) {
        project_flags(self.entry_flags,&self.words[GPRS..WORDS_WITH_FLAGS])
    }

    fn transfer(&mut self,phase:usize,at:usize,k:u64)->Result<(),Error> {
        if k!=0 {
            let out=Execution::new(self.checked.plan.clone(),&self.words,Cursor{phase,at})
                .map_err(Error::Checked)?.grant(k);
            debug_assert_eq!((out.used,out.retired),(k,k));
            self.words.copy_from_slice(&out.words);
            self.cut.work+=out.work;
        }
        Ok(())
    }

    fn span(&mut self,at:usize,end:usize)->Result<(),Error> {
        let k=(end-at) as u64;
        self.transfer(BODY,at,k)?;
        self.cut.used+=k;
        self.cut.retired+=k;
        self.rip=self.checked.pcs[end];
        Ok(())
    }

    fn probe(&mut self,address:u64)->Result<u64,Fault> {
        let width=(self.checked.read_width.bits()/8) as usize;
        let mut bytes=[0;8];
        self.cut.read_attempts+=1;
        self.cut.owner_reads+=1;
        self.memory.read_into(address,&mut bytes[..width])?;
        self.cut.read_bytes+=width as u128;
        Ok(u64::from_le_bytes(bytes))
    }

    /// An independent interior binding uses its actual live operands and
    /// flags. Only verified observation boundaries split the transfer,
    /// never the intervening source instructions.
    fn interior(&mut self,mut at:usize,budget:u64)->Result<Option<Stop>,Error> {
        let k=self.checked;
        let used=self.cut.used;
        let fund=|spent:u64|usize::try_from(budget-(spent-used)).unwrap_or(usize::MAX);
        let branches=std::iter::once((k.count,Stop::Exhausted))
            .chain(k.exits.iter().map(|site|(site.branch,Stop::Found)));
        for (branch,stop) in branches {
            if at>branch.at {continue;}
            let end=branch.at+1;
            let cut=at+fund(self.cut.used).min(end-at);
            if at<=k.read_at && k.read_at<cut {
                let addr=dot(&k.addresses[at],&self.words,&mut self.cut.work);
                match self.probe(addr) {
                    Ok(value)=>self.words[SAMPLE]=value,
                    Err(fault)=>{
                        self.span(at,k.read_at)?;
                        self.cut.used+=1;
                        return Ok(Some(Stop::Memory(fault)));
                    }
                }
            }
            self.span(at,cut)?;
            if cut!=end {return Ok(Some(Stop::Budget));}
            if branch.exits(self.flags().0) {
                self.rip=branch.target;
                return Ok(Some(stop));
            }
            at=end;
        }
        let end=k.entries().len();
        let cut=at+fund(self.cut.used).min(end-at);
        self.span(at,cut)?;
        if cut!=end {return Ok(Some(Stop::Budget));}
        self.rip=k.pcs[0];
        Ok(None)
    }

    fn head(&mut self,budget:u64)->Result<Stop,Error> {
        if budget==0 {return Ok(Stop::Budget);}
        let k=self.checked;
        self.words[SAMPLE]=0;
        let n=k.entries().len() as u64;
        let loops=budget/n;
        let tail=budget%n;
        let count=dot(&k.remaining,&self.words,&mut self.cut.work);
        let possible=count.min(loops+u64::from(tail>k.read_at as u64));
        enum Event { Denied(Fault), Exit(usize) }
        let mut event=None;
        let mut final_reply=0;
        let mut last_completed=0;
        if possible!=0 {
            let mut addr=dot(&k.addresses[0],&self.words,&mut self.cut.work);
            let stride=dot(&k.advance_by,&self.words,&mut self.cut.work);
            let baseline=k.exits.iter().map(|site|dot(&site.observation,&self.words,&mut self.cut.work))
                .collect::<Vec<_>>();
            for rank in 0..possible {
                match self.probe(addr) {
                    Err(fault)=>{event=Some((rank,Event::Denied(fault)));break;}
                    Ok(reply)=>{
                        let funded=if rank<loops {n} else {tail};
                        let exit=k.exits.iter().zip(&baseline).take_while(|(site,_)|funded>site.branch.at as u64)
                            .position(|(site,&base)|{
                                self.cut.work.guard_terms+=1;
                                let zero=base.wrapping_add(reply.wrapping_mul(site.reply_coefficient))&site.mask==0;
                                site.branch.exits(u64::from(zero)<<6)
                            });
                        if exit.is_some() || rank==loops {final_reply=reply;}
                        if let Some(site)=exit {event=Some((rank,Event::Exit(site)));break;}
                        if rank<loops {last_completed=reply;}
                        if stride==0 {
                            // Every later observation is of the same stable
                            // owner bytes. Their paid prefix remains visible
                            // as logical attempts, not extra physical reads.
                            self.cut.read_attempts+=possible-1;
                            self.cut.read_bytes+=u128::from(possible-1)
                                *u128::from(k.read_width.bits()/8);
                            if possible>loops {final_reply=reply;}
                            break;
                        }
                    }
                }
                addr=addr.wrapping_add(stride);
            }
        }
        let completed=event.as_ref().map(|(rank,_)|*rank).unwrap_or(count.min(loops));
        let paid=completed*n;
        self.transfer(ADVANCE,0,completed)?;
        if completed!=0 && k.last_effect {
            self.words[SAMPLE]=last_completed;
            self.transfer(INSERT_LAST,0,1)?;
        }
        self.cut.used+=paid;
        self.cut.retired+=paid;
        self.words[SAMPLE]=final_reply;
        let available=budget-paid;
        let candidate=available.min(n) as usize;
        match event {
            Some((_,Event::Denied(fault)))=>{
                self.span(0,k.read_at)?;
                self.cut.used+=1;
                Ok(Stop::Memory(fault))
            }
            Some((_,Event::Exit(site)))=>{
                let exit=k.exits[site].branch;
                self.span(0,exit.at+1)?;
                self.rip=exit.target;
                Ok(Stop::Found)
            }
            _ if completed==count && candidate>k.count.at=>{
                self.span(0,k.count.at+1)?;
                self.rip=k.count.target;
                Ok(Stop::Exhausted)
            }
            _=>{
                self.span(0,candidate)?;
                debug_assert!(candidate<k.entries().len());
                Ok(Stop::Budget)
            }
        }
    }
}
