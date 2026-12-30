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
            asset_symbol: None,
            attach_mode: kiseki_ir::AttachMode::Default,
            anchor_symbol: None,
            triggers: Vec::new(),
            color_cycle: None,
            envelope: None,
            hit_policy: kiseki_ir::HitPolicy::default(),
            wall_policy: kiseki_ir::WallPolicy::default(),
            scale: kiseki_ir::ScaleSpec::IDENTITY,
            spin_rad: 0.0,
            shot_name: None,
        }],
        vec![SpawnInstance {
            template_id: 0,
            t_birth: 0.0,
            t_origin: None,
            position_offset: Vec3::new(1.0, 0.0, 0.0),
            yaw_rad: core::f64::consts::FRAC_PI_2,
            pitch_rad: 0.0,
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
            asset_symbol: None,
            attach_mode: kiseki_ir::AttachMode::Default,
            anchor_symbol: None,
            triggers: Vec::new(),
            color_cycle: None,
            envelope: None,
            hit_policy: kiseki_ir::HitPolicy::default(),
            wall_policy: kiseki_ir::WallPolicy::default(),
            scale: kiseki_ir::ScaleSpec::IDENTITY,
            spin_rad: 0.0,
            shot_name: None,
        }],
        vec![SpawnInstance {
            template_id: 0,
            t_birth: 0.0,
            t_origin: None,
            position_offset: Vec3::ZERO,
            yaw_rad: 0.0,
            pitch_rad: 0.0,
            collision_group: 1,
            collision_mask: 1,
        }],
    );
    let bytes = program.encode().expect("encode");
    let decoded = KirProgram::decode(&bytes, CURRENT_SCHEMA_VERSION).expect("decode");
    assert_eq!(decoded, program);
}

#[test]
fn spline_birth_sampled_anchor_is_continuous_across_segment_knots() {
    use kiseki_core::{HostBindings, ProgramOrigin};

    let waypoints = [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(3.0, 1.5, 0.0),
        Vec3::new(6.0, 0.0, 2.0),
        Vec3::new(9.0, 1.0, -1.0),
    ];
    let chain = bake_hermite_chain(&waypoints, 3.0, 8).expect("bake chain");
    let sdf = SdfNode::Primitive(SdfPrimitive::sphere(Vec3::ZERO, 0.2).expect("sphere"))
        .validate()
        .expect("sdf");

    let templates: Vec<CurveTemplate> = chain
        .iter()
        .map(|&trajectory| CurveTemplate {
            trajectory,
            sdf: sdf.clone(),
            bounding_radius: 0.2,
            lifetime: 1.0,
            color_rgba: [1.0, 0.5, 0.2, 1.0],
            emissive: 1.5,
            atlas_id: 1,
            asset_symbol: None,
            attach_mode: kiseki_ir::AttachMode::Default,
            anchor_symbol: None,
            triggers: Vec::new(),
            color_cycle: None,
            envelope: None,
            hit_policy: kiseki_ir::HitPolicy::default(),
            wall_policy: kiseki_ir::WallPolicy::default(),
            scale: kiseki_ir::ScaleSpec::IDENTITY,
            spin_rad: 0.0,
            shot_name: None,
        })
        .collect();

    let emit_t = 0.5;
    let spawns: Vec<SpawnInstance> = (0..chain.len())
        .map(|idx| SpawnInstance {
            template_id: idx as u32,
            t_birth: emit_t + idx as f64,
            t_origin: (idx > 0).then_some(emit_t),
            position_offset: Vec3::ZERO,
            yaw_rad: 0.0,
            pitch_rad: 0.0,
            collision_group: 1,
            collision_mask: 1,
        })
        .collect();

    let program = KirProgram::new(templates, spawns);
    let bytes = program.encode().expect("encode spline with t_origin");
    let decoded = KirProgram::decode(&bytes, CURRENT_SCHEMA_VERSION).expect("decode");
    assert_eq!(decoded, program);

    // Moving emitter anchor (orbiting like `player_0` in `arena_demo.world`).
    let anchor_traj = TrajectoryPrimitive::circular_arc(
        Vec3::new(0.0, 0.9, 0.0),
        4.5,
        0.0,
        55.0_f64.to_radians(),
        0.0,
    )
    .expect("anchor arc");
    let expected_origin = anchor_traj.eval(emit_t).expect("anchor at emit_t");

    let mut world = SimulationWorld::new();
    let anchor_id = world.add_anchor(None, 0.0, anchor_traj).expect("add anchor");
    let units = world
        .load_kir_program_with_origin(
            &bytes,
            &HostBindings::default(),
            ProgramOrigin::BirthSampledAnchor(anchor_id),
        )
        .expect("load spline");
    assert_eq!(units.len(), 3);

    // Verify exact C0 continuity across both internal knots (t = 1.5 and t = 2.5)
    // and exact offset by `anchor(emit_t)` on every segment.
    let eps = 1e-7;
    for knot_idx in 1..units.len() {
        let t_knot = emit_t + knot_idx as f64;
        let p_before = world
            .eval_position_at(units[knot_idx - 1], t_knot - eps)
            .expect("eval before")
            .expect("prev segment alive");
        let p_after = world
            .eval_position_at(units[knot_idx], t_knot)
            .expect("eval after")
            .expect("next segment alive");
        let diff = p_after - p_before;
        let jump = (diff.x * diff.x + diff.y * diff.y + diff.z * diff.z).sqrt();
        assert!(
            jump < 1e-4,
            "spline teleported across knot {knot_idx} at t={t_knot}: jump={jump} ({p_before:?} -> {p_after:?})"
        );
        let expected_knot = waypoints[knot_idx] + expected_origin;
        let err = p_after - expected_knot;
        assert!((err.x * err.x + err.y * err.y + err.z * err.z).sqrt() < 1e-12);
    }
}
