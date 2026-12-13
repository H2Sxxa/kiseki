//! Smoke tests for full `.dmk` authoring hierarchy (`spell`, `emitter`, `shot`),
//! multi-pattern lowering (`point`, `ring`, `fan`, `spiral`), `arc` and `spline` curves,
//! and compile-time resource budget enforcement.

use kiseki_dsl::{DslError, MAX_COMPILED_INSTANCES, compile_dmk_to_kir, compile_dmk_to_program};
use kiseki_ir::{CURRENT_SCHEMA_VERSION, KirProgram, TrajectoryPrimitive};

#[test]
fn spell_emitter_multi_pattern_and_arc_spline_lowering() {
    let src = r#"
        shot orbit_orb {
            trajectory: arc(0.0, 1.0, 0.0; 2.5; 0.0; 120.0; 0.4)
            sdf: sphere(0.2)
            lifetime: 6.0
            color: 0.2, 0.9, 1.0, 1.0
            emissive: 1.5
            atlas: 1
        }

        shot spline_dart {
            trajectory: spline((0.0, 0.0, 0.0), (2.0, 1.5, 0.0), (4.0, 0.0, 1.0); 2.0)
            sdf: sphere(0.15)
            color: 1.0, 0.4, 0.2, 1.0
            emissive: 1.8
            atlas: 2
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

        spell boss_card {
            duration: 12.0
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
    assert_eq!(program.spawns.len(), 27);

    // Every spline continuation segment must record the shot's original emission time
    // in `t_origin` so moving `BirthSampledAnchor` origins stay continuous across knots.
    for pair in program.spawns[11..].chunks_exact(2) {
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
            trajectory: static(0.0, 0.0, 0.0)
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
fn bindings_and_requires_manifest_emits_and_rejects_implicit_optional_default() {
    let valid = r#"
        bindings {
            required asset bullet_mesh
            required material additive_glow
            optional parameter difficulty = 1.5
        }

        requires {
            tag(player)
            tag(boss)
        }

        shot orb {
            trajectory: static(0.0, 0.0, 0.0)
            sdf: sphere(0.2)
        }

        repeat 4 ring(radius: 1.0) {
            emit(orb)
        }
    "#;

    let program = compile_dmk_to_program(valid).expect("compile with bindings");
    assert_eq!(program.manifest.bindings.len(), 3);
    assert_eq!(program.manifest.required_tags, vec!["player", "boss"]);

    let bytes = compile_dmk_to_kir(valid).expect("encode with manifest");
    let decoded = KirProgram::decode(&bytes, CURRENT_SCHEMA_VERSION).expect("decode manifest");
    assert_eq!(decoded.manifest, program.manifest);

    // Optional binding without explicit deterministic default must be rejected.
    let invalid = r#"
        bindings {
            optional parameter difficulty
        }
        shot orb {
            trajectory: static(0.0, 0.0, 0.0)
            sdf: sphere(0.2)
        }
    "#;
    assert!(compile_dmk_to_program(invalid).is_err());
}

#[test]
fn spell_demo_asset_compiles_cleanly() {
    let demo_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/spells/spell_demo.dmk"
    );
    let source = std::fs::read_to_string(demo_path).expect("read assets/spells/spell_demo.dmk");
    let program = compile_dmk_to_program(&source).expect("compile assets/spells/spell_demo.dmk");
    assert!(!program.templates.is_empty());
    assert!(!program.spawns.is_empty());
}

#[test]
fn explicit_import_syntax_roundtrip_and_undeclared_rejection() {
    let valid_src = r#"
        import asset { star_5, fallback_orb = 0 }
        import parameter { difficulty = 1.5 }
        import tag { player, boss }

        shot star_shot {
            trajectory: linear(0.0, 0.0, 0.0; 5.0, 0.0, 0.0)
            sdf: sphere(0.2)
            asset: star_5
            color: 1.0, 0.9, 0.3, 1.0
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
            trajectory: linear(0.0, 0.0, 0.0; 5.0, 0.0, 0.0)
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
