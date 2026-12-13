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
        }],
        vec![
            SpawnInstance {
                template_id: 0,
                t_birth: 0.0,
                t_origin: None,
                position_offset: Vec3::new(0.0, 2.0, 0.0),
                yaw_rad: 0.0,
                collision_group: 1,
                collision_mask: 2,
            },
            SpawnInstance {
                template_id: 0,
                t_birth: 0.0,
                t_origin: None,
                position_offset: Vec3::new(0.0, 5.0, 0.0),
                yaw_rad: 0.0,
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
        HostEvent::VoxelBatch {
            t: 1.0,
            deltas: vec![VoxelDelta {
                x: 10,
                y: 5,
                z: 0,
                solid: true,
            }],
        },
        &mut live_world,
        &mut live_env,
    )
    .expect("voxel batch");

    // t = 1.5: split unit 0 onto a reflected trajectory.
    log.apply_and_record(
        HostEvent::SplitUnit {
            t: 1.5,
            unit: live_units[0],
            next_trajectory: TrajectoryPrimitive::linear(
                Vec3::new(6.0, 2.0, 0.0),
                Vec3::new(-4.0, 1.0, 0.0),
            )
            .expect("split traj"),
            next_header: Box::new(SegmentHeader {
                bounce_count: 1,
                trigger_generation: 1,
                bounding_radius: 0.25,
                appearance: AppearanceProgram::solid([0.2, 0.9, 1.0, 1.0], 2.0, 2),
            }),
        },
        &mut live_world,
        &mut live_env,
    )
    .expect("split unit");

    // t = 3.0: kill unit 0.
    log.apply_and_record(
        HostEvent::KillUnit {
            t: 3.0,
            unit: live_units[0],
        },
        &mut live_world,
        &mut live_env,
    )
    .expect("kill unit");

    // Out-of-order event must be rejected atomically.
    let err = log
        .record(HostEvent::KillUnit {
            t: 2.0,
            unit: live_units[1],
        })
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
