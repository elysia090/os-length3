//! A compatibility32 same-CPL far return to 64-bit CS. Each operand
//! uses the owner's live four-level tables. Nothing here runs its target.

use super::ProtectedOwner;
use crate::{compiler::x86::SegmentRegister,verifieder::boot::{
    DescriptorError, GdtSlot, PAGE, PageError, ProtectedEntry, Segment, SegmentUse,
    paging::{self, Access, AccessPage},
}};
use std::{collections::BTreeMap,ops::Range};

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

pub(super) struct Prepared {
    code:Segment,
    target:u32,
    stack_after:u32,
    marks:BTreeMap<u32,u8>,
    descriptor:Option<(Range<u32>,[u8;8])>,
}

struct Reads<'a,'b> {
    owner:&'a ProtectedOwner<'b>,
    root:u32,
    code:u32,
    pages:Vec<AccessPage>,
}

impl Reads<'_,'_> {
    fn map(&mut self,linear:u32,kind:ReturnAccess,access:Access)->Result<u32,PagedReturnError> {
        let page=paging::access_page(self.root,u64::from(linear),access,|range| {
            let mut bytes=[0;8];
            self.owner.read_claimed(range,&mut bytes);
            bytes
        }).map_err(|reason|PagedReturnError::Map {access:kind,address:linear,reason})?;
        let physical=page.physical();
        if page.table_page(self.code) {return Err(PagedReturnError::AliasesTable(self.code));}
        if matches!(access,Access::Write{..}) && physical==self.code {
            return Err(PagedReturnError::WritesCode(physical));
        }
        // No deferred A/D write may change another sampled operand.
        for other in &self.pages {
            if page.table_page(other.physical()) {
                return Err(PagedReturnError::AliasesTable(other.physical()));
            }
            if other.table_page(physical) { return Err(PagedReturnError::AliasesTable(physical)); }
        }
        self.pages.push(page);
        Ok(physical | (linear&(PAGE-1)))
    }

    /// The complete validated span comprises one or two 4-KiB windows.
    fn word(&mut self,linear:u32,kind:ReturnAccess)->Result<[u8;8],PagedReturnError> {
        let mut bytes=[0;8];
        let left=(PAGE-linear%PAGE).min(8);
        let physical=self.map(linear,kind,Access::Read)?;
        let right=if left<8 {Some(self.map(linear+left,kind,Access::Read)?)} else {None};
        self.owner.read_claimed(physical..physical+left,&mut bytes[..left as usize]);
        if let Some(physical)=right {
            self.owner.read_claimed(physical..physical+(8-left),&mut bytes[left as usize..]);
        }
        Ok(bytes)
    }
}

pub(super) fn prepare(owner:&ProtectedOwner<'_>,s:&ProtectedEntry,instruction_page:u32,stack:u32,
                      stack_after:u32)->Result<Prepared,PagedReturnError>
{
    use PagedReturnError::*;
    let last=stack.checked_add(7).ok_or(StackExtent(stack))?;
    // Different descriptions read a full CS slot or just its low half.
    // Agree where both descriptions have the same page dependencies.
    if last/PAGE!=(last-2)/PAGE {return Err(SelectorPaddingPage(stack));}
    let mut reads=Reads {owner,root:s.cr3,code:instruction_page,pages:Vec::with_capacity(4)};
    let [i0,i1,i2,i3,s0,s1,_,_]=reads.word(stack,ReturnAccess::Stack)?;
    let target=u32::from_le_bytes([i0,i1,i2,i3]);
    let slot=GdtSlot::checked(s.gdtr,u16::from_le_bytes([s0,s1])).map_err(Descriptor)?;
    let at=slot.address();
    if at%8!=0 { return Err(UnalignedGdtSlot(at)); }
    let mut bytes=reads.word(at,ReturnAccess::Descriptor)?;
    let (code,update)=slot.admit(bytes,SegmentUse::LongCode).map_err(Descriptor)?;
    let descriptor=if let Some((_,access))=update {
        // Authorize the whole descriptor update even though only A changes.
        let address=reads.map(at,ReturnAccess::AccessedBit,Access::Write {wp:s.cr0&(1<<16)!=0})?;
        bytes[5]=access;
        Some((address..address+8,bytes))
    } else { None };

    let mut marks=BTreeMap::<u32,u8>::new();
    for (at,bits) in reads.pages.iter().flat_map(AccessPage::marks) {
        marks.entry(at).and_modify(|previous|*previous|=bits).or_insert(bits);
    }
    Ok(Prepared {code,target,stack_after,marks,descriptor})
}

impl Prepared {
    pub(super) fn publish(self,owner:&mut ProtectedOwner<'_>,state:&mut ProtectedEntry)->(u32,u8) {
        // All proofs used one memory image. The exclusive owner has not
        // published anything between prepare and this infallible commit.
        for (at,data) in self.marks {owner.write_claimed(at..at+1,&[data]);}
        let written=if let Some((range,descriptor))=self.descriptor {
            owner.write_claimed(range,&descriptor);
            8
        } else {0};
        state.segments.loaded(SegmentRegister::Cs,self.code);
        state.gpr[4]=self.stack_after;
        (self.target,written)
    }
}
