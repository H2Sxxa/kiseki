//! Typed, contextual compile-time errors for `.dmk` v0.2 parsing and lowering.

use kiseki_ir::IrError;
use thiserror::Error;

/// Non-blocking static lint warning emitted for a valid `.dmk` module (e.g. unused `extern` bindings).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DslWarning {
    /// 1-based line number in the `.dmk` source.
    pub line: usize,
    /// Actionable warning message.
    pub message: String,
}

/// Errors produced while parsing, validating, or lowering `.dmk` source into `.kir`.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum DslError {
    /// Underlying `kiseki-ir` validation failure (including unprovable Lipschitz bounds).
    #[error("IR validation failed during compilation: {0}")]
    Ir(#[from] IrError),

    /// Syntax or compile-time evaluation error at a 1-based source line number.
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

    /// Reference to an undeclared `behavior` template name.
    #[error("unknown behavior template '{name}' referenced at line {line}")]
    UnknownBehavior {
        /// Undeclared behavior identifier.
        name: String,
        /// 1-based line number of the reference.
        line: usize,
    },

    /// Duplicate `behavior` template declaration.
    #[error("duplicate behavior template '{name}' at line {line}")]
    DuplicateBehavior {
        /// Duplicate behavior identifier.
        name: String,
        /// 1-based line number of the redeclaration.
        line: usize,
    },

    /// Conflicting trigger rules when composing behaviors at the same timestamp or event.
    #[error("trigger conflict at line {line}: {message}")]
    TriggerConflict {
        /// 1-based line number of the composition or lowering site.
        line: usize,
        /// Human-readable description of the conflicting rules/fields.
        message: String,
    },

    /// Missing required field inside a `shot` declaration.
    #[error("shot '{shot}' is missing required field '{field}'")]
    MissingField {
        /// Name of the incomplete shot declaration.
        shot: String,
        /// Missing field name.
        field: &'static str,
    },

    /// Reference to an undeclared `asset` binding symbol inside a `shot` declaration.
    #[error("undeclared asset binding '{name}' referenced at line {line}")]
    UnknownAsset {
        /// Undeclared asset symbol name.
        name: String,
        /// 1-based line number of the shot referencing it.
        line: usize,
    },

    /// Reference to an undeclared `anchor` binding symbol inside a `shot` declaration.
    #[error("undeclared anchor binding '{name}' referenced at line {line}")]
    UnknownAnchor {
        /// Undeclared anchor symbol name.
        name: String,
        /// 1-based line number of the shot referencing it.
        line: usize,
    },

    /// Reference to an undeclared `tag` inside a proximity sensor or homing expression.
    #[error("undeclared tag '{name}' referenced at line {line}")]
    UnknownTag {
        /// Undeclared logical tag name.
        name: String,
        /// 1-based line number of the reference.
        line: usize,
    },

    /// Reference to an undeclared `emitter` or `shot` name inside `main` or `phase`.
    #[error("unknown emitter '{name}' referenced at line {line}")]
    UnknownEmitter {
        /// Undeclared emitter identifier.
        name: String,
        /// 1-based line number of the reference.
        line: usize,
    },

    /// Duplicate `emitter` declaration.
    #[error("duplicate emitter '{name}' at line {line}")]
    DuplicateEmitter {
        /// Duplicate emitter identifier.
        name: String,
        /// 1-based line number of the redeclaration.
        line: usize,
    },

    /// Duplicate `main` entry point declaration.
    #[error("duplicate main block at line {line}")]
    DuplicateMain {
        /// 1-based line number of the duplicate `main` block.
        line: usize,
    },

    /// Compile-time resource budget exceeded (prevents pattern or spline explosion).
    #[error("compile-time {resource} budget exceeded at line {line}: {actual} > max {limit}")]
    BudgetExceeded {
        /// Budget category name (e.g. `"instance"` or `"spline_segment"`).
        resource: &'static str,
        /// Actual requested count.
        actual: usize,
        /// Enforced compile-time maximum.
        limit: usize,
        /// 1-based line number triggering the overflow.
        line: usize,
    },
}

impl DslError {
    /// Returns an optional actionable authoring hint suggesting how to resolve this error.
    pub fn hint(&self) -> Option<&'static str> {
        match self {
            Self::Ir(IrError::UnprovableLipschitzBound { .. }) => Some(
                "Hint: attach an explicit conservative bound with 'warp(child, bound: L)' or simplify the SDF combinator.",
            ),
            Self::BudgetExceeded {
                resource: "instance",
                ..
            } => Some(
                "Hint: reduce repeat count or wave count, or split the emission across shorter phases.",
            ),
            Self::BudgetExceeded {
                resource: "spline_segment",
                ..
            } => Some(
                "Hint: reduce spline waypoints to stay within the short-horizon baking budget.",
            ),
            Self::UnknownShot { .. } => {
                Some("Hint: declare a matching 'shot <name> { ... }' block before referencing it.")
            }
            Self::UnknownBehavior { .. } => Some(
                "Hint: declare a matching 'behavior <name> { ... }' block before referencing it.",
            ),
            Self::UnknownAsset { .. } => Some(
                "Hint: declare 'extern { asset { <name> } }' at the top of the file before referencing it.",
            ),
            Self::UnknownAnchor { .. } => Some(
                "Hint: declare 'extern { anchor { <name> } }' at the top of the file before referencing it.",
            ),
            Self::UnknownTag { .. } => Some(
                "Hint: declare 'extern { tag { <name> } }' at the top of the file before using it in a behavior.",
            ),
            Self::UnknownEmitter { .. } => Some(
                "Hint: declare a matching 'emitter <name> { ... }' block before emitting it.",
            ),
            Self::MissingField { .. } => {
                Some("Hint: every shot requires at least 'trajectory:' and 'sdf:' fields.")
            }
            Self::TriggerConflict { .. } => Some(
                "Hint: ensure composed behaviors do not write the same motion/visual field at the exact same timestamp.",
            ),
            _ => None,
        }
    }
}
