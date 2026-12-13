//! Large-arena chunk-indexed voxel SDF parity and latency smoke tests.

use std::time::Instant;

use kiseki_core::{
    AdvancementConfig, AppearanceProgram, ColdPayload, EnvironmentField, RegionCoord,
    SegmentHeader, SimulationWorld, SpawnUnitSpec, TrajectoryPrimitive, Vec3, VoxelDelta,
    VoxelEnvironmentSnapshot, WallBarrier, sweep_environment,
};
use kiseki_ir::TimeInterval;

fn brute_force_sdf(voxels: &[(i32, i32, i32)], point: Vec3) -> f64 {
    let mut best = f64::INFINITY;
    for &(vx, vy, vz) in voxels {
        let cx = f64::from(vx) + 0.5;
        let cy = f64::from(vy) + 0.5;
        let cz = f64::from(vz) + 0.5;
        let qx = (point.x - cx).abs() - 0.5;
        let qy = (point.y - cy).abs() - 0.5;
        let qz = (point.z - cz).abs() - 0.5;
        let ox = qx.max(0.0);
        let oy = qy.max(0.0);
        let oz = qz.max(0.0);
        let d = (ox * ox + oy * oy + oz * oz).sqrt() + qx.max(qy).max(qz).min(0.0);
        if d < best {
            best = d;
        }
    }
    best
}

fn build_large_arena() -> (VoxelEnvironmentSnapshot, Vec<(i32, i32, i32)>) {
    let mut env = VoxelEnvironmentSnapshot::new(8, 4);
    let mut deltas = Vec::with_capacity(12_000);
    let mut coords = Vec::with_capacity(12_000);

    // 64x64 floor (y=0) and ceiling (y=24): 8,192 voxels.
    for x in -32..32 {
        for z in -32..32 {
            for y in [0, 24] {
                deltas.push(VoxelDelta {
                    x,
                    y,
                    z,
                    solid: true,
                });
                coords.push((x, y, z));
            }
        }
    }

    // Perimeter walls (y=1..13) on x=-32, x=31, z=-32, z=31: ~3,000 voxels -> >11,000 total.
    for y in 1..13 {
        for i in -32..32 {
            for &(x, z) in &[(i, -32), (i, 31), (-32, i), (31, i)] {
                deltas.push(VoxelDelta {
                    x,
                    y,
                    z,
                    solid: true,
                });
            }
        }
    }

    let epoch = env.apply_delta_batch(&deltas);
    assert_eq!(epoch, 1, "single batch must increment world_epoch once");
    assert!(env.solid_count() > 10_000, "arena must exceed 10,000 voxels");

    // Deduplicate coords for exact brute-force reference.
    coords.clear();
    for d in &deltas {
        if env.is_solid_voxel(d.x, d.y, d.z) {
            coords.push((d.x, d.y, d.z));
        }
    }
    coords.sort_unstable();
    coords.dedup();
    assert_eq!(coords.len(), env.solid_count());

    (env, coords)
}

#[test]
fn chunk_indexed_sdf_matches_brute_force_and_is_sub_millisecond() {
    let (mut env, solid_coords) = build_large_arena();

    // Sample points across inside-solid, near-wall, mid-arena, negative-coord, and far-field regimes.
    let sample_points = [
        Vec3::new(0.25, 0.5, -0.75),     // inside floor voxel
        Vec3::new(0.0, 1.0, 0.0),        // on floor boundary
        Vec3::new(5.3, 3.7, -8.2),       // near floor
        Vec3::new(30.4, 6.2, 12.1),      // near +X wall
        Vec3::new(-30.9, 11.8, -30.5),   // near negative corner
        Vec3::new(0.0, 12.0, 0.0),       // mid-arena open air
        Vec3::new(50.0, 10.0, 50.0),     // far outside arena
        Vec3::new(-60.5, -15.2, 42.3),   // far negative outside
    ];

    for &pt in &sample_points {
        let fast_d = env.signed_distance(pt);
        let exact_d = brute_force_sdf(&solid_coords, pt);
        assert!(
            (fast_d - exact_d).abs() < 1e-12,
            "SDF parity mismatch at {pt:?}: fast={fast_d}, exact={exact_d}"
        );
    }

    // Measure local query latency over 1,000 queries near terrain.
    let start = Instant::now();
    let mut checksum = 0.0;
    for i in 0..1_000 {
        let x = -28.0 + (i % 56) as f64;
        let z = -28.0 + ((i / 56) % 56) as f64;
        checksum += env.signed_distance(Vec3::new(x, 2.5, z));
    }
    let elapsed = start.elapsed();
    assert!(checksum.is_finite());
    let avg_us = elapsed.as_secs_f64() * 1e6 / 1_000.0;
    assert!(
        avg_us < 1_000.0,
        "average local SDF query exceeded 1ms budget: {avg_us:.2}us"
    );

    // Removal parity: carve a hole in the floor and verify bucket cleanup + exact parity.
    let epoch2 = env.apply_delta_batch(&[VoxelDelta {
        x: 0,
        y: 0,
        z: 0,
        solid: false,
    }]);
    assert_eq!(epoch2, 2);
    assert!(!env.is_solid_voxel(0, 0, 0));
    let hole_center = Vec3::new(0.5, 0.5, 0.5);
    let remaining: Vec<_> = solid_coords
        .into_iter()
        .filter(|&c| c != (0, 0, 0))
        .collect();
    let fast_after = env.signed_distance(hole_center);
    let exact_after = brute_force_sdf(&remaining, hole_center);
    assert!(
        (fast_after - exact_after).abs() < 1e-12,
        "post-removal parity mismatch: fast={fast_after}, exact={exact_after}"
    );
}

#[test]
fn large_arena_sweep_and_wall_barrier_localized_invalidation() {
    let (mut env, _coords) = build_large_arena();

    // Projectile starts at (0, 5, 0) moving +X at 10 u/s toward wall at x = 31.
    let traj = TrajectoryPrimitive::linear(Vec3::new(0.0, 5.0, 0.0), Vec3::new(10.0, 0.0, 0.0))
        .expect("linear");
    let radius = 0.25;
    let interval = TimeInterval::new(0.0, 5.0).expect("interval");
    let cfg = AdvancementConfig::new(128, 1e-4, 1e-4).expect("valid cfg");
    let hit = sweep_environment(&env, &traj, interval, radius, &cfg)
        .expect("sweep")
        .expect("must hit +X wall");
    // Expected hit at x = 31.0 - 0.25 = 30.75 => t = 3.075.
    assert!(
        (hit.t_hit - 3.075).abs() < 1e-3,
        "expected wall hit near t=3.075, got {}",
        hit.t_hit
    );

    let mut world = SimulationWorld::new();
    let unit = world
        .spawn_unit(SpawnUnitSpec {
            t_birth: 0.0,
            t_raw_death: 5.0,
            trajectory: traj,
            header: SegmentHeader {
                bounce_count: 0,
                trigger_generation: 0,
                bounding_radius: radius,
                appearance: AppearanceProgram::solid([1.0, 1.0, 1.0, 1.0], 1.0, 0),
            },
            anchor: None,
            collision_group: 1,
            collision_mask: 1,
            cold_payload: ColdPayload::default(),
        })
        .expect("spawn");

    let mut barrier = WallBarrier::new();

    let hit_1 = barrier
        .resolve_wall_hit(&world, &env, unit, 0.0, 5.0, &cfg)
        .expect("resolve 1")
        .expect("must hit wall");
    assert!((hit_1.t_hit - 3.075).abs() < 1e-3);
    assert_eq!(barrier.recompute_count(), 1);
    assert_eq!(barrier.stamp_forward_count(), 0);

    // Edit a far-away region (z = -31, y = 5, x = -30): must NOT recompute `t_wall`, only stamp-forward.
    let far_region = RegionCoord::from_voxel(-30, 5, -31, 8);
    let prev_far_ver = env.region_version(far_region);
    let new_epoch = env.apply_delta_batch(&[VoxelDelta {
        x: -30,
        y: 5,
        z: -31,
        solid: true,
    }]);
    assert_eq!(new_epoch, 2);
    assert_eq!(env.region_version(far_region).0, prev_far_ver.0 + 1);

    let hit_2 = barrier
        .resolve_wall_hit(&world, &env, unit, 0.0, 5.0, &cfg)
        .expect("resolve 2")
        .expect("must still hit wall");
    assert_eq!(hit_1.t_hit.to_bits(), hit_2.t_hit.to_bits());
    assert_eq!(barrier.recompute_count(), 1, "far edit must not recompute");
    assert_eq!(
        barrier.stamp_forward_count(),
        1,
        "far edit must stamp-forward"
    );
}
