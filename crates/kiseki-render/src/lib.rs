//! Render-backend-agnostic intermediate representation for kiseki.
//!
//! This crate owns frustum culling, camera-relative transforms, billboard and
//! laser expansion, and POD render batch export. It is the only crate allowed
//! to define GPU-mapped `#[repr(C)]` structures.

pub mod batch;
pub mod camera;
pub mod culling;
pub mod engine;

pub use engine::KisekiEngine;

/// Continuous simulation timestamp accepted by render extraction.
pub use kiseki_core::SimTime;
