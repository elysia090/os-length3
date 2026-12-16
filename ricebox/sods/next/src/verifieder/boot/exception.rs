//! Check the ordinary flat Protected32 no-error frame, not guest fallback.

use super::{DescriptorError, GdtSlot, ProtectedEntry, Segment, SegmentUse, claim};
use crate::compiler::x86::SegmentRegister;
use std::ops::Range;

const TF:u32=1<<8;
const IF:u32=1<<9;
const NT:u32=1<<14;
const RF:u32=1<<16;
const VM:u32=1<<17;
const FRAME_BYTES:usize=12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateError { Limit, Address, Format, NotPresent }

pub(crate) struct GateSlot(u32);

impl GateSlot {
    pub(crate) fn checked((base,limit):(u32,u16),vector:u8)->Result<Self,GateError> {
        let offset=u16::from(vector)*8;
        if offset+7>limit {return Err(GateError::Limit);}
        let at=base.checked_add(u32::from(offset)).ok_or(GateError::Address)?;
        at.checked_add(7).ok_or(GateError::Address)?;
        Ok(Self(at))
    }

    pub(crate) fn address(&self)->u32 { self.0 }

    pub(crate) fn admit(self,bytes:[u8;8])->Result<Gate,GateError> {
        let [ip0,ip1,s0,s1,reserved,access,ip2,ip3]=bytes;
        let kind=access&0x1f;
        if reserved!=0 || !matches!(kind,0xe|0xf) {return Err(GateError::Format);}
        if access&0x80==0 {return Err(GateError::NotPresent);}
        // Gate DPL is not an instruction-generated INT privilege check.
        Ok(Gate {cs:u16::from_le_bytes([s0,s1]),ip:u32::from_le_bytes([ip0,ip1,ip2,ip3]),
                 interrupt:kind==0xe})
    }
}

pub(crate) struct Gate { cs:u16, ip:u32, interrupt:bool }

impl Gate {
    pub(crate) fn target(self,gdtr:(u32,u16))->Result<TargetSlot,DescriptorError> {
        let slot=GdtSlot::checked(gdtr,self.cs)?;
        Ok(TargetSlot {gate:self,slot})
    }
}

pub(crate) struct TargetSlot { gate:Gate, slot:GdtSlot }
pub(crate) struct Target { gate:Gate, code:Segment }

pub(crate) enum TargetError { Descriptor(DescriptorError), AccessedBit }

impl TargetSlot {
    pub(crate) fn address(&self)->u32 { self.slot.address() }

    pub(crate) fn admit(self,bytes:[u8;8])->Result<Target,TargetError> {
        let (code,update)=self.slot.admit(bytes,SegmentUse::Code)
            .map_err(TargetError::Descriptor)?;
        // A clear bit can be written before a later exception-delivery
        // fault. That ordering is not in the no-side-effect refusal slice.
        if update.is_some() {return Err(TargetError::AccessedBit);}
        Ok(Target {gate:self.gate,code})
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum FrameError { Flags(u32), Shadow, StackSegment, StackExtent(u32) }

/// A checked full frame plus the exact live handler state. The saved RF
/// is set for this fault class, not obtained through the PUSHFD image.
pub(crate) struct Frame {
    old:ProtectedEntry,
    range:Range<u32>,
    bytes:[u8;FRAME_BYTES],
}

impl Frame {
    pub(crate) fn checked(s:&ProtectedEntry)->Result<Self,FrameError> {
        if s.ss_shadow {return Err(FrameError::Shadow);}
        let missing=s.undefined_rflags&!RF;
        if missing!=0 {return Err(FrameError::Flags(missing));}
        let old_cs=s.segments.get(SegmentRegister::Cs).ok_or(FrameError::StackSegment)?;
        if !old_cs.flat_code() || !s.segments.get(SegmentRegister::Ss).is_some_and(Segment::flat_data) {
            return Err(FrameError::StackSegment);
        }
        let top=s.gpr[4];
        let start=top.checked_sub(FRAME_BYTES as u32).ok_or(FrameError::StackExtent(top))?;
        let range=claim(start,FRAME_BYTES).map_err(|_|FrameError::StackExtent(top))?;
        let mut bytes=[0;FRAME_BYTES];
        for (dst,word) in bytes.chunks_exact_mut(4).zip([s.eip,u32::from(old_cs.selector),s.rflags|RF]) {
            dst.copy_from_slice(&word.to_le_bytes());
        }
        Ok(Self {old:*s,range,bytes})
    }

    pub(crate) fn range(&self)->Range<u32> { self.range.clone() }

    pub(crate) fn finish(self,target:Target)->(Range<u32>,[u8;FRAME_BYTES],ProtectedEntry) {
        let Target {gate,code}=target;
        let mut s=self.old;
        let mask=TF|NT|VM|RF|if gate.interrupt {IF} else {0};
        s.rflags&=!mask;
        s.undefined_rflags&=!mask;
        s.gpr[4]=self.range.start;
        s.eip=gate.ip; // The selected flat 32-bit code segment spans all u32.
        s.segments.loaded(SegmentRegister::Cs,code);
        (self.range,self.bytes,s)
    }
}
