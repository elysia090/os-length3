//! The admitted long-mode byte and instruction-address profile.

use super::meaning::Gpr;

pub const WORDS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outside {
    PrefixOrOpcode(u8),
    AfterRexW(u8),
    After0F(u8),
    MemoryExchange,
    MemoryCompare,
    MemoryArithmetic,
    MemoryLogic,
    OpcodeExtension { opcode: u8, field: u8 },
    NarrowEffect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    Empty,
    ScopeRange,
    OutsideProfile { pc: u64, reason: Outside },
    /// This authorized effect is not a member of a quiet register cut.
    EffectBoundary { pc: u64 },
    /// The observed operand is outside the current closed representation.
    UnrepresentableEffect { pc: u64 },
    /// This write is outside the current unsplit GPR layout.
    OutsideAffine { pc: u64, register: Gpr, width: Width },
    /// A pending architectural view cannot feed that wider computation.
    /// This excludes the candidate representation, not the instruction.
    ViewDependency { pc:u64, register:Gpr, available:Width, required:Width },
    Truncated { pc: u64, need: usize, available: usize },
    LengthLimit { pc: u64 },
    /// An otherwise admitted LEA encoded a register directly in ModRM.
    Ud { pc: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    Byte,
    Word,
    Dword,
    Qword,
}

impl Width {
    pub(crate) fn from_bits(bits: u64) -> Option<Self> {
        Some(match bits {8=>Self::Byte,16=>Self::Word,32=>Self::Dword,64=>Self::Qword,_=>return None})
    }
    pub fn mask(self) -> u64 { u64::MAX >> (64 - self.bits()) }
    pub fn write_keep_mask(self) -> u64 {
        match self { Self::Byte | Self::Word => !self.mask(), Self::Dword | Self::Qword => 0 }
    }
    pub fn bits(self) -> u64 {
        match self {
            Self::Byte => 8,
            Self::Word => 16,
            Self::Dword => 32,
            Self::Qword => 64,
        }
    }
}

#[derive(Default, Clone, Copy)]
pub(super) struct Prefixes {
    operand16: bool,
    rex: Option<u8>,
    cs:bool,
    fs:bool,
}

impl Prefixes {
    /// Presence matters independently of REX bits. A following legacy
    /// operand-size prefix cancels REX; the last effective REX wins.
    pub fn take(&mut self, byte: u8) -> bool {
        match byte {
            0x66 => {
                self.operand16 = true;
                self.rex = None;
            }
            0x2e=>{self.cs=true;self.rex=None;},
            0x64=>{self.fs=true;self.rex=None;},
            0x40..=0x4f => self.rex = Some(byte),
            _ => return false,
        }
        true
    }

    pub fn rex(self)->bool {self.rex.is_some()}
    pub fn plain(self)->bool { !self.cs && !self.fs && !self.operand16 && self.rex.is_none() }
    pub fn cs(self)->bool {self.cs}
    pub fn fs(self)->bool {self.fs}
    pub fn operand16(self)->bool {self.operand16}
    pub fn long_default_control(self)->bool {!self.cs&&!self.fs&&!self.operand16}
    pub fn legacy(&mut self) {self.rex=None;}

    pub fn width(self) -> Width {
        if self.bits() & 8 != 0 { Width::Qword }
        else if self.operand16 { Width::Word }
        else { Width::Dword }
    }

    pub fn bits(self) -> u8 {
        self.rex.unwrap_or(0)
    }

    pub fn r(self) -> bool { self.bits() & 4 != 0 }
    pub fn x(self) -> bool { self.bits() & 2 != 0 }
    pub fn b(self) -> bool { self.bits() & 1 != 0 }

    pub fn outside(self, opcode: u8) -> Outside {
        if self.bits() & 8 != 0 { Outside::AfterRexW(opcode) }
        else { Outside::PrefixOrOpcode(opcode) }
    }
}

fn canonical_half(rip: u64) -> Option<bool> {
    const LOW: u64 = 1 << 47;
    const HIGH: u64 = !((1 << 47) - 1);
    match rip {
        0..LOW => Some(false),
        HIGH..=u64::MAX => Some(true),
        _ => None,
    }
}

pub(super) fn scope_end(base: u64, length: usize) -> Result<u64, DecodeError> {
    if length == 0 {
        return Err(DecodeError::Empty);
    }
    let end = u64::try_from(length).ok()
        .and_then(|size| base.checked_add(size))
        .ok_or(DecodeError::ScopeRange)?;
    if canonical_half(base).is_none() || canonical_half(base) != canonical_half(end) {
        return Err(DecodeError::ScopeRange);
    }
    Ok(end)
}
