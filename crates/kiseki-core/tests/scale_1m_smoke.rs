//! 1,000,000-unit (1M) columnar chunking, `AppearanceTable` deduplication, and
//! lock-free `rayon` parallel evaluation smoke test.

use kiseki_core::{
    AppearanceProgram, COLUMN_CHUNK_CAPACITY, ColdPayload, SegmentHeader, SimulationWorld,
    SpawnUnitSpec, TrajectoryPrimitive, Vec3,
};

#[test]
fn one_million_units_columnar_dedup_and_parallel_eval_smoke() {
    const TOTAL_UNITS: usize = 1_000_000;
    let mut world = SimulationWorld::new();
    let app_a = AppearanceProgram::solid([1.0, 0.25, 0.35, 1.0], 1.5, 1);
    let app_b = AppearanceProgram::solid([0.2, 0.8, 1.0, 1.0], 1.8, 2);

    for i in 0..TOTAL_UNITS {
        let fi = (i % 1000) as f64;
        let traj = if i % 2 == 0 {
            TrajectoryPrimitive::linear(Vec3::new(fi * 0.01, 0.0, 0.0), Vec3::new(4.0, 0.1, 0.0))
                .expect("linear")
        } else {
            TrajectoryPrimitive::constant_acceleration(
                Vec3::new(0.0, 1.0, fi * 0.01),
                Vec3::new(2.0, 1.5, 0.0),
                Vec3::new(0.0, -1.0, 0.0),
            )
            .expect("accel")
        };

        world
            .spawn_unit(SpawnUnitSpec {
                t_birth: 0.0,
                t_raw_death: 10.0,
                trajectory: traj,
                header: SegmentHeader {
                    bounce_count: 0,
                    trigger_generation: 0,
                    bounding_radius: 0.2,
                    appearance: if i % 2 == 0 { app_a } else { app_b },
                },
                anchor: None,
                collision_group: 1,
                collision_mask: 2,
                cold_payload: ColdPayload::default(),
            })
            .expect("spawn");
    }

    // 1,000,000 units share just 2 deduplicated AppearanceProgram entries!
    assert_eq!(world.appearances().len(), 2);

    // 500,000 linear + 500,000 accel across 32,768-capacity chunks = 16 + 16 = 32 chunks.
    let expected_per_type = (TOTAL_UNITS / 2).div_ceil(COLUMN_CHUNK_CAPACITY);
    assert_eq!(world.columns().chunk_count(), expected_per_type * 2);

    // Lock-free parallel evaluation across all 32 chunks must evaluate all 1,000,000 alive units.
    let counts = world
        .par_map_chunks(2.5, |chunk, ctx, scratch| {
            let mut local_alive = 0usize;
            chunk.for_each_alive(ctx, scratch, |sample| {
                if sample.world_position.x.is_finite() {
                    local_alive += 1;
                }
            });
            local_alive
        })
        .expect("par_map_chunks");

    let total_alive: usize = counts.into_iter().sum();
    assert_eq!(total_alive, TOTAL_UNITS);
}
