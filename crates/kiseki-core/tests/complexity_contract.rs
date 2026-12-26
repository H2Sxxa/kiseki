//! Automated complexity-contract and determinism verification tests for `kiseki-core`.

use kiseki_core::{
    AnchorTable, AppearanceProgram, ColdPayload, CoreError, SegmentHeader, SequentialCursor,
    SimulationWorld, SpawnUnitSpec, TrajectoryPrimitive, UnitId, Vec3,
};
use kiseki_ir::{IrError, MAX_ANCHOR_DEPTH};

fn build_split_unit(segment_count: usize) -> (SimulationWorld, UnitId) {
    let mut world = SimulationWorld::new();
    let base_header = SegmentHeader {
        bounce_count: 0,
        trigger_generation: 0,
        bounding_radius: 0.2,
        appearance: AppearanceProgram::solid([0.2, 0.8, 1.0, 1.0], 1.0, 0),
    };
    let unit = world
        .spawn_unit(SpawnUnitSpec {
            t_birth: 0.0,
            t_raw_death: segment_count as f64,
            trajectory: TrajectoryPrimitive::linear(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0))
                .expect("valid linear"),
            header: base_header,
            anchor: None,
            collision_group: 1,
            collision_mask: 1,
            cold_payload: ColdPayload::default(),
        })
        .expect("spawn");

    for idx in 1..segment_count {
        let t_split = idx as f64;
        let traj = TrajectoryPrimitive::linear(
            Vec3::new(t_split, 0.0, 0.0),
            Vec3::new(1.0, (idx % 5) as f64 * 0.2, 0.0),
        )
        .expect("valid split");
        let mut header = base_header;
        header.bounce_count = idx as u32;
        world.transition_unit(unit, t_split, traj, header).expect("transition");
    }

    (world, unit)
}

#[test]
fn sequential_and_random_segment_lookup_contract() {
    for &seg_count in &[1usize, 16, 256] {
        let (world, unit) = build_split_unit(seg_count);
        let mut cursor = SequentialCursor::new();

        // Monotonic forward sweep: sequential cursor must match random binary search bit-for-bit.
        let steps = seg_count * 4;
        for step in 0..steps {
            let t = (step as f64 / steps as f64) * (seg_count as f64);
            let random_seg = world
                .locate_segment_random(unit, t)
                .expect("random locate");
            let seq_seg = world
                .locate_segment_sequential(unit, t, &mut cursor)
                .expect("sequential locate");
            assert_eq!(random_seg, seq_seg, "mismatch at seg_count={seg_count}, t={t}");
            assert!(random_seg.is_some());
        }

        // Reverse / out-of-order queries: sequential cursor must transparently fall back.
        for step in (0..steps).rev().step_by(3) {
            let t = (step as f64 / steps as f64) * (seg_count as f64);
            let random_seg = world
                .locate_segment_random(unit, t)
                .expect("random locate rewind");
            let seq_seg = world
                .locate_segment_sequential(unit, t, &mut cursor)
                .expect("sequential locate rewind");
            assert_eq!(random_seg, seq_seg, "rewind mismatch at t={t}");
        }

        // Exact boundary checks: t < t_birth and t >= t_raw_death must return None.
        assert_eq!(
            world.locate_segment_random(unit, -0.001).expect("before birth"),
            None
        );
        assert_eq!(
            world
                .locate_segment_sequential(unit, seg_count as f64, &mut cursor)
                .expect("at death"),
            None
        );
    }
}

#[test]
fn anchor_depth_bound_and_exact_accumulation_contract() {
    let mut table = AnchorTable::new();
    let mut parent = None;
    let t = 2.5;

    for depth in 0..=MAX_ANCHOR_DEPTH {
        let traj = TrajectoryPrimitive::linear(
            Vec3::new(1.0, 2.0, -0.5),
            Vec3::new(0.5, -0.25, 0.125),
        )
        .expect("valid anchor trajectory");
        let id = table.insert(parent, 0.0, traj).expect("insert within bound");
        assert_eq!(table.depth(id).expect("depth"), depth);

        let offset = table.eval_world_offset(id, t).expect("eval offset");
        let chain_len = f64::from(depth + 1);
        let expected = Vec3::new(
            chain_len * (1.0 + 0.5 * t),
            chain_len * (2.0 - 0.25 * t),
            chain_len * (-0.5 + 0.125 * t),
        );
        assert_eq!(offset.x.to_bits(), expected.x.to_bits());
        assert_eq!(offset.y.to_bits(), expected.y.to_bits());
        assert_eq!(offset.z.to_bits(), expected.z.to_bits());

        parent = Some(id);
    }

    // Exceeding MAX_ANCHOR_DEPTH must be rejected with AnchorDepthExceeded.
    let overflow_traj = TrajectoryPrimitive::static_at(Vec3::ZERO).expect("static");
    let err = table
        .insert(parent, 0.0, overflow_traj)
        .expect_err("must reject depth > MAX_ANCHOR_DEPTH");
    assert!(matches!(
        err,
        CoreError::Ir(IrError::AnchorDepthExceeded {
            depth,
            max_depth: MAX_ANCHOR_DEPTH,
        }) if depth == MAX_ANCHOR_DEPTH + 1
    ));
}

#[test]
fn ten_thousand_unit_hot_eval_determinism_contract() {
    let unit_count = 10_000usize;
    let mut world = SimulationWorld::new();
    let appearance = AppearanceProgram {
        base_color: [0.8, 0.3, 0.6, 1.0],
        color_rate: [-0.02, 0.04, -0.01, 0.0],
        base_emissive: 1.0,
        emissive_per_bounce: 0.5,
        dissolve_start: 5.0,
        dissolve_duration: 2.0,
        atlas_id: 3,
        base_params: [0.0, 0.0, 0.25, 0.75],
        shape_extent: [0.0; 4],
        color_cycle: None,
        envelope: None,
        envelope_lifetime: f64::INFINITY,
        scale: kiseki_ir::ScaleSpec::IDENTITY,
    };

    for i in 0..unit_count {
        let fi = i as f64;
        let traj = match i % 3 {
            0 => TrajectoryPrimitive::static_at(Vec3::new(fi * 0.01, 1.0, -fi * 0.01))
                .expect("static"),
            1 => TrajectoryPrimitive::linear(
                Vec3::new(0.0, 0.5, 0.0),
                Vec3::new((fi * 0.01).cos(), 0.2, (fi * 0.01).sin()),
            )
            .expect("linear"),
            _ => TrajectoryPrimitive::constant_acceleration(
                Vec3::new(1.0, 0.0, -1.0),
                Vec3::new(2.0, 3.0, -1.0),
                Vec3::new(0.0, -0.5, 0.1),
            )
            .expect("accel"),
        };

        world
            .spawn_unit(SpawnUnitSpec {
                t_birth: 0.0,
                t_raw_death: 10.0,
                trajectory: traj,
                header: SegmentHeader {
                    bounce_count: (i % 5) as u32,
                    trigger_generation: (i % 3) as u32,
                    bounding_radius: 0.15,
                    appearance,
                },
                anchor: None,
                collision_group: 1,
                collision_mask: 1,
                cold_payload: ColdPayload {
                    slots: [i as u64, 42, 0, 0],
                },
            })
            .expect("spawn");
    }

    let t = 3.75;
    let mut forward_results = Vec::with_capacity(unit_count);
    for i in 0..unit_count {
        let unit = UnitId(i as u32);
        let seg_id = world
            .locate_segment_random(unit, t)
            .expect("locate")
            .expect("alive");
        let pos = world.eval_segment_position(unit, seg_id, t).expect("pos");
        let app = world
            .eval_segment_appearance(unit, seg_id, t)
            .expect("appearance");
        forward_results.push((pos, app));
    }

    // Reverse iteration must produce bit-identical results.
    for i in (0..unit_count).rev() {
        let unit = UnitId(i as u32);
        let seg_id = world
            .locate_segment_random(unit, t)
            .expect("locate rev")
            .expect("alive rev");
        let pos = world.eval_segment_position(unit, seg_id, t).expect("pos rev");
        let app = world
            .eval_segment_appearance(unit, seg_id, t)
            .expect("appearance rev");
        let (exp_pos, exp_app) = forward_results[i];
        assert_eq!(pos.x.to_bits(), exp_pos.x.to_bits());
        assert_eq!(pos.y.to_bits(), exp_pos.y.to_bits());
        assert_eq!(pos.z.to_bits(), exp_pos.z.to_bits());
        assert_eq!(app, exp_app);
    }
}
