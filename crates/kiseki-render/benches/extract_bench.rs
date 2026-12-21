//! 10,000-unit render extraction and zero-copy `ExportBatch` projection benchmarks.

use std::hint::black_box;

use criterion::{Criterion, Throughput};
use kiseki_core::{
    AppearanceProgram, ColdPayload, SegmentHeader, SimulationWorld, SpawnUnitSpec,
    TrajectoryPrimitive, Vec3,
};
use kiseki_render::{
    CameraSnapshot, ExportBatch, KisekiEngine, LodThresholds, ParallelExtractScratch,
};

fn build_10k_danmaku_world() -> SimulationWorld {
    let mut world = SimulationWorld::new();
    let appearance = AppearanceProgram {
        base_color: [0.95, 0.35, 0.25, 1.0],
        color_rate: [-0.04, 0.02, 0.03, 0.0],
        base_emissive: 1.4,
        emissive_per_bounce: 0.2,
        dissolve_start: 8.0,
        dissolve_duration: 2.0,
        atlas_id: 1,
        base_params: [0.0, 0.0, 0.5, 1.0],
        shape_extent: [0.0; 4],
        color_cycle: None,
        envelope: None,
        envelope_lifetime: f64::INFINITY,
    };

    for i in 0..10_000usize {
        let angle = (i as f64) * 0.006283185307179587;
        let (sin_a, cos_a) = angle.sin_cos();
        let ring = (i / 100) as f64;
        let origin = Vec3::new(cos_a * 2.0, (ring - 50.0) * 0.15, sin_a * 2.0);
        let trajectory = if i % 2 == 0 {
            TrajectoryPrimitive::linear(origin, Vec3::new(cos_a * 8.0, 0.2, sin_a * 8.0))
                .expect("linear")
        } else {
            TrajectoryPrimitive::constant_acceleration(
                origin,
                Vec3::new(cos_a * 6.0, 1.2, sin_a * 6.0),
                Vec3::new(0.0, -0.8, 0.0),
            )
            .expect("accel")
        };

        world
            .spawn_unit(SpawnUnitSpec {
                t_birth: 0.0,
                t_raw_death: 12.0,
                trajectory,
                header: SegmentHeader {
                    bounce_count: (i % 3) as u32,
                    trigger_generation: 0,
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
            .expect("spawn");
    }

    world
}

fn bench_extract_10k_units(c: &mut Criterion) {
    let world = build_10k_danmaku_world();
    let engine = KisekiEngine::new();
    let camera = CameraSnapshot::looking_neg_z(
        Vec3::new(0.0, 0.0, 45.0),
        0.1,
        200.0,
        60.0f64.to_radians(),
        16.0 / 9.0,
    );
    let lod = LodThresholds {
        high_max_dist: 25.0,
        medium_max_dist: 75.0,
        low_max_dist: 180.0,
    };

    let mut group = c.benchmark_group("render_extract_10k_units");
    group.throughput(Throughput::Elements(10_000));

    group.bench_function("extract_semantic_frame", |b| {
        b.iter(|| {
            let frame = engine
                .extract_semantic_frame(&world, &camera, &lod, black_box(2.5))
                .expect("extract semantic");
            black_box(frame.instances.len())
        });
    });

    group.bench_function("extract_export_batch_zero_copy", |b| {
        b.iter(|| {
            let batch = engine
                .extract_export_batch(&world, &camera, &lod, black_box(2.5))
                .expect("extract export");
            black_box(batch.as_bytes().len())
        });
    });

    group.bench_function("extract_export_batch_parallel_columnar", |b| {
        b.iter(|| {
            let batch = engine
                .extract_export_batch_parallel(&world, &camera, &lod, black_box(2.5))
                .expect("extract parallel");
            black_box(batch.as_bytes().len())
        });
    });

    group.finish();
}

fn bench_extract_1m_units(c: &mut Criterion) {
    let mut world = SimulationWorld::new();
    let app_a = AppearanceProgram::solid([0.95, 0.35, 0.25, 1.0], 1.4, 1);
    let app_b = AppearanceProgram::solid([0.2, 0.8, 1.0, 1.0], 1.8, 2);

    for i in 0..1_000_000usize {
        let angle = (i as f64) * 0.0006283185307179587;
        let (sin_a, cos_a) = angle.sin_cos();
        let ring = (i / 10_000) as f64;
        let origin = Vec3::new(cos_a * 2.0, (ring - 50.0) * 0.4, sin_a * 2.0);
        let trajectory = if i % 2 == 0 {
            TrajectoryPrimitive::linear(origin, Vec3::new(cos_a * 8.0, 0.1, sin_a * 8.0))
                .expect("linear")
        } else {
            TrajectoryPrimitive::constant_acceleration(
                origin,
                Vec3::new(cos_a * 6.0, 1.0, sin_a * 6.0),
                Vec3::new(0.0, -0.5, 0.0),
            )
            .expect("accel")
        };

        world
            .spawn_unit(SpawnUnitSpec {
                t_birth: 0.0,
                t_raw_death: 12.0,
                trajectory,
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

    let engine = KisekiEngine::new();
    let camera = CameraSnapshot::looking_neg_z(
        Vec3::new(0.0, 0.0, 45.0),
        0.1,
        200.0,
        60.0f64.to_radians(),
        16.0 / 9.0,
    );
    let lod = LodThresholds {
        high_max_dist: 25.0,
        medium_max_dist: 75.0,
        low_max_dist: 180.0,
    };

    let mut group = c.benchmark_group("render_extract_1m_units");
    group.sample_size(10);
    group.throughput(Throughput::Elements(1_000_000));

    group.bench_function("extract_chunked_parallel_1m_zero_copy", |b| {
        let mut scratch = ParallelExtractScratch::new();
        b.iter(|| {
            engine
                .extract_chunked_parallel_into(
                    &world,
                    &camera,
                    &lod,
                    black_box(2.5),
                    &mut scratch,
                )
                .expect("extract chunked 1m");
            let total_bytes: usize = scratch.chunk_bytes().map(|s| s.len()).sum();
            black_box(total_bytes)
        });
    });

    group.bench_function("extract_flat_parallel_1m_reused_scratch", |b| {
        let mut scratch = ParallelExtractScratch::new();
        let mut batch = ExportBatch::default();
        b.iter(|| {
            engine
                .extract_export_batch_parallel_with_scratch(
                    &world,
                    &camera,
                    &lod,
                    black_box(2.5),
                    &mut scratch,
                    &mut batch,
                )
                .expect("extract flat 1m");
            black_box(batch.as_bytes().len())
        });
    });

    // Pure parallel 1M columnar position evaluation (no 64 MB GPU buffer copy).
    group.bench_function("core_par_eval_1m_positions_only", |b| {
        b.iter(|| {
            let sums = world
                .par_map_chunks(black_box(2.5), |chunk, ctx, scratch| {
                    let mut sum = 0.0f64;
                    chunk.for_each_alive(ctx, scratch, |s| {
                        sum += s.world_position.x;
                    });
                    sum
                })
                .expect("par eval 1m");
            let total: f64 = sums.into_iter().sum();
            black_box(total)
        });
    });

    group.finish();
}

fn main() {
    let mut criterion = Criterion::default().configure_from_args();
    bench_extract_10k_units(&mut criterion);
    bench_extract_1m_units(&mut criterion);
    criterion.final_summary();
}
