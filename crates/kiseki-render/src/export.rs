//! Tier-2 Export ABI (`#[repr(C)] + bytemuck::Pod`) for zero-copy GPU upload and coarse FFI.
//!
//! This module is the **only** place in the entire workspace permitted to use
//! `#[repr(C)]` or `bytemuck::Pod`.

use bytemuck::{Pod, Zeroable};

use crate::batch::{SemanticInstance, SemanticRenderFrame};
use crate::culling::LodTier;

/// Fixed-layout 80-byte GPU/FFI instance descriptor (`5 x vec4<f32>`).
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
    /// Optional 3D primitive extent `[half_axis_x, half_axis_y, half_axis_z, tube_radius]`.
    /// `[0.0; 4]` for isotropic point/sphere primitives; `tube_radius > 0.0` for 3D capsules.
    pub shape_extent: [f32; 4],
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
            shape_extent: inst.appearance.shape_extent,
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

/// Multi-tier LOD-bucketed zero-copy export buffers for GPU instanced draws
/// (for example high/medium/low detail meshes or billboards per LOD tier).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LodExportBatches {
    /// Closest, highest-detail visible instances ([`LodTier::High`]).
    pub high: ExportBatch,
    /// Mid-range visible instances ([`LodTier::Medium`]).
    pub medium: ExportBatch,
    /// Far-distance visible instances ([`LodTier::Low`]).
    pub low: ExportBatch,
}

impl LodExportBatches {
    /// Clears all three LOD buffers while preserving their heap allocations across frames.
    pub fn clear(&mut self) {
        self.high.instances.clear();
        self.medium.instances.clear();
        self.low.instances.clear();
    }

    /// Appends an exported instance to the bucket matching `lod`.
    #[inline]
    pub fn push(&mut self, lod: LodTier, abi: ExportInstanceAbi) {
        match lod {
            LodTier::High => self.high.instances.push(abi),
            LodTier::Medium => self.medium.instances.push(abi),
            LodTier::Low => self.low.instances.push(abi),
        }
    }

    /// Returns the total number of visible instances across all LOD tiers.
    pub fn total_instances(&self) -> usize {
        self.high.instances.len() + self.medium.instances.len() + self.low.instances.len()
    }
}

/// Reusable per-chunk export buffers enabling zero-allocation 1M-scale parallel render extraction.
///
/// GPU backends that support chunked uploads (for example `wgpu::Queue::write_buffer` per chunk)
/// can iterate [`Self::chunk_bytes`] directly with zero intermediate merge copy.
#[derive(Clone, Debug, Default)]
pub struct ParallelExtractScratch {
    pub(crate) chunk_buffers: Vec<Vec<ExportInstanceAbi>>,
    pub(crate) fallback_buffer: Vec<ExportInstanceAbi>,
}

impl ParallelExtractScratch {
    /// Creates an empty reusable parallel extraction scratch buffer.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the total number of visible instances produced in the most recent extraction.
    pub fn total_instances(&self) -> usize {
        self.chunk_buffers.iter().map(Vec::len).sum::<usize>() + self.fallback_buffer.len()
    }

    /// Iterates non-empty zero-copy byte slices per chunk (plus fallback) for direct GPU upload
    /// without a flat merge copy.
    pub fn chunk_bytes(&self) -> impl Iterator<Item = &[u8]> {
        self.chunk_buffers
            .iter()
            .chain(core::iter::once(&self.fallback_buffer))
            .filter(|buf| !buf.is_empty())
            .map(|buf| bytemuck::cast_slice(buf.as_slice()))
    }
}
