//! Offline Language Server Protocol (LSP) backend for `.dmk` spell card files.
//!
//! Operates strictly out-of-band (Corollary 9.3) by reusing `kiseki-dsl` parsing
//! and static Lipschitz validation to power editor diagnostics, completions,
//! hover info, and go-to-definition.

pub mod analysis;

pub use analysis::{complete_dmk, diagnose_dmk, goto_definition_dmk, hover_dmk};
