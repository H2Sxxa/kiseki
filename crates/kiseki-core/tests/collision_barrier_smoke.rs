//! Phase 3 exit-gate smoke tests: zero-tunneling voxel bounce, stale `t_wall` rejection,
//! localized dirty-region invalidation, and sliding-window bitmask interaction.

use kiseki_core::{
    AdvancementConfig, AppearanceProgram, ColdPayload, EnvironmentField, RegionCoord,
    SegmentHeader, SimulationWorld, SlidingSpatialHash, SpawnUnitSpec, VoxelDelta,
    VoxelEnvironmentSnapshot, WallBarrier, resolve_pair_interactions, sweep_environment,
};
use kiseki_ir::{TimeInterval, TrajectoryPrimitive, Vec3};

fn default_header(radius: f64, bounce_count: u32) -> SegmentHeader {
    SegmentHeader {
        bounce_count,
        trigger_generation: bounce_count,
        bounding_radius: radius,
        appearance: AppearanceProgram::solid([1.0, 1.0, 1.0, 1.0], 1.0, 0),
    }
}

#[test]
fn zero_tunneling_high_speed_voxel_bounce() {
    let mut env = VoxelEnvironmentSnapshot::new(16, 4);
    // Single 1-voxel-thick wall at x = [10, 11], y = [0, 1], z = [0, 1].
    let epoch = env.apply_delta_batch(&[VoxelDelta {
        x: 10,
        y: 0,
        z: 0,
        solid: true,
    }]);
    assert_eq!(epoch, 1);

    let cfg = AdvancementConfig::new(128, 1e-4, 1e-4).expect("valid config");
    let mut world = SimulationWorld::new();

    // Very fast projectile (1000 units/sec) aimed straight at the 1-voxel wall.
    let speed = 1000.0;
    let radius = 0.2;
    let initial = TrajectoryPrimitive::linear(Vec3::new(0.5, 0.5, 0.5), Vec3::new(speed, 0.0, 0.0))
        .expect("valid linear traj");
    let unit = world
        .spawn_unit(SpawnUnitSpec {
            t_birth: 0.0,
            t_raw_death: 5.0,
            trajectory: initial,
            header: default_header(radius, 0),
            anchor: None,
            collision_group: 1,
            collision_mask: 0,
            cold_payload: ColdPayload::default(),
        })
        .expect("spawn unit");

    let hit = sweep_environment(&env, &initial, TimeInterval::new(0.0, 1.0).unwrap(), radius, &cfg)
        .expect("sweep ok")
        .expect("must not tunnel through 1-voxel wall");

    // Expected impact at x = 10.0 - 0.2 = 9.8 => t = (9.8 - 0.5) / 1000.0 = 0.0093.
    assert!((hit.t_hit - 0.0093).abs() < 1e-3, "hit.t_hit={}", hit.t_hit);
    assert!(hit.position.x <= 10.0, "must stay in front of wall");
    assert!(hit.normal.x < -0.9, "normal must oppose +X motion");

    // Reflect via Copy-on-Time-Split.
    let reflected = TrajectoryPrimitive::linear(hit.position, Vec3::new(-speed, 0.0, 0.0))
        .expect("valid reflected traj");
    world
        .transition_unit(unit, hit.t_hit, reflected, default_header(radius, 1))
        .expect("split bounce");

    let post_bounce_pos = world
        .eval_position_at(unit, hit.t_hit + 0.002)
        .expect("eval ok")
        .expect("unit alive");
    assert!(
        post_bounce_pos.x < hit.position.x,
        "post-bounce position must move back toward -X"
    );
}

#[test]
fn stale_t_wall_is_rejected_and_dirty_regions_invalidate_locally() {
    let mut env = VoxelEnvironmentSnapshot::new(16, 2);
    let cfg = AdvancementConfig::new(128, 1e-4, 1e-4).expect("valid config");
    let mut world = SimulationWorld::new();
    let mut barrier = WallBarrier::new();

    // Projectile A in region (0, 0, 0): flies from x=1 to x=11 over [0, 1].
    let unit_a = world
        .spawn_unit(SpawnUnitSpec {
            t_birth: 0.0,
            t_raw_death: 2.0,
            trajectory: TrajectoryPrimitive::linear(
                Vec3::new(1.0, 0.5, 0.5),
                Vec3::new(10.0, 0.0, 0.0),
            )
            .expect("traj A"),
            header: default_header(0.2, 0),
            anchor: None,
            collision_group: 1,
            collision_mask: 0,
            cold_payload: ColdPayload::default(),
        })
        .expect("spawn A");

    // Projectile B in distant region (10, 0, 0): flies from x=161 to x=171 over [0, 1].
    let unit_b = world
        .spawn_unit(SpawnUnitSpec {
            t_birth: 0.0,
            t_raw_death: 2.0,
            trajectory: TrajectoryPrimitive::linear(
                Vec3::new(161.0, 0.5, 0.5),
                Vec3::new(10.0, 0.0, 0.0),
            )
            .expect("traj B"),
            header: default_header(0.2, 0),
            anchor: None,
            collision_group: 1,
            collision_mask: 0,
            cold_payload: ColdPayload::default(),
        })
        .expect("spawn B");

    // Initial epoch 0: empty world => both alive at t = 1.0, 2 recomputations cached.
    assert!(barrier.is_alive(&world, &env, unit_a, 1.0, &cfg).unwrap());
    assert!(barrier.is_alive(&world, &env, unit_b, 1.0, &cfg).unwrap());
    assert_eq!(barrier.recompute_count(), 2);
    assert_eq!(barrier.stamp_forward_count(), 0);

    // Batch edit in Region(0, 0, 0): place a 2-voxel wall at x=5. world_epoch bumps ONCE.
    let epoch = env.apply_delta_batch(&[
        VoxelDelta {
            x: 5,
            y: 0,
            z: 0,
            solid: true,
        },
        VoxelDelta {
            x: 5,
            y: 1,
            z: 0,
            solid: true,
        },
    ]);
    assert_eq!(epoch, 1);
    assert_eq!(env.region_version(RegionCoord { x: 0, y: 0, z: 0 }).0, 1);
    assert_eq!(env.region_version(RegionCoord { x: 10, y: 0, z: 0 }).0, 0);

    // Stale t_wall for A must be rejected: A now dies before t = 1.0.
    assert!(!barrier.is_alive(&world, &env, unit_a, 1.0, &cfg).unwrap());
    // Distant B must NOT recompute — stamped forward to epoch 1!
    assert!(barrier.is_alive(&world, &env, unit_b, 1.0, &cfg).unwrap());
    assert_eq!(barrier.recompute_count(), 3);
    assert_eq!(barrier.stamp_forward_count(), 1);

    // Exceed dirty_rate_budget (2) in Region(0, 0, 0) to verify on-demand fallback.
    env.apply_delta_batch(&[VoxelDelta {
        x: 5,
        y: 0,
        z: 0,
        solid: false,
    }]);
    env.apply_delta_batch(&[VoxelDelta {
        x: 5,
        y: 0,
        z: 0,
        solid: true,
    }]);
    assert!(!barrier.is_alive(&world, &env, unit_a, 1.0, &cfg).unwrap());
    assert!(barrier.on_demand_fallback_count() >= 1);
}

#[test]
fn sliding_spatial_hash_and_bitmask_chronological_interactions() {
    let mut world = SimulationWorld::new();
    let cfg = AdvancementConfig::new(128, 1e-4, 1e-4).expect("valid config");

    // Group 1 (player bullets) interacts only with Group 2 (targets), NOT with Group 1.
    let bullet_fast = world
        .spawn_unit(SpawnUnitSpec {
            t_birth: 0.0,
            t_raw_death: 5.0,
            trajectory: TrajectoryPrimitive::linear(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(10.0, 0.0, 0.0),
            )
            .unwrap(),
            header: default_header(0.25, 0),
            anchor: None,
            collision_group: 0b01,
            collision_mask: 0b10,
            cold_payload: ColdPayload::default(),
        })
        .unwrap();

    // Same group as bullet_fast, overlapping path — must be ignored by bitmask.
    let _bullet_ally = world
        .spawn_unit(SpawnUnitSpec {
            t_birth: 0.0,
            t_raw_death: 5.0,
            trajectory: TrajectoryPrimitive::linear(
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(-10.0, 0.0, 0.0),
            )
            .unwrap(),
            header: default_header(0.25, 0),
            anchor: None,
            collision_group: 0b01,
            collision_mask: 0b10,
            cold_payload: ColdPayload::default(),
        })
        .unwrap();

    // Target 1 at x = 3.0 (hit first) and Target 2 at x = 7.0 (hit second).
    let target_near = world
        .spawn_unit(SpawnUnitSpec {
            t_birth: 0.0,
            t_raw_death: 5.0,
            trajectory: TrajectoryPrimitive::static_at(Vec3::new(3.0, 0.0, 0.0)).unwrap(),
            header: default_header(0.25, 0),
            anchor: None,
            collision_group: 0b10,
            collision_mask: 0b01,
            cold_payload: ColdPayload::default(),
        })
        .unwrap();

    let target_far = world
        .spawn_unit(SpawnUnitSpec {
            t_birth: 0.0,
            t_raw_death: 5.0,
            trajectory: TrajectoryPrimitive::static_at(Vec3::new(7.0, 0.0, 0.0)).unwrap(),
            header: default_header(0.25, 0),
            anchor: None,
            collision_group: 0b10,
            collision_mask: 0b01,
            cold_payload: ColdPayload::default(),
        })
        .unwrap();

    let mut spatial = SlidingSpatialHash::new(&[2.0, 8.0, 32.0]).expect("valid tiers");
    spatial
        .rebuild_window(&world, 0.0, 1.0)
        .expect("rebuild window");
    assert_eq!(spatial.len(), 4);

    let contacts =
        resolve_pair_interactions(&world, &spatial, TimeInterval::new(0.0, 1.0).unwrap(), &cfg)
            .expect("resolve contacts");

    // bullet_fast hits target_near (~0.25s) before target_far (~0.65s); bullet_ally never hits bullet_fast.
    let fast_hits: Vec<_> = contacts
        .iter()
        .filter(|c| c.unit_a == bullet_fast || c.unit_b == bullet_fast)
        .collect();
    assert_eq!(fast_hits.len(), 2);
    assert_eq!(fast_hits[0].unit_b, target_near);
    assert_eq!(fast_hits[1].unit_b, target_far);
    assert!(fast_hits[0].t_hit < fast_hits[1].t_hit);

    // Deterministic eviction removes entry cleanly.
    assert!(spatial.evict(bullet_fast));
    assert_eq!(spatial.len(), 3);
}
