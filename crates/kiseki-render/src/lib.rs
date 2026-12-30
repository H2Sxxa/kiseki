//! Render-backend-agnostic intermediate representation for kiseki.
//!
//! This crate owns frustum culling, camera-relative `f32` conversion,
//! `repr(Rust)` semantic render descriptors, and isolated `#[repr(C)] + Pod`
//! export buffers. It is the only crate allowed to define GPU-mapped `#[repr(C)]`
//! structures (strictly isolated inside [`export`]).

pub mod batch;
pub mod camera;
pub mod culling;
pub mod engine;
pub mod export;

pub use batch::{SemanticInstance, SemanticRenderFrame};
pub use camera::CameraSnapshot;
pub use culling::{LodThresholds, LodTier, ViewFrustum};
pub use engine::{KisekiEngine, TerrainBarrierContext};
pub use export::{
    ExportBatch, ExportInstanceAbi, GpuSegmentAbi, GpuSegmentBatch, LodExportBatches,
    LodExtractScratch, ParallelExtractScratch,
};

/// Continuous simulation timestamp accepted by render extraction.
pub use kiseki_core::SimTime;
