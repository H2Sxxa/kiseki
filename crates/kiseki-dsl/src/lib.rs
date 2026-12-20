//! Declarative `.dmk` spell card and SDF expression frontend for kiseki.
//!
//! This crate parses source declarations and lowers them into static,
//! dimension-reduced data consumed by the core simulation.

pub mod ast;
pub mod compiler;
pub mod error;
pub mod parser;
pub mod sdf;

pub use compiler::{
    CompileBudget, MAX_COMPILED_INSTANCES, ProgramHeader, compile_dmk_to_kir,
    compile_dmk_to_kir_with_budget, compile_dmk_to_program, compile_dmk_to_program_with_budget,
    lower_module, lower_module_with_budget,
};
pub use error::DslError;
pub use parser::parse_dmk;
pub use sdf::lower_and_validate_sdf;
