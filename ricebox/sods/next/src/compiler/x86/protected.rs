//! Operand effects in the initial nonvirtualized protected32 profile.
//! The ordinary ModR/M/SIB decoder produces the same effective addresses.

use crate::model::{Algebra, Cell};
use super::{affine, decode::Reader, Base, DecodeError, Flags, Flow, Meaning, Value, Width};

pub(crate) const IF: u32 = 1 << 9;
pub(crate) const DF: u32 = 1 << 10;
const GPRS: usize = 8;
pub(crate) const DF_SLOT: usize = GPRS;
pub(crate) const IF_SLOT: usize = DF_SLOT + 1;
pub(crate) const STORE_ADDRESS: usize = IF_SLOT + 1;
pub(crate) const STORE_VALUE: usize = STORE_ADDRESS + 1;
pub(crate) const WORDS: usize = STORE_VALUE + 1;

pub(crate) enum After {
    Next(u32),
    NearStackWrite { target: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outside {
    Opcode(u8),
    Privilege,
    InstructionWindow,
    Encoding,
}

pub(crate) fn window(byte: u8) -> usize {
    if matches!(byte, 0x8d | 0xe8) { 15 } else { 1 } // x86 maximum instruction length
}

pub(crate) fn flag_slot(byte: u8, selector: u16, flags: u32) -> Result<usize, Outside> {
    match byte {
        0xfc => Ok(DF_SLOT),
        0xfa if u32::from(selector & 3) <= ((flags >> 12) & 3) => Ok(IF_SLOT),
        0xfa => Err(Outside::Privilege),
        byte => Err(Outside::Opcode(byte)),
    }
}

/// The carrier holds the eight low register views and the two changed flag
/// bits separately. Clearing a flag writes zero to its bit coordinate.
/// Arithmetic can stay wide until the protected32 publication.
pub(crate) fn lower(bytes: &[u8], eip: u32, selector: u16, flags: u32)
    -> Result<(Cell, After), Outside>
{
    let byte = *bytes.first().ok_or(Outside::InstructionWindow)?;
    if !matches!(byte, 0x8d | 0xe8) {
        let dst = flag_slot(byte, selector, flags)?;
        let next = eip.checked_add(1).ok_or(Outside::Encoding)?;
        return Ok((Cell::Write { dst, row: vec![0; WORDS + 1] }, After::Next(next)));
    }
    let mut meaning = Reader::protected32(bytes, eip).read().map_err(|error| match error {
        DecodeError::Truncated { .. } => Outside::InstructionWindow,
        _ => Outside::Encoding,
    })?.ok_or(Outside::InstructionWindow)?;
    if byte == 0xe8 {
        return near_stack_write(meaning);
    }
    if !meaning.is_quiet() || meaning.flags != Flags::Preserve {
        return Err(Outside::Encoding);
    }
    let [Some(ref mut write), None] = meaning.writes else { return Err(Outside::Encoding); };
    if write.width != Width::Dword || !matches!(write.value, Value::EffectiveAddress(_)) {
        return Err(Outside::Encoding);
    }
    // Exactly the shared affine address row; low-32 projection is the
    // protected owner's architectural cut, not another evaluator.
    write.width = Width::Qword;
    let cell = affine::lower(meaning, WORDS, Algebra::Affine).map_err(|_| Outside::Encoding)?;
    let next = u32::try_from(meaning.next_rip).map_err(|_| Outside::Encoding)?;
    Ok((cell, After::Next(next)))
}


fn near_stack_write(meaning: Meaning) -> Result<(Cell, After), Outside> {
    let (Some(store), Flow::Direct(target), [Some(update), None]) =
        (meaning.store, meaning.flow, meaning.writes)
    else { return Err(Outside::Encoding); };
    if meaning.flags != Flags::Preserve || meaning.load.is_some()
        || store.width != Width::Dword || update.register.index() != 4
        || update.width != Width::Dword || update.value != Value::EffectiveAddress(store.address)
        || !matches!(store.address.base, Base::Register(base) if base == update.register)
        || store.address.index.is_some() || store.address.displacement != -4
        || store.value != Value::Immediate(meaning.next_rip)
    {
        return Err(Outside::Encoding);
    }
    let target = u32::try_from(target).map_err(|_| Outside::Encoding)?;
    let projection = affine::store_projection(meaning, WORDS, [STORE_ADDRESS, STORE_VALUE])
        .map_err(|_| Outside::Encoding)?;
    Ok((projection, After::NearStackWrite { target }))
}
