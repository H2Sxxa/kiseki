//! Microbenchmarks for the `kiseki-core` simulation and evaluation kernel.

use std::hint::black_box;

use criterion::{BenchmarkId, Criterion, Throughput};
use kiseki_core::{
    AnchorTable, AppearanceProgram, ColdPayload, SegmentHeader, SequentialCursor, SimulationWorld,
    SpawnUnitSpec, TrajectoryPrimitive, UnitId, Vec3,
};
use kiseki_ir::MAX_ANCHOR_DEPTH;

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
            .split_unit(unit, t_split, traj, header)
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

    group.finish();
}

fn main() {
    let mut criterion = Criterion::default().configure_from_args();
    bench_segment_lookup(&mut criterion);
    bench_anchor_depth(&mut criterion);
    bench_hot_eval_10k(&mut criterion);
    criterion.final_summary();
}
