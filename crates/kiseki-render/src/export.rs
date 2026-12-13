//! Tier-2 Export ABI (`#[repr(C)] + bytemuck::Pod`) for zero-copy GPU upload and coarse FFI.
//!
//! This module is the **only** place in the entire workspace permitted to use
//! `#[repr(C)]` or `bytemuck::Pod`.

use bytemuck::{Pod, Zeroable};

use crate::batch::{SemanticInstance, SemanticRenderFrame};

/// Fixed-layout 64-byte GPU/FFI instance descriptor.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct ExportInstanceAbi {
    /// `[rel_x, rel_y, rel_z, bounding_radius]` in camera-relative `f32`.
    pub pos_radius: [f32; 4],
    /// Linear RGBA chromaticity `[r, g, b, a]`.
    pub color_rgba: [f32; 4],
    /// `[emissive, dissolve, atlas_id_bits_or_f32, lod_tier_as_f32]`.
    pub material_meta: [f32; 4],
    /// Generic shader parameters `[p0, p1, p2, p3]`.
    pub params: [f32; 4],
}

impl From<&SemanticInstance> for ExportInstanceAbi {
    fn from(inst: &SemanticInstance) -> Self {
        Self {
            pos_radius: [
                inst.camera_relative_pos[0],
                inst.camera_relative_pos[1],
                inst.camera_relative_pos[2],
                inst.bounding_radius,
            ],
            color_rgba: inst.appearance.color_rgba,
            material_meta: [
                inst.appearance.emissive,
                inst.appearance.dissolve,
                inst.appearance.atlas_id as f32,
                (inst.lod as u32) as f32,
            ],
            params: inst.appearance.params,
        }
    }
}

/// Flat zero-copy export buffer projected from a [`SemanticRenderFrame`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExportBatch {
    /// Contiguous fixed-layout instance buffer ready for GPU upload or FFI handoff.
    pub instances: Vec<ExportInstanceAbi>,
}

impl ExportBatch {
    /// Projects a [`SemanticRenderFrame`] into a flat [`ExportBatch`].
    pub fn from_semantic(frame: &SemanticRenderFrame) -> Self {
        let instances = frame.instances.iter().map(ExportInstanceAbi::from).collect();
        Self { instances }
    }

    /// Returns a zero-copy byte slice view of the export buffer for GPU/FFI upload.
    pub fn as_bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.instances)
    }
}
