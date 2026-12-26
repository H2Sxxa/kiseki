//! Smoke tests for full `.dmk` authoring hierarchy (`spell`, `emitter`, `shot`),
//! multi-pattern lowering (`point`, `ring`, `fan`, `spiral`), `arc` and `spline` curves,
//! and compile-time resource budget enforcement.

use kiseki_dsl::{
    CompileBudget, DslError, MAX_COMPILED_INSTANCES, compile_dmk_to_kir, compile_dmk_to_program,
    compile_dmk_to_program_with_budget,
};
use kiseki_ir::{CURRENT_SCHEMA_VERSION, KirProgram, TrajectoryPrimitive};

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
            repeat 5 fan(spread: 60.0, radius: 1.0, phase: -30.0) {
                emit(orbit_orb)
            }
        }

        emitter spiral_stream {
            repeat 8 spiral(turns: 1.5, radius_start: 0.5, radius_end: 2.5, dt: 0.1) {
                emit(spline_dart)
            }
        }

        emitter single_sniper {
            repeat 1 point(x: 0.0, y: 2.0, z: 0.0, yaw: 90.0) {
                emit(orbit_orb)
            }
        }

        pattern boss_card {
            phase opening {
                emit fan_burst(at: 0.0, repeat: 2, every: 0.5, phase_step: 15.0)
                emit single_sniper(at: 0.25)
            }
            phase climax {
                emit spiral_stream(at: 1.0)
            }
        }
    "#;

    let program = compile_dmk_to_program(src).expect("compile full spell");

    // Isomorphic template folding:
    // 1 CircularArc template (orbit_orb) + 2 CubicHermite segments (spline_dart) = 3 shared templates!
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

    // Spawns:
    // fan_burst: 5 * 2 waves = 10
    // single_sniper: 1
    // spiral_stream: 8 instances * 2 spline segments = 16
    // Total = 27 spawns.
    assert_eq!(program.total_instance_count().expect("count"), 27);
    let expanded = program.expand_all_spawns().expect("expand");
    assert_eq!(expanded.len(), 27);

    // Every spline continuation segment must record the shot's original emission time
    // in `t_origin` so moving `BirthSampledAnchor` origins stay continuous across knots.
    for pair in expanded[11..].chunks_exact(2) {
        assert_eq!(pair[0].t_origin, None);
        assert_eq!(pair[1].t_origin, Some(pair[0].t_birth));
        assert!((pair[1].t_birth - pair[0].t_birth - 1.0).abs() < 1e-12);
    }

    // Binary .kir round-trip must be bit-identical.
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

        repeat {overflow_count} ring(radius: 1.0) {{
            emit(tiny)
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
fn import_manifest_emits_and_rejects_legacy_bindings_syntax() {
    let valid = r#"
        import asset { bullet_mesh }
        import material { additive_glow }
        import parameter { difficulty = 1.5 }
        import tag { player, boss }

        shot orb {
            trajectory: static()
            sdf: sphere(0.2)
        }

        repeat 4 ring(radius: 1.0) {
            emit(orb)
        }
    "#;

    let program = compile_dmk_to_program(valid).expect("compile with imports");
    assert_eq!(program.manifest.bindings.len(), 3);
    assert_eq!(program.manifest.required_tags, vec!["player", "boss"]);

    let bytes = compile_dmk_to_kir(valid).expect("encode with manifest");
    let decoded = KirProgram::decode(&bytes, CURRENT_SCHEMA_VERSION).expect("decode manifest");
    assert_eq!(decoded.manifest, program.manifest);

    // Legacy `bindings {}` syntax is removed in v1.
    let legacy = r#"
        bindings {
            optional parameter difficulty = 1.5
        }
        shot orb {
            trajectory: static()
            sdf: sphere(0.2)
        }
    "#;
    assert!(compile_dmk_to_program(legacy).is_err());
}

#[test]
fn flagship_spell_assets_compile_cleanly() {
    let spells = [
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/spells/starter.dmk"),
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/spells/master_spark.dmk"),
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/spells/touhou_phantasm.dmk"),
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/spells/sentinel_prism.dmk"),
    ];
    for path in spells {
        let source = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
        let program =
            compile_dmk_to_program(&source).unwrap_or_else(|e| panic!("compile {path}: {e}"));
        assert!(!program.templates.is_empty(), "{path} has no templates");
        assert!(
            program.total_instance_count().expect("count") > 0,
            "{path} has 0 instances"
        );
    }
}

#[test]
fn repeat_2048_sphere_and_1m_scale_compile_compactly_with_isomorphic_folding() {
    let sphere_2048 = r#"
        shot orb {
            trajectory: linear(6.0)
            sdf: sphere(0.15)
            lifetime: 5.0
        }

        repeat 2048 sphere(radius: 2.0) {
            emit(orb)
        }
    "#;
    let prog_2048 = compile_dmk_to_program(sphere_2048).expect("repeat 2048 sphere compiles");
    // 3D sphere pitch is preserved per-instance via EmitOp, not cloned into 2048 templates!
    assert_eq!(prog_2048.templates.len(), 1);
    assert_eq!(prog_2048.emit_ops.len(), 1);
    assert_eq!(prog_2048.total_instance_count().expect("count"), 2048);
    let kir_2048 = prog_2048.encode().expect("encode 2048");
    assert!(
        kir_2048.len() < 512,
        "parametric 2048-sphere .kir should be tiny, got {} bytes",
        kir_2048.len()
    );

    // Full 1,000,000-instance spell: 1000 waves * 1000 sphere bullets = 1,000,000 units!
    let million_spell = r#"
        shot star {
            trajectory: linear(5.0)
            sdf: sphere(0.1)
            lifetime: 4.0
        }

        emitter nova {
            repeat 1000 sphere(radius: 1.5) {
                emit(star)
            }
        }

        pattern million_danmaku {
            phase flood {
                emit nova(at: 0.0, repeat: 1000, every: 0.05, phase_step: 3.0)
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

    // Custom CompileBudget override rejects tighter caps cleanly.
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
fn let_constants_shot_inheritance_reset_and_unified_trigger_blocks() {
    let src = r##"
        import tag { player, caster }

        let SPEED = 8.0
        let HALF_SPEED = SPEED / 2.0
        let RING_COUNT = 6 * 2
        let SPLIT_T = 0.5 + 0.25

        shot child_spark {
            trajectory: linear(HALF_SPEED)
            sdf: sphere(0.15)
            lifetime: 2.0
            color: hex("#FFDB3D")
        }

        emitter spark_ring {
            repeat 4 ring(radius: 0.2, at: 0.0): child_spark
        }

        shot base_orb {
            trajectory: linear(SPEED)
            sdf: sphere(0.25)
            lifetime: 5.0
            color: rgb(255, 128, 51)
            color_cycle: [hex("#FF1F1F"), hex("#FFF52E")], freq: 8.0, mode: step
            emissive: 1.5
            on enter(player & !caster, 2.5) {
                speed_scale: 0.2
                accel: (0.0, -1.0, 0.0)
                emissive: 3.0
            }
            on exit(player & !caster, 2.5) {
                reset
            }
            on time(SPLIT_T) {
                reset(style)
                burst(spark_ring)
            }
        }

        shot variant_orb : base_orb {
            color: rgba(51, 204, 255, 0.9)
            emissive: 2.2
        }

        repeat RING_COUNT ring(radius: 1.0, at: 0.25) {
            alt(base_orb, variant_orb)
        }
    "##;

    let program = compile_dmk_to_program(src).expect("modernized .dmk compiles cleanly");
    // 12 parents + 12 * 4 burst children = 60 instances.
    assert_eq!(program.total_instance_count().expect("count"), 60);
    // 3 unique templates: base_orb, variant_orb, child_spark.
    assert_eq!(program.templates.len(), 3);
    // Both base_orb and variant_orb inherited the enter/exit/time triggers.
    assert_eq!(program.templates[0].triggers.len(), 3);
    assert_eq!(program.templates[2].triggers.len(), 3);

    // Every real spell under assets/spells/*.dmk must compile without errors.
    let spells_dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/spells");
    for entry in std::fs::read_dir(spells_dir).expect("read assets/spells") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|e| e.to_str()) == Some("dmk") {
            let content = std::fs::read_to_string(&path).expect("read spell");
            compile_dmk_to_program(&content)
                .unwrap_or_else(|e| panic!("spell {} failed to compile: {e}", path.display()));
        }
    }
}

#[test]
fn explicit_import_syntax_roundtrip_and_undeclared_rejection() {
    let valid_src = r#"
        import asset { star_5, fallback_orb = 0 }
        import parameter { difficulty = 1.5 }
        import tag { player, boss }

        shot star_shot {
            trajectory: linear(5.0)
            sdf: sphere(0.2)
            asset: star_5
            color: rgba(255, 230, 77, 1.0)
            emissive: 2.0
        }

        repeat 4 ring(radius: 1.0) {
            emit(star_shot)
        }
    "#;
    let program = compile_dmk_to_program(valid_src).expect("compile import syntax");
    assert_eq!(program.manifest.bindings.len(), 3);
    assert_eq!(program.manifest.required_tags, vec!["player", "boss"]);
    assert_eq!(
        program.templates[0].asset_symbol.as_deref(),
        Some("star_5")
    );
    let bytes = program.encode().expect("encode");
    let decoded = KirProgram::decode(&bytes, CURRENT_SCHEMA_VERSION).expect("decode");
    assert_eq!(decoded, program);

    let undeclared_src = r#"
        shot bad_star {
            trajectory: linear(5.0)
            sdf: sphere(0.2)
            asset: undeclared_star
        }
        repeat 2 ring(radius: 1.0) {
            emit(bad_star)
        }
    "#;
    let err = compile_dmk_to_program(undeclared_src).expect_err("must reject undeclared asset");
    assert!(matches!(err, DslError::UnknownAsset { ref name, .. } if name == "undeclared_star"));
}

#[test]
fn math_builtins_hsv_new_patterns_wave_and_hit_policy_roundtrip() {
    let src = r#"
        let base_speed = lerp(6.0, 14.0, 0.5)
        let diag = sqrt(pow(3.0, 2.0) + pow(4.0, 2.0))
        let angle_rad = rad(30.0)
        let vx = base_speed * cos(angle_rad)
        let vy = clamp(base_speed * sin_deg(30.0) - diag, -2.0, 2.0)
        let hue = mod(420.0, 360.0)

        shot wave_pierce {
            trajectory: wave(speed: vx, amp: 1.2, freq: 1.5, duration: 2.0, steps: 8)
            sdf: sphere(0.25)
            lifetime: 2.0
            color: hsv(hue, 0.9, 1.0)
            hit: pierce
        }

        shot visual_orb {
            trajectory: linear((vx, vy, 0.0))
            sdf: sphere(0.2)
            lifetime: 1.5
            color: hsva(hue + 120.0, 0.8, 1.0, 0.75)
            hit: none
        }

        emitter showcase {
            repeat 6 line(start: (0.0, 0.0, -3.0), end: (0.0, 0.0, 3.0), yaw: 15.0): wave_pierce
            repeat 15 polygon(sides: 5, radius: 2.0): visual_orb
            repeat 20 star(points: 5, outer: 2.5, inner: 1.0): visual_orb
            repeat 12 helix(radius: 1.5, height: 4.0, turns: 2.0, dt: 0.05): visual_orb
            repeat 9 grid(cols: 3, rows: 3, spacing: 0.75): visual_orb
        }

        pattern dsl_showcase {
            emit showcase(at: 0.0)
        }
    "#;
    let program = compile_dmk_to_program(src).expect("compile extended DSL features");
    assert!(program.templates.iter().any(|t| t.hit_policy == kiseki_ir::HitPolicy::Pierce));
    assert!(program.templates.iter().any(|t| t.hit_policy == kiseki_ir::HitPolicy::None));
    assert_eq!(program.emit_ops.len(), 5);

    let bytes = program.encode().expect("encode extended .kir");
    let decoded = KirProgram::decode(&bytes, CURRENT_SCHEMA_VERSION).expect("decode extended .kir");
    assert_eq!(decoded, program);
    assert!(decoded.total_instance_count().expect("count") >= 62);
    assert!(decoded.estimated_spatial_bounds().expect("bounds").is_some());

    // Legacy `spell` keyword and `duration:` field are rejected cleanly.
    assert!(compile_dmk_to_program("shot s { trajectory: linear(1.0)\n sdf: sphere(0.1)\n lifetime: 1.0 }\nspell old { emit s(at: 0.0) }").is_err());
    assert!(compile_dmk_to_program("shot s { trajectory: linear(1.0)\n sdf: sphere(0.1)\n lifetime: 1.0 }\npattern bad { duration: 5.0\n emit s(at: 0.0) }").is_err());
}

#[test]
fn typed_let_parameterized_shots_beam_ring_and_turn_triggers() {
    let src = r#"
        import asset { star_5, beam_rainbow, energy_ring }

        let CYAN = hsv(190.0, 0.85, 1.0)
        let MUZZLE = (0.5, 0.0, 0.0)

        shot main_beam {
            trajectory: static(MUZZLE)
            sdf: beam(length: 32.0, radius: 1.5)
            lifetime: 4.0
            color: CYAN
            emissive: 3.2
            asset: beam_rainbow
            hit: pierce
        }

        shot shock_ring {
            trajectory: linear(16.0)
            sdf: ring(2.2)
            lifetime: 1.5
            color: CYAN
            asset: energy_ring
            hit: none
        }

        shot colored_star(hue, spd) {
            trajectory: linear(spd)
            sdf: sphere(0.25)
            lifetime: 3.0
            color: hsv(hue, 0.85, 1.0)
            asset: star_5
            on time(0.6) {
                turn(yaw: 45.0, pitch: 8.0)
                set_speed: 14.0
            }
        }

        shot rose_star : colored_star(320.0, 9.5) {
            emissive: 2.8
        }

        emitter star_fan {
            repeat 5 fan(spread: 60.0, radius: 1.0): alt(colored_star(48.0, 10.0), colored_star(hue: 190.0, spd: 11.0), rose_star)
        }

        pattern modern_showcase {
            emit main_beam(at: 0.0)
            emit shock_ring(at: 0.2)
            emit star_fan(at: 0.4)
        }
    "#;
    let program = compile_dmk_to_program(src).expect("compile modern DSL features");
    assert_eq!(program.emit_ops.len(), 3);
    assert!(program.templates.iter().any(|t| {
        t.triggers.iter().any(|r| {
            matches!(
                r,
                kiseki_ir::TriggerRule::TimedPatch { patch, .. }
                    if patch.set_speed == Some(14.0)
                        && patch.turn_yaw_rad.is_some()
                        && patch.turn_pitch_rad.is_some()
            )
        })
    }));
    let bytes = program.encode().expect("encode modern .kir");
    let decoded = KirProgram::decode(&bytes, CURRENT_SCHEMA_VERSION).expect("decode modern .kir");
    assert_eq!(decoded, program);
}
