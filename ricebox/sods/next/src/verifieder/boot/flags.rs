//! EFLAGS image and commit for nonvirtual protected32 CPL 0.
//! Intel SDM Vol. 2B, PUSHFD and POPFD (Table 4-21).

pub(crate) const RF:u32=1<<16;
const ID:u32=1<<21;
const POP_WRITABLE:u32=0x0024_7fd5;
const IRET_WRITABLE:u32=POP_WRITABLE|RF|(1<<19)|(1<<20);

// No asynchronous/tracing/task-boundary delivery in this profile.
pub(crate) const EXCLUDED_FLAGS:u32=(1<<8)|(1<<9)|(1<<14)|RF|(1<<17);

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum FlagsError {
    OutsideControl { bits: u32 },
    OutsideIdChange,
}

pub(crate) fn stack_image(flags:u32)->u32 { flags & 0x00fc_ffff }

pub(crate) fn admit_stack_flags(old:u32,undefined:u32,frame:u32)
    -> Result<(u32,u32),FlagsError>
{
    // CPL0 POPFD takes only architecturally writable bits from the stack.
    // RF is always cleared; reserved bits, VM, VIP and VIF stay unchanged.
    let defined=POP_WRITABLE | RF;
    let next=(old & !defined) | (frame & POP_WRITABLE);
    let excluded=next & EXCLUDED_FLAGS;
    if excluded!=0 { return Err(FlagsError::OutsideControl{bits:excluded}); }
    // This partial owner has no checked CPUID/ID-capability declaration.
    if (old ^ next)&ID!=0 { return Err(FlagsError::OutsideIdChange); }
    Ok((next,undefined & !defined))
}

/// Same-privilege IRETD at CPL 0, without VM, task or interrupt transition.
pub(crate) fn admit_return_flags(old:u32,undefined:u32,frame:u32)
    -> Result<(u32,u32),FlagsError>
{
    // VM selects a different frame shape instead of changing a flag in
    // this shape. VIF and VIP are inert here (CR4.VME=PVI=0), not ignored.
    let outside=frame & (EXCLUDED_FLAGS & !RF);
    if outside!=0 {return Err(FlagsError::OutsideControl {bits:outside});}
    let next=(old & !IRET_WRITABLE) | (frame & IRET_WRITABLE);
    if ((old ^ next)|undefined)&ID!=0 {return Err(FlagsError::OutsideIdChange);}
    Ok((next,undefined & !IRET_WRITABLE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_agree_with_independent_bit_positions() {
        let writable=[0,2,4,6,7,8,9,10,11,12,13,14,18,21];
        let old=2|(1<<19)|(1<<20); // Reserved bit 1 and both virtual flags.
        assert_eq!(admit_stack_flags(old|ID,0,0),Err(FlagsError::OutsideIdChange));
        assert_eq!(admit_stack_flags(old|ID,0,ID),Ok((old|ID,0)));
        assert_eq!(admit_stack_flags(old|RF,0,0),Ok((old,0)));
        for bit in 0..32 {
            let lane=1u32<<bit;
            let expected=if matches!(bit,16|17|24..=31) { 0 } else { lane };
            assert_eq!(stack_image(lane),expected);
            let loaded=admit_stack_flags(old,0x10,lane);
            match bit {
                8|9|14=>assert_eq!(loaded,Err(FlagsError::OutsideControl{bits:lane})),
                21=>assert_eq!(loaded,Err(FlagsError::OutsideIdChange)),
                _=>assert_eq!(loaded,Ok((old|if writable.contains(&bit) {lane} else {0},0))),
            }
        }
    }
}
