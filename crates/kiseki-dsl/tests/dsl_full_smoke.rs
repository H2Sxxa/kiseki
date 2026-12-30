//! Smoke tests for `.dmk` v0.2 authoring hierarchy (`extern`, `shot`, `behavior`, `emitter`,
//! `@pose` + `main(...)`, `emit(...)`, `b1 + b2`, `s with b`, `on spell_time`, `on spawn`),
//! multi-pattern lowering, `arc` and `spline` curves, conflict detection, and v0.1 rejection.

use std::collections::HashMap;

use kiseki_dsl::{
    CompileBudget, DslError, MAX_COMPILED_INSTANCES, compile_dmk_to_kir, compile_dmk_to_program,
    compile_dmk_to_program_with_budget, compile_dmk_to_program_with_params,
};
use kiseki_ir::{CURRENT_SCHEMA_VERSION, KirProgram, PoseMode, TrajectoryPrimitive, TriggerRule};

#[test]
fn spell_emitter_multi_pattern_and_arc_spline_lowering() {
    let src = r#"
        shot orbit_orb {
            trajectory: arc(center: (0.0, 1.0, 0.0), radius: 2.5, angle: 0.0, omega: 120.0, vy: 0.4)
            sdf: sphere(0.2)
            lifetime: 6.0
            color: rgb(51, 230, 255)
            emissive: 1.5
        }

        shot spline_dart {
            trajectory: spline([(0.0, 0.0, 0.0), (2.0, 1.5, 0.0), (4.0, 0.0, 1.0)], duration: 2.0)
            sdf: sphere(0.15)
            color: rgb(255, 102, 51)
            emissive: 1.8
        }

        emitter fan_burst {
            repeat 5 fan(spread: 60.0, radius: 1.0, phase: -30.0): orbit_orb
        }

        emitter spiral_stream {
            repeat 8 spiral(turns: 1.5, radius_start: 0.5, radius_end: 2.5, dt: 0.1): spline_dart
        }

        emitter single_sniper {
            repeat 1 point(x: 0.0, y: 2.0, z: 0.0, yaw: 90.0): orbit_orb
        }

        main {
            phase opening {
                emit(fan_burst, at: 0.0, repeat: 2, every: 0.5, phase_step: 15.0)
                emit(single_sniper, at: 0.25)
            }
            phase climax {
                emit(spiral_stream, at: 1.0)
            }
        }
    "#;

    let program = compile_dmk_to_program(src).expect("compile full spell");

    assert_eq!(program.templates.len(), 3);
    assert!(matches!(
        program.templates[0].trajectory,
        TrajectoryPrimitive::CircularArc { .. }
    ));
    assert!(matches!(
        program.templates[1].trajectory,
        TrajectoryPrimitive::CubicHermite { .. }
    ));
    assert!(matches!(
        program.templates[2].trajectory,
        TrajectoryPrimitive::CubicHermite { .. }
    ));

    // fan_burst: 5 * 2 = 10, single_sniper: 1, spiral_stream: 8 * 2 = 16 -> Total 27.
    assert_eq!(program.total_instance_count().expect("count"), 27);
    let expanded = program.expand_all_spawns().expect("expand");
    assert_eq!(expanded.len(), 27);

    for pair in expanded[11..].chunks_exact(2) {
        assert_eq!(pair[0].t_origin, None);
        assert_eq!(pair[1].t_origin, Some(pair[0].t_birth));
        assert!((pair[1].t_birth - pair[0].t_birth - 1.0).abs() < 1e-12);
    }

    let bytes = compile_dmk_to_kir(src).expect("compile to kir");
    let decoded = KirProgram::decode(&bytes, CURRENT_SCHEMA_VERSION).expect("decode kir");
    assert_eq!(decoded, program);
}

#[test]
fn compile_time_instance_budget_rejects_pattern_explosion() {
    let overflow_count = (MAX_COMPILED_INSTANCES as u32) + 1;
    let src = format!(
        r#"
        shot tiny {{
            trajectory: static()
            sdf: sphere(0.1)
        }}

        emitter explode {{
            repeat {overflow_count} ring(radius: 1.0): tiny
        }}

        main {{
            emit(explode, at: 0.0)
        }}
        "#
    );

    let err = compile_dmk_to_program(&src).expect_err("must reject instance explosion");
    assert!(matches!(
        err,
        DslError::BudgetExceeded {
            resource: "instance",
            limit,
            ..
        } if limit == MAX_COMPILED_INSTANCES
    ));
}

#[test]
fn extern_manifest_and_main_params_roundtrip() {
    let valid = r#"
        extern {
            asset { bullet_mesh }
            material { additive_glow }
            tag { player, boss }
        }

        shot orb(spd) {
            trajectory: linear(spd)
            sdf: sphere(0.2)
            asset: bullet_mesh
        }

        emitter ring_em(s) {
            repeat 4 ring(radius: 1.0): s
        }

        @pose(horizontal)
        main(difficulty = 1.5, power) {
            emit(ring_em(orb(4.0 * difficulty * power)), at: 0.0)
        }
    "#;

    let mut overrides = HashMap::new();
    overrides.insert("power".to_owned(), 2.0);
    let program =
        compile_dmk_to_program_with_params(valid, CompileBudget::default(), &overrides)
            .expect("compile with extern and main params");
    assert_eq!(program.pose, PoseMode::Horizontal);
    assert_eq!(program.manifest.bindings.len(), 4);
    assert_eq!(program.manifest.required_tags, vec!["player", "boss"]);
    assert_eq!(
        program.templates[0].asset_symbol.as_deref(),
        Some("bullet_mesh")
    );

    let bytes = program.encode().expect("encode with manifest");
    let decoded = KirProgram::decode(&bytes, CURRENT_SCHEMA_VERSION).expect("decode manifest");
    assert_eq!(decoded.manifest, program.manifest);
    assert_eq!(decoded.pose, PoseMode::Horizontal);
}

#[test]
fn flagship_spell_assets_compile_cleanly() {
    let spells_dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/spells");
    let mut compiled_count = 0usize;
    for entry in std::fs::read_dir(spells_dir).expect("read assets/spells") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|e| e.to_str()) == Some("dmk") {
            let source = std::fs::read_to_string(&path).expect("read spell");
            let program = compile_dmk_to_program(&source)
                .unwrap_or_else(|e| panic!("spell {} failed to compile: {e}", path.display()));
            assert!(!program.templates.is_empty(), "{} has no templates", path.display());
            assert!(
                program.total_instance_count().expect("count") > 0,
                "{} has 0 instances",
                path.display()
            );
            compiled_count += 1;
        }
    }
    assert!(compiled_count >= 4, "expected at least 4 flagship spells");
}

#[test]
fn repeat_2048_sphere_and_1m_scale_compile_compactly_with_isomorphic_folding() {
    let sphere_2048 = r#"
        shot orb {
            trajectory: linear(6.0)
            sdf: sphere(0.15)
            lifetime: 5.0
        }

        emitter nova_2048 {
            repeat 2048 sphere(radius: 2.0): orb
        }

        main {
            emit(nova_2048, at: 0.0)
        }
    "#;
    let prog_2048 = compile_dmk_to_program(sphere_2048).expect("repeat 2048 sphere compiles");
    assert_eq!(prog_2048.templates.len(), 1);
    assert_eq!(prog_2048.emit_ops.len(), 1);
    assert_eq!(prog_2048.total_instance_count().expect("count"), 2048);
    let kir_2048 = prog_2048.encode().expect("encode 2048");
    assert!(
        kir_2048.len() < 512,
        "parametric 2048-sphere .kir should be tiny, got {} bytes",
        kir_2048.len()
    );

    let million_spell = r#"
        shot star {
            trajectory: linear(5.0)
            sdf: sphere(0.1)
            lifetime: 4.0
        }

        emitter nova {
            repeat 1000 sphere(radius: 1.5): star
        }

        main {
            phase flood {
                emit(nova, at: 0.0, repeat: 1000, every: 0.05, phase_step: 3.0)
            }
        }
    "#;
    let prog_1m = compile_dmk_to_program(million_spell).expect("1M spell compiles");
    assert_eq!(prog_1m.templates.len(), 1);
    assert_eq!(prog_1m.emit_ops.len(), 1);
    assert_eq!(prog_1m.total_instance_count().expect("count"), 1_000_000);
    let kir_1m = prog_1m.encode().expect("encode 1M");
    assert!(
        kir_1m.len() < 1024,
        "1M-instance .kir should be < 1 KB, got {} bytes",
        kir_1m.len()
    );
    let decoded = KirProgram::decode(&kir_1m, CURRENT_SCHEMA_VERSION).expect("decode 1M");
    assert_eq!(decoded, prog_1m);

    let err = compile_dmk_to_program_with_budget(
        sphere_2048,
        CompileBudget {
            max_instances: 1024,
            ..CompileBudget::default()
        },
    )
    .expect_err("custom tighter budget must reject 2048");
    assert!(matches!(
        err,
        DslError::BudgetExceeded {
            resource: "instance",
            actual: 2048,
            limit: 1024,
            ..
        }
    ));
}

#[test]
fn behavior_composition_spell_time_default_args_and_parameterized_emitters() {
    let src = r##"
        extern {
            asset { knife, diamond, beam_laser }
            anchor { staff_tip }
            tag { living, caster }
        }

        let BASE_SPEED = 8.0

        shot knife(hue = 218.0, scale = 1.10, lifetime = 5.2) {
            trajectory: linear(BASE_SPEED)
            sdf: sphere(0.20)
            scale: scale
            lifetime: lifetime
            color: hsv(hue, 0.90, 1.0)
            emissive: 2.3
            asset: knife
        }

        shot beam {
            trajectory: static()
            sdf: beam(length: 20.0, radius: 0.3)
            lifetime: envelope(4.0, telegraph: 0.6, expand: 0.15, collapse: 0.25)
            color: cycle([rgb(255, 255, 255), hex("#66E0FF")], freq: 4.0, mode: smooth)
            emissive: 3.2
            asset: beam_laser
            anchor: staff_tip
            hit: pierce
        }

        shot shard(hue = 46.0) {
            trajectory: linear(6.0)
            sdf: sphere(0.15)
            lifetime: 2.0
            color: hsv(hue, 0.85, 1.0)
            asset: diamond
        }

        behavior wall_bounce(restitution = 0.92, bounces = 3) {
            on wall_hit {
                reflect(restitution, bounces)
            }
        }

        behavior time_stop_homing(stop_at, relaunch_at, spd) {
            on spell_time(stop_at) {
                stop()
                emissive(2.9)
            }
            on spell_time(relaunch_at) {
                color(hsv(132.0, 0.90, 1.0))
                emissive(2.8)
                homing(living, spd)
            }
        }

        behavior spawn_aim(spd) {
            on spawn {
                homing(living, spd)
            }
        }

        behavior burst_at(delay, sub) {
            on time(delay) {
                burst(sub)
                kill()
            }
        }

        emitter shard_burst(hue) {
            repeat 4 sphere(radius: 0.2): shard(hue)
        }

        emitter knife_ring(s, b, count = 8) {
            repeat count ring(radius: 1.0): s with b
        }

        @pose(look)
        main(seed = 0.0) {
            phase knives {
                let blue = knife()
                let red = knife(hue: 354.0, scale: 1.15)
                let combo = wall_bounce() + time_stop_homing(1.80, 2.60, 14.0)
                emit(knife_ring(blue, combo), at: 0.20, repeat: 2, every: 0.40)
                emit(red with spawn_aim(12.0) + burst_at(0.50, shard_burst(48.0)), at: 0.10)
            }
            phase laser {
                emit(beam, at: 1.0)
            }
        }
    "##;

    let program = compile_dmk_to_program(src).expect("compile full v0.2 showcase");
    // Wave 0 at t=0.20 -> spell_time(1.80) becomes local_t=1.60
    // Wave 1 at t=0.60 -> spell_time(1.80) becomes local_t=1.20
    assert!(program.templates.iter().any(|t| {
        t.triggers
            .iter()
            .any(|r| matches!(r, TriggerRule::TimedPatch { at_local_t, .. } if (*at_local_t - 1.60).abs() < 1e-6))
    }));
    assert!(program.templates.iter().any(|t| {
        t.triggers
            .iter()
            .any(|r| matches!(r, TriggerRule::TimedPatch { at_local_t, .. } if (*at_local_t - 1.20).abs() < 1e-6))
    }));
    // `on spawn { homing(...) }` lowers to `at_local_t == 0.0`
    assert!(program.templates.iter().any(|t| {
        t.triggers
            .iter()
            .any(|r| matches!(r, TriggerRule::Homing { at_local_t, .. } if *at_local_t == 0.0))
    }));
    // `beam` has envelope and color_cycle
    assert!(program.templates.iter().any(|t| t.envelope.is_some() && t.color_cycle.is_some()));

    let bytes = program.encode().expect("encode v0.2");
    let decoded = KirProgram::decode(&bytes, CURRENT_SCHEMA_VERSION).expect("decode v0.2");
    assert_eq!(decoded, program);
}

#[test]
fn trigger_conflicts_and_invalid_spell_time_are_diagnosed() {
    // Two behaviors writing `emissive` at the exact same timestamp must fail with TriggerConflict.
    let conflict_src = r#"
        shot orb {
            trajectory: linear(5.0)
            sdf: sphere(0.2)
            lifetime: 4.0
        }
        behavior a {
            on time(1.0) {
                emissive(2.0)
            }
        }
        behavior b {
            on time(1.0) {
                emissive(3.0)
            }
        }
        main {
            emit(orb with a + b, at: 0.0)
        }
    "#;
    let err = compile_dmk_to_program(conflict_src).expect_err("must reject emissive conflict");
    assert!(matches!(err, DslError::TriggerConflict { .. }));

    // Disjoint fields at the same timestamp must merge cleanly!
    let disjoint_src = r#"
        shot orb {
            trajectory: linear(5.0)
            sdf: sphere(0.2)
            lifetime: 4.0
        }
        behavior a {
            on time(1.0) {
                stop()
            }
        }
        behavior b {
            on time(1.0) {
                emissive(3.0)
            }
        }
        main {
            emit(orb with a + b, at: 0.0)
        }
    "#;
    let prog = compile_dmk_to_program(disjoint_src).expect("disjoint merge succeeds");
    assert_eq!(prog.templates[0].triggers.len(), 1);

    // `on spell_time(t)` <= spawn time must be rejected.
    let past_spell_time = r#"
        shot orb {
            trajectory: linear(5.0)
            sdf: sphere(0.2)
            lifetime: 4.0
        }
        behavior freeze {
            on spell_time(1.0) {
                stop()
            }
        }
        main {
            emit(orb with freeze, at: 1.5)
        }
    "#;
    assert!(compile_dmk_to_program(past_spell_time).is_err());
}

#[test]
fn legacy_v01_syntax_is_rejected() {
    let legacy_cases = [
        // Legacy `import asset`
        "import asset { orb }\nshot s { trajectory: linear(1.0)\n sdf: sphere(0.1) }\nmain { emit(s, at: 0.0) }",
        // Legacy `pattern <name>`
        "shot s { trajectory: linear(1.0)\n sdf: sphere(0.1) }\npattern p { emit(s, at: 0.0) }",
        // Legacy `on` inside `shot`
        "shot s { trajectory: linear(1.0)\n sdf: sphere(0.1)\n on time(1.0) { stop() } }\nmain { emit(s, at: 0.0) }",
        // Legacy `aim:` inside `shot`
        "shot s { trajectory: linear(1.0)\n sdf: sphere(0.1)\n aim: player, 8.0 }\nmain { emit(s, at: 0.0) }",
        // Legacy `color_cycle:` field
        "shot s { trajectory: linear(1.0)\n sdf: sphere(0.1)\n color_cycle: [rgb(255,0,0), rgb(0,0,255)], freq: 1.0 }\nmain { emit(s, at: 0.0) }",
        // Legacy `envelope:` field
        "shot s { trajectory: linear(1.0)\n sdf: sphere(0.1)\n envelope: (telegraph: 0.5) }\nmain { emit(s, at: 0.0) }",
        // Legacy `key: value` inside `on` block
        "shot s { trajectory: linear(1.0)\n sdf: sphere(0.1) }\nbehavior b { on time(1.0) { speed_scale: 0.0 } }\nmain { emit(s with b, at: 0.0) }",
        // Legacy `pose:` inside `main`
        "shot s { trajectory: linear(1.0)\n sdf: sphere(0.1) }\nmain { pose: look\n emit(s, at: 0.0) }",
        // Legacy multi-line `repeat { emit(...) }`
        "shot s { trajectory: linear(1.0)\n sdf: sphere(0.1) }\nemitter e { repeat 4 ring(radius: 1.0) {\n emit(s)\n } }\nmain { emit(e, at: 0.0) }",
    ];
    for (idx, src) in legacy_cases.iter().enumerate() {
        assert!(
            compile_dmk_to_program(src).is_err(),
            "legacy v0.1 case #{idx} should have been rejected:\n{src}"
        );
    }
}

#[test]
fn anonymous_behaviors_envelope_invariant_and_unused_extern_warnings() {
    // 1. Single-line & multi-line anonymous behaviors + `speed_scale` / `omega_scale`.
    let anon_src = r#"
        extern {
            asset { orb_glow, unused_asset }
            anchor { unused_anchor }
            tag { living, unused_tag }
        }

        shot orb {
            trajectory: linear(6.0)
            sdf: sphere(0.2)
            lifetime: 4.0
            asset: orb_glow
        }

        emitter child_ring {
            repeat 4 ring(radius: 0.3): orb
        }

        behavior base_bounce {
            on wall_hit {
                reflect(0.9, 2)
            }
        }

        emitter launcher {
            repeat 6 ring(radius: 1.0): orb with { on time(0.8) { burst(child_ring) } }
        }

        main {
            let timed = orb with base_bounce + {
                on time(0.5) {
                    speed_scale(0.0)
                    emissive(2.8)
                }
                on time(1.2) {
                    speed_scale(1.5)
                    homing(living, 10.0)
                }
            }
            emit(launcher, at: 0.0)
            emit(timed, at: 0.2)
        }
    "#;
    let prog = compile_dmk_to_program(anon_src).expect("anonymous behaviors compile cleanly");
    assert!(!prog.burst_ops.is_empty());

    let warnings = kiseki_dsl::lint_dmk(anon_src).expect("lint succeeds");
    assert_eq!(warnings.len(), 3, "expected 3 unused extern warnings, got {warnings:?}");
    assert!(warnings.iter().any(|w| w.message.contains("unused_asset")));
    assert!(warnings.iter().any(|w| w.message.contains("unused_anchor")));
    assert!(warnings.iter().any(|w| w.message.contains("unused_tag")));

    // 2. Envelope invariant: telegraph + expand + collapse > total must fail at compile time.
    let bad_env = r#"
        shot bad_beam {
            trajectory: static()
            sdf: beam(length: 10.0, radius: 0.5)
            lifetime: envelope(1.0, telegraph: 0.6, expand: 0.3, collapse: 0.3)
        }
        main {
            emit(bad_beam, at: 0.0)
        }
    "#;
    let err = compile_dmk_to_program(bad_env).expect_err("must reject overflowing envelope");
    assert!(err.to_string().contains("exceed total lifetime"));
}

#[test]
fn unified_let_for_if_else_and_vec3_arithmetic() {
    let src = r#"
        let BASE_VEL = (4.0, 0.0, 0.0)
        let GRAV = (0.0, -6.0, 0.0)
        let LIFT = (0.0, 2.0, 0.0)

        shot smart_orb(hue, boost) {
            let v = BASE_VEL * boost + LIFT
            trajectory: accel(vel: v, acc: GRAV * 0.5)
            sdf: sphere(0.2)
            lifetime: 4.0
            color: hsv(hue, 0.85, 1.0)
        }

        emitter child_ring {
            repeat 4 ring(radius: 0.2): smart_orb(190.0, 1.0)
        }

        behavior multi_burst(n, fast_mode) {
            let step = 0.25
            for k in 1..n {
                on time(k * step) {
                    let extra = 0.5 * k
                    if fast_mode > 0 {
                        speed(10.0 + extra)
                    } else {
                        burst(child_ring)
                    }
                }
            }
        }

        emitter wave_em(idx) {
            if idx % 3 == 1 {
                repeat 6 ring(radius: 1.0): smart_orb(52.0, 1.5) with multi_burst(3, 1)
            } else if idx % 3 == 2 {
                repeat 6 ring(radius: 1.0): smart_orb(285.0, 1.2) with multi_burst(3, 0)
            } else {
                repeat 6 ring(radius: 1.0): smart_orb(195.0, 1.0)
            }
        }

        main {
            let base_origin = (0.0, 1.0, 0.0)
            for w in 0..3 {
                let offset = base_origin + (0.0, 0.5, 0.0) * w
                if w == 0 || w == 2 {
                    emit(wave_em(w), at: w * 0.5, origin: offset)
                } else {
                    emit(wave_em(w), at: w * 0.5, origin: -offset)
                }
            }
        }
    "#;
    let prog = compile_dmk_to_program(src).expect("let/for/if/vec3 compiles cleanly");
    assert_eq!(prog.templates.len(), 4);
    assert!(!prog.burst_ops.is_empty());
}

#[test]
fn formula_fn_if_expr_vec3_primitives_and_inclusive_range() {
    let src = r#"
        fn ease_out(t) = 1.0 - (1.0 - t) * (1.0 - t)
        fn polar(r, deg) = (r * cos_deg(deg), 0.0, r * sin_deg(deg))
        fn mid(a, b) = (a + b) * 0.5

        let UP = (0.0, 1.0, 0.0)
        let FWD = (0.0, 0.0, 1.0)
        let RIGHT = cross(UP, FWD)
        let UNIT_DIAG = norm((3.0, 4.0, 0.0))
        let DIAG_LEN = len((3.0, 4.0, 0.0))
        let DOT_CHECK = dot(RIGHT, (1.0, 0.0, 0.0))

        shot formula_orb(vel_vec, hue) {
            trajectory: linear(vel_vec)
            sdf: sphere(0.2)
            lifetime: 3.0 + ease_out(0.5)
            color: hsv(hue, 0.9, 1.0)
        }

        main {
            let cyan = hsv(195.0, 0.9, 1.0)
            let p = polar(2.0, 90.0)
            let m = mid((2.0, 0.0, 0.0), (0.0, 4.0, 0.0))
            for i in -2..=2 {
                let sign_dir = if i >= 0 { 1.0 } else { -1.0 }
                let hue = if i < 0 { 200.0 } else if i == 0 { 60.0 } else { 340.0 }
                let spd = (if i % 2 == 0 { 8.0 } else { 5.0 }) + DIAG_LEN * 0.2 + DOT_CHECK
                let v = UNIT_DIAG * (spd * sign_dir) + (p.z, m.y * 0.1, (RIGHT + FWD).x)
                emit(formula_orb(v, hue), at: (i + 2) * 0.2, origin: polar(1.5, i * 30.0))
            }
        }
    "#;
    let prog = compile_dmk_to_program(src).expect("formula fn / if-expr / vec3 primitives compile");
    // -2..=2 produces 5 iterations, each with a distinct velocity/hue combination.
    assert_eq!(prog.emit_ops.len(), 5);
    assert_eq!(prog.templates.len(), 5);
    // ease_out(0.5) = 0.75 -> lifetime = 3.75
    assert!((prog.templates[0].lifetime - 3.75).abs() < 1e-9);

    // Recursion guard must reject infinite fn recursion cleanly.
    let bad = r#"
        fn loop_fn(x) = loop_fn(x + 1)
        shot s {
            trajectory: linear(loop_fn(1.0))
            sdf: sphere(0.2)
            lifetime: 1.0
        }
        main {
            emit(s, at: 0.0)
        }
    "#;
    let err = compile_dmk_to_program(bad).expect_err("recursive fn must fail");
    assert!(err.to_string().contains("nesting depth"));
}

#[test]
fn unified_positional_and_named_call_arguments() {
    let src = r##"
        extern {
            tag { living }
        }
        shot acc_shot {
            trajectory: accel((12.0, 0.0, 0.0), (-4.0, 0.0, 0.0))
            sdf: warp(sphere(0.2), 1.5)
            lifetime: envelope(4.0, 0.5, 0.2, 0.3)
            color: cycle([hex("#FF334D"), hex("#33CCFF")], 2.0, step)
        }
        shot arc_shot {
            trajectory: arc(2.5, 120.0, vy: 0.3)
            sdf: capsule((0.0, 0.0, 0.0), (2.0, 0.0, 0.0), 0.15)
            lifetime: 3.0
        }
        behavior b {
            on enter(living, radius: 2.5) {
                speed_scale(0.25)
            }
            on time(0.5) {
                homing(living, speed: 9.0)
            }
        }
        emitter e {
            repeat 8 ring(1.2, 15.0): acc_shot with b
            repeat 4 fan(60.0, 1.0, phase: -30.0): arc_shot
        }
        main {
            emit(e, 0.0, repeat: 2, every: 0.5)
            emit(acc_shot, 1.0, 1, 0.0, 45.0)
        }
    "##;
    let prog = compile_dmk_to_program(src).expect("unified positional+named args compile cleanly");
    assert_eq!(prog.emit_ops.len(), 3);

    // Positional argument after named argument must be rejected clearly.
    let bad = r#"
        shot s {
            trajectory: accel(vel: (12.0, 0.0, 0.0), (-4.0, 0.0, 0.0))
            sdf: sphere(0.2)
            lifetime: 2.0
        }
        main { emit(s, 0.0) }
    "#;
    let err = compile_dmk_to_program(bad).expect_err("positional after named must fail");
    assert!(err.to_string().contains("cannot follow a named argument"));
}

#[test]
fn first_class_lists_spread_indexing_and_for_in_compile_cleanly() {
    let src = r##"
        let warm = [hex("#FF4B6E"), hex("#FFB84D")]
        let cool = [hex("#4DA6FF")]
        let palette = [...warm, ...cool, hex("#FFFFFF")]
        let intro = [(0.0, 0.0, 0.0), (2.0, 1.0, 0.0)]
        let path = [...intro, (5.0, 0.0, 0.0)]
        let speeds = [4.0, 6.0, 8.0]

        shot jewel(c, spd) {
            trajectory: linear(spd)
            sdf: sphere(0.2)
            lifetime: 3.0
            color: c
        }

        shot curved {
            trajectory: spline(path, duration: 2.0)
            sdf: sphere(0.25)
            lifetime: 3.0
            color: cycle(palette, freq: 1.5, mode: smooth)
        }

        main {
            let n = len(palette)
            for i in 0..n {
                emit(jewel(palette[i], speeds[i % len(speeds)]), at: i * 0.1, yaw: i * 30.0)
            }
            for c in [...warm, hex("#A0FFE0")] {
                emit(jewel(c, [5.0, 7.0][1]), at: 1.0)
            }
            emit(curved, at: 1.5)
        }
    "##;
    let prog = compile_dmk_to_program(src).expect("list/spread/index/for-in should compile");
    // 4 from first loop + 3 from second loop + 1 curved = 8 emits
    assert_eq!(prog.emit_ops.len(), 8);

    // Out-of-bounds index must fail with clear diagnostic.
    let oob = r#"
        let xs = [1.0, 2.0]
        shot s {
            trajectory: linear(xs[2])
            sdf: sphere(0.2)
            lifetime: 1.0
        }
        main { emit(s, 0.0) }
    "#;
    let err = compile_dmk_to_program(oob).expect_err("oob index must fail");
    assert!(err.to_string().contains("out of bounds"), "got: {err}");

    // Spread on non-list must fail clearly.
    let bad_spread = r#"
        let x = 5.0
        let xs = [...x, 1.0]
        shot s {
            trajectory: linear(xs[0])
            sdf: sphere(0.2)
            lifetime: 1.0
        }
        main { emit(s, 0.0) }
    "#;
    let err = compile_dmk_to_program(bad_spread).expect_err("spread non-list must fail");
    assert!(err.to_string().contains("not a list"), "got: {err}");

    // Namespaced list.* helpers must work cleanly without colliding with local `range`/`fill`/`rev` vars.
    let ns_src = r##"
        let range = 12.0
        let warm = [hex("#FF4B6E"), hex("#FFB84D"), hex("#FFE066")]
        let pingpong = [...warm, ...list.rev(warm)]
        let four = list.slice(pingpong, 0, 4)
        let angles = list.range(-60, 61, 30)
        let repeated = list.fill(hex("#4DA6FF"), 3)

        shot orb(c, spd) {
            trajectory: linear(spd)
            sdf: sphere(0.2)
            lifetime: 3.0
            color: c
        }

        shot rainbow {
            trajectory: linear(range)
            sdf: sphere(0.2)
            lifetime: 3.0
            color: cycle(four, freq: 1.5, mode: smooth)
        }

        main {
            let n = list.len(angles)
            for i in 0..n {
                emit(orb(repeated[i % list.len(repeated)], list.range(4, 10, 2)[i % 3]), at: i * 0.1, yaw: angles[i])
            }
            emit(rainbow, at: 1.0)
        }
    "##;
    let ns_prog = compile_dmk_to_program(ns_src).expect("list.* namespace helpers should compile");
    // 5 angles (-60, -30, 0, 30, 60) + 1 rainbow = 6 emits
    assert_eq!(ns_prog.emit_ops.len(), 6);
}

#[test]
fn first_class_sdf_and_trajectory_values_compile_cleanly() {
    let src = r#"
        let rice_sdf = sphere(0.14)
        let merged_sdf = union(rice_sdf, beam(1.2, 0.08))
        let slow_drop = accel((6.0, 2.0, 0.0), (0.0, -3.0, 0.0))
        let trajs = [linear(8.0), slow_drop]

        shot custom_bullet(hitbox, path) {
            trajectory: path
            sdf: hitbox
            lifetime: 3.0
        }

        main {
            emit(custom_bullet(rice_sdf, trajs[0]), at: 0.0)
            emit(custom_bullet(merged_sdf, trajs[1]), at: 0.5)
        }
    "#;
    let prog = compile_dmk_to_program(src).expect("first-class sdf/trajectory should compile");
    assert_eq!(prog.emit_ops.len(), 2);
}

#[test]
fn inline_shot_field_overrides_compile_and_dedup_cleanly() {
    let src = r##"
        shot base_jewel {
            trajectory: linear(8.0)
            sdf: sphere(0.2)
            lifetime: 3.0
            color: hex("#FF4B6E")
        }

        behavior slow_down {
            on time(0.5) { speed_scale(0.4) }
        }

        main {
            let palette = [hex("#FF4B6E"), hex("#4DA6FF")]
            for i in 0..4 {
                let c = palette[i % 2]
                emit(base_jewel { color: c, scale: 1.4 } with slow_down, at: i * 0.2, yaw: i * 90.0)
            }
            let giant = base_jewel { scale: 2.0, lifetime: 5.0 }
            emit(giant, at: 1.0)
        }
    "##;
    let prog = compile_dmk_to_program(src).expect("inline shot overrides should compile");
    assert_eq!(prog.emit_ops.len(), 5);
}

#[test]
fn relative_use_module_imports_and_cycle_detection() {
    use std::collections::HashMap;
    use kiseki_dsl::{
        CompileBudget, MemoryModuleResolver, compile_dmk_to_program_with_resolver,
    };

    let mut resolver = MemoryModuleResolver::new();
    resolver.insert(
        "shared/shapes.dmk",
        r##"
        let rice_sdf = sphere(0.14)
        let palette = [hex("#FF4B6E"), hex("#4DA6FF")]
        "##,
    );
    resolver.insert(
        "shared/bullets.dmk",
        r##"
        use { rice_sdf, palette } from "./shapes"

        extern {
            asset { orb_glow }
        }

        shot base_orb(spd = 8.0) {
            trajectory: linear(spd)
            sdf: rice_sdf
            lifetime: 3.0
            color: palette[0]
            asset: orb_glow
        }

        behavior slow_brake {
            on time(0.5) { speed_scale(0.3) }
        }

        emitter star_ring {
            repeat 6 ring(1.0, 0.0): base_orb(7.0)
        }
        "##,
    );

    let main_src = r##"
        use base_orb from "../shared/bullets"
        use { slow_brake, star_ring } from "../shared/bullets"
        use * from "../shared/shapes"

        main {
            emit(base_orb(9.5) { color: palette[1] } with slow_brake, at: 0.0)
            emit(star_ring, at: 0.5)
        }
    "##;

    let prog = compile_dmk_to_program_with_resolver(
        main_src,
        "spells/test_spell.dmk",
        CompileBudget::default(),
        &HashMap::new(),
        &resolver,
    )
    .expect("relative use imports should compile");
    assert_eq!(prog.emit_ops.len(), 2);

    // Missing symbol must fail clearly.
    let bad_sym = r#"
        use nonexistent from "../shared/bullets"
        main {}
    "#;
    let err = compile_dmk_to_program_with_resolver(
        bad_sym,
        "spells/test_spell.dmk",
        CompileBudget::default(),
        &HashMap::new(),
        &resolver,
    )
    .expect_err("missing symbol must fail");
    assert!(err.to_string().contains("not found in imported module"), "got: {err}");

    // Circular import must be detected cleanly.
    let mut cyc = MemoryModuleResolver::new();
    cyc.insert("a.dmk", "use * from \"./b\"\nlet x = 1.0\n");
    cyc.insert("b.dmk", "use * from \"./a\"\nlet y = 2.0\n");
    let err = compile_dmk_to_program_with_resolver(
        "use * from \"./a\"\nmain {}\n",
        "entry.dmk",
        CompileBudget::default(),
        &HashMap::new(),
        &cyc,
    )
    .expect_err("circular import must fail");
    assert!(err.to_string().contains("circular module import"), "got: {err}");
}

#[test]
fn on_expire_and_on_every_events_compile_cleanly() {
    let src = r##"
        shot petal {
            trajectory: linear(6.0)
            sdf: sphere(0.18)
            lifetime: 2.0
            color: hex("#FF80B0")
        }

        emitter petal_bloom {
            repeat 8 ring(0.5, 0.0): petal
        }

        shot firework_core {
            trajectory: linear(5.0)
            sdf: sphere(0.28)
            lifetime: 1.5
            color: hex("#FFD940")
        }

        behavior pulse_and_bloom {
            on every(0.4) {
                turn(25.0)
            }
            on expire {
                burst(petal_bloom)
            }
        }

        main {
            emit(firework_core with pulse_and_bloom, at: 0.0)
            emit(firework_core { lifetime: 2.2 } with pulse_and_bloom, at: 0.5)
        }
    "##;
    let prog = compile_dmk_to_program(src).expect("on expire + on every should compile");
    assert_eq!(prog.emit_ops.len(), 2);
    assert!(!prog.burst_ops.is_empty());

    // burst inside on every must be rejected cleanly.
    let bad = r#"
        shot p {
            trajectory: linear(5.0)
            sdf: sphere(0.2)
            lifetime: 2.0
        }
        emitter e {
            repeat 4 ring(0.5, 0.0): p
        }
        behavior b {
            on every(0.5) { burst(e) }
        }
        main {
            emit(p with b, at: 0.0)
        }
    "#;
    let err = compile_dmk_to_program(bad).expect_err("burst in on every must fail");
    assert!(err.to_string().contains("cannot be used inside 'on every"), "got: {err}");
}

#[test]
fn typed_parameters_and_let_bindings_compile_and_reject_mismatches() {
    let valid = r##"
        extern {
            asset { orb, knife }
            tag { living, caster }
        }

        let PALETTE: list<color> = [hsv(200.0, 0.9, 1.0), hex("#FF4080")]
        let BASE_SDF: sdf = sphere(0.22)
        let BASE_TRAJ: trajectory = linear(6.5)

        fn orbit_dir(deg: num, lift: num = 0.0) -> vec3 = (cos_deg(deg), lift, sin_deg(deg))
        fn scaled_speed(base: num, k: num = 1.5) -> num = base * k

        shot orb {
            trajectory: BASE_TRAJ
            sdf: BASE_SDF
            lifetime: 2.0
            color: PALETTE[0]
            asset: orb
        }

        shot styled_bullet(
            col: color = PALETTE[1],
            mesh: asset = orb,
            shape: sdf = BASE_SDF,
            spd: num = 7.0,
        ) {
            trajectory: linear(spd)
            sdf: shape
            lifetime: 2.5
            color: col
            asset: mesh
        }

        behavior seek_target(delay: num, target: tag = living, spd: num = 10.0) {
            on time(delay) {
                homing(target, spd)
            }
        }

        emitter typed_ring(s: shot, b: behavior, count: num = 8, palette: list<color> = PALETTE) {
            let accent: color = palette[0]
            let s2: shot = s { color: accent }
            repeat count ring(radius: 1.0): s2 with b
        }

        main(intensity: num = 1.0) {
            let dir: vec3 = orbit_dir(45.0)
            let b: behavior = seek_target(0.6, target: living, spd: scaled_speed(8.0) * intensity)
            let s: shot = styled_bullet(mesh: knife, spd: 8.0)
            emit(typed_ring(s, b, count: 6), at: 0.0, origin: dir)
        }
    "##;
    let prog = compile_dmk_to_program(valid).expect("typed parameters should compile cleanly");
    assert_eq!(prog.spawns.len(), 6);

    // Passing a color where `num` is expected fails at the call site.
    let bad_num = r#"
        shot p(spd: num) {
            trajectory: linear(spd)
            sdf: sphere(0.2)
            lifetime: 2.0
        }
        main { emit(p(hsv(120.0, 1.0, 1.0)), at: 0.0) }
    "#;
    let err = compile_dmk_to_program(bad_num).expect_err("color for num must fail");
    assert!(err.to_string().contains("expected 'num', found 'color'"), "got: {err}");

    // Typo identifier passed to `shot` parameter fails immediately instead of becoming a Symbol.
    let bad_typo = r#"
        emitter ring_of(s: shot) {
            repeat 4 ring(1.0): s
        }
        main { emit(ring_of(nonexistent_shot), at: 0.0) }
    "#;
    let err = compile_dmk_to_program(bad_typo).expect_err("typo for shot must fail");
    assert!(
        err.to_string().contains("expected 'shot', found unknown identifier 'nonexistent_shot'"),
        "got: {err}"
    );

    // Undeclared asset symbol rejected at call site when parameter is typed `asset`.
    let bad_asset = r#"
        extern { asset { knife } }
        shot p(mesh: asset) {
            trajectory: linear(5.0)
            sdf: sphere(0.2)
            lifetime: 2.0
            asset: mesh
        }
        main { emit(p(missing_mesh), at: 0.0) }
    "#;
    let err = compile_dmk_to_program(bad_asset).expect_err("undeclared asset must fail");
    assert!(err.to_string().contains("undeclared asset binding 'missing_mesh'"), "got: {err}");

    // Typed list element mismatch rejected.
    let bad_list = r#"
        let colors: list<color> = [hsv(0.0, 1.0, 1.0), 42.0]
        shot p { trajectory: linear(5.0) sdf: sphere(0.2) lifetime: 2.0 }
        main { emit(p, at: 0.0) }
    "#;
    let err = compile_dmk_to_program(bad_list).expect_err("num inside list<color> must fail");
    assert!(err.to_string().contains("expected 'color', found 'num'"), "got: {err}");

    // `fn` return type mismatch rejected.
    let bad_fn_ret = r#"
        fn dir(a: num) -> vec3 = (cos_deg(a), 0.0, sin_deg(a))
        let x: num = dir(0.0)
        shot p {
            trajectory: linear(5.0)
            sdf: sphere(0.2)
            lifetime: 2.0
        }
        main { emit(p, at: 0.0) }
    "#;
    let err = compile_dmk_to_program(bad_fn_ret).expect_err("vec3 fn in num context must fail");
    assert!(
        err.to_string().contains("expected 'num', found 'vec3'")
            || err.to_string().contains("returns 'vec3'"),
        "got: {err}"
    );

    // Non-num type on `main(...)` parameter rejected.
    let bad_main = r#"
        shot p {
            trajectory: linear(5.0)
            sdf: sphere(0.2)
            lifetime: 2.0
        }
        main(col: color) { emit(p, at: 0.0) }
    "#;
    let err = compile_dmk_to_program(bad_main).expect_err("non-num main param must fail");
    assert!(err.to_string().contains("only supports type 'num'"), "got: {err}");
}
