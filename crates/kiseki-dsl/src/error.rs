//! Typed, contextual compile-time errors for `.dmk` parsing and lowering.

use kiseki_ir::IrError;
use thiserror::Error;

/// Errors produced while parsing, validating, or lowering `.dmk` source into `.kir`.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum DslError {
    /// Underlying `kiseki-ir` validation failure (including unprovable Lipschitz bounds).
    #[error("IR validation failed during compilation: {0}")]
    Ir(#[from] IrError),

    /// Syntax error at a 1-based source line number.
    #[error("parse error at line {line}: {message}")]
    Parse {
        /// 1-based line number in the `.dmk` source.
        line: usize,
        /// Contextual description of the syntax error.
        message: String,
    },

    /// Reference to an undeclared `shot` template name.
    #[error("unknown shot template '{name}' referenced at line {line}")]
    UnknownShot {
        /// Undeclared shot identifier.
        name: String,
        /// 1-based line number of the reference.
        line: usize,
    },

    /// Duplicate `shot` template declaration.
    #[error("duplicate shot template '{name}' at line {line}")]
    DuplicateShot {
        /// Duplicate shot identifier.
        name: String,
        /// 1-based line number of the redeclaration.
        line: usize,
    },

    /// Missing required field inside a `shot` declaration.
    #[error("shot '{shot}' is missing required field '{field}'")]
    MissingField {
        /// Name of the incomplete shot declaration.
        shot: String,
        /// Missing field name.
        field: &'static str,
    },
}
