//! Admit precisely bounded evaluator inputs for the current owner.
//! The root and order engines answer "the first lap at which a word
//! changes the branch" for every loop shape that reduces to one.
pub(crate) mod coset;
pub(crate) mod exit;
pub(crate) mod order_clock;
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) mod cut;
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) mod observation;
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) mod polynomial;

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CutRefusal {
    Meaning = 1,
    Owner,
    Generation,
    Bytes,
    Entry,
    Trap,
    Capacity,
    Mode,
    Prefix,
    Overlap,
}
