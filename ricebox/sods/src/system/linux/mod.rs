//! The guest process's file table and Linux syscall effects.
pub mod elf;
pub(crate) mod elf_source;
pub(crate) mod files;
pub(crate) mod launch_input;
pub(crate) mod syscalls;
pub(crate) mod pipe;
pub(crate) mod random;
pub(crate) mod signals;
