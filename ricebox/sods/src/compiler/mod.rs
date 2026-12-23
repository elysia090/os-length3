//! Produce candidate effects, not execution authority.
pub mod region;
pub mod wasm;
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) mod witness;
