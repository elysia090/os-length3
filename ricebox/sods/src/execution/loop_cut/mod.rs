//! Admit precisely bounded evaluator inputs for the current owner.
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
