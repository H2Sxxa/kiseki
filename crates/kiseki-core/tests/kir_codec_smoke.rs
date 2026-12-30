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
        envelope: None,
        hit_policy: kiseki_ir::HitPolicy::default(),
        wall_policy: kiseki_ir::WallPolicy::default(),
        scale: kiseki_ir::ScaleSpec::IDENTITY,
        spin_rad: 0.0,
        shot_name: None,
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
                pitch_rad: 0.0,
                collision_group: 1,
                collision_mask: 2,
            },
            SpawnInstance {
                template_id: 0,
                t_birth: 0.5,
                t_origin: None,
                position_offset: Vec3::new(0.0, 0.0, 0.0),
                yaw_rad: core::f64::consts::FRAC_PI_2,
                pitch_rad: 0.0,
                collision_group: 1,
                collision_mask: 2,
            },
        ],
        emit_ops: Vec::new(),
        burst_ops: Vec::new(),
        manifest: BindingManifest::default(),
        pose: kiseki_ir::PoseMode::Look,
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

#[test]
fn parametric_emit_op_3d_pitch_and_burst_stream_load_into_world() {
    use kiseki_ir::{BranchSegment, BurstTrigger, EmitBranch, EmitOp, SpawnPattern};

    let sphere_sdf = SdfNode::Primitive(SdfPrimitive::sphere(Vec3::ZERO, 0.2).expect("sphere"))
        .validate()
        .expect("validated");
    let parent_tpl = CurveTemplate {
        trajectory: TrajectoryPrimitive::linear(Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0))
            .expect("linear"),
        sdf: sphere_sdf.clone(),
        bounding_radius: 0.2,
        lifetime: 1.0,
        color_rgba: [1.0, 0.5, 0.2, 1.0],
        emissive: 1.0,
        atlas_id: 1,
        asset_symbol: None,
        attach_mode: kiseki_ir::AttachMode::Default,
        anchor_symbol: None,
        triggers: Vec::new(),
        color_cycle: None,
        envelope: None,
        hit_policy: kiseki_ir::HitPolicy::default(),
        wall_policy: kiseki_ir::WallPolicy::default(),
        scale: kiseki_ir::ScaleSpec::IDENTITY,
        spin_rad: 0.0,
        shot_name: None,
    };
    let child_tpl = CurveTemplate {
        trajectory: TrajectoryPrimitive::linear(Vec3::ZERO, Vec3::new(4.0, 0.0, 0.0))
            .expect("linear"),
        sdf: sphere_sdf,
        bounding_radius: 0.15,
        lifetime: 2.0,
        color_rgba: [0.2, 0.8, 1.0, 1.0],
        emissive: 1.2,
        atlas_id: 2,
        asset_symbol: None,
        attach_mode: kiseki_ir::AttachMode::Default,
        anchor_symbol: None,
        triggers: Vec::new(),
        color_cycle: None,
        envelope: None,
        hit_policy: kiseki_ir::HitPolicy::default(),
        wall_policy: kiseki_ir::WallPolicy::default(),
        scale: kiseki_ir::ScaleSpec::IDENTITY,
        spin_rad: 0.0,
        shot_name: None,
    };

    let child_op = EmitOp {
        pattern: SpawnPattern::Ring {
            radius: 0.5,
            phase_deg: 0.0,
            tilt_deg: 0.0,
        },
        count: 4,
        wave_count: 1,
        t_start: 0.0,
        wave_dt: 0.0,
        phase_step_deg: 0.0,
        collision_group: 1,
        collision_mask: 2,
        branches: vec![EmitBranch {
            segments: vec![BranchSegment {
                t_offset: 0.0,
                template_id: 1,
            }],
            bursts: Vec::new(),
        }],
    };
    let root_op = EmitOp {
        pattern: SpawnPattern::Sphere {
            radius: 1.0,
            phase_deg: 0.0,
        },
        count: 8,
        wave_count: 2,
        t_start: 0.0,
        wave_dt: 0.5,
        phase_step_deg: 10.0,
        collision_group: 1,
        collision_mask: 2,
        branches: vec![EmitBranch {
            segments: vec![BranchSegment {
                t_offset: 0.0,
                template_id: 0,
            }],
            bursts: vec![BurstTrigger {
                t_burst: 1.0,
                local_pos: Vec3::new(10.0, 0.0, 0.0),
                child_op_index: 0,
            }],
        }],
    };

    let program = KirProgram::with_emit_ops(
        vec![parent_tpl, child_tpl],
        Vec::new(),
        vec![root_op],
        vec![child_op],
        BindingManifest::default(),
    );
    // 2 waves * 8 parents * (1 parent + 4 burst children) = 80 units.
    assert_eq!(program.total_instance_count().expect("count"), 80);

    let bytes = program.encode().expect("encode emit_ops");
    let decoded = KirProgram::decode(&bytes, CURRENT_SCHEMA_VERSION).expect("decode emit_ops");
    assert_eq!(decoded, program);

    let mut world = SimulationWorld::new();
    let units = world.load_kir_program(&bytes).expect("load emit_ops");
    assert_eq!(units.len(), 80);
    // Only 2 deduplicated appearances across all 80 units!
    assert_eq!(world.appearances().len(), 2);

    // First sphere bullet has positive Y elevation (pitch > 0) so its velocity must move in +Y.
    let p_birth = world
        .eval_position_at(units[0], 0.0)
        .expect("eval")
        .expect("alive");
    let p_mid = world
        .eval_position_at(units[0], 0.5)
        .expect("eval")
        .expect("alive");
    assert!(p_mid.y > p_birth.y + 1.0, "3D sphere pitch must elevate trajectory");
}
