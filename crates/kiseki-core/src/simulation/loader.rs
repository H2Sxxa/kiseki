//! Atomic `.kir` bytecode loading, symbolic host binding resolution, and trajectory transforms.

use std::collections::{HashMap, HashSet};

use kiseki_ir::{
    AttachMode, BindingKind, BindingManifest, CURRENT_SCHEMA_VERSION, CurveTemplate, KirProgram,
    SdfNode, SdfPrimitive, SpawnInstance, TrajectoryPrimitive, Vec3,
};

use crate::appearance::AppearanceProgram;
use crate::error::CoreError;
use crate::simulation::{ProgramOrigin, SimulationWorld, SpawnUnitSpec, eval_trajectory_velocity};
use crate::storage::{AnchorId, ColdPayload, SegmentHeader, UnitId};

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
    /// validity, and payloads before loading a compiled `.kir` binary program into this world.
    pub fn load_kir_program_with_origin(
        &mut self,
        bytes: &[u8],
        host_bindings: &HostBindings,
        origin: ProgramOrigin,
    ) -> Result<Vec<UnitId>, CoreError> {
        let program = KirProgram::decode(bytes, CURRENT_SCHEMA_VERSION)?;
        host_bindings.validate_manifest(&program.manifest)?;

        if let ProgramOrigin::AttachedAnchor(anchor_id)
        | ProgramOrigin::BirthSampledAnchor(anchor_id) = origin
        {
            let _depth = self.anchors.depth(anchor_id)?;
        }

        let (resolved_atlas_ids, resolved_anchors) =
            self.resolve_template_bindings(&program, host_bindings)?;
        let origin_anchor = match origin {
            ProgramOrigin::AttachedAnchor(id) | ProgramOrigin::BirthSampledAnchor(id) => Some(id),
            ProgramOrigin::WorldOrigin | ProgramOrigin::FixedOffset(_) => None,
        };

        // Prepare all spawn specs up front so any validation error leaves `self` untouched.
        let mut specs = Vec::with_capacity(program.spawns.len());
        for spawn in &program.spawns {
            let tpl_idx = spawn.template_id as usize;
            let tpl = &program.templates[tpl_idx];
            let effective_anchor = resolved_anchors[tpl_idx].or(origin_anchor);
            let spec = self.build_spawn_spec(
                spawn,
                tpl,
                resolved_atlas_ids[tpl_idx],
                effective_anchor,
                origin,
            )?;
            specs.push(spec);
        }

        self.commit_spawn_specs(specs, &program)
    }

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

    fn build_spawn_spec(
        &self,
        spawn: &SpawnInstance,
        tpl: &CurveTemplate,
        resolved_atlas_id: u32,
        effective_anchor: Option<AnchorId>,
        origin: ProgramOrigin,
    ) -> Result<SpawnUnitSpec, CoreError> {
        let (world_offset, unit_anchor) =
            self.resolve_spawn_attachment(spawn, tpl.attach_mode, effective_anchor, origin)?;
        let (final_offset, bounding_radius, appearance) =
            build_template_geometry_and_appearance(tpl, resolved_atlas_id, world_offset, spawn.yaw_rad);
        let trajectory = transform_trajectory(&tpl.trajectory, final_offset, spawn.yaw_rad)?;
        let t_raw_death = if tpl.lifetime.is_infinite() {
            f64::INFINITY
        } else {
            spawn.t_birth + tpl.lifetime
        };
        Ok(SpawnUnitSpec {
            t_birth: spawn.t_birth,
            t_raw_death,
            trajectory,
            header: SegmentHeader {
                bounce_count: 0,
                trigger_generation: 0,
                bounding_radius,
                appearance,
            },
            anchor: unit_anchor,
            collision_group: spawn.collision_group,
            collision_mask: spawn.collision_mask,
            cold_payload: ColdPayload::default(),
        })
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
                ProgramOrigin::WorldOrigin => Ok((spawn.position_offset, None)),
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

    fn commit_spawn_specs(
        &mut self,
        specs: Vec<SpawnUnitSpec>,
        program: &KirProgram,
    ) -> Result<Vec<UnitId>, CoreError> {
        let mut spawned = Vec::with_capacity(specs.len());
        for (spec, spawn) in specs.into_iter().zip(program.spawns.iter()) {
            let base_app = spec.header.appearance;
            let base_vel = eval_trajectory_velocity(&spec.trajectory, 0.0);
            let base_speed =
                (base_vel.x * base_vel.x + base_vel.y * base_vel.y + base_vel.z * base_vel.z).sqrt();
            let base_dir = if base_speed > 1e-9 {
                Vec3::new(
                    base_vel.x / base_speed,
                    base_vel.y / base_speed,
                    base_vel.z / base_speed,
                )
            } else {
                Vec3::new(1.0, 0.0, 0.0)
            };
            let base_omega = match spec.trajectory {
                TrajectoryPrimitive::CircularArc {
                    angular_velocity, ..
                } => Some(angular_velocity),
                _ => None,
            };
            let unit_id = self.spawn_unit(spec)?;
            let triggers = &program.templates[spawn.template_id as usize].triggers;
            if !triggers.is_empty() {
                self.unit_triggers.insert(unit_id, triggers.clone());
                self.unit_base_appearance.insert(unit_id, base_app);
                self.unit_base_speed.insert(unit_id, base_speed);
                self.unit_base_dir.insert(unit_id, base_dir);
                if let Some(omega) = base_omega {
                    self.unit_base_omega.insert(unit_id, omega);
                }
            }
            spawned.push(unit_id);
        }
        Ok(spawned)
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

fn build_template_geometry_and_appearance(
    tpl: &CurveTemplate,
    resolved_atlas_id: u32,
    world_offset: Vec3,
    yaw_rad: f64,
) -> (Vec3, f64, AppearanceProgram) {
    let mut app = AppearanceProgram::solid(tpl.color_rgba, tpl.emissive, resolved_atlas_id);
    if let Some(cycle) = tpl.color_cycle {
        app = app.with_color_cycle(cycle);
    }
    let Some((local_mid, local_half, tube_radius)) = extract_capsule_geometry(tpl.sdf.node()) else {
        return (world_offset, tpl.bounding_radius, app);
    };
    let rot_mid = rotate_yaw(local_mid, yaw_rad);
    let rot_half = rotate_yaw(local_half, yaw_rad);
    let half_len = (rot_half.x * rot_half.x + rot_half.y * rot_half.y + rot_half.z * rot_half.z).sqrt();
    let app = app.with_capsule_extent(
        [rot_half.x as f32, rot_half.y as f32, rot_half.z as f32],
        tube_radius as f32,
    );
    (world_offset + rot_mid, half_len + tube_radius, app)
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

fn transform_trajectory(
    base: &TrajectoryPrimitive,
    offset: Vec3,
    yaw_rad: f64,
) -> Result<TrajectoryPrimitive, CoreError> {
    match *base {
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
