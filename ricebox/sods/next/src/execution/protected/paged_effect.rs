//! The same owner stages mapped operand reads and a whole descriptor update.
//! No commit or second view of memory exists until the effect is sealed.

use super::ProtectedOwner;
use crate::verifieder::boot::{
    DescriptorError, GdtSlot, PAGE, PageError, Segment, SegmentUse,
    paging::{self, Access, AccessPage},
};
use std::{collections::BTreeMap,ops::Range};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum PagedOperandError {
    Map { address:u32, reason:PageError },
    AliasesTable(u32),
    WritesCode(u32),
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum PagedDescriptorError {
    UnalignedSlot(u32),
    Descriptor(DescriptorError),
    Read(PagedOperandError),
    Write(PagedOperandError),
}

pub(super) struct Transaction<'a,'b> {
    owner:&'a ProtectedOwner<'b>,
    root:u32,
    code:u32,
    pages:Vec<AccessPage>,
    descriptor:Option<(Range<u32>,[u8;8])>,
}

pub(super) struct PreparedMemory {
    marks:BTreeMap<u32,u8>,
    descriptor:Option<(Range<u32>,[u8;8])>,
}

impl<'a,'b> Transaction<'a,'b> {
    pub(super) fn new(owner:&'a ProtectedOwner<'b>,root:u32,code:u32)->Self {
        Self {owner,root,code,pages:Vec::with_capacity(4),descriptor:None}
    }

    fn map(&mut self,linear:u32,access:Access)->Result<u32,PagedOperandError> {
        use PagedOperandError::*;
        let page=paging::access_page(self.root,u64::from(linear),access,|range| {
            let mut bytes=[0;8];
            self.owner.read_claimed(range,&mut bytes);
            bytes
        }).map_err(|reason|Map {address:linear,reason})?;
        let physical=page.physical();
        if page.table_page(self.code) {return Err(AliasesTable(self.code));}
        if matches!(access,Access::Write{..}) && physical==self.code {
            return Err(WritesCode(physical));
        }
        // No deferred A/D write may change another sampled operand.
        for other in &self.pages {
            if page.table_page(other.physical()) {return Err(AliasesTable(other.physical()));}
            if other.table_page(physical) {return Err(AliasesTable(physical));}
        }
        self.pages.push(page);
        Ok(physical | (linear&(PAGE-1)))
    }

    /// Caller has established that the eight-byte extent fits in the u32
    /// address profile. The span has at most two 4-KiB views of owned RAM.
    pub(super) fn word(&mut self,linear:u32)->Result<[u8;8],PagedOperandError> {
        let mut bytes=[0;8];
        let left=(PAGE-linear%PAGE).min(8);
        let physical=self.map(linear,Access::Read)?;
        let right=if left<8 {Some(self.map(linear+left,Access::Read)?)} else {None};
        self.owner.read_claimed(physical..physical+left,&mut bytes[..left as usize]);
        if let Some(physical)=right {
            self.owner.read_claimed(physical..physical+(8-left),&mut bytes[left as usize..]);
        }
        Ok(bytes)
    }

    pub(super) fn descriptor(&mut self,slot:GdtSlot,purpose:SegmentUse,cr0:u32)
        ->Result<Segment,PagedDescriptorError>
    {
        use PagedDescriptorError::*;
        let at=slot.address();
        if at%8!=0 {return Err(UnalignedSlot(at));}
        let mut bytes=self.word(at).map_err(Read)?;
        let (segment,update)=slot.admit(bytes,purpose).map_err(Descriptor)?;
        if let Some((_,access))=update {
            // Authorize the complete descriptor even though only A changes.
            let address=self.map(at,Access::Write {wp:cr0&(1<<16)!=0}).map_err(Write)?;
            bytes[5]=access;
            self.descriptor=Some((address..address+8,bytes));
        }
        Ok(segment)
    }

    pub(super) fn seal(self)->PreparedMemory {
        let mut marks=BTreeMap::<u32,u8>::new();
        for (at,bits) in self.pages.iter().flat_map(AccessPage::marks) {
            marks.entry(at).and_modify(|previous|*previous|=bits).or_insert(bits);
        }
        PreparedMemory {marks,descriptor:self.descriptor}
    }
}

impl PreparedMemory {
    pub(super) fn publish(self,owner:&mut ProtectedOwner<'_>)->u8 {
        // The exclusive owner has not published anything since preparation.
        for (at,data) in self.marks {owner.write_claimed(at..at+1,&[data]);}
        if let Some((range,descriptor))=self.descriptor {
            owner.write_claimed(range,&descriptor);
            8
        } else {0}
    }
}
