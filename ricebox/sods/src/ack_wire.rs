//! Private, bounded transcript of one opted-in stdout operation. A byte-for-byte
//! reply is checked inside Rust; only the already selected receiver may supply it.

pub const LIMIT: usize = 4096;
pub const HEADER: usize = 48;
pub const EPOCH: u32 = 1; // This prototype does not migrate or reopen a stream.
const MAGIC: [u8; 4] = *b"ASO1";

pub(crate) fn offer(realm: [u64; 2], owner: u64, sequence: u64, bytes: &[u8]) -> Vec<u8> {
    let mut wire = Vec::with_capacity(HEADER + bytes.len());
    wire.extend_from_slice(&MAGIC);
    wire.extend_from_slice(&realm[0].to_le_bytes());
    wire.extend_from_slice(&realm[1].to_le_bytes());
    wire.extend_from_slice(&EPOCH.to_le_bytes());
    wire.extend_from_slice(&1u32.to_le_bytes()); // one stdout stream
    wire.extend_from_slice(&owner.to_le_bytes());
    wire.extend_from_slice(&sequence.to_le_bytes());
    wire.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    wire.extend_from_slice(bytes);
    wire
}

pub(crate) fn accepted(wire: &[u8], receipt: &[u8]) -> Option<u32> {
    let (offered, tail) = receipt.split_at_checked(wire.len())?;
    let accepted = u32::from_le_bytes(tail.try_into().ok()?);
    (wire == offered && accepted as usize <= wire.len() - HEADER).then_some(accepted)
}
