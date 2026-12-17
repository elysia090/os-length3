//! Translate an ordered finite read window with an optional trailing store.
use crate::{compiler::{self,CompileError,elf::Executable},model::{Algebra,Artifact,Cell,Phase,Row,Source,WASM_PAGE}};
use std::collections::BTreeMap;
use super::{DecodeError,Flags,Flow,Meaning,RegisterWrite,Value,WORDS,WORDS_WITH_FLAGS,Width,affine,decode,profile,word_cut::Limits};

pub(crate) const FIRST_REPLY:usize=WORDS_WITH_FLAGS;

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum WindowError { Decode(DecodeError), Compile(CompileError), Effect{pc:u64}, NoReads, SpanLimit, TermLimit }

pub(crate) struct SourceRead {
    pub at:usize,
    pub width:Width,
    pub address:Row,
}

#[derive(Clone,Copy)]
pub(crate) struct TrailingStore {
    pub at:usize,
    pub width:Width,
    pub address:usize,
    pub value:usize,
}

pub(crate) struct Normalized {
    pub source:Source,
    pub pcs:Vec<u64>,
    pub reads:Vec<SourceRead>,
    pub store:Option<TrailingStore>,
}

pub fn compile(bytes:&[u8],base:u64)->Result<Artifact,WindowError> {
    compiler::compile(&normalize(bytes,base)?.source).map_err(WindowError::Compile)
}

pub(crate) fn normalize(bytes:&[u8],base:u64)->Result<Normalized,WindowError> {
    let end=profile::scope_end(base,bytes.len()).map_err(WindowError::Decode)?;
    let mut parser=decode::Reader::new(bytes,base);
    let mut semantics=Vec::new();
    let mut num_reads=0usize;
    let mut trailing=None;
    while let Some(m)=parser.read().map_err(WindowError::Decode)? {
        let mut quiet=m;
        quiet.load=None;quiet.store=None;
        if trailing.is_some() || !quiet.is_quiet() {
            return Err(WindowError::Effect{pc:m.pc});
        }
        if let Some(store)=m.store {
            if m.load.is_some() || m.writes!=[None,None] || m.flags!=Flags::Preserve {
                return Err(WindowError::Effect{pc:m.pc});
            }
            let address=FIRST_REPLY+num_reads;
            trailing=Some(TrailingStore{at:semantics.len(),width:store.width,address,value:address+1});
        }
        if m.load.is_some() {num_reads+=1;}
        semantics.push(m);
    }
    if num_reads==0 {return Err(WindowError::NoReads);}
    let words=layout(num_reads,if trailing.is_some(){2}else{0})?;
    let mut reads=Vec::with_capacity(num_reads);
    let mut pcs=Vec::with_capacity(semantics.len()+1);
    let mut cells=Vec::with_capacity(semantics.len());
    for (at,mut m) in semantics.into_iter().enumerate() {
        pcs.push(m.pc);
        let cell=if let Some(load)=m.load {
            m.writes=[Some(load_write(m)?),None];
            let slot=FIRST_REPLY+reads.len();
            reads.push(SourceRead{at,width:load.width,address:affine::address(words,load.address,m.next_rip)});
            affine::lower_sample(m,words,slot)
        } else if let Some(store)=trailing.filter(|s|s.at==at) {
            affine::trailing_store(m,words,[store.address,store.value])
        } else {affine::lower(m,words,Algebra::Affine)};
        cells.push(cell.map_err(WindowError::Decode)?);
    }
    pcs.push(end);
    Ok(Normalized{source:Source{words,algebra:Algebra::Affine,phases:vec![Phase{next:None,cells}]},pcs,reads,store:trailing})
}

fn layout(replies:usize,extra:usize)->Result<usize,WindowError> {
    let bad=WindowError::Compile(CompileError::Workspace);
    let words=FIRST_REPLY.checked_add(replies).and_then(|n|n.checked_add(extra)).ok_or(bad.clone())?;
    let d=words.checked_add(1).ok_or(bad.clone())?;
    if d.checked_add(2).and_then(|n|d.checked_mul(n)).and_then(|n|n.checked_mul(8)).is_none_or(|m|m>WASM_PAGE) {
        return Err(bad);
    }
    Ok(words)
}

fn load_write(m:Meaning)->Result<RegisterWrite,WindowError> {
    let bad=WindowError::Effect{pc:m.pc};
    let (Some(load),[Some(mut w),None])=(m.load,m.writes) else {return Err(bad);};
    // The exact-width owner reply is already zero-extended. A partial
    // destination merge needs another representation, not this proof.
    if m.flags!=Flags::Preserve || w.value!=Value::Loaded
        || !matches!(w.width,Width::Dword|Width::Qword) || load.width.bits()>w.width.bits()
    {return Err(bad);}
    w.width=Width::Qword;
    Ok(w)
}

pub(crate) fn automatic_root(m:Meaning)->bool {
    m.flow==Flow::Continue && m.system.is_none() && m.store.is_none() && m.load.is_some()
}

#[derive(Clone,Debug,PartialEq,Eq)]
pub(crate) enum End {
    Next, Series{exit:u64}, FileEnd, Decode(DecodeError), Outside(WindowError),
    NeedsReply{producer:u64,coefficient:u64},
}

pub(crate) struct Discovery {
    pub(crate) end:u64,
    pub(crate) scanned_bytes:usize,
    pub(crate) coefficient_terms:u128,
    pub(crate) key_lookups:u128,
    pub(crate) logical_reads:usize,
    pub(crate) stop:Result<End,WindowError>,
}

/// Advance one coefficient column per sampled owner input. Constant and
/// incoming-GPR components are not needed to recognize this independence.
struct ReplyColumn { producer:u64, gpr:[u64;WORDS] }

fn project(row:&[u64],col:&[u64;WORDS],terms:&mut u128)->u64 {
    *terms+=WORDS as u128;
    row.iter().zip(col).fold(0u64,|a,(&x,&y)|a.wrapping_add(x.wrapping_mul(y)))
}

fn advance(cols:&mut [ReplyColumn],cell:&Cell,terms:&mut u128) {
    match cell {
        Cell::Write{dst,row} if *dst<WORDS=>{
            for c in cols {c.gpr[*dst]=project(row,&c.gpr,terms);}
        }
        Cell::Write{..}=>{}, // A flag snapshot is not an address operand.
        Cell::Transfer{matrix}=>{
            let d=FIRST_REPLY+1;
            for c in cols {
                let old=c.gpr;
                for (dst,row) in c.gpr.iter_mut().zip(matrix.chunks_exact(d)) {
                    *dst=project(row,&old,terms);
                }
            }
        }
        Cell::Request{..}|Cell::Redirect{..}|Cell::CloseWhen{..}=>unreachable!("local affine source"),
    }
}

type EntryRow = [u64; WORDS+1];
type EntryRows = [EntryRow; WORDS];
type Key = (u64, EntryRow);

/// Compared in full, not a digest. The address is already pulled back
/// to the same root: homogeneous coordinate at the end.
pub(crate) fn alias_key(width:Width,row:&[u64])->Key {
    let mut root=[0;WORDS+1];
    root[..WORDS].copy_from_slice(&row[..WORDS]);
    root[WORDS]=*row.last().expect("homogeneous address row");
    (width.bits(),root)
}

struct Aliases {
    rows:EntryRows,
    classes:BTreeMap<Key,usize>,
}

impl Aliases {
    fn new()->Self {
        let mut rows=[[0;WORDS+1];WORDS];
        for (i,row) in rows.iter_mut().enumerate() {row[i]=1;}
        Self{rows,classes:BTreeMap::new()}
    }

    fn rooted(row:&[u64],rows:&EntryRows,terms:&mut u128)->EntryRow {
        let mut out=[0;WORDS+1];
        out[WORDS]=*row.last().expect("homogeneous row");
        *terms+=(WORDS*(WORDS+1)) as u128;
        for (&k,x) in row.iter().zip(rows) {
            for (y,&v) in out.iter_mut().zip(x) {*y=y.wrapping_add(k.wrapping_mul(v));}
        }
        out
    }

    fn advance(&mut self,cell:&Cell,terms:&mut u128) {
        match cell {
            Cell::Write{dst,row} if *dst<WORDS=>self.rows[*dst]=Self::rooted(row,&self.rows,terms),
            Cell::Transfer{matrix}=>{
                let before=self.rows;
                for (dst,row) in self.rows.iter_mut().zip(matrix.chunks_exact(FIRST_REPLY+1)) {
                    *dst=Self::rooted(row,&before,terms);
                }
            }
            _=>{},
        }
    }

    fn receive(&mut self,row:&[u64],width:Width,dst:usize,fresh:usize,terms:&mut u128)->usize {
        let rooted=Self::rooted(row,&self.rows,terms);
        self.rows[dst]=[0;WORDS+1];
        *self.classes.entry(alias_key(width,&rooted)).or_insert(fresh)
    }
}

/// Recognize one contiguous affine cohort before compiling any Wasm.
/// A nonzero coefficient rules out this freely varying reply certificate,
/// not every faster resolution of the actual owner/alias relation.
pub(crate) fn discover(code:Executable<'_>,limits:Limits)->Discovery {
    recognize::<false>(code,limits)
}

pub(crate) fn discover_rooted(code:Executable<'_>,limits:Limits)->Discovery {
    recognize::<true>(code,limits)
}

fn recognize<const ROOT:bool>(code:Executable<'_>,limits:Limits)->Discovery {
    let mut reader=decode::Reader::new(code.bytes(),code.base());
    let mut cols:Vec<ReplyColumn>=Vec::new();
    let mut alias=ROOT.then(Aliases::new);
    let (mut logical_reads,mut key_lookups)=(0usize,0u128);
    let mut end=code.base();
    let (mut cells,mut address_rows,mut terms)=(0usize,0usize,0u128);
    let stop=loop {
        let m=match reader.read() {
            Ok(Some(m))=>m,
            Ok(None)=>break Ok(End::FileEnd),
            Err(e)=>break Ok(End::Decode(e)),
        };
        if automatic_root(m) {
            let w=match load_write(m) {Ok(w)=>w,Err(e)=>break Ok(End::Outside(e))};
            let load=m.load.expect("ordinary read");
            let addr=affine::address(FIRST_REPLY,load.address,m.next_rip);
            if let Some((producer,coefficient))=cols.iter().find_map(|c| {
                let a=project(&addr,&c.gpr,&mut terms);
                (a!=0).then_some((c.producer,a))
            }) {break Ok(End::NeedsReply{producer,coefficient});}
            let dst=w.register.index();
            let class=if let Some(a)=alias.as_mut() {
                key_lookups+=1;
                a.receive(&addr,load.width,dst,cols.len(),&mut terms)
            } else {cols.len()};
            for c in &mut cols {c.gpr[dst]=0;}
            if class==cols.len() {cols.push(ReplyColumn{producer:m.pc,gpr:[0;WORDS]});}
            cols[class].gpr[dst]=1;
            logical_reads+=1;
            let Some(t)=address_rows.checked_add(cells+1) else {break Err(WindowError::SpanLimit);};
            address_rows=t;
        } else if m.is_quiet() {
            let Ok(cell)=affine::lower(m,FIRST_REPLY,Algebra::Affine) else {break Ok(End::Next);};
            advance(&mut cols,&cell,&mut terms);
            if let Some(a)=alias.as_mut() {a.advance(&cell,&mut terms);}
        } else {
            // The same decoded edge can close a one-load recurrence. Its
            // live reply and all rank conditions are independently proved.
            if logical_reads==1 && super::read_series::backedge(code.base(),m).is_some_and(|(_,zero)|zero) {
                break Ok(End::Series{exit:m.next_rip});
            }
            break Ok(End::Next);
        }
        cells+=1;
        // Count committed source cells and the exact per-entry address rows
        // that the existing verifier stores. Word dimensions are checked
        // against the same fixed Wasm workspace as normalize().
        if cells.checked_add(address_rows).is_none_or(|n|n>limits.spans) {
            break Err(WindowError::SpanLimit);
        }
        let words=match layout(logical_reads,0) {Ok(n)=>n,Err(e)=>break Err(e)};
        if address_rows.checked_mul(words+1).is_none_or(|n|n>limits.terms) {
            break Err(WindowError::TermLimit);
        }
        end=m.next_rip;
    };
    Discovery{end,scanned_bytes:reader.consumed(),coefficient_terms:terms,key_lookups,logical_reads,stop}
}
