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
        let sdf = lower_and_validate_sdf(&shot.sdf)?;
        let bounding_radius = shot
            .bounding_radius
            .unwrap_or_else(|| conservative_bounding_radius(&shot.sdf));

        let segments = lower_shot_segments(shot, &sdf, bounding_radius)?;
        shot_templates.insert(shot.name.clone(), LoweredShot { segments });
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
            0.0,
            0.0,
            &shot_templates,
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
                            t_offset,
                            phase_offset_deg,
                            &shot_templates,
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
    time_offset: f64,
    phase_offset_deg: f64,
    shot_templates: &HashMap<String, LoweredShot>,
    folded_templates: &mut Vec<CurveTemplate>,
    spawns: &mut Vec<SpawnInstance>,
) -> Result<(), DslError> {
    let mut branch_segments: Vec<Vec<(f64, u32)>> = Vec::with_capacity(emission.branches.len());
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
        branch_segments.push(ids);
    }

    let count = emission.count;
    let count_f64 = f64::from(count.max(1));

    for i in 0..count {
        let (offset, yaw_rad, dt_extra) =
            sample_pattern(&emission.pattern, i, count, count_f64, phase_offset_deg);
        let segs = &branch_segments[(i as usize) % branch_segments.len()];

        let projected = spawns.len() + segs.len();
        if projected > MAX_COMPILED_INSTANCES {
            return Err(DslError::BudgetExceeded {
                resource: "instance",
                actual: projected,
                limit: MAX_COMPILED_INSTANCES,
                line: emission.line,
            });
        }

        let base_birth = emission.t_birth + time_offset + dt_extra;
        for &(seg_t_offset, template_id) in segs {
            spawns.push(SpawnInstance {
                template_id,
                t_birth: base_birth + seg_t_offset,
                t_origin: (seg_t_offset != 0.0).then_some(base_birth),
                position_offset: offset,
                yaw_rad,
                collision_group: emission.collision_group,
                collision_mask: emission.collision_mask,
            });
        }
    }

    Ok(())
}

fn sample_pattern(
    pattern: &SpawnPattern,
    index: u32,
    count: u32,
    count_f64: f64,
    phase_offset_deg: f64,
) -> (Vec3, f64, f64) {
    let i_f = f64::from(index);
    match *pattern {
        SpawnPattern::Point { origin, yaw_deg } => {
            let yaw = (yaw_deg + phase_offset_deg).to_radians();
            (origin, yaw, 0.0)
        }
        SpawnPattern::Ring { radius, phase_deg } => {
            let angle = phase_deg.to_radians()
                + phase_offset_deg.to_radians()
                + core::f64::consts::TAU * (i_f / count_f64);
            let (sin_a, cos_a) = angle.sin_cos();
            let offset = Vec3::new(radius * cos_a, 0.0, -radius * sin_a);
            (offset, angle, 0.0)
        }
        SpawnPattern::Fan {
            spread_deg,
            radius,
            phase_deg,
        } => {
            let frac = if count <= 1 {
                0.5
            } else {
                i_f / f64::from(count - 1)
            };
            let angle = (phase_deg + phase_offset_deg + frac * spread_deg).to_radians();
            let (sin_a, cos_a) = angle.sin_cos();
            let offset = Vec3::new(radius * cos_a, 0.0, -radius * sin_a);
            (offset, angle, 0.0)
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
            (offset, angle, i_f * dt)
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
