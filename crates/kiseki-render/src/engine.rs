//! Two-tier render extraction pipeline and top-level engine facade.

use bytemuck::Zeroable;
use kiseki_core::{
    AdvancementConfig, COLUMN_CHUNK_CAPACITY, ChunkPositionScratch, ColumnarSample, CoreError,
    EnvironmentField, SimTime, SimulationWorld, WallBarrier, eval_appearance,
    eval_appearance_program,
};
use rayon::prelude::*;

use crate::batch::{SemanticInstance, SemanticRenderFrame};
use crate::camera::CameraSnapshot;
use crate::culling::{LodThresholds, LodTier, ViewFrustum};
use crate::export::{
    ExportBatch, ExportInstanceAbi, GpuSegmentBatch, LodExportBatches, LodExtractScratch,
    ParallelExtractScratch,
};

/// Borrowed terrain environment and `t_wall` barrier passed to terrain-coupled render extraction.
pub struct TerrainBarrierContext<'a, E: EnvironmentField> {
    /// Read-only environment snapshot queried for conservative wall sweeps.
    pub env: &'a E,
    /// Mutable region-versioned `t_wall` cache enforcing Corollary 1.4.
    pub barrier: &'a mut WallBarrier,
    /// Conservative Advancement numerical tolerances.
    pub advancement: &'a AdvancementConfig,
}

/// Render-backend-independent extraction facade for the kiseki engine.
#[derive(Clone, Copy, Debug, Default)]
pub struct KisekiEngine;

impl KisekiEngine {
    /// Creates a new render extraction facade.
    pub const fn new() -> Self {
        Self
    }

    fn for_each_visible_instance_filtered<P, F>(
        world: &SimulationWorld,
        camera: &CameraSnapshot,
        lod_thresholds: &LodThresholds,
        timestamp: SimTime,
        mut keep: P,
        mut on_visible: F,
    ) -> Result<(usize, usize, usize), CoreError>
    where
        P: FnMut(kiseki_core::UnitId) -> Result<bool, CoreError>,
        F: FnMut(SemanticInstance),
    {
        let frustum = ViewFrustum::from_camera(camera);
        let mut culled_count = 0usize;
        let mut appearance_eval_count = 0usize;
        let mut filtered_out = 0usize;
        let mut filter_error: Option<CoreError> = None;

        world.for_each_alive_position(timestamp, |sample| {
            if filter_error.is_some() {
                return;
            }
            let world_pos = sample.world_position;
            let radius = sample.segment.radius_at(timestamp);

            if !frustum.intersects_sphere(world_pos, radius) {
                culled_count += 1;
                return;
            }

            let rel = world_pos - camera.position;
            let dist_sq = rel.x * rel.x + rel.y * rel.y + rel.z * rel.z;
            let Some(lod) = lod_thresholds.classify_dist_sq(dist_sq) else {
                culled_count += 1;
                return;
            };

            match keep(sample.unit_id) {
                Ok(true) => {}
                Ok(false) => {
                    filtered_out += 1;
                    culled_count += 1;
                    return;
                }
                Err(err) => {
                    filter_error = Some(err);
                    return;
                }
            }

            // Post-cull appearance evaluation only (Corollary 6.2).
            let dt = timestamp - sample.segment.t_start;
            let mut appearance = eval_appearance(sample.segment, dt);
            appearance.shape_extent =
                world.eval_segment_extent(sample.unit_id, sample.segment, dt, appearance.shape_extent);
            appearance_eval_count += 1;

            on_visible(SemanticInstance {
                unit_id: sample.unit_id,
                camera_relative_pos: [rel.x as f32, rel.y as f32, rel.z as f32],
                bounding_radius: radius as f32,
                lod,
                appearance,
            });
        })?;

        if let Some(err) = filter_error {
            return Err(err);
        }
        Ok((culled_count, appearance_eval_count, filtered_out))
    }

    fn for_each_visible_instance<F>(
        world: &SimulationWorld,
        camera: &CameraSnapshot,
        lod_thresholds: &LodThresholds,
        timestamp: SimTime,
        on_visible: F,
    ) -> Result<(usize, usize), CoreError>
    where
        F: FnMut(SemanticInstance),
    {
        let (culled, app_evals, _) = Self::for_each_visible_instance_filtered(
            world,
            camera,
            lod_thresholds,
            timestamp,
            |_| Ok(true),
            on_visible,
        )?;
        Ok((culled, app_evals))
    }

    /// Extracts a Tier-1 `repr(Rust)` [`SemanticRenderFrame`] from `world` at `timestamp`.
    ///
    /// Pipeline order (Corollary 6.2):
    /// 1. Iterate contiguous hot SoA control slices and evaluate `f64` world positions.
    /// 2. Perform view-frustum sphere culling and distance/LOD classification.
    /// 3. Call `eval_appearance` **only** for visible post-cull instances.
    /// 4. Convert world `f64` positions to camera-relative `f32`.
    pub fn extract_semantic_frame(
        &self,
        world: &SimulationWorld,
        camera: &CameraSnapshot,
        lod_thresholds: &LodThresholds,
        timestamp: SimTime,
    ) -> Result<SemanticRenderFrame, CoreError> {
        let mut instances = Vec::with_capacity(world.units().len().min(2048));
        let (culled_count, appearance_eval_count) = Self::for_each_visible_instance(
            world,
            camera,
            lod_thresholds,
            timestamp,
            |inst| instances.push(inst),
        )?;

        Ok(SemanticRenderFrame {
            timestamp,
            camera_origin_world: [camera.position.x, camera.position.y, camera.position.z],
            instances,
            culled_count,
            appearance_eval_count,
        })
    }

    /// Extracts visible units directly into a Tier-2 [`ExportBatch`] (`#[repr(C)] + Pod`)
    /// in a single hot SoA pass without allocating an intermediate [`SemanticRenderFrame`].
    pub fn extract_export_batch(
        &self,
        world: &SimulationWorld,
        camera: &CameraSnapshot,
        lod_thresholds: &LodThresholds,
        timestamp: SimTime,
    ) -> Result<ExportBatch, CoreError> {
        let mut instances = Vec::with_capacity(world.units().len().min(2048));
        Self::for_each_visible_instance(world, camera, lod_thresholds, timestamp, |inst| {
            instances.push(ExportInstanceAbi::from(&inst));
        })?;
        Ok(ExportBatch { instances })
    }

    fn for_each_visible_instance_with_terrain<E, F>(
        world: &SimulationWorld,
        terrain: &mut TerrainBarrierContext<'_, E>,
        camera: &CameraSnapshot,
        lod_thresholds: &LodThresholds,
        timestamp: SimTime,
        on_visible: F,
    ) -> Result<(usize, usize, usize), CoreError>
    where
        E: EnvironmentField,
        F: FnMut(SemanticInstance),
    {
        Self::for_each_visible_instance_filtered(
            world,
            camera,
            lod_thresholds,
            timestamp,
            |unit_id| {
                terrain.barrier.is_alive(
                    world,
                    terrain.env,
                    unit_id,
                    timestamp,
                    terrain.advancement,
                )
            },
            on_visible,
        )
    }

    /// Extracts a Tier-1 `repr(Rust)` [`SemanticRenderFrame`] while enforcing full
    /// Corollary 1.4 terrain-coupled liveness (`t_birth <= t < min(t_raw_death, t_kill, t_wall)`).
    pub fn extract_semantic_frame_with_terrain<E: EnvironmentField>(
        &self,
        world: &SimulationWorld,
        terrain: &mut TerrainBarrierContext<'_, E>,
        camera: &CameraSnapshot,
        lod_thresholds: &LodThresholds,
        timestamp: SimTime,
    ) -> Result<SemanticRenderFrame, CoreError> {
        let mut instances = Vec::with_capacity(world.units().len().min(2048));
        let (culled_count, appearance_eval_count, _) = Self::for_each_visible_instance_with_terrain(
            world,
            terrain,
            camera,
            lod_thresholds,
            timestamp,
            |inst| instances.push(inst),
        )?;
        Ok(SemanticRenderFrame {
            timestamp,
            camera_origin_world: [camera.position.x, camera.position.y, camera.position.z],
            instances,
            culled_count,
            appearance_eval_count,
        })
    }

    /// Extracts visible units into a Tier-2 [`ExportBatch`] while enforcing full
    /// Corollary 1.4 terrain-coupled liveness (`t_birth <= t < min(t_raw_death, t_kill, t_wall)`)
    /// through [`TerrainBarrierContext`].
    pub fn extract_export_batch_with_terrain<E: EnvironmentField>(
        &self,
        world: &SimulationWorld,
        terrain: &mut TerrainBarrierContext<'_, E>,
        camera: &CameraSnapshot,
        lod_thresholds: &LodThresholds,
        timestamp: SimTime,
    ) -> Result<ExportBatch, CoreError> {
        self.extract_terrain_batch_with_count(world, terrain, camera, lod_thresholds, timestamp)
            .map(|(batch, _)| batch)
    }

    /// Returns the batch and the number of otherwise visible instances blocked by terrain.
    pub fn extract_terrain_batch_with_count<E: EnvironmentField>(
        &self,
        world: &SimulationWorld,
        terrain: &mut TerrainBarrierContext<'_, E>,
        camera: &CameraSnapshot,
        lod_thresholds: &LodThresholds,
        timestamp: SimTime,
    ) -> Result<(ExportBatch, usize), CoreError> {
        let mut instances = Vec::with_capacity(world.units().len().min(2048));
        let (_, _, wall_clamped) = Self::for_each_visible_instance_with_terrain(
            world,
            terrain,
            camera,
            lod_thresholds,
            timestamp,
            |inst| instances.push(ExportInstanceAbi::from(&inst)),
        )?;
        Ok((ExportBatch { instances }, wall_clamped))
    }

    /// Extracts visible units across 32k archetype columnar chunks in parallel via `rayon`,
    /// performing post-cull [`eval_appearance_program`] lookups only on visible instances
    /// and merging per-chunk buffers in deterministic chunk order.
    pub fn extract_export_batch_parallel(
        &self,
        world: &SimulationWorld,
        camera: &CameraSnapshot,
        lod_thresholds: &LodThresholds,
        timestamp: SimTime,
    ) -> Result<ExportBatch, CoreError> {
        let mut out = ExportBatch::default();
        self.extract_export_batch_parallel_into(world, camera, lod_thresholds, timestamp, &mut out)?;
        Ok(out)
    }

    /// Extracts visible units across 32k archetype columnar chunks in parallel via `rayon`
    /// into reusable per-chunk buffers inside `scratch` (zero per-frame heap allocations and
    /// zero flat merge copy — ideal for chunked GPU uploads via `scratch.chunk_bytes()`).
    pub fn extract_chunked_parallel_into(
        &self,
        world: &SimulationWorld,
        camera: &CameraSnapshot,
        lod_thresholds: &LodThresholds,
        timestamp: SimTime,
        scratch: &mut ParallelExtractScratch,
    ) -> Result<(), CoreError> {
        let ctx = world.chunk_eval_context(timestamp)?;
        let frustum = ViewFrustum::from_camera(camera);
        let appearances = world.appearances();
        let chunks = world.columns().all_chunks();

        scratch.chunk_buffers.resize_with(chunks.len(), Vec::new);
        scratch.fallback_buffer.clear();

        if world.units().len() < COLUMN_CHUNK_CAPACITY {
            let mut pos_scratch = ChunkPositionScratch::new();
            for (chunk, buf) in chunks.iter().zip(scratch.chunk_buffers.iter_mut()) {
                buf.clear();
                chunk.for_each_alive(ctx, &mut pos_scratch, |sample| {
                    if let Some((_lod, abi)) = Self::cull_and_project_columnar(
                        sample,
                        appearances,
                        &frustum,
                        camera,
                        lod_thresholds,
                        timestamp,
                    ) {
                        buf.push(abi);
                    }
                });
            }
        } else {
            chunks
                .par_iter()
                .zip(scratch.chunk_buffers.par_iter_mut())
                .for_each_init(ChunkPositionScratch::new, |pos_scratch, (chunk, buf)| {
                    buf.clear();
                    chunk.for_each_alive(ctx, pos_scratch, |sample| {
                        if let Some((_lod, abi)) = Self::cull_and_project_columnar(
                            sample,
                            appearances,
                            &frustum,
                            camera,
                            lod_thresholds,
                            timestamp,
                        ) {
                            buf.push(abi);
                        }
                    });
                });
        }

        world.for_each_alive_fallback(timestamp, |sample| {
            if let Some((_lod, abi)) = Self::cull_and_project_columnar(
                sample,
                appearances,
                &frustum,
                camera,
                lod_thresholds,
                timestamp,
            ) {
                scratch.fallback_buffer.push(abi);
            }
        })?;

        Ok(())
    }

    /// Extracts visible units across 32k archetype columnar chunks in parallel via `rayon`
    /// into a caller-owned `out` buffer, reusing `scratch` across frames and performing
    /// parallel scatter copy into `out.instances` (zero `unsafe`, zero per-frame allocations).
    pub fn extract_export_batch_parallel_with_scratch(
        &self,
        world: &SimulationWorld,
        camera: &CameraSnapshot,
        lod_thresholds: &LodThresholds,
        timestamp: SimTime,
        scratch: &mut ParallelExtractScratch,
        out: &mut ExportBatch,
    ) -> Result<(), CoreError> {
        self.extract_chunked_parallel_into(world, camera, lod_thresholds, timestamp, scratch)?;

        let total_len = scratch.total_instances();
        out.instances
            .resize(total_len, ExportInstanceAbi::zeroed());

        if total_len == 0 {
            return Ok(());
        }

        // Partition `out.instances` into non-overlapping mutable slices (zero unsafe)
        // and copy every chunk in parallel across CPU cores.
        let mut rest: &mut [ExportInstanceAbi] = out.instances.as_mut_slice();
        let mut dst_slices = Vec::with_capacity(scratch.chunk_buffers.len() + 1);
        for src in &scratch.chunk_buffers {
            let (head, tail) = rest.split_at_mut(src.len());
            dst_slices.push((head, src.as_slice()));
            rest = tail;
        }
        if !scratch.fallback_buffer.is_empty() {
            dst_slices.push((rest, scratch.fallback_buffer.as_slice()));
        }

        if total_len < COLUMN_CHUNK_CAPACITY {
            for (dst, src) in dst_slices {
                dst.copy_from_slice(src);
            }
        } else {
            dst_slices.into_par_iter().for_each(|(dst, src)| {
                dst.copy_from_slice(src);
            });
        }

        Ok(())
    }

    /// Extracts visible units across 32k archetype columnar chunks in parallel via `rayon`
    /// into a caller-owned `out` buffer, reusing its heap allocation across frames to
    /// avoid per-frame OS page-fault overhead at 100k–1M unit scale.
    pub fn extract_export_batch_parallel_into(
        &self,
        world: &SimulationWorld,
        camera: &CameraSnapshot,
        lod_thresholds: &LodThresholds,
        timestamp: SimTime,
        out: &mut ExportBatch,
    ) -> Result<(), CoreError> {
        let mut scratch = ParallelExtractScratch::new();
        self.extract_export_batch_parallel_with_scratch(
            world,
            camera,
            lod_thresholds,
            timestamp,
            &mut scratch,
            out,
        )
    }

    /// Extracts visible units into separate [`LodTier::High`], [`LodTier::Medium`], and
    /// [`LodTier::Low`] zero-copy export batches for multi-tier GPU instanced rendering.
    pub fn extract_lod_export_batches_parallel(
        &self,
        world: &SimulationWorld,
        camera: &CameraSnapshot,
        lod_thresholds: &LodThresholds,
        timestamp: SimTime,
    ) -> Result<LodExportBatches, CoreError> {
        let mut out = LodExportBatches::default();
        self.extract_lod_export_batches_parallel_into(
            world,
            camera,
            lod_thresholds,
            timestamp,
            &mut out,
        )?;
        Ok(out)
    }

    /// Extracts visible units into caller-owned [`LodExportBatches`], reusing heap
    /// allocations across frames and dispatching 32k columnar chunks in parallel via `rayon`.
    pub fn extract_lod_export_batches_parallel_into(
        &self,
        world: &SimulationWorld,
        camera: &CameraSnapshot,
        lod_thresholds: &LodThresholds,
        timestamp: SimTime,
        out: &mut LodExportBatches,
    ) -> Result<(), CoreError> {
        let mut scratch = LodExtractScratch::new();
        self.extract_lod_export_batches_parallel_with_scratch(
            world,
            camera,
            lod_thresholds,
            timestamp,
            &mut scratch,
            out,
        )
    }

    /// Extracts visible units into caller-owned [`LodExportBatches`] while reusing per-chunk
    /// [`LodExtractScratch`] buffers across frames (zero per-frame heap allocations).
    pub fn extract_lod_export_batches_parallel_with_scratch(
        &self,
        world: &SimulationWorld,
        camera: &CameraSnapshot,
        lod_thresholds: &LodThresholds,
        timestamp: SimTime,
        scratch: &mut LodExtractScratch,
        out: &mut LodExportBatches,
    ) -> Result<(), CoreError> {
        out.clear();
        let frustum = ViewFrustum::from_camera(camera);
        let appearances = world.appearances();

        if world.units().len() < COLUMN_CHUNK_CAPACITY {
            world.for_each_alive_columnar(timestamp, |sample| {
                if let Some((lod, abi)) = Self::cull_and_project_columnar(
                    sample,
                    appearances,
                    &frustum,
                    camera,
                    lod_thresholds,
                    timestamp,
                ) {
                    out.push(lod, abi);
                }
            })?;
            return Ok(());
        }

        let ctx = world.chunk_eval_context(timestamp)?;
        let chunks = world.columns().all_chunks();
        scratch
            .chunk_batches
            .resize_with(chunks.len(), LodExportBatches::default);

        chunks
            .par_iter()
            .zip(scratch.chunk_batches.par_iter_mut())
            .for_each_init(ChunkPositionScratch::new, |pos_scratch, (chunk, local)| {
                local.clear();
                chunk.for_each_alive(ctx, pos_scratch, |sample| {
                    if let Some((lod, abi)) = Self::cull_and_project_columnar(
                        sample,
                        appearances,
                        &frustum,
                        camera,
                        lod_thresholds,
                        timestamp,
                    ) {
                        local.push(lod, abi);
                    }
                });
            });

        let high_len: usize = scratch
            .chunk_batches
            .iter()
            .map(|b| b.high.instances.len())
            .sum();
        let med_len: usize = scratch
            .chunk_batches
            .iter()
            .map(|b| b.medium.instances.len())
            .sum();
        let low_len: usize = scratch
            .chunk_batches
            .iter()
            .map(|b| b.low.instances.len())
            .sum();
        out.high.instances.reserve(high_len);
        out.medium.instances.reserve(med_len);
        out.low.instances.reserve(low_len);

        for chunk_buf in &scratch.chunk_batches {
            out.high
                .instances
                .extend_from_slice(&chunk_buf.high.instances);
            out.medium
                .instances
                .extend_from_slice(&chunk_buf.medium.instances);
            out.low
                .instances
                .extend_from_slice(&chunk_buf.low.instances);
        }

        world.for_each_alive_fallback(timestamp, |sample| {
            if let Some((lod, abi)) = Self::cull_and_project_columnar(
                sample,
                appearances,
                &frustum,
                camera,
                lod_thresholds,
                timestamp,
            ) {
                out.push(lod, abi);
            }
        })?;

        Ok(())
    }

    /// Exports all immutable closed-form trajectory segments of `world` into a zero-copy
    /// [`GpuSegmentBatch`] for upload-once GPU-driven evaluation (wgpu, Vulkan, DX12, Metal, WebGPU).
    ///
    /// Returns `None` if `world` uses anchors, `color_cycle`, or exceeds `max_segments`.
    pub fn export_gpu_segments(
        &self,
        world: &SimulationWorld,
        max_segments: usize,
    ) -> Option<GpuSegmentBatch> {
        GpuSegmentBatch::pack_from_world(world, max_segments)
    }

    #[inline]
    fn cull_and_project_columnar(
        sample: ColumnarSample,
        appearances: &kiseki_core::AppearanceTable,
        frustum: &ViewFrustum,
        camera: &CameraSnapshot,
        lod_thresholds: &LodThresholds,
        timestamp: SimTime,
    ) -> Option<(LodTier, ExportInstanceAbi)> {
        let world_pos = sample.world_position;
        let prog = appearances.get(sample.appearance_id)?;
        let dt = timestamp - sample.t_start;
        let radius = sample.bounding_radius * prog.scale.eval(dt);
        if !frustum.intersects_sphere(world_pos, radius) {
            return None;
        }
        let rel = world_pos - camera.position;
        let dist_sq = rel.x * rel.x + rel.y * rel.y + rel.z * rel.z;
        let lod = lod_thresholds.classify_dist_sq(dist_sq)?;
        let appearance = eval_appearance_program(
            prog,
            sample.bounce_count,
            sample.trigger_generation,
            dt,
        );
        Some((
            lod,
            ExportInstanceAbi {
                pos_radius: [rel.x as f32, rel.y as f32, rel.z as f32, radius as f32],
                color_rgba: appearance.color_rgba,
                material_meta: [
                    appearance.emissive,
                    appearance.dissolve,
                    appearance.atlas_id as f32,
                    (lod as u32) as f32,
                ],
                params: appearance.params,
                shape_extent: appearance.shape_extent,
            },
        ))
    }
}
