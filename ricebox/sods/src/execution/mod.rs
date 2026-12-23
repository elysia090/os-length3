//! Running guest instructions: the dispatch loop, compiled code, the
//! scalar interpreter and the loop cuts that skip proved laps.
pub(crate) mod compiled_code;
pub mod instruction_rules;
pub(crate) mod interpreter;
pub(crate) mod loop_cut;
pub mod loop_observation;
pub mod runtime;
