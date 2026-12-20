//! Shared x86 execution for local processes, delegated processes and guest kernels.
#[path = "cpu/fetch.rs"]
mod fetch;
pub mod cpu;
mod compiler;
mod verifieder;
#[path = "cpu/decode.rs"]
pub mod x86;

#[cfg(target_arch = "wasm32")]
mod abi;
#[path = "memory/index/mod.rs"]
pub mod cache;
mod catalog;
#[path = "execution/compiled_code/mod.rs"]
mod code;
#[path = "process/elf.rs"]
pub mod elf;
#[path = "execution/interpreter.rs"]
mod execute;
#[path = "execution/loop_observation/mod.rs"]
pub mod hot;
#[path = "support/inline_storage.rs"]
mod inline;
#[path = "support/limits.rs"]
mod limits;
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
#[path = "catalog/preparation_records.rs"]
mod learning;
pub mod memory;
mod process;
pub mod machine;
pub mod program;
#[path = "compiler/region.rs"]
pub mod region;
#[path = "execution/instruction_rules.rs"]
pub mod rule;
#[path = "execution/runtime/mod.rs"]
pub mod runtime;
#[path = "compiler/wasm/mod.rs"]
pub mod tier;

#[cfg(all(target_arch = "wasm32", feature = "acknowledged-output"))]
#[path = "abi/output_receipt.rs"]
mod ack_wire;
