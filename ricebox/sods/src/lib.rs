//! Guest execution and instruction decoding, owned by Rust in both artifacts.
#[path = "cpu/fetch.rs"]
mod fetch;
pub mod cpu;
#[path = "cpu/decode.rs"]
pub mod x86;

// Separate artifacts: the ELF engine has host I/O; the bare CPU has none.
#[cfg(not(all(target_arch = "wasm32", feature = "protected-machine")))]
include!("userspace.rs");
#[cfg(all(target_arch = "wasm32", feature = "protected-machine"))]
mod machine;
