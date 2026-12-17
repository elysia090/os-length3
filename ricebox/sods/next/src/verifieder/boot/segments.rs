//! Segment admission and disclosed cache state. No guest memory is accessed here.
//! Intel SDM vol. 3A, sections 3.4.4 through 3.4.5.

use crate::compiler::x86::SegmentRegister;

const ACCESSED: u8 = 1;
const PRESENT_RING0_DATA: u8 = 0x92;
const PRESENT_RING0_CODE: u8 = 0x9a;
const DEFAULT32: u8 = 0x40;
const LONG: u8 = 0x20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub selector: u16,
    pub base: u32,
    pub limit: u32,
    /// Present, privilege, system/type and accessed bits (descriptor byte 5).
    pub access: u8,
    /// Granularity, size, long and available bits (high half of byte 6).
    pub flags: u8,
}

impl Segment {
    pub(super) fn from_descriptor(selector: u16, bytes: [u8; 8]) -> Self {
        let [l0,l1,b0,b1,b2,access,upper,b3] = bytes;
        let mut limit = u32::from_le_bytes([l0,l1,upper & 0xf,0]);
        let flags = upper & 0xf0;
        if flags & 0x80 != 0 { limit = (limit << 12) | 0xfff; }
        Self { selector,base:u32::from_le_bytes([b0,b1,b2,b3]),limit,access,flags }
    }

    fn flat(self, access: u8, code_size:u8) -> bool {
        self.base == 0 && self.limit == u32::MAX && self.access & !ACCESSED == access
            && self.flags & (DEFAULT32 | LONG) == code_size
            && self.selector & 7 == 0 && self.selector != 0
    }

    pub(crate) fn flat_data(self) -> bool { self.flat(PRESENT_RING0_DATA,DEFAULT32) }
    pub(crate) fn flat_code(self) -> bool { self.flat(PRESENT_RING0_CODE,DEFAULT32) }
    pub(crate) fn flat_long_code(self) -> bool { self.flat(PRESENT_RING0_CODE,LONG) }
}

/// A null load exposes a selector, not a checked hidden descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cached { Unknown, Null(u16), Descriptor(Segment) }

/// Cache authority is separate from the live GDT register and memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segments([Cached; 6]);

impl Segments {
    pub(super) fn handoff(gdt: &[u8; 32]) -> Self {
        let code = Segment::from_descriptor(0x10,gdt[16..24].try_into().unwrap());
        let data = Segment::from_descriptor(0x18,gdt[24..32].try_into().unwrap());
        use Cached::{Descriptor as Cache,Unknown};
        Self([Cache(data),Cache(code),Cache(data),Cache(data),Unknown,Unknown])
    }

    /// Only a descriptor previously loaded and checked by the owner.
    pub fn get(self, register: SegmentRegister) -> Option<Segment> {
        if let Cached::Descriptor(segment)=self.0[register.index()] {Some(segment)} else {None}
    }

    /// Disclose the visible value even if there is no checked hidden cache.
    pub fn selector(self,register:SegmentRegister)->Option<u16> {
        match self.0[register.index()] {
            Cached::Unknown=>None,
            Cached::Null(selector)=>Some(selector),
            Cached::Descriptor(segment)=>Some(segment.selector),
        }
    }

    pub(crate) fn loaded(&mut self, register: SegmentRegister, value: Segment) {
        self.0[register.index()] = Cached::Descriptor(value);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DescriptorError {
    Selector,
    Limit,
    Address,
    Profile,
    CodeDestination,
    NullStackPrivilege { cpl:u8, rpl:u8 },
}

#[derive(Clone, Copy)]
pub(crate) enum SegmentUse { Data, Code, LongCode }

/// Produced only by the known-Long64 MOV segment effect. The null
/// selector branch has no descriptor-table dependency.
pub(crate) enum LongSegment { Null(NullLoad), Descriptor(GdtSlot) }

pub(crate) struct NullLoad { register:SegmentRegister, selector:u16 }

impl NullLoad {
    pub(crate) fn publish(self,cache:&mut Segments) {
        // Some models clear the hidden base, others preserve it or leave
        // it unspecified. Claim only the visible selector here.
        cache.0[self.register.index()]=Cached::Null(self.selector);
    }
}

impl LongSegment {
    pub(crate) fn checked(table:(u32,u16),cpl:u8,register:SegmentRegister,selector:u16)
        ->Result<Self,DescriptorError>
    {
        use DescriptorError::*;
        if register==SegmentRegister::Cs {return Err(CodeDestination);}
        if selector<=3 {
            let rpl=selector as u8;
            if register==SegmentRegister::Ss && (cpl>=3 || rpl!=cpl) {
                return Err(NullStackPrivilege {cpl,rpl});
            }
            Ok(Self::Null(NullLoad {register,selector}))
        } else if cpl==0 {
            Ok(Self::Descriptor(GdtSlot::checked(table,selector)?))
        } else {
            Err(Profile)
        }
    }
}

/// A non-null ring0 GDT slot, including all eight bytes within the inclusive
/// table limit. The owner also checks the physical span before obtaining bytes.
pub(crate) struct GdtSlot { at: u32, selector: u16 }

impl GdtSlot {
    pub(crate) fn checked((base,limit): (u32,u16), selector: u16) -> Result<Self,DescriptorError> {
        if selector & 7 != 0 || selector == 0 { return Err(DescriptorError::Selector); }
        if selector + 7 > limit { return Err(DescriptorError::Limit); }
        let at = base.checked_add(u32::from(selector)).ok_or(DescriptorError::Address)?;
        at.checked_add(7).ok_or(DescriptorError::Address)?;
        Ok(Self { at,selector })
    }

    pub(crate) fn address(&self) -> u32 { self.at }

    /// A sealed cache candidate and, when needed, the exact A-bit update.
    pub(crate) fn admit(self, bytes: [u8;8], purpose: SegmentUse)
        -> Result<(Segment,Option<(u32,u8)>),DescriptorError>
    {
        let mut segment = Segment::from_descriptor(self.selector,bytes);
        let admitted=match purpose {
            SegmentUse::Data=>segment.flat_data(),
            SegmentUse::Code=>segment.flat_code(),
            SegmentUse::LongCode=>segment.flat_long_code(),
        };
        if !admitted { return Err(DescriptorError::Profile); }
        let old = segment.access;
        segment.access |= ACCESSED;
        let update = (old != segment.access).then_some((self.at + 5,segment.access));
        Ok((segment,update))
    }
}
