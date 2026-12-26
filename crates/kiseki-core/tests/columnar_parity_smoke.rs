//! Exact bit-for-bit parity tests comparing archetype columnar evaluation against
//! canonical `for_each_alive_position` across all 5 trajectory archetypes, kills, splits, and anchors.

use std::collections::HashMap;

use kiseki_core::{
    AppearanceProgram, ColdPayload, SegmentHeader, SimulationWorld, SpawnUnitSpec,
    TrajectoryPrimitive, Vec3, eval_appearance, eval_appearance_program,
};

#[test]
fn columnar_evaluation_matches_canonical_eval_across_all_archetypes_splits_kills_and_anchors() {
    let mut world = SimulationWorld::new();
    let app_a = AppearanceProgram::solid([1.0, 0.2, 0.3, 1.0], 1.5, 1);
    let app_b = AppearanceProgram {
        base_color: [0.2, 0.8, 1.0, 1.0],
        color_rate: [0.05, -0.02, 0.0, 0.0],
        base_emissive: 1.2,
        emissive_per_bounce: 0.4,
        dissolve_start: 3.0,
        dissolve_duration: 1.5,
        atlas_id: 2,
        base_params: [0.0, 0.0, 0.5, 1.0],
        shape_extent: [0.0; 4],
        color_cycle: None,
        envelope: None,
        envelope_lifetime: f64::INFINITY,
        scale: kiseki_ir::ScaleSpec::IDENTITY,
    };

    let root_anchor = world
        .add_anchor(
            None,
            0.0,
            TrajectoryPrimitive::linear(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.5, 0.2, 0.0))
                .expect("anchor traj"),
        )
        .expect("add anchor");

    let archetypes = [
        TrajectoryPrimitive::static_at(Vec3::new(2.0, 3.0, -1.0)).expect("static"),
        TrajectoryPrimitive::linear(Vec3::new(0.0, 1.0, 0.0), Vec3::new(4.0, -0.5, 2.0))
            .expect("linear"),
        TrajectoryPrimitive::constant_acceleration(
            Vec3::new(-1.0, 2.0, 3.0),
            Vec3::new(2.0, 3.0, -1.0),
            Vec3::new(0.0, -2.0, 0.5),
        )
        .expect("accel"),
        TrajectoryPrimitive::circular_arc(Vec3::new(0.0, 1.0, 0.0), 3.0, 0.5, 1.2, 0.3)
            .expect("arc"),
        TrajectoryPrimitive::cubic_hermite(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 4.0, 0.0),
            Vec3::new(6.0, 1.0, 2.0),
            Vec3::new(1.0, -2.0, 1.0),
            5.0,
        )
        .expect("hermite"),
    ];

    let mut units = Vec::new();
    for (i, &traj) in archetypes.iter().enumerate() {
        let u = world
            .spawn_unit(SpawnUnitSpec {
                t_birth: 0.0,
                t_raw_death: 6.0,
                trajectory: traj,
                header: SegmentHeader {
                    bounce_count: i as u32,
                    trigger_generation: (i % 2) as u32,
                    bounding_radius: 0.25,
                    appearance: if i % 2 == 0 { app_a } else { app_b },
                },
                anchor: None,
                collision_group: 1,
                collision_mask: 2,
                cold_payload: ColdPayload::default(),
            })
            .expect("spawn archetype");
        units.push(u);
    }

    // Spawn an anchored unit.
    let anchored_unit = world
        .spawn_unit(SpawnUnitSpec {
            t_birth: 0.0,
            t_raw_death: 6.0,
            trajectory: TrajectoryPrimitive::linear(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0))
                .expect("linear"),
            header: SegmentHeader {
                bounce_count: 0,
                trigger_generation: 0,
                bounding_radius: 0.2,
                appearance: app_b,
            },
            anchor: Some(root_anchor),
            collision_group: 1,
            collision_mask: 1,
            cold_payload: ColdPayload::default(),
        })
        .expect("spawn anchored");
    units.push(anchored_unit);

    // Kill unit 0 at t = 2.0; split unit 1 at t = 1.5.
    world.kill_unit(units[0], 2.0).expect("kill");
    world
        .transition_unit(
            units[1],
            1.5,
            TrajectoryPrimitive::linear(Vec3::new(6.0, 0.25, 3.0), Vec3::new(-3.0, 1.0, 0.0))
                .expect("split linear"),
            SegmentHeader {
                bounce_count: 1,
                trigger_generation: 1,
                bounding_radius: 0.25,
                appearance: app_b,
            },
        )
        .expect("split");

    // AppearanceTable deduplicated 6 units + 1 split into just 2 unique programs!
    assert_eq!(world.appearances().len(), 2);

    // Check forward and reverse timestamps (time reversibility!).
    for &t in &[0.5, 1.75, 3.5, 1.75, 0.5] {
        let mut expected = HashMap::new();
        world
            .for_each_alive_position(t, |s| {
                let app = eval_appearance(s.segment, t - s.segment.t_start);
                expected.insert(s.unit_id, (s.world_position, app));
            })
            .expect("canonical eval");

        let mut actual = HashMap::new();
        world
            .for_each_alive_columnar(t, |s| {
                let prog = world
                    .appearances()
                    .get(s.appearance_id)
                    .expect("valid appearance_id");
                let app = eval_appearance_program(
                    prog,
                    s.bounce_count,
                    s.trigger_generation,
                    t - s.t_start,
                );
                let prev = actual.insert(s.unit_id, (s.world_position, app));
                assert!(prev.is_none(), "duplicate unit {:?} at t={t}", s.unit_id);
            })
            .expect("columnar eval");

        assert_eq!(actual.len(), expected.len(), "alive count mismatch at t={t}");
        for (uid, (exp_pos, exp_app)) in expected {
            let (act_pos, act_app) = actual[&uid];
            assert!(
                (act_pos.x - exp_pos.x).abs() < 1e-12
                    && (act_pos.y - exp_pos.y).abs() < 1e-12
                    && (act_pos.z - exp_pos.z).abs() < 1e-12,
                "position mismatch for {uid:?} at t={t}: act={act_pos:?}, exp={exp_pos:?}"
            );
            assert_eq!(act_app, exp_app, "appearance mismatch for {uid:?} at t={t}");
        }
    }
}
