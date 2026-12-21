//! Microbenchmarks for the `kiseki-core` simulation and evaluation kernel.

use std::hint::black_box;

use criterion::{BenchmarkId, Criterion, Throughput};
use kiseki_core::{
    AdvancementConfig, AnchorTable, AppearanceProgram, ColdPayload, EnvironmentField,
    SegmentHeader, SequentialCursor, SimulationWorld, SlidingSpatialHash, SpatialQueryScratch,
    SpawnUnitSpec, TrajectoryPrimitive, UnitId, Vec3, VoxelDelta, VoxelEnvironmentSnapshot,
    eval_appearance, sweep_environment,
};
use kiseki_ir::{Aabb3, MAX_ANCHOR_DEPTH, TimeInterval};

fn build_split_world(segment_count: usize) -> (SimulationWorld, UnitId) {
    let mut world = SimulationWorld::new();
    let base_header = SegmentHeader {
        bounce_count: 0,
        trigger_generation: 0,
        bounding_radius: 0.25,
        appearance: AppearanceProgram::solid([1.0, 0.5, 0.2, 1.0], 1.2, 1),
    };
    let unit = world
        .spawn_unit(SpawnUnitSpec {
            t_birth: 0.0,
            t_raw_death: (segment_count as f64) + 1.0,
            trajectory: TrajectoryPrimitive::linear(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0))
                .expect("valid linear trajectory"),
            header: base_header,
            anchor: None,
            collision_group: 1,
            collision_mask: 1,
            cold_payload: ColdPayload::default(),
        })
        .expect("spawn unit");

    for idx in 1..segment_count {
        let t_split = idx as f64;
        let traj = TrajectoryPrimitive::linear(
            Vec3::new(t_split, 0.0, 0.0),
            Vec3::new(1.0, (idx % 3) as f64 * 0.1, 0.0),
        )
        .expect("valid split trajectory");
        let mut header = base_header;
        header.bounce_count = idx as u32;
        world
            .transition_unit(unit, t_split, traj, header)
            .expect("split unit");
    }

    (world, unit)
}

fn bench_segment_lookup(c: &mut Criterion) {
    let mut group = c.benchmark_group("segment_lookup");
    let query_steps: usize = 256;

    for &seg_count in &[1usize, 16, 256] {
        let (world, unit) = build_split_world(seg_count);
        let span = seg_count as f64;

        let monotonic_times: Vec<f64> = (0..query_steps)
            .map(|i| (i as f64 / query_steps as f64) * span)
            .collect();

        // Deterministic strided order to defeat sequential locality for random lookup.
        let random_times: Vec<f64> = (0..query_steps)
            .map(|i| {
                let perm = (i.wrapping_mul(97) + 13) % query_steps;
                (perm as f64 / query_steps as f64) * span
            })
            .collect();

        group.throughput(Throughput::Elements(query_steps as u64));

        group.bench_with_input(
            BenchmarkId::new("random_O_log_n", seg_count),
            &seg_count,
            |b, _| {
                b.iter(|| {
                    let mut checksum = 0u32;
                    for &t in &random_times {
                        if let Ok(Some(seg_id)) = world.locate_segment_random(unit, black_box(t)) {
                            checksum = checksum.wrapping_add(seg_id.0);
                        }
                    }
                    black_box(checksum)
                });
            },
        );

        group.bench_with_input(
            BenchmarkId::new("sequential_amortized_O_1", seg_count),
            &seg_count,
            |b, _| {
                b.iter(|| {
                    let mut cursor = SequentialCursor::new();
                    let mut checksum = 0u32;
                    for &t in &monotonic_times {
                        if let Ok(Some(seg_id)) =
                            world.locate_segment_sequential(unit, black_box(t), &mut cursor)
                        {
                            checksum = checksum.wrapping_add(seg_id.0);
                        }
                    }
                    black_box(checksum)
                });
            },
        );
    }

    group.finish();
}

fn bench_anchor_depth(c: &mut Criterion) {
    let mut group = c.benchmark_group("anchor_eval_world_offset");

    for &depth in &[0u16, 4, MAX_ANCHOR_DEPTH] {
        let mut table = AnchorTable::new();
        let mut parent = None;
        for level in 0..=depth {
            let traj = TrajectoryPrimitive::linear(
                Vec3::new(level as f64, 0.5, -0.25),
                Vec3::new(0.25, 0.1 * level as f64, -0.05),
            )
            .expect("valid anchor trajectory");
            parent = Some(table.insert(parent, 0.0, traj).expect("insert anchor"));
        }
        let leaf = parent.expect("leaf anchor");

        group.bench_with_input(BenchmarkId::from_parameter(depth), &depth, |b, _| {
            b.iter(|| {
                let offset = table
                    .eval_world_offset(leaf, black_box(3.25))
                    .expect("eval anchor");
                black_box(offset)
            });
        });
    }

    group.finish();
}

fn bench_hot_eval_10k(c: &mut Criterion) {
    let unit_count = 10_000usize;
    let mut world = SimulationWorld::new();
    let appearance = AppearanceProgram {
        base_color: [0.9, 0.4, 0.2, 1.0],
        color_rate: [-0.05, 0.02, 0.01, 0.0],
        base_emissive: 1.5,
        emissive_per_bounce: 0.25,
        dissolve_start: 8.0,
        dissolve_duration: 2.0,
        atlas_id: 2,
        base_params: [0.0, 0.0, 0.5, 1.0],
        shape_extent: [0.0; 4],
        color_cycle: None,
        envelope: None,
        envelope_lifetime: f64::INFINITY,
    };

    for i in 0..unit_count {
        let angle = (i as f64) * 0.006283185307179587;
        let (sin_a, cos_a) = angle.sin_cos();
        let trajectory = if i % 2 == 0 {
            TrajectoryPrimitive::linear(
                Vec3::new(cos_a * 2.0, 0.0, sin_a * 2.0),
                Vec3::new(cos_a * 8.0, 0.5, sin_a * 8.0),
            )
            .expect("linear trajectory")
        } else {
            TrajectoryPrimitive::constant_acceleration(
                Vec3::new(cos_a * 2.0, 1.0, sin_a * 2.0),
                Vec3::new(cos_a * 6.0, 2.0, sin_a * 6.0),
                Vec3::new(0.0, -1.5, 0.0),
            )
            .expect("accel trajectory")
        };

        world
            .spawn_unit(SpawnUnitSpec {
                t_birth: 0.0,
                t_raw_death: 12.0,
                trajectory,
                header: SegmentHeader {
                    bounce_count: (i % 4) as u32,
                    trigger_generation: (i % 2) as u32,
                    bounding_radius: 0.25,
                    appearance,
                },
                anchor: None,
                collision_group: 1,
                collision_mask: 2,
                cold_payload: ColdPayload {
                    slots: [i as u64, 0, 0, 0],
                },
            })
            .expect("spawn unit");
    }

    let mut group = c.benchmark_group("hot_eval_10k_units");
    group.throughput(Throughput::Elements(unit_count as u64));

    group.bench_function("position_and_appearance", |b| {
        b.iter(|| {
            let t = black_box(2.5);
            let mut acc = 0.0f64;
            for idx in 0..unit_count {
                let unit = UnitId(idx as u32);
                if let Ok(Some(seg_id)) = world.locate_segment_random(unit, t) {
                    let pos = world
                        .eval_segment_position(unit, seg_id, t)
                        .expect("eval position");
                    let app = world
                        .eval_segment_appearance(unit, seg_id, t)
                        .expect("eval appearance");
                    acc += pos.x + pos.y + pos.z + f64::from(app.emissive);
                }
            }
            black_box(acc)
        });
    });

    group.bench_function("batch_soa_position_and_appearance", |b| {
        b.iter(|| {
            let t = black_box(2.5);
            let mut acc = 0.0f64;
            world
                .for_each_alive_position(t, |sample| {
                    let app = eval_appearance(sample.segment, t - sample.segment.t_start);
                    acc += sample.world_position.x
                        + sample.world_position.y
                        + sample.world_position.z
                        + f64::from(app.emissive);
                })
                .expect("batch eval");
            black_box(acc)
        });
    });

    group.finish();
}

fn build_large_voxel_arena() -> VoxelEnvironmentSnapshot {
    let mut env = VoxelEnvironmentSnapshot::new(8, 8);
    let mut deltas = Vec::with_capacity(12_000);
    // Floor and ceiling slabs: 64x64 each = 8,192 solid voxels.
    for x in -32..32 {
        for z in -32..32 {
            deltas.push(VoxelDelta {
                x,
                y: 0,
                z,
                solid: true,
            });
            deltas.push(VoxelDelta {
                x,
                y: 24,
                z,
                solid: true,
            });
        }
    }
    // Perimeter walls: 4 walls * 64 * 12 = ~3,000 solid voxels -> >11,000 total.
    for y in 1..13 {
        for i in -32..32 {
            deltas.push(VoxelDelta {
                x: i,
                y,
                z: -32,
                solid: true,
            });
            deltas.push(VoxelDelta {
                x: i,
                y,
                z: 31,
                solid: true,
            });
            deltas.push(VoxelDelta {
                x: -32,
                y,
                z: i,
                solid: true,
            });
            deltas.push(VoxelDelta {
                x: 31,
                y,
                z: i,
                solid: true,
            });
        }
    }
    env.apply_delta_batch(&deltas);
    env
}

fn bench_voxel_sdf_large_arena(c: &mut Criterion) {
    let env = build_large_voxel_arena();
    let mut group = c.benchmark_group("voxel_large_arena_11k");

    let query_points = [
        Vec3::new(0.5, 2.5, 0.5),
        Vec3::new(28.2, 6.5, 28.4),
        Vec3::new(-15.3, 12.0, 10.7),
        Vec3::new(5.5, 0.5, 5.5), // inside floor voxel
    ];

    group.bench_function("signed_distance_local", |b| {
        b.iter(|| {
            let mut sum = 0.0f64;
            for &pt in &query_points {
                sum += env.signed_distance(black_box(pt));
            }
            black_box(sum)
        });
    });

    let traj = TrajectoryPrimitive::linear(Vec3::new(0.0, 5.0, 0.0), Vec3::new(15.0, 0.0, 0.0))
        .expect("linear");
    let interval = TimeInterval::new(0.0, 4.0).expect("interval");
    let config = AdvancementConfig::new(128, 1e-4, 1e-4).expect("valid config");

    group.bench_function("sweep_environment_to_wall", |b| {
        b.iter(|| {
            let hit = sweep_environment(
                &env,
                black_box(&traj),
                black_box(interval),
                black_box(0.25),
                &config,
            )
            .expect("sweep");
            black_box(hit)
        });
    });

    group.finish();
}

fn build_distributed_spatial_hash(unit_count: usize) -> SlidingSpatialHash {
    let mut world = SimulationWorld::new();
    let header = SegmentHeader {
        bounce_count: 0,
        trigger_generation: 0,
        bounding_radius: 0.25,
        appearance: AppearanceProgram::solid([1.0, 1.0, 1.0, 1.0], 1.0, 0),
    };

    // Place units on a uniform 2D grid with 2.0-unit spacing so local cell density stays constant
    // regardless of total N (1,000 vs 10,000).
    let side = (unit_count as f64).sqrt().ceil() as usize;
    for i in 0..unit_count {
        let gx = (i % side) as f64 * 2.0;
        let gz = (i / side) as f64 * 2.0;
        let traj = TrajectoryPrimitive::linear(Vec3::new(gx, 0.0, gz), Vec3::new(0.2, 0.0, 0.2))
            .expect("linear");
        world
            .spawn_unit(SpawnUnitSpec {
                t_birth: 0.0,
                t_raw_death: 10.0,
                trajectory: traj,
                header,
                anchor: None,
                collision_group: 1,
                collision_mask: 2,
                cold_payload: ColdPayload::default(),
            })
            .expect("spawn");
    }

    let mut spatial = SlidingSpatialHash::new(&[4.0, 16.0, 64.0]).expect("spatial hash");
    spatial
        .rebuild_window(&world, 0.0, 0.5)
        .expect("rebuild spatial window");
    spatial
}

fn bench_spatial_broad_phase(c: &mut Criterion) {
    let mut group = c.benchmark_group("spatial_broad_phase");
    let query_box = Aabb3::new(Vec3::new(4.0, -1.0, 4.0), Vec3::new(8.0, 1.0, 8.0)).expect("aabb");

    for &unit_count in &[1_000usize, 10_000] {
        let spatial = build_distributed_spatial_hash(unit_count);

        group.bench_with_input(
            BenchmarkId::new("query_aabb_alloc", unit_count),
            &unit_count,
            |b, _| {
                b.iter(|| {
                    let hits = spatial.query_aabb(black_box(query_box));
                    black_box(hits.len())
                });
            },
        );

        group.bench_with_input(
            BenchmarkId::new("query_aabb_into_zero_alloc", unit_count),
            &unit_count,
            |b, _| {
                let mut scratch = SpatialQueryScratch::with_unit_capacity(unit_count);
                let mut out = Vec::with_capacity(64);
                b.iter(|| {
                    spatial.query_aabb_into(black_box(query_box), &mut scratch, &mut out);
                    black_box(out.len())
                });
            },
        );
    }

    group.finish();
}

fn main() {
    let mut criterion = Criterion::default().configure_from_args();
    bench_segment_lookup(&mut criterion);
    bench_anchor_depth(&mut criterion);
    bench_hot_eval_10k(&mut criterion);
    bench_voxel_sdf_large_arena(&mut criterion);
    bench_spatial_broad_phase(&mut criterion);
    criterion.final_summary();
}
