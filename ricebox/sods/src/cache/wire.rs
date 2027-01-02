//! SDDIR002 is written by the standalone index and read by the CPU.
//! Fields are little-endian and packed, with no native struct padding.
pub(super) const TAG: &[u8; 8] = b"SDDIR002";
pub(super) const KEY: usize = TAG.len();
pub(super) const BASE: usize = KEY + size_of::<u32>();
pub(super) const THROUGH: usize = BASE + size_of::<u64>();
pub(super) const SNAPSHOT: usize = THROUGH + size_of::<u64>();
pub(super) const COUNT: usize = SNAPSHOT + size_of::<u8>();
pub(super) const HEADER: usize = COUNT + size_of::<u16>();
// One slot followed by its rule, chunk and plan identifiers.
pub(super) const ROW: usize = size_of::<u8>() + 3 * size_of::<u32>();

// The low PC byte selects a slot. All other bits identify its section.
pub(super) const SLOTS: usize = 1 << u8::BITS;
pub(super) const WORD_BITS: usize = u64::BITS as usize;
pub(super) const WORDS: usize = SLOTS.div_ceil(WORD_BITS);

pub(super) fn section(pc: u32) -> u32 { pc >> u8::BITS }

pub(super) fn position(slot: u8) -> (usize, u64) {
    let slot = slot as usize;
    (slot / WORD_BITS, 1u64 << (slot % WORD_BITS))
}

// SDK transport budget. The private request adds four u64 words
// (image, reader, owner and ticket) to the largest possible snapshot.
pub(super) const SCOPE: usize = 4 * size_of::<u64>();
pub(crate) const TRANSFER: usize = 4096;
const _: () = assert!(SCOPE + HEADER + SLOTS * ROW <= TRANSFER);
