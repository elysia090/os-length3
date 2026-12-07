//! The command entry: find an accepted form in the catalog, parse its words,
//! then resolve its targets. Help and completion consult the same catalog.

pub mod args;
pub mod catalog;
pub mod completion;
pub mod help;
pub mod spec;
pub mod syntax;
pub mod target;
