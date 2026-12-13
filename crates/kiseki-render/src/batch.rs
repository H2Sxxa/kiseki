//! Tier-1 Semantic Render IR (`repr(Rust)`, backend-agnostic).
//!
//! Deliberately avoids `#[repr(C)]` and `bytemuck::Pod` so CPU renderers,
//! debuggers, and tests consume idiomatic Rust descriptors.

use kiseki_core::{AppearanceState, SimTime, UnitId};

use crate::culling::LodTier;

/// Backend-agnostic visible instance descriptor emitted after frustum culling and LOD selection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SemanticInstance {
    /// Source simulation unit handle.
    pub unit_id: UnitId,
    /// Camera-relative position in `f32` (computed in `f64` relative to `camera_origin_world`).
    pub camera_relative_pos: [f32; 3],
    /// Conservative visual bounding radius in `f32`.
    pub bounding_radius: f32,
    /// Assigned LOD tier.
    pub lod: LodTier,
    /// Pure-data appearance state evaluated strictly post-cull.
    pub appearance: AppearanceState,
}

/// Complete semantic render frame for a single camera snapshot and simulation timestamp.
#[derive(Clone, Debug, PartialEq)]
pub struct SemanticRenderFrame {
    /// Continuous simulation timestamp sampled for this frame.
    pub timestamp: SimTime,
    /// World-space `f64` camera origin used as the reference frame for relative `f32` positions.
    pub camera_origin_world: [f64; 3],
    /// Visible post-cull instances.
    pub instances: Vec<SemanticInstance>,
    /// Number of alive units rejected by frustum or LOD distance culling.
    pub culled_count: usize,
    /// Exact number of `eval_appearance` invocations performed (always `== instances.len()`).
    pub appearance_eval_count: usize,
}
