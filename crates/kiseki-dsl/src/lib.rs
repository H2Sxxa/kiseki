//! Declarative `.dmk` spell card and SDF expression frontend for kiseki.
//!
//! This crate parses source declarations and lowers them into static,
//! dimension-reduced data consumed by the core simulation.

pub mod ast;
pub mod compiler;
pub mod parser;
pub mod sdf;
