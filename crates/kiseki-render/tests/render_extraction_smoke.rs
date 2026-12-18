//! Phase 6 exit-gate smoke tests: two-tier Semantic Render IR, frustum/LOD culling,
//! post-cull appearance evaluation, jitter-free camera-relative f32, and isolated Export ABI.

use core::mem::size_of;

use kiseki_core::{
    AdvancementConfig, AppearanceProgram, ColdPayload, SegmentHeader, SimulationWorld,
    SpawnUnitSpec, TrajectoryPrimitive, Vec3, VoxelDelta, VoxelEnvironmentSnapshot, WallBarrier,
};
use kiseki_render::{
    CameraSnapshot, ExportBatch, ExportInstanceAbi, KisekiEngine, LodThresholds, LodTier,
    TerrainBarrierContext,
};

#[test]
fn two_tier_extraction_culls_classifies_lod_and_preserves_camera_relative_precision() {
    let mut world = SimulationWorld::new();
    let base_origin = Vec3::new(1_000_000.0, 0.0, 0.0);

    // Camera positioned far from world origin, looking down -Z.
    let camera = CameraSnapshot::looking_neg_z(
        base_origin,
        0.5,
        200.0,
        core::f64::consts::FRAC_PI_2,
        16.0 / 9.0,
    );
    let lod = LodThresholds {
        high_max_dist: 20.0,
        medium_max_dist: 60.0,
        low_max_dist: 150.0,
    };

    let make_spec = |offset: Vec3, color: [f32; 4]| SpawnUnitSpec {
        t_birth: 0.0,
        t_raw_death: 10.0,
        trajectory: TrajectoryPrimitive::static_at(base_origin + offset).expect("finite origin"),
        header: SegmentHeader {
            bounce_count: 0,
            trigger_generation: 0,
            bounding_radius: 0.5,
            appearance: AppearanceProgram::solid(color, 2.0, 1),
        },
        anchor: None,
        collision_group: 1,
        collision_mask: 0,
        cold_payload: ColdPayload::default(),
    };

    // Visible High LOD: 0.5 units right, 10.0 units in front (-Z).
    let u_high = world
        .spawn_unit(make_spec(Vec3::new(0.5, 0.0, -10.0), [1.0, 0.0, 0.0, 1.0]))
        .expect("spawn high");
    // Visible Medium LOD: 40.0 units in front (-Z).
    let u_med = world
        .spawn_unit(make_spec(Vec3::new(0.0, 0.0, -40.0), [0.0, 1.0, 0.0, 1.0]))
        .expect("spawn med");
    // Visible Low LOD: 100.0 units in front (-Z).
    let u_low = world
        .spawn_unit(make_spec(Vec3::new(0.0, 0.0, -100.0), [0.0, 0.0, 1.0, 1.0]))
        .expect("spawn low");
    // Culled: behind camera (+Z).
    let _u_behind = world
        .spawn_unit(make_spec(Vec3::new(0.0, 0.0, 15.0), [1.0, 1.0, 0.0, 1.0]))
        .expect("spawn behind");
    // Culled: beyond LOD low_max_dist.
    let _u_too_far = world
        .spawn_unit(make_spec(Vec3::new(0.0, 0.0, -180.0), [0.5, 0.5, 0.5, 1.0]))
        .expect("spawn too far");

    let engine = KisekiEngine::new();
    let frame = engine
        .extract_semantic_frame(&world, &camera, &lod, 1.0)
        .expect("extract semantic frame");

    assert_eq!(frame.instances.len(), 3);
    assert_eq!(frame.culled_count, 2);
    // Appearance must be evaluated strictly post-cull (3 visible, NOT 5 total).
    assert_eq!(frame.appearance_eval_count, 3);

    assert_eq!(frame.instances[0].unit_id, u_high);
    assert_eq!(frame.instances[0].lod, LodTier::High);
    // Jitter-free camera-relative precision at 1,000,000.5 - 1,000,000.0 == 0.5 exact!
    assert_eq!(frame.instances[0].camera_relative_pos, [0.5, 0.0, -10.0]);

    assert_eq!(frame.instances[1].unit_id, u_med);
    assert_eq!(frame.instances[1].lod, LodTier::Medium);
    assert_eq!(frame.instances[2].unit_id, u_low);
    assert_eq!(frame.instances[2].lod, LodTier::Low);

    // Tier-2 Export ABI projection and zero-copy byte slice verification.
    let export = ExportBatch::from_semantic(&frame);
    assert_eq!(size_of::<ExportInstanceAbi>(), 80);
    assert_eq!(export.instances.len(), 3);
    assert_eq!(export.as_bytes().len(), 3 * 80);
    assert_eq!(export.instances[0].pos_radius, [0.5, 0.0, -10.0, 0.5]);

    // Multi-tier LOD-bucketed columnar export parity.
    let lod_batches = engine
        .extract_lod_export_batches_parallel(&world, &camera, &lod, 1.0)
        .expect("extract lod batches");
    assert_eq!(lod_batches.total_instances(), 3);
    assert_eq!(lod_batches.high.instances, vec![export.instances[0]]);
    assert_eq!(lod_batches.medium.instances, vec![export.instances[1]]);
    assert_eq!(lod_batches.low.instances, vec![export.instances[2]]);
}

#[test]
fn terrain_coupled_extraction_excludes_units_past_t_wall() {
    let mut world = SimulationWorld::new();
    // Projectile moves along +X from (0, 0, -10) at 10 u/s toward a voxel wall at x = 5.
    world
        .spawn_unit(SpawnUnitSpec {
            t_birth: 0.0,
            t_raw_death: 5.0,
            trajectory: TrajectoryPrimitive::linear(
                Vec3::new(0.0, 0.0, -10.0),
                Vec3::new(10.0, 0.0, 0.0),
            )
            .expect("linear"),
            header: SegmentHeader {
                bounce_count: 0,
                trigger_generation: 0,
                bounding_radius: 0.25,
                appearance: AppearanceProgram::solid([1.0, 0.5, 0.2, 1.0], 1.0, 0),
            },
            anchor: None,
            collision_group: 1,
            collision_mask: 1,
            cold_payload: ColdPayload::default(),
        })
        .expect("spawn");

    let mut env = VoxelEnvironmentSnapshot::new(8, 4);
    env.apply_delta_batch(&[VoxelDelta {
        x: 5,
        y: 0,
        z: -10,
        solid: true,
    }]);

    let camera = CameraSnapshot::looking_neg_z(
        Vec3::new(2.0, 0.0, 5.0),
        0.5,
        100.0,
        core::f64::consts::FRAC_PI_2,
        16.0 / 9.0,
    );
    let lod = LodThresholds {
        high_max_dist: 25.0,
        medium_max_dist: 60.0,
        low_max_dist: 100.0,
    };
    let engine = KisekiEngine::new();
    let mut barrier = WallBarrier::new();
    let cfg = AdvancementConfig::new(128, 1e-4, 1e-4).expect("cfg");
    let mut terrain = TerrainBarrierContext {
        env: &env,
        barrier: &mut barrier,
        advancement: &cfg,
    };

    // Wall hit occurs at x = 4.75 => t = 0.475s. Visible at t = 0.2s, culled at t = 0.8s!
    let before = engine
        .extract_export_batch_with_terrain(&world, &mut terrain, &camera, &lod, 0.2)
        .expect("extract before wall");
    assert_eq!(before.instances.len(), 1);

    let (after, wall_clamped) = engine
        .extract_terrain_batch_with_count(&world, &mut terrain, &camera, &lod, 0.8)
        .expect("extract after wall");
    assert_eq!(after.instances.len(), 0);
    assert_eq!(wall_clamped, 1);

    let distant = CameraSnapshot::looking_neg_z(
        Vec3::new(2.0, 0.0, -20.0),
        0.5,
        100.0,
        core::f64::consts::FRAC_PI_2,
        16.0 / 9.0,
    );
    let (_, offscreen) = engine
        .extract_terrain_batch_with_count(&world, &mut terrain, &distant, &lod, 0.8)
        .expect("extract outside frustum");
    assert_eq!(offscreen, 0);

    // Tier-1 SemanticRenderFrame enforces identical Corollary 1.4 terrain liveness.
    let sem_before = engine
        .extract_semantic_frame_with_terrain(&world, &mut terrain, &camera, &lod, 0.2)
        .expect("semantic before wall");
    assert_eq!(sem_before.instances.len(), 1);
    let sem_after = engine
        .extract_semantic_frame_with_terrain(&world, &mut terrain, &camera, &lod, 0.8)
        .expect("semantic after wall");
    assert_eq!(sem_after.instances.len(), 0);
}
