//! Two-tier render extraction pipeline and top-level engine facade.

use kiseki_core::{
    COLUMN_CHUNK_CAPACITY, ColumnarSample, CoreError, SimTime, SimulationWorld, eval_appearance,
    eval_appearance_program,
};

use crate::batch::{SemanticInstance, SemanticRenderFrame};
use crate::camera::CameraSnapshot;
use crate::culling::{LodThresholds, LodTier, ViewFrustum};
use crate::export::{ExportBatch, ExportInstanceAbi, LodExportBatches};

/// Render-backend-independent extraction facade for the kiseki engine.
#[derive(Clone, Copy, Debug, Default)]
pub struct KisekiEngine;

impl KisekiEngine {
    /// Creates a new render extraction facade.
    pub const fn new() -> Self {
        Self
    }

    fn for_each_visible_instance<F>(
        world: &SimulationWorld,
        camera: &CameraSnapshot,
        lod_thresholds: &LodThresholds,
        timestamp: SimTime,
        mut on_visible: F,
    ) -> Result<(usize, usize), CoreError>
    where
        F: FnMut(SemanticInstance),
    {
        let frustum = ViewFrustum::from_camera(camera);
        let mut culled_count = 0usize;
        let mut appearance_eval_count = 0usize;

        world.for_each_alive_position(timestamp, |sample| {
            let world_pos = sample.world_position;
            let radius = sample.segment.header.bounding_radius;

            if !frustum.intersects_sphere(world_pos, radius) {
                culled_count += 1;
                return;
            }

            let dist = camera.distance_to(world_pos);
            let Some(lod) = lod_thresholds.classify(dist) else {
                culled_count += 1;
                return;
            };

            // Post-cull appearance evaluation only (Corollary 6.2).
            let appearance = eval_appearance(sample.segment, timestamp - sample.segment.t_start);
            appearance_eval_count += 1;

            let camera_relative_pos = camera.world_to_camera_relative_f32(world_pos);
            on_visible(SemanticInstance {
                unit_id: sample.unit_id,
                camera_relative_pos,
                bounding_radius: radius as f32,
                lod,
                appearance,
            });
        })?;

        Ok((culled_count, appearance_eval_count))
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
        out.instances.clear();
        let frustum = ViewFrustum::from_camera(camera);
        let appearances = world.appearances();

        // Below one 32k chunk, stay on the calling thread to avoid rayon wake-up overhead.
        if world.units().len() < COLUMN_CHUNK_CAPACITY {
            world.for_each_alive_columnar(timestamp, |sample| {
                if let Some((_lod, abi)) = Self::cull_and_project_columnar(
                    sample,
                    appearances,
                    &frustum,
                    camera,
                    lod_thresholds,
                    timestamp,
                ) {
                    out.instances.push(abi);
                }
            })?;
            return Ok(());
        }

        let per_chunk = world.par_map_chunks(timestamp, |chunk, ctx, scratch| {
            let mut local = Vec::with_capacity(chunk.meta().len() / 2);
            chunk.for_each_alive(ctx, scratch, |sample| {
                if let Some((_lod, abi)) = Self::cull_and_project_columnar(
                    sample,
                    appearances,
                    &frustum,
                    camera,
                    lod_thresholds,
                    timestamp,
                ) {
                    local.push(abi);
                }
            });
            local
        })?;

        let mut total_len: usize = per_chunk.iter().map(Vec::len).sum();
        let mut fallback_instances = Vec::new();
        world.for_each_alive_fallback(timestamp, |sample| {
            if let Some((_lod, abi)) = Self::cull_and_project_columnar(
                sample,
                appearances,
                &frustum,
                camera,
                lod_thresholds,
                timestamp,
            ) {
                fallback_instances.push(abi);
            }
        })?;
        total_len += fallback_instances.len();

        out.instances.reserve(total_len);
        for chunk_buf in per_chunk {
            out.instances.extend_from_slice(&chunk_buf);
        }
        out.instances.extend_from_slice(&fallback_instances);

        Ok(())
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

        let per_chunk = world.par_map_chunks(timestamp, |chunk, ctx, scratch| {
            let mut local = LodExportBatches::default();
            chunk.for_each_alive(ctx, scratch, |sample| {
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
            local
        })?;

        let high_len: usize = per_chunk.iter().map(|b| b.high.instances.len()).sum();
        let med_len: usize = per_chunk.iter().map(|b| b.medium.instances.len()).sum();
        let low_len: usize = per_chunk.iter().map(|b| b.low.instances.len()).sum();
        out.high.instances.reserve(high_len);
        out.medium.instances.reserve(med_len);
        out.low.instances.reserve(low_len);

        for chunk_buf in per_chunk {
            out.high.instances.extend_from_slice(&chunk_buf.high.instances);
            out.medium
                .instances
                .extend_from_slice(&chunk_buf.medium.instances);
            out.low.instances.extend_from_slice(&chunk_buf.low.instances);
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
        let radius = sample.bounding_radius;
        if !frustum.intersects_sphere(world_pos, radius) {
            return None;
        }
        let dist = camera.distance_to(world_pos);
        let lod = lod_thresholds.classify(dist)?;
        let prog = appearances.get(sample.appearance_id)?;
        let appearance = eval_appearance_program(
            prog,
            sample.bounce_count,
            sample.trigger_generation,
            timestamp - sample.t_start,
        );
        let rel = camera.world_to_camera_relative_f32(world_pos);
        Some((
            lod,
            ExportInstanceAbi {
                pos_radius: [rel[0], rel[1], rel[2], radius as f32],
                color_rgba: appearance.color_rgba,
                material_meta: [
                    appearance.emissive,
                    appearance.dissolve,
                    appearance.atlas_id as f32,
                    (lod as u32) as f32,
                ],
                params: appearance.params,
            },
        ))
    }
}
