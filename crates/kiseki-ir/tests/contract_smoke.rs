//! Phase 1 exit-gate smoke tests for the `kiseki-ir` semantic contract.

use kiseki_ir::{
    Aabb3, CURRENT_SCHEMA_VERSION, IrError, KIR_MAGIC, LipschitzBound, MAX_ANCHOR_DEPTH,
    ProgramHeader, SchemaVersion, SdfNode, SdfPrimitive, TimeInterval, TrajectoryPrimitive, Vec3,
    validate_anchor_depth, validate_magic,
};

#[test]
fn valid_sphere_and_capsule_combinator_propagates_upper_lipschitz_bound() {
    let sphere = SdfPrimitive::sphere(Vec3::ZERO, 1.5).expect("valid sphere");
    let capsule =
        SdfPrimitive::capsule(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 4.0, 0.0), 0.5)
            .expect("valid capsule");

    // Sphere with domain scale 0.5 => L = 1.0 / 0.5 = 2.0
    let scaled_sphere = SdfNode::DomainScale {
        child: Box::new(SdfNode::Primitive(sphere)),
        factor: 0.5,
    };

    // Capsule translated (isometry => L = 1.0) and output-scaled by 1.25 => L = 1.25
    let scaled_capsule = SdfNode::OutputScale {
        child: Box::new(SdfNode::Translate {
            child: Box::new(SdfNode::Primitive(capsule)),
            offset: Vec3::new(2.0, -1.0, 0.5),
        }),
        factor: 1.25,
    };

    // SmoothUnion propagates max(2.0, 1.25) = 2.0
    let combined = SdfNode::SmoothUnion {
        a: Box::new(scaled_sphere),
        b: Box::new(scaled_capsule),
        k: 0.25,
    };

    let validated = combined.validate().expect("combinator must validate");
    assert_eq!(validated.lipschitz_bound().value(), 2.0);

    // Explicit conservative bound on OpaqueWarp succeeds and propagates through Union.
    let explicit_bound = LipschitzBound::new(3.5).expect("valid explicit bound");
    let warped_union = SdfNode::Union {
        a: Box::new(validated.node().clone()),
        b: Box::new(SdfNode::OpaqueWarp {
            child: Box::new(SdfNode::Primitive(capsule)),
            explicit_bound: Some(explicit_bound),
        }),
    };
    let validated_union = warped_union
        .validate()
        .expect("explicitly bounded warp must validate");
    assert_eq!(validated_union.lipschitz_bound().value(), 3.5);
}

#[test]
fn invalid_or_unprovable_lipschitz_bound_returns_typed_error() {
    assert!(matches!(
        LipschitzBound::new(0.0),
        Err(IrError::InvalidLipschitzBound { .. })
    ));
    assert!(matches!(
        LipschitzBound::new(-2.0),
        Err(IrError::InvalidLipschitzBound { .. })
    ));
    assert!(matches!(
        LipschitzBound::new(f64::NAN),
        Err(IrError::InvalidLipschitzBound { .. })
    ));
    assert!(matches!(
        LipschitzBound::new(f64::INFINITY),
        Err(IrError::InvalidLipschitzBound { .. })
    ));

    let sphere = SdfPrimitive::sphere(Vec3::ZERO, 1.0).expect("valid sphere");
    let unprovable = SdfNode::OpaqueWarp {
        child: Box::new(SdfNode::Primitive(sphere)),
        explicit_bound: None,
    };
    assert!(matches!(
        unprovable.validate(),
        Err(IrError::UnprovableLipschitzBound {
            operator: "OpaqueWarp",
            ..
        })
    ));

    let bad_smooth = SdfNode::SmoothUnion {
        a: Box::new(SdfNode::Primitive(sphere)),
        b: Box::new(SdfNode::Primitive(sphere)),
        k: 0.0,
    };
    assert!(matches!(
        bad_smooth.validate(),
        Err(IrError::UnprovableLipschitzBound {
            operator: "SmoothUnion",
            ..
        })
    ));

    // Also verify header schema, magic, and anchor depth validation contracts.
    assert!(validate_magic(KIR_MAGIC).is_ok());
    assert!(matches!(
        validate_magic(*b"BAD\0"),
        Err(IrError::InvalidMagic { .. })
    ));

    let incompat_header = ProgramHeader::new(
        SchemaVersion::new(CURRENT_SCHEMA_VERSION.major + 1, 0, 0),
        64,
    );
    assert!(matches!(
        incompat_header.validate_against(CURRENT_SCHEMA_VERSION),
        Err(IrError::IncompatibleSchema { .. })
    ));

    assert!(validate_anchor_depth(MAX_ANCHOR_DEPTH).is_ok());
    assert!(matches!(
        validate_anchor_depth(MAX_ANCHOR_DEPTH + 1),
        Err(IrError::AnchorDepthExceeded { .. })
    ));
}

#[test]
fn deterministic_spatiotemporal_aabb_evaluation_matches_expected_bounds() {
    // Parabolic arc on Y: y(t) = 1.0 + 4.0*t - 2.0*t^2  (acceleration.y = -4.0)
    // Vertex at t* = -4.0 / -4.0 = 1.0 => y(1.0) = 3.0
    // Over [0.0, 3.0]:
    //   x(t) = 2.0 * t        => [0.0, 6.0]
    //   y(0) = 1.0, y(1) = 3.0, y(3) = -5.0 => [-5.0, 3.0]
    //   z(t) = -1.0           => [-1.0, -1.0]
    let traj = TrajectoryPrimitive::constant_acceleration(
        Vec3::new(0.0, 1.0, -1.0),
        Vec3::new(2.0, 4.0, 0.0),
        Vec3::new(0.0, -4.0, 0.0),
    )
    .expect("valid constant-acceleration trajectory");

    let window = TimeInterval::new(0.0, 3.0).expect("valid time interval");
    let aabb_first = traj
        .spatiotemporal_aabb(window)
        .expect("AABB evaluation must succeed");
    let aabb_second = traj
        .spatiotemporal_aabb(window)
        .expect("repeated AABB evaluation must succeed");

    let expected = Aabb3::new(Vec3::new(0.0, -5.0, -1.0), Vec3::new(6.0, 3.0, -1.0))
        .expect("valid expected AABB");
    assert_eq!(aabb_first, expected);
    assert_eq!(aabb_first, aabb_second);

    let swept = traj
        .swept_aabb(window, 0.5)
        .expect("swept AABB must succeed");
    let expected_swept = Aabb3::new(Vec3::new(-0.5, -5.5, -1.5), Vec3::new(6.5, 3.5, -0.5))
        .expect("valid expected swept AABB");
    assert_eq!(swept, expected_swept);

    // Inverted interval must be rejected.
    assert!(matches!(
        TimeInterval::new(2.0, 1.0),
        Err(IrError::InvalidTimeInterval { .. })
    ));
}
