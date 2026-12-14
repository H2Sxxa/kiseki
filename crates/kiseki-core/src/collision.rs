//! Unified SDF Conservative Advancement, 3D DDA voxel sweeping, localized `t_wall`
//! barrier validation, and bitmask-filtered chronological multi-body interaction.

use std::collections::{HashMap, HashSet};

use kiseki_ir::{Aabb3, TimeInterval, TrajectoryPrimitive, Vec3};

use crate::environment::{AnalyticSolid, EnvironmentField};
use crate::error::CoreError;
use crate::math::SimTime;
use crate::simulation::SimulationWorld;
use crate::spatial::{SlidingSpatialHash, SpatialQueryScratch};
use crate::storage::{SegmentId, UnitId};

/// Numerical tolerance and iteration cap for Conservative Advancement (Corollary 2.2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AdvancementConfig {
    /// Maximum Conservative Advancement iterations per sweep.
    pub max_iterations: u32,
    /// Surface contact distance tolerance `epsilon` (`> 0.0`).
    pub epsilon: f64,
    /// Finite-difference step used for numerical surface normal estimation (`> 0.0`).
    pub normal_epsilon: f64,
}

impl AdvancementConfig {
    /// Constructs a validated advancement configuration.
    pub fn new(max_iterations: u32, epsilon: f64, normal_epsilon: f64) -> Result<Self, CoreError> {
        if max_iterations == 0 {
            return Err(CoreError::InvalidCollisionConfig {
                param: "max_iterations",
                reason: "must be >= 1",
            });
        }
        if !epsilon.is_finite() || epsilon <= 0.0 {
            return Err(CoreError::InvalidCollisionConfig {
                param: "epsilon",
                reason: "must be finite and > 0",
            });
        }
        if !normal_epsilon.is_finite() || normal_epsilon <= 0.0 {
            return Err(CoreError::InvalidCollisionConfig {
                param: "normal_epsilon",
                reason: "must be finite and > 0",
            });
        }
        Ok(Self {
            max_iterations,
            epsilon,
            normal_epsilon,
        })
    }
}

/// First-contact result returned by Conservative Advancement or 3D DDA.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactHit {
    /// Conservative first-contact timestamp.
    pub t_hit: SimTime,
    /// World-space contact position at `t_hit`.
    pub position: Vec3,
    /// Unit-length surface normal pointing away from the obstacle.
    pub normal: Vec3,
}

/// Chronological contact event between two bitmask-compatible simulation units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PairContact {
    /// Smaller unit handle (`unit_a < unit_b`).
    pub unit_a: UnitId,
    /// Larger unit handle (`unit_a < unit_b`).
    pub unit_b: UnitId,
    /// First-contact timestamp in global simulation time.
    pub t_hit: SimTime,
    /// Midpoint contact position in world space.
    pub position: Vec3,
}

/// Sweeps a sphere of `radius` along `trajectory` over local `window` against a read-only
/// [`EnvironmentField`] using tolerance-bounded Conservative Advancement (fused with 3D DDA
/// for zero-radius linear voxel rays).
///
/// Uses the environment's proven upper Lipschitz bound—never assumes `L = 1.0`.
pub fn sweep_environment<E: EnvironmentField>(
    env: &E,
    trajectory: &TrajectoryPrimitive,
    window: TimeInterval,
    radius: f64,
    cfg: &AdvancementConfig,
) -> Result<Option<ContactHit>, CoreError> {
    if !radius.is_finite() || radius < 0.0 {
        return Err(CoreError::InvalidCollisionConfig {
            param: "radius",
            reason: "bounding radius must be finite and >= 0",
        });
    }

    // Fast exact 3D DDA path for point-like linear rays through pure voxel space.
    if radius == 0.0
        && env.supports_voxel_dda()
        && let TrajectoryPrimitive::Linear { origin, velocity } = *trajectory
        && let Some(hit) = dda_linear_voxel_sweep(env, origin, velocity, window)
    {
        return Ok(Some(hit));
    }

    let lipschitz = env.lipschitz_bound().value();
    let v_max = max_speed_bound(trajectory, window);
    let mut t = window.start();
    let t_end = window.end();

    for _ in 0..cfg.max_iterations {
        let pos = trajectory.eval(t)?;
        let clearance = env.signed_distance(pos) - radius;
        if clearance <= cfg.epsilon {
            let normal = estimate_normal(env, pos, cfg.normal_epsilon);
            return Ok(Some(ContactHit {
                t_hit: t,
                position: pos,
                normal,
            }));
        }
        if v_max == 0.0 || !clearance.is_finite() {
            return Ok(None);
        }

        let dt = clearance / (lipschitz * v_max);
        if dt <= 0.0 {
            let normal = estimate_normal(env, pos, cfg.normal_epsilon);
            return Ok(Some(ContactHit {
                t_hit: t,
                position: pos,
                normal,
            }));
        }

        let next_t = t + dt;
        if next_t > t_end {
            // Check endpoint once to ensure boundary contacts are never missed.
            let end_pos = trajectory.eval(t_end)?;
            if env.signed_distance(end_pos) - radius <= cfg.epsilon {
                let normal = estimate_normal(env, end_pos, cfg.normal_epsilon);
                return Ok(Some(ContactHit {
                    t_hit: t_end,
                    position: end_pos,
                    normal,
                }));
            }
            return Ok(None);
        }
        t = next_t;
    }

    // Conservative non-tunneling fallback if iteration cap is reached while very close.
    let pos = trajectory.eval(t)?;
    if env.signed_distance(pos) - radius <= cfg.epsilon * 2.0 {
        let normal = estimate_normal(env, pos, cfg.normal_epsilon);
        return Ok(Some(ContactHit {
            t_hit: t,
            position: pos,
            normal,
        }));
    }
    Ok(None)
}

/// Exact Amanatides-Woo 3D DDA traversal along a linear ray over `[window.start(), window.end()]`.
fn dda_linear_voxel_sweep<E: EnvironmentField>(
    env: &E,
    origin: Vec3,
    velocity: Vec3,
    window: TimeInterval,
) -> Option<ContactHit> {
    let t0 = window.start();
    let t1 = window.end();
    let p0 = origin + velocity.scale(t0);

    let mut vx = p0.x.floor() as i32;
    let mut vy = p0.y.floor() as i32;
    let mut vz = p0.z.floor() as i32;

    if env.is_solid_voxel(vx, vy, vz) {
        return Some(ContactHit {
            t_hit: t0,
            position: p0,
            normal: normalize_or_fallback(velocity.scale(-1.0)),
        });
    }

    let (step_x, mut t_max_x, t_delta_x) = dda_axis_init(p0.x, velocity.x, vx, t0);
    let (step_y, mut t_max_y, t_delta_y) = dda_axis_init(p0.y, velocity.y, vy, t0);
    let (step_z, mut t_max_z, t_delta_z) = dda_axis_init(p0.z, velocity.z, vz, t0);

    // Bounded loop guard against degenerate tiny velocities.
    for _ in 0..100_000 {
        let (t_next, normal) = if t_max_x <= t_max_y && t_max_x <= t_max_z {
            let hit_t = t_max_x;
            vx += step_x;
            t_max_x += t_delta_x;
            (hit_t, Vec3::new(-f64::from(step_x), 0.0, 0.0))
        } else if t_max_y <= t_max_z {
            let hit_t = t_max_y;
            vy += step_y;
            t_max_y += t_delta_y;
            (hit_t, Vec3::new(0.0, -f64::from(step_y), 0.0))
        } else {
            let hit_t = t_max_z;
            vz += step_z;
            t_max_z += t_delta_z;
            (hit_t, Vec3::new(0.0, 0.0, -f64::from(step_z)))
        };

        if t_next > t1 {
            return None;
        }
        if env.is_solid_voxel(vx, vy, vz) {
            return Some(ContactHit {
                t_hit: t_next,
                position: origin + velocity.scale(t_next),
                normal,
            });
        }
    }
    None
}

fn dda_axis_init(pos: f64, vel: f64, voxel: i32, t0: f64) -> (i32, f64, f64) {
    if vel > 0.0 {
        let next_boundary = f64::from(voxel + 1);
        (1, t0 + (next_boundary - pos) / vel, 1.0 / vel)
    } else if vel < 0.0 {
        let next_boundary = f64::from(voxel);
        (-1, t0 + (next_boundary - pos) / vel, -1.0 / vel)
    } else {
        (0, f64::INFINITY, f64::INFINITY)
    }
}

/// Analytical upper bound on `||dp/dt||` over `window`.
fn max_speed_bound(trajectory: &TrajectoryPrimitive, window: TimeInterval) -> f64 {
    match *trajectory {
        TrajectoryPrimitive::Static { .. } => 0.0,
        TrajectoryPrimitive::Linear { velocity, .. } => vec3_len(velocity),
        TrajectoryPrimitive::ConstantAcceleration {
            velocity,
            acceleration,
            ..
        } => {
            let v0 = velocity + acceleration.scale(window.start());
            let v1 = velocity + acceleration.scale(window.end());
            vec3_len(v0).max(vec3_len(v1))
        }
        TrajectoryPrimitive::CircularArc {
            radius,
            angular_velocity,
            axial_velocity,
            ..
        } => {
            let tangential = radius * angular_velocity;
            (tangential * tangential + axial_velocity * axial_velocity).sqrt()
        }
        TrajectoryPrimitive::CubicHermite {
            p0,
            v0,
            p1,
            v1,
            duration,
        } => {
            let u0 = window.start() / duration;
            let u1 = window.end() / duration;
            let vx = hermite_axis_max_speed(p0.x, v0.x, p1.x, v1.x, duration, u0, u1);
            let vy = hermite_axis_max_speed(p0.y, v0.y, p1.y, v1.y, duration, u0, u1);
            let vz = hermite_axis_max_speed(p0.z, v0.z, p1.z, v1.z, duration, u0, u1);
            (vx * vx + vy * vy + vz * vz).sqrt()
        }
    }
}

/// Conservative upper bound on `|dp/dt|` for one scalar axis of a `CubicHermite` over `[u0, u1]`.
fn hermite_axis_max_speed(
    p0: f64,
    v0: f64,
    p1: f64,
    v1: f64,
    duration: f64,
    u0: f64,
    u1: f64,
) -> f64 {
    let m0 = v0 * duration;
    let m1 = v1 * duration;
    let a = 2.0 * p0 - 2.0 * p1 + m0 + m1;
    let b = -3.0 * p0 + 3.0 * p1 - 2.0 * m0 - m1;
    let c = m0;
    let eval_speed = |u: f64| ((3.0 * a * u + 2.0 * b) * u + c).abs() / duration;
    let mut best = eval_speed(u0).max(eval_speed(u1));
    if a.abs() > 1e-14 {
        let u_vertex = -b / (3.0 * a);
        if u_vertex > u0 && u_vertex < u1 {
            best = best.max(eval_speed(u_vertex));
        }
    }
    best
}

fn estimate_normal<E: EnvironmentField>(env: &E, p: Vec3, h: f64) -> Vec3 {
    let dx = env.signed_distance(Vec3::new(p.x + h, p.y, p.z))
        - env.signed_distance(Vec3::new(p.x - h, p.y, p.z));
    let dy = env.signed_distance(Vec3::new(p.x, p.y + h, p.z))
        - env.signed_distance(Vec3::new(p.x, p.y - h, p.z));
    let dz = env.signed_distance(Vec3::new(p.x, p.y, p.z + h))
        - env.signed_distance(Vec3::new(p.x, p.y, p.z - h));
    normalize_or_fallback(Vec3::new(dx, dy, dz))
}

fn vec3_len(v: Vec3) -> f64 {
    (v.x * v.x + v.y * v.y + v.z * v.z).sqrt()
}

fn normalize_or_fallback(v: Vec3) -> Vec3 {
    let len = vec3_len(v);
    if len > 1e-12 && len.is_finite() {
        v.scale(1.0 / len)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    }
}

/// Derived `t_wall` cache entry governed by `world_epoch` and `DirtyRegionIndex` (Corollary 1.4).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WallHitCacheEntry {
    /// Segment for which this cache entry was derived.
    pub segment: SegmentId,
    /// Global timestamp of the first wall contact within `[t_start, horizon_end]`, if any.
    pub hit: Option<ContactHit>,
    /// `world_epoch` at which this cache entry was last validated or computed.
    pub checked_epoch: u64,
    /// Global end timestamp of the swept horizon.
    pub horizon_end: SimTime,
    /// Conservative swept AABB used for localized dirty-region intersection tests.
    pub swept_aabb: Aabb3,
}

/// Region-versioned derived `t_wall` barrier enforcing Corollary 1.4:
/// - Never lets a stale `t_wall` participate in liveness.
/// - Stamps unaffected entries forward without recomputation on global epoch bumps.
/// - Falls back to on-demand queries when a region exceeds its dirty-rate budget.
#[derive(Clone, Debug, Default)]
pub struct WallBarrier {
    entries: HashMap<UnitId, WallHitCacheEntry>,
    recompute_count: u64,
    stamp_forward_count: u64,
    on_demand_fallback_count: u64,
}

impl WallBarrier {
    /// Creates an empty `t_wall` barrier.
    pub fn new() -> Self {
        Self::default()
    }

    /// Total number of full `t_wall` sweep recomputations performed.
    pub const fn recompute_count(&self) -> u64 {
        self.recompute_count
    }

    /// Total number of cache entries stamped forward across epochs without recomputation.
    pub const fn stamp_forward_count(&self) -> u64 {
        self.stamp_forward_count
    }

    /// Total number of on-demand fallback evaluations triggered by dirty-rate budget overflow.
    pub const fn on_demand_fallback_count(&self) -> u64 {
        self.on_demand_fallback_count
    }

    /// Returns a read-only view of the cached entry for `unit`, if present.
    pub fn cached_entry(&self, unit: UnitId) -> Option<&WallHitCacheEntry> {
        self.entries.get(&unit)
    }

    /// Resolves the up-to-date first wall hit for `unit` over `[t_now, horizon_end]`,
    /// guaranteeing a stale `t_wall` is never returned.
    pub fn resolve_wall_hit<E: EnvironmentField>(
        &mut self,
        world: &SimulationWorld,
        env: &E,
        unit: UnitId,
        t_now: SimTime,
        horizon_end: SimTime,
        cfg: &AdvancementConfig,
    ) -> Result<Option<ContactHit>, CoreError> {
        let Some(seg_id) = world.locate_segment_random(unit, t_now)? else {
            self.entries.remove(&unit);
            return Ok(None);
        };
        let Some(seg) = world.segment_record(seg_id) else {
            self.entries.remove(&unit);
            return Ok(None);
        };

        let clamped_end = horizon_end.min(seg.t_end);
        if clamped_end < t_now {
            return Ok(None);
        }

        let current_epoch = env.world_epoch();
        if let Some(entry) = self.entries.get_mut(&unit)
            && entry.segment == seg_id
            && entry.horizon_end >= clamped_end
        {
            if entry.checked_epoch == current_epoch {
                return Ok(entry.hit);
            }
            // Localized dirty-region check: stamp forward if unaffected!
            if !env
                .dirty_regions()
                .intersects_since(entry.swept_aabb, entry.checked_epoch)
            {
                entry.checked_epoch = current_epoch;
                self.stamp_forward_count += 1;
                return Ok(entry.hit);
            }
        }

        let local_window = TimeInterval::new(t_now - seg.t_start, clamped_end - seg.t_start)?;
        let swept_aabb = seg
            .trajectory
            .swept_aabb(local_window, seg.header.bounding_radius)?;

        let sweep_radius = if seg.header.appearance.shape_extent[3] > 0.0 {
            f64::from(seg.header.appearance.shape_extent[3])
        } else {
            seg.header.bounding_radius
        };
        let mut hit = sweep_environment(
            env,
            &seg.trajectory,
            local_window,
            sweep_radius,
            cfg,
        )?;
        if let Some(ref mut contact) = hit {
            contact.t_hit += seg.t_start;
        }

        // Dirty-rate budget overflow: use on-demand result without caching stale prebake.
        if env.dirty_regions().exceeds_budget_for_aabb(swept_aabb) {
            self.entries.remove(&unit);
            self.on_demand_fallback_count += 1;
            return Ok(hit);
        }

        self.recompute_count += 1;
        self.entries.insert(
            unit,
            WallHitCacheEntry {
                segment: seg_id,
                hit,
                checked_epoch: current_epoch,
                horizon_end: clamped_end,
                swept_aabb,
            },
        );
        Ok(hit)
    }

    /// Evaluates full Corollary 1.4 liveness:
    /// `t_birth <= t < min(t_raw_death, t_kill, wall_hit(t, world_epoch, dirty_regions))`.
    pub fn is_alive<E: EnvironmentField>(
        &mut self,
        world: &SimulationWorld,
        env: &E,
        unit: UnitId,
        t: SimTime,
        cfg: &AdvancementConfig,
    ) -> Result<bool, CoreError> {
        if !world.is_alive(unit, t)? {
            return Ok(false);
        }
        let idx = world.units().index(unit)?;
        let t_birth = world.units().t_birth[idx];
        let hit = self.resolve_wall_hit(world, env, unit, t_birth, t, cfg)?;
        Ok(match hit {
            Some(contact) => t < contact.t_hit,
            None => true,
        })
    }
}

/// Resolves bitmask-filtered asymmetric unit-vs-unit interactions inside shared spatial cells
/// over `window`, returning contacts sorted in strict chronological `t_hit` order (Axiom IV).
pub fn resolve_pair_interactions(
    world: &SimulationWorld,
    spatial: &SlidingSpatialHash,
    window: TimeInterval,
    cfg: &AdvancementConfig,
) -> Result<Vec<PairContact>, CoreError> {
    let mut visited_pairs: HashSet<(UnitId, UnitId)> = HashSet::new();
    let mut scratch = SpatialQueryScratch::with_unit_capacity(world.units().len());
    let mut candidates: Vec<UnitId> = Vec::new();
    let mut contacts = Vec::new();

    for raw_idx in 0..world.units().len() {
        let unit_a = UnitId(raw_idx as u32);
        let Some(entry_a) = spatial.entry(unit_a) else {
            continue;
        };
        let Some(seg_a) = world.segment_record(entry_a.segment) else {
            continue;
        };
        let local_a = TimeInterval::new(
            (window.start() - seg_a.t_start).max(0.0),
            (window.end().min(seg_a.t_end) - seg_a.t_start).max(0.0),
        )?;
        let aabb_a = seg_a
            .trajectory
            .swept_aabb(local_a, seg_a.header.bounding_radius)?;

        let group_a = world.units().collision_group[raw_idx];
        let mask_a = world.units().collision_mask[raw_idx];

        spatial.query_aabb_into(aabb_a, &mut scratch, &mut candidates);
        for &unit_b in &candidates {
            if unit_a == unit_b {
                continue;
            }

            let idx_b = world.units().index(unit_b)?;
            let group_b = world.units().collision_group[idx_b];
            let mask_b = world.units().collision_mask[idx_b];

            // Asymmetric bitmask stratification: skip non-interactive groups before pair dedup.
            if (group_a & mask_b) == 0 && (group_b & mask_a) == 0 {
                continue;
            }

            let pair = if unit_a < unit_b {
                (unit_a, unit_b)
            } else {
                (unit_b, unit_a)
            };
            if !visited_pairs.insert(pair) {
                continue;
            }

            let Some(entry_b) = spatial.entry(unit_b) else {
                continue;
            };
            let Some(seg_b) = world.segment_record(entry_b.segment) else {
                continue;
            };

            let shared_start = window.start().max(seg_a.t_start).max(seg_b.t_start);
            let shared_end = window.end().min(seg_a.t_end).min(seg_b.t_end);
            if shared_start > shared_end {
                continue;
            }

            let (seg_first, seg_second) = if unit_a < unit_b {
                (entry_a.segment, entry_b.segment)
            } else {
                (entry_b.segment, entry_a.segment)
            };

            let target = PairSweepTarget {
                unit_a: pair.0,
                seg_a: seg_first,
                unit_b: pair.1,
                seg_b: seg_second,
                combined_radius: seg_a.header.bounding_radius + seg_b.header.bounding_radius,
            };
            if let Some(hit_t) = find_relative_sphere_contact(
                world,
                target,
                TimeInterval::new(shared_start, shared_end)?,
                cfg,
            )? {
                let pa = world.eval_segment_position(pair.0, seg_first, hit_t)?;
                let pb = world.eval_segment_position(pair.1, seg_second, hit_t)?;
                contacts.push(PairContact {
                    unit_a: pair.0,
                    unit_b: pair.1,
                    t_hit: hit_t,
                    position: (pa + pb).scale(0.5),
                });
            }
        }
    }

    contacts.sort_by(|lhs, rhs| {
        lhs.t_hit
            .total_cmp(&rhs.t_hit)
            .then_with(|| lhs.unit_a.cmp(&rhs.unit_a))
            .then_with(|| lhs.unit_b.cmp(&rhs.unit_b))
    });

    Ok(contacts)
}

#[derive(Clone, Copy)]
struct PairSweepTarget {
    unit_a: UnitId,
    seg_a: SegmentId,
    unit_b: UnitId,
    seg_b: SegmentId,
    combined_radius: f64,
}

fn find_relative_sphere_contact(
    world: &SimulationWorld,
    target: PairSweepTarget,
    window: TimeInterval,
    cfg: &AdvancementConfig,
) -> Result<Option<SimTime>, CoreError> {
    let seg_a = world
        .segment_record(target.seg_a)
        .ok_or(CoreError::EmptySegmentSlice(target.unit_a))?;
    let seg_b = world
        .segment_record(target.seg_b)
        .ok_or(CoreError::EmptySegmentSlice(target.unit_b))?;

    let local_a = TimeInterval::new(window.start() - seg_a.t_start, window.end() - seg_a.t_start)?;
    let local_b = TimeInterval::new(window.start() - seg_b.t_start, window.end() - seg_b.t_start)?;
    let v_rel_max = max_speed_bound(&seg_a.trajectory, local_a)
        + max_speed_bound(&seg_b.trajectory, local_b);

    let mut t = window.start();
    let t_end = window.end();

    for _ in 0..cfg.max_iterations {
        let pa = world.eval_segment_position(target.unit_a, target.seg_a, t)?;
        let pb = world.eval_segment_position(target.unit_b, target.seg_b, t)?;
        let clearance = vec3_len(pa - pb) - target.combined_radius;
        if clearance <= cfg.epsilon {
            return Ok(Some(t));
        }
        if v_rel_max == 0.0 {
            return Ok(None);
        }
        let dt = clearance / v_rel_max;
        let next_t = t + dt;
        if next_t > t_end {
            let pa_end = world.eval_segment_position(target.unit_a, target.seg_a, t_end)?;
            let pb_end = world.eval_segment_position(target.unit_b, target.seg_b, t_end)?;
            if vec3_len(pa_end - pb_end) - target.combined_radius <= cfg.epsilon {
                return Ok(Some(t_end));
            }
            return Ok(None);
        }
        t = next_t;
    }

    Ok(None)
}

/// Engine-agnostic external host entity volume for universal continuous hit detection.
///
/// `shape` is defined in entity-local coordinates relative to `position` (which advances
/// linearly by `velocity * (t - window.start())` across the query window).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityVolume {
    /// Opaque host entity identifier (e.g. MC entity ID, Bevy Entity, Godot RID).
    pub entity_id: u64,
    /// 64-bit host role / IFF bitmask copied into reported [`EntityContact`] hits.
    pub tag_bits: u64,
    /// Collision group bitmask of this entity.
    pub collision_group: u32,
    /// Collision filter bitmask selecting which unit groups can hit this entity.
    pub collision_mask: u32,
    /// World-space `f64` origin of this entity at `window.start()`.
    pub position: Vec3,
    /// World-space `f64` linear velocity across `window`.
    pub velocity: Vec3,
    /// Exact `L = 1.0` analytical SDF volume (`Sphere`, `Box`, `Capsule`, or `Plane`) in local space.
    pub shape: AnalyticSolid,
}

/// Verified continuous-time contact between a simulation unit and an external host entity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityContact {
    /// Simulation unit handle that struck the entity.
    pub unit: UnitId,
    /// Opaque host entity identifier.
    pub entity_id: u64,
    /// Host role / IFF bitmask of the struck entity.
    pub tag_bits: u64,
    /// Continuous-time timestamp of first contact within the query window.
    pub t_hit: SimTime,
    /// Approximate world-space contact position.
    pub position: Vec3,
    /// Approximate outward unit normal of the entity surface at contact.
    pub normal: Vec3,
}

/// Performs universal continuous-time hit detection between active simulation units (both sphere
/// projectiles and 3D capsule beams) and arbitrary external host [`EntityVolume`]s over `window`.
///
/// Uses each entity's swept AABB to query [`SlidingSpatialHash`] in amortized `O(1)` time per
/// entity, then resolves exact contact via Conservative Advancement (`L = 1.0`).
pub fn query_entity_contacts(
    world: &SimulationWorld,
    spatial: &SlidingSpatialHash,
    entities: &[EntityVolume],
    window: TimeInterval,
    cfg: &AdvancementConfig,
) -> Result<Vec<EntityContact>, CoreError> {
    let mut contacts = Vec::new();
    let mut scratch = SpatialQueryScratch::new();
    let mut candidates = Vec::new();
    let window_dt = window.duration();

    for entity in entities {
        let Some((local_min, local_max)) = entity.shape.bounding_aabb() else {
            continue;
        };
        let p0 = entity.position;
        let p1 = Vec3::new(
            p0.x + entity.velocity.x * window_dt,
            p0.y + entity.velocity.y * window_dt,
            p0.z + entity.velocity.z * window_dt,
        );
        let swept = Aabb3::new(
            Vec3::new(
                p0.x.min(p1.x) + local_min.x,
                p0.y.min(p1.y) + local_min.y,
                p0.z.min(p1.z) + local_min.z,
            ),
            Vec3::new(
                p0.x.max(p1.x) + local_max.x,
                p0.y.max(p1.y) + local_max.y,
                p0.z.max(p1.z) + local_max.z,
            ),
        )?;

        spatial.query_aabb_into(swept, &mut scratch, &mut candidates);
        let entity_speed = vec3_len(entity.velocity);

        for &unit in &candidates {
            let idx = world.units().index(unit)?;
            let u_group = world.units().collision_group[idx];
            let u_mask = world.units().collision_mask[idx];
            if (u_group & entity.collision_mask) == 0 && (entity.collision_group & u_mask) == 0 {
                continue;
            }
            let Some(entry) = spatial.entry(unit) else {
                continue;
            };
            let Some(seg) = world.segment_record(entry.segment) else {
                continue;
            };
            let shared_start = window.start().max(seg.t_start);
            let shared_end = window
                .end()
                .min(seg.t_end)
                .min(world.units().t_raw_death[idx])
                .min(world.units().t_kill[idx]);
            if shared_start > shared_end {
                continue;
            }

            let local_win = TimeInterval::new(
                (shared_start - seg.t_start).max(0.0),
                (shared_end - seg.t_start).max(0.0),
            )?;
            let v_rel_max = max_speed_bound(&seg.trajectory, local_win) + entity_speed;

            let shape_ext = seg.header.appearance.shape_extent;
            let is_capsule = shape_ext[3] > 0.0;
            let unit_radius = if is_capsule {
                f64::from(shape_ext[3])
            } else {
                seg.header.bounding_radius
            };
            let half_axis = Vec3::new(
                f64::from(shape_ext[0]),
                f64::from(shape_ext[1]),
                f64::from(shape_ext[2]),
            );

            let mut t = shared_start;
            let mut hit: Option<(SimTime, Vec3, Vec3)> = None;
            for _ in 0..cfg.max_iterations {
                let up = world.eval_segment_position(unit, entry.segment, t)?;
                let dt_e = t - window.start();
                let ep = Vec3::new(
                    p0.x + entity.velocity.x * dt_e,
                    p0.y + entity.velocity.y * dt_e,
                    p0.z + entity.velocity.z * dt_e,
                );
                let (clearance, sample_pt) = eval_unit_to_entity_clearance(
                    up,
                    ep,
                    is_capsule,
                    half_axis,
                    unit_radius,
                    &entity.shape,
                );
                if clearance <= cfg.epsilon {
                    let normal =
                        estimate_solid_normal(&entity.shape, sample_pt - ep, cfg.normal_epsilon);
                    hit = Some((t, sample_pt, normal));
                    break;
                }
                if v_rel_max <= 1e-12 {
                    break;
                }
                let next_t = t + clearance / v_rel_max;
                if next_t > shared_end {
                    let up_end = world.eval_segment_position(unit, entry.segment, shared_end)?;
                    let dt_end = shared_end - window.start();
                    let ep_end = Vec3::new(
                        p0.x + entity.velocity.x * dt_end,
                        p0.y + entity.velocity.y * dt_end,
                        p0.z + entity.velocity.z * dt_end,
                    );
                    let (end_c, end_pt) = eval_unit_to_entity_clearance(
                        up_end,
                        ep_end,
                        is_capsule,
                        half_axis,
                        unit_radius,
                        &entity.shape,
                    );
                    if end_c <= cfg.epsilon {
                        let normal = estimate_solid_normal(
                            &entity.shape,
                            end_pt - ep_end,
                            cfg.normal_epsilon,
                        );
                        hit = Some((shared_end, end_pt, normal));
                    }
                    break;
                }
                t = next_t;
            }

            if let Some((t_hit, position, normal)) = hit {
                contacts.push(EntityContact {
                    unit,
                    entity_id: entity.entity_id,
                    tag_bits: entity.tag_bits,
                    t_hit,
                    position,
                    normal,
                });
            }
        }
    }

    contacts.sort_by(|a, b| {
        a.t_hit
            .total_cmp(&b.t_hit)
            .then_with(|| a.entity_id.cmp(&b.entity_id))
            .then_with(|| a.unit.cmp(&b.unit))
    });
    Ok(contacts)
}

fn eval_unit_to_entity_clearance(
    unit_center: Vec3,
    entity_origin: Vec3,
    is_capsule: bool,
    half_axis: Vec3,
    unit_radius: f64,
    shape: &AnalyticSolid,
) -> (f64, Vec3) {
    if !is_capsule {
        let d = shape.signed_distance(unit_center - entity_origin) - unit_radius;
        return (d, unit_center);
    }
    let seg_len_sq =
        half_axis.x * half_axis.x + half_axis.y * half_axis.y + half_axis.z * half_axis.z;
    let rel = entity_origin - unit_center;
    let s = if seg_len_sq > 1e-18 {
        ((rel.x * half_axis.x + rel.y * half_axis.y + rel.z * half_axis.z) / seg_len_sq)
            .clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let closest_axis_pt = Vec3::new(
        unit_center.x + half_axis.x * s,
        unit_center.y + half_axis.y * s,
        unit_center.z + half_axis.z * s,
    );
    let d = shape.signed_distance(closest_axis_pt - entity_origin) - unit_radius;
    (d, closest_axis_pt)
}

fn estimate_solid_normal(shape: &AnalyticSolid, local_pt: Vec3, eps: f64) -> Vec3 {
    let dx = shape.signed_distance(Vec3::new(local_pt.x + eps, local_pt.y, local_pt.z))
        - shape.signed_distance(Vec3::new(local_pt.x - eps, local_pt.y, local_pt.z));
    let dy = shape.signed_distance(Vec3::new(local_pt.x, local_pt.y + eps, local_pt.z))
        - shape.signed_distance(Vec3::new(local_pt.x, local_pt.y - eps, local_pt.z));
    let dz = shape.signed_distance(Vec3::new(local_pt.x, local_pt.y, local_pt.z + eps))
        - shape.signed_distance(Vec3::new(local_pt.x, local_pt.y, local_pt.z - eps));
    let len = (dx * dx + dy * dy + dz * dz).sqrt();
    if len > 1e-12 {
        Vec3::new(dx / len, dy / len, dz / len)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    }
}
