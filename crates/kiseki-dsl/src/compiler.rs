//! Static lowering, compile-time Lipschitz validation, isomorphic `Repeat` branch folding,
//! and `.kir` bytecode emission.

use std::collections::HashMap;

use kiseki_ir::{CurveTemplate, KirProgram, SpawnInstance, TrajectoryPrimitive, Vec3};

/// Versioned header emitted with compiled `.kir` bytecode.
pub use kiseki_ir::ProgramHeader;

use crate::ast::{DmkModule, TrajectoryExpr};
use crate::error::DslError;
use crate::parser::parse_dmk;
use crate::sdf::{conservative_bounding_radius, lower_and_validate_sdf};

/// Parses, statically validates, folds isomorphic `Repeat` branches, and compiles `.dmk`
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
    let mut shot_templates: HashMap<String, CurveTemplate> = HashMap::new();
    for shot in &module.shots {
        if shot_templates.contains_key(&shot.name) {
            return Err(DslError::DuplicateShot {
                name: shot.name.clone(),
                line: shot.line,
            });
        }
        let trajectory = lower_trajectory(shot.trajectory)?;
        let sdf = lower_and_validate_sdf(&shot.sdf)?;
        let bounding_radius = shot
            .bounding_radius
            .unwrap_or_else(|| conservative_bounding_radius(&shot.sdf));

        shot_templates.insert(
            shot.name.clone(),
            CurveTemplate {
                trajectory,
                sdf,
                bounding_radius,
                lifetime: shot.lifetime,
                color_rgba: shot.color_rgba,
                emissive: shot.emissive,
                atlas_id: shot.atlas_id,
            },
        );
    }

    // Isomorphic branch folding: deduplicate structurally identical CurveTemplates across
    // all repeat branches so repeated instances share compact template IDs.
    let mut folded_templates: Vec<CurveTemplate> = Vec::new();
    let mut spawns: Vec<SpawnInstance> = Vec::new();

    for ring in &module.emissions {
        let mut branch_template_ids = Vec::with_capacity(ring.branches.len());
        for branch_name in &ring.branches {
            let tpl = shot_templates
                .get(branch_name)
                .ok_or_else(|| DslError::UnknownShot {
                    name: branch_name.clone(),
                    line: ring.line,
                })?;
            let tpl_id = intern_template(&mut folded_templates, tpl);
            branch_template_ids.push(tpl_id);
        }

        let count_f64 = f64::from(ring.count.max(1));
        for i in 0..ring.count {
            let angle = core::f64::consts::TAU * (f64::from(i) / count_f64);
            let (sin_a, cos_a) = angle.sin_cos();
            let offset = Vec3::new(ring.radius * cos_a, 0.0, -ring.radius * sin_a);
            let template_id = branch_template_ids[(i as usize) % branch_template_ids.len()];
            spawns.push(SpawnInstance {
                template_id,
                t_birth: ring.t_birth,
                position_offset: offset,
                yaw_rad: angle,
                collision_group: ring.collision_group,
                collision_mask: ring.collision_mask,
            });
        }
    }

    Ok(KirProgram::new(folded_templates, spawns))
}

fn intern_template(pool: &mut Vec<CurveTemplate>, candidate: &CurveTemplate) -> u32 {
    if let Some(pos) = pool.iter().position(|existing| existing == candidate) {
        return pos as u32;
    }
    let id = pool.len() as u32;
    pool.push(candidate.clone());
    id
}

fn lower_trajectory(expr: TrajectoryExpr) -> Result<TrajectoryPrimitive, DslError> {
    match expr {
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
    }
}
