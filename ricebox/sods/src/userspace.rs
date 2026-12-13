// Private module list for the Linux ELF engine: only this artifact imports host I/O.
#[cfg(target_arch = "wasm32")]
mod abi;
pub mod cache;
mod catalog;
mod code;
pub mod elf;
mod execute;
mod fs;
#[cfg(all(feature = "fusion-observation", any(target_arch = "wasm32", test)))]
mod fusion;
pub mod hot;
mod inline;
#[cfg_attr(not(target_arch="wasm32"),allow(dead_code))]
mod input;
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
mod learning;
mod linux;
pub mod memory;
pub mod program;
pub mod region;
pub mod rule;
pub mod runtime;
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
mod source;
pub mod tier;

#[cfg(all(target_arch = "wasm32", feature = "acknowledged-output"))]
mod ack_wire;
