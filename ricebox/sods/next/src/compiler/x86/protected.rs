//! Initial nonvirtualized protected32 profile over shared decoded meanings.
//! A quiet cell or the first typed memory effect uses the same affine tree.

use crate::model::Cell;
use super::{affine, decode::Reader, Address, Base, DecodeError, Flags, Flow, Meaning, ReturnFrame, SegmentRegister, SystemEffect, TableRegister, Value, Width};

pub(crate) const IF: u32 = 1 << 9;
pub(crate) const DF: u32 = 1 << 10;
const GPRS: usize = 8;
pub(crate) const DF_SLOT: usize = GPRS;
pub(crate) const IF_SLOT: usize = DF_SLOT + 1;
pub(crate) const MEMORY_ADDRESS: usize = IF_SLOT + 1;
pub(crate) const MEMORY_VALUE: usize = MEMORY_ADDRESS + 1;
pub(crate) const FLAG_SNAPSHOT: usize = MEMORY_VALUE + 1;
pub(crate) const WORDS: usize = FLAG_SNAPSHOT + 3;

#[derive(Clone, Copy)]
pub(crate) enum Memory {
    Read { dst: usize, stack: bool, advance: bool },
    Write { stack: bool, advance: bool, control: bool },
    Return { frame: ReturnFrame },
    ReadTable { table: TableRegister, stack: bool },
    LoadSegment { register: SegmentRegister },
}

pub(crate) enum After {
    Next(u32),
    Memory { next: u32, action: Memory },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outside {
    Opcode(u8),
    Privilege,
    InstructionWindow { need: usize },
    Encoding,
}

pub(crate) fn flag_slot(byte: u8, selector: u16, flags: u32) -> Result<usize, Outside> {
    match byte {
        0xfc => Ok(DF_SLOT),
        0xfa if u32::from(selector & 3) <= ((flags >> 12) & 3) => Ok(IF_SLOT),
        0xfa => Err(Outside::Privilege),
        byte => Err(Outside::Opcode(byte)),
    }
}

pub(crate) fn lower(bytes: &[u8], eip: u32, selector: u16, flags: u32)
    -> Result<(Cell, After), Outside>
{
    let byte = *bytes.first().ok_or(Outside::InstructionWindow { need: 1 })?;
    if matches!(byte, 0xfc | 0xfa) {
        let dst = flag_slot(byte, selector, flags)?;
        let next = eip.checked_add(1).ok_or(Outside::Encoding)?;
        return Ok((Cell::Write { dst, row: vec![0; WORDS + 1] }, After::Next(next)));
    }
    let meaning = Reader::protected32(bytes, eip).read().map_err(|error| match error {
        DecodeError::Truncated { need, .. } => Outside::InstructionWindow { need },
        DecodeError::OutsideProfile { .. } => Outside::Opcode(byte),
        _ => Outside::Encoding,
    })?.ok_or(Outside::InstructionWindow { need: 1 })?;
    if let Some(effect) = meaning.system {
        return system(meaning, effect, selector);
    }
    if let Flow::Return { frame,stack,width } = meaning.flow {
        return stack_return(meaning,frame,stack,width);
    }
    if meaning.is_quiet() { return quiet(meaning, byte); }
    if meaning.flags != Flags::Preserve { return Err(Outside::Encoding); }
    match (meaning.load,meaning.store) {
        (Some(_),None) => memory_read(meaning, matches!(byte,0x58..=0x5f)),
        (None,Some(_)) => memory_write(meaning),
        _ => Err(Outside::Opcode(byte)),
    }
}

fn quiet(mut meaning: Meaning, byte: u8) -> Result<(Cell, After), Outside> {
    if !matches!(meaning.flags, Flags::Preserve | Flags::Arithmetic { width: Width::Dword, .. }) {
        return Err(Outside::Opcode(byte));
    }
    for write in meaning.writes.iter_mut().flatten() {
        if write.width != Width::Dword || write.register.index() >= GPRS {
            return Err(Outside::Encoding);
        }
        // Every included input only demands low 32 bits. Delay that
        // homomorphic projection until the already-funded owner cut.
        write.width = Width::Qword;
    }
    let slots = [FLAG_SNAPSHOT, FLAG_SNAPSHOT + 1, FLAG_SNAPSHOT + 2];
    let cell = affine::lower_with_flags(meaning, WORDS, slots).map_err(|_| Outside::Encoding)?;
    Ok((cell, After::Next(fallthrough(meaning)?)))
}

fn memory_read(meaning: Meaning, pop: bool) -> Result<(Cell, After), Outside> {
    let load = meaning.load.ok_or(Outside::Encoding)?;
    if load.width != Width::Dword || meaning.flow != Flow::Continue
        || (pop && !stack_address(load.address,0))
    { return Err(Outside::Encoding); }
    let mut destination = None;
    let mut increment = None;
    for write in meaning.writes.into_iter().flatten() {
        let dst = write.register.index();
        if write.width != Width::Dword || dst >= GPRS { return Err(Outside::Encoding); }
        match write.value {
            Value::Loaded if destination.is_none() => destination = Some(dst),
            Value::EffectiveAddress(address) if pop && dst == 4
                && stack_address(address,4) && increment.is_none() =>
                increment = Some((MEMORY_VALUE,write.value)),
            _ => return Err(Outside::Encoding),
        }
    }
    let dst = destination.ok_or(Outside::Encoding)?;
    if increment.is_some() != (pop && dst != 4) { return Err(Outside::Encoding); }
    let cell = affine::load_projection(meaning, WORDS, MEMORY_ADDRESS, increment)
        .map_err(|_| Outside::Encoding)?;
    let action = Memory::Read { dst, stack: uses_stack(load.address), advance: increment.is_some() };
    Ok((cell, After::Memory { next: fallthrough(meaning)?, action }))
}

fn memory_write(meaning: Meaning) -> Result<(Cell, After), Outside> {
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
    let cell = affine::store_projection(meaning, WORDS, [MEMORY_ADDRESS, MEMORY_VALUE])
        .map_err(|_| Outside::Encoding)?;
    let action=Memory::Write { stack: uses_stack(store.address),advance,control };
    Ok((cell, After::Memory { next,action }))
}

fn stack_return(meaning:Meaning,frame:ReturnFrame,stack:Address,width:Width)
    -> Result<(Cell,After),Outside>
{
    if width!=Width::Dword || !stack_address(stack,0) || meaning.flags!=Flags::Preserve
        || meaning.writes!=[None,None] || meaning.load.is_some() || meaning.store.is_some()
    { return Err(Outside::Encoding); }
    let advance=Address {displacement:i64::from(4*frame.words()),..stack};
    let published=Some((MEMORY_VALUE,Value::EffectiveAddress(advance)));
    let cell=affine::address_projection(WORDS,MEMORY_ADDRESS,stack,meaning.next_rip,published)
        .ok_or(Outside::Encoding)?;
    Ok((cell,After::Memory {next:fallthrough(meaning)?,action:Memory::Return{frame}}))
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


fn system(meaning: Meaning, effect: SystemEffect, cs: u16) -> Result<(Cell, After), Outside> {
    if meaning.flow != Flow::Continue || meaning.flags != Flags::Preserve
        || meaning.writes != [None,None] || meaning.load.is_some() || meaning.store.is_some()
    { return Err(Outside::Encoding); }
    let (dst,row,action) = match effect {
        SystemEffect::LoadTable32 { table, address } => {
            if cs & 3 != 0 { return Err(Outside::Privilege); }
            (MEMORY_ADDRESS,affine::address(WORDS,address,meaning.next_rip),Memory::ReadTable { table,stack:uses_stack(address) })
        }
        SystemEffect::LoadSegment16 { register, selector } => {
            let row = affine::scalar(WORDS,Value::Register(selector),meaning.next_rip)
                .ok_or(Outside::Encoding)?;
            (MEMORY_VALUE,row,Memory::LoadSegment { register })
        }
    };
    Ok((Cell::Write { dst,row }, After::Memory { next: fallthrough(meaning)?, action }))
}

#[test]
fn return_continuation_has_no_fabricated_static_target() {
    let eip=0x1000000;
    for bytes in [&[0xc3][..],&[0xcb][..]] {
        let m=Reader::protected32(bytes,eip).read().unwrap().unwrap();
        assert_eq!(m.successor(2),None);
        assert!(crate::compiler::x86::frontier_source(m).is_err());
        assert!(crate::compiler::x86::meaning(bytes,u64::from(eip)).is_err());
    }
    for bytes in [&[0xca,0,0][..],&[0x66,0xcb][..]] {
        assert!(lower(bytes,eip,0x10,2).is_err());
    }
}
