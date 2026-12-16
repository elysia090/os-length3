//! Register-only control setup while paging is off. A CR3 value is not
//! memory authority; no page-table bytes are read in this closed stage.

use crate::compiler::x86::{ControlAccess, ControlRegister, Gpr, RegisterAccess};
use super::ProtectedEntry;

const PE:u32 = 1<<0;
const ET:u32 = 1<<4;
// PE, MP, EM, TS, ET, NE, WP and AM. No cache-control state.
const UNPAGED_CR0:u32 = 0x0005_003f;
const PG:u32 = 1<<31;
const PAE:u32 = 1<<5;
const ROOT_OFFSET:u32 = 0xfff;
const IA32_EFER:u32 = 0xc000_0080;
const LME:u64 = 1<<8;
const LMA:u64 = 1<<10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paging { Legacy32, Pae, Ia32e4 }

/// Domain exclusions are reported as exact cuts, not delivered guest faults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlError {
    ProtectionDisabled,
    Cr0Bits(u32),
    Cr3Bits(u32),
    Cr4Bits(u32),
    MsrIndex(u32),
    EferBits(u64),
    LongModeNeedsPae,
    PagingNotInstalled { mode: Paging, root: u32 },
}

fn ready_cr0(x:u32)->bool { x & (PE|ET) == PE|ET && x & !UNPAGED_CR0 == 0 }

pub(crate) fn unpaged(s:&ProtectedEntry) -> bool {
    ready_cr0(s.cr0) && s.cr3 & ROOT_OFFSET == 0 && s.cr4 & !PAE == 0 && s.efer & !LME == 0
}

pub(crate) fn ia32e4(s:&ProtectedEntry) -> bool {
    ready_cr0(s.cr0 & !PG) && s.cr0 & PG != 0 && s.cr3 & ROOT_OFFSET == 0
        && s.cr4==PAE && s.efer==LME|LMA
}

/// Construct, but never apply, the only permitted architectural writes.
pub(crate) struct Change(Update);

enum Update {
    Control(ControlRegister,u32),
    Gpr(Gpr,u32),
    Pair { eax:u32,edx:u32 },
    Efer(u64),
    ActivateIa32e4(u32),
}

pub(crate) fn prepare(s:&ProtectedEntry,access:ControlAccess) -> Result<Change,ControlError> {
    use ControlRegister::*;
    use RegisterAccess::*;
    debug_assert!(unpaged(s));
    Ok(Change(match access {
        ControlAccess::Mov { register,gpr,access:Read } => {
            let value = match register { Cr0=>s.cr0, Cr3=>s.cr3, Cr4=>s.cr4 };
            Update::Gpr(gpr,value)
        }
        ControlAccess::Mov { register,gpr,access:Write } => {
            let value = s.gpr[gpr.index()];
            let checked = match register {
                Cr0 => {
                    if value & PE == 0 { return Err(ControlError::ProtectionDisabled); }
                    let extra = value & !(UNPAGED_CR0|PG);
                    if extra != 0 { return Err(ControlError::Cr0Bits(extra)); }
                    if value & PG != 0 {
                        let mode=select_paging(s)?;
                        if mode==Paging::Ia32e4 { return Ok(Change(Update::ActivateIa32e4(value|ET))); }
                        return Err(ControlError::PagingNotInstalled { mode,root:s.cr3 });
                    }
                    value | ET // ET cannot be cleared by MOV to CR0.
                }
                Cr3 => {
                    // An aligned low-4GiB common root; no PWT/PCD, PCID,
                    // legacy-PAE 32-byte offsets, or page-table reads here.
                    let low = value & ROOT_OFFSET;
                    if low != 0 { return Err(ControlError::Cr3Bits(low)); }
                    value
                }
                Cr4 => {
                    let extra = value & !PAE;
                    if extra != 0 { return Err(ControlError::Cr4Bits(extra)); }
                    value
                }
            };
            Update::Control(register,checked)
        }
        ControlAccess::Msr(direction) => {
            if s.gpr[1] != IA32_EFER { return Err(ControlError::MsrIndex(s.gpr[1])); }
            match direction {
                Read => Update::Pair {eax:s.efer as u32,edx:(s.efer>>32) as u32},
                Write => {
                    let value = (u64::from(s.gpr[2])<<32)|u64::from(s.gpr[0]);
                    let extra = value & !LME;
                    if extra != 0 { return Err(ControlError::EferBits(extra)); }
                    Update::Efer(value)
                }
            }
        }
    }))
}

impl Change {
    /// Return whether the hardware active mode changed. No translation,
    /// byte fetch, or compatibility instruction occurs in this commit.
    pub(crate) fn publish(self,s:&mut ProtectedEntry)->bool {
        use ControlRegister::*;
        match self.0 {
            Update::ActivateIa32e4(value)=>{
                s.cr0=value;
                s.efer|=LMA;
                debug_assert!(ia32e4(s));
                return true;
            }
            Update::Control(Cr0,value)=>s.cr0=value,
            Update::Control(Cr3,value)=>s.cr3=value,
            Update::Control(Cr4,value)=>s.cr4=value,
            Update::Efer(value)=>s.efer=value,
            Update::Gpr(gpr,value)=>s.gpr[gpr.index()]=value,
            Update::Pair {eax,edx}=>{s.gpr[0]=eax;s.gpr[2]=edx;}
        }
        debug_assert!(unpaged(s));
        false
    }
}

/// The exact discriminator at the current PE=1, LA57=0, CS.L=0,
/// no-16-bit-TSS cut. Activation requires its distinct prepared update.
/// The boot owner has no LTR or task switch, so its unusable TR is unchanged.
fn select_paging(s:&ProtectedEntry) -> Result<Paging,ControlError> {
    match (s.efer&LME != 0,s.cr4&PAE != 0) {
        (false,false)=>Ok(Paging::Legacy32),
        (false,true)=>Ok(Paging::Pae),
        (true,true)=>Ok(Paging::Ia32e4),
        (true,false)=>Err(ControlError::LongModeNeedsPae),
    }
}
