//! Smoke tests for deterministic `HostEvent` and `ReplayLog` execution.

use kiseki_core::{
    AdvancementConfig, AppearanceProgram, CoreError, EnvironmentField, HostEvent, RegionCoord,
    ReplayLog, SegmentHeader, SimulationWorld, TrajectoryPrimitive, Vec3, VoxelDelta,
    VoxelEnvironmentSnapshot, WallBarrier,
};
use kiseki_ir::{CurveTemplate, KirProgram, SdfNode, SdfPrimitive, SpawnInstance};

fn sample_kir_bytes() -> Vec<u8> {
    let sdf = SdfNode::Primitive(SdfPrimitive::sphere(Vec3::ZERO, 0.25).expect("sphere"))
        .validate()
        .expect("sdf");
    let program = KirProgram::new(
        vec![CurveTemplate {
            trajectory: TrajectoryPrimitive::linear(Vec3::ZERO, Vec3::new(4.0, 0.0, 0.0))
                .expect("linear"),
            sdf,
            bounding_radius: 0.25,
            lifetime: 10.0,
            color_rgba: [1.0, 0.4, 0.2, 1.0],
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
        }],
        vec![
            SpawnInstance {
                template_id: 0,
                t_birth: 0.0,
                t_origin: None,
                position_offset: Vec3::new(0.0, 2.0, 0.0),
                yaw_rad: 0.0,
                pitch_rad: 0.0,
                collision_group: 1,
                collision_mask: 2,
            },
            SpawnInstance {
                template_id: 0,
                t_birth: 0.0,
                t_origin: None,
                position_offset: Vec3::new(0.0, 5.0, 0.0),
                yaw_rad: 0.0,
                pitch_rad: 0.0,
                collision_group: 1,
                collision_mask: 2,
            },
        ],
    );
    program.encode().expect("encode")
}

#[test]
fn replay_log_reproduces_bit_exact_world_and_environment_state() {
    let kir_bytes = sample_kir_bytes();

    // Live run: load .kir and apply + record host events.
    let mut live_world = SimulationWorld::new();
    let live_units = live_world.load_kir_program(&kir_bytes).expect("load live");
    let mut live_env = VoxelEnvironmentSnapshot::new(8, 4);
    let mut log = ReplayLog::new();

    // t = 1.0: place a voxel wall at (10, 5, 0).
    log.apply_and_record(
        HostEvent::voxel_patch(
            1.0,
            vec![VoxelDelta {
                x: 10,
                y: 5,
                z: 0,
                solid: true,
            }],
        ),
        &mut live_world,
        &mut live_env,
    )
    .expect("voxel batch");

    // t = 1.5: split unit 0 onto a reflected trajectory.
    log.apply_and_record(
        HostEvent::transition_unit(
            1.5,
            live_units[0],
            TrajectoryPrimitive::linear(
                Vec3::new(6.0, 2.0, 0.0),
                Vec3::new(-4.0, 1.0, 0.0),
            )
            .expect("split traj"),
            SegmentHeader {
                bounce_count: 1,
                trigger_generation: 1,
                bounding_radius: 0.25,
                appearance: AppearanceProgram::solid([0.2, 0.9, 1.0, 1.0], 2.0, 2),
            },
        ),
        &mut live_world,
        &mut live_env,
    )
    .expect("split unit");

    // t = 3.0: kill unit 0.
    log.apply_and_record(
        HostEvent::kill_unit(3.0, live_units[0]),
        &mut live_world,
        &mut live_env,
    )
    .expect("kill unit");

    // Out-of-order event must be rejected atomically.
    let err = log
        .record(HostEvent::kill_unit(2.0, live_units[1]))
        .expect_err("must reject non-monotonic event");
    assert!(matches!(
        err,
        CoreError::NonMonotonicEventTime { prev, current } if prev == 3.0 && current == 2.0
    ));
    assert_eq!(log.len(), 3);

    // Deterministic replay into a brand-new world and environment snapshot.
    let mut replay_world = SimulationWorld::new();
    let replay_units = replay_world
        .load_kir_program(&kir_bytes)
        .expect("load replay");
    let mut replay_env = VoxelEnvironmentSnapshot::new(8, 4);
    let applied = log
        .replay_all(&mut replay_world, &mut replay_env)
        .expect("replay all");
    assert_eq!(applied, 3);

    // Verify exact world_epoch, RegionVersion, positions, and WallBarrier liveness at multiple times.
    assert_eq!(live_env.world_epoch(), replay_env.world_epoch());
    let wall_region = RegionCoord::from_voxel(10, 5, 0, 8);
    assert_eq!(
        live_env.region_version(wall_region),
        replay_env.region_version(wall_region)
    );

    let cfg = AdvancementConfig::new(128, 1e-4, 1e-4).expect("cfg");
    let mut live_barrier = WallBarrier::new();
    let mut replay_barrier = WallBarrier::new();

    for &t in &[0.5, 1.5, 2.25, 3.5, 1.5, 0.5] {
        for i in 0..live_units.len() {
            let live_alive = live_barrier
                .is_alive(&live_world, &live_env, live_units[i], t, &cfg)
                .expect("live alive");
            let replay_alive = replay_barrier
                .is_alive(&replay_world, &replay_env, replay_units[i], t, &cfg)
                .expect("replay alive");
            assert_eq!(live_alive, replay_alive, "liveness mismatch unit {i} at t={t}");

            let live_pos = live_world.eval_position_at(live_units[i], t).expect("live pos");
            let replay_pos = replay_world
                .eval_position_at(replay_units[i], t)
                .expect("replay pos");
            assert_eq!(live_pos, replay_pos, "position mismatch unit {i} at t={t}");
        }
    }
}

#[test]
fn columnar_zero_pool_duplication_and_trigger_replay() {
    use kiseki_core::{
        AnalyticEnvironmentSnapshot, AnalyticSolid, AnalyticSolidOp, EntitySnapshot, TriggerRule,
    };

    let sdf = SdfNode::Primitive(SdfPrimitive::Sphere {
        center: Vec3::ZERO,
        radius: 0.25,
    })
    .validate()
    .expect("valid sdf");

    // Template 0: WallReflect bullet flying +X toward an analytical wall at x = 5.0
    // Template 1: Homing bullet re-aiming at t = 0.5s toward "player" at (0, 10, 0)
    let program = KirProgram::new(
        vec![
            CurveTemplate {
                trajectory: TrajectoryPrimitive::linear(Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0))
                    .expect("linear"),
                sdf: sdf.clone(),
                bounding_radius: 0.25,
                lifetime: 5.0,
                color_rgba: [1.0, 0.5, 0.2, 1.0],
                emissive: 1.5,
                atlas_id: 0,
                asset_symbol: None,
                attach_mode: kiseki_ir::AttachMode::Default,
                anchor_symbol: None,
                triggers: vec![TriggerRule::WallReflect {
                    restitution: 1.0,
                    max_bounces: 2,
                }],
                color_cycle: None,
            envelope: None,
                hit_policy: kiseki_ir::HitPolicy::default(),
            wall_policy: kiseki_ir::WallPolicy::default(),
            scale: kiseki_ir::ScaleSpec::IDENTITY,
            spin_rad: 0.0,
            shot_name: None,
            },
            CurveTemplate {
                trajectory: TrajectoryPrimitive::linear(Vec3::ZERO, Vec3::new(0.0, 0.0, 4.0))
                    .expect("linear"),
                sdf,
                bounding_radius: 0.25,
                lifetime: 5.0,
                color_rgba: [0.2, 0.8, 1.0, 1.0],
                emissive: 1.5,
                atlas_id: 0,
                asset_symbol: None,
                attach_mode: kiseki_ir::AttachMode::Default,
                anchor_symbol: None,
                triggers: vec![TriggerRule::Homing {
                    at_local_t: 0.5,
                    target_tag: "player".to_owned(),
                    speed: 10.0,
                }],
                color_cycle: None,
            envelope: None,
                hit_policy: kiseki_ir::HitPolicy::default(),
            wall_policy: kiseki_ir::WallPolicy::default(),
            scale: kiseki_ir::ScaleSpec::IDENTITY,
            spin_rad: 0.0,
            shot_name: None,
            },
        ],
        vec![
            SpawnInstance {
                template_id: 0,
                t_birth: 0.0,
                t_origin: None,
                position_offset: Vec3::ZERO,
                yaw_rad: 0.0,
                pitch_rad: 0.0,
                collision_group: 1,
                collision_mask: 2,
            },
            SpawnInstance {
                template_id: 1,
                t_birth: 0.0,
                t_origin: None,
                position_offset: Vec3::ZERO,
                yaw_rad: 0.0,
                pitch_rad: 0.0,
                collision_group: 1,
                collision_mask: 2,
            },
        ],
    );
    let kir_bytes = program.encode().expect("encode triggers");

    let mut live_world = SimulationWorld::new();
    let units = live_world
        .load_kir_program(&kir_bytes)
        .expect("load triggers");

    // Audit Item 1: unanchored single-segment units occupy ZERO slots in SegmentPool!
    assert!(
        live_world.segments().is_empty(),
        "unanchored units must not duplicate into SegmentPool"
    );

    // Wall plane at x = 5.0 (normal = -X, offset = -5.0 so sdf = -x + 5.0 >= 0 for x <= 5.0).
    let mut env = AnalyticEnvironmentSnapshot::new(8, 4);
    env.apply_ops(&[AnalyticSolidOp::Upsert {
        id: 1,
        solid: AnalyticSolid::Plane {
            normal: Vec3::new(-1.0, 0.0, 0.0),
            offset: -5.0,
        },
    }]);

    let mut log = ReplayLog::new();
    log.apply_and_record(
        HostEvent::entity_snapshot(
            0.25,
            EntitySnapshot::new("player", Vec3::new(0.0, 10.0, 2.0), Vec3::ZERO),
        ),
        &mut live_world,
        &mut env,
    )
    .expect("record player snapshot");

    let cfg = AdvancementConfig::new(128, 1e-4, 1e-4).expect("cfg");
    let mut barrier = WallBarrier::new();
    let fired = live_world
        .evaluate_triggers_up_to(&mut env, &mut barrier, &cfg, 1.5, &mut log)
        .expect("evaluate triggers");
    assert_eq!(fired, 2, "expected 1 WallReflect + 1 Homing split");

    // At t = 1.0:
    // - Unit 0 bounced off x = 5.0 around t = 0.475s with vx = -10, so it is now moving back (< 4.5)
    let p0 = live_world.eval_position_at(units[0], 1.0).expect("p0").expect("alive");
    assert!(p0.x < 1.0, "reflected unit should travel back toward -X, got {p0:?}");

    // - Unit 1 re-aimed at t = 0.5s from (0, 0, 2) straight up (+Y) toward (0, 10, 2) at speed 10 => y ~= 5.0
    let p1 = live_world.eval_position_at(units[1], 1.0).expect("p1").expect("alive");
    assert!((p1.y - 5.0).abs() < 1e-3 && (p1.z - 2.0).abs() < 1e-3, "homing unit got {p1:?}");

    // Replaying the recorded ReplayLog on a fresh world reproduces bit-identical positions!
    let mut replay_world = SimulationWorld::new();
    let replay_units = replay_world.load_kir_program(&kir_bytes).expect("replay load");
    let mut replay_env = env.clone();
    log.replay_all(&mut replay_world, &mut replay_env)
        .expect("replay all");

    for &t in &[0.2, 0.5, 1.0, 1.4] {
        assert_eq!(
            live_world.eval_position_at(units[0], t).expect("live 0"),
            replay_world.eval_position_at(replay_units[0], t).expect("replay 0")
        );
        assert_eq!(
            live_world.eval_position_at(units[1], t).expect("live 1"),
            replay_world.eval_position_at(replay_units[1], t).expect("replay 1")
        );
    }
}

#[test]
fn universal_entity_contacts_sphere_and_capsule_vs_box() {
    use kiseki_core::{
        AnalyticSolid, EntityVolume, SlidingSpatialHash, SpawnUnitSpec, query_entity_contacts,
    };
    use kiseki_ir::TimeInterval;

    let mut world = SimulationWorld::new();
    let u_sphere = world
        .spawn_unit(SpawnUnitSpec {
            t_birth: 0.0,
            t_raw_death: 5.0,
            trajectory: TrajectoryPrimitive::linear(Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0))
                .expect("linear"),
            header: SegmentHeader {
                bounce_count: 0,
                trigger_generation: 0,
                bounding_radius: 0.25,
                appearance: AppearanceProgram::solid([1.0, 1.0, 1.0, 1.0], 1.0, 0),
            },
            anchor: None,
            collision_group: 1,
            collision_mask: 2,
            cold_payload: Default::default(),
        })
        .expect("spawn sphere");

    let u_laser = world
        .spawn_unit(SpawnUnitSpec {
            t_birth: 0.0,
            t_raw_death: 5.0,
            trajectory: TrajectoryPrimitive::static_at(Vec3::new(0.0, 0.0, 5.0)).expect("static"),
            header: SegmentHeader {
                bounce_count: 0,
                trigger_generation: 0,
                bounding_radius: 4.4,
                appearance: AppearanceProgram::solid([1.0, 1.0, 1.0, 1.0], 2.0, 0)
                    .with_capsule_extent([4.0, 0.0, 0.0], 0.4),
            },
            anchor: None,
            collision_group: 1,
            collision_mask: 2,
            cold_payload: Default::default(),
        })
        .expect("spawn laser");

    let mut spatial = SlidingSpatialHash::new(&[2.0, 8.0]).expect("spatial");
    spatial.rebuild_window(&world, 0.0, 1.0).expect("sync");

    let entities = vec![
        // MC-style mob AABB at x = 5.0 (sphere hits at t ~= 0.425s)
        EntityVolume {
            entity_id: 101,
            tag_bits: 0b01,
            collision_group: 2,
            collision_mask: 1,
            position: Vec3::new(5.0, 0.0, 0.0),
            velocity: Vec3::ZERO,
            shape: AnalyticSolid::Box {
                min: Vec3::new(-0.5, -1.0, -0.5),
                max: Vec3::new(0.5, 1.0, 0.5),
            },
        },
        // Mob intersecting the 3D capsule laser at (2.0, 0.0, 5.0)
        EntityVolume {
            entity_id: 202,
            tag_bits: 0b10,
            collision_group: 2,
            collision_mask: 1,
            position: Vec3::new(2.0, 0.0, 5.0),
            velocity: Vec3::ZERO,
            shape: AnalyticSolid::Sphere {
                center: Vec3::ZERO,
                radius: 0.5,
            },
        },
    ];

    let cfg = AdvancementConfig::new(64, 1e-4, 1e-4).expect("cfg");
    let hits = query_entity_contacts(
        &world,
        &spatial,
        &entities,
        TimeInterval::new(0.0, 1.0).expect("win"),
        &cfg,
    )
    .expect("query contacts");

    assert_eq!(hits.len(), 2);
    assert!(hits.iter().any(|h| h.unit == u_laser && h.entity_id == 202));
    assert!(
        hits.iter()
            .any(|h| h.unit == u_sphere && h.entity_id == 101 && (h.t_hit - 0.425).abs() < 0.02)
    );
}
