//! Two-tier render extraction pipeline and top-level engine facade.

use kiseki_core::{CoreError, SimTime, SimulationWorld, eval_appearance};

use crate::batch::{SemanticInstance, SemanticRenderFrame};
use crate::camera::CameraSnapshot;
use crate::culling::{LodThresholds, ViewFrustum};
use crate::export::{ExportBatch, ExportInstanceAbi};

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
}
