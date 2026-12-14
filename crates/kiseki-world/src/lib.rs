//! Declarative `.world` scenario parser and deterministic compiler for `kiseki`.
//!
//! Compiles programmable `.world` scripts into:
//! - Initial [`VoxelDelta`] terrain blocks at `t = 0`,
//! - Analytical `f64` entity trajectories (zero per-tick integration),
//! - Chronological [`WorldEventSpec`] statements lowered into `kiseki-core` [`HostEvent`]s
//!   and deterministic [`ReplayLog`]s.

mod parser;
mod replay;

pub use parser::{parse_world_script, parse_world_script_diagnostics, solid_id_from_name};

use std::path::Path;

use kiseki_core::{AnalyticSolid, SimTime, Vec3, VoxelDelta};
use kiseki_ir::TrajectoryPrimitive;
use thiserror::Error;

/// Maximum allowed voxel count per single `voxel_box` / `voxel_clear` statement.
pub const MAX_VOXEL_BOX_VOLUME: i64 = 4096;

/// How a `.world` scenario was bound to the active `.dmk` spell card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldBindingSource {
    /// Bound via an explicit `// @world <name>` directive inside the `.dmk` file.
    Directive,
    /// Bound automatically by matching a sibling `.world` with the same stem or in the same directory.
    SiblingMatch,
    /// Overridden manually by the host or user.
    ManualOverride,
    /// No `.world` bound (clean empty world with no terrain or host events).
    Empty,
}

impl WorldBindingSource {
    /// Stable lowercase identifier for serialization and UI badges.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Directive => "directive",
            Self::SiblingMatch => "sibling",
            Self::ManualOverride => "override",
            Self::Empty => "empty",
        }
    }
}

/// Candidate `.world` file inspected during automatic world resolution.
#[derive(Clone, Copy, Debug)]
pub struct WorldCandidate<'a> {
    /// Optional disk path of the `.world` file.
    pub path: Option<&'a Path>,
    /// File name (e.g. `arena_demo.world`).
    pub name: &'a str,
}

/// Extracts an optional `// @world <target>` directive from `.dmk` source comments.
///
/// The directive is pure tooling metadata ignored by `kiseki-dsl` and `.kir` compilation.
pub fn extract_world_directive(dmk_source: &str) -> Option<String> {
    for raw in dmk_source.lines() {
        let trimmed = raw.trim();
        let Some(comment) = trimmed.strip_prefix("//") else {
            continue;
        };
        let body = comment.trim();
        if let Some(rest) = body.strip_prefix("@world") {
            let target = rest
                .trim()
                .trim_start_matches(':')
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .trim();
            if !target.is_empty() {
                return Some(target.to_owned());
            }
        }
    }
    None
}

/// Resolves which `.world` candidate should automatically pair with a `.dmk` spell card.
///
/// Resolution order:
/// 1. Explicit `// @world <name>` directive inside `dmk_source` ([`WorldBindingSource::Directive`]).
/// 2. Same-directory same-stem `.world`, or sole `.world` inside a dedicated subdirectory, or global
///    same-stem `.world` ([`WorldBindingSource::SiblingMatch`]).
/// 3. Otherwise `None` (clean empty world).
pub fn resolve_world_binding(
    dmk_path: Option<&Path>,
    dmk_name: &str,
    dmk_source: &str,
    candidates: &[WorldCandidate<'_>],
) -> Option<(usize, WorldBindingSource)> {
    // 1. Explicit // @world <target> directive
    if let Some(target) = extract_world_directive(dmk_source) {
        let target_norm = normalize_world_name(&target);
        if let Some(idx) = candidates
            .iter()
            .position(|c| normalize_world_name(c.name).eq_ignore_ascii_case(&target_norm))
        {
            return Some((idx, WorldBindingSource::Directive));
        }
    }

    let dmk_stem = file_stem_str(dmk_name);
    let dmk_parent = dmk_path.and_then(Path::parent);

    // 2a. Same-directory same-stem match (e.g. spell_demo.dmk <-> spell_demo.world)
    if let Some(parent) = dmk_parent
        && let Some(idx) = candidates.iter().position(|c| {
            c.path.and_then(Path::parent) == Some(parent)
                && file_stem_str(c.name).eq_ignore_ascii_case(dmk_stem)
        })
    {
        return Some((idx, WorldBindingSource::SiblingMatch));
    }

    // 2b. Global same-stem match
    if let Some(idx) = candidates
        .iter()
        .position(|c| file_stem_str(c.name).eq_ignore_ascii_case(dmk_stem))
    {
        return Some((idx, WorldBindingSource::SiblingMatch));
    }

    None
}

fn normalize_world_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name).trim();
    base.strip_suffix(".world").unwrap_or(base).to_owned()
}

fn file_stem_str(name: &str) -> &str {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    base.rsplit_once('.').map_or(base, |(stem, _)| stem)
}

/// Errors produced while parsing or validating a `.world` scenario script.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum WorldError {
    /// Syntax or validation error at a 1-based source line.
    #[error("line {line}: {message}")]
    Parse {
        /// 1-based source line number.
        line: usize,
        /// Actionable diagnostic message.
        message: String,
    },
}

impl WorldError {
    /// Returns the 1-based source line associated with this error.
    pub fn line(&self) -> usize {
        match *self {
            Self::Parse { line, .. } => line,
        }
    }

    /// Returns the diagnostic message without the `line N:` prefix.
    pub fn message(&self) -> &str {
        match self {
            Self::Parse { message, .. } => message,
        }
    }
}

/// Analytical `f64` path of a programmable world entity (e.g. `player_0`).
#[derive(Clone, Debug, PartialEq)]
pub enum EntityPath {
    /// Static world-space `f64` position `[x, y, z]`.
    Fixed([f64; 3]),
    /// Horizontal circular orbit around `center` with `radius`, `start_deg`, and `deg_per_sec`.
    Arc {
        /// Orbit center `[x, y, z]`.
        center: [f64; 3],
        /// Orbit radius in world units.
        radius: f64,
        /// Initial phase angle in degrees at `t = 0`.
        start_deg: f64,
        /// Angular velocity in degrees per second.
        deg_per_sec: f64,
    },
}

impl EntityPath {
    /// Evaluates the exact `f64` entity position at timestamp `t`.
    pub fn eval(&self, t: SimTime) -> [f64; 3] {
        match *self {
            Self::Fixed(pos) => pos,
            Self::Arc {
                center,
                radius,
                start_deg,
                deg_per_sec,
            } => {
                let rad = (start_deg + deg_per_sec * t).to_radians();
                [
                    center[0] + radius * rad.cos(),
                    center[1],
                    center[2] + radius * rad.sin(),
                ]
            }
        }
    }

    /// Lowers this analytical entity path into a `kiseki-ir` [`TrajectoryPrimitive`] suitable for
    /// registering in `SimulationWorld::add_anchor`.
    pub fn to_trajectory(&self) -> TrajectoryPrimitive {
        match *self {
            Self::Fixed(pos) => TrajectoryPrimitive::Linear {
                origin: Vec3::new(pos[0], pos[1], pos[2]),
                velocity: Vec3::ZERO,
            },
            Self::Arc {
                center,
                radius,
                start_deg,
                deg_per_sec,
            } => TrajectoryPrimitive::CircularArc {
                center: Vec3::new(center[0], center[1], center[2]),
                radius: radius.max(0.0),
                initial_angle: start_deg.to_radians(),
                angular_velocity: deg_per_sec.to_radians(),
                axial_velocity: 0.0,
            },
        }
    }
}

/// How the paired `.dmk` spell card's emission origin is placed inside this `.world`.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum WorldSpawnBinding {
    /// Emit from the world origin `(0, 0, 0)` (default).
    #[default]
    WorldOrigin,
    /// Emit from a fixed world-space offset `[x, y, z]`.
    FixedPos([f64; 3]),
    /// Sample the named entity's position at each unit's `t_birth` (independent world flight after birth).
    EntityBirth(String),
    /// Attach all units to the named entity's live anchor (units move continuously with the entity).
    EntityAnchor(String),
}

/// Declarative entity declared inside a `.world` file.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldEntitySpec {
    /// Entity identifier (e.g. `player_0`).
    pub name: String,
    /// 1-based source line number.
    pub line: u32,
    /// Analytical `f64` trajectory.
    pub path: EntityPath,
    /// Logical host tags (e.g. `["living", "hostile"]`) exposed to `.dmk` proximity sensors.
    pub tags: Vec<String>,
}

/// Action executed inside an `at <t> { ... }` block.
#[derive(Clone, Debug, PartialEq)]
pub enum WorldAction {
    /// Inserts or updates a named analytical 3D solid (`HostEvent::SolidBatch`).
    SolidUpsert {
        /// Stable solid collider name.
        name: String,
        /// Analytical solid geometry (`Box`, `Sphere`, `Capsule`, or `Plane`).
        solid: AnalyticSolid,
    },
    /// Removes a named analytical 3D solid (`HostEvent::SolidBatch`).
    SolidRemove {
        /// Solid collider name to remove.
        name: String,
    },
    /// Sets or clears an axis-aligned voxel box (`HostEvent::VoxelBatch`).
    VoxelBox {
        /// Minimum inclusive voxel coordinate.
        min: [i32; 3],
        /// Maximum inclusive voxel coordinate.
        max: [i32; 3],
        /// `true` to place solid voxels, `false` to carve/clear.
        solid: bool,
    },
    /// Splits the unit nearest to `source_entity` and aims it at `aim_entity` with `speed`.
    SplitNearestAim {
        /// Entity used to pick the nearest live unit.
        source_entity: String,
        /// Entity to aim the new trajectory segment toward.
        aim_entity: String,
        /// Linear speed of the deflected trajectory segment.
        speed: f64,
    },
    /// Kills all live units within `radius` of `entity`.
    KillRadius {
        /// Center entity identifier.
        entity: String,
        /// Spherical clear radius in world units.
        radius: f64,
    },
    /// Kills the single live unit nearest to `entity`.
    KillNearest {
        /// Reference entity identifier.
        entity: String,
    },
}

impl WorldAction {
    /// Short stable action tag suitable for traces and UI badges.
    pub const fn tag(&self) -> &'static str {
        match self {
            Self::SolidUpsert { .. } => "solid",
            Self::SolidRemove { .. } => "remove_solid",
            Self::VoxelBox { solid: true, .. } => "voxel_box",
            Self::VoxelBox { solid: false, .. } => "voxel_clear",
            Self::SplitNearestAim { .. } => "split",
            Self::KillRadius { .. } => "kill_radius",
            Self::KillNearest { .. } => "kill_nearest",
        }
    }
}

/// Chronological event declared via `at <t> { ... }`.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldEventSpec {
    /// 1-based source line number.
    pub line: u32,
    /// Deterministic global timestamp in seconds.
    pub t: SimTime,
    /// Declarative action to lower into `HostEvent`(s).
    pub action: WorldAction,
}

/// Compiled declarative `.world` scenario.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CompiledWorld {
    /// World name declared after `world`.
    pub name: String,
    /// How the paired `.dmk` spell card's emission origin is placed in world space.
    pub spawn_binding: WorldSpawnBinding,
    /// Initial analytical solid colliders at `t = 0`.
    pub initial_solids: Vec<(String, AnalyticSolid)>,
    /// Initial solid/cleared voxel deltas at `t = 0`.
    pub initial_voxels: Vec<VoxelDelta>,
    /// Analytical world entities.
    pub entities: Vec<WorldEntitySpec>,
    /// Chronologically sorted timed event specifications.
    pub events: Vec<WorldEventSpec>,
}


