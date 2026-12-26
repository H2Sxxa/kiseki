//! Smoke tests for `.kir` `BindingManifest` round-trip and atomic load-time capability validation.

use kiseki_core::{BindingKind, CoreError, HostBindings, SimulationWorld, TrajectoryPrimitive, Vec3};
use kiseki_ir::{
    BindingEntry, BindingManifest, CURRENT_SCHEMA_VERSION, CurveTemplate, KirProgram, SdfNode,
    SdfPrimitive, SpawnInstance,
};

fn build_program_with_manifest() -> Vec<u8> {
    let sdf = SdfNode::Primitive(SdfPrimitive::sphere(Vec3::ZERO, 0.25).expect("sphere"))
        .validate()
        .expect("sdf");
    let manifest = BindingManifest {
        bindings: vec![
            BindingEntry {
                kind: BindingKind::Asset,
                symbol: "bullet_mesh".to_string(),
                required: true,
                default_value: None,
            },
            BindingEntry {
                kind: BindingKind::Parameter,
                symbol: "difficulty".to_string(),
                required: false,
                default_value: Some(1.5),
            },
        ],
        required_tags: vec!["player".to_string()],
    };
    let program = KirProgram::with_manifest(
        vec![CurveTemplate {
            trajectory: TrajectoryPrimitive::linear(Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0))
                .expect("linear"),
            sdf,
            bounding_radius: 0.25,
            lifetime: 5.0,
            color_rgba: [1.0, 0.5, 0.2, 1.0],
            emissive: 1.0,
            atlas_id: 0,
            asset_symbol: Some("bullet_mesh".to_string()),
            attach_mode: kiseki_ir::AttachMode::Default,
            anchor_symbol: None,
            triggers: Vec::new(),
            color_cycle: None,
            envelope: None,
            hit_policy: kiseki_ir::HitPolicy::default(),
            shot_name: None,
        }],
        vec![SpawnInstance {
            template_id: 0,
            t_birth: 0.0,
            t_origin: None,
            position_offset: Vec3::ZERO,
            yaw_rad: 0.0,
            pitch_rad: 0.0,
            collision_group: 1,
            collision_mask: 2,
        }],
        manifest,
    );
    program.encode().expect("encode")
}

#[test]
fn missing_required_binding_or_tag_atomically_rejects_without_mutating_world() {
    let bytes = build_program_with_manifest();
    let decoded = KirProgram::decode(&bytes, CURRENT_SCHEMA_VERSION).expect("decode");
    assert_eq!(decoded.manifest.bindings.len(), 2);
    assert_eq!(decoded.manifest.required_tags, vec!["player"]);

    let mut world = SimulationWorld::new();

    // 1. Missing required asset binding -> atomic rejection, world untouched.
    let err = world
        .load_kir_program(&bytes)
        .expect_err("must reject missing required binding");
    assert!(matches!(
        err,
        CoreError::MissingRequiredBinding {
            kind: BindingKind::Asset,
            ref symbol,
        } if symbol == "bullet_mesh"
    ));
    assert!(world.units().is_empty());

    // 2. Asset supplied, but required entity tag 'player' unsupported -> atomic rejection.
    let partial_host = HostBindings::new().bind(BindingKind::Asset, "bullet_mesh", 0.0);
    let err_tag = world
        .load_kir_program_with_bindings(&bytes, &partial_host)
        .expect_err("must reject unsupported required tag");
    assert!(matches!(
        err_tag,
        CoreError::UnsupportedRequiredTag { ref tag } if tag == "player"
    ));
    assert!(world.units().is_empty());

    // 3. All required bindings and tags satisfied (optional 'difficulty' uses explicit default).
    let valid_host = HostBindings::new()
        .bind(BindingKind::Asset, "bullet_mesh", 7.0)
        .support_tag("player");
    let spawned = world
        .load_kir_program_with_bindings(&bytes, &valid_host)
        .expect("must load when manifest is satisfied");
    assert_eq!(spawned.len(), 1);
    assert_eq!(world.units().len(), 1);
    let app = world
        .eval_segment_appearance(
            spawned[0],
            world.locate_segment_random(spawned[0], 0.0).expect("loc").expect("seg"),
            0.0,
        )
        .expect("app");
    assert_eq!(app.atlas_id, 7);
}
