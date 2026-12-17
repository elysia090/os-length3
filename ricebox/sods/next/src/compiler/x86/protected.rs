//! Initial nonvirtualized boot profiles over shared decoded meanings.
//! Project a quiet cell or one observed effect in a common algebra.

use crate::model::{Algebra,Cell};
use super::{affine, decode::Reader, Address, Base, ClearedFlag, Condition, ControlAccess, DecodeError, Flags, FlagsStack, Flow, Meaning, RegisterWrite, ReturnFrame, SegmentRegister, Select, SelectSource, SynchronousFault, SystemEffect, TableRegister, Value, Width, X87ControlOp};

pub(crate) const IF: u32 = 1 << 9;
pub(crate) const DF: u32 = 1 << 10;
const GPRS: usize = 8;
pub(crate) const DF_SLOT: usize = GPRS;
pub(crate) const IF_SLOT: usize = DF_SLOT + 1;
pub(crate) const MEMORY_ADDRESS: usize = IF_SLOT + 1;
pub(crate) const MEMORY_VALUE: usize = MEMORY_ADDRESS + 1;
pub(crate) const FLAG_SNAPSHOT: usize = MEMORY_VALUE + 1;
pub(crate) const WORDS: usize = FLAG_SNAPSHOT + 3;
pub(crate) const WIDE_WORDS:usize=WORDS+8;

mod knowledge;
pub(crate) use knowledge::Known;
pub use knowledge::KnownWord;

#[derive(Clone,Copy)]
pub(crate) enum Layout { Narrow, Wide }

impl Layout {
    pub(crate) const fn slot(self,base:usize)->usize {
        match self {Self::Narrow=>base,Self::Wide=>base+8}
    }
    pub(crate) const fn words(self)->usize {self.slot(WORDS)}
}

#[derive(Clone, Copy)]
pub(crate) enum ReadTarget { Gpr(RegisterWrite), FlagsImage, Select(Select) }

#[derive(Clone, Copy)]
pub(crate) enum WriteSource { Projected, FlagsImage }

#[derive(Clone,Copy)]
pub(crate) enum X87Target { Ax, Memory { stack:bool } }

#[derive(Clone, Copy)]
pub(crate) enum Effect {
    Read { target: ReadTarget, stack: bool, advance: bool },
    Write { source: WriteSource, stack: bool, advance: bool, control: bool },
    Return { frame: ReturnFrame },
    Branch { condition: Condition, taken: u32 },
    Select(Select),
    CompareExchange8 { stack: bool },
    Control(ControlAccess),
    CpuId,
    X87Reset,
    X87Read(X87Target),
    Fault(SynchronousFault),
    ReadTable { table: TableRegister, stack: bool },
    LoadSegment { register: SegmentRegister },
}

#[derive(Clone, Copy)]
pub(crate) enum After {
    Next(u32),
    Effect { next: u32, action: Effect },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outside {
    Opcode(u8),
    Privilege,
    InstructionWindow { need: usize },
    Encoding,
    LongEffect(u8),
}

pub(crate) fn flag_slot(flag: ClearedFlag, selector: u16, flags: u32) -> Result<usize, Outside> {
    match flag {
        ClearedFlag::Direction=>Ok(DF_SLOT),
        ClearedFlag::Interrupt if u32::from(selector & 3) <= ((flags >> 12) & 3)=>Ok(IF_SLOT),
        ClearedFlag::Interrupt=>Err(Outside::Privilege),
    }
}

/// Decode the byte meaning and observation boundary once. A checked range
/// then selects one algebra common to its normalized operations.
#[derive(Clone, Copy)]
pub(crate) struct Operation {
    transfer: Transfer,
    layout:Layout,
    pub(crate) after: After,
    pub(crate) opcode: u8,
}

#[derive(Clone, Copy)]
enum Transfer {
    Quiet(Meaning),
    Sample { values: [Option<(usize,Value)>;2], next_rip: u64 },
}

impl Operation {
    /// Replace a proved unavailable x87 effect before lowering any
    /// effective address. All other normalized effects are unchanged.
    pub(crate) fn x87_gate(mut self,unavailable:bool)->Self {
        if unavailable && let After::Effect {next,action:Effect::X87Reset|Effect::X87Read(_)}=self.after {
            self.transfer=Transfer::Sample {values:[None,None],next_rip:u64::from(next)};
            self.after=After::Effect {next,action:Effect::Fault(SynchronousFault::DeviceNotAvailable)};
        }
        self
    }

    pub(crate) fn lower(self,algebra:Algebra) -> Option<Cell> {
        let words=self.layout.words();
        match self.transfer {
            Transfer::Quiet(m) => {
                let at=self.layout.slot(FLAG_SNAPSHOT);
                affine::lower_with_flags(m,words,algebra,[at,at+1,at+2]).ok()
            }
            Transfer::Sample { values,next_rip } =>
                affine::projected(words,algebra,next_rip,values.into_iter().flatten()),
        }
    }

    pub(crate) fn prove(self,algebra:Algebra,cell:&Cell,before:Known)->Option<Known> {
        match self.transfer {
            Transfer::Sample {..}=>match self.after {
                After::Next(_)=>Some(before),
                After::Effect {action:Effect::LoadSegment {..},..} =>
                    before.observes(cell,algebra,self.layout.slot(MEMORY_VALUE),16).then_some(before),
                After::Effect {action:Effect::Read {target:ReadTarget::Gpr(_),advance:false,..},..} =>
                    before.observes(cell,algebra,self.layout.slot(MEMORY_ADDRESS),64).then_some(before),
                // Other wide effects must declare their demanded observations.
                After::Effect {..}=>None,
            },
            Transfer::Quiet(m)=>knowledge::prove(m,algebra,cell,before),
        }
    }
}

pub(crate) fn decode(bytes: &[u8], eip: u32, selector: u16, flags: u32,layout:Layout)
    -> Result<Operation, Outside>
{
    let opcode = *bytes.first().ok_or(Outside::InstructionWindow { need: 1 })?;
    let mut reader=match layout {
        Layout::Narrow=>Reader::protected32(bytes,eip),
        Layout::Wide=>Reader::new(bytes,u64::from(eip)),
    };
    let meaning=reader.read().map_err(|error|match error {
        DecodeError::Truncated{need,..}=>Outside::InstructionWindow { need },
        DecodeError::OutsideProfile{..}=>Outside::Opcode(opcode),
        _=>Outside::Encoding,
    })?.ok_or(Outside::InstructionWindow{need:1})?;
    let (transfer,after)=if let Some(SystemEffect::ClearFlag(flag))=meaning.system {
        let dst=layout.slot(flag_slot(flag,selector,flags)?);
        let clear=Transfer::Sample {values:[Some((dst,Value::Immediate(0))),None],next_rip:meaning.next_rip};
        (clear,After::Next(fallthrough(meaning)?))
    } else {
        match layout {
            Layout::Narrow=>describe(meaning,selector,opcode)?,
            Layout::Wide=>match meaning.system {
                Some(effect @ SystemEffect::LoadSegment16 { .. })=>system(meaning,effect,selector,layout)?,
                None if meaning.is_quiet()=>(Transfer::Quiet(meaning),After::Next(fallthrough(meaning)?)),
                None if meaning.load.is_some()=>memory_read(meaning,layout)
                    .map_err(|_|Outside::LongEffect(opcode))?,
                _=>return Err(Outside::LongEffect(opcode)),
            },
        }
    };
    Ok(Operation {transfer,layout,after,opcode})
}

#[cfg(test)]
pub(crate) fn lower(bytes:&[u8], eip:u32,selector:u16,flags:u32)->Result<(Cell,After),Outside> {
    let op=decode(bytes,eip,selector,flags,Layout::Narrow)?;
    Ok((op.lower(Algebra::Affine).ok_or(Outside::Encoding)?,op.after))
}

fn describe(m:Meaning, cs:u16, opcode:u8) -> Result<(Transfer,After),Outside> {
    if let Some(effect)=m.system { return system(m,effect,cs,Layout::Narrow); }
    if let Flow::Return {frame,stack,width}=m.flow { return stack_return(m,frame,stack,width); }
    if let Flow::Conditional {target,condition}=m.flow {
        if m.flags!=Flags::Preserve || m.writes!=[None,None] || m.load.is_some() || m.store.is_some()
        {return Err(Outside::Encoding);}
        // The same-width branch in the admitted flat CS takes the low
        // 32 bits of the shared signed relative address computation.
        let action=Effect::Branch {condition,taken:target as u32};
        let transfer=Transfer::Sample {values:[None,None],next_rip:m.next_rip};
        return Ok((transfer,After::Effect {next:fallthrough(m)?,action}));
    }
    if m.is_quiet() { return quiet(m,opcode); }
    if m.flags!=Flags::Preserve { return Err(Outside::Encoding); }
    match (m.load,m.store) {
        (Some(_),None)=>memory_read(m,Layout::Narrow),
        (None,Some(_))=>memory_write(m),
        _=>Err(Outside::Opcode(opcode)),
    }
}

fn quiet(mut meaning: Meaning, byte: u8) -> Result<(Transfer, After), Outside> {
    if !matches!(meaning.flags, Flags::Preserve | Flags::Arithmetic { width: Width::Dword, .. }
        | Flags::Logic { width: Width::Dword, .. })
    {
        return Err(Outside::Opcode(byte));
    }
    for write in meaning.writes.iter_mut().flatten() {
        if write.width != Width::Dword || write.register.index() >= GPRS {
            return Err(Outside::Encoding);
        }
        // Low 32 bits are a homomorphism for both admitted algebras.
        write.width = Width::Qword;
    }
    Ok((Transfer::Quiet(meaning),After::Next(fallthrough(meaning)?)))
}

fn sample(m: Meaning, next:u32, action:Effect, first:(usize,Value), second:Option<(usize,Value)>)
    -> (Transfer,After)
{
    let transfer=Transfer::Sample { values:[Some(first),second],next_rip:m.next_rip };
    (transfer,After::Effect { next,action })
}

fn memory_read(meaning: Meaning,layout:Layout) -> Result<(Transfer, After), Outside> {
    let load=meaning.load.ok_or(Outside::Encoding)?;
    let narrow=matches!(layout,Layout::Narrow);
    if meaning.flow!=Flow::Continue || meaning.flags!=Flags::Preserve || meaning.store.is_some()
        || load.width==Width::Byte || narrow && load.width!=Width::Dword
    { return Err(Outside::Encoding); }
    let mut destination=None;
    let mut increment=None;
    for write in meaning.writes.into_iter().flatten() {
        let dst=write.register.index();
        if write.width!=load.width || narrow && dst>=GPRS {return Err(Outside::Encoding);}
        match write.value {
            Value::Loaded if destination.is_none()=>destination=Some(write),
            Value::EffectiveAddress(address) if narrow && dst==4 && stack_address(load.address,0)
                && stack_address(address,4) && increment.is_none()=>
                increment=Some((layout.slot(MEMORY_VALUE),write.value)),
            _=>return Err(Outside::Encoding),
        }
    }
    let dst=destination.ok_or(Outside::Encoding)?;
    if dst.register.index()==4 && increment.is_some() {return Err(Outside::Encoding);}
    let action=Effect::Read {
        target:ReadTarget::Gpr(dst),stack:uses_stack(load.address),advance:increment.is_some(),
    };
    let address=(layout.slot(MEMORY_ADDRESS),Value::EffectiveAddress(load.address));
    Ok(sample(meaning,fallthrough(meaning)?,action,address,increment))
}

fn memory_write(meaning: Meaning) -> Result<(Transfer, After), Outside> {
    let store = meaning.store.ok_or(Outside::Encoding)?;
    if store.width != Width::Dword { return Err(Outside::Encoding); }
    let advance = match meaning.writes {
        [None,None] => false,
        [Some(sp),None] if sp.register.index()==4 && sp.width==Width::Dword
            && sp.value==Value::EffectiveAddress(store.address)
            && stack_address(store.address,-4) => true,
        _ => return Err(Outside::Encoding),
    };
    let (next,control) = match meaning.flow {
        Flow::Continue => (fallthrough(meaning)?,false),
        Flow::Direct(target) if advance && store.value==Value::Immediate(meaning.next_rip) =>
            (u32::try_from(target).map_err(|_| Outside::Encoding)?,true),
        _ => return Err(Outside::Encoding),
    };
    let action=Effect::Write {
        source:WriteSource::Projected,stack:uses_stack(store.address),advance,control,
    };
    Ok(sample(meaning,next,action,(MEMORY_ADDRESS,Value::EffectiveAddress(store.address)),
              Some((MEMORY_VALUE,store.value))))
}

fn stack_return(meaning:Meaning,frame:ReturnFrame,stack:Address,width:Width)
    -> Result<(Transfer,After),Outside>
{
    if width!=Width::Dword || !stack_address(stack,0) || meaning.flags!=Flags::Preserve
        || meaning.writes!=[None,None] || meaning.load.is_some() || meaning.store.is_some()
    { return Err(Outside::Encoding); }
    let advance=Address {displacement:i64::from(4*frame.words()),..stack};
    let after=(MEMORY_VALUE,Value::EffectiveAddress(advance));
    let stack=(MEMORY_ADDRESS,Value::EffectiveAddress(stack));
    Ok(sample(meaning,fallthrough(meaning)?,Effect::Return{frame},stack,Some(after)))
}

fn uses_stack(a: Address) -> bool {
    matches!(a.base, Base::Register(reg) if matches!(reg.index(),4 | 5))
}

fn stack_address(a: Address, displacement: i64) -> bool {
    matches!(a.base, Base::Register(reg) if reg.index()==4)
        && a.index.is_none() && a.displacement==displacement
}

fn fallthrough(m: Meaning) -> Result<u32, Outside> {
    u32::try_from(m.next_rip).map_err(|_| Outside::Encoding)
}


fn system(meaning: Meaning, effect: SystemEffect, cs: u16,layout:Layout) -> Result<(Transfer, After), Outside> {
    if meaning.flow != Flow::Continue || meaning.flags != Flags::Preserve
        || meaning.writes != [None,None] || meaning.load.is_some() || meaning.store.is_some()
    { return Err(Outside::Encoding); }
    let (input,action) = match effect {
        SystemEffect::LoadTable32 { table, address } => {
            if cs & 3 != 0 { return Err(Outside::Privilege); }
            ((MEMORY_ADDRESS,Value::EffectiveAddress(address)),Effect::ReadTable { table,stack:uses_stack(address) })
        }
        SystemEffect::LoadSegment16 { register, selector } =>
            ((layout.slot(MEMORY_VALUE),Value::Register(selector)),Effect::LoadSegment { register }),
        SystemEffect::X87Control(X87ControlOp::StoreControl(address))=>(
            (MEMORY_ADDRESS,Value::EffectiveAddress(address)),
            Effect::X87Read(X87Target::Memory {stack:uses_stack(address)}),
        ),
        SystemEffect::Control(_) | SystemEffect::CpuId | SystemEffect::Fault(_)
        | SystemEffect::X87Control(X87ControlOp::Initialize|X87ControlOp::StoreStatusAx) => {
            if cs & 3 != 0 { return Err(Outside::Privilege); }
            // Carry the checked GPR/flag prefix. The bound owner, not the
            // Wasm transfer, supplies the separate system state.
            let action=match effect {
                SystemEffect::Control(access)=>Effect::Control(access),
                SystemEffect::CpuId=>Effect::CpuId,
                SystemEffect::Fault(cause)=>Effect::Fault(cause),
                SystemEffect::X87Control(X87ControlOp::Initialize)=>Effect::X87Reset,
                SystemEffect::X87Control(X87ControlOp::StoreStatusAx)=>Effect::X87Read(X87Target::Ax),
                _=>unreachable!("only unsampled system effects"),
            };
            let transfer=Transfer::Sample { values:[None,None],next_rip:meaning.next_rip };
            return Ok((transfer,After::Effect { next:fallthrough(meaning)?,action }));
        }
        SystemEffect::RepeatedStore {..}|SystemEffect::SystemCall64|SystemEffect::ClearFlag(_)|SystemEffect::XmmWords(_)|SystemEffect::XmmStore{..}|SystemEffect::FsQualifiedLoad
            =>return Err(Outside::Encoding),
        SystemEffect::FlagsStack { direction, address, width } =>
            return stack_flags(meaning,cs,direction,address,width),
        SystemEffect::CompareExchange8 { address, .. } => {
            // Either encoding has the same visible transaction on private,
            // unpaged RAM with one exclusive owner and no external observer.
            let input=(MEMORY_ADDRESS,Value::EffectiveAddress(address));
            (input,Effect::CompareExchange8 {stack:uses_stack(address)})
        }
        SystemEffect::Select(select) => {
            if !matches!(select.width,Width::Word|Width::Dword) || select.dst.index()>=GPRS {
                return Err(Outside::Encoding);
            }
            match select.source {
                SelectSource::Register(src)=>
                    ((MEMORY_VALUE,Value::Register(src)),Effect::Select(select)),
                SelectSource::Memory(address)=>{
                    let input=(MEMORY_ADDRESS,Value::EffectiveAddress(address));
                    let action=Effect::Read {
                        target:ReadTarget::Select(select),stack:uses_stack(address),advance:false,
                    };
                    (input,action)
                }
            }
        }
    };
    Ok(sample(meaning,fallthrough(meaning)?,action,input,None))
}

fn stack_flags(meaning:Meaning,cs:u16,direction:FlagsStack,address:Address,width:Width)
    -> Result<(Transfer,After),Outside>
{
    if cs&3!=0 { return Err(Outside::Privilege); }
    let (action,advance)=match direction {
        FlagsStack::Push if stack_address(address,-4) =>
            (Effect::Write {source:WriteSource::FlagsImage,stack:true,advance:true,control:false},None),
        FlagsStack::Pop if stack_address(address,0) => {
            let after=Address {displacement:4,..address};
            let action=Effect::Read {target:ReadTarget::FlagsImage,stack:true,advance:true};
            (action,Some((MEMORY_VALUE,Value::EffectiveAddress(after))))
        }
        _=>return Err(Outside::Encoding),
    };
    if width!=Width::Dword { return Err(Outside::Encoding); }
    let input=(MEMORY_ADDRESS,Value::EffectiveAddress(address));
    Ok(sample(meaning,fallthrough(meaning)?,action,input,advance))
}

#[test]
fn return_continuation_has_no_fabricated_static_target() {
    let eip=0x1000000;
    for bytes in [&[0xc3][..],&[0xcb][..]] {
        let m=Reader::protected32(bytes,eip).read().unwrap().unwrap();
        assert_eq!(m.successor(2),None);
        assert!(crate::compiler::x86::frontier_source(m).is_err());
    }
    let near=crate::compiler::x86::meaning(&[0xc3],u64::from(eip)).unwrap();
    assert_eq!(near.successor(2),None);
    assert!(matches!(near.flow,Flow::IndirectNear(super::Operand::Loaded)));
    assert!(crate::compiler::x86::frontier_source(near).is_ok());
    assert!(crate::compiler::x86::meaning(&[0xcb],u64::from(eip)).is_err());
    for bytes in [&[0xca,0,0][..],&[0x66,0xcb][..]] {
        assert!(lower(bytes,eip,0x10,2).is_err());
    }
}
