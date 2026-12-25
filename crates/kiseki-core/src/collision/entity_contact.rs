//! Universal continuous-time hit detection against arbitrary external host [`EntityVolume`]s.

use kiseki_ir::{Aabb3, HitPolicy, TimeInterval, Vec3};
use rayon::prelude::*;

use crate::collision::{AdvancementConfig, max_speed_bound, vec3_len};
use crate::columns::COLUMN_CHUNK_CAPACITY;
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

/// Performs universal continuous-time hit detection between active simulation units (both sphere
/// projectiles and 3D capsule beams) and arbitrary external host [`EntityVolume`]s over `window`.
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
        let Some(swept) = entity_swept_aabb(entity, window_dt)? else {
            continue;
        };
        spatial.query_aabb_into(swept, &mut scratch, &mut candidates);
        let entity_speed = vec3_len(entity.velocity);

        for &unit in &candidates {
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
                contacts.push(contact);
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
    let unit_count = units.len();
    let chunk_count = unit_count.div_ceil(COLUMN_CHUNK_CAPACITY);
    let window_start = window.start();
    let window_end = window.end();

    let per_chunk: Result<Vec<Vec<EntityContact>>, CoreError> = (0..chunk_count)
        .into_par_iter()
        .map(|chunk_idx| {
            let start_idx = chunk_idx * COLUMN_CHUNK_CAPACITY;
            let end_idx = (start_idx + COLUMN_CHUNK_CAPACITY).min(unit_count);
            let mut local_hits = Vec::new();

            for raw_idx in start_idx..end_idx {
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

                let unit = UnitId(raw_idx as u32);
                let seg_offset = units.seg_offset[raw_idx];
                let seg_count = units.seg_count[raw_idx];
                let anchor_id = units.anchor[raw_idx];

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

                    let local_win = TimeInterval::new(
                        (seg_start - seg.t_start).max(0.0),
                        (seg_end - seg.t_start).max(0.0),
                    )?;
                    let mut swept = seg
                        .trajectory
                        .swept_aabb(local_win, seg.header.bounding_radius)?;
                    if let Some(aid) = anchor_id {
                        let off0 = world.anchors().eval_world_offset(aid, seg_start)?;
                        let off1 = world.anchors().eval_world_offset(aid, seg_end)?;
                        let min_off = off0.min_components(off1);
                        let max_off = off0.max_components(off1);
                        swept = Aabb3::new(swept.min() + min_off, swept.max() + max_off)?;
                    }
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
                            local_hits.push(contact);
                        }
                    }
                }
            }

            Ok(local_hits)
        })
        .collect();

    let mut contacts: Vec<EntityContact> = per_chunk?.into_iter().flatten().collect();
    contacts.sort_by(|a, b| {
        a.t_hit
            .total_cmp(&b.t_hit)
            .then_with(|| a.entity_id.cmp(&b.entity_id))
            .then_with(|| a.unit.cmp(&b.unit))
    });
    Ok(contacts)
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
    for _ in 0..cfg.max_iterations {
        let up = world.eval_segment_position(unit, segment_id, t)?;
        let ep = entity_pos_at(entity, t - window.start());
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
            let (end_c, end_pt) = eval_unit_to_entity_clearance(
                up_end,
                ep_end,
                is_capsule,
                half_axis,
                unit_radius,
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
