//! Same-owner, unpaged delivery of a proven fault with no error word.

use super::{Fault,ProtectedOwner};
use crate::{compiler::x86::SynchronousFault,verifieder::boot::{
    DescriptorError,GateError,ProtectedEntry,
    exception::{FRAME_BYTES,Frame,FrameError,GateSlot,InterruptReturnError,ReturnStack,Returned,TargetError},
}};
use std::ops::Range;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum DeliveryRange { FaultBytes, Gate, CodeDescriptor }

/// Scope refusal is not a recursively delivered second exception.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum DeliveryError {
    UnknownFlags(u32),
    InterruptShadow,
    OutsideStackSegment,
    StackExtent(u32),
    Gate(GateError),
    GateRam(Fault),
    Code(DescriptorError),
    CodeRam(Fault),
    CodeAccessedBit,
    FrameAliases(DeliveryRange),
}

impl From<FrameError> for DeliveryError {
    fn from(error:FrameError)->Self {
        match error {
            FrameError::Flags(bits)=>Self::UnknownFlags(bits),
            FrameError::Shadow=>Self::InterruptShadow,
            FrameError::StackSegment=>Self::OutsideStackSegment,
            FrameError::StackExtent(top)=>Self::StackExtent(top),
        }
    }
}

pub(super) struct Prepared<'a,'b> {
    owner:&'a mut ProtectedOwner<'b>,
    range:Range<u32>,
    bytes:[u8;FRAME_BYTES],
    next:ProtectedEntry,
}

pub(super) fn prepare<'a,'b>(owner:&'a mut ProtectedOwner<'b>,s:&ProtectedEntry,cause:SynchronousFault,
                            origin:Range<u32>)->Result<Prepared<'a,'b>,DeliveryError>
{
    let frame=Frame::checked(s)?;
    let slot=GateSlot::checked(s.idtr,cause.vector()).map_err(DeliveryError::Gate)?;
    let at=slot.address();
    let mut raw=[0;8];
    owner.read(at,&mut raw).map_err(DeliveryError::GateRam)?;
    let gate=slot.admit(raw).map_err(DeliveryError::Gate)?;
    let code_slot=gate.target(s.gdtr).map_err(DeliveryError::Code)?;
    let code_at=code_slot.address();
    owner.read(code_at,&mut raw).map_err(DeliveryError::CodeRam)?;
    let target=code_slot.admit(raw).map_err(|error|match error {
        TargetError::Descriptor(reason)=>DeliveryError::Code(reason),
        TargetError::AccessedBit=>DeliveryError::CodeAccessedBit,
    })?;
    let range=frame.range();
    for (read,label) in [(origin,DeliveryRange::FaultBytes),
                         (at..at+8,DeliveryRange::Gate),
                         (code_at..code_at+8,DeliveryRange::CodeDescriptor)] {
        if range.start<read.end && read.start<range.end {
            return Err(DeliveryError::FrameAliases(label));
        }
    }
    let (range,bytes,next)=frame.finish(target);
    Ok(Prepared {owner,range,bytes,next})
}

impl Prepared<'_,'_> {
    pub(super) fn publish(self,s:&mut ProtectedEntry) {
        self.owner.write_claimed(self.range,&self.bytes);
        *s=self.next;
    }
}

/// Both live reads are within the same exclusive owner interval. The
/// return receipt has no outstanding stores or later faulting checks.
pub(super) fn return_from(owner:&ProtectedOwner<'_>,s:&ProtectedEntry,address:u32,advance:u32)
    -> Result<Returned,InterruptReturnError>
{
    let stack=ReturnStack::checked(s,address,advance)?;
    let mut raw=[0;FRAME_BYTES];
    owner.read_claimed(stack.range(),&mut raw);
    let target=stack.admit(raw)?;
    let mut descriptor=[0;8];
    owner.read(target.address(),&mut descriptor).map_err(|_|InterruptReturnError::CodeRam)?;
    target.admit(descriptor)
}
