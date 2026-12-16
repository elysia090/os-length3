// Private module list for the Linux ELF engine: only this artifact imports host I/O.
#[cfg(target_arch = "wasm32")]
mod abi;
#[path = "memory/index/mod.rs"]
pub mod cache;
mod catalog;
mod code;
#[path = "process/elf.rs"]
pub mod elf;
#[path = "execution/interpreter.rs"]
mod execute;
pub mod hot;
mod inline;
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
mod learning;
pub mod memory;
mod process;
pub mod program;
#[path = "compiler/region.rs"]
pub mod region;
pub mod rule;
#[path = "execution/runtime/mod.rs"]
pub mod runtime;
#[path = "compiler/wasm/mod.rs"]
pub mod tier;

#[cfg(all(target_arch = "wasm32", feature = "acknowledged-output"))]
mod ack_wire;
