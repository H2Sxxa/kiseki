//! Universal continuous-time hit detection against arbitrary external host [`EntityVolume`]s.

use kiseki_ir::{Aabb3, HitPolicy, TimeInterval, Vec3};
use rayon::prelude::*;

use crate::collision::{AdvancementConfig, max_speed_bound, vec3_len};
use crate::columns::ColumnChunkRef;
use crate::environment::AnalyticSolid;
use crate::error::CoreError;
use crate::math::SimTime;
use crate::simulation::SimulationWorld;
use crate::spatial::{SlidingSpatialHash, SpatialQueryScratch};
use crate::storage::{SegmentId, UnitId};

/// Engine-agnostic external host entity volume for universal continuous hit detection.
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
    /// Collision & despawn policy declared on the striking unit's template.
    pub hit_policy: HitPolicy,
}

/// Reusable scratch buffers for zero-allocation per-frame [`query_entity_contacts_into`] calls.
#[derive(Clone, Debug, Default)]
pub struct EntityContactScratch {
    /// Generation-stamped spatial broad-phase deduplication scratch.
    pub spatial: SpatialQueryScratch,
    /// Reusable broad-phase candidate unit buffer.
    pub candidates: Vec<UnitId>,
}

impl EntityContactScratch {
    /// Creates an empty reusable entity-contact scratch buffer.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a scratch buffer pre-sized for `unit_capacity` units.
    pub fn with_unit_capacity(unit_capacity: usize) -> Self {
        Self {
            spatial: SpatialQueryScratch::with_unit_capacity(unit_capacity),
            candidates: Vec::new(),
        }
    }
}

/// Performs universal continuous-time hit detection between active simulation units (both sphere
/// projectiles and 3D capsule beams) and arbitrary external host [`EntityVolume`]s over `window`.
pub fn query_entity_contacts(
    world: &SimulationWorld,
    spatial: &SlidingSpatialHash,
    entities: &[EntityVolume],
    window: TimeInterval,
    cfg: &AdvancementConfig,
) -> Result<Vec<EntityContact>, CoreError> {
    let mut scratch = EntityContactScratch::new();
    let mut contacts = Vec::new();
    query_entity_contacts_into(
        world,
        spatial,
        entities,
        window,
        cfg,
        &mut scratch,
        &mut contacts,
    )?;
    Ok(contacts)
}

/// Zero-allocation variant of [`query_entity_contacts`] reusing caller-owned scratch and output
/// buffers across frames.
pub fn query_entity_contacts_into(
    world: &SimulationWorld,
    spatial: &SlidingSpatialHash,
    entities: &[EntityVolume],
    window: TimeInterval,
    cfg: &AdvancementConfig,
    scratch: &mut EntityContactScratch,
    out: &mut Vec<EntityContact>,
) -> Result<(), CoreError> {
    out.clear();
    let window_dt = window.duration();

    for entity in entities {
        let Some(swept) = entity_swept_aabb(entity, window_dt)? else {
            continue;
        };
        spatial.query_aabb_into(swept, &mut scratch.spatial, &mut scratch.candidates);
        let entity_speed = vec3_len(entity.velocity);

        for &unit in &scratch.candidates {
            let Some(entry) = spatial.entry(unit) else {
                continue;
            };
            if let Some(contact) = sweep_unit_segment_against_entity(
                world,
                unit,
                entry.segment,
                entity,
                entity_speed,
                window,
                cfg,
            )? {
                out.push(contact);
            }
        }
    }

    out.sort_by(|a, b| {
        a.t_hit
            .total_cmp(&b.t_hit)
            .then_with(|| a.entity_id.cmp(&b.entity_id))
            .then_with(|| a.unit.cmp(&b.unit))
    });
    Ok(())
}

/// Performs player-centric continuous-time hit detection directly against `world` in parallel
/// without building or maintaining a [`SlidingSpatialHash`].
///
/// Designed for asymmetric `N >> M` multiplayer servers (e.g. 1M units vs. a small set of
/// players): decorative units whose collision bitmasks do not match any queried entity and
/// units outside the queried entities' swept AABBs are rejected in `O(1)` per unit before
/// running exact Conservative Advancement narrow-phase sweeps.
pub fn query_entity_contacts_direct(
    world: &SimulationWorld,
    entities: &[EntityVolume],
    window: TimeInterval,
    cfg: &AdvancementConfig,
) -> Result<Vec<EntityContact>, CoreError> {
    if entities.is_empty() || world.units().is_empty() {
        return Ok(Vec::new());
    }

    let window_dt = window.duration();
    let mut prepared: Vec<(&EntityVolume, Aabb3, f64)> = Vec::with_capacity(entities.len());
    let mut union_group = 0u32;
    let mut union_mask = 0u32;
    let mut union_aabb: Option<Aabb3> = None;

    for entity in entities {
        let Some(swept) = entity_swept_aabb(entity, window_dt)? else {
            continue;
        };
        union_group |= entity.collision_group;
        union_mask |= entity.collision_mask;
        union_aabb = Some(match union_aabb {
            Some(acc) => acc.union(swept),
            None => swept,
        });
        prepared.push((entity, swept, vec3_len(entity.velocity)));
    }

    let Some(union_aabb) = union_aabb else {
        return Ok(Vec::new());
    };

    let units = world.units();
    let appearances = world.appearances();
    let window_start = window.start();
    let window_end = window.end();
    let u_min = union_aabb.min();
    let u_max = union_aabb.max();

    let chunks = world.columns().all_chunks();
    let per_chunk: Result<Vec<Vec<EntityContact>>, CoreError> = chunks
        .par_iter()
        .map(|chunk| {
            let meta = chunk.meta();
            if meta.is_empty() || meta.max_t_end < window_start || meta.min_t_start > window_end {
                return Ok(Vec::new());
            }
            let mut local_hits = Vec::new();
            let n = meta.len();
            let uid_slice = &meta.unit_id[..n];
            let t_start_slice = &meta.t_start[..n];
            let t_end_slice = &meta.t_end[..n];
            let rad_slice = &meta.radius[..n];
            let app_slice = &meta.appearance_id[..n];

            for i in 0..n {
                let raw_idx = uid_slice[i] as usize;
                // Split units are evaluated via `fallback_units` below.
                if units.seg_count[raw_idx] != 1 {
                    continue;
                }
                if units.hit_policy[raw_idx] == HitPolicy::None {
                    continue;
                }
                let u_group = units.collision_group[raw_idx];
                let u_mask = units.collision_mask[raw_idx];
                if (u_group & union_mask) == 0 && (union_group & u_mask) == 0 {
                    continue;
                }

                let t_start = t_start_slice[i];
                let t_death = t_end_slice[i].min(units.t_kill[raw_idx]);
                if t_start > window_end || t_death < window_start {
                    continue;
                }

                let seg_start = window_start.max(t_start);
                let seg_end = window_end.min(t_death);
                let tau0 = (seg_start - t_start).max(0.0);
                let tau1 = (seg_end - t_start).max(0.0);

                let max_r = match appearances.get(app_slice[i]) {
                    Some(prog) => rad_slice[i] * prog.scale.max_over(tau1),
                    None => rad_slice[i],
                };

                // Direct SoA broad-phase AABB rejection without constructing `SegmentRecord` or `Aabb3`.
                let unit = UnitId(uid_slice[i]);
                let seg_id = SegmentId(units.seg_offset[raw_idx]);
                let (min_x, max_x, min_y, max_y, min_z, max_z) = match *chunk {
                    ColumnChunkRef::Static(c) => {
                        let ox = c.ox[i];
                        let oy = c.oy[i];
                        let oz = c.oz[i];
                        (ox - max_r, ox + max_r, oy - max_r, oy + max_r, oz - max_r, oz + max_r)
                    }
                    ColumnChunkRef::Linear(c) => {
                        let ox = c.ox[i];
                        let oy = c.oy[i];
                        let oz = c.oz[i];
                        let vx = c.vx[i];
                        let vy = c.vy[i];
                        let vz = c.vz[i];
                        let x0 = ox + vx * tau0;
                        let x1 = ox + vx * tau1;
                        let y0 = oy + vy * tau0;
                        let y1 = oy + vy * tau1;
                        let z0 = oz + vz * tau0;
                        let z1 = oz + vz * tau1;
                        (
                            x0.min(x1) - max_r,
                            x0.max(x1) + max_r,
                            y0.min(y1) - max_r,
                            y0.max(y1) + max_r,
                            z0.min(z1) - max_r,
                            z0.max(z1) + max_r,
                        )
                    }
                    ColumnChunkRef::Accel(c) => {
                        let (lx, hx) = accel_axis_bounds(c.ox[i], c.vx[i], c.ax[i], tau0, tau1);
                        let (ly, hy) = accel_axis_bounds(c.oy[i], c.vy[i], c.ay[i], tau0, tau1);
                        let (lz, hz) = accel_axis_bounds(c.oz[i], c.vz[i], c.az[i], tau0, tau1);
                        (
                            lx - max_r,
                            hx + max_r,
                            ly - max_r,
                            hy + max_r,
                            lz - max_r,
                            hz + max_r,
                        )
                    }
                    ColumnChunkRef::Arc(c) => {
                        let r_tot = c.orbit_radius[i].abs() + max_r;
                        let y0 = c.cy[i] + c.axial_velocity[i] * tau0;
                        let y1 = c.cy[i] + c.axial_velocity[i] * tau1;
                        (
                            c.cx[i] - r_tot,
                            c.cx[i] + r_tot,
                            y0.min(y1) - max_r,
                            y0.max(y1) + max_r,
                            c.cz[i] - r_tot,
                            c.cz[i] + r_tot,
                        )
                    }
                    ColumnChunkRef::Hermite(_) => {
                        let Some(seg) = world.segment_record(seg_id) else {
                            continue;
                        };
                        let seg_window = TimeInterval::new(seg_start, seg_end)?;
                        let swept = world.eval_segment_swept_aabb(unit, &seg, seg_window)?;
                        let mn = swept.min();
                        let mx = swept.max();
                        (mn.x, mx.x, mn.y, mx.y, mn.z, mx.z)
                    }
                };

                if max_x < u_min.x
                    || min_x > u_max.x
                    || max_y < u_min.y
                    || min_y > u_max.y
                    || max_z < u_min.z
                    || min_z > u_max.z
                {
                    continue;
                }

                for &(entity, entity_aabb, entity_speed) in &prepared {
                    let emin = entity_aabb.min();
                    let emax = entity_aabb.max();
                    if max_x < emin.x
                        || min_x > emax.x
                        || max_y < emin.y
                        || min_y > emax.y
                        || max_z < emin.z
                        || min_z > emax.z
                    {
                        continue;
                    }
                    if let Some(contact) = sweep_unit_segment_against_entity(
                        world,
                        unit,
                        seg_id,
                        entity,
                        entity_speed,
                        window,
                        cfg,
                    )? {
                        local_hits.push(contact);
                    }
                }
            }

            Ok(local_hits)
        })
        .collect();

    let mut contacts: Vec<EntityContact> = per_chunk?.into_iter().flatten().collect();

    // Evaluate anchored and split units stored in `SegmentPool`.
    for &unit in world.fallback_units() {
        let raw_idx = unit.0 as usize;
        if units.hit_policy[raw_idx] == HitPolicy::None {
            continue;
        }
        let u_group = units.collision_group[raw_idx];
        let u_mask = units.collision_mask[raw_idx];
        if (u_group & union_mask) == 0 && (union_group & u_mask) == 0 {
            continue;
        }

        let t_birth = units.t_birth[raw_idx];
        let t_death = units.t_raw_death[raw_idx].min(units.t_kill[raw_idx]);
        if t_birth > window_end || t_death < window_start {
            continue;
        }

        let seg_offset = units.seg_offset[raw_idx];
        let seg_count = units.seg_count[raw_idx];

        for k in 0..seg_count {
            let seg_id = SegmentId(seg_offset.wrapping_add(k));
            let Some(seg) = world.segment_record(seg_id) else {
                continue;
            };
            let seg_start = window_start.max(seg.t_start).max(t_birth);
            let seg_end = window_end.min(seg.t_end).min(t_death);
            if seg_start > seg_end {
                continue;
            }

            let seg_window = TimeInterval::new(seg_start, seg_end)?;
            let swept = world.eval_segment_swept_aabb(unit, &seg, seg_window)?;
            if !swept.intersects(union_aabb) {
                continue;
            }

            for &(entity, entity_aabb, entity_speed) in &prepared {
                if !swept.intersects(entity_aabb) {
                    continue;
                }
                if let Some(contact) = sweep_unit_segment_against_entity(
                    world,
                    unit,
                    seg_id,
                    entity,
                    entity_speed,
                    window,
                    cfg,
                )? {
                    contacts.push(contact);
                }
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

#[inline]
fn accel_axis_bounds(o: f64, v: f64, a: f64, tau0: f64, tau1: f64) -> (f64, f64) {
    let p0 = o + v * tau0 + 0.5 * a * tau0 * tau0;
    let p1 = o + v * tau1 + 0.5 * a * tau1 * tau1;
    let mut lo = p0.min(p1);
    let mut hi = p0.max(p1);
    if a != 0.0 {
        let tv = -v / a;
        if tv > tau0 && tv < tau1 {
            let pv = o + v * tv + 0.5 * a * tv * tv;
            lo = lo.min(pv);
            hi = hi.max(pv);
        }
    }
    (lo, hi)
}

fn entity_swept_aabb(entity: &EntityVolume, window_dt: f64) -> Result<Option<Aabb3>, CoreError> {
    let Some((local_min, local_max)) = entity.shape.bounding_aabb() else {
        return Ok(None);
    };
    let p0 = entity.position;
    let p1 = Vec3::new(
        p0.x + entity.velocity.x * window_dt,
        p0.y + entity.velocity.y * window_dt,
        p0.z + entity.velocity.z * window_dt,
    );
    Ok(Some(Aabb3::new(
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
    )?))
}

fn sweep_unit_segment_against_entity(
    world: &SimulationWorld,
    unit: UnitId,
    segment_id: SegmentId,
    entity: &EntityVolume,
    entity_speed: f64,
    window: TimeInterval,
    cfg: &AdvancementConfig,
) -> Result<Option<EntityContact>, CoreError> {
    let idx = world.units().index(unit)?;
    let hit_policy = world.units().hit_policy[idx];
    if hit_policy == HitPolicy::None {
        return Ok(None);
    }
    let u_group = world.units().collision_group[idx];
    let u_mask = world.units().collision_mask[idx];
    if (u_group & entity.collision_mask) == 0 && (entity.collision_group & u_mask) == 0 {
        return Ok(None);
    }
    let Some(seg) = world.segment_record(segment_id) else {
        return Ok(None);
    };
    let (active_start, active_end) = match seg.header.appearance.envelope {
        Some(env) if !env.is_none() => {
            env.collidable_window(seg.t_start, seg.header.appearance.envelope_lifetime)
        }
        _ => (seg.t_start, f64::INFINITY),
    };
    let shared_start = window.start().max(seg.t_start).max(active_start);
    let shared_end = window
        .end()
        .min(seg.t_end)
        .min(active_end)
        .min(world.units().t_raw_death[idx])
        .min(world.units().t_kill[idx]);
    if shared_start > shared_end {
        return Ok(None);
    }

    let local_win = TimeInterval::new(
        (shared_start - seg.t_start).max(0.0),
        (shared_end - seg.t_start).max(0.0),
    )?;
    let shape_ext = seg.header.appearance.shape_extent;
    let is_capsule = shape_ext[3] > 0.0;
    let v_rel_max =
        max_speed_bound(&seg.trajectory, local_win) + entity_speed + seg.radius_growth_bound();
    let raw_half_axis = Vec3::new(
        f64::from(shape_ext[0]),
        f64::from(shape_ext[1]),
        f64::from(shape_ext[2]),
    );
    let half_axis = match world.units().anchor[idx] {
        Some(aid) if is_capsule => {
            world
                .anchors()
                .apply_anchor_direction(aid, raw_half_axis, world.pose())?
        }
        _ => raw_half_axis,
    };

    let mut t = shared_start;
    for _ in 0..cfg.max_iterations {
        let up = world.eval_segment_position(unit, segment_id, t)?;
        let ep = entity_pos_at(entity, t - window.start());
        let unit_radius = seg.collision_radius_at(t);
        let (clearance, sample_pt) =
            eval_unit_to_entity_clearance(up, ep, is_capsule, half_axis, unit_radius, &entity.shape);
        if clearance <= cfg.epsilon {
            let normal = estimate_solid_normal(&entity.shape, sample_pt - ep, cfg.normal_epsilon);
            return Ok(Some(EntityContact {
                unit,
                entity_id: entity.entity_id,
                tag_bits: entity.tag_bits,
                t_hit: t,
                position: sample_pt,
                normal,
                hit_policy,
            }));
        }
        if v_rel_max <= 1e-12 {
            break;
        }
        let next_t = t + clearance / v_rel_max;
        if next_t > shared_end {
            let up_end = world.eval_segment_position(unit, segment_id, shared_end)?;
            let ep_end = entity_pos_at(entity, shared_end - window.start());
            let end_radius = seg.collision_radius_at(shared_end);
            let (end_c, end_pt) = eval_unit_to_entity_clearance(
                up_end,
                ep_end,
                is_capsule,
                half_axis,
                end_radius,
                &entity.shape,
            );
            if end_c <= cfg.epsilon {
                let normal =
                    estimate_solid_normal(&entity.shape, end_pt - ep_end, cfg.normal_epsilon);
                return Ok(Some(EntityContact {
                    unit,
                    entity_id: entity.entity_id,
                    tag_bits: entity.tag_bits,
                    t_hit: shared_end,
                    position: end_pt,
                    normal,
                    hit_policy,
                }));
            }
            break;
        }
        t = next_t;
    }

    Ok(None)
}

fn entity_pos_at(entity: &EntityVolume, dt: f64) -> Vec3 {
    Vec3::new(
        entity.position.x + entity.velocity.x * dt,
        entity.position.y + entity.velocity.y * dt,
        entity.position.z + entity.velocity.z * dt,
    )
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance::AppearanceProgram;
    use crate::simulation::SpawnUnitSpec;
    use crate::storage::{ColdPayload, SegmentHeader};
    use kiseki_ir::TrajectoryPrimitive;

    #[test]
    fn direct_query_matches_spatial_and_skips_decorative_units() {
        let mut world = SimulationWorld::new();
        let traj = TrajectoryPrimitive::linear(Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0))
            .expect("valid linear");

        let hit_unit = world
            .spawn_unit(SpawnUnitSpec {
                t_birth: 0.0,
                t_raw_death: 5.0,
                trajectory: traj,
                header: SegmentHeader {
                    bounding_radius: 0.25,
                    bounce_count: 0,
                    trigger_generation: 0,
                    appearance: AppearanceProgram::solid([1.0; 4], 1.0, 0),
                },
                anchor: None,
                collision_group: 1,
                collision_mask: 2,
                cold_payload: ColdPayload::default(),
            })
            .expect("spawn collidable unit");

        // Decorative unit on identical trajectory with zero collision masks must be skipped.
        world
            .spawn_unit(SpawnUnitSpec {
                t_birth: 0.0,
                t_raw_death: 5.0,
                trajectory: traj,
                header: SegmentHeader {
                    bounding_radius: 0.25,
                    bounce_count: 0,
                    trigger_generation: 0,
                    appearance: AppearanceProgram::solid([1.0; 4], 1.0, 0),
                },
                anchor: None,
                collision_group: 0,
                collision_mask: 0,
                cold_payload: ColdPayload::default(),
            })
            .expect("spawn decorative unit");

        let player = EntityVolume {
            entity_id: 7,
            tag_bits: 1,
            collision_group: 2,
            collision_mask: 1,
            position: Vec3::new(3.0, 0.0, 0.0),
            velocity: Vec3::ZERO,
            shape: AnalyticSolid::Sphere {
                center: Vec3::ZERO,
                radius: 0.5,
            },
        };
        let window = TimeInterval::new(0.0, 0.5).expect("valid window");
        let cfg = AdvancementConfig::new(32, 1e-3, 1e-3).expect("valid cfg");

        let mut spatial = SlidingSpatialHash::new(&[2.0, 8.0, 32.0]).expect("spatial");
        spatial.rebuild_window(&world, 0.0, 0.5).expect("rebuild");

        let via_spatial = query_entity_contacts(&world, &spatial, &[player], window, &cfg)
            .expect("spatial query");
        let via_direct =
            query_entity_contacts_direct(&world, &[player], window, &cfg).expect("direct query");

        assert_eq!(via_direct.len(), 1);
        assert_eq!(via_direct[0].unit, hit_unit);
        assert_eq!(via_direct, via_spatial);
    }
}
