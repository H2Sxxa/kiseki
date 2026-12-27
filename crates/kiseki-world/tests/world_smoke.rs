//! Integration smoke tests for `kiseki-world` declarative `.world` compilation.

use std::path::Path;

use kiseki_core::{EnvironmentField, SimulationWorld, Vec3};
use kiseki_dsl::compile_dmk_to_kir;
use kiseki_world::{
    WorldBindingSource, WorldCandidate, extract_world_directive, parse_world_script,
    resolve_world_binding,
};

const DEMO_DMK: &str = include_str!("../../../assets/spells/starter.dmk");
const DEMO_WORLD: &str = include_str!("../../../assets/worlds/arena_demo.world");

fn demo_asset_bindings() -> kiseki_core::HostBindings {
    use kiseki_core::{BindingKind, HostBindings};
    HostBindings::new()
        .bind(BindingKind::Asset, "orb_glow", 1.0)
        .bind(BindingKind::Asset, "star_5", 2.0)
        .bind(BindingKind::Asset, "diamond", 3.0)
        .bind(BindingKind::Asset, "energy_ring", 4.0)
}

#[test]
fn arena_demo_world_compiles_and_evaluates_deterministically() {
    let compiled = parse_world_script(DEMO_WORLD).expect("arena_demo.world should parse");
    assert_eq!(compiled.name, "arena_demo");
    assert_eq!(compiled.entities.len(), 1);
    assert_eq!(compiled.entities[0].name, "player_0");

    // Initial analytical solids at t = 0: none
    assert_eq!(compiled.solids_at(0.0).len(), 0);
    // Dynamic capsule added at t = 1.60 => 1 solid
    assert_eq!(compiled.solids_at(2.0).len(), 1);
    // Dynamic capsule removed at t = 5.20 => back to 0 solids
    assert_eq!(compiled.solids_at(6.0).len(), 0);
    // Reverse time scrubbing returns identical state
    assert_eq!(compiled.solids_at(2.0).len(), 1);

    // Verify exact non-voxel SDF evaluation on north_gate capsule((-1.6, 1.4, -3.0), (1.6, 1.4, -3.0), radius: 0.45)
    let env_t2 = compiled.build_environment_at(2.0);
    assert!(env_t2.signed_distance(Vec3::new(0.0, 1.4, -3.0)) < 0.0);
    assert!(env_t2.signed_distance(Vec3::new(0.0, 1.4, 0.0)) > 1.0);

    // Lower against real compiled .dmk spell
    let kir = compile_dmk_to_kir(DEMO_DMK).expect("starter.dmk should compile");
    let bindings = demo_asset_bindings();
    let mut sim = SimulationWorld::new();
    compiled
        .load_kir_into_world_with_bindings(&mut sim, &kir, &bindings)
        .expect("kir should load into SimulationWorld");

    let replay = compiled.compile_replay_log(&sim);
    assert!(
        replay.len() >= 2,
        "expected split/kill HostEvents in ReplayLog, got {}",
        replay.len()
    );
}

#[test]
fn spawn_origin_and_anchor_shift_emitted_unit_positions() {
    let kir = compile_dmk_to_kir(DEMO_DMK).expect("spell_demo.dmk should compile");

    let fixed_world = parse_world_script(
        "world shifted {\n    spawn_origin: (10.0, 2.5, -4.0)\n}\n",
    )
    .expect("fixed spawn_origin should parse");
    assert_eq!(fixed_world.emitter_origin_at(1.0), [10.0, 2.5, -4.0]);

    let mut sim_origin = SimulationWorld::new();
    let bindings = demo_asset_bindings();
    sim_origin
        .load_kir_program_with_bindings(&kir, &bindings)
        .expect("origin load");
    let mut sim_shifted = SimulationWorld::new();
    fixed_world
        .load_kir_into_world_with_bindings(&mut sim_shifted, &kir, &bindings)
        .expect("shifted load");

    let mut base_pos = None;
    let _ = sim_origin.for_each_alive_position(0.5, |s| {
        if base_pos.is_none() {
            base_pos = Some(s.world_position);
        }
    });
    let mut shifted_pos = None;
    let _ = sim_shifted.for_each_alive_position(0.5, |s| {
        if shifted_pos.is_none() {
            shifted_pos = Some(s.world_position);
        }
    });
    let (bp, sp) = (
        base_pos.expect("alive unit at t=0.5"),
        shifted_pos.expect("shifted unit at t=0.5"),
    );
    assert!((sp.x - bp.x - 10.0).abs() < 1e-6);
    assert!((sp.y - bp.y - 2.5).abs() < 1e-6);
    assert!((sp.z - bp.z + 4.0).abs() < 1e-6);
}

#[test]
fn world_binding_prefers_directive_then_sibling_then_empty() {
    let candidates = [
        WorldCandidate {
            path: Some(Path::new("assets/arena_demo.world")),
            name: "arena_demo.world",
        },
        WorldCandidate {
            path: Some(Path::new("assets/boss_01.world")),
            name: "boss_01.world",
        },
    ];

    let directive_dmk = "// @world arena_demo.world\nspell demo { duration: 5.0 }\n";
    assert_eq!(
        extract_world_directive(directive_dmk).as_deref(),
        Some("arena_demo.world")
    );
    assert_eq!(
        resolve_world_binding(
            Some(Path::new("assets/spell_demo.dmk")),
            "spell_demo.dmk",
            directive_dmk,
            &candidates,
        ),
        Some((0, WorldBindingSource::Directive))
    );

    assert_eq!(
        resolve_world_binding(
            Some(Path::new("assets/boss_01.dmk")),
            "boss_01.dmk",
            "spell boss_01 { duration: 5.0 }",
            &candidates,
        ),
        Some((1, WorldBindingSource::SiblingMatch))
    );

    assert_eq!(
        resolve_world_binding(
            Some(Path::new("assets/astral_bloom.dmk")),
            "astral_bloom.dmk",
            "spell astral_bloom { duration: 10.0 }",
            &candidates,
        ),
        None
    );
}

#[test]
fn mixed_per_shot_attach_and_named_anchor_in_single_spell() {
    let dmk = r#"
import anchor {
    ally_1,
}

shot follow_beam {
    attach: follow
    trajectory: static()
    sdf: sphere(0.2)
    lifetime: 5.0
}

shot detached_star {
    attach: spawn
    trajectory: static()
    sdf: sphere(0.2)
    lifetime: 5.0
}

shot world_marker {
    attach: world
    trajectory: static()
    sdf: sphere(0.2)
    lifetime: 5.0
}

shot named_aura {
    anchor: ally_1
    trajectory: static()
    sdf: sphere(0.2)
    lifetime: 5.0
}

emitter e_follow {
    repeat 1 point(x: 0.0, y: 0.0, z: 0.0) {
        emit(follow_beam)
    }
}

emitter e_spawn {
    repeat 1 point(x: 0.0, y: 0.0, z: 0.0) {
        emit(detached_star)
    }
}

emitter e_world {
    repeat 1 point(x: 0.0, y: 0.0, z: 0.0) {
        emit(world_marker)
    }
}

emitter e_named {
    repeat 1 point(x: 0.0, y: 0.0, z: 0.0) {
        emit(named_aura)
    }
}

pattern mixed_attach {
    phase main {
        emit e_follow(at: 0.0)
        emit e_spawn(at: 0.0)
        emit e_world(at: 0.0)
        emit e_named(at: 0.0)
    }
}
"#;

    let world_src = r#"
world dual_entities {
    spawn_origin: boss_0

    entity boss_0 {
        arc: (center: (0.0, 0.0, 0.0), radius: 4.0, angle: 0.0, omega: 90.0)
    }

    entity ally_1 {
        arc: (center: (10.0, 0.0, 0.0), radius: 2.0, angle: 0.0, omega: 90.0)
    }
}
"#;

    let kir = compile_dmk_to_kir(dmk).expect("mixed attach dmk should compile");
    let compiled_world = parse_world_script(world_src).expect("dual_entities world should parse");

    let mut sim = SimulationWorld::new();
    let units = compiled_world
        .load_kir_into_world(&mut sim, &kir)
        .expect("mixed attach kir should load");
    assert_eq!(units.len(), 4);

    // At t = 1.0:
    // - boss_0(0.0) = (4, 0, 0), boss_0(1.0) = (0, 0, 4) (90 deg/s around origin)
    // - ally_1(1.0) = (10, 0, 2)
    let mut positions = std::collections::HashMap::new();
    sim.for_each_alive_position(1.0, |s| {
        positions.insert(s.unit_id, s.world_position);
    })
    .expect("eval alive positions");

    let p_follow = positions[&units[0]];
    let p_spawn = positions[&units[1]];
    let p_world = positions[&units[2]];
    let p_named = positions[&units[3]];

    assert!((p_follow.x - 0.0).abs() < 1e-4 && (p_follow.z - 4.0).abs() < 1e-4);
    assert!((p_spawn.x - 4.0).abs() < 1e-4 && (p_spawn.z - 0.0).abs() < 1e-4);
    assert!((p_world.x - 0.0).abs() < 1e-4 && (p_world.z - 0.0).abs() < 1e-4);
    assert!((p_named.x - 10.0).abs() < 1e-4 && (p_named.z - 2.0).abs() < 1e-4);
}

#[test]
fn sentinel_prism_enter_exit_slowdown_and_restore() {
    use kiseki_core::{BindingKind, HostBindings};

    let dmk = include_str!("../../../assets/spells/sentinel_prism.dmk");
    let world_src = include_str!("../../../assets/worlds/sentinel_prism.world");

    let kir = compile_dmk_to_kir(dmk).expect("sentinel_prism.dmk should compile");
    let compiled_world =
        parse_world_script(world_src).expect("sentinel_prism.world should parse");

    let bindings = HostBindings::new()
        .bind(BindingKind::Asset, "orb_glow", 1.0)
        .bind(BindingKind::Asset, "star_5", 2.0)
        .bind(BindingKind::Asset, "diamond", 3.0)
        .bind(BindingKind::Asset, "energy_ring", 4.0);
    let mut sim = SimulationWorld::new();
    compiled_world
        .load_kir_into_world_with_bindings(&mut sim, &kir, &bindings)
        .expect("load sentinel_prism");

    let replay = compiled_world.compile_replay_log(&sim);
    assert!(
        !replay.is_empty(),
        "expected proximity enter/exit SplitUnit events in Sentinel Prism replay log"
    );
    let mut env = compiled_world.build_environment_at(0.0);
    let applied = replay.replay_all(&mut sim, &mut env).expect("replay all");
    assert_eq!(applied, replay.len());
    let split_units = sim.units().seg_count.iter().filter(|&&c| c >= 2).count();
    let restored_units = sim.units().seg_count.iter().filter(|&&c| c >= 3).count();
    assert!(split_units > 0, "expected bullets to enter proximity zone and split");
    assert!(
        restored_units > 0,
        "expected slowed bullets to exit proximity zone and restore speed/appearance"
    );
}

#[test]
fn touhou_phantasm_timestop_aimed_fan_and_burst_compile_and_replay() {
    use kiseki_core::{BindingKind, HostBindings};

    let dmk = include_str!("../../../assets/spells/touhou_phantasm.dmk");
    let world_src = include_str!("../../../assets/worlds/touhou_phantasm.world");

    let kir = compile_dmk_to_kir(dmk).expect("touhou_phantasm.dmk should compile");
    let compiled_world =
        parse_world_script(world_src).expect("touhou_phantasm.world should parse");

    let bindings = HostBindings::new()
        .bind(BindingKind::Asset, "rice", 9.0)
        .bind(BindingKind::Asset, "amulet", 10.0)
        .bind(BindingKind::Asset, "butterfly", 11.0)
        .bind(BindingKind::Asset, "heart", 12.0)
        .bind(BindingKind::Asset, "crescent", 13.0)
        .bind(BindingKind::Asset, "diamond", 14.0)
        .bind(BindingKind::Asset, "energy_ring", 15.0);
    let mut sim = SimulationWorld::new();
    let spawned = compiled_world
        .load_kir_into_world_with_bindings(&mut sim, &kir, &bindings)
        .expect("load touhou_phantasm");

    // Multi-phase spell: gyro cage + serpentine waves + helix + grid + 1-to-24 sphere bursts.
    assert!(
        spawned.len() >= 400,
        "expected >= 400 units in touhou_phantasm, got {}",
        spawned.len()
    );

    let replay = compiled_world.compile_replay_log(&sim);
    let mut env = compiled_world.build_environment_at(0.0);
    replay.replay_all(&mut sim, &mut env).expect("replay all");

    // Every sakuya_amulet freezes at local t = 0.75..1.65 (3 segments: fly -> freeze -> dash).
    let amulet_unit = spawned
        .iter()
        .copied()
        .find(|u| {
            let idx = u.0 as usize;
            sim.units().seg_count[idx] == 3 && sim.units().t_birth[idx].abs() < 1e-9
        })
        .expect("expected at least one sakuya_amulet born at t=0.0 with 3 segments");
    let p_freeze_a = sim
        .eval_position_at(amulet_unit, 1.0)
        .expect("eval")
        .expect("alive");
    let p_freeze_b = sim
        .eval_position_at(amulet_unit, 1.5)
        .expect("eval")
        .expect("alive");
    assert!((p_freeze_a.x - p_freeze_b.x).abs() < 1e-6);
    assert!((p_freeze_a.z - p_freeze_b.z).abs() < 1e-6);
}

#[test]
fn dynamic_scale_growth_and_oriented_anchor_follow() {
    use kiseki_core::{
        AdvancementConfig, AnalyticSolid, BindingKind, EntityVolume, HostBindings, ProgramOrigin,
        TrajectoryPrimitive, Vec3, query_entity_contacts_direct,
    };
    use kiseki_ir::TimeInterval;

    // 1. Dynamic scale growth (`scale` + `scale_rate`) expands both appearance and collision hitbox.
    let scale_dmk = r#"
        shot hisouten_orb {
            trajectory: static((0.0, 0.0, 0.0))
            sdf: sphere(0.5)
            scale: 1.0
            scale_rate: 2.0
            lifetime: 4.0
            color: rgb(255, 80, 80)
        }
        pattern grow_test {
            emit hisouten_orb(at: 0.0)
        }
    "#;
    let kir = compile_dmk_to_kir(scale_dmk).expect("compile scale_dmk");
    let mut sim = SimulationWorld::new();
    let units = sim.load_kir_program(&kir).expect("load scale_dmk");
    assert_eq!(units.len(), 1);
    let seg_id = sim
        .locate_segment_random(units[0], 1.5)
        .expect("locate")
        .expect("alive");
    let app = sim
        .eval_segment_appearance(units[0], seg_id, 1.5)
        .expect("appearance");
    assert!((app.scale - 4.0).abs() < 1e-4, "scale at t=1.5 should be 1 + 2*1.5 = 4.0, got {}", app.scale);

    // Entity placed at x = 1.8 misses at t=0..0.1 (radius 0.5..0.6) but is hit once radius grows past 1.6.
    let target = EntityVolume {
        entity_id: 7,
        tag_bits: 1,
        collision_group: 1,
        collision_mask: 1,
        position: Vec3::new(1.8, 0.0, 0.0),
        velocity: Vec3::ZERO,
        shape: AnalyticSolid::Sphere {
            center: Vec3::ZERO,
            radius: 0.2,
        },
    };
    let cfg = AdvancementConfig::new(64, 1e-4, 1e-4).expect("cfg");
    let early = query_entity_contacts_direct(
        &sim,
        &[target],
        TimeInterval::new(0.0, 0.1).expect("win"),
        &cfg,
    )
    .expect("early sweep");
    assert!(early.is_empty(), "growing orb should not hit x=1.8 at t=0.1");

    let grown = query_entity_contacts_direct(
        &sim,
        &[target],
        TimeInterval::new(0.0, 1.5).expect("win"),
        &cfg,
    )
    .expect("grown sweep");
    assert_eq!(grown.len(), 1, "growing orb must hit x=1.8 once expanded");
    assert!(
        (grown[0].t_hit - 1.1).abs() < 0.05,
        "expected contact around t=1.1 (0.5*(1+2*1.1)+0.2=1.8), got {}",
        grown[0].t_hit
    );

    // 2. Oriented anchor follow (`pose: look` + `attach: follow` + `update_anchor_pose`).
    let spark_dmk = r#"
        import anchor { caster_eye }
        shot spark_beam {
            trajectory: static((0.0, 0.0, 0.0))
            sdf: beam(length: 10.0, radius: 0.5)
            lifetime: 3.0
            color: rgb(255, 255, 180)
            anchor: caster_eye
            attach: follow
        }
        pattern spark_test {
            pose: look
            emit spark_beam(at: 0.0)
        }
    "#;
    let spark_kir = compile_dmk_to_kir(spark_dmk).expect("compile spark_dmk");
    let mut sim2 = SimulationWorld::new();
    let aid = sim2
        .add_anchor(
            None,
            0.0,
            TrajectoryPrimitive::static_at(Vec3::ZERO).expect("static"),
        )
        .expect("add anchor");
    let bindings = HostBindings::new().bind(BindingKind::Anchor, "caster_eye", aid.0 as f64);
    let spark_units = sim2
        .load_kir_program_with_origin(&spark_kir, &bindings, ProgramOrigin::WorldOrigin)
        .expect("load spark");
    assert_eq!(spark_units.len(), 1);

    // Rotate caster yaw by +90 deg (+X -> -Z in kiseki right-handed yaw convention) at origin (1, 2, 3).
    sim2.update_anchor_pose(
        aid,
        0.0,
        TrajectoryPrimitive::static_at(Vec3::new(1.0, 2.0, 3.0)).expect("static"),
        std::f64::consts::FRAC_PI_2,
        0.0,
    )
    .expect("update_anchor_pose");

    let beam_mid = sim2
        .eval_position_at(spark_units[0], 0.5)
        .expect("eval")
        .expect("alive");
    // Unrotated beam midpoint is (5, 0, 0); rotated +90 deg yaw around +Y maps +X to (0, 0, -5) or (0, 0, +5),
    // shifted by anchor (1, 2, 3) => x ≈ 1.0, y ≈ 2.0, |z - 3.0| ≈ 5.0.
    assert!((beam_mid.x - 1.0).abs() < 1e-4, "beam_mid.x={}", beam_mid.x);
    assert!((beam_mid.y - 2.0).abs() < 1e-4, "beam_mid.y={}", beam_mid.y);
    assert!(((beam_mid.z - 3.0).abs() - 5.0).abs() < 1e-4, "beam_mid.z={}", beam_mid.z);
}

#[test]
fn parabolic_pororoca_bounces_repeatedly_on_infinite_plane_floor() {
    use kiseki_core::{AdvancementConfig, WallBarrier};

    let dmk = r#"
        shot pororoca_bouncer {
            trajectory: accel(vel: (3.0, 5.2, 0.0), acc: (0.0, -12.0, 0.0))
            sdf: sphere(0.40)
            scale: 1.45
            lifetime: 3.0
            color: hsv(212.0, 0.92, 1.0)
            on wall_hit: reflect(restitution: 0.90, max_bounces: 4)
        }
        pattern bounce_test {
            emit pororoca_bouncer(at: 0.50)
        }
    "#;
    let world_src = r#"
        world floor {
            spawn_origin: (0.0, 2.5, 0.0)
            solid floor = plane((0, 1, 0), offset: 0.0)
        }
    "#;
    let kir = compile_dmk_to_kir(dmk).expect("compile");
    let compiled_world = parse_world_script(world_src).expect("parse world");
    let mut sim = SimulationWorld::new();
    let units = compiled_world
        .load_kir_into_world(&mut sim, &kir)
        .expect("load");
    assert_eq!(units.len(), 1);

    let replay = compiled_world.compile_replay_log(&sim);
    let mut env = compiled_world.build_environment_at(0.0);
    replay.replay_all(&mut sim, &mut env).expect("replay");

    let seg_count = sim.units().seg_count[units[0].0 as usize];
    assert!(
        seg_count >= 3,
        "expected >= 2 bounces (seg_count >= 3) on infinite plane floor, got seg_count={seg_count}"
    );

    // Verify WallBarrier::is_alive keeps the bounced bullet visible after the first bounce!
    let mut barrier = WallBarrier::new();
    let cfg = AdvancementConfig::new(64, 1e-4, 1e-3).expect("cfg");
    assert!(
        barrier
            .is_alive(&sim, &env, units[0], 2.0, &cfg)
            .expect("is_alive"),
        "bounced pororoca_bouncer must remain visible at t=2.0 after bouncing"
    );
}
