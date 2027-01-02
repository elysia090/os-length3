//! One semantics for every tier. `arch/x86/lower.rs` turns a decoded
//! instruction into an `Op`; `eval` runs it on a `Cpu`, and the loop
//! solver reads the same `Op` symbolically.
mod eval;
mod op;
pub(crate) use {eval::read, op::*};
