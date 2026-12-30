//! Deterministic chronological evaluation of declarative [`TriggerRule`] combinators.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use kiseki_ir::{
    AppearancePatch, LifecycleAction, ProximityKind, TagFilter, TrajectoryPrimitive, TriggerPatch,
    TriggerRule, Vec3,
};

use crate::collision::{AdvancementConfig, WallBarrier};
use crate::environment::EnvironmentField;
use crate::error::CoreError;
use crate::math::SimTime;
use crate::replay::{HostEvent, ReplayEnvironment, ReplayLog, TransitionReason};
use crate::simulation::loader::rotate_yaw;
use crate::simulation::SimulationWorld;
use crate::storage::{SegmentHeader, SegmentId, SegmentRecord, UnitId};

/// Evaluates the exact analytical `f64` velocity vector `dP/dt` of `traj` at local time `tau`.
pub fn eval_trajectory_velocity(traj: &TrajectoryPrimitive, tau: f64) -> Vec3 {
    match *traj {
        TrajectoryPrimitive::Static { .. } => Vec3::ZERO,
        TrajectoryPrimitive::Linear { velocity, .. } => velocity,
        TrajectoryPrimitive::ConstantAcceleration {
            velocity,
            acceleration,
            ..
        } => Vec3::new(
            velocity.x + acceleration.x * tau,
            velocity.y + acceleration.y * tau,
            velocity.z + acceleration.z * tau,
        ),
        TrajectoryPrimitive::CircularArc {
            radius,
            initial_angle,
            angular_velocity,
            axial_velocity,
            ..
        } => {
            let theta = initial_angle + angular_velocity * tau;
            let (s, c) = theta.sin_cos();
            Vec3::new(
                -radius * angular_velocity * s,
                axial_velocity,
                radius * angular_velocity * c,
            )
        }
        TrajectoryPrimitive::CubicHermite {
            p0,
            v0,
            p1,
            v1,
            duration,
        } => {
            let d = duration.max(1e-12);
            let s = (tau / d).clamp(0.0, 1.0);
            let dh00 = 6.0 * s * s - 6.0 * s;
            let dh10 = 3.0 * s * s - 4.0 * s + 1.0;
            let dh01 = -6.0 * s * s + 6.0 * s;
            let dh11 = 3.0 * s * s - 2.0 * s;
            Vec3::new(
                (dh00 * p0.x + dh01 * p1.x) / d + dh10 * v0.x + dh11 * v1.x,
                (dh00 * p0.y + dh01 * p1.y) / d + dh10 * v0.y + dh11 * v1.y,
                (dh00 * p0.z + dh01 * p1.z) / d + dh10 * v0.z + dh11 * v1.z,
            )
        }
    }
}

const MAX_PROXIMITY_TRANSITIONS: u32 = 8;
const EXIT_HYSTERESIS: f64 = 0.15;
const PROXIMITY_SAMPLE_STEP: f64 = 0.04;

type ProximityWatermark = (usize, SegmentId, SimTime);

struct PendingTriggerEvent {
    t: SimTime,
    unit: UnitId,
    transition: Option<(TransitionReason, TrajectoryPrimitive, SegmentHeader)>,
    zone_update: Option<bool>,
    fired_rule: Option<usize>,
}

/// Min-heap wrapper ordering [`PendingTriggerEvent`] chronologically by `(t, unit)` ascending.
struct MinPendingEvent(PendingTriggerEvent);

impl PartialEq for MinPendingEvent {
    fn eq(&self, other: &Self) -> bool {
        self.0.t.to_bits() == other.0.t.to_bits() && self.0.unit == other.0.unit
    }
}

impl Eq for MinPendingEvent {}

impl PartialOrd for MinPendingEvent {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for MinPendingEvent {
    fn cmp(&self, other: &Self) -> Ordering {
        // Reverse ordering so `BinaryHeap` pops the smallest `(t, unit)` first.
        other
            .0
            .t
            .total_cmp(&self.0.t)
            .then_with(|| other.0.unit.cmp(&self.0.unit))
    }
}

struct UnitEvalWindow {
    unit: UnitId,
    t_birth: SimTime,
    tail_seg_id: SegmentId,
    seg: SegmentRecord,
    seg_end: SimTime,
}

impl SimulationWorld {
    /// Evaluates all declarative [`TriggerRule`]s (`WallReflect`, `Homing`, `Proximity`,
    /// `TimedPatch`) up to `t_horizon` in deterministic chronological order, applying and
    /// recording each Copy-on-Time-Split or Kill as a [`HostEvent`] in `replay`.
    pub fn evaluate_triggers_up_to<E: EnvironmentField + ReplayEnvironment>(
        &mut self,
        env: &mut E,
        barrier: &mut WallBarrier,
        cfg: &AdvancementConfig,
        t_horizon: SimTime,
        replay: &mut ReplayLog,
    ) -> Result<usize, CoreError> {
        if !t_horizon.is_finite() {
            return Err(CoreError::NonFiniteTime {
                time: t_horizon,
                context: "SimulationWorld::evaluate_triggers_up_to",
            });
        }
        if self.trigger_units.is_empty() {
            return Ok(0);
        }

        // Populate min-heap with each unit's earliest candidate event: O(U log U) total
        // with zero HashMap iteration or sorting (`trigger_units` is maintained in ascending `UnitId` order).
        let mut heap: BinaryHeap<MinPendingEvent> =
            BinaryHeap::with_capacity(self.trigger_units.len());
        for i in 0..self.trigger_units.len() {
            let unit = self.trigger_units[i];
            let (ev_opt, prox_watermark) =
                self.earliest_event_for_unit(unit, t_horizon, env, barrier, cfg)?;
            if let Some((slot, seg_id, checked_t)) = prox_watermark {
                if slot >= self.proximity_checked.len() {
                    self.proximity_checked
                        .resize(slot + 1, (SegmentId(u32::MAX), f64::NEG_INFINITY));
                }
                self.proximity_checked[slot] = (seg_id, checked_t);
            }
            if let Some(ev) = ev_opt {
                heap.push(MinPendingEvent(ev));
            }
        }

        let mut total_fired = 0usize;
        let max_passes = self.trigger_units.len().saturating_mul(16).max(16);

        while total_fired < max_passes {
            let Some(MinPendingEvent(ev)) = heap.pop() else {
                break;
            };
            let affected_unit = ev.unit;
            self.apply_trigger_event(ev, env, replay)?;
            total_fired += 1;

            let (next_ev_opt, prox_watermark) =
                self.earliest_event_for_unit(affected_unit, t_horizon, env, barrier, cfg)?;
            if let Some((slot, seg_id, checked_t)) = prox_watermark {
                if slot >= self.proximity_checked.len() {
                    self.proximity_checked
                        .resize(slot + 1, (SegmentId(u32::MAX), f64::NEG_INFINITY));
                }
                self.proximity_checked[slot] = (seg_id, checked_t);
            }
            if let Some(next_ev) = next_ev_opt {
                heap.push(MinPendingEvent(next_ev));
            }
        }

        Ok(total_fired)
    }

    fn earliest_event_for_unit<E: EnvironmentField>(
        &self,
        unit: UnitId,
        t_horizon: SimTime,
        env: &E,
        barrier: &mut WallBarrier,
        cfg: &AdvancementConfig,
    ) -> Result<(Option<PendingTriggerEvent>, Option<ProximityWatermark>), CoreError> {
        let Some(win) = self.unit_tail_window(unit, t_horizon)? else {
            return Ok((None, None));
        };
        let rules = self.unit_triggers(unit);
        if rules.is_empty() {
            return Ok((None, None));
        }
        let mut best: Option<PendingTriggerEvent> = None;
        let mut prox_watermark: Option<(usize, SegmentId, SimTime)> = None;
        for (rule_idx, rule) in rules.iter().enumerate() {
            let candidate =
                self.evaluate_single_rule(&win, rule_idx, rule, env, barrier, cfg)?;
            if candidate.is_none()
                && matches!(rule, TriggerRule::Proximity { .. })
                && let Some(slot) = self.trigger_slot(unit)
            {
                // Advance watermark only to the last grid step `< win.seg_end` actually probed
                // (`t_start + k * PROXIMITY_SAMPLE_STEP`), so high-FPS calls (`dt < 0.04s`)
                // probe the exact same sample timestamps as a single-shot horizon call.
                let steps = ((win.seg_end - win.seg.t_start) / PROXIMITY_SAMPLE_STEP).floor();
                if steps >= 1.0 {
                    let last_probed = win.seg.t_start + steps * PROXIMITY_SAMPLE_STEP;
                    let snapped = if last_probed >= win.seg_end {
                        win.seg.t_start + (steps - 1.0) * PROXIMITY_SAMPLE_STEP
                    } else {
                        last_probed
                    };
                    if snapped > win.seg.t_start {
                        prox_watermark = Some((slot, win.tail_seg_id, snapped));
                    }
                }
            }
            if let Some(ev) = candidate
                && best
                    .as_ref()
                    .is_none_or(|cur| (ev.t, ev.unit) < (cur.t, cur.unit))
            {
                best = Some(ev);
            }
        }
        if best.is_some() {
            prox_watermark = None;
        }
        Ok((best, prox_watermark))
    }

    fn unit_tail_window(
        &self,
        unit: UnitId,
        t_horizon: SimTime,
    ) -> Result<Option<UnitEvalWindow>, CoreError> {
        let idx = self.units.index(unit)?;
        let t_birth = self.units.t_birth[idx];
        let t_death = self.units.t_raw_death[idx].min(self.units.t_kill[idx]);
        if t_birth >= t_horizon || t_birth >= t_death {
            return Ok(None);
        }
        let offset = self.units.seg_offset[idx];
        let count = self.units.seg_count[idx];
        if count == 0 {
            return Ok(None);
        }
        let tail_seg_id = if count == 1 && SegmentId(offset).is_columnar() {
            SegmentId(offset)
        } else {
            SegmentId(offset + count - 1)
        };
        let Some(seg) = self.segment_record(tail_seg_id) else {
            return Ok(None);
        };
        let seg_end = seg.t_end.min(t_death).min(t_horizon);
        if seg.t_start >= seg_end {
            return Ok(None);
        }
        Ok(Some(UnitEvalWindow {
            unit,
            t_birth,
            tail_seg_id,
            seg,
            seg_end,
        }))
    }

    fn evaluate_single_rule<E: EnvironmentField>(
        &self,
        win: &UnitEvalWindow,
        rule_idx: usize,
        rule: &TriggerRule,
        env: &E,
        barrier: &mut WallBarrier,
        cfg: &AdvancementConfig,
    ) -> Result<Option<PendingTriggerEvent>, CoreError> {
        match rule {
            TriggerRule::WallReflect {
                restitution,
                max_bounces,
            } => self.eval_wall_reflect(win, *restitution, *max_bounces, env, barrier, cfg),
            TriggerRule::Homing {
                at_local_t,
                target_tag,
                speed,
            } => self.eval_homing(win, rule_idx, *at_local_t, target_tag, *speed),
            TriggerRule::TimedPatch { at_local_t, patch } => {
                self.eval_timed_patch(win, rule_idx, *at_local_t, patch)
            }
            TriggerRule::Proximity {
                kind,
                filter,
                radius,
                patch,
            } => self.eval_proximity(win, *kind, filter, *radius, patch),
        }
    }

    fn eval_wall_reflect<E: EnvironmentField>(
        &self,
        win: &UnitEvalWindow,
        restitution: f64,
        max_bounces: u32,
        env: &E,
        barrier: &mut WallBarrier,
        cfg: &AdvancementConfig,
    ) -> Result<Option<PendingTriggerEvent>, CoreError> {
        if win.seg.header.bounce_count >= max_bounces {
            return Ok(None);
        }
        // Resolve against the full segment lifetime (capped for unbounded segments) so
        // `WallBarrier` caches `t_wall` once per segment instead of cache-missing on every tick
        // as `win.seg_end` advances; `dirty_regions` still invalidates automatically on block edits.
        let cache_horizon = if win.seg.t_end.is_finite() {
            win.seg.t_end
        } else {
            win.seg.t_start + 12.0
        };
        let Some(hit) = barrier.resolve_wall_hit_for_segment(
            env,
            win.unit,
            win.tail_seg_id,
            &win.seg,
            (win.seg.t_start, cache_horizon),
            cfg,
        )?
        else {
            return Ok(None);
        };
        if hit.t_hit <= win.seg.t_start || hit.t_hit > win.seg_end || hit.t_hit >= win.seg.t_end {
            return Ok(None);
        }
        let vel = eval_trajectory_velocity(&win.seg.trajectory, hit.t_hit - win.seg.t_start);
        let vn = vel.x * hit.normal.x + vel.y * hit.normal.y + vel.z * hit.normal.z;
        if vn >= 0.0 {
            return Ok(None);
        }
        let factor = 1.0 + restitution;
        let reflected = Vec3::new(
            vel.x - factor * vn * hit.normal.x,
            vel.y - factor * vn * hit.normal.y,
            vel.z - factor * vn * hit.normal.z,
        );
        let start_pos = Vec3::new(
            hit.position.x + hit.normal.x * (cfg.epsilon * 4.0),
            hit.position.y + hit.normal.y * (cfg.epsilon * 4.0),
            hit.position.z + hit.normal.z * (cfg.epsilon * 4.0),
        );
        let next_traj = match win.seg.trajectory {
            TrajectoryPrimitive::ConstantAcceleration { acceleration, .. } => {
                TrajectoryPrimitive::constant_acceleration(start_pos, reflected, acceleration)?
            }
            _ => TrajectoryPrimitive::linear(start_pos, reflected)?,
        };
        let mut next_header = advance_header_for_split(win.seg.header, hit.t_hit - win.seg.t_start);
        next_header.bounce_count = next_header.bounce_count.saturating_add(1);
        Ok(Some(PendingTriggerEvent {
            t: hit.t_hit,
            unit: win.unit,
            transition: Some((TransitionReason::WallReflect, next_traj, next_header)),
            zone_update: None,
            fired_rule: None,
        }))
    }

    #[inline]
    fn is_rule_fired(&self, unit: UnitId, rule_idx: usize) -> bool {
        if rule_idx < 64 {
            let Some(slot) = self.trigger_slot(unit) else {
                return false;
            };
            self.fired_rules_mask
                .get(slot)
                .is_some_and(|&mask| (mask & (1u64 << rule_idx)) != 0)
        } else {
            self.fired_rules_overflow.contains(&(unit, rule_idx))
        }
    }

    #[inline]
    fn mark_rule_fired(&mut self, unit: UnitId, rule_idx: usize) {
        if rule_idx < 64 {
            let Some(slot) = self.trigger_slot(unit) else {
                return;
            };
            if slot >= self.fired_rules_mask.len() {
                self.fired_rules_mask.resize(slot + 1, 0);
            }
            self.fired_rules_mask[slot] |= 1u64 << rule_idx;
        } else {
            self.fired_rules_overflow.insert((unit, rule_idx));
        }
    }

    fn eval_homing(
        &self,
        win: &UnitEvalWindow,
        rule_idx: usize,
        at_local_t: f64,
        target_tag: &str,
        speed: f64,
    ) -> Result<Option<PendingTriggerEvent>, CoreError> {
        if self.is_rule_fired(win.unit, rule_idx) {
            return Ok(None);
        }
        let is_birth_aim = at_local_t <= 1e-9;
        let raw_split = if is_birth_aim {
            win.t_birth + 1e-4
        } else {
            win.t_birth + at_local_t
        };
        // If another co-timed rule (e.g. `TimedPatch` in the same `on time(t) { ... }` block)
        // already split this unit at `raw_split == win.seg.t_start`, nudge by 1us so both fire
        // while keeping segment intervals strictly monotonic (`t_start < t_end`).
        let t_split = if (raw_split - win.seg.t_start).abs() <= 1e-9 {
            win.seg.t_start + 1e-6
        } else {
            raw_split
        };
        if t_split <= win.seg.t_start || t_split >= win.seg_end {
            return Ok(None);
        }
        let cur_pos = self.eval_segment_position(win.unit, win.tail_seg_id, t_split)?;
        let Some(snap) = self.nearest_entity_snapshot_at(target_tag, cur_pos, t_split) else {
            return Ok(None);
        };
        let delta = snap.position - cur_pos;
        let len = (delta.x * delta.x + delta.y * delta.y + delta.z * delta.z).sqrt();
        if len <= 1e-9 {
            return Ok(None);
        }
        let mut aim_dir = Vec3::new(delta.x / len, delta.y / len, delta.z / len);
        if is_birth_aim
            && let Some(meta) = self.trigger_meta(win.unit)
        {
            let spread_yaw = meta.base_dir.z.atan2(meta.base_dir.x);
            if spread_yaw.abs() > 1e-6 {
                aim_dir = rotate_yaw(aim_dir, spread_yaw);
            }
        }
        let vel = Vec3::new(aim_dir.x * speed, aim_dir.y * speed, aim_dir.z * speed);
        let next_traj = TrajectoryPrimitive::linear(cur_pos, vel)?;
        let next_header = advance_header_for_split(win.seg.header, t_split - win.seg.t_start);
        Ok(Some(PendingTriggerEvent {
            t: t_split,
            unit: win.unit,
            transition: Some((TransitionReason::Homing, next_traj, next_header)),
            zone_update: None,
            fired_rule: Some(rule_idx),
        }))
    }

    fn eval_timed_patch(
        &self,
        win: &UnitEvalWindow,
        rule_idx: usize,
        at_local_t: f64,
        patch: &TriggerPatch,
    ) -> Result<Option<PendingTriggerEvent>, CoreError> {
        if self.is_rule_fired(win.unit, rule_idx) {
            return Ok(None);
        }
        let raw_split = win.t_birth + at_local_t;
        let t_split = if (raw_split - win.seg.t_start).abs() <= 1e-9 {
            win.seg.t_start + 1e-6
        } else {
            raw_split
        };
        if t_split <= win.seg.t_start || t_split >= win.seg_end {
            return Ok(None);
        }
        let transition = if patch.lifecycle == LifecycleAction::Kill {
            None
        } else {
            let (traj, header) = self.build_patched_segment(win, t_split, patch)?;
            Some((TransitionReason::Timer, traj, header))
        };
        Ok(Some(PendingTriggerEvent {
            t: t_split,
            unit: win.unit,
            transition,
            zone_update: None,
            fired_rule: Some(rule_idx),
        }))
    }

    #[inline]
    fn is_unit_in_zone(&self, unit: UnitId) -> bool {
        let Some(slot) = self.trigger_slot(unit) else {
            return false;
        };
        let word = slot >> 6;
        let bit = 1u64 << (slot & 63);
        self.unit_in_zone_mask
            .get(word)
            .is_some_and(|&w| (w & bit) != 0)
    }

    #[inline]
    fn set_unit_in_zone(&mut self, unit: UnitId, in_zone: bool) {
        let Some(slot) = self.trigger_slot(unit) else {
            return;
        };
        let word = slot >> 6;
        let bit = 1u64 << (slot & 63);
        if word >= self.unit_in_zone_mask.len() {
            if !in_zone {
                return;
            }
            self.unit_in_zone_mask.resize(word + 1, 0);
        }
        if in_zone {
            self.unit_in_zone_mask[word] |= bit;
        } else {
            self.unit_in_zone_mask[word] &= !bit;
        }
    }

    fn eval_proximity(
        &self,
        win: &UnitEvalWindow,
        kind: ProximityKind,
        filter: &TagFilter,
        radius: f64,
        patch: &TriggerPatch,
    ) -> Result<Option<PendingTriggerEvent>, CoreError> {
        if win.seg.header.trigger_generation >= MAX_PROXIMITY_TRANSITIONS {
            return Ok(None);
        }
        let currently_in = self.is_unit_in_zone(win.unit);
        let want_enter = kind == ProximityKind::Enter;
        if want_enter == currently_in {
            return Ok(None);
        }
        let has_shot_targets = filter.include.iter().any(|t| t.starts_with("shot:"));
        let entity_masks = if !has_shot_targets {
            let Some(masks) = self.resolve_tag_filter(filter) else {
                return Ok(None);
            };
            Some(masks)
        } else {
            None
        };
        let thresh = if want_enter {
            radius
        } else {
            radius + EXIT_HYSTERESIS
        };
        let thresh_sq = thresh * thresh;

        let start_from = self
            .trigger_slot(win.unit)
            .and_then(|slot| self.proximity_checked.get(slot).copied())
            .filter(|&(seg_id, _)| seg_id == win.tail_seg_id)
            .map_or(win.seg.t_start, |(_, checked_t)| checked_t.max(win.seg.t_start));
        let mut probe_t = start_from + PROXIMITY_SAMPLE_STEP;
        if probe_t >= win.seg_end {
            return Ok(None);
        }
        let mut found_t: Option<SimTime> = None;
        while probe_t < win.seg_end {
            let up = self.eval_segment_position(win.unit, win.tail_seg_id, probe_t)?;
            let any_near = if has_shot_targets {
                self.any_matching_shot_within_sq(filter, win.unit, up, probe_t, thresh_sq)?
            } else if let Some((inc_mask, exc_mask)) = entity_masks {
                self.any_matching_entity_within_sq(inc_mask, exc_mask, up, probe_t, thresh_sq)
            } else {
                false
            };
            if (want_enter && any_near) || (!want_enter && !any_near) {
                found_t = Some(probe_t);
                break;
            }
            probe_t += PROXIMITY_SAMPLE_STEP;
        }
        let Some(t_split) = found_t else {
            return Ok(None);
        };

        let transition = if patch.lifecycle == LifecycleAction::Kill {
            None
        } else {
            let (traj, header) = self.build_patched_segment(win, t_split, patch)?;
            Some((TransitionReason::Proximity, traj, header))
        };
        Ok(Some(PendingTriggerEvent {
            t: t_split,
            unit: win.unit,
            transition,
            zone_update: Some(want_enter),
            fired_rule: None,
        }))
    }

    fn apply_trigger_event<E: ReplayEnvironment>(
        &mut self,
        ev: PendingTriggerEvent,
        env: &mut E,
        replay: &mut ReplayLog,
    ) -> Result<(), CoreError> {
        let host_ev = match ev.transition {
            Some((reason, next_traj, next_header)) => {
                HostEvent::transition_unit_with_reason(ev.t, ev.unit, reason, next_traj, next_header)
            }
            None => HostEvent::kill_unit(ev.t, ev.unit),
        };
        replay.apply_and_record(host_ev, self, env)?;
        if let Some(in_zone) = ev.zone_update {
            self.set_unit_in_zone(ev.unit, in_zone);
        }
        if let Some(r_idx) = ev.fired_rule {
            self.mark_rule_fired(ev.unit, r_idx);
        }
        Ok(())
    }

    fn build_patched_segment(
        &self,
        win: &UnitEvalWindow,
        t_split: SimTime,
        patch: &TriggerPatch,
    ) -> Result<(TrajectoryPrimitive, SegmentHeader), CoreError> {
        let tau_split = t_split - win.seg.t_start;
        let cur_pos = self.eval_segment_position(win.unit, win.tail_seg_id, t_split)?;
        let next_traj = self.build_patched_trajectory(win.unit, &win.seg.trajectory, cur_pos, tau_split, patch)?;
        let next_header = self.build_patched_header(win.unit, win.seg.header, tau_split, patch);
        Ok((next_traj, next_header))
    }

    fn build_patched_trajectory(
        &self,
        unit: UnitId,
        traj: &TrajectoryPrimitive,
        cur_pos: Vec3,
        tau_split: f64,
        patch: &TriggerPatch,
    ) -> Result<TrajectoryPrimitive, CoreError> {
        if let TrajectoryPrimitive::CircularArc {
            center,
            radius: arc_r,
            initial_angle,
            angular_velocity,
            axial_velocity,
        } = *traj
            && patch.acceleration.is_none()
            && patch.set_speed.is_none()
            && patch.turn_yaw_rad.is_none()
            && patch.turn_pitch_rad.is_none()
        {
            let base_w = self
                .trigger_meta(unit)
                .and_then(|meta| meta.base_omega)
                .unwrap_or(angular_velocity);
            let new_omega = if let Some(explicit_w) = patch.angular_velocity_rad {
                explicit_w
            } else if let Some(ang_s) = patch.angular_scale {
                base_w * ang_s
            } else if let Some(spd_s) = patch.speed_scale {
                base_w * spd_s
            } else {
                angular_velocity
            };
            let new_axial = patch
                .speed_scale
                .map_or(axial_velocity, |spd_s| axial_velocity * spd_s);
            let theta_now = initial_angle + angular_velocity * tau_split;
            let new_center = Vec3::new(center.x, center.y + axial_velocity * tau_split, center.z);
            return Ok(TrajectoryPrimitive::circular_arc(
                new_center, arc_r, theta_now, new_omega, new_axial,
            )?);
        }

        let cur_vel = eval_trajectory_velocity(traj, tau_split);
        let cur_speed = (cur_vel.x * cur_vel.x + cur_vel.y * cur_vel.y + cur_vel.z * cur_vel.z).sqrt();
        let meta = self.trigger_meta(unit);
        let base_speed = meta.map_or(cur_speed, |m| m.base_speed);
        let base_dir = meta.map_or(Vec3::new(1.0, 0.0, 0.0), |m| m.base_dir);
        let base_vel = if let Some(explicit_speed) = patch.set_speed {
            if explicit_speed <= 1e-9 {
                Vec3::ZERO
            } else if cur_speed > 1e-9 {
                let s = explicit_speed / cur_speed;
                Vec3::new(cur_vel.x * s, cur_vel.y * s, cur_vel.z * s)
            } else {
                Vec3::new(
                    base_dir.x * explicit_speed,
                    base_dir.y * explicit_speed,
                    base_dir.z * explicit_speed,
                )
            }
        } else if let Some(scale) = patch.speed_scale {
            let target_speed = base_speed * scale;
            if target_speed <= 1e-9 {
                Vec3::ZERO
            } else if cur_speed > 1e-9 {
                let s = target_speed / cur_speed;
                Vec3::new(cur_vel.x * s, cur_vel.y * s, cur_vel.z * s)
            } else {
                Vec3::new(
                    base_dir.x * target_speed,
                    base_dir.y * target_speed,
                    base_dir.z * target_speed,
                )
            }
        } else {
            cur_vel
        };
        let next_vel = if patch.turn_yaw_rad.is_some() || patch.turn_pitch_rad.is_some() {
            rotate_velocity_yaw_pitch(
                base_vel,
                patch.turn_yaw_rad.unwrap_or(0.0),
                patch.turn_pitch_rad.unwrap_or(0.0),
            )
        } else {
            base_vel
        };
        if let Some(acc) = patch.acceleration {
            Ok(TrajectoryPrimitive::constant_acceleration(cur_pos, next_vel, acc)?)
        } else if next_vel == Vec3::ZERO {
            Ok(TrajectoryPrimitive::static_at(cur_pos)?)
        } else {
            Ok(TrajectoryPrimitive::linear(cur_pos, next_vel)?)
        }
    }

    fn build_patched_header(
        &self,
        unit: UnitId,
        header: SegmentHeader,
        tau_split: f64,
        patch: &TriggerPatch,
    ) -> SegmentHeader {
        let mut next_header = advance_header_for_split(header, tau_split);
        match patch.appearance {
            AppearancePatch::Keep => {}
            AppearancePatch::SetColor(rgba) => {
                next_header.appearance.base_color = rgba;
                next_header.appearance.color_cycle = None;
            }
            AppearancePatch::SetCycle(cycle) => {
                next_header.appearance.color_cycle = Some(cycle);
            }
            AppearancePatch::RestoreBase => {
                if let Some(meta) = self.trigger_meta(unit)
                    && let Some(base_app) = self.appearances.get(meta.base_appearance_id)
                {
                    next_header.appearance = *base_app;
                }
            }
        }
        if let Some(em) = patch.emissive {
            next_header.appearance.base_emissive = em;
        }
        if let Some(sc) = patch.scale {
            next_header.appearance.scale.base = sc;
        }
        if let Some(sr) = patch.scale_rate {
            next_header.appearance.scale.rate = sr;
        }
        next_header
    }

    fn resolve_tag_filter(&self, filter: &TagFilter) -> Option<(u64, u64)> {
        let mut inc = 0_u64;
        for tag in &filter.include {
            let bit = *self.tag_bits_registry.get(tag)?;
            inc |= bit;
        }
        let mut exc = 0_u64;
        for tag in &filter.exclude {
            if let Some(&bit) = self.tag_bits_registry.get(tag) {
                exc |= bit;
            }
        }
        Some((inc, exc))
    }

    fn any_matching_shot_within_sq(
        &self,
        filter: &TagFilter,
        self_unit: UnitId,
        pos: Vec3,
        t: SimTime,
        radius_sq: f64,
    ) -> Result<bool, CoreError> {
        for target_name in filter.include.iter().filter_map(|s| s.strip_prefix("shot:")) {
            let Some(units) = self.shot_units_by_name.get(target_name) else {
                continue;
            };
            for &other in units {
                if other == self_unit {
                    continue;
                }
                let Some(other_pos) = self.eval_position_at(other, t)? else {
                    continue;
                };
                let dx = pos.x - other_pos.x;
                let dy = pos.y - other_pos.y;
                let dz = pos.z - other_pos.z;
                if dx * dx + dy * dy + dz * dz <= radius_sq {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn any_matching_entity_within_sq(
        &self,
        inc_mask: u64,
        exc_mask: u64,
        pos: Vec3,
        t: SimTime,
        radius_sq: f64,
    ) -> bool {
        for entries in self.entity_snapshots.values() {
            let idx = entries.partition_point(|(ts, _)| *ts <= t);
            if idx == 0 {
                continue;
            }
            let (ts, snap) = &entries[idx - 1];
            if (snap.tag_bits & inc_mask) != inc_mask || (snap.tag_bits & exc_mask) != 0 {
                continue;
            }
            let dt = (t - *ts).max(0.0);
            let dx = pos.x - (snap.position.x + snap.velocity.x * dt);
            let dy = pos.y - (snap.position.y + snap.velocity.y * dt);
            let dz = pos.z - (snap.position.z + snap.velocity.z * dt);
            if dx * dx + dy * dy + dz * dz <= radius_sq {
                return true;
            }
        }
        false
    }
}

/// Rotates a 3D velocity vector by `yaw_rad` around `+Y` and `pitch_rad` in its vertical plane.
fn rotate_velocity_yaw_pitch(vel: Vec3, yaw_rad: f64, pitch_rad: f64) -> Vec3 {
    let speed = (vel.x * vel.x + vel.y * vel.y + vel.z * vel.z).sqrt();
    if speed <= 1e-12 {
        return Vec3::ZERO;
    }
    let horiz = (vel.x * vel.x + vel.z * vel.z).sqrt();
    let cur_yaw = (-vel.z).atan2(vel.x);
    let cur_pitch = vel.y.atan2(horiz);
    let new_yaw = cur_yaw + yaw_rad;
    let new_pitch = (cur_pitch + pitch_rad).clamp(
        -core::f64::consts::FRAC_PI_2 + 1e-4,
        core::f64::consts::FRAC_PI_2 - 1e-4,
    );
    let (sin_y, cos_y) = new_yaw.sin_cos();
    let (sin_p, cos_p) = new_pitch.sin_cos();
    Vec3::new(speed * cos_p * cos_y, speed * sin_p, -speed * cos_p * sin_y)
}

/// Advances event-baked segment metadata to `tau_split`, carrying forward any active dynamic
/// `scale(tau_split)` and incrementing `trigger_generation`.
#[inline]
fn advance_header_for_split(mut header: SegmentHeader, tau_split: f64) -> SegmentHeader {
    if !header.appearance.scale.is_identity() {
        header.appearance.scale.base = header.appearance.scale.eval(tau_split) as f32;
    }
    header.trigger_generation = header.trigger_generation.saturating_add(1);
    header
}
