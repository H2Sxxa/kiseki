//! Versioned deterministic simulation bytecode for kiseki.
//!
//! This crate defines the self-contained `.kir` program contract consumed by
//! `kiseki-core`. It has no workspace dependencies and knows nothing about
//! render extraction or host APIs.

pub mod bytecode;
pub mod error;
pub mod math;
pub mod program;
pub mod sdf;
pub mod trajectory;
pub mod version;

pub use bytecode::{KIR_MAGIC, validate_magic};
pub use error::IrError;
pub use math::{Aabb3, TimeInterval, Vec3};
pub use program::{
    AppearancePatch, AttachMode, BindingEntry, BindingKind, BindingManifest, ColorCycle,
    ColorCycleMode, CurveTemplate, KIR_HEADER_BYTES, KirProgram, LifecycleAction, ProximityKind,
    SpawnInstance, TagFilter, TriggerPatch, TriggerRule,
};
pub use sdf::{LipschitzBound, SdfNode, SdfPrimitive, ValidatedSdf};
pub use trajectory::{MAX_BAKED_SPLINE_SEGMENTS, TrajectoryPrimitive, bake_hermite_chain};
pub use version::{
    CURRENT_SCHEMA_VERSION, MAX_ANCHOR_DEPTH, ProgramHeader, SchemaVersion, validate_anchor_depth,
};
