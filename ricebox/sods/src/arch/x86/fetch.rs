//! Shared instruction byte interface; process memory and bare physical RAM supply different reads.
/// Longest encoding permitted by x86, including all prefixes.
pub(crate) const MAX_INSTRUCTION: usize = 15;
pub const EXECUTE: u8 = 4;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault {
    pub address: u64,
    pub access: u8,
    pub present: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    Fault(Fault),
    TooLong,
    Unsupported,
}
/// The same opcode body can read from a process translation or a physical
/// machine. Both readers enforce their own fetch authority and precise boundary.
pub(crate) trait InstructionBytes {
    fn protected(&self) -> bool { false }
    fn byte(&mut self) -> Result<u8, DecodeError>;
    fn immediate(&mut self, count: usize) -> Result<u64, DecodeError> {
        let mut value = 0;
        for i in 0..count {
            value |= u64::from(self.byte()?) << (8 * i);
        }
        Ok(value)
    }
}
