//! Phase 2 exit-gate smoke tests: time-reversibility, append-only Copy-on-Time-Split,
//! bounded anchor depth, and O(1) pure appearance evaluation.

use kiseki_core::{
    AppearanceProgram, ColdPayload, CoreError, SegmentHeader, SequentialCursor, SimulationWorld,
    SpawnUnitSpec,
};
use kiseki_ir::{IrError, MAX_ANCHOR_DEPTH, TrajectoryPrimitive, Vec3};

#[test]
fn time_reversibility_is_bit_exact_across_splits_and_anchors() {
    let mut world = SimulationWorld::new();

    // Build a 2-level anchor chain: root moves linearly on X, child moves linearly on Z.
    let root_anchor = world
        .add_anchor(
            None,
            0.0,
            TrajectoryPrimitive::linear(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0))
                .expect("valid root trajectory"),
        )
        .expect("root anchor");
    let child_anchor = world
        .add_anchor(
            Some(root_anchor),
            0.0,
            TrajectoryPrimitive::linear(Vec3::new(0.0, 2.0, 0.0), Vec3::new(0.0, 0.0, -0.5))
                .expect("valid child trajectory"),
        )
        .expect("child anchor");

    let mut appearance_0 = AppearanceProgram::solid([1.0, 0.2, 0.2, 1.0], 1.0, 7);
    appearance_0.emissive_per_bounce = 0.5;
    appearance_0.dissolve_start = 1.0;
    appearance_0.dissolve_duration = 2.0;

    let initial_traj =
        TrajectoryPrimitive::linear(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 3.0, 0.0))
            .expect("valid initial trajectory");

    let unit = world
        .spawn_unit(SpawnUnitSpec {
            t_birth: 0.0,
            t_raw_death: 10.0,
            trajectory: initial_traj,
            header: SegmentHeader {
                bounce_count: 0,
                trigger_generation: 0,
                bounding_radius: 0.25,
                appearance: appearance_0,
            },
            anchor: Some(child_anchor),
            collision_group: 1,
            collision_mask: 2,
            cold_payload: ColdPayload {
                slots: [42, 0, 0, 0],
            },
        })
        .expect("spawn unit");

    let original_seg_snapshot = *world.segments().get(kiseki_core::SegmentId(0)).expect("seg 0");

    // Copy-on-Time-Split at t = 2.0 with bounce_count = 1 and parabolic arc.
    let seg1_traj = TrajectoryPrimitive::constant_acceleration(
        Vec3::new(0.0, 6.0, 0.0),
        Vec3::new(0.0, -2.0, 1.0),
        Vec3::new(0.0, -4.0, 0.0),
    )
    .expect("valid split trajectory");

    world
        .transition_unit(
            unit,
            2.0,
            seg1_traj,
            SegmentHeader {
                bounce_count: 1,
                trigger_generation: 1,
                bounding_radius: 0.25,
                appearance: appearance_0,
            },
        )
        .expect("split at t=2.0");

    // Verify original segment record was never overwritten in place.
    assert_eq!(
        *world.segments().get(kiseki_core::SegmentId(0)).expect("seg 0"),
        original_seg_snapshot
    );

    // Event-written kill at t = 5.0.
    world.kill_unit(unit, 5.0).expect("kill at t=5.0");
    assert!(!world.is_alive(unit, 5.0).expect("liveness check"));
    assert!(world.is_alive(unit, 4.99).expect("liveness check"));

    let sample_times = [0.0, 0.5, 1.5, 2.0, 2.75, 3.5, 4.9];

    // Forward pass via amortized O(1) sequential cursor.
    let mut cursor = SequentialCursor::new();
    let mut forward_samples = Vec::with_capacity(sample_times.len());
    for &t in &sample_times {
        let seg_id = world
            .locate_segment_sequential(unit, t, &mut cursor)
            .expect("sequential locate")
            .expect("unit alive");
        let pos = world
            .eval_segment_position(unit, seg_id, t)
            .expect("eval pos");
        let app = world
            .eval_segment_appearance(unit, seg_id, t)
            .expect("eval appearance");
        forward_samples.push((pos, app));
    }

    // Reverse pass via O(log n) random lookup — must be bit-exact identical.
    for (idx, &t) in sample_times.iter().enumerate().rev() {
        let seg_id = world
            .locate_segment_random(unit, t)
            .expect("random locate")
            .expect("unit alive");
        let pos = world
            .eval_segment_position(unit, seg_id, t)
            .expect("eval pos");
        let app = world
            .eval_segment_appearance(unit, seg_id, t)
            .expect("eval appearance");

        let (fwd_pos, fwd_app) = forward_samples[idx];
        assert_eq!(pos.x.to_bits(), fwd_pos.x.to_bits());
        assert_eq!(pos.y.to_bits(), fwd_pos.y.to_bits());
        assert_eq!(pos.z.to_bits(), fwd_pos.z.to_bits());
        assert_eq!(app, fwd_app);
    }

    // Verify event-baked bounce counter affected emissive on post-split segment.
    assert_eq!(forward_samples[0].1.emissive, 1.0);
    assert_eq!(forward_samples[3].1.emissive, 1.5);
    assert_eq!(forward_samples[3].1.params[0], 1.0);
    assert_eq!(forward_samples[3].1.params[1], 1.0);
}

#[test]
fn anchor_depth_limit_is_enforced_at_runtime() {
    let mut world = SimulationWorld::new();
    let static_origin = TrajectoryPrimitive::static_at(Vec3::ZERO).expect("static origin");

    let mut parent = None;
    for _depth in 0..=MAX_ANCHOR_DEPTH {
        let id = world
            .add_anchor(parent, 0.0, static_origin)
            .expect("within MAX_ANCHOR_DEPTH");
        parent = Some(id);
    }

    let overflow = world.add_anchor(parent, 0.0, static_origin);
    assert!(matches!(
        overflow,
        Err(CoreError::Ir(IrError::AnchorDepthExceeded {
            depth,
            max_depth: MAX_ANCHOR_DEPTH
        })) if depth == MAX_ANCHOR_DEPTH + 1
    ));
}
