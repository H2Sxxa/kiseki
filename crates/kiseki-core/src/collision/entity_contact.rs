//! Universal continuous-time hit detection against arbitrary external host [`EntityVolume`]s.

use kiseki_ir::{Aabb3, TimeInterval, Vec3};

use crate::collision::{AdvancementConfig, max_speed_bound, vec3_len};
use crate::environment::AnalyticSolid;
use crate::error::CoreError;
use crate::math::SimTime;
use crate::simulation::SimulationWorld;
use crate::spatial::{SlidingSpatialHash, SpatialQueryScratch};
use crate::storage::UnitId;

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
            if let Some(contact) =
                sweep_unit_against_entity(world, spatial, unit, entity, entity_speed, window, cfg)?
            {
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

fn sweep_unit_against_entity(
    world: &SimulationWorld,
    spatial: &SlidingSpatialHash,
    unit: UnitId,
    entity: &EntityVolume,
    entity_speed: f64,
    window: TimeInterval,
    cfg: &AdvancementConfig,
) -> Result<Option<EntityContact>, CoreError> {
    let idx = world.units().index(unit)?;
    let u_group = world.units().collision_group[idx];
    let u_mask = world.units().collision_mask[idx];
    if (u_group & entity.collision_mask) == 0 && (entity.collision_group & u_mask) == 0 {
        return Ok(None);
    }
    let Some(entry) = spatial.entry(unit) else {
        return Ok(None);
    };
    let Some(seg) = world.segment_record(entry.segment) else {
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
        let up = world.eval_segment_position(unit, entry.segment, t)?;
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
            }));
        }
        if v_rel_max <= 1e-12 {
            break;
        }
        let next_t = t + clearance / v_rel_max;
        if next_t > shared_end {
            let up_end = world.eval_segment_position(unit, entry.segment, shared_end)?;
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
