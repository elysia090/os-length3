//! Operand effects for the initial, nonvirtualized 32-bit protected profile.
//! This decoder consumes bytes supplied by the physical owner's funded window.

pub(crate) const IF: u32 = 1 << 9;
pub(crate) const DF: u32 = 1 << 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outside {
    Opcode(u8),
    Privilege,
}

/// Retain every bit except the admitted flag. CLI is a privilege-dependent
/// IF clear here, not a virtual VIF clear and not an emulated exception.
pub(crate) fn flag_mask(byte: u8, selector: u16, eflags: u32) -> Result<u32, Outside> {
    match byte {
        0xfc => Ok(!DF),
        0xfa if u32::from(selector & 3) <= ((eflags >> 12) & 3) => Ok(!IF),
        0xfa => Err(Outside::Privilege),
        byte => Err(Outside::Opcode(byte)),
    }
}
