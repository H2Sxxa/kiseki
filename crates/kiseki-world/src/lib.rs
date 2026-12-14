//! Declarative `.world` scenario parser and deterministic compiler for `kiseki`.
//!
//! Compiles programmable `.world` scripts into:
//! - Initial [`VoxelDelta`] terrain blocks at `t = 0`,
//! - Analytical `f64` entity trajectories (zero per-tick integration),
//! - Chronological [`WorldEventSpec`] statements lowered into `kiseki-core` [`HostEvent`]s
//!   and deterministic [`ReplayLog`]s.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use kiseki_core::{
    AdvancementConfig, AnalyticSolid, AnalyticSolidOp, CompositeEnvironmentSnapshot, CoreError,
    EntitySnapshot, HostBindings, HostEvent, ProgramOrigin, ReplayLog, SegmentHeader, SimTime,
    SimulationWorld, UnitId, Vec3, VoxelDelta, VoxelEnvironmentSnapshot, WallBarrier,
};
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

impl CompiledWorld {
    /// Evaluates the named entity's `f64` pose at `t`, defaulting to `[0.0, 0.9, 0.0]` if absent.
    pub fn entity_pose(&self, name: &str, t: SimTime) -> [f64; 3] {
        self.entities
            .iter()
            .find(|e| e.name == name)
            .map_or([0.0, 0.9, 0.0], |e| e.path.eval(t))
    }

    /// Returns the world-space `f64` emission origin of the paired `.dmk` spell at timestamp `t`.
    pub fn emitter_origin_at(&self, t: SimTime) -> [f64; 3] {
        match &self.spawn_binding {
            WorldSpawnBinding::WorldOrigin => [0.0, 0.0, 0.0],
            WorldSpawnBinding::FixedPos(p) => *p,
            WorldSpawnBinding::EntityBirth(name) | WorldSpawnBinding::EntityAnchor(name) => {
                self.entity_pose(name, t)
            }
        }
    }

    /// Loads a compiled `.kir` spell program into `sim` using this world's [`WorldSpawnBinding`]
    /// and an empty [`HostBindings`] set.
    pub fn load_kir_into_world(
        &self,
        sim: &mut SimulationWorld,
        kir_bytes: &[u8],
    ) -> Result<Vec<UnitId>, CoreError> {
        self.load_kir_into_world_with_bindings(sim, kir_bytes, &HostBindings::default())
    }

    /// Loads a compiled `.kir` spell program into `sim` using this world's [`WorldSpawnBinding`]
    /// and explicit host resource bindings (such as symbolic `BindingKind::Asset` mappings).
    ///
    /// Every `.world` `entity` is also registered as a live [`kiseki_core::AnchorId`] and exposed
    /// via `BindingKind::Anchor` so individual `.dmk` shots can reference named entities via
    /// `anchor: <entity>` or `spawn_origin: <entity>`.
    pub fn load_kir_into_world_with_bindings(
        &self,
        sim: &mut SimulationWorld,
        kir_bytes: &[u8],
        host_bindings: &HostBindings,
    ) -> Result<Vec<UnitId>, CoreError> {
        let mut effective_bindings = host_bindings.clone();
        let mut entity_anchors = Vec::with_capacity(self.entities.len());
        for ent in &self.entities {
            let anchor_id = sim.add_anchor(None, 0.0, ent.path.to_trajectory())?;
            effective_bindings = effective_bindings
                .bind(
                    kiseki_core::BindingKind::Anchor,
                    ent.name.as_str(),
                    f64::from(anchor_id.0),
                )
                .support_tag(ent.name.as_str());
            for tag in &ent.tags {
                effective_bindings = effective_bindings.support_tag(tag.as_str());
            }
            entity_anchors.push((ent.name.as_str(), anchor_id));
        }

        let origin = match &self.spawn_binding {
            WorldSpawnBinding::WorldOrigin => ProgramOrigin::WorldOrigin,
            WorldSpawnBinding::FixedPos(p) => {
                ProgramOrigin::FixedOffset(Vec3::new(p[0], p[1], p[2]))
            }
            WorldSpawnBinding::EntityBirth(name) => {
                if let Some(&(_, anchor_id)) = entity_anchors.iter().find(|&&(n, _)| n == *name) {
                    ProgramOrigin::BirthSampledAnchor(anchor_id)
                } else {
                    ProgramOrigin::WorldOrigin
                }
            }
            WorldSpawnBinding::EntityAnchor(name) => {
                if let Some(&(_, anchor_id)) = entity_anchors.iter().find(|&&(n, _)| n == *name) {
                    ProgramOrigin::AttachedAnchor(anchor_id)
                } else {
                    ProgramOrigin::WorldOrigin
                }
            }
        };
        sim.load_kir_program_with_origin(kir_bytes, &effective_bindings, origin)
    }

    /// Computes the active solid voxel coordinates at timestamp `t` (deterministic forward/reverse).
    pub fn solid_voxels_at(&self, t: SimTime) -> Vec<[i32; 3]> {
        let mut set = BTreeSet::<[i32; 3]>::new();
        for d in &self.initial_voxels {
            if d.solid {
                set.insert([d.x, d.y, d.z]);
            } else {
                set.remove(&[d.x, d.y, d.z]);
            }
        }
        for ev in &self.events {
            if ev.t > t {
                break;
            }
            if let WorldAction::VoxelBox { min, max, solid } = ev.action {
                for_each_box_coord(min, max, |x, y, z| {
                    if solid {
                        set.insert([x, y, z]);
                    } else {
                        set.remove(&[x, y, z]);
                    }
                });
            }
        }
        set.into_iter().collect()
    }

    /// Computes the active analytical solids at timestamp `t` (deterministic forward/reverse).
    pub fn solids_at(&self, t: SimTime) -> Vec<(String, AnalyticSolid)> {
        let mut map = BTreeMap::<String, AnalyticSolid>::new();
        for (name, solid) in &self.initial_solids {
            map.insert(name.clone(), *solid);
        }
        for ev in &self.events {
            if ev.t > t {
                break;
            }
            match &ev.action {
                WorldAction::SolidUpsert { name, solid } => {
                    map.insert(name.clone(), *solid);
                }
                WorldAction::SolidRemove { name } => {
                    map.remove(name);
                }
                _ => {}
            }
        }
        map.into_iter().collect()
    }

    /// Builds a universal [`CompositeEnvironmentSnapshot`] combining analytical solids and
    /// optional voxel terrain changes up to `t`.
    pub fn build_environment_at(&self, t: SimTime) -> CompositeEnvironmentSnapshot {
        let mut env = CompositeEnvironmentSnapshot::new(8, 32);
        if !self.initial_solids.is_empty() {
            let ops: Vec<AnalyticSolidOp> = self
                .initial_solids
                .iter()
                .map(|(name, solid)| AnalyticSolidOp::Upsert {
                    id: solid_id_from_name(name),
                    solid: *solid,
                })
                .collect();
            env.apply_analytic_ops(&ops);
        }
        if !self.initial_voxels.is_empty() {
            env.apply_voxel_deltas(&self.initial_voxels);
        }
        for ev in &self.events {
            if ev.t > t {
                break;
            }
            match &ev.action {
                WorldAction::SolidUpsert { name, solid } => {
                    env.apply_analytic_ops(&[AnalyticSolidOp::Upsert {
                        id: solid_id_from_name(name),
                        solid: *solid,
                    }]);
                }
                WorldAction::SolidRemove { name } => {
                    env.apply_analytic_ops(&[AnalyticSolidOp::Remove {
                        id: solid_id_from_name(name),
                    }]);
                }
                WorldAction::VoxelBox { min, max, solid } => {
                    let deltas = expand_box_deltas(*min, *max, *solid);
                    env.apply_voxel_deltas(&deltas);
                }
                _ => {}
            }
        }
        env
    }

    /// Builds a [`VoxelEnvironmentSnapshot`] containing all voxel terrain changes up to `t`.
    pub fn build_terrain_at(&self, t: SimTime) -> VoxelEnvironmentSnapshot {
        let mut env = VoxelEnvironmentSnapshot::new(8, 32);
        if !self.initial_voxels.is_empty() {
            env.apply_delta_batch(&self.initial_voxels);
        }
        for ev in &self.events {
            if ev.t > t {
                break;
            }
            if let WorldAction::VoxelBox { min, max, solid } = ev.action {
                let deltas = expand_box_deltas(min, max, solid);
                env.apply_delta_batch(&deltas);
            }
        }
        env
    }

    /// Lowers all `.world` `at <t>` actions against `world` into a deterministic [`ReplayLog`].
    pub fn compile_replay_log(&self, world: &SimulationWorld) -> ReplayLog {
        let mut replay = ReplayLog::new();
        let mut sim_clone = world.clone();
        let mut env = self.build_environment_at(0.0);

        for ev in &self.events {
            let t = ev.t;
            match &ev.action {
                WorldAction::SolidUpsert { name, solid } => {
                    let ops = vec![AnalyticSolidOp::Upsert {
                        id: solid_id_from_name(name),
                        solid: *solid,
                    }];
                    let host_ev = HostEvent::solid_patch(t, ops);
                    if replay.record(host_ev).is_ok() {
                        let _ = replay.replay_up_to(&mut sim_clone, &mut env, t);
                    }
                }
                WorldAction::SolidRemove { name } => {
                    let ops = vec![AnalyticSolidOp::Remove {
                        id: solid_id_from_name(name),
                    }];
                    let host_ev = HostEvent::solid_patch(t, ops);
                    if replay.record(host_ev).is_ok() {
                        let _ = replay.replay_up_to(&mut sim_clone, &mut env, t);
                    }
                }
                WorldAction::VoxelBox { min, max, solid } => {
                    let deltas = expand_box_deltas(*min, *max, *solid);
                    let host_ev = HostEvent::voxel_patch(t, deltas);
                    if replay.record(host_ev).is_ok() {
                        let _ = replay.replay_up_to(&mut sim_clone, &mut env, t);
                    }
                }
                WorldAction::SplitNearestAim {
                    source_entity,
                    aim_entity,
                    speed,
                } => {
                    let src = self.entity_pose(source_entity, t);
                    let aim = self.entity_pose(aim_entity, t);
                    if let Some((unit, pos, mut next_header)) = pick_nearest_unit(&sim_clone, t, src)
                    {
                        let target = Vec3::new(aim[0], aim[1], aim[2]);
                        let delta = target - pos;
                        let len = (delta.x * delta.x + delta.y * delta.y + delta.z * delta.z).sqrt();
                        let vel = if len > 1e-6 {
                            let s = *speed / len;
                            Vec3::new(delta.x * s, delta.y * s, delta.z * s)
                        } else {
                            Vec3::new(0.0, *speed, 0.0)
                        };
                        next_header.trigger_generation =
                            next_header.trigger_generation.saturating_add(1);
                        let next_traj = TrajectoryPrimitive::Linear {
                            origin: pos,
                            velocity: vel,
                        };
                        let host_ev = HostEvent::split_unit(t, unit, next_traj, next_header);
                        if replay.record(host_ev).is_ok() {
                            let _ = sim_clone.split_unit(unit, t, next_traj, next_header);
                        }
                    }
                }
                WorldAction::KillNearest { entity } => {
                    let center = self.entity_pose(entity, t);
                    if let Some((unit, _, _)) = pick_nearest_unit(&sim_clone, t, center) {
                        let host_ev = HostEvent::kill_unit(t, unit);
                        if replay.record(host_ev).is_ok() {
                            let _ = sim_clone.kill_unit(unit, t);
                        }
                    }
                }
                WorldAction::KillRadius { entity, radius } => {
                    let center = self.entity_pose(entity, t);
                    let r2 = radius * radius;
                    let mut to_kill: Vec<UnitId> = Vec::new();
                    let _ = sim_clone.for_each_alive_position(t, |sample| {
                        let dx = sample.world_position.x - center[0];
                        let dy = sample.world_position.y - center[1];
                        let dz = sample.world_position.z - center[2];
                        if dx * dx + dy * dy + dz * dz <= r2 {
                            to_kill.push(sample.unit_id);
                        }
                    });
                    for unit in to_kill {
                        let host_ev = HostEvent::kill_unit(t, unit);
                        if replay.record(host_ev).is_ok() {
                            let _ = sim_clone.kill_unit(unit, t);
                        }
                    }
                }
            }
        }

        // Record initial entity pose snapshots at t = 0 and periodically across the horizon
        // so declarative `.dmk` proximity/homing triggers evaluate deterministically in Studio.
        if !self.entities.is_empty() {
            let sample_horizon = 12.0_f64;
            let dt = 0.2_f64;
            let mut t_s = 0.0_f64;
            while t_s <= sample_horizon + 1e-6 {
                for (ent_idx, ent) in self.entities.iter().enumerate() {
                    let p0 = ent.path.eval(t_s);
                    let p1 = ent.path.eval(t_s + 0.01);
                    let vel = Vec3::new(
                        (p1[0] - p0[0]) * 100.0,
                        (p1[1] - p0[1]) * 100.0,
                        (p1[2] - p0[2]) * 100.0,
                    );
                    let mut bits = sim_clone.tag_bit(&ent.name);
                    for tag in &ent.tags {
                        bits |= sim_clone.tag_bit(tag);
                    }
                    let snap = EntitySnapshot::new(
                        ent.name.as_str(),
                        Vec3::new(p0[0], p0[1], p0[2]),
                        vel,
                    )
                    .with_id_and_bits(ent_idx as u64, bits);
                    let _ = sim_clone.record_entity_snapshot(t_s, snap);
                }
                t_s += dt;
            }
            let mut barrier = WallBarrier::new();
            let cfg = AdvancementConfig {
                max_iterations: 32,
                epsilon: 1e-3,
                normal_epsilon: 1e-3,
            };
            let _ = sim_clone.evaluate_triggers_up_to(
                &mut env,
                &mut barrier,
                &cfg,
                sample_horizon,
                &mut replay,
            );
        }

        replay
    }
}

/// Parses `.world` declarative source into a [`CompiledWorld`] or returns the first [`WorldError`].
pub fn parse_world_script(source: &str) -> Result<CompiledWorld, WorldError> {
    parse_world_script_diagnostics(source).map_err(|errs| {
        errs.into_iter()
            .next()
            .unwrap_or_else(|| parse_err(1, "invalid .world script"))
    })
}

/// Parses `.world` declarative source into a [`CompiledWorld`], collecting all line-accurate
/// [`WorldError`] diagnostics across the entire file instead of stopping at the first error.
pub fn parse_world_script_diagnostics(source: &str) -> Result<CompiledWorld, Vec<WorldError>> {
    let mut world = CompiledWorld {
        name: "untitled_world".to_owned(),
        ..Default::default()
    };
    let mut errors: Vec<WorldError> = Vec::new();

    enum BlockState {
        Root,
        World,
        Entity {
            name: String,
            line: u32,
            path: EntityPath,
            tags: Vec<String>,
        },
        At {
            t: f64,
        },
    }

    let mut state = BlockState::Root;

    for (idx, raw) in source.lines().enumerate() {
        let line1 = idx + 1;
        let trimmed = strip_comment(raw).trim();
        if trimmed.is_empty() {
            continue;
        }

        if trimmed == "}" {
            match std::mem::replace(&mut state, BlockState::World) {
                BlockState::Entity {
                    name,
                    line,
                    path,
                    tags,
                } => {
                    world
                        .entities
                        .push(WorldEntitySpec {
                            name,
                            line,
                            path,
                            tags,
                        });
                    state = BlockState::World;
                }
                BlockState::At { .. } => {
                    state = BlockState::World;
                }
                BlockState::World => {
                    state = BlockState::Root;
                }
                BlockState::Root => {
                    state = BlockState::Root;
                    errors.push(parse_err(line1, "unexpected closing brace '}'"));
                }
            }
            continue;
        }

        match &mut state {
            BlockState::Root => {
                if let Some(rest) = trimmed.strip_prefix("world ") {
                    let name = rest.trim_end_matches('{').trim().to_owned();
                    if name.is_empty() {
                        errors.push(parse_err(line1, "expected world identifier after 'world'"));
                    } else {
                        world.name = name;
                    }
                    state = BlockState::World;
                } else {
                    errors.push(parse_err(
                        line1,
                        "expected 'world <name> {' declaration at top level",
                    ));
                }
            }
            BlockState::World => {
                if let Some(rest) = trimmed.strip_prefix("spawn_origin:") {
                    let val = rest.trim();
                    if val.starts_with('(') {
                        match parse_vec3_f64(val, line1) {
                            Ok(p) => world.spawn_binding = WorldSpawnBinding::FixedPos(p),
                            Err(e) => errors.push(e),
                        }
                    } else if !val.is_empty() {
                        world.spawn_binding = WorldSpawnBinding::EntityBirth(val.to_owned());
                    } else {
                        errors.push(parse_err(
                            line1,
                            "expected 'spawn_origin: (x, y, z)' or 'spawn_origin: <entity>'",
                        ));
                    }
                } else if let Some(rest) = trimmed.strip_prefix("anchor:") {
                    let name = rest.trim();
                    if name.is_empty() {
                        errors.push(parse_err(line1, "expected entity name after 'anchor:'"));
                    } else {
                        world.spawn_binding = WorldSpawnBinding::EntityAnchor(name.to_owned());
                    }
                } else if let Some(rest) = trimmed.strip_prefix("solid ") {
                    match parse_solid_decl(rest, line1) {
                        Ok((name, solid)) => world.initial_solids.push((name, solid)),
                        Err(e) => errors.push(e),
                    }
                } else if let Some(rest) = trimmed.strip_prefix("voxel_box") {
                    match parse_box_range(rest, line1) {
                        Ok((min, max)) => world
                            .initial_voxels
                            .extend(expand_box_deltas(min, max, true)),
                        Err(e) => errors.push(e),
                    }
                } else if let Some(rest) = trimmed.strip_prefix("voxel_clear") {
                    match parse_box_range(rest, line1) {
                        Ok((min, max)) => world
                            .initial_voxels
                            .extend(expand_box_deltas(min, max, false)),
                        Err(e) => errors.push(e),
                    }
                } else if let Some(rest) = trimmed.strip_prefix("entity ") {
                    let name = rest.trim_end_matches('{').trim().to_owned();
                    if name.is_empty() {
                        errors.push(parse_err(line1, "expected entity name after 'entity'"));
                    } else {
                        state = BlockState::Entity {
                            name,
                            line: line1 as u32,
                            path: EntityPath::Fixed([0.0, 0.9, 0.0]),
                            tags: Vec::new(),
                        };
                    }
                } else if let Some(rest) = trimmed.strip_prefix("at ") {
                    let num_str = rest.trim_end_matches('{').trim();
                    match num_str.parse::<f64>() {
                        Ok(t) if t.is_finite() && t >= 0.0 => {
                            state = BlockState::At { t };
                        }
                        Ok(_) => {
                            errors.push(parse_err(
                                line1,
                                "timestamp in 'at' must be finite and >= 0",
                            ));
                            state = BlockState::At { t: 0.0 };
                        }
                        Err(_) => {
                            errors.push(parse_err(
                                line1,
                                format!("invalid timestamp '{num_str}' in 'at'"),
                            ));
                            state = BlockState::At { t: 0.0 };
                        }
                    }
                } else {
                    errors.push(parse_err(
                        line1,
                        format!(
                            "unknown world statement '{trimmed}' (expected spawn_origin, anchor, solid, voxel_box, voxel_clear, entity, or at)"
                        ),
                    ));
                }
            }
            BlockState::Entity { path, tags, .. } => {
                if let Some(rest) = trimmed.strip_prefix("pos:") {
                    match parse_vec3_f64(rest, line1) {
                        Ok(p) => *path = EntityPath::Fixed(p),
                        Err(e) => errors.push(e),
                    }
                } else if let Some(rest) = trimmed.strip_prefix("arc:") {
                    match parse_entity_arc(rest, line1) {
                        Ok(arc) => *path = arc,
                        Err(e) => errors.push(e),
                    }
                } else if let Some(rest) = trimmed.strip_prefix("tag:") {
                    for part in rest.split(',') {
                        let t_name = part.trim();
                        if !t_name.is_empty() {
                            tags.push(t_name.to_owned());
                        }
                    }
                } else {
                    errors.push(parse_err(
                        line1,
                        "expected 'pos: (x, y, z)', 'arc: (...)', or 'tag: <name>, ...'",
                    ));
                }
            }
            BlockState::At { t } => {
                let t_val = *t;
                match parse_at_action(trimmed, line1) {
                    Ok(action) => world.events.push(WorldEventSpec {
                        line: line1 as u32,
                        t: t_val,
                        action,
                    }),
                    Err(e) => errors.push(e),
                }
            }
        }
    }

    if !matches!(state, BlockState::Root) {
        let last_line = source.lines().count().max(1);
        errors.push(parse_err(last_line, "unclosed '{' block before end of file"));
    }

    if !errors.is_empty() {
        return Err(errors);
    }

    world.events.sort_by(|a, b| a.t.total_cmp(&b.t));
    Ok(world)
}

fn parse_at_action(trimmed: &str, line: usize) -> Result<WorldAction, WorldError> {
    if let Some(rest) = trimmed.strip_prefix("solid ") {
        let (name, solid) = parse_solid_decl(rest, line)?;
        return Ok(WorldAction::SolidUpsert { name, solid });
    }
    if let Some(rest) = trimmed.strip_prefix("remove ") {
        let name = rest.trim().to_owned();
        if name.is_empty() {
            return Err(parse_err(line, "expected solid name after 'remove'"));
        }
        return Ok(WorldAction::SolidRemove { name });
    }
    if let Some(rest) = trimmed.strip_prefix("voxel_box") {
        let (min, max) = parse_box_range(rest, line)?;
        return Ok(WorldAction::VoxelBox {
            min,
            max,
            solid: true,
        });
    }
    if let Some(rest) = trimmed.strip_prefix("voxel_clear") {
        let (min, max) = parse_box_range(rest, line)?;
        return Ok(WorldAction::VoxelBox {
            min,
            max,
            solid: false,
        });
    }
    if let Some(rest) = trimmed.strip_prefix("split ") {
        let Some((lhs, rhs)) = rest.split_once("->") else {
            return Err(parse_err(
                line,
                "expected 'split nearest(<entity>) -> aim(<entity>, <speed>)'",
            ));
        };
        let source_entity = parse_call_1(lhs.trim(), "nearest", line)?;
        let (aim_entity, speed_str) = parse_call_2(rhs.trim(), "aim", line)?;
        let speed: f64 = speed_str
            .parse()
            .map_err(|_| parse_err(line, format!("invalid split speed '{speed_str}'")))?;
        return Ok(WorldAction::SplitNearestAim {
            source_entity,
            aim_entity,
            speed: speed.max(0.1),
        });
    }
    if let Some(rest) = trimmed.strip_prefix("kill ") {
        let rest = rest.trim();
        if rest.starts_with("radius(") {
            let (entity, rad_str) = parse_call_2(rest, "radius", line)?;
            let radius: f64 = rad_str
                .parse()
                .map_err(|_| parse_err(line, format!("invalid kill radius '{rad_str}'")))?;
            return Ok(WorldAction::KillRadius {
                entity,
                radius: radius.max(0.1),
            });
        }
        if rest.starts_with("nearest(") {
            let entity = parse_call_1(rest, "nearest", line)?;
            return Ok(WorldAction::KillNearest { entity });
        }
        return Err(parse_err(
            line,
            "expected 'kill radius(<entity>, <r>)' or 'kill nearest(<entity>)'",
        ));
    }
    Err(parse_err(
        line,
        format!(
            "unknown action '{trimmed}' inside 'at' block (expected solid, remove, voxel_box, voxel_clear, split, or kill)"
        ),
    ))
}

fn parse_solid_decl(rest: &str, line: usize) -> Result<(String, AnalyticSolid), WorldError> {
    let Some((lhs, rhs)) = rest.split_once('=') else {
        return Err(parse_err(
            line,
            "expected 'solid <name> = box(...) | sphere(...) | capsule(...) | plane(...)'",
        ));
    };
    let name = lhs.trim().to_owned();
    if name.is_empty() {
        return Err(parse_err(line, "missing solid identifier before '='"));
    }
    let expr = rhs.trim();
    if let Some(inner) = strip_call(expr, "box") {
        let segs: Vec<&str> = inner.split(';').map(str::trim).collect();
        if segs.len() != 2 {
            return Err(parse_err(
                line,
                "box expects 2 semicolon-separated points: box(x0, y0, z0; x1, y1, z1)",
            ));
        }
        let a = parse_vec3_f64(&format!("({})", segs[0]), line)?;
        let b = parse_vec3_f64(&format!("({})", segs[1]), line)?;
        return Ok((
            name,
            AnalyticSolid::Box {
                min: Vec3::new(a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])),
                max: Vec3::new(a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])),
            },
        ));
    }
    if let Some(inner) = strip_call(expr, "sphere") {
        let segs: Vec<&str> = inner.split(';').map(str::trim).collect();
        if segs.len() != 2 {
            return Err(parse_err(
                line,
                "sphere expects center and radius: sphere(cx, cy, cz; radius)",
            ));
        }
        let c = parse_vec3_f64(&format!("({})", segs[0]), line)?;
        let r: f64 = segs[1]
            .parse()
            .map_err(|_| parse_err(line, format!("invalid sphere radius '{}'", segs[1])))?;
        if !r.is_finite() || r <= 0.0 {
            return Err(parse_err(line, "sphere radius must be finite and > 0"));
        }
        return Ok((
            name,
            AnalyticSolid::Sphere {
                center: Vec3::new(c[0], c[1], c[2]),
                radius: r,
            },
        ));
    }
    if let Some(inner) = strip_call(expr, "capsule") {
        let segs: Vec<&str> = inner.split(';').map(str::trim).collect();
        if segs.len() != 3 {
            return Err(parse_err(
                line,
                "capsule expects 2 endpoints and radius: capsule(ax, ay, az; bx, by, bz; radius)",
            ));
        }
        let a = parse_vec3_f64(&format!("({})", segs[0]), line)?;
        let b = parse_vec3_f64(&format!("({})", segs[1]), line)?;
        let r: f64 = segs[2]
            .parse()
            .map_err(|_| parse_err(line, format!("invalid capsule radius '{}'", segs[2])))?;
        if !r.is_finite() || r <= 0.0 {
            return Err(parse_err(line, "capsule radius must be finite and > 0"));
        }
        return Ok((
            name,
            AnalyticSolid::Capsule {
                a: Vec3::new(a[0], a[1], a[2]),
                b: Vec3::new(b[0], b[1], b[2]),
                radius: r,
            },
        ));
    }
    if let Some(inner) = strip_call(expr, "plane") {
        let segs: Vec<&str> = inner.split(';').map(str::trim).collect();
        if segs.len() != 2 {
            return Err(parse_err(
                line,
                "plane expects normal and offset: plane(nx, ny, nz; offset)",
            ));
        }
        let n = parse_vec3_f64(&format!("({})", segs[0]), line)?;
        let offset: f64 = segs[1]
            .parse()
            .map_err(|_| parse_err(line, format!("invalid plane offset '{}'", segs[1])))?;
        return Ok((
            name,
            AnalyticSolid::Plane {
                normal: Vec3::new(n[0], n[1], n[2]),
                offset,
            },
        ));
    }
    Err(parse_err(
        line,
        format!("unknown solid primitive '{expr}' (expected box, sphere, capsule, or plane)"),
    ))
}

fn strip_call<'a>(expr: &'a str, name: &str) -> Option<&'a str> {
    let rest = expr.strip_prefix(name)?.trim_start();
    rest.strip_prefix('(')?.strip_suffix(')')
}

/// Deterministic FNV-1a 32-bit identifier for a named analytical solid.
pub fn solid_id_from_name(name: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for &b in name.as_bytes() {
        hash ^= u32::from(b);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

fn parse_call_1(expr: &str, name: &str, line: usize) -> Result<String, WorldError> {
    let prefix = format!("{name}(");
    let inner = expr
        .strip_prefix(&prefix)
        .and_then(|s| s.strip_suffix(')'))
        .ok_or_else(|| parse_err(line, format!("expected '{name}(<entity>)'")))?;
    let arg = inner.trim();
    if arg.is_empty() {
        return Err(parse_err(line, format!("missing argument in '{name}(...)'")));
    }
    Ok(arg.to_owned())
}

fn parse_call_2(expr: &str, name: &str, line: usize) -> Result<(String, String), WorldError> {
    let prefix = format!("{name}(");
    let inner = expr
        .strip_prefix(&prefix)
        .and_then(|s| s.strip_suffix(')'))
        .ok_or_else(|| parse_err(line, format!("expected '{name}(<entity>, <value>)'")))?;
    let (a, b) = inner
        .split_once(',')
        .ok_or_else(|| parse_err(line, format!("expected 2 arguments in '{name}(a, b)'")))?;
    Ok((a.trim().to_owned(), b.trim().to_owned()))
}

fn parse_box_range(rest: &str, line: usize) -> Result<([i32; 3], [i32; 3]), WorldError> {
    let Some((lhs, rhs)) = rest.split_once("..") else {
        return Err(parse_err(
            line,
            "expected voxel range '(x0, y0, z0) .. (x1, y1, z1)'",
        ));
    };
    let a = parse_vec3_i32(lhs, line)?;
    let b = parse_vec3_i32(rhs, line)?;
    let min = [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])];
    let max = [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])];
    let count = (max[0] - min[0] + 1) as i64
        * (max[1] - min[1] + 1) as i64
        * (max[2] - min[2] + 1) as i64;
    if count > MAX_VOXEL_BOX_VOLUME {
        return Err(parse_err(
            line,
            format!("voxel box volume {count} exceeds limit ({MAX_VOXEL_BOX_VOLUME})"),
        ));
    }
    Ok((min, max))
}

fn parse_vec3_i32(s: &str, line: usize) -> Result<[i32; 3], WorldError> {
    let inner = s
        .trim()
        .strip_prefix('(')
        .and_then(|v| v.strip_suffix(')'))
        .ok_or_else(|| parse_err(line, "expected '(x, y, z)' integer coordinates"))?;
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    if parts.len() != 3 {
        return Err(parse_err(line, "expected exactly 3 integer coordinates"));
    }
    let x = parts[0]
        .parse()
        .map_err(|_| parse_err(line, format!("invalid i32 '{}'", parts[0])))?;
    let y = parts[1]
        .parse()
        .map_err(|_| parse_err(line, format!("invalid i32 '{}'", parts[1])))?;
    let z = parts[2]
        .parse()
        .map_err(|_| parse_err(line, format!("invalid i32 '{}'", parts[2])))?;
    Ok([x, y, z])
}

fn parse_vec3_f64(s: &str, line: usize) -> Result<[f64; 3], WorldError> {
    let inner = s
        .trim()
        .strip_prefix('(')
        .and_then(|v| v.strip_suffix(')'))
        .ok_or_else(|| parse_err(line, "expected '(x, y, z)' coordinates"))?;
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    if parts.len() != 3 {
        return Err(parse_err(line, "expected exactly 3 coordinates"));
    }
    let x = parts[0]
        .parse()
        .map_err(|_| parse_err(line, format!("invalid f64 '{}'", parts[0])))?;
    let y = parts[1]
        .parse()
        .map_err(|_| parse_err(line, format!("invalid f64 '{}'", parts[1])))?;
    let z = parts[2]
        .parse()
        .map_err(|_| parse_err(line, format!("invalid f64 '{}'", parts[2])))?;
    Ok([x, y, z])
}

fn parse_entity_arc(s: &str, line: usize) -> Result<EntityPath, WorldError> {
    let inner = s
        .trim()
        .strip_prefix('(')
        .and_then(|v| v.strip_suffix(')'))
        .ok_or_else(|| {
            parse_err(
                line,
                "expected 'arc: (cx, cy, cz; radius; start_deg; deg_per_sec)'",
            )
        })?;
    let segs: Vec<&str> = inner.split(';').map(str::trim).collect();
    if segs.len() != 4 {
        return Err(parse_err(
            line,
            "arc requires 4 semicolon-separated parts: center; radius; start_deg; deg_per_sec",
        ));
    }
    let center = parse_vec3_f64(&format!("({})", segs[0]), line)?;
    let radius = segs[1]
        .parse()
        .map_err(|_| parse_err(line, format!("invalid arc radius '{}'", segs[1])))?;
    let start_deg = segs[2]
        .parse()
        .map_err(|_| parse_err(line, format!("invalid start_deg '{}'", segs[2])))?;
    let deg_per_sec = segs[3]
        .parse()
        .map_err(|_| parse_err(line, format!("invalid deg_per_sec '{}'", segs[3])))?;
    Ok(EntityPath::Arc {
        center,
        radius,
        start_deg,
        deg_per_sec,
    })
}

fn strip_comment(line: &str) -> &str {
    line.split("//").next().unwrap_or(line)
}

fn parse_err(line: usize, message: impl Into<String>) -> WorldError {
    WorldError::Parse {
        line,
        message: message.into(),
    }
}

fn for_each_box_coord(min: [i32; 3], max: [i32; 3], mut f: impl FnMut(i32, i32, i32)) {
    for x in min[0]..=max[0] {
        for y in min[1]..=max[1] {
            for z in min[2]..=max[2] {
                f(x, y, z);
            }
        }
    }
}

fn expand_box_deltas(min: [i32; 3], max: [i32; 3], solid: bool) -> Vec<VoxelDelta> {
    let mut out = Vec::new();
    for_each_box_coord(min, max, |x, y, z| {
        out.push(VoxelDelta { x, y, z, solid });
    });
    out
}

fn pick_nearest_unit(
    world: &SimulationWorld,
    t: SimTime,
    target: [f64; 3],
) -> Option<(UnitId, Vec3, SegmentHeader)> {
    let mut best: Option<(UnitId, Vec3, SegmentHeader, f64)> = None;
    let _ = world.for_each_alive_position(t, |sample| {
        let dx = sample.world_position.x - target[0];
        let dy = sample.world_position.y - target[1];
        let dz = sample.world_position.z - target[2];
        let d2 = dx * dx + dy * dy + dz * dz;
        if best.is_none_or(|(_, _, _, prev)| d2 < prev) {
            best = Some((
                sample.unit_id,
                sample.world_position,
                sample.segment.header,
                d2,
            ));
        }
    });
    best.map(|(id, pos, hdr, _)| (id, pos, hdr))
}
