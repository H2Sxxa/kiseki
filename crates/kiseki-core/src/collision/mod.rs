//! Unified SDF Conservative Advancement, 3D DDA voxel sweeping, localized `t_wall`
//! barrier validation, and bitmask-filtered chronological multi-body interaction.

mod entity_contact;

pub use entity_contact::{
    EntityContact, EntityContactScratch, EntityVolume, query_entity_contacts,
    query_entity_contacts_direct, query_entity_contacts_into,
};

use kiseki_ir::{Aabb3, TimeInterval, TrajectoryPrimitive, Vec3};

use crate::environment::EnvironmentField;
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
    sweep_environment_scaled(env, trajectory, window, radius, kiseki_ir::ScaleSpec::IDENTITY, cfg)
}

/// Sweeps a dynamically scaled sphere (`base_radius * scale.eval(t)`) along `trajectory` over
/// local `window` against a read-only [`EnvironmentField`] using Conservative Advancement.
pub fn sweep_environment_scaled<E: EnvironmentField>(
    env: &E,
    trajectory: &TrajectoryPrimitive,
    window: TimeInterval,
    base_radius: f64,
    scale: kiseki_ir::ScaleSpec,
    cfg: &AdvancementConfig,
) -> Result<Option<ContactHit>, CoreError> {
    if !base_radius.is_finite() || base_radius < 0.0 {
        return Err(CoreError::InvalidCollisionConfig {
            param: "radius",
            reason: "bounding radius must be finite and >= 0",
        });
    }

    // Fast exact 3D DDA path for point-like linear rays through pure voxel space.
    if base_radius == 0.0
        && env.supports_voxel_dda()
        && let TrajectoryPrimitive::Linear { origin, velocity } = *trajectory
        && let Some(hit) = dda_linear_voxel_sweep(env, origin, velocity, window)
    {
        return Ok(Some(hit));
    }

    // For ConstantAcceleration trajectories over long windows, `max_speed_bound` at `window.end()`
    // can exceed the actual impact speed by 5-10x, exhausting `max_iterations` before reaching
    // contact. Subdividing into <= 1.0s windows keeps `v_max` tight and exact.
    if matches!(trajectory, TrajectoryPrimitive::ConstantAcceleration { .. })
        && window.end() - window.start() > 1.0
    {
        let mut sub_start = window.start();
        while sub_start < window.end() {
            let sub_end = (sub_start + 1.0).min(window.end());
            let sub_win = TimeInterval::new(sub_start, sub_end)?;
            if let Some(hit) =
                sweep_environment_scaled(env, trajectory, sub_win, base_radius, scale, cfg)?
            {
                return Ok(Some(hit));
            }
            sub_start = sub_end;
        }
        return Ok(None);
    }

    let lipschitz = env.lipschitz_bound().value();
    let v_max = max_speed_bound(trajectory, window);
    let r_growth_bound = base_radius * f64::from(scale.rate.max(0.0));
    let step_denom = lipschitz * v_max + r_growth_bound;
    let mut t = window.start();
    let t_end = window.end();

    for _ in 0..cfg.max_iterations {
        let pos = trajectory.eval(t)?;
        let radius = base_radius * scale.eval(t);
        let probe_cap = (radius + 1.5).max(1.5);
        let clearance = env.signed_distance_capped(pos, probe_cap) - radius;
        if clearance <= cfg.epsilon {
            let normal = estimate_normal(env, pos, probe_cap, cfg.normal_epsilon);
            return Ok(Some(ContactHit {
                t_hit: t,
                position: pos,
                normal,
            }));
        }
        if step_denom <= 1e-12 || !clearance.is_finite() {
            return Ok(None);
        }

        let dt = clearance / step_denom;
        if dt <= 0.0 {
            let normal = estimate_normal(env, pos, probe_cap, cfg.normal_epsilon);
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
            let end_radius = base_radius * scale.eval(t_end);
            let end_cap = (end_radius + 1.5).max(1.5);
            if env.signed_distance_capped(end_pos, end_cap) - end_radius <= cfg.epsilon {
                let normal = estimate_normal(env, end_pos, end_cap, cfg.normal_epsilon);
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
    let radius = base_radius * scale.eval(t);
    let probe_cap = (radius + 1.5).max(1.5);
    if env.signed_distance_capped(pos, probe_cap) - radius <= cfg.epsilon * 2.0 {
        let normal = estimate_normal(env, pos, probe_cap, cfg.normal_epsilon);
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
pub(crate) fn max_speed_bound(trajectory: &TrajectoryPrimitive, window: TimeInterval) -> f64 {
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

fn estimate_normal<E: EnvironmentField>(env: &E, p: Vec3, probe_cap: f64, h: f64) -> Vec3 {
    let cap = probe_cap + h;
    let dx = env.signed_distance_capped(Vec3::new(p.x + h, p.y, p.z), cap)
        - env.signed_distance_capped(Vec3::new(p.x - h, p.y, p.z), cap);
    let dy = env.signed_distance_capped(Vec3::new(p.x, p.y + h, p.z), cap)
        - env.signed_distance_capped(Vec3::new(p.x, p.y - h, p.z), cap);
    let dz = env.signed_distance_capped(Vec3::new(p.x, p.y, p.z + h), cap)
        - env.signed_distance_capped(Vec3::new(p.x, p.y, p.z - h), cap);
    normalize_or_fallback(Vec3::new(dx, dy, dz))
}

pub(crate) fn vec3_len(v: Vec3) -> f64 {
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
    /// Sparse `UnitId` -> dense slot index (`u32::MAX` = absent; 4 B/slot worst-case).
    slot_index: Vec<u32>,
    /// Packed cache entries storing `(owner_unit, entry)` for `O(1)` `swap_remove` eviction.
    entries: Vec<(UnitId, WallHitCacheEntry)>,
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
        let &slot = self.slot_index.get(unit.0 as usize)?;
        if slot == u32::MAX {
            None
        } else {
            self.entries.get(slot as usize).map(|(_, entry)| entry)
        }
    }

    #[inline]
    fn clear_entry(&mut self, unit: UnitId) {
        let idx = unit.0 as usize;
        let Some(&slot) = self.slot_index.get(idx) else {
            return;
        };
        if slot == u32::MAX {
            return;
        }
        self.slot_index[idx] = u32::MAX;
        let slot_usize = slot as usize;
        let last_idx = self.entries.len() - 1;
        self.entries.swap_remove(slot_usize);
        if slot_usize < last_idx {
            let moved_unit = self.entries[slot_usize].0;
            self.slot_index[moved_unit.0 as usize] = slot;
        }
    }

    #[inline]
    fn insert_entry(&mut self, unit: UnitId, entry: WallHitCacheEntry) {
        let idx = unit.0 as usize;
        if idx >= self.slot_index.len() {
            self.slot_index.resize(idx + 1, u32::MAX);
        }
        let slot = self.slot_index[idx];
        if slot != u32::MAX {
            self.entries[slot as usize].1 = entry;
        } else {
            let new_slot = self.entries.len() as u32;
            self.slot_index[idx] = new_slot;
            self.entries.push((unit, entry));
        }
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
            self.clear_entry(unit);
            return Ok(None);
        };
        let Some(seg) = world.segment_record(seg_id) else {
            self.clear_entry(unit);
            return Ok(None);
        };
        self.resolve_wall_hit_for_segment(env, unit, seg_id, &seg, (t_now, horizon_end), cfg)
    }

    /// Resolves the up-to-date first wall hit for a pre-fetched segment without re-running
    /// `locate_segment_random` or `segment_record`.
    pub(crate) fn resolve_wall_hit_for_segment<E: EnvironmentField>(
        &mut self,
        env: &E,
        unit: UnitId,
        seg_id: SegmentId,
        seg: &crate::storage::SegmentRecord,
        (t_now, horizon_end): (SimTime, SimTime),
        cfg: &AdvancementConfig,
    ) -> Result<Option<ContactHit>, CoreError> {
        let clamped_end = horizon_end.min(seg.t_end);
        if clamped_end < t_now {
            return Ok(None);
        }

        let unit_idx = unit.0 as usize;
        let current_epoch = env.world_epoch();
        if let Some(&slot) = self.slot_index.get(unit_idx)
            && slot != u32::MAX
        {
            let entry = &mut self.entries[slot as usize].1;
            if entry.segment == seg_id && entry.horizon_end >= clamped_end {
                if entry.checked_epoch == current_epoch {
                    return Ok(entry.hit);
                }
                // Localized dirty-region check: stamp forward if unaffected!
                let dirty = env.dirty_regions();
                if dirty.is_empty() || !dirty.intersects_since(entry.swept_aabb, entry.checked_epoch) {
                    entry.checked_epoch = current_epoch;
                    self.stamp_forward_count += 1;
                    return Ok(entry.hit);
                }
            }
        }

        let local_window = TimeInterval::new(t_now - seg.t_start, clamped_end - seg.t_start)?;
        let swept_aabb = seg.swept_aabb_local(local_window)?;
        let mut hit = sweep_environment_scaled(
            env,
            &seg.trajectory,
            local_window,
            seg.base_collision_radius(),
            seg.header.appearance.scale,
            cfg,
        )?;
        if let Some(ref mut contact) = hit {
            contact.t_hit += seg.t_start;
        }

        // Dirty-rate budget overflow: use on-demand result without caching stale prebake.
        let dirty = env.dirty_regions();
        if !dirty.is_empty() && dirty.exceeds_budget_for_aabb(swept_aabb) {
            self.clear_entry(unit);
            self.on_demand_fallback_count += 1;
            return Ok(hit);
        }

        self.recompute_count += 1;
        self.insert_entry(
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
        let Some(seg_id) = world.locate_segment_random(unit, t)? else {
            return Ok(false);
        };
        let Some(seg) = world.segment_record(seg_id) else {
            return Ok(false);
        };
        let hit = self.resolve_wall_hit(world, env, unit, seg.t_start, t, cfg)?;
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
        let aabb_a = seg_a.swept_aabb_local(local_a)?;

        let group_a = world.units().collision_group[raw_idx];
        let mask_a = world.units().collision_mask[raw_idx];

        spatial.query_aabb_into(aabb_a, &mut scratch, &mut candidates);
        for &unit_b in &candidates {
            // Canonical ordering `unit_a < unit_b` guarantees each overlapping pair is visited
            // once without allocating or hashing a `visited_pairs` set.
            if unit_b <= unit_a {
                continue;
            }

            let idx_b = world.units().index(unit_b)?;
            let group_b = world.units().collision_group[idx_b];
            let mask_b = world.units().collision_mask[idx_b];

            // Asymmetric bitmask stratification: skip non-interactive groups before narrow-phase.
            if (group_a & mask_b) == 0 && (group_b & mask_a) == 0 {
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

            let target = PairSweepTarget {
                unit_a,
                seg_a: entry_a.segment,
                unit_b,
                seg_b: entry_b.segment,
            };
            if let Some(hit_t) = find_relative_sphere_contact(
                world,
                target,
                TimeInterval::new(shared_start, shared_end)?,
                cfg,
            )? {
                let pa = world.eval_segment_position(unit_a, entry_a.segment, hit_t)?;
                let pb = world.eval_segment_position(unit_b, entry_b.segment, hit_t)?;
                contacts.push(PairContact {
                    unit_a,
                    unit_b,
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
        + max_speed_bound(&seg_b.trajectory, local_b)
        + seg_a.radius_growth_bound()
        + seg_b.radius_growth_bound();

    let mut t = window.start();
    let t_end = window.end();

    for _ in 0..cfg.max_iterations {
        let pa = world.eval_segment_position(target.unit_a, target.seg_a, t)?;
        let pb = world.eval_segment_position(target.unit_b, target.seg_b, t)?;
        let clearance = vec3_len(pa - pb) - (seg_a.radius_at(t) + seg_b.radius_at(t));
        if clearance <= cfg.epsilon {
            return Ok(Some(t));
        }
        if v_rel_max <= 1e-12 {
            return Ok(None);
        }
        let dt = clearance / v_rel_max;
        let next_t = t + dt;
        if next_t > t_end {
            let pa_end = world.eval_segment_position(target.unit_a, target.seg_a, t_end)?;
            let pb_end = world.eval_segment_position(target.unit_b, target.seg_b, t_end)?;
            if vec3_len(pa_end - pb_end) - (seg_a.radius_at(t_end) + seg_b.radius_at(t_end))
                <= cfg.epsilon
            {
                return Ok(Some(t_end));
            }
            return Ok(None);
        }
        t = next_t;
    }

    Ok(None)
}


