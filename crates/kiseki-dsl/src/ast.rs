//! Syntax tree for declarative `.dmk` spell cards, shots, repeat rings, and SDF expressions.

use kiseki_ir::Vec3;

/// Top-level parsed `.dmk` module.
#[derive(Clone, Debug, PartialEq)]
pub struct DmkModule {
    /// Named `shot` template declarations.
    pub shots: Vec<ShotDecl>,
    /// Top-level emission directives (`repeat ... ring`).
    pub emissions: Vec<RepeatRingDecl>,
}

/// Declarative closed-form trajectory expression in `.dmk`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrajectoryExpr {
    /// `static(x, y, z)`
    Static {
        /// World-space origin.
        origin: Vec3,
    },
    /// `linear(ox, oy, oz; vx, vy, vz)`
    Linear {
        /// World-space origin.
        origin: Vec3,
        /// Constant velocity vector.
        velocity: Vec3,
    },
    /// `accel(ox, oy, oz; vx, vy, vz; ax, ay, az)`
    ConstantAcceleration {
        /// World-space origin.
        origin: Vec3,
        /// Initial velocity vector.
        velocity: Vec3,
        /// Constant acceleration vector.
        acceleration: Vec3,
    },
}

/// Declarative 3D SDF expression tree in `.dmk`.
#[derive(Clone, Debug, PartialEq)]
pub enum SdfExpr {
    /// `sphere(radius)` centered at local origin.
    Sphere {
        /// Sphere radius.
        radius: f64,
    },
    /// `capsule(ax, ay, az; bx, by, bz; radius)`
    Capsule {
        /// Segment start.
        start: Vec3,
        /// Segment end.
        end: Vec3,
        /// Capsule radius.
        radius: f64,
    },
    /// `union(a, b)`
    Union {
        /// First child expression.
        a: Box<SdfExpr>,
        /// Second child expression.
        b: Box<SdfExpr>,
    },
    /// `smooth_union(a, b, k)`
    SmoothUnion {
        /// First child expression.
        a: Box<SdfExpr>,
        /// Second child expression.
        b: Box<SdfExpr>,
        /// Smoothing radius `k`.
        k: f64,
    },
    /// `domain_scale(child, factor)`
    DomainScale {
        /// Child expression.
        child: Box<SdfExpr>,
        /// Domain scale factor.
        factor: f64,
    },
    /// `output_scale(child, factor)`
    OutputScale {
        /// Child expression.
        child: Box<SdfExpr>,
        /// Output multiplier.
        factor: f64,
    },
    /// `warp(child)` or `warp(child, bound: L)` — fails compile-time Lipschitz validation if `bound` is absent.
    Warp {
        /// Child expression.
        child: Box<SdfExpr>,
        /// Optional explicit conservative upper Lipschitz bound.
        explicit_bound: Option<f64>,
    },
}

/// Named `shot` template declaration in `.dmk`.
#[derive(Clone, Debug, PartialEq)]
pub struct ShotDecl {
    /// Template identifier.
    pub name: String,
    /// 1-based declaration line number.
    pub line: usize,
    /// Closed-form trajectory expression.
    pub trajectory: TrajectoryExpr,
    /// 3D SDF hitbox expression.
    pub sdf: SdfExpr,
    /// Optional explicit bounding radius (derived from SDF when omitted).
    pub bounding_radius: Option<f64>,
    /// Segment natural lifetime in seconds.
    pub lifetime: f64,
    /// Base linear RGBA color.
    pub color_rgba: [f32; 4],
    /// Base emissive intensity.
    pub emissive: f32,
    /// Texture atlas identifier.
    pub atlas_id: u32,
}

/// `repeat <count> ring(radius: <r>, t_birth: <t>) { alt(<shot>, ...) }` declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct RepeatRingDecl {
    /// 1-based declaration line number.
    pub line: usize,
    /// Number of instances arranged evenly around the ring.
    pub count: u32,
    /// Spawn ring radius around the origin in the XZ plane.
    pub radius: f64,
    /// Birth timestamp shared by the ring's instances.
    pub t_birth: f64,
    /// Collision group bitmask.
    pub collision_group: u32,
    /// Collision mask bitmask.
    pub collision_mask: u32,
    /// Branch shot names cycled modulo `branches.len()` across the `count` instances.
    pub branches: Vec<String>,
}
