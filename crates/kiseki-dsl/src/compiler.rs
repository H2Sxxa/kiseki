//! Static lowering, compile-time Lipschitz validation, isomorphic branch folding,
//! short-horizon spline baking, resource budget checks, and `.kir` bytecode emission.

use std::collections::{HashMap, HashSet};

use kiseki_ir::{
    BindingEntry, BindingManifest, CurveTemplate, KirProgram, MAX_BAKED_SPLINE_SEGMENTS,
    SpawnInstance, TrajectoryPrimitive, Vec3, bake_hermite_chain,
};

/// Versioned header emitted with compiled `.kir` bytecode.
pub use kiseki_ir::ProgramHeader;

use crate::ast::{DmkModule, EmissionDecl, EmitterDecl, ShotDecl, SpawnPattern, TrajectoryExpr};
use crate::error::DslError;
use crate::parser::parse_dmk;
use crate::sdf::{conservative_bounding_radius, lower_and_validate_sdf};

/// Compile-time hard cap on emitted instances per `.kir` program to prevent pattern explosion.
pub const MAX_COMPILED_INSTANCES: usize = 65_536;

/// One or more time-sliced [`CurveTemplate`] segments lowered from a single `shot` declaration.
struct LoweredShot {
    segments: Vec<(f64, CurveTemplate)>,
    bursts: Vec<(f64, String)>,
}

struct EmitFrame {
    time_offset: f64,
    phase_offset_deg: f64,
    parent_pos: Vec3,
    parent_yaw_rad: f64,
    inherited_origin_t: Option<f64>,
    burst_depth: u8,
}

/// Parses, statically validates, folds isomorphic branches, and compiles `.dmk`
/// source into a [`KirProgram`].
pub fn compile_dmk_to_program(source: &str) -> Result<KirProgram, DslError> {
    let module = parse_dmk(source)?;
    lower_module(&module)
}

/// Compiles `.dmk` source directly into deterministic versioned `.kir` binary bytes.
pub fn compile_dmk_to_kir(source: &str) -> Result<Vec<u8>, DslError> {
    let program = compile_dmk_to_program(source)?;
    Ok(program.encode()?)
}

/// Lowers a parsed [`DmkModule`] into a [`KirProgram`] with deduplicated shared curve templates.
pub fn lower_module(module: &DmkModule) -> Result<KirProgram, DslError> {
    let declared_assets: HashSet<&str> = module
        .bindings
        .iter()
        .filter(|b| b.kind == kiseki_ir::BindingKind::Asset)
        .map(|b| b.symbol.as_str())
        .collect();
    let declared_anchors: HashSet<&str> = module
        .bindings
        .iter()
        .filter(|b| b.kind == kiseki_ir::BindingKind::Anchor)
        .map(|b| b.symbol.as_str())
        .collect();
    let declared_tags: HashSet<&str> = module.required_tags.iter().map(String::as_str).collect();

    let mut shot_templates: HashMap<String, LoweredShot> = HashMap::new();
    for shot in &module.shots {
        if shot_templates.contains_key(&shot.name) {
            return Err(DslError::DuplicateShot {
                name: shot.name.clone(),
                line: shot.line,
            });
        }
        if let Some(asset) = &shot.asset_symbol
            && !declared_assets.contains(asset.as_str())
        {
            return Err(DslError::UnknownAsset {
                name: asset.clone(),
                line: shot.line,
            });
        }
        if let Some(anchor) = &shot.anchor_symbol
            && !declared_anchors.contains(anchor.as_str())
        {
            return Err(DslError::UnknownAnchor {
                name: anchor.clone(),
                line: shot.line,
            });
        }
        for rule in &shot.triggers {
            if let kiseki_ir::TriggerRule::Proximity { filter, .. } = rule {
                for tag in filter.include.iter().chain(filter.exclude.iter()) {
                    if !declared_tags.contains(tag.as_str()) {
                        return Err(DslError::UnknownTag {
                            name: tag.clone(),
                            line: shot.line,
                        });
                    }
                }
            }
        }
        let sdf = lower_and_validate_sdf(&shot.sdf)?;
        let bounding_radius = shot
            .bounding_radius
            .unwrap_or_else(|| conservative_bounding_radius(&shot.sdf));

        let mut segments = lower_shot_segments(shot, &sdf, bounding_radius)?;
        if let Some(min_burst) = shot.bursts.iter().map(|(t, _)| *t).reduce(f64::min)
            && segments.len() == 1
        {
            segments[0].1.lifetime = segments[0].1.lifetime.min(min_burst);
        }
        shot_templates.insert(
            shot.name.clone(),
            LoweredShot {
                segments,
                bursts: shot.bursts.clone(),
            },
        );
    }

    let mut emitter_map: HashMap<String, &EmitterDecl> = HashMap::new();
    for emitter in &module.emitters {
        if emitter_map.contains_key(&emitter.name) {
            return Err(DslError::DuplicateEmitter {
                name: emitter.name.clone(),
                line: emitter.line,
            });
        }
        emitter_map.insert(emitter.name.clone(), emitter);
    }

    let mut spell_names: HashSet<&str> = HashSet::new();
    for spell in &module.spells {
        if !spell_names.insert(spell.name.as_str()) {
            return Err(DslError::DuplicateSpell {
                name: spell.name.clone(),
                line: spell.line,
            });
        }
    }

    // Isomorphic branch folding: deduplicate structurally identical CurveTemplates across
    // all patterns, emitters, and spell phases.
    let mut folded_templates: Vec<CurveTemplate> = Vec::new();
    let mut spawns: Vec<SpawnInstance> = Vec::new();

    // 1. Direct top-level `repeat ...` emissions.
    for emission in &module.emissions {
        emit_pattern(
            emission,
            EmitFrame {
                time_offset: 0.0,
                phase_offset_deg: 0.0,
                parent_pos: Vec3::ZERO,
                parent_yaw_rad: 0.0,
                inherited_origin_t: None,
                burst_depth: 0,
            },
            &shot_templates,
            &emitter_map,
            &mut folded_templates,
            &mut spawns,
        )?;
    }

    // 2. Hierarchical `spell` -> `phase` -> `emit <emitter>` schedules.
    for spell in &module.spells {
        for phase in &spell.phases {
            for invoke in &phase.emits {
                let emitter = emitter_map
                    .get(&invoke.emitter)
                    .ok_or_else(|| DslError::UnknownEmitter {
                        name: invoke.emitter.clone(),
                        line: invoke.line,
                    })?;
                for wave in 0..invoke.repeat_count {
                    let t_offset = invoke.t_start + f64::from(wave) * invoke.every;
                    let phase_offset_deg = f64::from(wave) * invoke.phase_step_deg;
                    for emission in &emitter.emissions {
                        emit_pattern(
                            emission,
                            EmitFrame {
                                time_offset: t_offset,
                                phase_offset_deg,
                                parent_pos: Vec3::ZERO,
                                parent_yaw_rad: 0.0,
                                inherited_origin_t: None,
                                burst_depth: 0,
                            },
                            &shot_templates,
                            &emitter_map,
                            &mut folded_templates,
                            &mut spawns,
                        )?;
                    }
                }
            }
        }
    }

    let mut seen_bindings = HashSet::new();
    let mut manifest_bindings = Vec::with_capacity(module.bindings.len());
    for b in &module.bindings {
        if !seen_bindings.insert((b.kind, b.symbol.as_str())) {
            return Err(DslError::Parse {
                line: b.line,
                message: format!("duplicate {:?} binding '{}'", b.kind, b.symbol),
            });
        }
        manifest_bindings.push(BindingEntry {
            kind: b.kind,
            symbol: b.symbol.clone(),
            required: b.required,
            default_value: b.default_value,
        });
    }

    let mut seen_tags = HashSet::new();
    let mut required_tags = Vec::with_capacity(module.required_tags.len());
    for tag in &module.required_tags {
        if seen_tags.insert(tag.as_str()) {
            required_tags.push(tag.clone());
        }
    }

    let manifest = BindingManifest {
        bindings: manifest_bindings,
        required_tags,
    };

    Ok(KirProgram::with_manifest(folded_templates, spawns, manifest))
}

fn emit_pattern(
    emission: &EmissionDecl,
    frame: EmitFrame,
    shot_templates: &HashMap<String, LoweredShot>,
    emitter_map: &HashMap<String, &EmitterDecl>,
    folded_templates: &mut Vec<CurveTemplate>,
    spawns: &mut Vec<SpawnInstance>,
) -> Result<(), DslError> {
    const MAX_BURST_DEPTH: u8 = 4;
    let mut branch_segments: Vec<(&LoweredShot, Vec<(f64, u32)>)> =
        Vec::with_capacity(emission.branches.len());
    for branch_name in &emission.branches {
        let lowered = shot_templates
            .get(branch_name)
            .ok_or_else(|| DslError::UnknownShot {
                name: branch_name.clone(),
                line: emission.line,
            })?;
        let mut ids = Vec::with_capacity(lowered.segments.len());
        for (seg_t_offset, tpl) in &lowered.segments {
            let tpl_id = intern_template(folded_templates, tpl);
            ids.push((*seg_t_offset, tpl_id));
        }
        branch_segments.push((lowered, ids));
    }

    let count = emission.count;
    let count_f64 = f64::from(count.max(1));

    for i in 0..count {
        let (local_offset, local_yaw_rad, pitch_rad, dt_extra) =
            sample_pattern(&emission.pattern, i, count, count_f64, frame.phase_offset_deg);
        let (lowered_shot, base_segs) = &branch_segments[(i as usize) % branch_segments.len()];

        let projected = spawns.len() + base_segs.len();
        if projected > MAX_COMPILED_INSTANCES {
            return Err(DslError::BudgetExceeded {
                resource: "instance",
                actual: projected,
                limit: MAX_COMPILED_INSTANCES,
                line: emission.line,
            });
        }

        let offset = frame.parent_pos + rotate_yaw_vec3(local_offset, frame.parent_yaw_rad);
        let yaw_rad = frame.parent_yaw_rad + local_yaw_rad;
        let base_birth = emission.t_birth + frame.time_offset + dt_extra;
        let origin_t = frame.inherited_origin_t.or(Some(base_birth));

        for (seg_idx, &(seg_t_offset, base_tpl_id)) in base_segs.iter().enumerate() {
            let template_id = if pitch_rad.abs() > 1e-9 {
                let mut pitched = lowered_shot.segments[seg_idx].1.clone();
                pitched.trajectory = pitch_trajectory(&pitched.trajectory, pitch_rad);
                intern_template(folded_templates, &pitched)
            } else {
                base_tpl_id
            };
            spawns.push(SpawnInstance {
                template_id,
                t_birth: base_birth + seg_t_offset,
                t_origin: if seg_t_offset != 0.0 || frame.inherited_origin_t.is_some() {
                    origin_t
                } else {
                    None
                },
                position_offset: offset,
                yaw_rad,
                collision_group: emission.collision_group,
                collision_mask: emission.collision_mask,
            });
        }

        // Compile-time 1->N burst expansion (`on time(t): burst(child_emitter)`).
        if !lowered_shot.bursts.is_empty() && frame.burst_depth < MAX_BURST_DEPTH {
            for (t_burst, child_name) in &lowered_shot.bursts {
                let child_emitter = emitter_map.get(child_name).ok_or_else(|| {
                    DslError::UnknownEmitter {
                        name: child_name.clone(),
                        line: emission.line,
                    }
                })?;
                let local_burst_pos =
                    rotate_pitch_vec3(eval_lowered_shot_pos(lowered_shot, *t_burst)?, pitch_rad);
                let world_burst_pos = offset + rotate_yaw_vec3(local_burst_pos, yaw_rad);
                for child_em in &child_emitter.emissions {
                    emit_pattern(
                        child_em,
                        EmitFrame {
                            time_offset: base_birth + *t_burst,
                            phase_offset_deg: 0.0,
                            parent_pos: world_burst_pos,
                            parent_yaw_rad: yaw_rad,
                            inherited_origin_t: origin_t,
                            burst_depth: frame.burst_depth + 1,
                        },
                        shot_templates,
                        emitter_map,
                        folded_templates,
                        spawns,
                    )?;
                }
            }
        }
    }

    Ok(())
}

fn rotate_yaw_vec3(v: Vec3, yaw_rad: f64) -> Vec3 {
    if yaw_rad.abs() <= 1e-12 {
        return v;
    }
    let (s, c) = yaw_rad.sin_cos();
    Vec3::new(v.x * c + v.z * s, v.y, -v.x * s + v.z * c)
}

fn rotate_pitch_vec3(v: Vec3, pitch_rad: f64) -> Vec3 {
    if pitch_rad.abs() <= 1e-12 {
        return v;
    }
    let (s, c) = pitch_rad.sin_cos();
    Vec3::new(v.x * c - v.y * s, v.x * s + v.y * c, v.z)
}

fn pitch_trajectory(traj: &TrajectoryPrimitive, pitch_rad: f64) -> TrajectoryPrimitive {
    match *traj {
        TrajectoryPrimitive::Static { origin } => TrajectoryPrimitive::Static {
            origin: rotate_pitch_vec3(origin, pitch_rad),
        },
        TrajectoryPrimitive::Linear { origin, velocity } => TrajectoryPrimitive::Linear {
            origin: rotate_pitch_vec3(origin, pitch_rad),
            velocity: rotate_pitch_vec3(velocity, pitch_rad),
        },
        TrajectoryPrimitive::ConstantAcceleration {
            origin,
            velocity,
            acceleration,
        } => TrajectoryPrimitive::ConstantAcceleration {
            origin: rotate_pitch_vec3(origin, pitch_rad),
            velocity: rotate_pitch_vec3(velocity, pitch_rad),
            acceleration,
        },
        TrajectoryPrimitive::CircularArc { .. } => *traj,
        TrajectoryPrimitive::CubicHermite {
            p0,
            v0,
            p1,
            v1,
            duration,
        } => TrajectoryPrimitive::CubicHermite {
            p0: rotate_pitch_vec3(p0, pitch_rad),
            v0: rotate_pitch_vec3(v0, pitch_rad),
            p1: rotate_pitch_vec3(p1, pitch_rad),
            v1: rotate_pitch_vec3(v1, pitch_rad),
            duration,
        },
    }
}

fn eval_lowered_shot_pos(shot: &LoweredShot, tau: f64) -> Result<Vec3, DslError> {
    let mut chosen = &shot.segments[0];
    for seg in &shot.segments {
        if tau >= seg.0 {
            chosen = seg;
        }
    }
    Ok(chosen.1.trajectory.eval((tau - chosen.0).max(0.0))?)
}

fn sample_pattern(
    pattern: &SpawnPattern,
    index: u32,
    count: u32,
    count_f64: f64,
    phase_offset_deg: f64,
) -> (Vec3, f64, f64, f64) {
    let i_f = f64::from(index);
    match *pattern {
        SpawnPattern::Point {
            origin,
            yaw_deg,
            pitch_deg,
        } => {
            let yaw = (yaw_deg + phase_offset_deg).to_radians();
            (origin, yaw, pitch_deg.to_radians(), 0.0)
        }
        SpawnPattern::Ring {
            radius,
            phase_deg,
            tilt_deg,
        } => {
            let angle = phase_deg.to_radians()
                + phase_offset_deg.to_radians()
                + core::f64::consts::TAU * (i_f / count_f64);
            let (sin_a, cos_a) = angle.sin_cos();
            let tilt = tilt_deg.to_radians();
            let (sin_t, cos_t) = tilt.sin_cos();
            let dx = cos_a;
            let dy = sin_a * sin_t;
            let dz = -sin_a * cos_t;
            let offset = Vec3::new(radius * dx, radius * dy, radius * dz);
            let pitch = dy.clamp(-1.0, 1.0).asin();
            let yaw = (-dz).atan2(dx);
            (offset, yaw, pitch, 0.0)
        }
        SpawnPattern::Fan {
            spread_deg,
            radius,
            phase_deg,
            pitch_deg,
        } => {
            let frac = if count <= 1 {
                0.5
            } else {
                i_f / f64::from(count - 1)
            };
            let angle = (phase_deg + phase_offset_deg + frac * spread_deg).to_radians();
            let pitch = pitch_deg.to_radians();
            let (sin_a, cos_a) = angle.sin_cos();
            let (sin_p, cos_p) = pitch.sin_cos();
            let offset = Vec3::new(radius * cos_p * cos_a, radius * sin_p, -radius * cos_p * sin_a);
            (offset, angle, pitch, 0.0)
        }
        SpawnPattern::Sphere { radius, phase_deg } => {
            let golden_angle = core::f64::consts::PI * (3.0 - 5.0_f64.sqrt());
            let dy = 1.0 - (2.0 * (i_f + 0.5)) / count_f64;
            let r_xz = (1.0 - dy * dy).max(0.0).sqrt();
            let theta = phase_deg.to_radians()
                + phase_offset_deg.to_radians()
                + golden_angle * i_f;
            let (sin_th, cos_th) = theta.sin_cos();
            let offset = Vec3::new(radius * r_xz * cos_th, radius * dy, -radius * r_xz * sin_th);
            let pitch = dy.clamp(-1.0, 1.0).asin();
            (offset, theta, pitch, 0.0)
        }
        SpawnPattern::Spiral {
            turns,
            radius_start,
            radius_end,
            dt,
            phase_deg,
        } => {
            let frac = if count <= 1 {
                0.0
            } else {
                i_f / f64::from(count - 1)
            };
            let angle = (phase_deg + phase_offset_deg).to_radians()
                + core::f64::consts::TAU * turns * frac;
            let radius = radius_start + (radius_end - radius_start) * frac;
            let (sin_a, cos_a) = angle.sin_cos();
            let offset = Vec3::new(radius * cos_a, 0.0, -radius * sin_a);
            (offset, angle, 0.0, i_f * dt)
        }
    }
}

fn intern_template(pool: &mut Vec<CurveTemplate>, candidate: &CurveTemplate) -> u32 {
    if let Some(pos) = pool.iter().position(|existing| existing == candidate) {
        return pos as u32;
    }
    let id = pool.len() as u32;
    pool.push(candidate.clone());
    id
}

fn lower_shot_segments(
    shot: &ShotDecl,
    sdf: &kiseki_ir::ValidatedSdf,
    bounding_radius: f64,
) -> Result<Vec<(f64, CurveTemplate)>, DslError> {
    match &shot.trajectory {
        TrajectoryExpr::Spline {
            waypoints,
            duration,
        } => {
            if waypoints.len().saturating_sub(1) > MAX_BAKED_SPLINE_SEGMENTS {
                return Err(DslError::BudgetExceeded {
                    resource: "spline_segment",
                    actual: waypoints.len().saturating_sub(1),
                    limit: MAX_BAKED_SPLINE_SEGMENTS,
                    line: shot.line,
                });
            }
            let chain = bake_hermite_chain(waypoints, *duration, MAX_BAKED_SPLINE_SEGMENTS)?;
            let seg_dt = *duration / (chain.len() as f64);
            let mut out = Vec::with_capacity(chain.len());
            for (idx, traj) in chain.into_iter().enumerate() {
                out.push((
                    (idx as f64) * seg_dt,
                    CurveTemplate {
                        trajectory: traj,
                        sdf: sdf.clone(),
                        bounding_radius,
                        lifetime: seg_dt,
                        color_rgba: shot.color_rgba,
                        emissive: shot.emissive,
                        atlas_id: shot.atlas_id,
                        asset_symbol: shot.asset_symbol.clone(),
                        attach_mode: shot.attach_mode,
                        anchor_symbol: shot.anchor_symbol.clone(),
                        triggers: shot.triggers.clone(),
                        color_cycle: shot.color_cycle,
                    },
                ));
            }
            Ok(out)
        }
        other => {
            let trajectory = lower_single_trajectory(other)?;
            Ok(vec![(
                0.0,
                CurveTemplate {
                    trajectory,
                    sdf: sdf.clone(),
                    bounding_radius,
                    lifetime: shot.lifetime,
                    color_rgba: shot.color_rgba,
                    emissive: shot.emissive,
                    atlas_id: shot.atlas_id,
                    asset_symbol: shot.asset_symbol.clone(),
                    attach_mode: shot.attach_mode,
                    anchor_symbol: shot.anchor_symbol.clone(),
                    triggers: shot.triggers.clone(),
                    color_cycle: shot.color_cycle,
                },
            )])
        }
    }
}

fn lower_single_trajectory(expr: &TrajectoryExpr) -> Result<TrajectoryPrimitive, DslError> {
    match *expr {
        TrajectoryExpr::Static { origin } => Ok(TrajectoryPrimitive::static_at(origin)?),
        TrajectoryExpr::Linear { origin, velocity } => {
            Ok(TrajectoryPrimitive::linear(origin, velocity)?)
        }
        TrajectoryExpr::ConstantAcceleration {
            origin,
            velocity,
            acceleration,
        } => Ok(TrajectoryPrimitive::constant_acceleration(
            origin,
            velocity,
            acceleration,
        )?),
        TrajectoryExpr::CircularArc {
            center,
            radius,
            initial_angle_deg,
            angular_velocity_deg,
            axial_velocity,
        } => Ok(TrajectoryPrimitive::circular_arc(
            center,
            radius,
            initial_angle_deg.to_radians(),
            angular_velocity_deg.to_radians(),
            axial_velocity,
        )?),
        TrajectoryExpr::Spline { .. } => unreachable!("handled by lower_shot_segments"),
    }
}
