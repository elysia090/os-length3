//! Produce candidate effects, not execution authority.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) mod affine_cut;
