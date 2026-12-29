//! Declarative `.dmk` spell card and SDF expression frontend for kiseki.
//!
//! This crate parses source declarations and lowers them into static,
//! dimension-reduced data consumed by the core simulation.

pub mod ast;
pub mod compiler;
pub mod error;
pub mod parser;
pub mod resolver;
pub mod sdf;

pub use compiler::{
    CompileBudget, MAX_COMPILED_INSTANCES, ProgramHeader, compile_dmk_to_kir,
    compile_dmk_to_kir_with_budget, compile_dmk_to_kir_with_params,
    compile_dmk_to_kir_with_resolver, compile_dmk_to_program, compile_dmk_to_program_with_budget,
    compile_dmk_to_program_with_params, compile_dmk_to_program_with_resolver, compile_file_to_kir,
    compile_file_to_program, lint_dmk, lint_module, lower_module, lower_module_with_budget,
};
pub use error::{DslError, DslWarning};
pub use parser::{parse_dmk, parse_dmk_with_params, parse_dmk_with_resolver};
pub use resolver::{FsModuleResolver, MemoryModuleResolver, ModuleResolver, normalize_import_path};
pub use sdf::lower_and_validate_sdf;
