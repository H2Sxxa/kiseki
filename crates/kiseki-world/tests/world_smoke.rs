//! Integration smoke tests for `kiseki-world` declarative `.world` compilation.

use std::path::Path;

use kiseki_core::{EnvironmentField, SimulationWorld, Vec3};
use kiseki_dsl::compile_dmk_to_kir;
use kiseki_world::{
    WorldBindingSource, WorldCandidate, extract_world_directive, parse_world_script,
    resolve_world_binding,
};

const DEMO_DMK: &str = include_str!("../../../assets/spells/spell_demo.dmk");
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

    // Initial analytical solids at t = 0: east_pillar + west_dome => 2
    assert_eq!(compiled.solids_at(0.0).len(), 2);
    // Dynamic capsule added at t = 1.60 => 3 solids
    assert_eq!(compiled.solids_at(2.0).len(), 3);
    // Dynamic capsule removed at t = 5.20 => back to 2 solids
    assert_eq!(compiled.solids_at(6.0).len(), 2);
    // Reverse time scrubbing returns identical state
    assert_eq!(compiled.solids_at(2.0).len(), 3);

    // Verify exact non-voxel SDF evaluation on west_dome sphere(-2.8, 1.2, 0.0; 1.0)
    let env_t0 = compiled.build_environment_at(0.0);
    assert!(env_t0.signed_distance(Vec3::new(-2.8, 1.2, 0.0)) < 0.0);
    assert!(env_t0.signed_distance(Vec3::new(0.0, 1.2, 0.0)) > 1.0);

    // Lower against real compiled .dmk spell
    let kir = compile_dmk_to_kir(DEMO_DMK).expect("spell_demo.dmk should compile");
    let bindings = demo_asset_bindings();
    let mut sim = SimulationWorld::new();
    compiled
        .load_kir_into_world_with_bindings(&mut sim, &kir, &bindings)
        .expect("kir should load into SimulationWorld");

    let replay = compiled.compile_replay_log(&sim);
    assert!(
        replay.len() >= 3,
        "expected voxel + split/kill HostEvents in ReplayLog, got {}",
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

    assert_eq!(
        extract_world_directive(DEMO_DMK).as_deref(),
        Some("arena_demo.world")
    );
    assert_eq!(
        resolve_world_binding(
            Some(Path::new("assets/spell_demo.dmk")),
            "spell_demo.dmk",
            DEMO_DMK,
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

spell mixed_attach {
    duration: 6.0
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
        .bind(BindingKind::Asset, "star_5", 2.0);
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
        .bind(BindingKind::Asset, "crescent", 13.0);
    let mut sim = SimulationWorld::new();
    let spawned = compiled_world
        .load_kir_into_world_with_bindings(&mut sim, &kir, &bindings)
        .expect("load touhou_phantasm");

    // 80 tilted-gyro amulets + 20 aimed butterflies + 12 parent hearts + (12 * 24 = 288) 3D sphere children = 400 units!
    assert_eq!(spawned.len(), 400);

    let replay = compiled_world.compile_replay_log(&sim);
    let mut env = compiled_world.build_environment_at(0.0);
    replay.replay_all(&mut sim, &mut env).expect("replay all");

    // Amulet 0 freezes at t = 0.75..1.75 (3 segments: fly -> freeze -> dash)
    assert_eq!(sim.units().seg_count[spawned[0].0 as usize], 3);
    let p_freeze_a = sim
        .eval_position_at(spawned[0], 1.0)
        .expect("eval")
        .expect("alive");
    let p_freeze_b = sim
        .eval_position_at(spawned[0], 1.5)
        .expect("eval")
        .expect("alive");
    assert!((p_freeze_a.x - p_freeze_b.x).abs() < 1e-6);
    assert!((p_freeze_a.z - p_freeze_b.z).abs() < 1e-6);
}
