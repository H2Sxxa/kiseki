//! Phase 4 exit-gate smoke tests: deterministic `.kir` binary round-trip and atomic
//! major schema-version rejection at the `kiseki-core` load boundary.

use kiseki_core::{CoreError, SimulationWorld};
use kiseki_ir::{
    BindingManifest, CURRENT_SCHEMA_VERSION, CurveTemplate, IrError, KirProgram, SchemaVersion,
    SdfNode, SdfPrimitive, SpawnInstance, TrajectoryPrimitive, Vec3,
};

fn sample_program(schema: SchemaVersion) -> KirProgram {
    let sphere = SdfNode::Primitive(SdfPrimitive::sphere(Vec3::ZERO, 0.3).expect("sphere"))
        .validate()
        .expect("validated sphere");
    let template = CurveTemplate {
        trajectory: TrajectoryPrimitive::linear(Vec3::ZERO, Vec3::new(4.0, 0.0, 0.0))
            .expect("linear traj"),
        sdf: sphere,
        bounding_radius: 0.3,
        lifetime: 5.0,
        color_rgba: [0.9, 0.2, 0.4, 1.0],
        emissive: 1.5,
        atlas_id: 3,
        asset_symbol: None,
        attach_mode: kiseki_ir::AttachMode::Default,
        anchor_symbol: None,
        triggers: Vec::new(),
        color_cycle: None,
    };

    KirProgram {
        schema,
        templates: vec![template],
        spawns: vec![
            SpawnInstance {
                template_id: 0,
                t_birth: 0.0,
                t_origin: None,
                position_offset: Vec3::new(1.0, 2.0, 3.0),
                yaw_rad: 0.0,
                collision_group: 1,
                collision_mask: 2,
            },
            SpawnInstance {
                template_id: 0,
                t_birth: 0.5,
                t_origin: None,
                position_offset: Vec3::new(0.0, 0.0, 0.0),
                yaw_rad: core::f64::consts::FRAC_PI_2,
                collision_group: 1,
                collision_mask: 2,
            },
        ],
        manifest: BindingManifest::default(),
    }
}

#[test]
fn kir_binary_round_trip_is_deterministic_and_loads_into_world() {
    let original = sample_program(CURRENT_SCHEMA_VERSION);
    let encoded_a = original.encode().expect("encode A");
    let encoded_b = original.encode().expect("encode B");
    assert_eq!(encoded_a, encoded_b, "encoding must be deterministic");

    let decoded = KirProgram::decode(&encoded_a, CURRENT_SCHEMA_VERSION).expect("decode");
    assert_eq!(decoded, original);

    let mut world = SimulationWorld::new();
    let units = world
        .load_kir_program(&encoded_a)
        .expect("load valid .kir");
    assert_eq!(units.len(), 2);

    // Unit 0: origin (1, 2, 3), velocity (4, 0, 0) => at t = 1.0 => (5, 2, 3)
    let p0 = world
        .eval_position_at(units[0], 1.0)
        .expect("eval ok")
        .expect("alive");
    assert_eq!(p0, Vec3::new(5.0, 2.0, 3.0));

    // Unit 1: born at t = 0.5 with yaw = PI/2 => velocity (0, 0, -4) => at t = 1.5 => (0, 0, -4)
    let p1 = world
        .eval_position_at(units[1], 1.5)
        .expect("eval ok")
        .expect("alive");
    assert!(p1.x.abs() < 1e-12);
    assert!(p1.y.abs() < 1e-12);
    assert!((p1.z - (-4.0)).abs() < 1e-12);
}

#[test]
fn incompatible_major_schema_version_is_rejected_atomically() {
    let mut world = SimulationWorld::new();
    // Pre-populate world with 2 valid units.
    let valid_bytes = sample_program(CURRENT_SCHEMA_VERSION)
        .encode()
        .expect("encode valid");
    world.load_kir_program(&valid_bytes).expect("load valid");
    let before_units = world.units().len();
    let before_segments = world.segments().len();

    // Build a .kir payload with an incompatible major version.
    let future_schema = SchemaVersion::new(CURRENT_SCHEMA_VERSION.major + 1, 0, 0);
    let incompat_bytes = sample_program(future_schema)
        .encode()
        .expect("encode incompatible");

    let err = world.load_kir_program(&incompat_bytes);
    assert!(matches!(
        err,
        Err(CoreError::Ir(IrError::IncompatibleSchema {
            expected_major,
            found,
        })) if expected_major == CURRENT_SCHEMA_VERSION.major && found == future_schema
    ));

    // Atomic rejection: zero mutation to world state.
    assert_eq!(world.units().len(), before_units);
    assert_eq!(world.segments().len(), before_segments);
}
