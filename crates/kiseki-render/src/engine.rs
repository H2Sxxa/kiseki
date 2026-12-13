//! Two-tier render extraction pipeline and top-level engine facade.

use kiseki_core::{CoreError, SimTime, SimulationWorld, UnitId};

use crate::batch::{SemanticInstance, SemanticRenderFrame};
use crate::camera::CameraSnapshot;
use crate::culling::{LodThresholds, ViewFrustum};
use crate::export::ExportBatch;

/// Render-backend-independent extraction facade for the kiseki engine.
#[derive(Clone, Copy, Debug, Default)]
pub struct KisekiEngine;

impl KisekiEngine {
    /// Creates a new render extraction facade.
    pub const fn new() -> Self {
        Self
    }

    /// Extracts a Tier-1 `repr(Rust)` [`SemanticRenderFrame`] from `world` at `timestamp`.
    ///
    /// Pipeline order (Corollary 6.2):
    /// 1. Locate active segment and evaluate `f64` world position.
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
        let frustum = ViewFrustum::from_camera(camera);
        let mut instances = Vec::new();
        let mut culled_count = 0usize;
        let mut appearance_eval_count = 0usize;

        for raw_idx in 0..world.units().len() {
            let unit_id = UnitId(raw_idx as u32);
            let Some(seg_id) = world.locate_segment_random(unit_id, timestamp)? else {
                continue;
            };
            let Some(seg) = world.segments().get(seg_id) else {
                continue;
            };

            let world_pos = world.eval_segment_position(unit_id, seg_id, timestamp)?;
            let radius = seg.header.bounding_radius;

            if !frustum.intersects_sphere(world_pos, radius) {
                culled_count += 1;
                continue;
            }

            let dist = camera.distance_to(world_pos);
            let Some(lod) = lod_thresholds.classify(dist) else {
                culled_count += 1;
                continue;
            };

            // Post-cull appearance evaluation only (Corollary 6.2).
            let appearance = world.eval_segment_appearance(unit_id, seg_id, timestamp)?;
            appearance_eval_count += 1;

            let camera_relative_pos = camera.world_to_camera_relative_f32(world_pos);
            instances.push(SemanticInstance {
                unit_id,
                camera_relative_pos,
                bounding_radius: radius as f32,
                lod,
                appearance,
            });
        }

        Ok(SemanticRenderFrame {
            timestamp,
            camera_origin_world: [camera.position.x, camera.position.y, camera.position.z],
            instances,
            culled_count,
            appearance_eval_count,
        })
    }

    /// Extracts a semantic frame and projects it into a Tier-2 [`ExportBatch`] (`#[repr(C)] + Pod`).
    pub fn extract_export_batch(
        &self,
        world: &SimulationWorld,
        camera: &CameraSnapshot,
        lod_thresholds: &LodThresholds,
        timestamp: SimTime,
    ) -> Result<ExportBatch, CoreError> {
        let frame = self.extract_semantic_frame(world, camera, lod_thresholds, timestamp)?;
        Ok(ExportBatch::from_semantic(&frame))
    }
}
