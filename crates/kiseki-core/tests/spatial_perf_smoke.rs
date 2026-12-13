//! Multi-scale spatial hash zero-allocation parity and local-density scaling smoke tests.

use std::time::Instant;

use kiseki_core::{
    AdvancementConfig, AppearanceProgram, ColdPayload, SegmentHeader, SimulationWorld,
    SlidingSpatialHash, SpatialQueryScratch, SpawnUnitSpec, TrajectoryPrimitive, Vec3,
    resolve_pair_interactions,
};
use kiseki_ir::{Aabb3, TimeInterval};

fn build_uniform_density_world(unit_count: usize) -> (SimulationWorld, SlidingSpatialHash) {
    let mut world = SimulationWorld::new();
    let header = SegmentHeader {
        bounce_count: 0,
        trigger_generation: 0,
        bounding_radius: 0.25,
        appearance: AppearanceProgram::solid([0.5, 0.8, 1.0, 1.0], 1.0, 0),
    };

    let side = (unit_count as f64).sqrt().ceil() as usize;
    for i in 0..unit_count {
        let gx = (i % side) as f64 * 2.0;
        let gz = (i / side) as f64 * 2.0;
        let traj = TrajectoryPrimitive::linear(Vec3::new(gx, 0.0, gz), Vec3::new(0.25, 0.0, 0.25))
            .expect("linear");
        world
            .spawn_unit(SpawnUnitSpec {
                t_birth: 0.0,
                t_raw_death: 10.0,
                trajectory: traj,
                header,
                anchor: None,
                collision_group: 1,
                collision_mask: 2, // Bullets do not collide with each other.
                cold_payload: ColdPayload::default(),
            })
            .expect("spawn");
    }

    let mut spatial = SlidingSpatialHash::new(&[4.0, 16.0, 64.0]).expect("spatial");
    spatial
        .rebuild_window(&world, 0.0, 0.5)
        .expect("rebuild window");
    (world, spatial)
}

#[test]
fn query_aabb_into_matches_query_aabb_across_tiers_and_reuses_buffers() {
    let (_world, spatial) = build_uniform_density_world(1_000);
    let mut scratch = SpatialQueryScratch::with_unit_capacity(1_000);
    let mut out = Vec::with_capacity(32);

    let boxes = [
        Aabb3::new(Vec3::new(0.0, -1.0, 0.0), Vec3::new(5.0, 1.0, 5.0)).expect("box 0"),
        Aabb3::new(Vec3::new(10.0, -1.0, 10.0), Vec3::new(18.0, 1.0, 18.0)).expect("box 1"),
        Aabb3::new(Vec3::new(200.0, -1.0, 200.0), Vec3::new(210.0, 1.0, 210.0)).expect("box 2"),
    ];

    // Warm up and verify exact parity across repeated calls.
    for _ in 0..5 {
        for &query_box in &boxes {
            let expected = spatial.query_aabb(query_box);
            spatial.query_aabb_into(query_box, &mut scratch, &mut out);
            assert_eq!(out, expected);
        }
    }
}

#[test]
fn local_density_query_scales_with_local_k_not_global_n() {
    let (_world_1k, spatial_1k) = build_uniform_density_world(1_000);
    let (mut world_10k, mut spatial_10k) = build_uniform_density_world(10_000);

    let local_box =
        Aabb3::new(Vec3::new(4.0, -1.0, 4.0), Vec3::new(8.0, 1.0, 8.0)).expect("local box");

    let mut scratch_1k = SpatialQueryScratch::with_unit_capacity(1_000);
    let mut out_1k = Vec::with_capacity(64);
    spatial_1k.query_aabb_into(local_box, &mut scratch_1k, &mut out_1k);

    let mut scratch_10k = SpatialQueryScratch::with_unit_capacity(10_000);
    let mut out_10k = Vec::with_capacity(64);
    spatial_10k.query_aabb_into(local_box, &mut scratch_10k, &mut out_10k);

    // Local cell density is identical between 1,000-unit and 10,000-unit worlds.
    assert_eq!(
        out_1k.len(),
        out_10k.len(),
        "local candidate count must depend on local density k, not global N"
    );
    assert!(!out_10k.is_empty());

    // 1,000 repeated local queries in the 10k world must be well under 1ms per query.
    let start = Instant::now();
    let mut total_hits = 0usize;
    for _ in 0..1_000 {
        spatial_10k.query_aabb_into(local_box, &mut scratch_10k, &mut out_10k);
        total_hits += out_10k.len();
    }
    let elapsed = start.elapsed();
    assert_eq!(total_hits, out_1k.len() * 1_000);
    let avg_us = elapsed.as_secs_f64() * 1e6 / 1_000.0;
    assert!(
        avg_us < 1_000.0,
        "local broad-phase query exceeded 1ms budget: {avg_us:.2}us"
    );

    // Add a player target in group 2 / mask 1 right at (4.0, 0.0, 4.0) and verify
    // resolve_pair_interactions finds the contact cleanly without O(N^2) blowup.
    let player = world_10k
        .spawn_unit(SpawnUnitSpec {
            t_birth: 0.0,
            t_raw_death: 10.0,
            trajectory: TrajectoryPrimitive::static_at(Vec3::new(4.0, 0.0, 4.0)).expect("static"),
            header: SegmentHeader {
                bounce_count: 0,
                trigger_generation: 0,
                bounding_radius: 0.3,
                appearance: AppearanceProgram::solid([1.0, 0.2, 0.2, 1.0], 1.0, 0),
            },
            anchor: None,
            collision_group: 2,
            collision_mask: 1,
            cold_payload: ColdPayload::default(),
        })
        .expect("spawn player");
    spatial_10k
        .rebuild_window(&world_10k, 0.0, 0.5)
        .expect("rebuild with player");

    let cfg = AdvancementConfig::new(64, 1e-4, 1e-4).expect("cfg");
    let contacts = resolve_pair_interactions(
        &world_10k,
        &spatial_10k,
        TimeInterval::new(0.0, 0.5).expect("window"),
        &cfg,
    )
    .expect("resolve interactions");
    assert!(
        contacts
            .iter()
            .any(|c| c.unit_a == player || c.unit_b == player),
        "player must register contact with overlapping bullet"
    );
}
