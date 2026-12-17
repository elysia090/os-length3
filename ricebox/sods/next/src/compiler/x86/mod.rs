//! Translate one immutable x86 scope into the compiler's normal Source.
mod affine;
mod decode;
mod meaning;
mod profile;
pub(crate) mod protected;
pub mod read_series;
pub mod counted_read;
pub mod ordered_records;
pub mod repeated;
pub(crate) mod ranked;
pub mod read_window;
pub mod scatter;
pub mod write_series;
pub mod word_cut;
mod views;
pub(crate) mod syscall;

use crate::model::{Algebra, Cursor, Phase, Source};
use views::Projection;

pub use meaning::{Address, Arithmetic, BankSource, BankWrite, Base, ClearedFlag, Condition, ControlAccess, ControlRegister, Operand, FlagMask, Flags, FlagsStack, Flow, Gpr, Load, Logic, Meaning, RegisterAccess, RegisterWrite, ReturnFrame, ScaledIndex, SegmentRegister, Select, SelectSource, Store, SynchronousFault, SystemEffect, TableRegister, Value, X87ControlOp, XMM_WORDS, XmmWord};
pub use profile::{DecodeError, Outside, Width, WORDS};
pub(crate) use meaning::{arithmetic_flags, logical_flags};
pub(crate) const LOGICAL_FLAG: u64 = 1<<8;
pub(crate) const ADD_FLAG: u64 = 1<<9;

// One optional simultaneous snapshot of the most recent flag producer.
// Width zero means no producer since the owner's exact live entry.
pub(crate) const FLAGS_LEFT: usize = WORDS;
pub(crate) const FLAGS_RIGHT: usize = FLAGS_LEFT + 1;
pub(crate) const FLAGS_WIDTH: usize = FLAGS_RIGHT + 1;
pub(crate) const WORDS_WITH_FLAGS: usize = FLAGS_WIDTH + 1;

// An observable memory action, like delayed flags, is represented by the
// exact prestate values the transfer projects, not an ISA opcode at runtime.
pub(crate) const FRONTIER_ADDRESS:usize = WORDS;
pub(crate) const FRONTIER_VALUE:usize = FRONTIER_ADDRESS+1;
pub(crate) const FRONTIER_READ:usize = FRONTIER_VALUE+1;
pub(crate) const WORDS_WITH_FRONTIER:usize = FRONTIER_READ+1;
pub(crate) const FRONTIER_FLAG_SLOTS:[usize;3]=[
    WORDS_WITH_FRONTIER,WORDS_WITH_FRONTIER+1,WORDS_WITH_FRONTIER+2,
];

pub(crate) fn frontier_words(m:Meaning)->usize {
    WORDS_WITH_FRONTIER+if m.flags==Flags::Preserve {0} else {FRONTIER_FLAG_SLOTS.len()}
}

#[derive(Clone, Debug)]
pub struct Image {
    bytes: Box<[u8]>,
    pc: Vec<u64>, // includes the exclusive stop address
    source: Source,
    projection:Projection,
}

/// The first instruction meaning, independently of affine admission.
pub fn meaning(bytes: &[u8], pc: u64) -> Result<Meaning, DecodeError> {
    let m=decode::Reader::new(bytes,pc).read()?.ok_or(DecodeError::Empty)?;
    profile::scope_end(pc,(m.next_rip-pc) as usize)?;
    Ok(m)
}

/// Lower one nonquiet meaning into the same checked kernel as a quiet
/// scope. Its outputs are tentative registers and, if present, the exact
/// store address and value. A Source alone conveys no executable authority.
pub fn frontier_source(m:Meaning)->Result<Source,DecodeError> {
    if m.system==Some(SystemEffect::SystemCall64) {
        return syscall::source(m);
    }
    if let Some(SystemEffect::XmmStore{address,low})=m.system {
        if m.flags!=Flags::Preserve || m.writes!=[None,None] || m.load.is_some()
            || m.store.is_some() || m.flow!=Flow::Continue || low.index()%2!=0
        {return Err(DecodeError::UnrepresentableEffect{pc:m.pc});}
        let cell=affine::wide_store_address(m,address)?;
        return Ok(Source{words:WORDS_WITH_FRONTIER,algebra:Algebra::Affine,
            phases:vec![Phase{next:None,cells:vec![cell]}]});
    }
    if m.system==Some(SystemEffect::FsQualifiedLoad) {
        let (Some(load),[Some(w),None])=(m.load,m.writes) else {
            return Err(DecodeError::UnrepresentableEffect{pc:m.pc});
        };
        if w.value!=Value::Loaded || w.width!=load.width || m.flow!=Flow::Continue
            || m.store.is_some() || m.flags!=Flags::Preserve
        {return Err(DecodeError::UnrepresentableEffect{pc:m.pc});}
    }
    if m.is_quiet() || m.system.is_some_and(|effect|effect!=SystemEffect::FsQualifiedLoad)
        || matches!(m.flow,Flow::Return { .. })
        || matches!(m.flow,Flow::IndirectNear(target) if !indirect_frontier(m,target))
        || (m.flags!=Flags::Preserve && (m.load.is_none() || m.store.is_some() || m.flow!=Flow::Continue))
    {
        return Err(DecodeError::UnrepresentableEffect{pc:m.pc});
    }
    let phases=affine::frontier(m)?.into_iter()
        .map(|cell|Phase{next:None,cells:vec![cell]}).collect();
    Ok(Source {words:frontier_words(m),algebra:Algebra::Affine,phases})
}

/// Only one exact source read can supply a memory-bound target, with
/// distinct simultaneous GPR writes and no store or flag side effects.
fn indirect_frontier(m:Meaning,target:Operand)->bool {
    if m.flags!=Flags::Preserve || m.store.is_some() {return false;}
    match (target,m.load) {
        (Operand::Loaded,Some(Load{width:Width::Qword,..}))=>{
            !matches!(m.writes,[Some(a),Some(b)] if a.register==b.register)
        }
        (Operand::Register(_) | Operand::Immediate(_),None)=>m.writes==[None,None],
        _=>false,
    }
}

/// Admission partitions the entire byte scope or rejects it. The caller
/// authorizes executable pages and supplies an immutable byte snapshot;
/// this function does not fetch beyond that scope.
pub fn decode(bytes: &[u8], base: u64) -> Result<Image, DecodeError> {
    let end = profile::scope_end(base, bytes.len())?;
    let mut reader = decode::Reader::new(bytes, base);
    let mut pc = Vec::new();
    let mut located = Vec::new();
    let mut words = WORDS;
    while let Some(decoded) = reader.read()? {
        if !decoded.is_quiet() {return Err(DecodeError::EffectBoundary {pc:decoded.pc});}
        pc.push(decoded.pc);
        if decoded.flags != Flags::Preserve {
            words = WORDS_WITH_FLAGS;
        }
        located.push(decoded);
    }
    pc.push(end);
    let rows=|algebra|located.iter().copied()
        .map(|m|affine::lower(m,words,algebra)).collect::<Result<_,_>>();
    let (algebra,cells,projection)=match rows(Algebra::Affine) {
        Ok(cells)=>(Algebra::Affine,cells,Projection::default()),
        Err(arithmetic)=>match rows(Algebra::BitLinear) {
            Ok(cells)=>(Algebra::BitLinear,cells,Projection::default()),
            Err(_)=>{
                let (cells,projection)=views::lower(&located,words).map_err(|failure|
                    if matches!(failure,DecodeError::ViewDependency{..}) {failure} else {arithmetic})?;
                (Algebra::Affine,cells,projection)
            }
        },
    };
    Ok(Image {
        bytes: bytes.into(),
        pc,
        projection,
        source: Source {
            words,
            algebra,
            phases: vec![Phase { next: None, cells }],
        },
    })
}

impl Image {
    /// The normalized row may have a strict projection at a real cut. Its
    /// metadata is derived from this immutable source, never the candidate.
    pub(crate) fn project_gprs(&self,start:usize,cut:usize,gpr:[u64;WORDS])->[u64;WORDS] {
        self.projection.apply(start,cut,gpr)
    }

    pub fn source(&self) -> &Source {
        &self.source
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Immutable instruction-start addresses, with no interior entry.
    pub fn entries(&self) -> &[u64] {
        &self.pc[..self.pc.len() - 1]
    }

    pub fn end(&self) -> u64 {
        self.pc[self.pc.len() - 1]
    }

    /// The end sentinel is observable but is not an instruction entry.
    pub fn entry(&self, rip: u64) -> Option<Cursor> {
        self.entries()
            .binary_search(&rip)
            .ok()
            .map(|at| Cursor { phase: 0, at })
    }

    pub fn rip(&self, pc: Cursor) -> Option<u64> {
        if pc.phase == 0 { self.pc.get(pc.at).copied() } else { None }
    }
}
