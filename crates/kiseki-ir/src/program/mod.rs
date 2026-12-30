//! Deterministic binary `.kir` program model and little-endian codec.

mod codec;
mod codec_emit;
mod codec_primitives;
mod codec_triggers;
mod emit;

pub use emit::{
    BranchSegment, BurstTrigger, EmitBranch, EmitOp, MAX_BURST_DEPTH, PatternSample, SpawnPattern,
    count_emit_op_instances, pitch_trajectory, rotate_pitch_vec3, rotate_yaw_vec3, sample_pattern,
};

use crate::error::IrError;
use crate::math::Vec3;
use crate::sdf::ValidatedSdf;
use crate::trajectory::TrajectoryPrimitive;
use crate::version::{CURRENT_SCHEMA_VERSION, SchemaVersion};

/// Fixed byte size of the `.kir` prefix: 4B magic + 6B schema + 4B payload length.
pub const KIR_HEADER_BYTES: usize = 14;

/// Interpolation mode for a closed-form periodic [`ColorCycle`].
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum ColorCycleMode {
    /// Smoothly interpolate between consecutive palette stops.
    #[default]
    Smooth = 0,
    /// Hard-step switch between consecutive palette stops (ideal for warning strobe/flash).
    Step = 1,
}

impl ColorCycleMode {
    pub(crate) fn from_tag(tag: u8) -> Result<Self, IrError> {
        match tag {
            0 => Ok(Self::Smooth),
            1 => Ok(Self::Step),
            _ => Err(IrError::InvalidBytecode {
                reason: "unknown ColorCycleMode tag",
            }),
        }
    }
}

/// Closed-form periodic multi-color palette evaluated in `O(1)` time from local segment time `dt`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorCycle {
    /// Up to 4 linear RGBA palette stops (active entries: `0..count as usize`).
    pub colors: [[f32; 4]; 4],
    /// Number of active colors in `colors` (`2..=4`).
    pub count: u8,
    /// Full palette cycles per second (`> 0.0`).
    pub freq_hz: f32,
    /// Interpolation style (`Smooth` or `Step`).
    pub mode: ColorCycleMode,
}

/// Host-agnostic logical tag filter supporting both positive and excluded tags
/// (e.g. `living & !caster & !ally`), resolved to 64-bit masks once at load time.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TagFilter {
    /// Logical tags that an entity MUST carry.
    pub include: Vec<String>,
    /// Logical tags that an entity MUST NOT carry.
    pub exclude: Vec<String>,
}

/// Boundary transition direction for a proximity sensor trigger.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ProximityKind {
    /// Fires when matching entity count transitions from `0` to `>= 1` within `radius`.
    Enter = 0,
    /// Fires when matching entity count transitions from `>= 1` to `0` beyond `radius + hysteresis`.
    Exit = 1,
}

impl ProximityKind {
    pub(crate) fn from_tag(tag: u8) -> Result<Self, IrError> {
        match tag {
            0 => Ok(Self::Enter),
            1 => Ok(Self::Exit),
            _ => Err(IrError::InvalidBytecode {
                reason: "unknown ProximityKind tag",
            }),
        }
    }
}

/// Appearance modification applied when a [`TriggerPatch`] fires.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum AppearancePatch {
    /// Keep the current segment's appearance unchanged.
    #[default]
    Keep,
    /// Switch to a static linear RGBA color (clears any active [`ColorCycle`]).
    SetColor([f32; 4]),
    /// Switch to a closed-form periodic [`ColorCycle`].
    SetCycle(ColorCycle),
    /// Restore the unit's original birth-time appearance program.
    RestoreBase,
}

/// Lifecycle action applied when a [`TriggerPatch`] fires.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum LifecycleAction {
    /// Continue flying with the patched trajectory and appearance.
    #[default]
    Continue = 0,
    /// Terminate the unit at the trigger timestamp (`t_kill`).
    Kill = 1,
}

impl LifecycleAction {
    pub(crate) fn from_tag(tag: u8) -> Result<Self, IrError> {
        match tag {
            0 => Ok(Self::Continue),
            1 => Ok(Self::Kill),
            _ => Err(IrError::InvalidBytecode {
                reason: "unknown LifecycleAction tag",
            }),
        }
    }
}

/// Dynamic attribute patch applied atomically via Copy-on-Time-Split when a trigger fires.
///
/// Freely modifies kinematic properties (`speed_scale`, `angular_scale`, `angular_velocity_rad`,
/// `acceleration`), visual properties (`appearance`, `emissive`), or lifecycle (`lifecycle`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TriggerPatch {
    /// Optional speed multiplier relative to the unit's original base speed (e.g. `0.25` slow, `1.0` restore).
    pub speed_scale: Option<f64>,
    /// Optional explicit outgoing speed in world units/second (`>= 0.0`, overrides `speed_scale`).
    pub set_speed: Option<f64>,
    /// Optional yaw turn delta in radians applied to the outgoing velocity vector around `+Y`.
    pub turn_yaw_rad: Option<f64>,
    /// Optional pitch turn delta in radians applied to the outgoing velocity vector.
    pub turn_pitch_rad: Option<f64>,
    /// Optional angular velocity multiplier for orbital `CircularArc` trajectories (modifies angular momentum).
    pub angular_scale: Option<f64>,
    /// Optional explicit angular velocity override in radians/second for `CircularArc` trajectories.
    pub angular_velocity_rad: Option<f64>,
    /// Optional constant acceleration vector `(ax, ay, az)` applied from the split timestamp.
    pub acceleration: Option<Vec3>,
    /// Appearance transition (`Keep`, `SetColor`, `SetCycle`, or `RestoreBase`).
    pub appearance: AppearancePatch,
    /// Optional emissive intensity override.
    pub emissive: Option<f32>,
    /// Optional explicit scale multiplier override applied at the split timestamp (`> 0.0`).
    pub scale: Option<f32>,
    /// Optional linear scale growth/shrink rate per second from the split timestamp.
    pub scale_rate: Option<f32>,
    /// Lifecycle action (`Continue` or `Kill`).
    pub lifecycle: LifecycleAction,
}

/// Closed-form linear scale specification (`scale(tau) = max(0.01, base + rate * tau)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScaleSpec {
    /// Initial scale multiplier at segment start (`> 0.0`, default `1.0`).
    pub base: f32,
    /// Linear scale change per second (`0.0` = constant scale; positive = grow; negative = shrink).
    pub rate: f32,
}

impl ScaleSpec {
    /// Identity static scale (`base = 1.0`, `rate = 0.0`).
    pub const IDENTITY: Self = Self {
        base: 1.0,
        rate: 0.0,
    };

    /// Minimum evaluated scale factor to prevent degenerate zero/negative radii.
    pub const MIN_SCALE: f64 = 0.01;

    /// Returns `true` when this scale spec is effectively static `1.0`.
    #[inline]
    pub fn is_identity(self) -> bool {
        (self.base - 1.0).abs() <= 1e-6 && self.rate.abs() <= 1e-6
    }

    /// Evaluates the closed-form scale multiplier at local segment age `tau >= 0.0`.
    #[inline]
    pub fn eval(self, tau: f64) -> f64 {
        let clamped_tau = if tau.is_finite() && tau > 0.0 { tau } else { 0.0 };
        (f64::from(self.base) + f64::from(self.rate) * clamped_tau).max(Self::MIN_SCALE)
    }

    /// Returns a conservative upper bound of `eval(tau)` over `[0, duration]`.
    #[inline]
    pub fn max_over(self, duration: f64) -> f64 {
        let start = f64::from(self.base).max(Self::MIN_SCALE);
        if self.rate <= 0.0 || !duration.is_finite() || duration <= 0.0 {
            start
        } else {
            (f64::from(self.base) + f64::from(self.rate) * duration).max(start)
        }
    }
}

impl Default for ScaleSpec {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// Declarative trigger combinator attached to a [`CurveTemplate`] (Corollary 7.2).
///
/// Trigger firings execute deterministic Copy-on-Time-Split transitions recorded into
/// `ReplayLog`, preserving Axiom I immutability and bit-identical replay.
#[derive(Clone, Debug, PartialEq)]
pub enum TriggerRule {
    /// Reflect velocity off an SDF wall surface upon `wall_hit` (`v' = v - (1 + e)(v·n)n`),
    /// performing Copy-on-Time-Split up to `max_bounces` times.
    WallReflect {
        /// Coefficient of restitution (`>= 0.0`, e.g. `1.0` for perfectly elastic bounce).
        restitution: f64,
        /// Maximum number of reflections before wall impact terminates the unit.
        max_bounces: u32,
    },
    /// Re-aim a unit toward a snapshot-tracked host entity tag at `at_local_t` seconds
    /// after birth.
    Homing {
        /// Local elapsed time after birth (`> 0.0`) at which the re-aim split fires.
        at_local_t: f64,
        /// Target entity tag resolved from the host's `EntitySnapshot` log (e.g. `"player"`).
        target_tag: String,
        /// Outgoing linear speed in world units per second (`> 0.0`).
        speed: f64,
    },
    /// Fires on entering or exiting the proximity radius of any entity matching `filter`,
    /// applying `patch` via deterministic Copy-on-Time-Split (aggregate `in_zone` + hysteresis).
    Proximity {
        /// `Enter` or `Exit`.
        kind: ProximityKind,
        /// Logical tag filter (`include` & `!exclude`), resolved to 64-bit masks at load time.
        filter: TagFilter,
        /// Sensing radius in world units (`> 0.0`).
        radius: f64,
        /// Dynamic trajectory & appearance patch applied on transition.
        patch: TriggerPatch,
    },
    /// Fires once at local elapsed time `at_local_t` after birth, applying any kinematic,
    /// visual, or lifecycle [`TriggerPatch`] (e.g. time-stop `speed_scale: 0.0`, re-accel, color shift).
    TimedPatch {
        /// Local elapsed time after birth (`> 0.0`) at which the patch fires.
        at_local_t: f64,
        /// Dynamic trajectory, appearance, or lifecycle patch.
        patch: TriggerPatch,
    },
}

/// Per-shot coordinate attachment policy controlling how spawned units bind to a host anchor.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum AttachMode {
    /// Inherit the spell-level `ProgramOrigin` supplied by the host at load time.
    #[default]
    Default = 0,
    /// Sample the resolved anchor once at emission time (`t_origin`/`t_birth`), then fly freely.
    Spawn = 1,
    /// Continuously follow the resolved live anchor transform after birth.
    Follow = 2,
    /// Ignore any moving anchor and spawn directly in world coordinates.
    World = 3,
}

impl AttachMode {
    pub(crate) fn from_tag(tag: u8) -> Result<Self, IrError> {
        match tag {
            0 => Ok(Self::Default),
            1 => Ok(Self::Spawn),
            2 => Ok(Self::Follow),
            3 => Ok(Self::World),
            _ => Err(IrError::InvalidBytecode {
                reason: "unknown template AttachMode tag",
            }),
        }
    }
}

/// Per-shot entity-collision & despawn policy declared in `.dmk` (`hit: despawn | pierce | none`).
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum HitPolicy {
    /// Participates in collision/graze and despawns upon hitting a target entity (default).
    #[default]
    Despawn = 0,
    /// Participates in collision/graze without despawning on entity hits (beams, piercing shots).
    Pierce = 1,
    /// Pure visual decoration; skipped by collision and graze queries entirely.
    None = 2,
}

impl HitPolicy {
    pub(crate) fn from_tag(tag: u8) -> Result<Self, IrError> {
        match tag {
            0 => Ok(Self::Despawn),
            1 => Ok(Self::Pierce),
            2 => Ok(Self::None),
            _ => Err(IrError::InvalidBytecode {
                reason: "unknown template HitPolicy tag",
            }),
        }
    }
}

/// Per-shot terrain/wall interaction policy declared in `.dmk` (`wall: pass | despawn`).
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum WallPolicy {
    /// Passes through solid terrain on both server and client (default for Touhou danmaku).
    #[default]
    Pass = 0,
    /// Despawns upon contacting solid terrain (enables server `WallBarrier` and client wall clipping).
    Despawn = 1,
}

impl WallPolicy {
    pub(crate) fn from_tag(tag: u8) -> Result<Self, IrError> {
        match tag {
            0 => Ok(Self::Pass),
            1 => Ok(Self::Despawn),
            _ => Err(IrError::InvalidBytecode {
                reason: "unknown template WallPolicy tag",
            }),
        }
    }
}

/// Shared curve, SDF, and visual template referenced by one or more [`SpawnInstance`] entries.
#[derive(Clone, Debug, PartialEq)]
pub struct CurveTemplate {
    /// Base closed-form trajectory evaluated from local segment time `tau`.
    pub trajectory: TrajectoryPrimitive,
    /// Validated 3D SDF hitbox with proven upper Lipschitz bound.
    pub sdf: ValidatedSdf,
    /// Conservative bounding radius for spatial hashing and broad-phase sweeps.
    pub bounding_radius: f64,
    /// Natural segment lifetime duration (`>= 0.0`, or `f64::INFINITY`).
    pub lifetime: f64,
    /// Base linear RGBA color.
    pub color_rgba: [f32; 4],
    /// Base emissive intensity.
    pub emissive: f32,
    /// Host texture atlas identifier (used directly when `asset_symbol` is `None`).
    pub atlas_id: u32,
    /// Optional symbolic asset name declared in [`BindingManifest`] and resolved via host
    /// bindings at load time (zero hot-path cost).
    pub asset_symbol: Option<String>,
    /// Per-template coordinate attachment policy (`Default` inherits the spell-level origin).
    pub attach_mode: AttachMode,
    /// Optional symbolic anchor name (`BindingKind::Anchor`) resolved via host bindings at load time.
    pub anchor_symbol: Option<String>,
    /// Declarative trigger rules (e.g. `on wall_hit: reflect(...)`, `on enter(...) { ... }`).
    pub triggers: Vec<TriggerRule>,
    /// Optional closed-form periodic multi-color / flash palette evaluated in `O(1)` time.
    pub color_cycle: Option<ColorCycle>,
    /// Optional closed-form lifecycle envelope (`telegraph` -> `expand` -> `hold` -> `collapse`).
    pub envelope: Option<LifecycleEnvelope>,
    /// Entity collision and despawn policy (`Despawn`, `Pierce`, or `None` for pure visual shots).
    pub hit_policy: HitPolicy,
    /// Terrain/wall interaction policy (`Pass` by default, or `Despawn` on solid impact).
    pub wall_policy: WallPolicy,
    /// Closed-form dynamic scale (`base` + linear `rate` per second).
    pub scale: ScaleSpec,
    /// Optional visual spin angular velocity around the local forward axis in radians/second (`0.0` = none).
    pub spin_rad: f32,
    /// Optional source `shot <name>` identifier from `.dmk` (cold metadata; `None` if unnamed).
    pub shot_name: Option<String>,
}

impl CurveTemplate {
    /// Constructs a [`CurveTemplate`] with default visual/attachment/trigger metadata.
    pub fn new(
        trajectory: TrajectoryPrimitive,
        sdf: ValidatedSdf,
        bounding_radius: f64,
        lifetime: f64,
    ) -> Self {
        Self {
            trajectory,
            sdf,
            bounding_radius,
            lifetime,
            color_rgba: [1.0; 4],
            emissive: 1.0,
            atlas_id: 0,
            asset_symbol: None,
            attach_mode: AttachMode::Default,
            anchor_symbol: None,
            triggers: Vec::new(),
            color_cycle: None,
            envelope: None,
            hit_policy: HitPolicy::Despawn,
            wall_policy: WallPolicy::Pass,
            scale: ScaleSpec::IDENTITY,
            spin_rad: 0.0,
            shot_name: None,
        }
    }
}

/// Closed-form 4-stage lifecycle envelope (`telegraph` -> `expand` -> `hold` -> `collapse`).
///
/// Evaluated in `O(1)` time from local elapsed time `tau = t - t_birth` and `lifetime`:
/// - `[0, telegraph)`: non-colliding thin warning/telegraph phase.
/// - `[telegraph, telegraph + expand)`: smooth expansion (collision activates at 50% width).
/// - `[telegraph + expand, lifetime - collapse)`: full-width active hold phase.
/// - `[lifetime - collapse, lifetime]`: smooth collapse & fade (collision disables below 50% width).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LifecycleEnvelope {
    /// Non-colliding warning/telegraph duration in seconds (`>= 0.0`).
    pub telegraph: f32,
    /// Smooth expansion duration in seconds (`>= 0.0`).
    pub expand: f32,
    /// Smooth collapse/fade-out duration in seconds (`>= 0.0`).
    pub collapse: f32,
}

impl LifecycleEnvelope {
    /// Identity envelope (instant full width and immediate collision).
    pub const NONE: Self = Self {
        telegraph: 0.0,
        expand: 0.0,
        collapse: 0.0,
    };

    /// Returns `true` when all envelope durations are zero (no gating or ramp).
    #[inline]
    pub fn is_none(&self) -> bool {
        self.telegraph <= 0.0 && self.expand <= 0.0 && self.collapse <= 0.0
    }

    /// Returns the `[active_start, active_end]` global simulation time window during which
    /// this unit's SDF hitbox is collidable.
    #[inline]
    pub fn collidable_window(&self, t_start: f64, lifetime: f64) -> (f64, f64) {
        if self.is_none() {
            let end = if lifetime.is_finite() {
                t_start + lifetime.max(0.0)
            } else {
                f64::INFINITY
            };
            return (t_start, end);
        }
        let t_tele = f64::from(self.telegraph.max(0.0));
        let t_exp = f64::from(self.expand.max(0.0));
        let t_col = f64::from(self.collapse.max(0.0));
        let active_start = t_start + t_tele + 0.5 * t_exp;
        let active_end = if lifetime.is_finite() {
            t_start + (lifetime - 0.5 * t_col).max(0.0)
        } else {
            f64::INFINITY
        };
        (active_start, active_end)
    }

    /// Evaluates `[width_scale, reach, telegraph_mix, fade]` in `O(1)` time for GPU shaders.
    #[inline]
    pub fn eval(&self, tau: f64, lifetime: f64) -> [f32; 4] {
        if self.is_none() {
            return [1.0, 1.0, 0.0, 1.0];
        }
        let tau = tau.max(0.0);
        let t_tele = f64::from(self.telegraph.max(0.0));
        let t_exp = f64::from(self.expand.max(0.0));
        let t_col = f64::from(self.collapse.max(0.0));

        let reach = if t_tele > 0.0 {
            smoothstep_f64(0.0, t_tele.min(0.10).max(0.02), tau)
        } else if t_exp > 0.0 {
            smoothstep_f64(0.0, (t_exp * 0.85).max(0.04), tau)
        } else {
            1.0
        };

        let telegraph_mix = if t_tele > 0.0 {
            if tau < t_tele {
                1.0
            } else if t_exp > 0.0 {
                1.0 - smoothstep_f64(t_tele, t_tele + (t_exp * 0.65).max(0.01), tau)
            } else {
                0.0
            }
        } else {
            0.0
        };

        let expand_w = if tau < t_tele {
            0.0
        } else if t_exp > 0.0 {
            smoothstep_f64(t_tele, t_tele + t_exp, tau)
        } else {
            1.0
        };

        let collapse_w = if t_col > 0.0 && lifetime.is_finite() {
            smoothstep_f64(0.0, t_col, (lifetime - tau).max(0.0))
        } else {
            1.0
        };

        let fade_in = if t_tele > 0.0 {
            smoothstep_f64(0.0, t_tele.min(0.06).max(0.01), tau)
        } else if t_exp > 0.0 {
            smoothstep_f64(0.0, (t_exp * 0.5).max(0.02), tau)
        } else {
            1.0
        };

        [
            (expand_w * collapse_w) as f32,
            reach as f32,
            telegraph_mix as f32,
            (fade_in * collapse_w) as f32,
        ]
    }
}

#[inline]
fn smoothstep_f64(edge0: f64, edge1: f64, x: f64) -> f64 {
    let span = edge1 - edge0;
    if span <= 1e-9 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / span).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Lightweight per-instance spawn referencing a shared [`CurveTemplate`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpawnInstance {
    /// Index into [`KirProgram::templates`].
    pub template_id: u32,
    /// Inclusive birth timestamp in global simulation seconds.
    pub t_birth: f64,
    /// Optional timestamp at which a birth-sampled program origin anchor is evaluated.
    pub t_origin: Option<f64>,
    /// World-space translation offset applied to the template trajectory origin.
    pub position_offset: Vec3,
    /// Yaw rotation in radians around the +Y axis applied to trajectory velocity/acceleration.
    pub yaw_rad: f64,
    /// Local pitch elevation angle in radians applied before yaw rotation.
    pub pitch_rad: f64,
    /// Collision group bitmask.
    pub collision_group: u32,
    /// Collision filter bitmask.
    pub collision_mask: u32,
}

impl SpawnInstance {
    /// Returns the global simulation timestamp at which a birth-sampled origin anchor
    /// should be evaluated for this instance.
    pub fn origin_sample_time(&self) -> f64 {
        self.t_origin.unwrap_or(self.t_birth)
    }
}

/// Static resource or configuration binding category declared in a `.kir` manifest.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum BindingKind {
    /// Static world-space anchor reference.
    Anchor = 0,
    /// Symbolic visual asset reference resolved by the host/renderer.
    Asset = 1,
    /// Symbolic material schema reference.
    Material = 2,
    /// Static load-time scalar parameter (for example difficulty or speed multiplier).
    Parameter = 3,
}

/// Single static binding requirement emitted in [`BindingManifest`].
#[derive(Clone, Debug, PartialEq)]
pub struct BindingEntry {
    /// Binding category.
    pub kind: BindingKind,
    /// Author-chosen opaque symbol name.
    pub symbol: String,
    /// `true` if the host must explicitly supply this binding; `false` if optional.
    pub required: bool,
    /// Explicit deterministic fallback value when `required == false` (`None` when required).
    pub default_value: Option<f64>,
}

/// Static capability and resource contract emitted by `kiseki-dsl` and validated
/// atomically by the host loader before activating a `.kir` program.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BindingManifest {
    /// Declared static resource and parameter bindings.
    pub bindings: Vec<BindingEntry>,
    /// Required entity tags that the host's snapshot pipeline must support.
    pub required_tags: Vec<String>,
}

/// Pattern-level cast orientation policy declared in `.dmk` (`pose: look | horizontal | world`).
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum PoseMode {
    /// Follow full caster look orientation (`yaw` + `pitch`, default).
    #[default]
    Look = 0,
    /// Follow horizontal `yaw` only, keeping the pattern level (`pitch = 0`).
    Horizontal = 1,
    /// Ignore caster orientation completely (`yaw = 0`, `pitch = 0`; world-aligned).
    World = 2,
}

impl PoseMode {
    pub(crate) fn from_tag(tag: u8) -> Result<Self, IrError> {
        match tag {
            0 => Ok(Self::Look),
            1 => Ok(Self::Horizontal),
            2 => Ok(Self::World),
            _ => Err(IrError::InvalidBytecode {
                reason: "unknown KirProgram PoseMode tag",
            }),
        }
    }

    /// Filters host-supplied `(yaw_rad, pitch_rad)` according to this orientation policy.
    #[inline]
    pub const fn filter_angles(self, yaw_rad: f32, pitch_rad: f32) -> (f32, f32) {
        match self {
            Self::Look => (yaw_rad, pitch_rad),
            Self::Horizontal => (yaw_rad, 0.0),
            Self::World => (0.0, 0.0),
        }
    }
}

/// Versioned, self-contained `.kir` simulation program.
#[derive(Clone, Debug, PartialEq)]
pub struct KirProgram {
    /// Schema version written into the `.kir` header.
    pub schema: SchemaVersion,
    /// Deduplicated curve/SDF templates (enabling isomorphic `Repeat` branch folding).
    pub templates: Vec<CurveTemplate>,
    /// Lightweight spawn instances referencing `templates`.
    pub spawns: Vec<SpawnInstance>,
    /// Compact parametric emission operators expanded deterministically at load time.
    pub emit_ops: Vec<EmitOp>,
    /// Child emission operators referenced by [`BurstTrigger::child_op_index`].
    pub burst_ops: Vec<EmitOp>,
    /// Static resource bindings and required entity tags validated at load time.
    pub manifest: BindingManifest,
    /// Pattern-level host orientation policy (`look` / `horizontal` / `world`).
    pub pose: PoseMode,
}

impl KirProgram {
    /// Creates a new program tagged with [`CURRENT_SCHEMA_VERSION`] and an empty [`BindingManifest`].
    pub fn new(templates: Vec<CurveTemplate>, spawns: Vec<SpawnInstance>) -> Self {
        Self::with_manifest(templates, spawns, BindingManifest::default())
    }

    /// Creates a new program tagged with [`CURRENT_SCHEMA_VERSION`] and an explicit [`BindingManifest`].
    pub fn with_manifest(
        templates: Vec<CurveTemplate>,
        spawns: Vec<SpawnInstance>,
        manifest: BindingManifest,
    ) -> Self {
        Self::with_emit_ops(templates, spawns, Vec::new(), Vec::new(), manifest)
    }

    /// Creates a new program with both optional direct `spawns` and parametric `emit_ops`/`burst_ops`.
    pub fn with_emit_ops(
        templates: Vec<CurveTemplate>,
        spawns: Vec<SpawnInstance>,
        emit_ops: Vec<EmitOp>,
        burst_ops: Vec<EmitOp>,
        manifest: BindingManifest,
    ) -> Self {
        Self {
            schema: CURRENT_SCHEMA_VERSION,
            templates,
            spawns,
            emit_ops,
            burst_ops,
            manifest,
            pose: PoseMode::Look,
        }
    }

    /// Sets the pattern-level [`PoseMode`] orientation policy.
    pub const fn with_pose(mut self, pose: PoseMode) -> Self {
        self.pose = pose;
        self
    }
}
