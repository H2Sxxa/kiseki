//! Tier-2 Export ABI (`#[repr(C)] + bytemuck::Pod`) for zero-copy GPU upload and coarse FFI.
//!
//! This module is the **only** place in the entire workspace permitted to use
//! `#[repr(C)]` or `bytemuck::Pod`.

use bytemuck::{Pod, Zeroable};
use kiseki_core::{SegmentId, SimulationWorld, TrajectoryPrimitive};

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

/// Fixed-layout 176-byte (`11 x vec4<f32>`) GPU-resident immutable closed-form trajectory segment.
///
/// Designed for upload-once GPU-driven rendering backends (wgpu, Vulkan, DX12, Metal, WebGPU)
/// that evaluate closed-form trajectories, `LifecycleEnvelope`, frustum culling, and indirect
/// draw arguments directly in a Compute Shader with zero per-frame CPU→GPU instance upload.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct GpuSegmentAbi {
    /// `[t_start, t_end, bounding_radius, traj_kind]`
    /// (`0 = Static`, `1 = Linear`, `2 = ConstantAcceleration`, `3 = CircularArc`, `4 = CubicHermite`).
    pub time_meta: [f32; 4],
    /// Trajectory parameter block 0 (`origin/center/p0` + `radius/duration`).
    pub p0: [f32; 4],
    /// Trajectory parameter block 1 (`velocity/v0` or `CircularArc` angles).
    pub p1: [f32; 4],
    /// Trajectory parameter block 2 (`acceleration` or `CubicHermite` `p1.yz, v1.xy`).
    pub p2: [f32; 4],
    /// Trajectory parameter block 3 (`CubicHermite` `v1.z`).
    pub p3: [f32; 4],
    /// Base linear RGBA color at `tau = 0`.
    pub color_rgba: [f32; 4],
    /// Linear per-second RGBA color rate.
    pub color_rate: [f32; 4],
    /// `[emissive, dissolve_start, dissolve_duration, atlas_id]`.
    pub mat_meta: [f32; 4],
    /// `[telegraph, expand, collapse, envelope_lifetime (< 0.0 => none)]`.
    pub env_meta: [f32; 4],
    /// `[bounce_count, trigger_generation, base_params[2], base_params[3]]`.
    pub params: [f32; 4],
    /// `[half_axis.xyz, tube_radius]`.
    pub shape_extent: [f32; 4],
}

/// Contiguous zero-copy GPU-resident segment buffer exported once per immutable world revision.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GpuSegmentBatch {
    /// Immutable closed-form segments ready for upload-once GPU Storage Buffer handoff.
    pub segments: Vec<GpuSegmentAbi>,
}

impl GpuSegmentBatch {
    /// Packs all immutable segments of `world` into a zero-copy GPU-resident batch.
    ///
    /// Returns `None` if any unit uses an `AnchorId` or `color_cycle`, or if the world exceeds
    /// `max_segments` (callers should fall back to per-frame `ExportBatch` extraction).
    pub fn pack_from_world(world: &SimulationWorld, max_segments: usize) -> Option<Self> {
        let units = world.units();
        let unit_count = units.len();
        if unit_count == 0 {
            return Some(Self::default());
        }
        let mut segments = Vec::with_capacity(unit_count.min(max_segments));

        for i in 0..unit_count {
            if units.anchor[i].is_some() {
                return None;
            }
            let t_birth = units.t_birth[i];
            let unit_end = units.t_raw_death[i].min(units.t_kill[i]);
            let offset = units.seg_offset[i];
            let count = units.seg_count[i];

            for k in 0..count {
                let seg_id = SegmentId(offset.wrapping_add(k));
                let rec = world.segment_record(seg_id)?;
                let prog = &rec.header.appearance;
                if prog.color_cycle.is_some() {
                    return None;
                }
                let t_start = rec.t_start.max(t_birth);
                let t_end = rec.t_end.min(unit_end);
                if t_end <= t_start {
                    continue;
                }
                if segments.len() >= max_segments {
                    return None;
                }

                let (traj_kind, p0, p1, p2, p3) = match rec.trajectory {
                    TrajectoryPrimitive::Static { origin } => (
                        0.0_f32,
                        [origin.x as f32, origin.y as f32, origin.z as f32, 0.0],
                        [0.0; 4],
                        [0.0; 4],
                        [0.0; 4],
                    ),
                    TrajectoryPrimitive::Linear { origin, velocity } => (
                        1.0,
                        [origin.x as f32, origin.y as f32, origin.z as f32, 0.0],
                        [velocity.x as f32, velocity.y as f32, velocity.z as f32, 0.0],
                        [0.0; 4],
                        [0.0; 4],
                    ),
                    TrajectoryPrimitive::ConstantAcceleration {
                        origin,
                        velocity,
                        acceleration,
                    } => (
                        2.0,
                        [origin.x as f32, origin.y as f32, origin.z as f32, 0.0],
                        [velocity.x as f32, velocity.y as f32, velocity.z as f32, 0.0],
                        [
                            acceleration.x as f32,
                            acceleration.y as f32,
                            acceleration.z as f32,
                            0.0,
                        ],
                        [0.0; 4],
                    ),
                    TrajectoryPrimitive::CircularArc {
                        center,
                        radius,
                        initial_angle,
                        angular_velocity,
                        axial_velocity,
                    } => (
                        3.0,
                        [
                            center.x as f32,
                            center.y as f32,
                            center.z as f32,
                            radius as f32,
                        ],
                        [
                            initial_angle as f32,
                            angular_velocity as f32,
                            axial_velocity as f32,
                            0.0,
                        ],
                        [0.0; 4],
                        [0.0; 4],
                    ),
                    TrajectoryPrimitive::CubicHermite {
                        p0,
                        v0,
                        p1,
                        v1,
                        duration,
                    } => (
                        4.0,
                        [p0.x as f32, p0.y as f32, p0.z as f32, duration as f32],
                        [v0.x as f32, v0.y as f32, v0.z as f32, p1.x as f32],
                        [p1.y as f32, p1.z as f32, v1.x as f32, v1.y as f32],
                        [v1.z as f32, 0.0, 0.0, 0.0],
                    ),
                };

                let emissive = (prog.base_emissive
                    + prog.emissive_per_bounce * rec.header.bounce_count as f32)
                    .max(0.0);
                let env_meta = match prog.envelope {
                    Some(e) if !e.is_none() => [
                        e.telegraph,
                        e.expand,
                        e.collapse,
                        if prog.envelope_lifetime.is_finite() {
                            prog.envelope_lifetime as f32
                        } else {
                            0.0
                        },
                    ],
                    _ => [0.0, 0.0, 0.0, -1.0],
                };
                let t_end_f32 = if t_end.is_finite() {
                    t_end as f32
                } else {
                    1e30_f32
                };

                segments.push(GpuSegmentAbi {
                    time_meta: [
                        t_start as f32,
                        t_end_f32,
                        rec.header.bounding_radius as f32,
                        traj_kind,
                    ],
                    p0,
                    p1,
                    p2,
                    p3,
                    color_rgba: prog.base_color,
                    color_rate: prog.color_rate,
                    mat_meta: [
                        emissive,
                        prog.dissolve_start as f32,
                        prog.dissolve_duration as f32,
                        prog.atlas_id as f32,
                    ],
                    env_meta,
                    params: [
                        rec.header.bounce_count as f32,
                        rec.header.trigger_generation as f32,
                        prog.base_params[2],
                        prog.base_params[3],
                    ],
                    shape_extent: prog.shape_extent,
                });
            }
        }

        Some(Self { segments })
    }

    /// Returns a zero-copy byte slice view for direct GPU Storage Buffer upload.
    pub fn as_bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.segments)
    }
}
