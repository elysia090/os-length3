//! A compatibility32 same-CPL far return to 64-bit CS. Nothing here runs
//! its target; its operands reuse the same owner's paged transaction.

use super::{ProtectedOwner, paged_effect::{PagedDescriptorError, PagedOperandError, PreparedMemory, Transaction}};
use crate::{compiler::x86::SegmentRegister,verifieder::boot::{
    DescriptorError, GdtSlot, PAGE, PageError, ProtectedEntry, Segment, SegmentUse,
}};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum ReturnAccess { Stack, Descriptor, AccessedBit }

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum PagedReturnError {
    StackExtent(u32),
    SelectorPaddingPage(u32),
    Descriptor(DescriptorError),
    UnalignedGdtSlot(u32),
    Map { access:ReturnAccess, address:u32, reason:PageError },
    AliasesTable(u32),
    WritesCode(u32),
}

impl PagedReturnError {
    fn operand(access:ReturnAccess,error:PagedOperandError)->Self {
        match error {
            PagedOperandError::Map {address,reason}=>Self::Map {access,address,reason},
            PagedOperandError::AliasesTable(at)=>Self::AliasesTable(at),
            PagedOperandError::WritesCode(at)=>Self::WritesCode(at),
        }
    }
}

impl From<PagedDescriptorError> for PagedReturnError {
    fn from(error:PagedDescriptorError)->Self {
        match error {
            PagedDescriptorError::UnalignedSlot(at)=>Self::UnalignedGdtSlot(at),
            PagedDescriptorError::Descriptor(error)=>Self::Descriptor(error),
            PagedDescriptorError::Read(error)=>Self::operand(ReturnAccess::Descriptor,error),
            PagedDescriptorError::Write(error)=>Self::operand(ReturnAccess::AccessedBit,error),
        }
    }
}

pub(super) struct Prepared {
    code:Segment,
    target:u32,
    stack_after:u32,
    memory:PreparedMemory,
}

pub(super) fn prepare(owner:&ProtectedOwner<'_>,s:&ProtectedEntry,instruction_page:u32,stack:u32,
                      stack_after:u32)->Result<Prepared,PagedReturnError>
{
    use PagedReturnError::*;
    let last=stack.checked_add(7).ok_or(StackExtent(stack))?;
    // Different descriptions read a full CS slot or just its low half.
    // Agree where both descriptions have the same page dependencies.
    if last/PAGE!=(last-2)/PAGE {return Err(SelectorPaddingPage(stack));}
    let mut effect=Transaction::new(owner,s.cr3,instruction_page);
    let [i0,i1,i2,i3,s0,s1,_,_]=effect.word(stack).map_err(|e|PagedReturnError::operand(ReturnAccess::Stack,e))?;
    let target=u32::from_le_bytes([i0,i1,i2,i3]);
    let slot=GdtSlot::checked(s.gdtr,u16::from_le_bytes([s0,s1])).map_err(Descriptor)?;
    let code=effect.descriptor(slot,SegmentUse::LongCode,s.cr0)?;
    Ok(Prepared {code,target,stack_after,memory:effect.seal()})
}

impl Prepared {
    pub(super) fn publish(self,owner:&mut ProtectedOwner<'_>,state:&mut ProtectedEntry)->(u32,u8) {
        let written=self.memory.publish(owner);
        state.segments.loaded(SegmentRegister::Cs,self.code);
        state.gpr[4]=self.stack_after;
        (self.target,written)
    }
}
