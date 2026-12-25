//! Compiles an immutable observed region to Wasm. Closed register loops and
//! admitted acyclic loop bodies can bypass the dense dispatch. Cold entries,
//! effects and failed read guards still leave before the next instruction.
//! Both paths return the exact completed prefix for every finite budget.
pub mod region;
pub(crate) mod witness;
pub(crate) mod byte_copy;
pub(crate) mod word_loop;
mod kernel;
pub(crate) use kernel::SpanKernel;
pub(crate) mod fp_tape;
pub(crate) mod entry;
mod bits;
mod deferred;
mod direct_dag;
pub(crate) mod frame;
mod words;
mod xmm_bitlap;
pub(crate) mod xmm_loop;
mod register_block;
mod shared;
mod counted;
pub(crate) use register_block::unfinished_register_chain;

/// The compiled function at Wasm table index `index`, as `F`. Only the Wasm
/// build installs compiled modules, so elsewhere no index ever reaches here.
pub(crate) unsafe fn compiled<F: Copy>(index: u32) -> F {
    #[cfg(target_arch = "wasm32")]
    return unsafe { core::mem::transmute_copy(&(index as usize)) };
    #[cfg(not(target_arch = "wasm32"))]
    unreachable!("compiled function {index} outside WebAssembly")
}
pub(crate) use register_block::CountdownDemand;
pub(crate) use register_block::handoff_lap::join as join_handoff_lap;
pub(crate) use register_block::HandoffCountdown;
mod scoped_read;
pub(crate) mod template;

use crate::{
    arch::x86::{ARITHMETIC, CF, OF, PF, SF, ZF},
    jit::region::{Exit, ExitKind, Plan, Target},
    arch::x86::decode::{Address, Alu, Instruction, Operand, Register, Width},
};

mod module;
mod emit;
mod compile;
use module::*;
pub(crate) use emit::*;
pub(crate) use compile::*;

#[cfg(test)]
#[path = "../../test/unit/jit/register_loop.rs"]
mod register_loop;

#[cfg(test)]
#[path = "../../test/unit/jit/frame.rs"]
mod frame_encoding;
