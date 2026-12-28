//! Phase 5 exit-gate smoke tests: isomorphic `repeat` branch folding and compile-time
//! Lipschitz validation in `kiseki-dsl` v0.2.

use kiseki_dsl::{DslError, compile_dmk_to_kir, compile_dmk_to_program};
use kiseki_ir::{CURRENT_SCHEMA_VERSION, IrError, KirProgram};

#[test]
fn alternating_repeat_ring_folds_into_at_most_two_shared_templates() {
    let source = r#"
        // Alternating 32-bullet ring with two distinct shot templates
        shot red_orb {
            trajectory: linear(6.0)
            sdf: sphere(0.25)
            lifetime: 5.0
            color: rgb(255, 51, 51)
            emissive: 1.5
        }

        shot blue_lance {
            trajectory: accel(vel: (4.0, 1.0, 0.0), acc: (0.0, -2.0, 0.0))
            sdf: smooth_union(sphere(0.2), capsule((0, 0, 0), (0, 0.8, 0), radius: 0.15), 0.1)
            lifetime: 4.0
            color: rgb(51, 128, 255)
            emissive: 2.0
        }

        emitter dual_ring {
            repeat 32 ring(radius: 1.5, group: 1, mask: 2): alt(red_orb, blue_lance)
        }

        main {
            emit(dual_ring, at: 0.0)
        }
    "#;

    let program = compile_dmk_to_program(source).expect("valid .dmk compiles");
    assert_eq!(program.total_instance_count().expect("count"), 32);
    assert_eq!(program.emit_ops.len(), 1);
    assert!(program.spawns.is_empty());
    assert!(
        program.templates.len() <= 2,
        "alternating repeat ring must fold into <= 2 templates, got {}",
        program.templates.len()
    );
    assert_eq!(program.templates.len(), 2);

    // Verify emitted .kir binary round-trips cleanly.
    let bytes = compile_dmk_to_kir(source).expect("emit .kir");
    let decoded = KirProgram::decode(&bytes, CURRENT_SCHEMA_VERSION).expect("decode .kir");
    assert_eq!(decoded, program);
}

#[test]
fn unprovable_lipschitz_expression_fails_at_compile_time() {
    let bad_source = r#"
        shot unprovable_shot {
            trajectory: linear(5.0)
            sdf: warp(sphere(0.3))
            lifetime: 3.0
        }

        emitter ring_em {
            repeat 4 ring(radius: 1.0): unprovable_shot
        }

        main {
            emit(ring_em, at: 0.0)
        }
    "#;

    let err = compile_dmk_to_kir(bad_source);
    assert!(matches!(
        err,
        Err(DslError::Ir(IrError::UnprovableLipschitzBound {
            operator: "OpaqueWarp",
            ..
        }))
    ));

    // Supplying an explicit conservative Lipschitz bound allows compilation to succeed.
    let explicit_source = r#"
        shot bounded_warp_shot {
            trajectory: linear(5.0)
            sdf: warp(sphere(0.3), bound: 2.5)
            lifetime: 3.0
        }

        emitter ring_em {
            repeat 4 ring(radius: 1.0): bounded_warp_shot
        }

        main {
            emit(ring_em, at: 0.0)
        }
    "#;
    let program = compile_dmk_to_program(explicit_source).expect("explicit bound compiles");
    assert_eq!(program.templates.len(), 1);
    assert_eq!(program.templates[0].sdf.lipschitz_bound().value(), 2.5);
}
