//! Typed, contextual errors for `kiseki-core` simulation operations.

use kiseki_ir::{BindingKind, IrError};
use thiserror::Error;

use crate::math::SimTime;
use crate::storage::{AnchorId, UnitId};

/// Errors produced by `kiseki-core` simulation, storage, and lifecycle operations.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum CoreError {
    /// Underlying `kiseki-ir` validation or contract error.
    #[error("IR contract error: {0}")]
    Ir(#[from] IrError),

    /// Referenced unit handle does not exist in the simulation table.
    #[error("unknown unit handle {0:?}")]
    UnknownUnit(UnitId),

    /// Referenced anchor handle does not exist in the anchor table.
    #[error("unknown anchor handle {0:?}")]
    UnknownAnchor(AnchorId),

    /// A timestamp passed to a lifecycle or query API is non-finite.
    #[error("non-finite simulation timestamp {time} in {context}")]
    NonFiniteTime {
        /// The invalid timestamp value.
        time: SimTime,
        /// Operation name where the timestamp was supplied.
        context: &'static str,
    },

    /// A unit's birth/death lifecycle bounds are invalid (`t_raw_death < t_birth`).
    #[error("invalid lifecycle interval [t_birth={t_birth}, t_raw_death={t_raw_death}]")]
    InvalidLifecycle {
        /// Birth timestamp.
        t_birth: SimTime,
        /// Raw death timestamp.
        t_raw_death: SimTime,
    },

    /// A Copy-on-Time-Split timestamp falls outside the active tail segment.
    #[error(
        "invalid split timestamp {t_split} for unit {unit:?}: active segment covers [{seg_start}, {seg_end})"
    )]
    InvalidSplitTime {
        /// Target unit handle.
        unit: UnitId,
        /// Requested split timestamp.
        t_split: SimTime,
        /// Start time of the current active tail segment.
        seg_start: SimTime,
        /// End time of the current active tail segment.
        seg_end: SimTime,
    },

    /// A unit has no trajectory segments in its control slice.
    #[error("unit {0:?} has an empty segment slice")]
    EmptySegmentSlice(UnitId),

    /// A collision or advancement configuration parameter is invalid.
    #[error("invalid collision config '{param}': {reason}")]
    InvalidCollisionConfig {
        /// Name of the invalid parameter.
        param: &'static str,
        /// Explanation of why the parameter was rejected.
        reason: &'static str,
    },

    /// A required static binding declared by the `.kir` manifest was not provided by the host.
    #[error("missing required {kind:?} binding '{symbol}'")]
    MissingRequiredBinding {
        /// Missing binding category.
        kind: BindingKind,
        /// Missing symbol name.
        symbol: String,
    },

    /// A required entity tag declared by the `.kir` manifest is not supported by the host.
    #[error("host does not support required entity tag '{tag}'")]
    UnsupportedRequiredTag {
        /// Unsupported entity tag name.
        tag: String,
    },

    /// A [`crate::HostEvent`] timestamp violated monotonic chronological order in [`crate::ReplayLog`].
    #[error("non-monotonic host event timestamp {current} < previous {prev}")]
    NonMonotonicEventTime {
        /// Previous recorded event timestamp.
        prev: SimTime,
        /// Rejected out-of-order timestamp.
        current: SimTime,
    },
}
