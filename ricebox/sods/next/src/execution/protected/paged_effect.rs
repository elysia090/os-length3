//! The same owner stages mapped operand reads and a whole descriptor update.
//! No commit or second view of memory exists until the effect is sealed.

use super::ProtectedOwner;
use crate::{compiler::x86::Width, verifieder::boot::{
    DescriptorError, GdtSlot, PAGE, PageError, Segment, SegmentUse,
    paging::{self, Access, AccessPage},
}};
use std::{collections::BTreeMap,ops::Range};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum PagedOperandError {
    Extent { address:u64, bytes:u8 },
    Map { address:u64, reason:PageError },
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
    owner:&'a mut ProtectedOwner<'b>,
    root:u32,
    code:u32,
    pages:Vec<AccessPage>,
    descriptor:Option<(Range<u32>,[u8;8])>,
}

pub(super) struct PreparedMemory<'a,'b> {
    owner:&'a mut ProtectedOwner<'b>,
    marks:BTreeMap<u32,u8>,
    descriptor:Option<(Range<u32>,[u8;8])>,
}

impl<'a,'b> Transaction<'a,'b> {
    pub(super) fn new(owner:&'a mut ProtectedOwner<'b>,root:u32,code:u32)->Self {
        Self {owner,root,code,pages:Vec::with_capacity(4),descriptor:None}
    }

    fn map(&mut self,linear:u64,access:Access)->Result<u32,PagedOperandError> {
        use PagedOperandError::*;
        let page=paging::access_page(self.root,linear,access,|range| {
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
        Ok(physical | (linear as u32 & (PAGE-1)))
    }

    /// Validate the full extent before either page walk. Only the covered
    /// slices, not synthetic padding or the following page, supply bytes.
    pub(super) fn read<const N:usize>(&mut self,linear:u64)->Result<[u8;N],PagedOperandError> {
        assert!(N!=0 && N<=8);
        let size=N as u32;
        linear.checked_add(u64::from(size)-1)
            .ok_or(PagedOperandError::Extent {address:linear,bytes:N as u8})?;
        let mut bytes=[0;N];
        let left=(PAGE-(linear as u32 & (PAGE-1))).min(size);
        let physical=self.map(linear,Access::Read)?;
        let right=if left<size {Some(self.map(linear+u64::from(left),Access::Read)?)} else {None};
        self.owner.read_claimed(physical..physical+left,&mut bytes[..left as usize]);
        if let Some(physical)=right {
            self.owner.read_claimed(physical..physical+(size-left),&mut bytes[left as usize..]);
        }
        Ok(bytes)
    }

    pub(super) fn data(&mut self,linear:u64,width:Width)->Result<u64,PagedOperandError> {
        Ok(match width {
            Width::Byte=>u64::from(self.read::<1>(linear)?[0]),
            Width::Word=>u64::from(u16::from_le_bytes(self.read(linear)?)),
            Width::Dword=>u64::from(u32::from_le_bytes(self.read(linear)?)),
            Width::Qword=>u64::from_le_bytes(self.read(linear)?),
        })
    }

    pub(super) fn descriptor(&mut self,slot:GdtSlot,purpose:SegmentUse,cr0:u32)
        ->Result<Segment,PagedDescriptorError>
    {
        use PagedDescriptorError::*;
        let at=slot.address();
        if at%8!=0 {return Err(UnalignedSlot(at));}
        let mut bytes=self.read::<8>(u64::from(at)).map_err(Read)?;
        let (segment,update)=slot.admit(bytes,purpose).map_err(Descriptor)?;
        if let Some((_,access))=update {
            // Authorize the complete descriptor even though only A changes.
            let address=self.map(u64::from(at),Access::Write {wp:cr0&(1<<16)!=0}).map_err(Write)?;
            bytes[5]=access;
            self.descriptor=Some((address..address+8,bytes));
        }
        Ok(segment)
    }

    pub(super) fn seal(self)->PreparedMemory<'a,'b> {
        let mut marks=BTreeMap::<u32,u8>::new();
        for (at,bits) in self.pages.iter().flat_map(AccessPage::marks) {
            marks.entry(at).and_modify(|previous|*previous|=bits).or_insert(bits);
        }
        PreparedMemory {owner:self.owner,marks,descriptor:self.descriptor}
    }
}

impl PreparedMemory<'_,'_> {
    pub(super) fn publish(self)->u8 {
        // Holding the original exclusive borrow prevents publication to a
        // different owner or any mutation of this owner since preparation.
        for (at,data) in self.marks {self.owner.write_claimed(at..at+1,&[data]);}
        if let Some((range,descriptor))=self.descriptor {
            self.owner.write_claimed(range,&descriptor);
            8
        } else {0}
    }
}
