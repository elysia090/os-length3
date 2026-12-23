//! Shared x86 execution for local processes, delegated processes and guest kernels.
#[cfg(target_arch = "wasm32")]
mod abi;
mod catalog;
pub mod compiler;
pub mod cpu;
pub mod execution;
pub mod machine;
pub mod memory;
pub mod process;
pub mod program;
mod support;
