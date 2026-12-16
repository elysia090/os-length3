//! Check the ordinary flat Protected32 no-error frame, not guest fallback.

use super::{
    DescriptorError, FlagsError, GdtSlot, ProtectedEntry, Segment, SegmentUse, claim, control,
    flags::{EXCLUDED_FLAGS,RF,admit_return_flags},
};
use crate::compiler::x86::SegmentRegister;
use std::ops::Range;

const TF:u32=1<<8;
const IF:u32=1<<9;
const NT:u32=1<<14;
const VM:u32=1<<17;
pub(crate) const FRAME_BYTES:usize=12;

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
        let code=accessed_code(self.slot,bytes)?;
        Ok(Target {gate:self.gate,code})
    }
}

fn accessed_code(slot:GdtSlot,bytes:[u8;8])->Result<Segment,TargetError> {
    let (code,update)=slot.admit(bytes,SegmentUse::Code).map_err(TargetError::Descriptor)?;
    // These closed slices do not include descriptor writes or the
    // hardware ordering of an A-bit write against any later fault.
    if update.is_some() {return Err(TargetError::AccessedBit);}
    Ok(code)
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

/// Refusal is not an architectural exception or a partially performed return.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum InterruptReturnError {
    OutsideProfile,
    InterruptShadow,
    StackExtent(u32),
    StackProjection,
    Flags(FlagsError),
    Code(DescriptorError),
    CodeRam,
    CodeAccessedBit,
}

/// The unpaged CPL 0 three-word stack shape is independent of the
/// eventual target. Only own ordinary RAM is allowed for this read.
pub(crate) struct ReturnStack { old:ProtectedEntry, range:Range<u32> }

impl ReturnStack {
    pub(crate) fn checked(s:&ProtectedEntry,address:u32,advance:u32)->Result<Self,InterruptReturnError> {
        use InterruptReturnError::*;
        let prohibited=EXCLUDED_FLAGS & !RF;
        if !control::unpaged(s) || (s.rflags | s.undefined_rflags) & prohibited != 0
            || !s.segments.get(SegmentRegister::Cs).is_some_and(Segment::flat_code)
            || !s.segments.get(SegmentRegister::Ss).is_some_and(Segment::flat_data)
        {return Err(OutsideProfile);}
        if s.ss_shadow {return Err(InterruptShadow);}
        let esp=s.gpr[4];
        let range=claim(esp,FRAME_BYTES).map_err(|_|StackExtent(esp))?;
        if address!=range.start || advance!=range.end {return Err(StackProjection);}
        Ok(Self {old:*s,range})
    }

    pub(crate) fn range(&self)->Range<u32> {self.range.clone()}

    pub(crate) fn admit(self,bytes:[u8;FRAME_BYTES])->Result<ReturnTarget,InterruptReturnError> {
        use InterruptReturnError::*;
        let [p0,p1,p2,p3,c0,c1,_,_,f0,f1,f2,f3]=bytes;
        let mut next=self.old;
        let image=u32::from_le_bytes([f0,f1,f2,f3]);
        (next.rflags,next.undefined_rflags)=admit_return_flags(next.rflags,next.undefined_rflags,image)
            .map_err(Flags)?;
        let slot=GdtSlot::checked(next.gdtr,u16::from_le_bytes([c0,c1])).map_err(Code)?;
        next.gpr[4]=self.range.end;
        next.eip=u32::from_le_bytes([p0,p1,p2,p3]);
        Ok(ReturnTarget {next,slot})
    }
}

pub(crate) struct ReturnTarget { next:ProtectedEntry, slot:GdtSlot }

impl ReturnTarget {
    pub(crate) fn address(&self)->u32 {self.slot.address()}

    pub(crate) fn admit(self,bytes:[u8;8])->Result<Returned,InterruptReturnError> {
        use InterruptReturnError::*;
        let code=accessed_code(self.slot,bytes).map_err(|error|match error {
            TargetError::Descriptor(reason)=>Code(reason),
            TargetError::AccessedBit=>CodeAccessedBit,
        })?;
        let mut next=self.next;
        next.segments.loaded(SegmentRegister::Cs,code);
        Ok(Returned(next))
    }
}

pub(crate) struct Returned(ProtectedEntry);

impl Returned {
    pub(crate) fn publish(self,s:&mut ProtectedEntry) {*s=self.0;}
}
