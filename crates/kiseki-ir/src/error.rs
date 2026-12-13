//! Typed, contextual error definitions for `kiseki-ir` validation boundaries.

use thiserror::Error;

use crate::version::SchemaVersion;

/// Errors produced when validating `.kir` headers, trajectories, anchors, or SDF bounds.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum IrError {
    /// The `.kir` header magic bytes do not match [`crate::KIR_MAGIC`].
    #[error("invalid .kir magic bytes: expected {expected:?}, found {found:?}")]
    InvalidMagic {
        /// Expected magic byte sequence.
        expected: [u8; 4],
        /// Magic byte sequence found in the input.
        found: [u8; 4],
    },

    /// The `.kir` schema major version is incompatible with the loader.
    #[error("incompatible .kir schema version: loader expects major {expected_major}, found {found}")]
    IncompatibleSchema {
        /// Major version supported by the loader.
        expected_major: u16,
        /// Schema version declared by the program header.
        found: SchemaVersion,
    },

    /// An anchor chain depth exceeds [`crate::MAX_ANCHOR_DEPTH`].
    #[error("anchor chain depth {depth} exceeds MAX_ANCHOR_DEPTH ({max_depth})")]
    AnchorDepthExceeded {
        /// Observed or requested anchor chain depth.
        depth: u16,
        /// Maximum permitted anchor chain depth.
        max_depth: u16,
    },

    /// A supplied or derived Lipschitz bound is non-finite or non-positive.
    #[error("invalid Lipschitz bound {value} in {context}: must be finite and > 0")]
    InvalidLipschitzBound {
        /// The invalid bound value.
        value: f64,
        /// Description of where the bound originated.
        context: &'static str,
    },

    /// A valid upper Lipschitz bound could not be statically proven for an SDF expression.
    #[error("unprovable Lipschitz bound for SDF operator '{operator}': {reason}")]
    UnprovableLipschitzBound {
        /// Name of the SDF operator or node that failed validation.
        operator: &'static str,
        /// Why no conservative upper bound could be derived.
        reason: &'static str,
    },

    /// A continuous time interval is non-finite or inverted (`start > end`).
    #[error("invalid time interval [{start}, {end}]: bounds must be finite with start <= end")]
    InvalidTimeInterval {
        /// Interval start timestamp.
        start: f64,
        /// Interval end timestamp.
        end: f64,
    },

    /// A trajectory primitive or evaluation parameter is invalid.
    #[error("invalid trajectory '{primitive}': {reason}")]
    InvalidTrajectory {
        /// Name of the trajectory primitive.
        primitive: &'static str,
        /// Explanation of the invalid parameter.
        reason: &'static str,
    },

    /// An SDF geometry or spatial bound parameter is invalid.
    #[error("invalid geometry '{primitive}': {reason}")]
    InvalidGeometry {
        /// Name of the geometry primitive or bound type.
        primitive: &'static str,
        /// Explanation of the invalid parameter.
        reason: &'static str,
    },

    /// A `.kir` binary payload is truncated, malformed, or out of bounds.
    #[error("invalid .kir bytecode: {reason}")]
    InvalidBytecode {
        /// Explanation of the binary decoding failure.
        reason: &'static str,
    },
}
