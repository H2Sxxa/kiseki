//! Parametric emission operators, closed-form 2D/3D spawn patterns, and deterministic expansion.

use crate::error::IrError;
use crate::math::{Aabb3, TimeInterval, Vec3};
use crate::program::{CurveTemplate, KirProgram, SpawnInstance};
use crate::trajectory::TrajectoryPrimitive;

/// Maximum compile-time / load-time recursive `burst(...)` nesting depth.
pub const MAX_BURST_DEPTH: u8 = 4;

/// Closed-form 2D/3D spawn distribution pattern shared by `kiseki-dsl`, `kiseki-ir`, and `kiseki-core`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SpawnPattern {
    /// Point emission (`count = 1` produces a single shot; no `SingleBullet` IR node).
    Point {
        /// Spawn position offset.
        origin: Vec3,
        /// Initial yaw orientation in degrees.
        yaw_deg: f64,
        /// Optional elevation pitch angle in degrees (`0.0` = horizontal XZ plane).
        pitch_deg: f64,
    },
    /// Evenly spaced circular ring (optionally tilted in 3D via `tilt_deg`).
    Ring {
        /// Spawn ring radius.
        radius: f64,
        /// Initial phase angle in degrees.
        phase_deg: f64,
        /// 3D ring plane tilt angle in degrees around the local X axis (`0.0` = flat XZ).
        tilt_deg: f64,
    },
    /// Evenly spaced angular arc/fan (optionally pitched in 3D via `pitch_deg`).
    Fan {
        /// Total angular spread in degrees.
        spread_deg: f64,
        /// Spawn radius from origin.
        radius: f64,
        /// Starting phase angle in degrees.
        phase_deg: f64,
        /// 3D elevation pitch angle in degrees (`0.0` = flat XZ).
        pitch_deg: f64,
    },
    /// Uniform 3D Fibonacci spherical shell distribution across `count` instances.
    Sphere {
        /// Spawn sphere radius.
        radius: f64,
        /// Initial azimuthal phase angle in degrees.
        phase_deg: f64,
    },
    /// Time-staggered spiral distribution across `count` instances.
    Spiral {
        /// Total rotations across all instances in the spiral.
        turns: f64,
        /// Radius of the first instance.
        radius_start: f64,
        /// Radius of the last instance.
        radius_end: f64,
        /// Time step between consecutive spawns in seconds.
        dt: f64,
        /// Initial phase angle in degrees.
        phase_deg: f64,
    },
    /// Evenly spaced linear segment from `start` to `end` (bullet curtains / volley walls).
    Line {
        /// First instance offset.
        start: Vec3,
        /// Last instance offset.
        end: Vec3,
        /// Initial yaw orientation in degrees.
        yaw_deg: f64,
        /// Optional elevation pitch angle in degrees (`0.0` = horizontal XZ plane).
        pitch_deg: f64,
    },
    /// Perimeter of a regular `sides`-gon (when `inner_radius == radius`) or `sides`-pointed star
    /// (when `inner_radius != radius`), optionally tilted in 3D via `tilt_deg`.
    Polygon {
        /// Number of outer vertices / star points (`>= 3`).
        sides: u32,
        /// Outer vertex radius.
        radius: f64,
        /// Inner vertex radius (`== radius` for a convex polygon, `< radius` for a star).
        inner_radius: f64,
        /// Initial phase angle in degrees.
        phase_deg: f64,
        /// 3D plane tilt angle in degrees around the local X axis (`0.0` = flat XZ).
        tilt_deg: f64,
    },
    /// 3D helical column centered vertically around `y = 0`.
    Helix {
        /// Horizontal cylinder radius.
        radius: f64,
        /// Total vertical span (`-height/2` to `+height/2`).
        height: f64,
        /// Number of full revolutions across all instances.
        turns: f64,
        /// Optional time step between consecutive spawns in seconds.
        dt: f64,
        /// Initial azimuthal phase angle in degrees.
        phase_deg: f64,
    },
    /// Centered 2D rectangular grid in the local YZ plane (facing `+X`).
    Grid {
        /// Number of horizontal columns (`>= 1`).
        cols: u32,
        /// Number of vertical rows (`>= 1`).
        rows: u32,
        /// Horizontal spacing between columns.
        spacing_x: f64,
        /// Vertical spacing between rows.
        spacing_y: f64,
        /// Initial yaw orientation in degrees.
        yaw_deg: f64,
        /// Optional elevation pitch angle in degrees.
        pitch_deg: f64,
    },
}

/// Deterministic spatial and temporal sample for one index within a [`SpawnPattern`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PatternSample {
    /// Local position offset relative to the emitter origin.
    pub offset: Vec3,
    /// Local yaw rotation around `+Y` in radians.
    pub yaw_rad: f64,
    /// Local pitch elevation angle in radians.
    pub pitch_rad: f64,
    /// Additional birth time offset in seconds (non-zero for time-staggered patterns like `Spiral`).
    pub dt_extra: f64,
}

/// Evaluates the deterministic local transform and time offset for instance `index` of `count`.
#[inline]
pub fn sample_pattern(
    pattern: &SpawnPattern,
    index: u32,
    count: u32,
    phase_offset_deg: f64,
) -> PatternSample {
    let i_f = f64::from(index);
    let count_f64 = f64::from(count.max(1));
    match *pattern {
        SpawnPattern::Point {
            origin,
            yaw_deg,
            pitch_deg,
        } => PatternSample {
            offset: origin,
            yaw_rad: (yaw_deg + phase_offset_deg).to_radians(),
            pitch_rad: pitch_deg.to_radians(),
            dt_extra: 0.0,
        },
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
            PatternSample {
                offset: Vec3::new(radius * dx, radius * dy, radius * dz),
                yaw_rad: (-dz).atan2(dx),
                pitch_rad: dy.clamp(-1.0, 1.0).asin(),
                dt_extra: 0.0,
            }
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
            let angle = (phase_deg + phase_offset_deg + (frac - 0.5) * spread_deg).to_radians();
            let pitch = pitch_deg.to_radians();
            let (sin_a, cos_a) = angle.sin_cos();
            let (sin_p, cos_p) = pitch.sin_cos();
            PatternSample {
                offset: Vec3::new(
                    radius * cos_p * cos_a,
                    radius * sin_p,
                    -radius * cos_p * sin_a,
                ),
                yaw_rad: angle,
                pitch_rad: pitch,
                dt_extra: 0.0,
            }
        }
        SpawnPattern::Sphere { radius, phase_deg } => {
            let golden_angle = core::f64::consts::PI * (3.0 - 5.0_f64.sqrt());
            let dy = 1.0 - (2.0 * (i_f + 0.5)) / count_f64;
            let r_xz = (1.0 - dy * dy).max(0.0).sqrt();
            let theta = phase_deg.to_radians()
                + phase_offset_deg.to_radians()
                + golden_angle * i_f;
            let (sin_th, cos_th) = theta.sin_cos();
            PatternSample {
                offset: Vec3::new(radius * r_xz * cos_th, radius * dy, -radius * r_xz * sin_th),
                yaw_rad: theta,
                pitch_rad: dy.clamp(-1.0, 1.0).asin(),
                dt_extra: 0.0,
            }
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
            PatternSample {
                offset: Vec3::new(radius * cos_a, 0.0, -radius * sin_a),
                yaw_rad: angle,
                pitch_rad: 0.0,
                dt_extra: i_f * dt,
            }
        }
        SpawnPattern::Line {
            start,
            end,
            yaw_deg,
            pitch_deg,
        } => {
            let frac = if count <= 1 {
                0.5
            } else {
                i_f / f64::from(count - 1)
            };
            let offset = Vec3::new(
                start.x + (end.x - start.x) * frac,
                start.y + (end.y - start.y) * frac,
                start.z + (end.z - start.z) * frac,
            );
            PatternSample {
                offset,
                yaw_rad: (yaw_deg + phase_offset_deg).to_radians(),
                pitch_rad: pitch_deg.to_radians(),
                dt_extra: 0.0,
            }
        }
        SpawnPattern::Polygon {
            sides,
            radius,
            inner_radius,
            phase_deg,
            tilt_deg,
        } => {
            let s = sides.max(3);
            let is_star = (inner_radius - radius).abs() > 1e-9;
            let num_verts = if is_star { s * 2 } else { s };
            let base = (phase_deg + phase_offset_deg).to_radians();
            let u = (i_f / count_f64) * f64::from(num_verts);
            let edge = (u.floor() as u32) % num_verts;
            let next_edge = (edge + 1) % num_verts;
            let t = u.fract();

            let vert_xy = |k: u32| -> (f64, f64) {
                let a = base + core::f64::consts::TAU * (f64::from(k) / f64::from(num_verts));
                let r = if is_star && (k % 2 == 1) {
                    inner_radius
                } else {
                    radius
                };
                let (sa, ca) = a.sin_cos();
                (r * ca, r * sa)
            };
            let (x0, s0) = vert_xy(edge);
            let (x1, s1) = vert_xy(next_edge);
            let px = x0 + (x1 - x0) * t;
            let ps = s0 + (s1 - s0) * t;

            let tilt = tilt_deg.to_radians();
            let (sin_t, cos_t) = tilt.sin_cos();
            let ox = px;
            let oy = ps * sin_t;
            let oz = -ps * cos_t;
            let len = (ox * ox + oy * oy + oz * oz).sqrt();
            let (yaw_rad, pitch_rad) = if len > 1e-9 {
                ((-oz).atan2(ox), (oy / len).clamp(-1.0, 1.0).asin())
            } else {
                (base, 0.0)
            };
            PatternSample {
                offset: Vec3::new(ox, oy, oz),
                yaw_rad,
                pitch_rad,
                dt_extra: 0.0,
            }
        }
        SpawnPattern::Helix {
            radius,
            height,
            turns,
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
            let (sin_a, cos_a) = angle.sin_cos();
            let y = height * (frac - 0.5);
            PatternSample {
                offset: Vec3::new(radius * cos_a, y, -radius * sin_a),
                yaw_rad: angle,
                pitch_rad: 0.0,
                dt_extra: i_f * dt,
            }
        }
        SpawnPattern::Grid {
            cols,
            rows,
            spacing_x,
            spacing_y,
            yaw_deg,
            pitch_deg,
        } => {
            let c = cols.max(1);
            let r = rows.max(1);
            let col = index % c;
            let row = (index / c) % r;
            let local_z = (f64::from(col) - 0.5 * f64::from(c - 1)) * spacing_x;
            let local_y = (f64::from(row) - 0.5 * f64::from(r - 1)) * spacing_y;
            PatternSample {
                offset: Vec3::new(0.0, local_y, local_z),
                yaw_rad: (yaw_deg + phase_offset_deg).to_radians(),
                pitch_rad: pitch_deg.to_radians(),
                dt_extra: 0.0,
            }
        }
    }
}

/// Rotates a 3D vector around the `+Y` axis by `yaw_rad`.
#[inline]
pub fn rotate_yaw_vec3(v: Vec3, yaw_rad: f64) -> Vec3 {
    if yaw_rad.abs() <= 1e-12 {
        return v;
    }
    let (s, c) = yaw_rad.sin_cos();
    Vec3::new(v.x * c + v.z * s, v.y, -v.x * s + v.z * c)
}

/// Rotates a 3D vector around the local `+Z` axis by `pitch_rad`.
#[inline]
pub fn rotate_pitch_vec3(v: Vec3, pitch_rad: f64) -> Vec3 {
    if pitch_rad.abs() <= 1e-12 {
        return v;
    }
    let (s, c) = pitch_rad.sin_cos();
    Vec3::new(v.x * c - v.y * s, v.x * s + v.y * c, v.z)
}

/// Applies local elevation pitch to a closed-form [`TrajectoryPrimitive`].
///
/// For `ConstantAcceleration`, gravity/acceleration remains unpitched in the local frame
/// while origin and initial velocity are pitched, matching canonical `.dmk` semantics.
#[inline]
pub fn pitch_trajectory(traj: &TrajectoryPrimitive, pitch_rad: f64) -> TrajectoryPrimitive {
    if pitch_rad.abs() <= 1e-12 {
        return *traj;
    }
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

/// One time-sliced template segment within an [`EmitBranch`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BranchSegment {
    /// Local time offset relative to the branch's birth timestamp (`0.0` for single-segment shots).
    pub t_offset: f64,
    /// Index into [`KirProgram::templates`].
    pub template_id: u32,
}

/// Deterministic 1->N burst invocation attached to an [`EmitBranch`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BurstTrigger {
    /// Local elapsed time after branch birth at which the burst fires.
    pub t_burst: f64,
    /// Unrotated local position evaluated from the parent shot trajectory at `t_burst`.
    pub local_pos: Vec3,
    /// Index into [`KirProgram::burst_ops`] for the child emission operator.
    pub child_op_index: u32,
}

/// One branch cycled modulo `branches.len()` across instances of an [`EmitOp`].
#[derive(Clone, Debug, PartialEq)]
pub struct EmitBranch {
    /// Ordered trajectory segments emitted for this branch (1 for standard shots, N for baked splines).
    pub segments: Vec<BranchSegment>,
    /// Optional deterministic child burst emitters triggered at fixed local timestamps.
    pub bursts: Vec<BurstTrigger>,
}

/// Compact parametric emission operator stored in `.kir` bytecode (Axiom VII Corollary 7.1).
///
/// Represents `wave_count * count` spawns in a few dozen bytes without compile-time unrolling.
#[derive(Clone, Debug, PartialEq)]
pub struct EmitOp {
    /// Closed-form spatial/temporal spawn distribution pattern.
    pub pattern: SpawnPattern,
    /// Number of instances generated per wave (`>= 1`).
    pub count: u32,
    /// Number of repeated waves (`>= 1`).
    pub wave_count: u32,
    /// Base birth timestamp of wave 0 in global simulation seconds.
    pub t_start: f64,
    /// Time interval between consecutive waves in seconds.
    pub wave_dt: f64,
    /// Cumulative phase angle increment in degrees per wave.
    pub phase_step_deg: f64,
    /// Collision group bitmask.
    pub collision_group: u32,
    /// Collision filter bitmask.
    pub collision_mask: u32,
    /// Shot branches cycled modulo `branches.len()` across `0..count`.
    pub branches: Vec<EmitBranch>,
}

#[derive(Clone, Copy)]
struct ExpandFrame {
    time_offset: f64,
    phase_offset_deg: f64,
    parent_pos: Vec3,
    parent_yaw_rad: f64,
    inherited_origin_t: Option<f64>,
    burst_depth: u8,
}

impl KirProgram {
    /// Computes the exact total number of expanded instances (`spawns` + all `emit_ops`
    /// including nested `burst_ops`) in `O(ops)` time without materializing instances.
    pub fn total_instance_count(&self) -> Result<usize, IrError> {
        let mut total = self.spawns.len();
        for op in &self.emit_ops {
            let op_count = count_emit_op_instances(op, &self.burst_ops, 0)?;
            total = total.checked_add(op_count).ok_or(IrError::InvalidBytecode {
                reason: "expanded .kir instance count overflow",
            })?;
        }
        Ok(total)
    }

    /// Estimates the maximum finite natural end time across all direct `spawns` and
    /// parametric `emit_ops` in `O(spawns + ops)` time.
    pub fn estimated_max_end_time(&self) -> f64 {
        let mut max_end = 0.0_f64;
        for spawn in &self.spawns {
            let lifetime = self
                .templates
                .get(spawn.template_id as usize)
                .map_or(0.0, |tpl| tpl.lifetime);
            let end = spawn.t_birth + lifetime.max(0.0);
            if end.is_finite() {
                max_end = max_end.max(end);
            }
        }
        for op in &self.emit_ops {
            let end = estimate_op_max_end(op, &self.burst_ops, &self.templates, 0.0, 0);
            if end.is_finite() {
                max_end = max_end.max(end);
            }
        }
        max_end
    }

    /// Computes a conservative world-space [`Aabb3`] enclosing all direct `spawns` and
    /// parametric `emit_ops` across their natural lifetimes in `O(spawns + ops)` time
    /// without materializing instances or constructing a `SimulationWorld`.
    ///
    /// Returns `Ok(None)` when the program emits zero instances or when any active
    /// non-static trajectory has an infinite lifetime (unbounded spatial reach).
    pub fn estimated_spatial_bounds(&self) -> Result<Option<Aabb3>, IrError> {
        let mut combined: Option<Aabb3> = None;

        for spawn in &self.spawns {
            let Some(tpl) = self.templates.get(spawn.template_id as usize) else {
                continue;
            };
            let Some(local_aabb) = template_swept_aabb(tpl)? else {
                return Ok(None);
            };
            let world_aabb = if spawn.yaw_rad == 0.0 && spawn.pitch_rad == 0.0 {
                Aabb3::new(
                    local_aabb.min() + spawn.position_offset,
                    local_aabb.max() + spawn.position_offset,
                )?
            } else {
                let r = aabb_max_origin_radius(local_aabb);
                Aabb3::from_point(spawn.position_offset)?.expand_by_radius(r)?
            };
            combined = Some(match combined {
                Some(acc) => acc.union(world_aabb),
                None => world_aabb,
            });
        }

        for op in &self.emit_ops {
            match estimate_op_spatial_bounds(op, &self.burst_ops, &self.templates, 0)? {
                OpBounds::Empty => {}
                OpBounds::Unbounded => return Ok(None),
                OpBounds::Finite(op_aabb) => {
                    combined = Some(match combined {
                        Some(acc) => acc.union(op_aabb),
                        None => op_aabb,
                    });
                }
            }
        }

        Ok(combined)
    }

    /// Streams every spawn instance (direct `spawns` followed by deterministically expanded
    /// `emit_ops`) to `visitor` without allocating an intermediate `Vec<SpawnInstance>`.
    pub fn for_each_expanded_spawn<E, F>(&self, mut visitor: F) -> Result<(), E>
    where
        E: From<IrError>,
        F: FnMut(SpawnInstance) -> Result<(), E>,
    {
        for &spawn in &self.spawns {
            visitor(spawn)?;
        }
        for op in &self.emit_ops {
            expand_emit_op(
                op,
                &self.burst_ops,
                ExpandFrame {
                    time_offset: 0.0,
                    phase_offset_deg: 0.0,
                    parent_pos: Vec3::ZERO,
                    parent_yaw_rad: 0.0,
                    inherited_origin_t: None,
                    burst_depth: 0,
                },
                &mut visitor,
            )?;
        }
        Ok(())
    }

    /// Materializes all direct `spawns` and parametric `emit_ops` into a flat `Vec<SpawnInstance>`.
    pub fn expand_all_spawns(&self) -> Result<Vec<SpawnInstance>, IrError> {
        let total = self.total_instance_count()?;
        let mut out = Vec::with_capacity(total);
        self.for_each_expanded_spawn::<IrError, _>(|spawn| {
            out.push(spawn);
            Ok(())
        })?;
        Ok(out)
    }
}

/// Counts expanded instances for a single [`EmitOp`] in `O(branches + bursts)` time.
pub fn count_emit_op_instances(
    op: &EmitOp,
    burst_ops: &[EmitOp],
    depth: u8,
) -> Result<usize, IrError> {
    if op.branches.is_empty() || op.count == 0 || op.wave_count == 0 {
        return Ok(0);
    }
    let branch_len = op.branches.len();
    let count_usize = op.count as usize;
    let base_reps = count_usize / branch_len;
    let rem = count_usize % branch_len;

    let mut per_wave: usize = 0;
    for (b_idx, branch) in op.branches.iter().enumerate() {
        let occurrences = base_reps + usize::from(b_idx < rem);
        if occurrences == 0 {
            continue;
        }
        let mut per_instance = branch.segments.len();
        if depth < MAX_BURST_DEPTH {
            for burst in &branch.bursts {
                let child = burst_ops
                    .get(burst.child_op_index as usize)
                    .ok_or(IrError::InvalidBytecode {
                        reason: "burst child_op_index out of range",
                    })?;
                let child_count = count_emit_op_instances(child, burst_ops, depth + 1)?;
                per_instance = per_instance
                    .checked_add(child_count)
                    .ok_or(IrError::InvalidBytecode {
                        reason: "expanded .kir instance count overflow",
                    })?;
            }
        }
        let branch_total = occurrences
            .checked_mul(per_instance)
            .ok_or(IrError::InvalidBytecode {
                reason: "expanded .kir instance count overflow",
            })?;
        per_wave = per_wave
            .checked_add(branch_total)
            .ok_or(IrError::InvalidBytecode {
                reason: "expanded .kir instance count overflow",
            })?;
    }

    per_wave
        .checked_mul(op.wave_count as usize)
        .ok_or(IrError::InvalidBytecode {
            reason: "expanded .kir instance count overflow",
        })
}

fn estimate_op_max_end(
    op: &EmitOp,
    burst_ops: &[EmitOp],
    templates: &[CurveTemplate],
    parent_time_offset: f64,
    depth: u8,
) -> f64 {
    if op.count == 0 || op.wave_count == 0 || op.branches.is_empty() {
        return 0.0;
    }
    let last_wave_t =
        parent_time_offset + op.t_start + f64::from(op.wave_count.saturating_sub(1)) * op.wave_dt;
    let max_dt_extra = match op.pattern {
        SpawnPattern::Spiral { dt, .. } | SpawnPattern::Helix { dt, .. } if dt > 0.0 => {
            f64::from(op.count.saturating_sub(1)) * dt
        }
        _ => 0.0,
    };
    let latest_birth = last_wave_t + max_dt_extra;
    let mut max_end = 0.0_f64;

    for branch in &op.branches {
        for seg in &branch.segments {
            let lifetime = templates
                .get(seg.template_id as usize)
                .map_or(0.0, |tpl| tpl.lifetime);
            let end = latest_birth + seg.t_offset + lifetime.max(0.0);
            if end.is_finite() {
                max_end = max_end.max(end);
            }
        }
        if depth < MAX_BURST_DEPTH {
            for burst in &branch.bursts {
                if let Some(child) = burst_ops.get(burst.child_op_index as usize) {
                    let child_end = estimate_op_max_end(
                        child,
                        burst_ops,
                        templates,
                        latest_birth + burst.t_burst,
                        depth + 1,
                    );
                    if child_end.is_finite() {
                        max_end = max_end.max(child_end);
                    }
                }
            }
        }
    }
    max_end
}

enum OpBounds {
    Empty,
    Finite(Aabb3),
    Unbounded,
}

fn template_swept_aabb(tpl: &CurveTemplate) -> Result<Option<Aabb3>, IrError> {
    let duration = if tpl.lifetime.is_finite() {
        tpl.lifetime.max(0.0)
    } else if matches!(tpl.trajectory, TrajectoryPrimitive::Static { .. }) {
        0.0
    } else {
        return Ok(None);
    };
    let window = TimeInterval::new(0.0, duration)?;
    Ok(Some(
        tpl.trajectory.swept_aabb(window, tpl.bounding_radius)?,
    ))
}

#[inline]
fn aabb_max_origin_radius(aabb: Aabb3) -> f64 {
    let mx = aabb.min().x.abs().max(aabb.max().x.abs());
    let my = aabb.min().y.abs().max(aabb.max().y.abs());
    let mz = aabb.min().z.abs().max(aabb.max().z.abs());
    (mx * mx + my * my + mz * mz).sqrt()
}

fn pattern_max_radius(pattern: &SpawnPattern) -> f64 {
    match *pattern {
        SpawnPattern::Point { origin, .. } => {
            (origin.x * origin.x + origin.y * origin.y + origin.z * origin.z).sqrt()
        }
        SpawnPattern::Ring { radius, .. }
        | SpawnPattern::Fan { radius, .. }
        | SpawnPattern::Sphere { radius, .. } => radius.abs(),
        SpawnPattern::Spiral {
            radius_start,
            radius_end,
            ..
        } => radius_start.abs().max(radius_end.abs()),
        SpawnPattern::Line { start, end, .. } => {
            let s = (start.x * start.x + start.y * start.y + start.z * start.z).sqrt();
            let e = (end.x * end.x + end.y * end.y + end.z * end.z).sqrt();
            s.max(e)
        }
        SpawnPattern::Polygon {
            radius,
            inner_radius,
            ..
        } => radius.abs().max(inner_radius.abs()),
        SpawnPattern::Helix { radius, height, .. } => {
            let half_h = 0.5 * height.abs();
            (radius * radius + half_h * half_h).sqrt()
        }
        SpawnPattern::Grid {
            cols,
            rows,
            spacing_x,
            spacing_y,
            ..
        } => {
            let hw = 0.5 * f64::from(cols.saturating_sub(1)) * spacing_x.abs();
            let hh = 0.5 * f64::from(rows.saturating_sub(1)) * spacing_y.abs();
            (hw * hw + hh * hh).sqrt()
        }
    }
}

fn estimate_op_max_radius(
    op: &EmitOp,
    burst_ops: &[EmitOp],
    templates: &[CurveTemplate],
    depth: u8,
) -> Result<Option<Option<f64>>, IrError> {
    if op.count == 0 || op.wave_count == 0 || op.branches.is_empty() {
        return Ok(Some(None));
    }
    let pat_r = pattern_max_radius(&op.pattern);
    let mut max_r: Option<f64> = None;

    for branch in &op.branches {
        for seg in &branch.segments {
            let Some(tpl) = templates.get(seg.template_id as usize) else {
                continue;
            };
            let Some(local_aabb) = template_swept_aabb(tpl)? else {
                return Ok(None);
            };
            let reach = pat_r + aabb_max_origin_radius(local_aabb);
            max_r = Some(max_r.map_or(reach, |prev| prev.max(reach)));
        }

        if depth < MAX_BURST_DEPTH {
            for burst in &branch.bursts {
                let Some(child) = burst_ops.get(burst.child_op_index as usize) else {
                    continue;
                };
                let burst_pos_r = (burst.local_pos.x * burst.local_pos.x
                    + burst.local_pos.y * burst.local_pos.y
                    + burst.local_pos.z * burst.local_pos.z)
                    .sqrt();
                match estimate_op_max_radius(child, burst_ops, templates, depth + 1)? {
                    None => return Ok(None),
                    Some(None) => {}
                    Some(Some(child_r)) => {
                        let reach = pat_r + burst_pos_r + child_r;
                        max_r = Some(max_r.map_or(reach, |prev| prev.max(reach)));
                    }
                }
            }
        }
    }

    Ok(Some(max_r))
}

fn estimate_op_spatial_bounds(
    op: &EmitOp,
    burst_ops: &[EmitOp],
    templates: &[CurveTemplate],
    depth: u8,
) -> Result<OpBounds, IrError> {
    match estimate_op_max_radius(op, burst_ops, templates, depth)? {
        None => Ok(OpBounds::Unbounded),
        Some(None) => Ok(OpBounds::Empty),
        Some(Some(radius)) => Ok(OpBounds::Finite(
            Aabb3::from_point(Vec3::ZERO)?.expand_by_radius(radius)?,
        )),
    }
}

fn expand_emit_op<E, F>(
    op: &EmitOp,
    burst_ops: &[EmitOp],
    frame: ExpandFrame,
    visitor: &mut F,
) -> Result<(), E>
where
    E: From<IrError>,
    F: FnMut(SpawnInstance) -> Result<(), E>,
{
    if op.branches.is_empty() || op.count == 0 || op.wave_count == 0 {
        return Ok(());
    }
    let branch_len = op.branches.len();
    for wave in 0..op.wave_count {
        let wave_f = f64::from(wave);
        let wave_t_offset = frame.time_offset + op.t_start + wave_f * op.wave_dt;
        let wave_phase_deg = frame.phase_offset_deg + wave_f * op.phase_step_deg;

        for i in 0..op.count {
            let sample = sample_pattern(&op.pattern, i, op.count, wave_phase_deg);
            let branch = &op.branches[(i as usize) % branch_len];

            let offset = frame.parent_pos + rotate_yaw_vec3(sample.offset, frame.parent_yaw_rad);
            let yaw_rad = frame.parent_yaw_rad + sample.yaw_rad;
            let pitch_rad = sample.pitch_rad;
            let base_birth = wave_t_offset + sample.dt_extra;
            let origin_t = frame.inherited_origin_t.or(Some(base_birth));

            for seg in &branch.segments {
                visitor(SpawnInstance {
                    template_id: seg.template_id,
                    t_birth: base_birth + seg.t_offset,
                    t_origin: if seg.t_offset != 0.0 || frame.inherited_origin_t.is_some() {
                        origin_t
                    } else {
                        None
                    },
                    position_offset: offset,
                    yaw_rad,
                    pitch_rad,
                    collision_group: op.collision_group,
                    collision_mask: op.collision_mask,
                })?;
            }

            if !branch.bursts.is_empty() && frame.burst_depth < MAX_BURST_DEPTH {
                for burst in &branch.bursts {
                    let child = burst_ops
                        .get(burst.child_op_index as usize)
                        .ok_or(IrError::InvalidBytecode {
                            reason: "burst child_op_index out of range",
                        })?;
                    let local_burst_pos = rotate_pitch_vec3(burst.local_pos, pitch_rad);
                    let world_burst_pos = offset + rotate_yaw_vec3(local_burst_pos, yaw_rad);
                    expand_emit_op(
                        child,
                        burst_ops,
                        ExpandFrame {
                            time_offset: base_birth + burst.t_burst,
                            phase_offset_deg: 0.0,
                            parent_pos: world_burst_pos,
                            parent_yaw_rad: yaw_rad,
                            inherited_origin_t: origin_t,
                            burst_depth: frame.burst_depth + 1,
                        },
                        visitor,
                    )?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program::{AttachMode, BindingManifest, HitPolicy};
    use crate::sdf::{SdfNode, SdfPrimitive};

    fn sample_template(trajectory: TrajectoryPrimitive, lifetime: f64) -> CurveTemplate {
        CurveTemplate {
            trajectory,
            sdf: SdfNode::Primitive(SdfPrimitive::sphere(Vec3::ZERO, 0.25).expect("valid sphere"))
                .validate()
                .expect("valid sdf"),
            bounding_radius: 0.25,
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
            shot_name: None,
        }
    }

    #[test]
    fn estimated_spatial_bounds_encloses_ring_and_rejects_unbounded() {
        let empty = KirProgram::new(Vec::new(), Vec::new());
        assert_eq!(empty.estimated_spatial_bounds().expect("empty ok"), None);

        let linear = TrajectoryPrimitive::linear(Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0))
            .expect("valid linear");
        let tpl = sample_template(linear, 2.0);
        let op = EmitOp {
            pattern: SpawnPattern::Ring {
                radius: 3.0,
                phase_deg: 0.0,
                tilt_deg: 0.0,
            },
            count: 64,
            wave_count: 10,
            t_start: 0.0,
            wave_dt: 0.5,
            phase_step_deg: 5.0,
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
        let prog = KirProgram::with_emit_ops(
            vec![tpl],
            Vec::new(),
            vec![op],
            Vec::new(),
            BindingManifest::default(),
        );
        let bounds = prog
            .estimated_spatial_bounds()
            .expect("finite bounds")
            .expect("non-empty bounds");
        // Pattern radius (3.0) + max travel (20.0) + bounding_radius (0.25) = 23.25.
        assert!(bounds.max().x >= 23.25);
        assert!(bounds.min().x <= -23.25);

        let unbounded_tpl = sample_template(linear, f64::INFINITY);
        let unbounded_prog = KirProgram::new(
            vec![unbounded_tpl],
            vec![SpawnInstance {
                template_id: 0,
                t_birth: 0.0,
                t_origin: None,
                position_offset: Vec3::ZERO,
                yaw_rad: 0.0,
                pitch_rad: 0.0,
                collision_group: 1,
                collision_mask: 2,
            }],
        );
        assert_eq!(
            unbounded_prog
                .estimated_spatial_bounds()
                .expect("unbounded ok"),
            None
        );
    }
}
