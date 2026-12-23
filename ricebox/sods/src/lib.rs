//! x86-64 execution in WebAssembly. See ARCHITECTURE.md.
#[cfg(target_arch = "wasm32")]
mod abi;
pub mod arch;
mod cache;
pub mod exec;
pub mod host;
pub mod jit;
pub mod mem;
pub(crate) mod solver;
mod support;
pub mod system;
