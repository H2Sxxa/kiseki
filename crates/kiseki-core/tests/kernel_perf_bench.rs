//! Release-mode microbenchmarks for `kiseki-core` hot paths (run with `--release -- --nocapture`).

use std::time::Instant;

use kiseki_core::{
    AdvancementConfig, AppearanceProgram, ChunkEvalContext, ChunkPositionScratch, ColdPayload,
    CompositeEnvironmentSnapshot, ReplayLog, SegmentHeader, SimulationWorld, SlidingSpatialHash,
    SpatialQueryScratch, SpawnUnitSpec, TrajectoryPrimitive, Vec3, WallBarrier,
};
use kiseki_ir::{
    Aabb3, AttachMode, CurveTemplate, KirProgram, LifecycleAction, SdfNode, SdfPrimitive,
    SpawnInstance, TriggerPatch, TriggerRule,
};

#[test]
fn bench_kernel_hot_paths() {
    // 1. Trigger evaluation scaling: 800 units each reflecting off a plane wall + timed kill.
    {
        let sdf = SdfNode::Primitive(SdfPrimitive::sphere(Vec3::ZERO, 0.2).expect("sphere"))
            .validate()
            .expect("sdf");
        let templates = vec![CurveTemplate {
            trajectory: TrajectoryPrimitive::linear(Vec3::ZERO, Vec3::new(5.0, 0.0, 0.0))
                .expect("linear"),
            sdf,
            bounding_radius: 0.2,
            lifetime: 10.0,
            color_rgba: [1.0, 1.0, 1.0, 1.0],
            emissive: 1.0,
            atlas_id: 0,
            asset_symbol: None,
            attach_mode: AttachMode::Default,
            anchor_symbol: None,
            triggers: vec![
                TriggerRule::WallReflect {
                    restitution: 1.0,
                    max_bounces: 1,
                },
                TriggerRule::TimedPatch {
                    at_local_t: 2.5,
                    patch: TriggerPatch {
                        lifecycle: LifecycleAction::Kill,
                        ..Default::default()
                    },
                },
            ],
            color_cycle: None,
            envelope: None,
            hit_policy: kiseki_ir::HitPolicy::default(),
            wall_policy: kiseki_ir::WallPolicy::default(),
            scale: kiseki_ir::ScaleSpec::IDENTITY,
            spin_rad: 0.0,
            shot_name: None,
        }];
        let spawns: Vec<SpawnInstance> = (0..800)
            .map(|i| SpawnInstance {
                template_id: 0,
                t_birth: (i % 20) as f64 * 0.02,
                t_origin: None,
                position_offset: Vec3::new(0.0, (i as f64) * 0.01, 0.0),
                yaw_rad: 0.0,
                pitch_rad: 0.0,
                collision_group: 1,
                collision_mask: 0,
            })
            .collect();
        let kir = KirProgram::new(templates, spawns).encode().expect("encode");

        let mut world = SimulationWorld::new();
        world.load_kir_program(&kir).expect("load");
        let mut env = CompositeEnvironmentSnapshot::new(16, 8);
        env.apply_analytic_ops(&[kiseki_core::AnalyticSolidOp::Upsert {
            id: 1,
            solid: kiseki_core::AnalyticSolid::Plane {
                normal: Vec3::new(-1.0, 0.0, 0.0),
                offset: -5.0,
            },
        }]);
        let mut barrier = WallBarrier::new();
        let mut replay = ReplayLog::new();
        let cfg = AdvancementConfig::new(64, 1e-4, 1e-3).expect("cfg");

        let t0 = Instant::now();
        let fired = world
            .evaluate_triggers_up_to(&mut env, &mut barrier, &cfg, 10.0, &mut replay)
            .expect("triggers");
        let secs = t0.elapsed().as_secs_f64();
        let ms = secs * 1000.0;
        let eps = (fired as f64) / secs / 1e6;
        println!("[BENCH 1] triggers (800 units, {fired} events): {ms:.3} ms ({eps:.2} M events/s)");
    }

    // 2. Multi-phase 1M-unit columnar evaluation at a single timestamp (10 phases, 10% alive).
    {
        let mut world = SimulationWorld::new();
        let header = SegmentHeader {
            bounce_count: 0,
            trigger_generation: 0,
            bounding_radius: 0.2,
            appearance: AppearanceProgram::solid([1.0, 1.0, 1.0, 1.0], 1.0, 0),
        };
        for phase in 0..10 {
            let t_birth = (phase as f64) * 2.0;
            for i in 0..100_000 {
                let angle = (i as f64) * 0.001;
                world
                    .spawn_unit(SpawnUnitSpec {
                        t_birth,
                        t_raw_death: t_birth + 1.8,
                        trajectory: TrajectoryPrimitive::linear(
                            Vec3::ZERO,
                            Vec3::new(angle.cos() * 5.0, 0.0, angle.sin() * 5.0),
                        )
                        .expect("linear"),
                        header,
                        anchor: None,
                        collision_group: 1,
                        collision_mask: 0,
                        cold_payload: ColdPayload::default(),
                    })
                    .expect("spawn");
            }
        }

        let chunks = world.columns().all_chunks();
        let mut scratch = ChunkPositionScratch::new();
        let ctx = ChunkEvalContext {
            timestamp: 10.5,
            t_kill: &world.units().t_kill,
            seg_count: &world.units().seg_count,
            has_kills: false,
            has_splits: false,
        };
        let t0 = Instant::now();
        let mut alive = 0usize;
        let mut checksum = 0.0f64;
        for _ in 0..20 {
            alive = 0;
            checksum = 0.0;
            for chunk in &chunks {
                chunk.for_each_alive(ctx, &mut scratch, |s| {
                    alive += 1;
                    checksum += s.world_position.x + s.world_position.y + s.world_position.z;
                });
            }
            std::hint::black_box(checksum);
        }
        let secs_per_frame = t0.elapsed().as_secs_f64() / 20.0;
        let ms = secs_per_frame * 1000.0;
        let m_units_s = (alive as f64) / secs_per_frame / 1e6;
        println!(
            "[BENCH 2a] columnar 1M total ({alive} alive, 1T): {ms:.3} ms/frame ({m_units_s:.1} M alive units/s, checksum={checksum:.1})"
        );

        // Parallel `par_map_chunks` across all cores on 1M alive units (single-phase 1M world).
        let mut world_1m = SimulationWorld::new();
        for i in 0..1_000_000 {
            let angle = (i as f64) * 0.001;
            world_1m
                .spawn_unit(SpawnUnitSpec {
                    t_birth: 0.0,
                    t_raw_death: 10.0,
                    trajectory: TrajectoryPrimitive::linear(
                        Vec3::ZERO,
                        Vec3::new(angle.cos() * 5.0, 0.0, angle.sin() * 5.0),
                    )
                    .expect("linear"),
                    header,
                    anchor: None,
                    collision_group: 1,
                    collision_mask: 0,
                    cold_payload: ColdPayload::default(),
                })
                .expect("spawn");
        }
        let t_par = Instant::now();
        let mut par_sum = 0.0f64;
        for _ in 0..10 {
            let sums = world_1m
                .par_map_chunks(2.5, |chunk, c, sc| {
                    let mut local_sum = 0.0f64;
                    chunk.for_each_alive(c, sc, |s| {
                        local_sum += s.world_position.x + s.world_position.y + s.world_position.z;
                    });
                    local_sum
                })
                .expect("par");
            par_sum = sums.into_iter().sum();
            std::hint::black_box(par_sum);
        }
        let par_secs = t_par.elapsed().as_secs_f64() / 10.0;
        let par_ms = par_secs * 1000.0;
        let b_units_s = 1_000_000.0 / par_secs / 1e9;
        println!(
            "[BENCH 2b] columnar 1M alive (rayon parallel): {par_ms:.3} ms/frame ({b_units_s:.2} B alive units/s, checksum={par_sum:.1})"
        );
    }

    // 3. SlidingSpatialHash cold build + incremental slide + 1,000 local queries (10k units).
    {
        let mut world = SimulationWorld::new();
        let header = SegmentHeader {
            bounce_count: 0,
            trigger_generation: 0,
            bounding_radius: 0.25,
            appearance: AppearanceProgram::solid([1.0, 1.0, 1.0, 1.0], 1.0, 0),
        };
        for i in 0..10_000 {
            let gx = (i % 100) as f64 * 2.0;
            let gz = (i / 100) as f64 * 2.0;
            world
                .spawn_unit(SpawnUnitSpec {
                    t_birth: 0.0,
                    t_raw_death: 10.0,
                    trajectory: TrajectoryPrimitive::linear(
                        Vec3::new(gx, 0.0, gz),
                        Vec3::new(0.25, 0.0, 0.25),
                    )
                    .expect("linear"),
                    header,
                    anchor: None,
                    collision_group: 1,
                    collision_mask: 2,
                    cold_payload: ColdPayload::default(),
                })
                .expect("spawn");
        }
        let mut spatial = SlidingSpatialHash::new(&[4.0, 16.0, 64.0]).expect("spatial");
        let t_init = Instant::now();
        spatial.rebuild_window(&world, 0.0, 1.0).expect("init");
        let init_ms = t_init.elapsed().as_secs_f64() * 1000.0;

        let t0 = Instant::now();
        for step in 1..=10 {
            let t_now = (step as f64) * 0.05;
            spatial
                .rebuild_window(&world, t_now, 0.4)
                .expect("slide");
        }
        let rebuild_ms = t0.elapsed().as_secs_f64() * 1000.0 / 10.0;

        let local_box =
            Aabb3::new(Vec3::new(4.0, -1.0, 4.0), Vec3::new(8.0, 1.0, 8.0)).expect("box");
        let mut scratch = SpatialQueryScratch::with_unit_capacity(10_000);
        let mut out = Vec::with_capacity(64);
        let t1 = Instant::now();
        let mut hits = 0usize;
        for _ in 0..10_000 {
            spatial.query_aabb_into(local_box, &mut scratch, &mut out);
            hits += out.len();
            std::hint::black_box(out.len());
        }
        let query_secs = t1.elapsed().as_secs_f64() / 10_000.0;
        let query_us = query_secs * 1e6;
        let m_queries_s = 1.0 / query_secs / 1e6;
        println!(
            "[BENCH 3] spatial 10k: cold build = {init_ms:.3} ms, covered slide = {rebuild_ms:.3} ms, query = {query_us:.2} us ({m_queries_s:.2} M queries/s, avg hits = {})",
            hits / 10_000
        );
    }
}
