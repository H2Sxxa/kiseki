//! Syntax tree for declarative `.dmk` patterns, emitters, shots, phases, and SDF expressions.

use kiseki_ir::{
    AttachMode, BindingKind, ColorCycle, HitPolicy, LifecycleEnvelope, PoseMode, ScaleSpec,
    TriggerRule, Vec3,
};
pub use kiseki_ir::SpawnPattern;

/// Static resource or parameter binding declaration from `import <kind> ...`.
#[derive(Clone, Debug, PartialEq)]
pub struct BindingDecl {
    /// 1-based declaration line number.
    pub line: usize,
    /// Binding category (`anchor`, `asset`, `material`, or `parameter`).
    pub kind: BindingKind,
    /// Author-chosen opaque symbol name.
    pub symbol: String,
    /// `true` for `required`, `false` for `optional`.
    pub required: bool,
    /// Explicit deterministic default value (required when `required == false`).
    pub default_value: Option<f64>,
}

/// Top-level parsed `.dmk` module.
#[derive(Clone, Debug, PartialEq)]
pub struct DmkModule {
    /// Static resource and parameter binding declarations.
    pub bindings: Vec<BindingDecl>,
    /// Required entity tags declared via `import tag { ... }`.
    pub required_tags: Vec<String>,
    /// Named `shot` template declarations.
    pub shots: Vec<ShotDecl>,
    /// Named reusable `emitter` declarations.
    pub emitters: Vec<EmitterDecl>,
    /// Top-level `pattern` timeline declarations.
    pub patterns: Vec<PatternDecl>,
    /// Direct top-level emission directives (`repeat ...`).
    pub emissions: Vec<EmissionDecl>,
}

/// Declarative closed-form trajectory expression in `.dmk`.
#[derive(Clone, Debug, PartialEq)]
pub enum TrajectoryExpr {
    /// `static()` or `static((x, y, z))`
    Static {
        /// World-space origin.
        origin: Vec3,
    },
    /// `linear(speed)` or `linear(origin: (ox, oy, oz), vel: (vx, vy, vz))`
    Linear {
        /// World-space origin.
        origin: Vec3,
        /// Constant velocity vector.
        velocity: Vec3,
    },
    /// `accel(origin: (ox, oy, oz), vel: (vx, vy, vz), acc: (ax, ay, az))`
    ConstantAcceleration {
        /// World-space origin.
        origin: Vec3,
        /// Initial velocity vector.
        velocity: Vec3,
        /// Constant acceleration vector.
        acceleration: Vec3,
    },
    /// `arc(center: (cx, cy, cz), radius: r, angle: deg, omega: deg, vy: f64)`
    CircularArc {
        /// Center of the orbital axis at `tau = 0`.
        center: Vec3,
        /// Non-negative orbital radius.
        radius: f64,
        /// Initial azimuth angle in degrees.
        initial_angle_deg: f64,
        /// Constant angular velocity in degrees per second.
        angular_velocity_deg: f64,
        /// Constant vertical (Y-axis) velocity in world units per second.
        axial_velocity: f64,
    },
    /// `spline([(x0, y0, z0), (x1, y1, z1), ...], duration: d)`
    Spline {
        /// Ordered 3D control waypoints baked into a short-horizon `CubicHermite` chain.
        waypoints: Vec<Vec3>,
        /// Total duration in seconds across all baked spline segments.
        duration: f64,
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
    /// `capsule(start: (ax, ay, az), end: (bx, by, bz), radius: r)`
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
    /// Optional symbolic asset binding name (e.g. `asset: star_5`) resolved via `HostBindings`.
    pub asset_symbol: Option<String>,
    /// Per-shot coordinate attachment policy (`Default` inherits the spell-level `ProgramOrigin`).
    pub attach_mode: AttachMode,
    /// Optional symbolic anchor name (`anchor: <sym>` or `spawn_origin: <sym>`) resolved via `HostBindings`.
    pub anchor_symbol: Option<String>,
    /// Declarative trigger rules attached to this shot (e.g. `on wall_hit: reflect(...)`).
    pub triggers: Vec<TriggerRule>,
    /// Optional closed-form periodic multi-color / flash palette.
    pub color_cycle: Option<ColorCycle>,
    /// Optional closed-form lifecycle envelope (`telegraph` -> `expand` -> `hold` -> `collapse`).
    pub envelope: Option<LifecycleEnvelope>,
    /// Entity collision and despawn policy (`Despawn`, `Pierce`, or `None`).
    pub hit_policy: HitPolicy,
    /// Closed-form dynamic scale (`base` + linear `rate` per second).
    pub scale: ScaleSpec,
    /// Optional visual spin angular velocity in radians/second (`0.0` = none).
    pub spin_rad: f32,
    /// Compile-time 1->N burst splits (`on time(t): burst(child_emitter)`).
    pub bursts: Vec<(f64, String)>,
}

/// `repeat <count> <pattern>(...) { alt(...) | emit(...) }` declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct EmissionDecl {
    /// 1-based declaration line number.
    pub line: usize,
    /// Number of instances generated by this pattern.
    pub count: u32,
    /// Spawn distribution pattern.
    pub pattern: SpawnPattern,
    /// Base birth timestamp in global simulation seconds.
    pub t_birth: f64,
    /// Collision group bitmask.
    pub collision_group: u32,
    /// Collision mask bitmask.
    pub collision_mask: u32,
    /// Branch shot names cycled modulo `branches.len()` across the `count` instances.
    pub branches: Vec<String>,
}

/// Named reusable `emitter <name> { ... }` declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct EmitterDecl {
    /// Emitter identifier.
    pub name: String,
    /// 1-based declaration line number.
    pub line: usize,
    /// Pattern emission directives owned by this emitter.
    pub emissions: Vec<EmissionDecl>,
}

/// Scheduled invocation of a named `emitter` or `shot` inside a `pattern` or `phase`.
#[derive(Clone, Debug, PartialEq)]
pub struct PhaseEmitDecl {
    /// 1-based invocation line number.
    pub line: usize,
    /// Referenced emitter or shot identifier.
    pub emitter: String,
    /// Start timestamp in seconds.
    pub t_start: f64,
    /// Number of repeated waves (`>= 1`).
    pub repeat_count: u32,
    /// Time interval between waves in seconds.
    pub every: f64,
    /// Initial phase offset in degrees applied to wave 0.
    pub phase_deg: f64,
    /// Cumulative phase angle increment in degrees per wave.
    pub phase_step_deg: f64,
    /// Optional local 3D spawn origin offset applied to this invocation.
    pub origin: Vec3,
    /// Optional additional yaw rotation in degrees.
    pub yaw_deg: f64,
    /// Optional elevation pitch angle in degrees.
    pub pitch_deg: f64,
}

/// Named phase within a `pattern` timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct PhaseDecl {
    /// Phase identifier.
    pub name: String,
    /// 1-based declaration line number.
    pub line: usize,
    /// Ordered emitter or shot invocations in this phase.
    pub emits: Vec<PhaseEmitDecl>,
}

/// Top-level `pattern <name> { ... }` danmaku program declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct PatternDecl {
    /// Pattern identifier.
    pub name: String,
    /// 1-based declaration line number.
    pub line: usize,
    /// Pattern-level host orientation policy (`look`, `horizontal`, or `world`).
    pub pose: PoseMode,
    /// Direct top-level `emit` invocations (shorthand for single-stage patterns).
    pub emits: Vec<PhaseEmitDecl>,
    /// Ordered named phases for multi-stage patterns.
    pub phases: Vec<PhaseDecl>,
}
