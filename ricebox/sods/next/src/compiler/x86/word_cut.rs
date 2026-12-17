//! Eliminate intermediate architectural states in bounded, quiet windows.
//! The representation is derived from meaning and live cut outputs, not
//! instruction identity or sampled initial states.
use std::collections::HashMap;

use crate::{compiler::wasm::word,model::circuit::{Op,Span,Term}};
use super::{ADD_FLAG,Arithmetic,BankSource,Base,DecodeError,FLAGS_LEFT,FLAGS_RIGHT,FLAGS_WIDTH,Flags,LOGICAL_FLAG,
    Logic,Meaning,SystemEffect,Value,WORDS,WORDS_WITH_FLAGS,XMM_WORDS,decode,profile};

/// Explicit artifact preparation limits. Exceeding one is not an x86 fault.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Limits {
    pub spans:usize,
    pub terms:usize,
}

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Error {
    Source(DecodeError),
    SpanLimit,
    TermLimit,
    ModuleSize,
}

pub(crate) struct Derived {
    pub(crate) pcs:Vec<u64>,
    pub(crate) spans:Vec<Span>,
    pub(crate) first_xmm:Vec<usize>,
    pub(crate) has_xmm:bool,
    pub(crate) first_undefined_flags:Option<u64>,
    pub(crate) terms:usize,
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum Edge {
    Syscall(Meaning),
    Decode(DecodeError),
    OtherEffect,
    UndefinedFlags,
    FileEnd,
}

pub(crate) struct Discovery {
    pub end:u64,
    pub scanned_bytes:usize,
    pub edge:Result<Edge,Error>,
}

fn next_span_count(count:usize,steps:usize,limits:Limits)->Result<usize,Error> {
    count.checked_add(steps)
        .filter(|&count|count<=limits.spans && count<=u32::MAX as usize)
        .ok_or(Error::SpanLimit)
}

/// Find the same-image scalar quiet scope and its first boundary. Failing
/// an explicit preparation limit is a refusal, never a scalar detour.
pub(crate) fn discover(code:crate::compiler::elf::Executable<'_>,limits:Limits)->Discovery {
    let mut reader=decode::Reader::new(code.bytes(),code.base());
    let (mut end,mut steps,mut count)=(code.base(),0,0);
    let edge=loop {
        let m=match reader.read() {
            Ok(Some(m))=>m,
            Ok(None)=>break Ok(Edge::FileEnd),
            Err(err)=>break Ok(Edge::Decode(err)),
        };
        if m.system==Some(SystemEffect::SystemCall64) {break Ok(Edge::Syscall(m));}
        if !m.is_quiet() {break Ok(Edge::OtherEffect);}
        if may_undefine_flags(m) {break Ok(Edge::UndefinedFlags);}
        steps+=1;
        count=match next_span_count(count,steps,limits) {
            Ok(n)=>n,
            Err(err)=>break Err(err),
        };
        if count>limits.terms {break Err(Error::TermLimit);}
        end=m.next_rip;
    };
    Discovery{end,scanned_bytes:reader.consumed(),edge}
}

fn may_undefine_flags(m:Meaning)->bool {m.flags.mask().undefined!=0}

/// Prepare every funded interval of a quiet source range, including
/// independent re-entry at any architectural instruction boundary.
pub fn compile(bytes:&[u8],base:u64,limits:Limits)->Result<Vec<u8>,Error> {
    let source=derive(bytes,base,limits)?;
    word::emit(&source.spans).ok_or(Error::ModuleSize)
}

pub(crate) fn derive(bytes:&[u8],base:u64,limits:Limits)->Result<Derived,Error> {
    let end=profile::scope_end(base,bytes.len()).map_err(Error::Source)?;
    let mut decode=decode::Reader::new(bytes,base);
    let mut effects=Vec::new();
    let mut cardinality=0usize;
    let mut first_undefined_flags=None;
    while let Some(effect)=decode.read().map_err(Error::Source)? {
        if !effect.is_quiet() && !matches!(effect.system,Some(SystemEffect::XmmWords(_))) {
            return Err(Error::Source(DecodeError::EffectBoundary{pc:effect.pc}));
        }
        cardinality=next_span_count(cardinality,effects.len()+1,limits)?;
        if first_undefined_flags.is_none() && may_undefine_flags(effect) {
            first_undefined_flags=Some(effect.pc);
        }
        effects.push(effect);
    }
    if cardinality>limits.terms {return Err(Error::TermLimit);}
    let mut spans=Vec::new();
    spans.try_reserve_exact(cardinality).map_err(|_|Error::SpanLimit)?;
    let mut first_xmm=vec![effects.len();effects.len()+1];
    for (i,effect) in effects.iter().enumerate().rev() {
        first_xmm[i]=if matches!(effect.system,Some(SystemEffect::XmmWords(_))) {i} else {first_xmm[i+1]};
    }
    let has_xmm=first_xmm[0]<effects.len();
    let mut charged=0usize;
    for start in 0..effects.len() {
        let mut builder=Builder::default();
        let mut state=vec![0;WORDS_WITH_FLAGS+if has_xmm {XMM_WORDS}else{0}];
        for (i,s) in state[..WORDS].iter_mut().enumerate() {*s=builder.intern(Term::Input(i as u32))?;}
        state[WORDS..WORDS_WITH_FLAGS].fill(builder.intern(Term::Constant(0))?);
        for (i,s) in state[WORDS_WITH_FLAGS..].iter_mut().enumerate() {
            *s=builder.intern(Term::Input((WORDS+i) as u32))?;
        }
        for &effect in &effects[start..] {
            state=builder.substitute(effect,&state)?;
            let span=builder.live(&state);
            charged=charged.checked_add(span.terms.len()).filter(|&n|n<=limits.terms)
                .ok_or(Error::TermLimit)?;
            spans.push(span);
        }
    }
    let mut pcs=effects.iter().map(|m|m.pc).collect::<Vec<_>>();
    pcs.push(end);
    Ok(Derived{pcs,spans,first_xmm,has_xmm,first_undefined_flags,terms:charged})
}

#[derive(Default)]
struct Builder {
    terms:Vec<Term>,
    ids:HashMap<Term,u32>,
}

impl Builder {
    fn intern(&mut self,node:Term)->Result<u32,Error> {
        if let Some(&index)=self.ids.get(&node) {return Ok(index);}
        let index=u32::try_from(self.terms.len()).map_err(|_|Error::TermLimit)?;
        self.terms.push(node);
        self.ids.insert(node,index);
        Ok(index)
    }

    fn literal(&mut self,c:u64)->Result<u32,Error> {self.intern(Term::Constant(c))}

    fn binary(&mut self,op:Op,mut a:u32,mut b:u32)->Result<u32,Error> {
        let constant=|k:u32|match self.terms[k as usize] {
            Term::Constant(c)=>Some(c),_=>None,
        };
        let (left,right)=(constant(a),constant(b));
        if let (Some(x),Some(y))=(left,right) {return self.literal(op.apply(x,y));}
        let with_const=if let Some(c)=right {Some((c,a))}
            else if op.commutative() {left.map(|c|(c,b))} else {None};
        if let Some((c,v))=with_const {
            match (op,c) {
                (Op::Mul|Op::And,0)|(Op::Or,u64::MAX)=>return self.literal(c),
                (Op::Add|Op::Sub|Op::Xor|Op::Or|Op::Shl|Op::ShrS,0)
                    |(Op::Mul,1)|(Op::And,u64::MAX)=>return Ok(v),
                _=>(),
            }
        }
        if a==b {
            match op {
                Op::And|Op::Or=>return Ok(a),
                Op::Sub|Op::Xor=>return self.literal(0),
                _=>(),
            }
        }
        if op.commutative() && a>b {std::mem::swap(&mut a,&mut b);}
        self.intern(Term::Binary(op,a,b))
    }

    fn value(&mut self,v:Value,state:&[u32],m:Meaning)->Result<u32,Error> {
        match v {
            Value::Register(r)=>Ok(state[r.index()]),
            Value::Immediate(c)=>self.literal(c),
            Value::EffectiveAddress(a)=>{
                let disp=a.displacement as u64;
                let base=match a.base {
                    Base::None=>self.literal(disp)?,
                    Base::NextRip=>self.literal(m.next_rip.wrapping_add(disp))?,
                    Base::Register(r)=>{
                        let delta=self.literal(disp)?;
                        self.binary(Op::Add,state[r.index()],delta)?
                    }
                };
                if let Some(i)=a.index {
                    let scale=self.literal(i.multiplier)?;
                    let offset=self.binary(Op::Mul,state[i.reg.index()],scale)?;
                    self.binary(Op::Add,base,offset)
                } else {Ok(base)}
            }
            Value::SignExtend{register,from}=>{
                let shift=self.literal(64-from.bits())?;
                let shifted=self.binary(Op::Shl,state[register.index()],shift)?;
                self.binary(Op::ShrS,shifted,shift)
            }
            Value::Arithmetic{op,left,right}=>{
                let a=self.value(left.into(),state,m)?;
                let b=self.value(right.into(),state,m)?;
                let op=match op {Arithmetic::Add=>Op::Add,Arithmetic::Subtract=>Op::Sub};
                self.binary(op,a,b)
            }
            Value::Logic{op,left,right}=>{
                let a=self.value(left.into(),state,m)?;
                let b=self.value(right.into(),state,m)?;
                let op=match op {Logic::And=>Op::And,Logic::Or=>Op::Or,Logic::Xor=>Op::Xor};
                self.binary(op,a,b)
            }
            Value::Loaded=>Err(Error::Source(DecodeError::UnrepresentableEffect{pc:m.pc})),
        }
    }

    fn substitute(&mut self,m:Meaning,entry:&[u32])->Result<Vec<u32>,Error> {
        let mut after=entry.to_vec();
        if let Some(SystemEffect::XmmWords(writes))=m.system {
            for w in writes {
                after[WORDS_WITH_FLAGS+w.dst.index()]=match w.source {
                    BankSource::Gpr(r)=>entry[r.index()],
                    BankSource::Xmm(r)=>entry[WORDS_WITH_FLAGS+r.index()],
                    BankSource::Constant(v)=>self.literal(v)?,
                };
            }
        }
        for w in m.writes.into_iter().flatten() {
            let dst=w.register.index();
            let value=self.value(w.value,entry,m)?;
            let mask=self.literal(w.width.mask())?;
            let part=self.binary(Op::And,value,mask)?;
            let keep=self.literal(w.width.write_keep_mask())?;
            let old=self.binary(Op::And,entry[dst],keep)?;
            after[dst]=self.binary(Op::Or,old,part)?;
        }
        match m.flags {
            Flags::Preserve=>(),
            Flags::Arithmetic{op,width,left,right}=>{
                after[FLAGS_LEFT]=self.value(left.into(),entry,m)?;
                after[FLAGS_RIGHT]=self.value(right.into(),entry,m)?;
                after[FLAGS_WIDTH]=self.literal(width.bits()|if op==Arithmetic::Add {ADD_FLAG} else {0})?;
            }
            Flags::Logic{width,value}=>{
                after[FLAGS_LEFT]=self.value(value,entry,m)?;
                after[FLAGS_RIGHT]=self.literal(0)?;
                after[FLAGS_WIDTH]=self.literal(LOGICAL_FLAG|width.bits())?;
            }
        }
        Ok(after)
    }

    fn live(&self,outputs:&[u32])->Span {
        let mut demanded=vec![false;self.terms.len()];
        for &root in outputs {demanded[root as usize]=true;}
        // Children precede all parents. The backwards pass visits each
        // dependency once; it never fills a hole with an unknown value.
        for (i,&term) in self.terms.iter().enumerate().rev() {
            if demanded[i] {
                if let Term::Binary(_,x,y)=term {
                    demanded[x as usize]=true;
                    demanded[y as usize]=true;
                }
            }
        }
        let mut map=vec![0;self.terms.len()];
        let mut terms=Vec::new();
        for (i,&term) in self.terms.iter().enumerate() {
            if demanded[i] {
                map[i]=terms.len() as u32;
                terms.push(match term {
                    Term::Binary(op,x,y)=>Term::Binary(op,map[x as usize],map[y as usize]),
                    _=>term,
                });
            }
        }
        Span{terms,outputs:outputs.iter().map(|&index|map[index as usize]).collect()}
    }
}
