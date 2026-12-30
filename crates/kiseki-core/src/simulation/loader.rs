//! Atomic `.kir` bytecode loading, symbolic host binding resolution, and direct batch SoA ingestion.

use std::collections::{HashMap, HashSet};

use kiseki_ir::{
    AttachMode, BindingKind, BindingManifest, CURRENT_SCHEMA_VERSION, CurveTemplate, KirProgram,
    SdfNode, SdfPrimitive, SpawnInstance, TrajectoryPrimitive, Vec3, pitch_trajectory,
    rotate_pitch_vec3,
};

use crate::appearance::AppearanceProgram;
use crate::error::CoreError;
use crate::math::SimTime;
use crate::simulation::{ProgramOrigin, SimulationWorld, eval_trajectory_velocity};
use crate::storage::{
    AnchorId, AppearanceId, ColdPayload, SegmentHeader, SegmentRecord, UnitId,
};

/// Host-supplied static bindings and supported entity tag capabilities validated atomically
/// when loading a `.kir` program into [`SimulationWorld`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HostBindings {
    provided: HashMap<(BindingKind, String), f64>,
    supported_tags: HashSet<String>,
}

impl HostBindings {
    /// Creates an empty host binding set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a static binding `(kind, symbol)` with an associated numeric value (`0.0` for handles).
    pub fn bind(mut self, kind: BindingKind, symbol: impl Into<String>, value: f64) -> Self {
        self.provided.insert((kind, symbol.into()), value);
        self
    }

    /// Declares that the host's snapshot pipeline supports `tag`.
    pub fn support_tag(mut self, tag: impl Into<String>) -> Self {
        self.supported_tags.insert(tag.into());
        self
    }

    /// Resolves a binding value from the host, falling back to an optional entry's explicit default.
    pub fn resolve(&self, kind: BindingKind, symbol: &str) -> Option<f64> {
        self.provided.get(&(kind, symbol.to_string())).copied()
    }

    /// Returns `true` if `tag` is declared as supported by this host capability set.
    pub fn supports_tag(&self, tag: &str) -> bool {
        self.supported_tags.contains(tag)
    }

    /// Atomically validates `manifest` against this host capability set.
    pub fn validate_manifest(&self, manifest: &BindingManifest) -> Result<(), CoreError> {
        for entry in &manifest.bindings {
            if entry.required && !self.provided.contains_key(&(entry.kind, entry.symbol.clone())) {
                return Err(CoreError::MissingRequiredBinding {
                    kind: entry.kind,
                    symbol: entry.symbol.clone(),
                });
            }
        }
        for tag in &manifest.required_tags {
            if !self.supported_tags.contains(tag) {
                return Err(CoreError::UnsupportedRequiredTag { tag: tag.clone() });
            }
        }
        Ok(())
    }
}

/// Per-template load-time state precomputed once before streaming instances into SoA columns.
struct PreparedTemplate {
    effective_anchor: Option<AnchorId>,
    base_appearance: AppearanceProgram,
    /// Pre-interned [`AppearanceId`] for non-capsule templates (avoids per-unit hash lookups).
    pre_interned_appearance: Option<AppearanceId>,
    /// Optional local capsule geometry `(mid, half_vec, radius)` extracted once per template.
    capsule: Option<(Vec3, Vec3, f64)>,
    /// Shared index into `SimulationWorld::trigger_programs` if this template declares triggers.
    trigger_program_id: Option<u32>,
    /// 1-based index into `SimulationWorld::shot_names` (`0` = unnamed).
    shot_name_id: u64,
}

impl SimulationWorld {
    /// Atomically validates and loads a compiled `.kir` binary program into this world
    /// using an empty [`HostBindings`] set.
    pub fn load_kir_program(&mut self, bytes: &[u8]) -> Result<Vec<UnitId>, CoreError> {
        self.load_kir_program_with_bindings(bytes, &HostBindings::default())
    }

    /// Atomically validates schema version, [`kiseki_ir::BindingManifest`], and payloads before
    /// loading a compiled `.kir` binary program into this world at the world origin.
    pub fn load_kir_program_with_bindings(
        &mut self,
        bytes: &[u8],
        host_bindings: &HostBindings,
    ) -> Result<Vec<UnitId>, CoreError> {
        self.load_kir_program_with_origin(bytes, host_bindings, ProgramOrigin::WorldOrigin)
    }

    /// Atomically validates schema version, [`kiseki_ir::BindingManifest`], `origin` anchor
    /// validity, and payloads before streaming all direct `spawns` and parametric `emit_ops`
    /// directly into SoA columnar storage without intermediate `SpawnUnitSpec` staging.
    pub fn load_kir_program_with_origin(
        &mut self,
        bytes: &[u8],
        host_bindings: &HostBindings,
        origin: ProgramOrigin,
    ) -> Result<Vec<UnitId>, CoreError> {
        let program = KirProgram::decode(bytes, CURRENT_SCHEMA_VERSION)?;
        host_bindings.validate_manifest(&program.manifest)?;
        self.pose = program.pose;

        if let ProgramOrigin::AttachedAnchor(anchor_id)
        | ProgramOrigin::BirthSampledAnchor(anchor_id) = origin
        {
            let _depth = self.anchors.depth(anchor_id)?;
        }

        let (resolved_atlas_ids, resolved_anchors) =
            self.resolve_template_bindings(&program, host_bindings)?;
        let origin_anchor = match origin {
            ProgramOrigin::AttachedAnchor(id) | ProgramOrigin::BirthSampledAnchor(id) => Some(id),
            ProgramOrigin::WorldOrigin
            | ProgramOrigin::FixedOffset(_)
            | ProgramOrigin::FixedPose { .. } => None,
        };
        let cast_pose = match origin {
            ProgramOrigin::FixedPose {
                origin,
                yaw_rad,
                pitch_rad,
            } => Some((origin, yaw_rad, pitch_rad)),
            _ => None,
        };

        let total_instances = program.total_instance_count()?;
        if total_instances == 0 {
            return Ok(Vec::new());
        }

        // Collect named shots referenced by `shot:<name>` proximity triggers so only those
        // few sensor targets are indexed in `shot_units_by_name` (O(K) with tiny K, zero overhead otherwise).
        let mut sensor_shot_names: HashSet<String> = HashSet::new();
        for tpl in &program.templates {
            for rule in &tpl.triggers {
                if let kiseki_ir::TriggerRule::Proximity { filter, .. } = rule {
                    for tag in &filter.include {
                        if let Some(sname) = tag.strip_prefix("shot:") {
                            sensor_shot_names.insert(sname.to_owned());
                        }
                    }
                }
            }
        }

        // All validation has now succeeded; prepare per-template caches once before streaming.
        let mut prepared = Vec::with_capacity(program.templates.len());
        for (tpl_idx, tpl) in program.templates.iter().enumerate() {
            let mut base_appearance =
                AppearanceProgram::solid(tpl.color_rgba, tpl.emissive, resolved_atlas_ids[tpl_idx]);
            if let Some(cycle) = tpl.color_cycle {
                base_appearance = base_appearance.with_color_cycle(cycle);
            }
            if let Some(env) = tpl.envelope
                && !env.is_none()
            {
                base_appearance = base_appearance.with_envelope(env, tpl.lifetime);
            }
            if !tpl.scale.is_identity() {
                base_appearance = base_appearance.with_scale(tpl.scale);
            }
            if tpl.spin_rad != 0.0 {
                base_appearance.base_params[2] = tpl.spin_rad;
            }
            let capsule = extract_capsule_geometry(tpl.sdf.node());
            let pre_interned_appearance = if capsule.is_none() {
                Some(self.appearances.intern(base_appearance))
            } else {
                None
            };
            let shot_name_id = match tpl.shot_name.as_deref() {
                Some(name) if !name.is_empty() => {
                    if let Some(pos) = self.shot_names.iter().position(|s| s == name) {
                        (pos + 1) as u64
                    } else {
                        self.shot_names.push(name.to_string());
                        self.shot_names.len() as u64
                    }
                }
                _ => 0,
            };
            let trigger_program_id = if tpl.triggers.is_empty() {
                None
            } else {
                let id = self.trigger_programs.len() as u32;
                self.trigger_programs.push(tpl.triggers.clone());
                Some(id)
            };
            prepared.push(PreparedTemplate {
                effective_anchor: resolved_anchors[tpl_idx].or(origin_anchor),
                base_appearance,
                pre_interned_appearance,
                capsule,
                trigger_program_id,
                shot_name_id,
            });
        }

        self.units.reserve(total_instances);
        self.cold.reserve(total_instances);
        let mut spawned = Vec::with_capacity(total_instances);

        program.for_each_expanded_spawn::<CoreError, _>(|spawn| {
            let tpl_idx = spawn.template_id as usize;
            let tpl = &program.templates[tpl_idx];
            let prep = &prepared[tpl_idx];

            let (world_offset, unit_anchor) = self.resolve_spawn_attachment(
                &spawn,
                tpl.attach_mode,
                prep.effective_anchor,
                origin,
            )?;

            if let (Some(aid), Some((c_origin, cyaw, cpitch))) = (unit_anchor, cast_pose) {
                self.anchors
                    .seed_default_pose_if_unset(aid, c_origin, cyaw, cpitch)?;
            }

            let apply_static_pose = unit_anchor.is_none() && tpl.attach_mode != AttachMode::World;
            let (final_offset, bounding_radius, appearance, appearance_id) =
                if let Some((local_mid, local_half, tube_radius)) = prep.capsule {
                    let pitched_mid = rotate_pitch_vec3(local_mid, spawn.pitch_rad);
                    let pitched_half = rotate_pitch_vec3(local_half, spawn.pitch_rad);
                    let rot_mid = rotate_yaw(pitched_mid, spawn.yaw_rad);
                    let mut rot_half = rotate_yaw(pitched_half, spawn.yaw_rad);
                    if let Some((_, cyaw, cpitch)) = cast_pose
                        && apply_static_pose
                    {
                        rot_half = rotate_pose_vec3(rot_half, cyaw, cpitch);
                    }
                    let half_len = (rot_half.x * rot_half.x
                        + rot_half.y * rot_half.y
                        + rot_half.z * rot_half.z)
                        .sqrt();
                    let app = prep.base_appearance.with_capsule_extent(
                        [rot_half.x as f32, rot_half.y as f32, rot_half.z as f32],
                        tube_radius as f32,
                    );
                    let app_id = self.appearances.intern(app);
                    (world_offset + rot_mid, half_len + tube_radius, app, app_id)
                } else {
                    let app_id = prep
                        .pre_interned_appearance
                        .unwrap_or_else(|| self.appearances.intern(prep.base_appearance));
                    (world_offset, tpl.bounding_radius, prep.base_appearance, app_id)
                };

            let local_traj = transform_trajectory(
                &tpl.trajectory,
                final_offset,
                spawn.yaw_rad,
                spawn.pitch_rad,
            )?;
            let trajectory = if let Some((c_origin, cyaw, cpitch)) = cast_pose
                && apply_static_pose
            {
                apply_cast_pose_to_trajectory(&local_traj, c_origin, cyaw, cpitch)?
            } else {
                local_traj
            };
            let t_raw_death = if tpl.lifetime.is_infinite() {
                f64::INFINITY
            } else {
                spawn.t_birth + tpl.lifetime
            };
            let header = SegmentHeader {
                bounce_count: 0,
                trigger_generation: 0,
                bounding_radius,
                appearance,
            };

            let unit_id = UnitId(self.units.len() as u32);
            let seg_id = if unit_anchor.is_none() {
                self.columns.push_unanchored(
                    unit_id,
                    spawn.t_birth,
                    t_raw_death,
                    trajectory,
                    &header,
                    appearance_id,
                )
            } else {
                let id = self.segments.push(SegmentRecord {
                    t_start: spawn.t_birth,
                    t_end: t_raw_death,
                    trajectory,
                    header,
                });
                self.fallback_units.push(unit_id);
                id
            };

            self.units.t_birth.push(spawn.t_birth);
            self.units.t_raw_death.push(t_raw_death);
            self.units.t_kill.push(f64::INFINITY);
            self.units.seg_offset.push(seg_id.0);
            self.units.seg_count.push(1);
            self.units.anchor.push(unit_anchor);
            self.units.collision_group.push(spawn.collision_group);
            self.units.collision_mask.push(spawn.collision_mask);
            self.units.hit_policy.push(tpl.hit_policy);
            self.units.wall_policy.push(tpl.wall_policy);
            self.cold.push(ColdPayload {
                slots: [prep.shot_name_id, 0, 0, 0],
            });
            if let Some(sname) = tpl.shot_name.as_deref()
                && sensor_shot_names.contains(sname)
            {
                self.shot_units_by_name
                    .entry(sname.to_owned())
                    .or_default()
                    .push(unit_id);
            }

            if let Some(program_id) = prep.trigger_program_id {
                let base_vel = eval_trajectory_velocity(&trajectory, 0.0);
                let base_speed = (base_vel.x * base_vel.x
                    + base_vel.y * base_vel.y
                    + base_vel.z * base_vel.z)
                    .sqrt();
                let base_dir = if base_speed > 1e-9 {
                    Vec3::new(
                        base_vel.x / base_speed,
                        base_vel.y / base_speed,
                        base_vel.z / base_speed,
                    )
                } else {
                    Vec3::new(1.0, 0.0, 0.0)
                };
                let base_omega = match trajectory {
                    TrajectoryPrimitive::CircularArc {
                        angular_velocity, ..
                    } => Some(angular_velocity),
                    _ => None,
                };
                let uid_idx = unit_id.0 as usize;
                if uid_idx >= self.unit_trigger_slot.len() {
                    self.unit_trigger_slot.resize(uid_idx + 1, u32::MAX);
                }
                let slot = self.unit_trigger_meta.len() as u32;
                self.unit_trigger_slot[uid_idx] = slot;
                self.unit_trigger_meta.push(crate::simulation::UnitTriggerMeta {
                    program_id,
                    base_appearance_id: appearance_id,
                    base_speed,
                    base_dir,
                    base_omega,
                });
                self.trigger_units.push(unit_id);
            }

            spawned.push(unit_id);
            Ok(())
        })?;

        Ok(spawned)
    }
}

/// Atomically validates `.kir` bytecode and streams unanchored, static-color segments
/// into caller-initialized state `S` without allocating a [`SimulationWorld`].
///
/// Returns `Ok(None)` without invoking `init` or `visitor` when the program exceeds
/// `max_segments` or requires runtime evaluation (`anchor_symbol` or `color_cycle`).
pub fn stream_static_kir_segments<S, I, F>(
    bytes: &[u8],
    host_bindings: &HostBindings,
    origin_offset: Vec3,
    max_segments: usize,
    init: I,
    visitor: F,
) -> Result<Option<S>, CoreError>
where
    I: FnOnce(usize) -> S,
    F: FnMut(&mut S, SimTime, SimTime, TrajectoryPrimitive, SegmentHeader),
{
    stream_static_kir_segments_with_pose(
        bytes,
        host_bindings,
        origin_offset,
        0.0,
        0.0,
        max_segments,
        init,
        visitor,
    )
}

/// Same as [`stream_static_kir_segments`], additionally orienting the entire cast rigidly by
/// `(yaw_rad, pitch_rad)` before translating by `origin_offset` (matching [`ProgramOrigin::FixedPose`]).
#[allow(clippy::too_many_arguments)]
pub fn stream_static_kir_segments_with_pose<S, I, F>(
    bytes: &[u8],
    host_bindings: &HostBindings,
    origin_offset: Vec3,
    yaw_rad: f64,
    pitch_rad: f64,
    max_segments: usize,
    init: I,
    mut visitor: F,
) -> Result<Option<S>, CoreError>
where
    I: FnOnce(usize) -> S,
    F: FnMut(&mut S, SimTime, SimTime, TrajectoryPrimitive, SegmentHeader),
{
    let program = KirProgram::decode(bytes, CURRENT_SCHEMA_VERSION)?;
    host_bindings.validate_manifest(&program.manifest)?;

    let total_instances = program.total_instance_count()?;
    if total_instances > max_segments {
        return Ok(None);
    }

    if !program.burst_ops.is_empty() {
        return Ok(None);
    }

    let mut prepared = Vec::with_capacity(program.templates.len());
    for tpl in &program.templates {
        if tpl.anchor_symbol.is_some()
            || tpl.color_cycle.is_some()
            || !tpl.triggers.is_empty()
        {
            return Ok(None);
        }
        let atlas_id = resolve_template_atlas(tpl, &program, host_bindings)?;
        let mut base_appearance = AppearanceProgram::solid(tpl.color_rgba, tpl.emissive, atlas_id);
        if let Some(env) = tpl.envelope
            && !env.is_none()
        {
            base_appearance = base_appearance.with_envelope(env, tpl.lifetime);
        }
        if !tpl.scale.is_identity() {
            base_appearance = base_appearance.with_scale(tpl.scale);
        }
        if tpl.spin_rad != 0.0 {
            base_appearance.base_params[2] = tpl.spin_rad;
        }
        let capsule = extract_capsule_geometry(tpl.sdf.node());
        prepared.push((base_appearance, capsule));
    }

    let mut state = init(total_instances);
    if total_instances == 0 {
        return Ok(Some(state));
    }

    let has_rot = yaw_rad.abs() > 1e-12 || pitch_rad.abs() > 1e-12;

    program.for_each_expanded_spawn::<CoreError, _>(|spawn| {
        let tpl_idx = spawn.template_id as usize;
        let tpl = &program.templates[tpl_idx];
        let (base_appearance, capsule) = &prepared[tpl_idx];
        let apply_pose = tpl.attach_mode != AttachMode::World;

        let local_offset = if apply_pose && has_rot {
            spawn.position_offset
        } else if apply_pose {
            spawn.position_offset + origin_offset
        } else {
            spawn.position_offset
        };

        let (final_offset, bounding_radius, appearance) =
            if let Some((local_mid, local_half, tube_radius)) = *capsule {
                let pitched_mid = rotate_pitch_vec3(local_mid, spawn.pitch_rad);
                let pitched_half = rotate_pitch_vec3(local_half, spawn.pitch_rad);
                let rot_mid = rotate_yaw(pitched_mid, spawn.yaw_rad);
                let mut rot_half = rotate_yaw(pitched_half, spawn.yaw_rad);
                if apply_pose && has_rot {
                    rot_half = rotate_pose_vec3(rot_half, yaw_rad, pitch_rad);
                }
                let half_len = (rot_half.x * rot_half.x
                    + rot_half.y * rot_half.y
                    + rot_half.z * rot_half.z)
                    .sqrt();
                let app = base_appearance.with_capsule_extent(
                    [rot_half.x as f32, rot_half.y as f32, rot_half.z as f32],
                    tube_radius as f32,
                );
                (local_offset + rot_mid, half_len + tube_radius, app)
            } else {
                (local_offset, tpl.bounding_radius, *base_appearance)
            };

        let local_traj = transform_trajectory(
            &tpl.trajectory,
            final_offset,
            spawn.yaw_rad,
            spawn.pitch_rad,
        )?;
        let trajectory = if apply_pose && has_rot {
            apply_cast_pose_to_trajectory(&local_traj, origin_offset, yaw_rad, pitch_rad)?
        } else {
            local_traj
        };
        let t_raw_death = if tpl.lifetime.is_infinite() {
            f64::INFINITY
        } else {
            spawn.t_birth + tpl.lifetime
        };
        if t_raw_death <= spawn.t_birth {
            return Ok(());
        }
        let header = SegmentHeader {
            bounce_count: 0,
            trigger_generation: 0,
            bounding_radius,
            appearance,
        };
        visitor(&mut state, spawn.t_birth, t_raw_death, trajectory, header);
        Ok(())
    })?;

    Ok(Some(state))
}

impl SimulationWorld {

    fn resolve_template_bindings(
        &self,
        program: &KirProgram,
        host_bindings: &HostBindings,
    ) -> Result<(Vec<u32>, Vec<Option<AnchorId>>), CoreError> {
        let mut atlas_ids = Vec::with_capacity(program.templates.len());
        let mut anchors = Vec::with_capacity(program.templates.len());
        for tpl in &program.templates {
            let atlas_id = resolve_template_atlas(tpl, program, host_bindings)?;
            let anchor_opt = self.resolve_template_anchor(tpl, host_bindings)?;
            atlas_ids.push(atlas_id);
            anchors.push(anchor_opt);
        }
        Ok((atlas_ids, anchors))
    }

    fn resolve_template_anchor(
        &self,
        tpl: &CurveTemplate,
        host_bindings: &HostBindings,
    ) -> Result<Option<AnchorId>, CoreError> {
        let Some(symbol) = &tpl.anchor_symbol else {
            return Ok(None);
        };
        let Some(val) = host_bindings.resolve(BindingKind::Anchor, symbol) else {
            return Err(CoreError::MissingRequiredBinding {
                kind: BindingKind::Anchor,
                symbol: symbol.clone(),
            });
        };
        let anchor_id = AnchorId(val.max(0.0).round() as u32);
        let _depth = self.anchors.depth(anchor_id)?;
        Ok(Some(anchor_id))
    }

    fn resolve_spawn_attachment(
        &self,
        spawn: &SpawnInstance,
        attach_mode: AttachMode,
        effective_anchor: Option<AnchorId>,
        origin: ProgramOrigin,
    ) -> Result<(Vec3, Option<AnchorId>), CoreError> {
        match attach_mode {
            AttachMode::Default => match origin {
                ProgramOrigin::WorldOrigin | ProgramOrigin::FixedPose { .. } => {
                    Ok((spawn.position_offset, None))
                }
                ProgramOrigin::FixedOffset(off) => Ok((spawn.position_offset + off, None)),
                ProgramOrigin::AttachedAnchor(id) => Ok((spawn.position_offset, Some(id))),
                ProgramOrigin::BirthSampledAnchor(id) => {
                    let birth_pos = self
                        .anchors
                        .eval_world_offset(id, spawn.origin_sample_time())?;
                    Ok((spawn.position_offset + birth_pos, None))
                }
            },
            AttachMode::World => Ok((spawn.position_offset, None)),
            AttachMode::Follow => {
                if let Some(id) = effective_anchor {
                    Ok((spawn.position_offset, Some(id)))
                } else if let ProgramOrigin::FixedOffset(off) = origin {
                    Ok((spawn.position_offset + off, None))
                } else {
                    Ok((spawn.position_offset, None))
                }
            }
            AttachMode::Spawn => {
                if let Some(id) = effective_anchor {
                    let birth_pos = self
                        .anchors
                        .eval_world_offset(id, spawn.origin_sample_time())?;
                    Ok((spawn.position_offset + birth_pos, None))
                } else if let ProgramOrigin::FixedOffset(off) = origin {
                    Ok((spawn.position_offset + off, None))
                } else {
                    Ok((spawn.position_offset, None))
                }
            }
        }
    }
}

fn resolve_template_atlas(
    tpl: &CurveTemplate,
    program: &KirProgram,
    host_bindings: &HostBindings,
) -> Result<u32, CoreError> {
    let Some(symbol) = &tpl.asset_symbol else {
        return Ok(tpl.atlas_id);
    };
    if let Some(val) = host_bindings.resolve(BindingKind::Asset, symbol) {
        return Ok(val.max(0.0).round() as u32);
    }
    if let Some(default_val) = program
        .manifest
        .bindings
        .iter()
        .find(|b| b.kind == BindingKind::Asset && b.symbol == *symbol)
        .and_then(|b| b.default_value)
    {
        return Ok(default_val.max(0.0).round() as u32);
    }
    Err(CoreError::MissingRequiredBinding {
        kind: BindingKind::Asset,
        symbol: symbol.clone(),
    })
}

fn extract_capsule_geometry(node: &SdfNode) -> Option<(Vec3, Vec3, f64)> {
    match node {
        SdfNode::Primitive(SdfPrimitive::Capsule { start, end, radius }) => {
            let mid = (*start + *end).scale(0.5);
            let half = (*end - *start).scale(0.5);
            Some((mid, half, *radius))
        }
        SdfNode::Translate { child, offset } => {
            let (mid, half, radius) = extract_capsule_geometry(child)?;
            Some((mid + *offset, half, radius))
        }
        _ => None,
    }
}

pub(crate) fn rotate_yaw(v: Vec3, yaw_rad: f64) -> Vec3 {
    if yaw_rad == 0.0 {
        return v;
    }
    let (sin_y, cos_y) = yaw_rad.sin_cos();
    Vec3::new(v.x * cos_y + v.z * sin_y, v.y, -v.x * sin_y + v.z * cos_y)
}

#[inline]
fn rotate_pose_vec3(v: Vec3, yaw_rad: f64, pitch_rad: f64) -> Vec3 {
    rotate_yaw(rotate_pitch_vec3(v, pitch_rad), yaw_rad)
}

fn apply_cast_pose_to_trajectory(
    traj: &TrajectoryPrimitive,
    origin_offset: Vec3,
    yaw_rad: f64,
    pitch_rad: f64,
) -> Result<TrajectoryPrimitive, CoreError> {
    let rot = |v: Vec3| rotate_pose_vec3(v, yaw_rad, pitch_rad);
    match *traj {
        TrajectoryPrimitive::Static { origin } => {
            Ok(TrajectoryPrimitive::static_at(rot(origin) + origin_offset)?)
        }
        TrajectoryPrimitive::Linear { origin, velocity } => Ok(TrajectoryPrimitive::linear(
            rot(origin) + origin_offset,
            rot(velocity),
        )?),
        TrajectoryPrimitive::ConstantAcceleration {
            origin,
            velocity,
            acceleration,
        } => Ok(TrajectoryPrimitive::constant_acceleration(
            rot(origin) + origin_offset,
            rot(velocity),
            rot(acceleration),
        )?),
        TrajectoryPrimitive::CircularArc {
            center,
            radius,
            initial_angle,
            angular_velocity,
            axial_velocity,
        } => Ok(TrajectoryPrimitive::circular_arc(
            rot(center) + origin_offset,
            radius,
            initial_angle - yaw_rad,
            angular_velocity,
            axial_velocity,
        )?),
        TrajectoryPrimitive::CubicHermite {
            p0,
            v0,
            p1,
            v1,
            duration,
        } => Ok(TrajectoryPrimitive::cubic_hermite(
            rot(p0) + origin_offset,
            rot(v0),
            rot(p1) + origin_offset,
            rot(v1),
            duration,
        )?),
    }
}

fn transform_trajectory(
    base: &TrajectoryPrimitive,
    offset: Vec3,
    yaw_rad: f64,
    pitch_rad: f64,
) -> Result<TrajectoryPrimitive, CoreError> {
    let pitched = if pitch_rad.abs() > 1e-12 {
        pitch_trajectory(base, pitch_rad)
    } else {
        *base
    };
    match pitched {
        TrajectoryPrimitive::Static { origin } => {
            Ok(TrajectoryPrimitive::static_at(rotate_yaw(origin, yaw_rad) + offset)?)
        }
        TrajectoryPrimitive::Linear { origin, velocity } => Ok(TrajectoryPrimitive::linear(
            rotate_yaw(origin, yaw_rad) + offset,
            rotate_yaw(velocity, yaw_rad),
        )?),
        TrajectoryPrimitive::ConstantAcceleration {
            origin,
            velocity,
            acceleration,
        } => Ok(TrajectoryPrimitive::constant_acceleration(
            rotate_yaw(origin, yaw_rad) + offset,
            rotate_yaw(velocity, yaw_rad),
            rotate_yaw(acceleration, yaw_rad),
        )?),
        TrajectoryPrimitive::CircularArc {
            center,
            radius,
            initial_angle,
            angular_velocity,
            axial_velocity,
        } => Ok(TrajectoryPrimitive::circular_arc(
            rotate_yaw(center, yaw_rad) + offset,
            radius,
            initial_angle - yaw_rad,
            angular_velocity,
            axial_velocity,
        )?),
        TrajectoryPrimitive::CubicHermite {
            p0,
            v0,
            p1,
            v1,
            duration,
        } => Ok(TrajectoryPrimitive::cubic_hermite(
            rotate_yaw(p0, yaw_rad) + offset,
            rotate_yaw(v0, yaw_rad),
            rotate_yaw(p1, yaw_rad) + offset,
            rotate_yaw(v1, yaw_rad),
            duration,
        )?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::SegmentId;
    use kiseki_ir::{BranchSegment, EmitBranch, EmitOp, SpawnPattern};

    #[test]
    fn stream_static_kir_matches_world_load() {
        let mut tpl = CurveTemplate::new(
            TrajectoryPrimitive::linear(Vec3::ZERO, Vec3::new(8.0, 0.0, 0.0))
                .expect("valid linear"),
            SdfNode::Primitive(SdfPrimitive::sphere(Vec3::ZERO, 0.2).expect("sphere"))
                .validate()
                .expect("sdf"),
            0.2,
            3.0,
        );
        tpl.color_rgba = [1.0, 0.5, 0.25, 1.0];
        tpl.emissive = 2.0;
        tpl.atlas_id = 3;
        let op = EmitOp {
            pattern: SpawnPattern::Ring {
                radius: 2.0,
                phase_deg: 0.0,
                tilt_deg: 0.0,
            },
            count: 8,
            wave_count: 2,
            t_start: 0.5,
            wave_dt: 1.0,
            phase_step_deg: 15.0,
            collision_group: 1,
            collision_mask: 2,
            branches: vec![EmitBranch {
                segments: vec![BranchSegment {
                    t_offset: 0.0,
                    template_id: 0,
                }],
                bursts: Vec::new(),
            }],
        };
        let kir = KirProgram::with_emit_ops(
            vec![tpl],
            Vec::new(),
            vec![op],
            Vec::new(),
            BindingManifest::default(),
        )
        .encode()
        .expect("encode kir");

        let origin = Vec3::new(10.0, 20.0, 30.0);
        let bindings = HostBindings::new();

        // Exceeding max_segments returns Ok(None) without allocating.
        let capped = stream_static_kir_segments(
            &kir,
            &bindings,
            origin,
            4,
            Vec::<(SimTime, SimTime, TrajectoryPrimitive, SegmentHeader)>::with_capacity,
            |out, s, e, t, h| out.push((s, e, t, h)),
        )
        .expect("capped ok");
        assert!(capped.is_none());

        let streamed = stream_static_kir_segments(
            &kir,
            &bindings,
            origin,
            64,
            Vec::with_capacity,
            |out, s, e, t, h| out.push((s, e, t, h)),
        )
        .expect("stream ok")
        .expect("supported");

        let mut world = SimulationWorld::new();
        let units = world
            .load_kir_program_with_origin(&kir, &bindings, ProgramOrigin::FixedOffset(origin))
            .expect("world load");
        assert_eq!(streamed.len(), units.len());

        for (i, (t_start, t_end, traj, header)) in streamed.into_iter().enumerate() {
            let seg_id = SegmentId(world.units().seg_offset[i]);
            let rec = world.segment_record(seg_id).expect("seg record");
            assert_eq!(t_start, rec.t_start);
            assert_eq!(t_end, rec.t_end);
            assert_eq!(traj, rec.trajectory);
            assert_eq!(header, rec.header);
        }
    }
}
