//! The guest process's file table and Linux syscall effects.
pub mod elf;
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) mod elf_source;
pub(crate) mod files;
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) mod launch_input;
pub(crate) mod syscalls;
