//! `CurveTemplate` structural interning, shot trajectory lowering, spline baking, and pattern phase offsetting.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use kiseki_ir::{
    CurveTemplate, MAX_BAKED_SPLINE_SEGMENTS, TrajectoryPrimitive, Vec3, bake_hermite_chain,
};

use crate::ast::{ShotDecl, SpellTrigger, TrajectoryExpr};
use crate::error::DslError;

/// One or more time-sliced [`CurveTemplate`] segments lowered from a single `shot` declaration.
pub(super) struct LoweredShot {
    pub(super) segments: Vec<(f64, CurveTemplate)>,
    pub(super) bursts: Vec<(f64, String)>,
    pub(super) spell_triggers: Vec<SpellTrigger>,
}

/// `O(1)` amortized structural deduplicator for [`CurveTemplate`] values.
#[derive(Default)]
pub(super) struct TemplateInterner {
    pool: Vec<CurveTemplate>,
    buckets: HashMap<u64, Vec<u32>>,
}

impl TemplateInterner {
    pub(super) fn intern(&mut self, candidate: &CurveTemplate) -> u32 {
        let key = hash_curve_template(candidate);
        if let Some(indices) = self.buckets.get(&key) {
            for &idx in indices {
                if self.pool[idx as usize] == *candidate {
                    return idx;
                }
            }
        }
        let id = self.pool.len() as u32;
        self.pool.push(candidate.clone());
        self.buckets.entry(key).or_default().push(id);
        id
    }

    pub(super) fn into_vec(self) -> Vec<CurveTemplate> {
        self.pool
    }
}

pub(super) fn offset_pattern_phase(
    pattern: kiseki_ir::SpawnPattern,
    delta_deg: f64,
) -> kiseki_ir::SpawnPattern {
    if delta_deg == 0.0 {
        return pattern;
    }
    match pattern {
        kiseki_ir::SpawnPattern::Point {
            origin,
            yaw_deg,
            pitch_deg,
        } => kiseki_ir::SpawnPattern::Point {
            origin,
            yaw_deg: yaw_deg + delta_deg,
            pitch_deg,
        },
        kiseki_ir::SpawnPattern::Ring {
            radius,
            phase_deg,
            tilt_deg,
        } => kiseki_ir::SpawnPattern::Ring {
            radius,
            phase_deg: phase_deg + delta_deg,
            tilt_deg,
        },
        kiseki_ir::SpawnPattern::Fan {
            spread_deg,
            radius,
            phase_deg,
            pitch_deg,
        } => kiseki_ir::SpawnPattern::Fan {
            spread_deg,
            radius,
            phase_deg: phase_deg + delta_deg,
            pitch_deg,
        },
        kiseki_ir::SpawnPattern::Sphere { radius, phase_deg } => kiseki_ir::SpawnPattern::Sphere {
            radius,
            phase_deg: phase_deg + delta_deg,
        },
        kiseki_ir::SpawnPattern::Spiral {
            turns,
            radius_start,
            radius_end,
            dt,
            phase_deg,
        } => kiseki_ir::SpawnPattern::Spiral {
            turns,
            radius_start,
            radius_end,
            dt,
            phase_deg: phase_deg + delta_deg,
        },
        kiseki_ir::SpawnPattern::Line {
            start,
            end,
            yaw_deg,
            pitch_deg,
        } => kiseki_ir::SpawnPattern::Line {
            start,
            end,
            yaw_deg: yaw_deg + delta_deg,
            pitch_deg,
        },
        kiseki_ir::SpawnPattern::Polygon {
            sides,
            radius,
            inner_radius,
            phase_deg,
            tilt_deg,
        } => kiseki_ir::SpawnPattern::Polygon {
            sides,
            radius,
            inner_radius,
            phase_deg: phase_deg + delta_deg,
            tilt_deg,
        },
        kiseki_ir::SpawnPattern::Helix {
            radius,
            height,
            turns,
            dt,
            phase_deg,
        } => kiseki_ir::SpawnPattern::Helix {
            radius,
            height,
            turns,
            dt,
            phase_deg: phase_deg + delta_deg,
        },
        kiseki_ir::SpawnPattern::Grid {
            cols,
            rows,
            spacing_x,
            spacing_y,
            yaw_deg,
            pitch_deg,
        } => kiseki_ir::SpawnPattern::Grid {
            cols,
            rows,
            spacing_x,
            spacing_y,
            yaw_deg: yaw_deg + delta_deg,
            pitch_deg,
        },
    }
}

pub(super) fn eval_lowered_shot_pos(shot: &LoweredShot, tau: f64) -> Result<Vec3, DslError> {
    let mut chosen = &shot.segments[0];
    for seg in &shot.segments {
        if tau >= seg.0 {
            chosen = seg;
        }
    }
    Ok(chosen.1.trajectory.eval((tau - chosen.0).max(0.0))?)
}

/// Maps synthetic parameterized-shot names (`__inst_<base>_<idx>`) back to `<base>` so
/// isomorphic templates fold cleanly and host hit events report the author's logical shot name.
pub(super) fn logical_shot_name(raw: &str) -> &str {
    if let Some(rest) = raw.strip_prefix("__inst_")
        && let Some((base, suffix)) = rest.rsplit_once('_')
        && !base.is_empty()
        && suffix.chars().all(|c| c.is_ascii_digit())
    {
        return base;
    }
    raw
}

pub(super) fn lower_shot_segments(
    shot: &ShotDecl,
    triggers: &[kiseki_ir::TriggerRule],
    sdf: &kiseki_ir::ValidatedSdf,
    bounding_radius: f64,
    max_spline_segments: usize,
) -> Result<Vec<(f64, CurveTemplate)>, DslError> {
    match &shot.trajectory {
        TrajectoryExpr::Spline {
            waypoints,
            duration,
        } => {
            let cap = max_spline_segments.min(MAX_BAKED_SPLINE_SEGMENTS);
            if waypoints.len().saturating_sub(1) > cap {
                return Err(DslError::BudgetExceeded {
                    resource: "spline_segment",
                    actual: waypoints.len().saturating_sub(1),
                    limit: cap,
                    line: shot.line,
                });
            }
            let chain = bake_hermite_chain(waypoints, *duration, cap)?;
            let seg_dt = *duration / (chain.len() as f64);
            let mut out = Vec::with_capacity(chain.len());
            for (idx, traj) in chain.into_iter().enumerate() {
                out.push((
                    (idx as f64) * seg_dt,
                    build_shot_template(shot, traj, sdf.clone(), bounding_radius, seg_dt, triggers),
                ));
            }
            Ok(out)
        }
        other => {
            let trajectory = lower_single_trajectory(other)?;
            Ok(vec![(
                0.0,
                build_shot_template(
                    shot,
                    trajectory,
                    sdf.clone(),
                    bounding_radius,
                    shot.lifetime,
                    triggers,
                ),
            )])
        }
    }
}

fn build_shot_template(
    shot: &ShotDecl,
    trajectory: TrajectoryPrimitive,
    sdf: kiseki_ir::ValidatedSdf,
    bounding_radius: f64,
    lifetime: f64,
    triggers: &[kiseki_ir::TriggerRule],
) -> CurveTemplate {
    let mut tpl = CurveTemplate::new(trajectory, sdf, bounding_radius, lifetime);
    tpl.color_rgba = shot.color_rgba;
    tpl.emissive = shot.emissive;
    tpl.asset_symbol = shot.asset_symbol.clone();
    tpl.attach_mode = shot.attach_mode;
    tpl.anchor_symbol = shot.anchor_symbol.clone();
    tpl.triggers = triggers.to_vec();
    tpl.color_cycle = shot.color_cycle;
    tpl.envelope = shot.envelope;
    tpl.hit_policy = shot.hit_policy;
    tpl.wall_policy = shot.wall_policy;
    tpl.scale = shot.scale;
    tpl.spin_rad = shot.spin_rad;
    tpl.shot_name = Some(logical_shot_name(&shot.name).to_owned());
    tpl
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

#[inline]
fn norm_f64(v: f64) -> u64 {
    if v == 0.0 { 0.0_f64.to_bits() } else { v.to_bits() }
}

#[inline]
fn norm_f32(v: f32) -> u32 {
    if v == 0.0 { 0.0_f32.to_bits() } else { v.to_bits() }
}

#[inline]
fn hash_vec3(v: Vec3, h: &mut DefaultHasher) {
    norm_f64(v.x).hash(h);
    norm_f64(v.y).hash(h);
    norm_f64(v.z).hash(h);
}

fn hash_curve_template(tpl: &CurveTemplate) -> u64 {
    let mut h = DefaultHasher::new();
    match tpl.trajectory {
        TrajectoryPrimitive::Static { origin } => {
            0u8.hash(&mut h);
            hash_vec3(origin, &mut h);
        }
        TrajectoryPrimitive::Linear { origin, velocity } => {
            1u8.hash(&mut h);
            hash_vec3(origin, &mut h);
            hash_vec3(velocity, &mut h);
        }
        TrajectoryPrimitive::ConstantAcceleration {
            origin,
            velocity,
            acceleration,
        } => {
            2u8.hash(&mut h);
            hash_vec3(origin, &mut h);
            hash_vec3(velocity, &mut h);
            hash_vec3(acceleration, &mut h);
        }
        TrajectoryPrimitive::CircularArc {
            center,
            radius,
            initial_angle,
            angular_velocity,
            axial_velocity,
        } => {
            3u8.hash(&mut h);
            hash_vec3(center, &mut h);
            norm_f64(radius).hash(&mut h);
            norm_f64(initial_angle).hash(&mut h);
            norm_f64(angular_velocity).hash(&mut h);
            norm_f64(axial_velocity).hash(&mut h);
        }
        TrajectoryPrimitive::CubicHermite {
            p0,
            v0,
            p1,
            v1,
            duration,
        } => {
            4u8.hash(&mut h);
            hash_vec3(p0, &mut h);
            hash_vec3(v0, &mut h);
            hash_vec3(p1, &mut h);
            hash_vec3(v1, &mut h);
            norm_f64(duration).hash(&mut h);
        }
    }
    norm_f64(tpl.bounding_radius).hash(&mut h);
    norm_f64(tpl.lifetime).hash(&mut h);
    for c in tpl.color_rgba {
        norm_f32(c).hash(&mut h);
    }
    norm_f32(tpl.emissive).hash(&mut h);
    tpl.atlas_id.hash(&mut h);
    tpl.asset_symbol.hash(&mut h);
    tpl.shot_name.hash(&mut h);
    tpl.attach_mode.hash(&mut h);
    tpl.hit_policy.hash(&mut h);
    tpl.wall_policy.hash(&mut h);
    norm_f32(tpl.scale.base).hash(&mut h);
    norm_f32(tpl.scale.rate).hash(&mut h);
    norm_f32(tpl.spin_rad).hash(&mut h);
    tpl.anchor_symbol.hash(&mut h);
    tpl.triggers.len().hash(&mut h);
    tpl.color_cycle.is_some().hash(&mut h);
    if let Some(env) = tpl.envelope {
        1u8.hash(&mut h);
        env.telegraph.to_bits().hash(&mut h);
        env.expand.to_bits().hash(&mut h);
        env.collapse.to_bits().hash(&mut h);
    } else {
        0u8.hash(&mut h);
    }
    norm_f64(tpl.sdf.lipschitz_bound().value()).hash(&mut h);
    h.finish()
}
