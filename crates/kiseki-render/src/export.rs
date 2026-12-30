//! Tier-2 Export ABI (`#[repr(C)] + bytemuck::Pod`) for zero-copy GPU upload and coarse FFI.
//!
//! This module is the **only** place in the entire workspace permitted to use
//! `#[repr(C)]` or `bytemuck::Pod`.

use bytemuck::{Pod, Zeroable};
use kiseki_core::{
    CoreError, HostBindings, SegmentHeader, SegmentId, SimulationWorld, TrajectoryPrimitive, Vec3,
    stream_static_kir_segments_with_pose,
};

use crate::batch::{SemanticInstance, SemanticRenderFrame};
use crate::camera::CameraSnapshot;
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

/// Reusable per-chunk LOD export buffers enabling zero-allocation parallel multi-tier LOD
/// render extraction across frames.
#[derive(Clone, Debug, Default)]
pub struct LodExtractScratch {
    pub(crate) chunk_batches: Vec<LodExportBatches>,
}

impl LodExtractScratch {
    /// Creates an empty reusable parallel LOD extraction scratch buffer.
    pub fn new() -> Self {
        Self::default()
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
    /// Packs a compiled `.kir` binary directly into a zero-copy GPU-resident segment batch
    /// without constructing an intermediate [`SimulationWorld`].
    ///
    /// Returns `Ok(None)` if the program exceeds `max_segments` or requires runtime evaluation
    /// (`anchor_symbol` or `color_cycle`), in which case callers should fall back to
    /// [`SimulationWorld`] + per-frame [`ExportBatch`] extraction.
    pub fn pack_from_kir(
        kir_bytes: &[u8],
        host_bindings: &HostBindings,
        origin_offset: Vec3,
        max_segments: usize,
    ) -> Result<Option<Self>, CoreError> {
        Self::pack_from_kir_with_pose(kir_bytes, host_bindings, origin_offset, 0.0, 0.0, max_segments)
    }

    /// Packs a compiled `.kir` binary with a rigid world-space pose `(origin_offset, yaw_rad, pitch_rad)`
    /// directly into a zero-copy GPU-resident segment batch without constructing a [`SimulationWorld`].
    pub fn pack_from_kir_with_pose(
        kir_bytes: &[u8],
        host_bindings: &HostBindings,
        origin_offset: Vec3,
        yaw_rad: f64,
        pitch_rad: f64,
        max_segments: usize,
    ) -> Result<Option<Self>, CoreError> {
        let Some(segments) = stream_static_kir_segments_with_pose(
            kir_bytes,
            host_bindings,
            origin_offset,
            yaw_rad,
            pitch_rad,
            max_segments,
            Vec::with_capacity,
            |segments, t_start, t_end, trajectory, header| {
                segments.push(pack_segment_abi(t_start, t_end, &trajectory, &header));
            },
        )?
        else {
            return Ok(None);
        };
        Ok(Some(Self { segments }))
    }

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
                if rec.header.appearance.color_cycle.is_some() {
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

                segments.push(pack_segment_abi(
                    t_start,
                    t_end,
                    &rec.trajectory,
                    &rec.header,
                ));
            }
        }

        Some(Self { segments })
    }

    /// Returns a zero-copy byte slice view for direct GPU Storage Buffer upload.
    pub fn as_bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.segments)
    }

    /// Evaluates all segments active at `local_t` within `max_dist` of `camera` into canonical
    /// camera-relative [`ExportInstanceAbi`] records.
    ///
    /// This lets host platforms without a GPU Compute Shader (such as Minecraft RenderPearl or
    /// WebGL) consume **one single unified [`ExportInstanceAbi`] pipeline** for both Tier-B
    /// (`GpuSegmentBatch`) and Tier-A (`SimulationWorld`) casts, without duplicating trajectory
    /// or `LifecycleEnvelope` math downstream.
    pub fn evaluate_visible_into(
        &self,
        camera: &CameraSnapshot,
        local_t: f32,
        max_dist: f32,
        out: &mut Vec<ExportInstanceAbi>,
    ) {
        let cam_x = camera.position.x as f32;
        let cam_y = camera.position.y as f32;
        let cam_z = camera.position.z as f32;
        let max_dist_sq = max_dist * max_dist;

        for seg in &self.segments {
            let t_start = seg.time_meta[0];
            let t_end = seg.time_meta[1];
            if local_t < t_start || local_t >= t_end {
                continue;
            }

            let tau = local_t - t_start;
            let [wx, wy, wz] = eval_gpu_segment_pos(seg, tau);
            let rel = [wx - cam_x, wy - cam_y, wz - cam_z];
            let dist_sq = rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2];
            if dist_sq > max_dist_sq {
                continue;
            }

            let color_rgba = [
                (seg.color_rgba[0] + seg.color_rate[0] * tau).clamp(0.0, 1.0),
                (seg.color_rgba[1] + seg.color_rate[1] * tau).clamp(0.0, 1.0),
                (seg.color_rgba[2] + seg.color_rate[2] * tau).clamp(0.0, 1.0),
                (seg.color_rgba[3] + seg.color_rate[3] * tau).clamp(0.0, 1.0),
            ];
            if color_rgba[3] <= 0.001 {
                continue;
            }

            let mut dissolve = 0.0_f32;
            if seg.mat_meta[2] > 0.0 && tau > seg.mat_meta[1] {
                dissolve = ((tau - seg.mat_meta[1]) / seg.mat_meta[2]).clamp(0.0, 1.0);
            }

            let mut params = seg.params;
            let t_tele = seg.env_meta[0].max(0.0);
            let t_exp = seg.env_meta[1].max(0.0);
            let t_col = seg.env_meta[2].max(0.0);
            let env_life = seg.env_meta[3];
            if env_life >= 0.0 && (t_tele > 0.0 || t_exp > 0.0 || t_col > 0.0) {
                let reach = if t_tele > 0.0 {
                    smoothstep_clamped(0.0, t_tele.min(0.10).max(0.02), tau)
                } else if t_exp > 0.0 {
                    smoothstep_clamped(0.0, (t_exp * 0.85).max(0.04), tau)
                } else {
                    1.0
                };
                let tele_mix = if t_tele > 0.0 {
                    if tau < t_tele {
                        1.0
                    } else if t_exp > 0.0 {
                        1.0 - smoothstep_clamped(t_tele, t_tele + (t_exp * 0.65).max(0.01), tau)
                    } else {
                        0.0
                    }
                } else {
                    0.0
                };
                let expand_w = if tau < t_tele {
                    0.0
                } else if t_exp > 0.0 {
                    smoothstep_clamped(t_tele, t_tele + t_exp, tau)
                } else {
                    1.0
                };
                let collapse_w = if t_col > 0.0 && env_life > 0.0 {
                    smoothstep_clamped(0.0, t_col, (env_life - tau).max(0.0))
                } else {
                    1.0
                };
                let width_scale = expand_w * collapse_w;
                let env_fade = if tau < t_tele { 1.0 } else { collapse_w };
                params[2] = reach.max(0.001);
                params[3] = if tele_mix > 0.001 {
                    -tele_mix
                } else {
                    width_scale.max(0.001)
                };
                dissolve = 1.0 - (1.0 - dissolve) * env_fade;
            }

            if dissolve >= 0.999 {
                continue;
            }

            let scale_base = if seg.p3[2] > 0.0 { seg.p3[2] } else { 1.0 };
            let dyn_scale = (scale_base + seg.p3[3] * tau).max(0.01);

            let mut shape_extent = seg.shape_extent;
            if shape_extent[3] > 0.0 {
                shape_extent[3] *= dyn_scale;
            } else {
                let [vx, vy, vz] = eval_gpu_segment_vel(seg, tau);
                let vlen = (vx * vx + vy * vy + vz * vz).sqrt();
                if vlen > 1e-5 {
                    shape_extent = [vx / vlen, vy / vlen, vz / vlen, 0.0];
                }
            }

            out.push(ExportInstanceAbi {
                pos_radius: [rel[0], rel[1], rel[2], seg.time_meta[2] * dyn_scale],
                color_rgba,
                material_meta: [seg.mat_meta[0], dissolve, seg.mat_meta[3], 0.0],
                params,
                shape_extent,
            });
        }
    }
}

#[inline]
fn smoothstep_clamped(edge0: f32, edge1: f32, x: f32) -> f32 {
    let denom = (edge1 - edge0).max(1e-6);
    let t = ((x - edge0) / denom).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn eval_gpu_segment_pos(seg: &GpuSegmentAbi, tau: f32) -> [f32; 3] {
    match seg.time_meta[3] as i32 {
        0 => [seg.p0[0], seg.p0[1], seg.p0[2]],
        1 => [
            seg.p0[0] + seg.p1[0] * tau,
            seg.p0[1] + seg.p1[1] * tau,
            seg.p0[2] + seg.p1[2] * tau,
        ],
        2 => {
            let half_t2 = 0.5 * tau * tau;
            [
                seg.p0[0] + seg.p1[0] * tau + seg.p2[0] * half_t2,
                seg.p0[1] + seg.p1[1] * tau + seg.p2[1] * half_t2,
                seg.p0[2] + seg.p1[2] * tau + seg.p2[2] * half_t2,
            ]
        }
        3 => {
            let radius = seg.p0[3];
            let angle = seg.p1[0] + seg.p1[1] * tau;
            let (sin_a, cos_a) = angle.sin_cos();
            [
                seg.p0[0] + radius * cos_a,
                seg.p0[1] + seg.p1[2] * tau,
                seg.p0[2] + radius * sin_a,
            ]
        }
        4 => {
            let dur = seg.p0[3].max(1e-6);
            let u = (tau / dur).clamp(0.0, 1.0);
            let u2 = u * u;
            let u3 = u2 * u;
            let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
            let h10 = u3 - 2.0 * u2 + u;
            let h01 = -2.0 * u3 + 3.0 * u2;
            let h11 = u3 - u2;
            let p1 = [seg.p1[3], seg.p2[0], seg.p2[1]];
            let v1 = [seg.p2[2], seg.p2[3], seg.p3[0]];
            [
                h00 * seg.p0[0] + h10 * seg.p1[0] * dur + h01 * p1[0] + h11 * v1[0] * dur,
                h00 * seg.p0[1] + h10 * seg.p1[1] * dur + h01 * p1[1] + h11 * v1[1] * dur,
                h00 * seg.p0[2] + h10 * seg.p1[2] * dur + h01 * p1[2] + h11 * v1[2] * dur,
            ]
        }
        _ => [seg.p0[0], seg.p0[1], seg.p0[2]],
    }
}

#[inline]
fn eval_gpu_segment_vel(seg: &GpuSegmentAbi, tau: f32) -> [f32; 3] {
    match seg.time_meta[3] as i32 {
        1 => [seg.p1[0], seg.p1[1], seg.p1[2]],
        2 => [
            seg.p1[0] + seg.p2[0] * tau,
            seg.p1[1] + seg.p2[1] * tau,
            seg.p1[2] + seg.p2[2] * tau,
        ],
        3 => {
            let radius = seg.p0[3];
            let angle = seg.p1[0] + seg.p1[1] * tau;
            let omega = seg.p1[1];
            let (sin_a, cos_a) = angle.sin_cos();
            [-radius * omega * sin_a, seg.p1[2], radius * omega * cos_a]
        }
        4 => {
            let dur = seg.p0[3].max(1e-6);
            let u = (tau / dur).clamp(0.0, 1.0);
            let u2 = u * u;
            let dh00 = 6.0 * u2 - 6.0 * u;
            let dh10 = 3.0 * u2 - 4.0 * u + 1.0;
            let dh01 = -6.0 * u2 + 6.0 * u;
            let dh11 = 3.0 * u2 - 2.0 * u;
            let p1 = [seg.p1[3], seg.p2[0], seg.p2[1]];
            let v1 = [seg.p2[2], seg.p2[3], seg.p3[0]];
            [
                (dh00 * seg.p0[0] + dh01 * p1[0]) / dur + dh10 * seg.p1[0] + dh11 * v1[0],
                (dh00 * seg.p0[1] + dh01 * p1[1]) / dur + dh10 * seg.p1[1] + dh11 * v1[1],
                (dh00 * seg.p0[2] + dh01 * p1[2]) / dur + dh10 * seg.p1[2] + dh11 * v1[2],
            ]
        }
        _ => [0.0, 1.0, 0.0],
    }
}

fn pack_segment_abi(
    t_start: f64,
    t_end: f64,
    trajectory: &TrajectoryPrimitive,
    header: &SegmentHeader,
) -> GpuSegmentAbi {
    let prog = &header.appearance;
    let (traj_kind, p0, p1, p2, mut p3) = match *trajectory {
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

    let emissive =
        (prog.base_emissive + prog.emissive_per_bounce * header.bounce_count as f32).max(0.0);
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

    p3[2] = prog.scale.base;
    p3[3] = prog.scale.rate;

    GpuSegmentAbi {
        time_meta: [
            t_start as f32,
            t_end_f32,
            header.bounding_radius as f32,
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
            header.bounce_count as f32,
            header.trigger_generation as f32,
            prog.base_params[2],
            prog.base_params[3],
        ],
        shape_extent: prog.shape_extent,
    }
}
