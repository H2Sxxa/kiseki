//! Smoke tests for `CircularArc`, `CubicHermite`, short-horizon spline baking,
//! `.kir` round-trip, exact AABB containment, and Conservative Advancement collision.

use kiseki_core::{
    AdvancementConfig, SimulationWorld, TrajectoryPrimitive, Vec3, VoxelDelta,
    VoxelEnvironmentSnapshot, sweep_environment,
};
use kiseki_ir::{
    CURRENT_SCHEMA_VERSION, CurveTemplate, KirProgram, MAX_BAKED_SPLINE_SEGMENTS, SdfNode,
    SdfPrimitive, SpawnInstance, TimeInterval, bake_hermite_chain,
};

#[test]
fn circular_arc_eval_aabb_kir_roundtrip_and_wall_sweep() {
    let arc = TrajectoryPrimitive::circular_arc(
        Vec3::new(0.0, 1.0, 0.0),
        5.0,
        0.0,
        core::f64::consts::FRAC_PI_2,
        0.5,
    )
    .expect("valid circular arc");

    let window = TimeInterval::new(0.0, 2.0).expect("window");
    let aabb = arc.spatiotemporal_aabb(window).expect("aabb");

    // Verify dense samples stay strictly inside analytical AABB.
    for i in 0..=100 {
        let t = 2.0 * (i as f64 / 100.0);
        let p = arc.eval(t).expect("eval");
        assert!(p.x >= aabb.min().x - 1e-12 && p.x <= aabb.max().x + 1e-12);
        assert!(p.y >= aabb.min().y - 1e-12 && p.y <= aabb.max().y + 1e-12);
        assert!(p.z >= aabb.min().z - 1e-12 && p.z <= aabb.max().z + 1e-12);
    }

    // Place a solid voxel wall at (0, 1, 5) — the arc passes through (0, 1.5, 5) at t = 1.0!
    let mut env = VoxelEnvironmentSnapshot::new(8, 4);
    env.apply_delta_batch(&[
        VoxelDelta {
            x: 0,
            y: 1,
            z: 5,
            solid: true,
        },
        VoxelDelta {
            x: -1,
            y: 1,
            z: 5,
            solid: true,
        },
    ]);
    let cfg = AdvancementConfig::new(128, 1e-4, 1e-4).expect("cfg");
    let hit = sweep_environment(&env, &arc, window, 0.25, &cfg)
        .expect("sweep")
        .expect("arc must collide with wall at z=5");
    assert!(
        hit.t_hit > 0.5 && hit.t_hit <= 1.1,
        "unexpected arc hit time {}",
        hit.t_hit
    );

    // .kir binary round-trip + yaw transform load into SimulationWorld.
    let sdf = SdfNode::Primitive(SdfPrimitive::sphere(Vec3::ZERO, 0.25).expect("sphere"))
        .validate()
        .expect("sdf");
    let program = KirProgram::new(
        vec![CurveTemplate {
            trajectory: arc,
            sdf,
            bounding_radius: 0.25,
            lifetime: 4.0,
            color_rgba: [0.3, 0.9, 1.0, 1.0],
            emissive: 1.5,
            atlas_id: 0,
        }],
        vec![SpawnInstance {
            template_id: 0,
            t_birth: 0.0,
            position_offset: Vec3::new(1.0, 0.0, 0.0),
            yaw_rad: core::f64::consts::FRAC_PI_2,
            collision_group: 1,
            collision_mask: 2,
        }],
    );
    let bytes = program.encode().expect("encode");
    let decoded = KirProgram::decode(&bytes, CURRENT_SCHEMA_VERSION).expect("decode");
    assert_eq!(decoded, program);

    let mut world = SimulationWorld::new();
    let units = world.load_kir_program(&bytes).expect("load");
    let pos0 = world
        .eval_position_at(units[0], 0.0)
        .expect("eval")
        .expect("alive");
    // Original at t=0 is (5, 1, 0); rotated by +90deg yaw -> (0, 1, -5), plus offset (1, 0, 0) -> (1, 1, -5).
    assert!((pos0.x - 1.0).abs() < 1e-12);
    assert!((pos0.y - 1.0).abs() < 1e-12);
    assert!((pos0.z + 5.0).abs() < 1e-12);
}

#[test]
fn cubic_hermite_baking_aabb_kir_roundtrip_and_budget_enforcement() {
    let waypoints = [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(4.0, 3.0, 1.0),
        Vec3::new(8.0, 0.0, 4.0),
        Vec3::new(12.0, 2.0, 0.0),
    ];
    let chain = bake_hermite_chain(&waypoints, 3.0, 8).expect("bake chain");
    assert_eq!(chain.len(), 3);

    // Verify C0 interpolation through every waypoint and AABB containment on every segment.
    for (idx, seg) in chain.iter().enumerate() {
        let p_start = seg.eval(0.0).expect("start");
        let p_end = seg.eval(1.0).expect("end");
        assert!((p_start.x - waypoints[idx].x).abs() < 1e-12);
        assert!((p_start.y - waypoints[idx].y).abs() < 1e-12);
        assert!((p_start.z - waypoints[idx].z).abs() < 1e-12);
        assert!((p_end.x - waypoints[idx + 1].x).abs() < 1e-12);
        assert!((p_end.y - waypoints[idx + 1].y).abs() < 1e-12);
        assert!((p_end.z - waypoints[idx + 1].z).abs() < 1e-12);

        let window = TimeInterval::new(0.0, 1.0).expect("seg window");
        let aabb = seg.spatiotemporal_aabb(window).expect("seg aabb");
        for step in 0..=100 {
            let p = seg.eval(step as f64 / 100.0).expect("sample");
            assert!(p.x >= aabb.min().x - 1e-12 && p.x <= aabb.max().x + 1e-12);
            assert!(p.y >= aabb.min().y - 1e-12 && p.y <= aabb.max().y + 1e-12);
            assert!(p.z >= aabb.min().z - 1e-12 && p.z <= aabb.max().z + 1e-12);
        }
    }

    // Exceeding short-horizon segment budget must fail cleanly.
    let too_many: Vec<Vec3> = (0..=(MAX_BAKED_SPLINE_SEGMENTS + 2))
        .map(|i| Vec3::new(i as f64, 0.0, 0.0))
        .collect();
    assert!(bake_hermite_chain(&too_many, 10.0, 128).is_err());

    // .kir round-trip for CubicHermite.
    let sdf = SdfNode::Primitive(SdfPrimitive::sphere(Vec3::ZERO, 0.2).expect("sphere"))
        .validate()
        .expect("sdf");
    let program = KirProgram::new(
        vec![CurveTemplate {
            trajectory: chain[0],
            sdf,
            bounding_radius: 0.2,
            lifetime: 1.0,
            color_rgba: [1.0, 0.5, 0.2, 1.0],
            emissive: 1.0,
            atlas_id: 1,
        }],
        vec![SpawnInstance {
            template_id: 0,
            t_birth: 0.0,
            position_offset: Vec3::ZERO,
            yaw_rad: 0.0,
            collision_group: 1,
            collision_mask: 1,
        }],
    );
    let bytes = program.encode().expect("encode");
    let decoded = KirProgram::decode(&bytes, CURRENT_SCHEMA_VERSION).expect("decode");
    assert_eq!(decoded, program);
}
