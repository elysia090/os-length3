//! No-wait x87 control state and the early device-availability gate.
//! An admitted boot handoff does not specify the initial x87 register bank.

const EM:u32=1<<2;
const TS:u32=1<<3;
const CONDITIONS:u16=(1<<8)|(1<<9)|(1<<10)|(1<<14);

/// Unlike FWAIT, these no-wait x87 operations don't consult CR0.MP.
pub(crate) fn unavailable(cr0:u32)->bool { cr0 & (EM|TS)!=0 }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum X87Error { UnknownAtHandoff, UnknownStatus(u16) }

/// Known control/status/tag projection. The physical 80-bit registers
/// and instruction/data pointer image are not bound by this view.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct ControlView {
    pub control:u16,
    /// Zero represents an undefined condition bit, not its actual value.
    pub status:u16,
    pub undefined_status:u16,
    pub tag:u16,
}

pub(crate) enum Register { Control, Status }

impl ControlView {
    pub(crate) fn initialized()->Self {
        Self { control:0x037f,status:0,undefined_status:0,tag:0xffff }
    }

    /// Observations sample the old word before declaring the four x87
    /// condition bits undefined. Neither writes the data stack.
    pub(crate) fn observe(mut self,register:Register)->Result<(u16,Self),X87Error> {
        let value=match register {
            Register::Control=>self.control,
            Register::Status if self.undefined_status==0=>self.status,
            Register::Status=>return Err(X87Error::UnknownStatus(self.undefined_status)),
        };
        self.status&=!CONDITIONS;
        self.undefined_status|=CONDITIONS;
        Ok((value,self))
    }
}
