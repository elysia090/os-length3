//! Shared by the CPU and the standalone Image directory.
/// One full graph of instruction starts fits in the placement index.
pub(crate) const START_LIMIT: usize = 1 << 16;
/// Retain addresses across one full turnover of placements. Repeated
/// content consumes a directory entry at each address but only one rule.
pub(crate) const ENTRY_LIMIT: usize = 2 * START_LIMIT;
