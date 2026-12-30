//! Append-only piecewise analytic evaluation, Copy-on-Time-Split, and lifecycle queries.

mod loader;
mod triggers;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_WORLD_ID: AtomicU64 = AtomicU64::new(1);

fn next_world_id() -> u64 {
    NEXT_WORLD_ID.fetch_add(1, Ordering::Relaxed)
}

use kiseki_ir::{TrajectoryPrimitive, TriggerRule, Vec3};

/// Versioned header of a compiled simulation program.
pub use kiseki_ir::ProgramHeader;
pub use loader::{HostBindings, stream_static_kir_segments, stream_static_kir_segments_with_pose};
pub use triggers::eval_trajectory_velocity;

use rayon::prelude::*;

use crate::appearance::{AppearanceState, eval_appearance};
use crate::columns::{
    ChunkEvalContext, ChunkPositionScratch, ColumnChunkRef, ColumnarSample, ColumnarStore,
};
use crate::error::CoreError;
use crate::math::SimTime;
use crate::replay::EntitySnapshot;
use crate::storage::{
    AnchorId, AnchorTable, AppearanceId, AppearanceTable, ColdPayload, ColdSideTable,
    SegmentHeader, SegmentId, SegmentPool, SegmentRecord, UnitId, UnitTable,
};

/// Parameters required to spawn a new analytical simulation unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpawnUnitSpec {
    /// Inclusive birth timestamp.
    pub t_birth: SimTime,
    /// Exclusive natural death timestamp (`f64::INFINITY` for unbounded lifetime).
    pub t_raw_death: SimTime,
    /// Initial closed-form trajectory starting at `t_birth`.
    pub trajectory: TrajectoryPrimitive,
    /// Event-baked segment metadata and appearance program.
    pub header: SegmentHeader,
    /// Optional parent transform anchor.
    pub anchor: Option<AnchorId>,
    /// Collision group bitmask.
    pub collision_group: u32,
    /// Collision interaction filter bitmask.
    pub collision_mask: u32,
    /// Cold host payload stored outside hot arrays.
    pub cold_payload: ColdPayload,
}

/// World-space placement policy when loading a compiled `.kir` spell program.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ProgramOrigin {
    /// Place the spell at the world origin `(0, 0, 0)` with no moving anchor.
    #[default]
    WorldOrigin,
    /// Translate every spawned unit's initial origin by a fixed world-space offset.
    FixedOffset(Vec3),
    /// Translate and rigidly orient the entire cast in world space.
    ///
    /// Local `+X` is forward and `+Y` is up: `pitch_rad` tilts `+X` toward `+Y` around local `+Z`,
    /// then `yaw_rad` rotates around world `+Y`, and finally `origin` translates into world space.
    FixedPose {
        /// World-space cast origin.
        origin: Vec3,
        /// Horizontal yaw angle in radians around world `+Y`.
        yaw_rad: f64,
        /// Vertical elevation pitch angle in radians (`+` pitches upward).
        pitch_rad: f64,
    },
    /// Attach every spawned unit to a live [`AnchorId`] in the world's [`AnchorTable`]
    /// (units move continuously with the anchor after birth, e.g. aura/barrier rings).
    AttachedAnchor(AnchorId),
    /// Sample a live [`AnchorId`] at each unit's `t_birth` and bake that world-space position
    /// into its initial trajectory (units fly independently in world space after birth).
    BirthSampledAnchor(AnchorId),
}

/// Monotonic tail cursor enabling amortized `O(1)` sequential forward segment lookup.
///
/// Automatically falls back to `O(log n)` binary search if queried out of order
/// (for example during time-reversal queries).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SequentialCursor {
    last_time: Option<SimTime>,
    local_index: usize,
}

impl SequentialCursor {
    /// Creates a fresh sequential lookup cursor.
    pub const fn new() -> Self {
        Self {
            last_time: None,
            local_index: 0,
        }
    }
}

/// Hot-path evaluated position and active segment handle for a single alive unit at a query timestamp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActiveUnitSample<'a> {
    /// Alive unit handle.
    pub unit_id: UnitId,
    /// Located active segment handle.
    pub segment_id: SegmentId,
    /// Direct reference to the immutable segment record in [`SegmentPool`].
    pub segment: &'a SegmentRecord,
    /// Evaluated world-space `f64` position at the query timestamp.
    pub world_position: Vec3,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct UnitTriggerMeta {
    pub(crate) program_id: u32,
    pub(crate) base_appearance_id: AppearanceId,
    pub(crate) base_speed: f64,
    pub(crate) base_dir: Vec3,
    pub(crate) base_omega: Option<f64>,
}

/// Core analytical simulation world owning hot SoA control tables, append-only segments,
/// bounded anchors, and isolated cold side-tables.
#[derive(Clone, Debug)]
pub struct SimulationWorld {
    world_id: u64,
    mutation_gen: u64,
    units: UnitTable,
    segments: SegmentPool,
    anchors: AnchorTable,
    appearances: AppearanceTable,
    columns: ColumnarStore,
    fallback_units: Vec<UnitId>,
    has_kills: bool,
    has_splits: bool,
    cold: ColdSideTable,
    pose: kiseki_ir::PoseMode,
    shot_names: Vec<String>,
    shot_units_by_name: HashMap<String, Vec<UnitId>>,
    entity_snapshots: HashMap<String, Vec<(SimTime, EntitySnapshot)>>,
    tag_bits_registry: HashMap<String, u64>,
    /// Shared immutable trigger rule programs referenced by `UnitTriggerMeta::program_id`.
    trigger_programs: Vec<Vec<TriggerRule>>,
    /// Sorted list of units carrying declarative triggers (avoids per-call HashMap scan + sort).
    trigger_units: Vec<UnitId>,
    /// Sparse `UnitId` -> dense trigger slot index (`u32::MAX` = no triggers; 4 B/slot worst-case).
    unit_trigger_slot: Vec<u32>,
    /// Dense per-triggered-unit metadata aligned 1:1 with `trigger_units`.
    unit_trigger_meta: Vec<UnitTriggerMeta>,
    /// Dense 1-bit-per-triggered-unit proximity zone bitset indexed by dense trigger slot.
    unit_in_zone_mask: Vec<u64>,
    /// Dense 64-bit-per-triggered-unit fired-rule bitset indexed by dense trigger slot.
    fired_rules_mask: Vec<u64>,
    fired_rules_overflow: HashSet<(UnitId, usize)>,
    /// Per-trigger-slot watermark `(tail_seg_id, last_probed_t)` so `eval_proximity` advances
    /// incrementally (`O(T)`) across frames instead of re-scanning from `seg.t_start` (`O(T^2)`).
    proximity_checked: Vec<(SegmentId, SimTime)>,
}

impl Default for SimulationWorld {
    fn default() -> Self {
        Self {
            world_id: next_world_id(),
            mutation_gen: 0,
            units: UnitTable::default(),
            segments: SegmentPool::default(),
            anchors: AnchorTable::default(),
            appearances: AppearanceTable::default(),
            columns: ColumnarStore::default(),
            fallback_units: Vec::new(),
            has_kills: false,
            has_splits: false,
            cold: ColdSideTable::default(),
            pose: kiseki_ir::PoseMode::default(),
            shot_names: Vec::new(),
            shot_units_by_name: HashMap::new(),
            entity_snapshots: HashMap::new(),
            tag_bits_registry: HashMap::new(),
            trigger_programs: Vec::new(),
            trigger_units: Vec::new(),
            unit_trigger_slot: Vec::new(),
            unit_trigger_meta: Vec::new(),
            unit_in_zone_mask: Vec::new(),
            fired_rules_mask: Vec::new(),
            fired_rules_overflow: HashSet::new(),
            proximity_checked: Vec::new(),
        }
    }
}

impl SimulationWorld {
    /// Creates an empty simulation world.
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub(crate) fn trigger_slot(&self, unit: UnitId) -> Option<usize> {
        let &slot = self.unit_trigger_slot.get(unit.0 as usize)?;
        if slot == u32::MAX {
            None
        } else {
            Some(slot as usize)
        }
    }

    #[inline]
    pub(crate) fn trigger_meta(&self, unit: UnitId) -> Option<UnitTriggerMeta> {
        let slot = self.trigger_slot(unit)?;
        self.unit_trigger_meta.get(slot).copied()
    }

    #[inline]
    pub(crate) fn world_id(&self) -> u64 {
        self.world_id
    }

    #[inline]
    pub(crate) fn mutation_gen(&self) -> u64 {
        self.mutation_gen
    }

    /// Returns read-only access to the hot SoA unit control table.
    pub fn units(&self) -> &UnitTable {
        &self.units
    }

    /// Returns read-only access to the append-only segment pool (anchored and split units).
    pub fn segments(&self) -> &SegmentPool {
        &self.segments
    }

    /// Resolves any [`SegmentId`] (whether pool-backed or columnar-backed) into its immutable
    /// [`SegmentRecord`] in `O(1)` time.
    #[inline]
    pub fn segment_record(&self, segment_id: SegmentId) -> Option<SegmentRecord> {
        if segment_id.is_columnar() {
            self.columns.reconstruct_record(segment_id, &self.appearances)
        } else {
            self.segments.get(segment_id).copied()
        }
    }

    /// Returns the active [`kiseki_ir::PoseMode`] governing oriented anchor filtering.
    #[inline]
    pub fn pose(&self) -> kiseki_ir::PoseMode {
        self.pose
    }

    /// Returns read-only access to the anchor table.
    pub fn anchors(&self) -> &AnchorTable {
        &self.anchors
    }

    /// Returns read-only access to the deduplicated appearance program table.
    pub fn appearances(&self) -> &AppearanceTable {
        &self.appearances
    }

    /// Returns read-only access to the append-only archetype columnar store.
    pub fn columns(&self) -> &ColumnarStore {
        &self.columns
    }

    /// Returns the list of anchored or multi-segment units evaluated via the fallback path.
    pub fn fallback_units(&self) -> &[UnitId] {
        &self.fallback_units
    }

    /// Returns `true` if any unit in this world has a recorded `t_kill` event.
    pub const fn has_kills(&self) -> bool {
        self.has_kills
    }

    /// Returns `true` if any unit in this world has undergone Copy-on-Time-Split.
    pub const fn has_splits(&self) -> bool {
        self.has_splits
    }

    /// Returns read-only access to the isolated cold side-table.
    pub fn cold(&self) -> &ColdSideTable {
        &self.cold
    }

    /// Registers an immutable transform anchor, enforcing `MAX_ANCHOR_DEPTH`.
    pub fn add_anchor(
        &mut self,
        parent: Option<AnchorId>,
        t_origin: SimTime,
        trajectory: TrajectoryPrimitive,
    ) -> Result<AnchorId, CoreError> {
        self.anchors.insert(parent, t_origin, trajectory)
    }

    /// Ensures `anchor` slot exists in the world's [`AnchorTable`] (padding with static zero
    /// anchors if needed).
    pub fn ensure_anchor_slot(&mut self, anchor: AnchorId) -> Result<(), CoreError> {
        self.anchors.ensure_slot(anchor)
    }

    /// Updates a host-driven dynamic anchor's origin timestamp and closed-form trajectory.
    pub fn update_anchor(
        &mut self,
        anchor: AnchorId,
        t_origin: SimTime,
        trajectory: TrajectoryPrimitive,
    ) -> Result<(), CoreError> {
        self.anchors.update_trajectory(anchor, t_origin, trajectory)?;
        self.mutation_gen = self.mutation_gen.wrapping_add(1);
        Ok(())
    }

    /// Updates a host-driven dynamic anchor's position trajectory and live orientation `(yaw_rad, pitch_rad)`.
    pub fn update_anchor_pose(
        &mut self,
        anchor: AnchorId,
        t_origin: SimTime,
        trajectory: TrajectoryPrimitive,
        yaw_rad: f64,
        pitch_rad: f64,
    ) -> Result<(), CoreError> {
        self.anchors
            .update_pose(anchor, t_origin, trajectory, yaw_rad, pitch_rad)?;
        self.mutation_gen = self.mutation_gen.wrapping_add(1);
        Ok(())
    }

    /// Spawns a unit with an initial immutable trajectory segment.
    pub fn spawn_unit(&mut self, spec: SpawnUnitSpec) -> Result<UnitId, CoreError> {
        if !spec.t_birth.is_finite() {
            return Err(CoreError::NonFiniteTime {
                time: spec.t_birth,
                context: "SimulationWorld::spawn_unit(t_birth)",
            });
        }
        if spec.t_raw_death.is_nan() || spec.t_raw_death < spec.t_birth {
            return Err(CoreError::InvalidLifecycle {
                t_birth: spec.t_birth,
                t_raw_death: spec.t_raw_death,
            });
        }
        if let Some(anchor_id) = spec.anchor {
            let _depth = self.anchors.depth(anchor_id)?;
        }

        let appearance_id = self.appearances.intern(spec.header.appearance);
        let unit_id = UnitId(self.units.len() as u32);

        // Store unanchored single-segment units exclusively in `ColumnarStore` to eliminate
        // duplicate `SegmentPool` memory (~224 MB saved at 1M units). Anchored units go into
        // `SegmentPool` + `fallback_units`.
        let seg_id = if spec.anchor.is_none() {
            self.columns.push_unanchored(
                unit_id,
                spec.t_birth,
                spec.t_raw_death,
                spec.trajectory,
                &spec.header,
                appearance_id,
            )
        } else {
            let id = self.segments.push(SegmentRecord {
                t_start: spec.t_birth,
                t_end: spec.t_raw_death,
                trajectory: spec.trajectory,
                header: spec.header,
            });
            self.fallback_units.push(unit_id);
            id
        };

        self.units.t_birth.push(spec.t_birth);
        self.units.t_raw_death.push(spec.t_raw_death);
        self.units.t_kill.push(f64::INFINITY);
        self.units.seg_offset.push(seg_id.0);
        self.units.seg_count.push(1);
        self.units.anchor.push(spec.anchor);
        self.units.collision_group.push(spec.collision_group);
        self.units.collision_mask.push(spec.collision_mask);
        self.units.hit_policy.push(kiseki_ir::HitPolicy::Despawn);
        self.units.wall_policy.push(kiseki_ir::WallPolicy::Pass);
        self.cold.push(spec.cold_payload);
        self.mutation_gen = self.mutation_gen.wrapping_add(1);

        Ok(unit_id)
    }

    /// Writes a discrete kill event timestamp (`t_kill`) into control metadata.
    ///
    /// Existing trajectory history remains immutable; queries before `t_kill` are unaffected.
    pub fn kill_unit(&mut self, unit: UnitId, t_kill: SimTime) -> Result<(), CoreError> {
        if !t_kill.is_finite() {
            return Err(CoreError::NonFiniteTime {
                time: t_kill,
                context: "SimulationWorld::kill_unit",
            });
        }
        let idx = self.units.index(unit)?;
        self.units.t_kill[idx] = self.units.t_kill[idx].min(t_kill);
        self.has_kills = true;
        self.mutation_gen = self.mutation_gen.wrapping_add(1);
        Ok(())
    }

    /// Transitions `unit` onto a new immutable trajectory/appearance segment at `t_transition`
    /// via Copy-on-Time-Split: truncates the unit's active tail interval without mutating existing
    /// pool records, appends the new segment starting at `t_transition`, and updates `(seg_offset, seg_count)`.
    pub fn transition_unit(
        &mut self,
        unit: UnitId,
        t_transition: SimTime,
        next_trajectory: TrajectoryPrimitive,
        next_header: SegmentHeader,
    ) -> Result<SegmentId, CoreError> {
        if !t_transition.is_finite() {
            return Err(CoreError::NonFiniteTime {
                time: t_transition,
                context: "SimulationWorld::transition_unit",
            });
        }
        let idx = self.units.index(unit)?;
        let offset = self.units.seg_offset[idx];
        let count = self.units.seg_count[idx];
        if count == 0 {
            return Err(CoreError::EmptySegmentSlice(unit));
        }

        let (new_offset, new_count) = if count == 1 && SegmentId(offset).is_columnar() {
            // Fast path: zero heap allocation for the common first split of a columnar unit.
            let mut rec = self
                .columns
                .reconstruct_record(SegmentId(offset), &self.appearances)
                .ok_or(CoreError::EmptySegmentSlice(unit))?;
            if t_transition <= rec.t_start || t_transition >= rec.t_end {
                return Err(CoreError::InvalidSplitTime {
                    unit,
                    t_split: t_transition,
                    seg_start: rec.t_start,
                    seg_end: rec.t_end,
                });
            }
            let _appearance_id = self.appearances.intern(next_header.appearance);
            let original_end = rec.t_end;
            rec.t_end = t_transition;
            let next_rec = SegmentRecord {
                t_start: t_transition,
                t_end: original_end,
                trajectory: next_trajectory,
                header: next_header,
            };
            self.segments.extend_slice(&[rec, next_rec])
        } else {
            let slice = self.segments.slice(offset, count);
            let tail = slice[slice.len() - 1];
            if t_transition <= tail.t_start || t_transition >= tail.t_end {
                return Err(CoreError::InvalidSplitTime {
                    unit,
                    t_split: t_transition,
                    seg_start: tail.t_start,
                    seg_end: tail.t_end,
                });
            }
            let _appearance_id = self.appearances.intern(next_header.appearance);
            // Copy-on-Time-Split: never mutate existing SegmentPool entries in place.
            let mut updated = Vec::with_capacity(slice.len() + 1);
            updated.extend_from_slice(slice);
            let last_idx = updated.len() - 1;
            let original_end = updated[last_idx].t_end;
            updated[last_idx].t_end = t_transition;
            updated.push(SegmentRecord {
                t_start: t_transition,
                t_end: original_end,
                trajectory: next_trajectory,
                header: next_header,
            });
            self.segments.extend_slice(&updated)
        };

        self.units.seg_offset[idx] = new_offset;
        self.units.seg_count[idx] = new_count;
        self.has_splits = true;
        self.mutation_gen = self.mutation_gen.wrapping_add(1);
        if count == 1 && self.units.anchor[idx].is_none() {
            self.fallback_units.push(unit);
        }

        Ok(SegmentId(new_offset + new_count - 1))
    }

    /// Returns `true` if `unit` is alive at continuous timestamp `t`.
    ///
    /// Liveness contract (Phase 2, pre-`t_wall`): `t_birth <= t < min(t_raw_death, t_kill)`.
    pub fn is_alive(&self, unit: UnitId, t: SimTime) -> Result<bool, CoreError> {
        if !t.is_finite() {
            return Err(CoreError::NonFiniteTime {
                time: t,
                context: "SimulationWorld::is_alive",
            });
        }
        let idx = self.units.index(unit)?;
        let death = self.units.t_raw_death[idx].min(self.units.t_kill[idx]);
        Ok(t >= self.units.t_birth[idx] && t < death)
    }

    /// Locates the active segment for `unit` at arbitrary timestamp `t` in `O(log n)` time.
    ///
    /// Returns `Ok(None)` if `unit` is not alive at `t`.
    pub fn locate_segment_random(
        &self,
        unit: UnitId,
        t: SimTime,
    ) -> Result<Option<SegmentId>, CoreError> {
        if !self.is_alive(unit, t)? {
            return Ok(None);
        }
        let idx = self.units.index(unit)?;
        let offset = self.units.seg_offset[idx];
        let count = self.units.seg_count[idx];
        if count == 1 && SegmentId(offset).is_columnar() {
            return Ok(Some(SegmentId(offset)));
        }
        let slice = self.segments.slice(offset, count);
        let pos = slice.partition_point(|seg| seg.t_start <= t);
        if pos == 0 {
            return Ok(None);
        }
        let local_idx = pos - 1;
        let seg = &slice[local_idx];
        if t < seg.t_end {
            Ok(Some(SegmentId(offset + local_idx as u32)))
        } else {
            Ok(None)
        }
    }

    /// Locates the active segment for `unit` at timestamp `t` in amortized `O(1)` time
    /// for monotonically non-decreasing timestamps, falling back to `O(log n)` on rewind.
    pub fn locate_segment_sequential(
        &self,
        unit: UnitId,
        t: SimTime,
        cursor: &mut SequentialCursor,
    ) -> Result<Option<SegmentId>, CoreError> {
        if !self.is_alive(unit, t)? {
            return Ok(None);
        }
        let idx = self.units.index(unit)?;
        let offset = self.units.seg_offset[idx];
        let count = self.units.seg_count[idx];
        if count == 1 && SegmentId(offset).is_columnar() {
            cursor.last_time = Some(t);
            cursor.local_index = 0;
            return Ok(Some(SegmentId(offset)));
        }
        let slice = self.segments.slice(offset, count);
        if slice.is_empty() {
            return Ok(None);
        }

        let monotonic = cursor.last_time.is_some_and(|prev| t >= prev);
        let local_idx = if monotonic && cursor.local_index < slice.len() {
            let mut i = cursor.local_index;
            while i + 1 < slice.len() && slice[i + 1].t_start <= t {
                i += 1;
            }
            i
        } else {
            let pos = slice.partition_point(|seg| seg.t_start <= t);
            if pos == 0 {
                return Ok(None);
            }
            pos - 1
        };

        cursor.last_time = Some(t);
        cursor.local_index = local_idx;

        let seg = &slice[local_idx];
        if t < seg.t_end {
            Ok(Some(SegmentId(offset + local_idx as u32)))
        } else {
            Ok(None)
        }
    }

    /// Evaluates a located segment's world-space position in `O(1)` time (plus `O(depth)` anchor).
    pub fn eval_segment_position(
        &self,
        unit: UnitId,
        segment_id: SegmentId,
        t: SimTime,
    ) -> Result<Vec3, CoreError> {
        if !t.is_finite() {
            return Err(CoreError::NonFiniteTime {
                time: t,
                context: "SimulationWorld::eval_segment_position",
            });
        }
        let idx = self.units.index(unit)?;
        let seg = self
            .segment_record(segment_id)
            .ok_or(CoreError::EmptySegmentSlice(unit))?;
        let local_pos = seg.trajectory.eval(t - seg.t_start)?;
        match self.units.anchor[idx] {
            None => Ok(local_pos),
            Some(anchor_id) => self
                .anchors
                .apply_anchor_point(anchor_id, t, local_pos, self.pose),
        }
    }

    /// Evaluates a unit's world-space position at arbitrary timestamp `t` (`O(log n)` locate + `O(1)` eval).
    pub fn eval_position_at(&self, unit: UnitId, t: SimTime) -> Result<Option<Vec3>, CoreError> {
        match self.locate_segment_random(unit, t)? {
            None => Ok(None),
            Some(seg_id) => Ok(Some(self.eval_segment_position(unit, seg_id, t)?)),
        }
    }

    /// Evaluates a unit's analytical world-space velocity at timestamp `t` (`O(log n)` locate + `O(1)` eval).
    pub fn eval_velocity_at(&self, unit: UnitId, t: SimTime) -> Result<Option<Vec3>, CoreError> {
        let Some(seg_id) = self.locate_segment_random(unit, t)? else {
            return Ok(None);
        };
        let idx = self.units.index(unit)?;
        let seg = self
            .segment_record(seg_id)
            .ok_or(CoreError::EmptySegmentSlice(unit))?;
        let local_vel = eval_trajectory_velocity(&seg.trajectory, t - seg.t_start);
        match self.units.anchor[idx] {
            None => Ok(Some(local_vel)),
            Some(anchor_id) => {
                let rot_vel = self
                    .anchors
                    .apply_anchor_direction(anchor_id, local_vel, self.pose)?;
                let anchor_vel = self.anchors.eval_world_velocity(anchor_id, t)?;
                Ok(Some(rot_vel + anchor_vel))
            }
        }
    }

    /// Evaluates the conservative world-space swept AABB of `seg` over `global_window`,
    /// unifying dynamic `scale` upper bounds and live anchor translation/orientation padding.
    pub fn eval_segment_swept_aabb(
        &self,
        unit: UnitId,
        seg: &SegmentRecord,
        global_window: kiseki_ir::TimeInterval,
    ) -> Result<kiseki_ir::Aabb3, CoreError> {
        let local_window = kiseki_ir::TimeInterval::new(
            (global_window.start() - seg.t_start).max(0.0),
            (global_window.end() - seg.t_start).max(0.0),
        )?;
        let max_radius = seg.max_radius_over(local_window);
        let swept = seg.trajectory.swept_aabb(local_window, max_radius)?;
        let idx = self.units.index(unit)?;
        let Some(anchor_id) = self.units.anchor[idx] else {
            return Ok(swept);
        };
        let off0 = self.anchors.eval_world_offset(anchor_id, global_window.start())?;
        let off1 = self.anchors.eval_world_offset(anchor_id, global_window.end())?;
        let min_off = off0.min_components(off1);
        let max_off = off0.max_components(off1);
        if self.anchors.eval_world_orientation(anchor_id)?.is_some() {
            let smin = swept.min();
            let smax = swept.max();
            let r0 = (smin.x * smin.x + smin.y * smin.y + smin.z * smin.z).sqrt();
            let r1 = (smax.x * smax.x + smax.y * smax.y + smax.z * smax.z).sqrt();
            let reach = r0.max(r1) + max_radius;
            let pad = Vec3::new(reach, reach, reach);
            Ok(kiseki_ir::Aabb3::new(min_off - pad, max_off + pad)?)
        } else {
            Ok(kiseki_ir::Aabb3::new(swept.min() + min_off, swept.max() + max_off)?)
        }
    }

    /// Evaluates the world-space `shape_extent` (`[half_axis.xyz, tube_radius]` for capsules,
    /// or normalized `[vel_dir.xyz, 0.0]` for directional point meshes), applying oriented
    /// anchor rotation when attached.
    pub fn eval_segment_extent(
        &self,
        unit: UnitId,
        seg: &SegmentRecord,
        dt: SimTime,
        mut extent: [f32; 4],
    ) -> [f32; 4] {
        let unit_anchor = self.units.anchor.get(unit.0 as usize).copied().flatten();
        if extent[3] > 0.0 {
            if let Some(aid) = unit_anchor
                && let Ok(rot) = self.anchors.apply_anchor_direction(
                    aid,
                    Vec3::new(
                        f64::from(extent[0]),
                        f64::from(extent[1]),
                        f64::from(extent[2]),
                    ),
                    self.pose,
                )
            {
                extent[0] = rot.x as f32;
                extent[1] = rot.y as f32;
                extent[2] = rot.z as f32;
            }
        } else {
            let mut raw_vel = eval_trajectory_velocity(&seg.trajectory, dt);
            let mut raw_len_sq =
                raw_vel.x * raw_vel.x + raw_vel.y * raw_vel.y + raw_vel.z * raw_vel.z;
            // When a bullet is frozen in place (e.g. `speed_scale: 0.0` during Sakuya's time stop),
            // preserve its last non-zero flight tangent from earlier segments (or birth direction)
            // instead of collapsing to `(0, 0, 0)` and snapping horizontally to `+Z`.
            if raw_len_sq <= 1e-12
                && let Ok(idx) = self.units.index(unit)
            {
                let offset = self.units.seg_offset[idx];
                let count = self.units.seg_count[idx];
                if count > 1 {
                    for s_idx in (0..count).rev() {
                        if let Some(prev) = self.segment_record(SegmentId(offset + s_idx)) {
                            let prev_dt = (prev.t_end - prev.t_start).max(0.0);
                            let pv = eval_trajectory_velocity(&prev.trajectory, prev_dt);
                            let pl_sq = pv.x * pv.x + pv.y * pv.y + pv.z * pv.z;
                            if pl_sq > 1e-12 {
                                raw_vel = pv;
                                raw_len_sq = pl_sq;
                                break;
                            }
                        }
                    }
                }
                if raw_len_sq <= 1e-12
                    && let Some(meta) = self.trigger_meta(unit)
                {
                    raw_vel = meta.base_dir;
                }
            }
            let vel = match unit_anchor {
                Some(aid) => self
                    .anchors
                    .apply_anchor_direction(aid, raw_vel, self.pose)
                    .unwrap_or(raw_vel),
                None => raw_vel,
            };
            let len = (vel.x * vel.x + vel.y * vel.y + vel.z * vel.z).sqrt();
            if len > 1e-6 {
                extent = [
                    (vel.x / len) as f32,
                    (vel.y / len) as f32,
                    (vel.z / len) as f32,
                    0.0,
                ];
            }
        }
        extent
    }

    /// Returns the source `.dmk` `shot <name>` for `unit` from the cold side-table (`""` if unnamed).
    #[inline]
    pub fn unit_shot_name(&self, unit: UnitId) -> &str {
        let Some(payload) = self.cold.get(unit) else {
            return "";
        };
        let slot = payload.slots[0] as usize;
        if slot == 0 {
            return "";
        }
        self.shot_names
            .get(slot - 1)
            .map(String::as_str)
            .unwrap_or("")
    }

    /// Evaluates a located segment's pure-data [`AppearanceState`] in `O(1)` time.
    pub fn eval_segment_appearance(
        &self,
        unit: UnitId,
        segment_id: SegmentId,
        t: SimTime,
    ) -> Result<AppearanceState, CoreError> {
        if !t.is_finite() {
            return Err(CoreError::NonFiniteTime {
                time: t,
                context: "SimulationWorld::eval_segment_appearance",
            });
        }
        let _idx = self.units.index(unit)?;
        let seg = self
            .segment_record(segment_id)
            .ok_or(CoreError::EmptySegmentSlice(unit))?;
        Ok(eval_appearance(&seg, t - seg.t_start))
    }

    /// Iterates all alive units at `t` directly over contiguous hot SoA control slices
    /// (never touching [`ColdSideTable`]), invoking `visitor` with each unit's active
    /// segment reference and evaluated `f64` world-space position.
    pub fn for_each_alive_position<F>(&self, t: SimTime, mut visitor: F) -> Result<(), CoreError>
    where
        F: FnMut(ActiveUnitSample<'_>),
    {
        if !t.is_finite() {
            return Err(CoreError::NonFiniteTime {
                time: t,
                context: "SimulationWorld::for_each_alive_position",
            });
        }

        let t_birth = &self.units.t_birth;
        let t_raw_death = &self.units.t_raw_death;
        let t_kill = &self.units.t_kill;
        let seg_offset = &self.units.seg_offset;
        let seg_count = &self.units.seg_count;
        let anchors = &self.units.anchor;
        let count_units = t_birth.len();

        for i in 0..count_units {
            if t < t_birth[i] || t >= t_raw_death[i].min(t_kill[i]) {
                continue;
            }
            let offset = seg_offset[i];
            let count = seg_count[i];
            if count == 0 {
                continue;
            }
            if count == 1 && SegmentId(offset).is_columnar() {
                let seg_id = SegmentId(offset);
                let Some(seg) = self.columns.reconstruct_record(seg_id, &self.appearances) else {
                    continue;
                };
                if t < seg.t_start || t >= seg.t_end {
                    continue;
                }
                let world_position = seg.trajectory.eval(t - seg.t_start)?;
                visitor(ActiveUnitSample {
                    unit_id: UnitId(i as u32),
                    segment_id: seg_id,
                    segment: &seg,
                    world_position,
                });
                continue;
            }
            let slice = self.segments.slice(offset, count);
            let local_idx = if count == 1 {
                0
            } else {
                let pos = slice.partition_point(|seg| seg.t_start <= t);
                if pos == 0 {
                    continue;
                }
                pos - 1
            };
            let seg = &slice[local_idx];
            if t < seg.t_start || t >= seg.t_end {
                continue;
            }

            let local_pos = seg.trajectory.eval(t - seg.t_start)?;
            let world_position = match anchors[i] {
                None => local_pos,
                Some(anchor_id) => self
                    .anchors
                    .apply_anchor_point(anchor_id, t, local_pos, self.pose)?,
            };

            visitor(ActiveUnitSample {
                unit_id: UnitId(i as u32),
                segment_id: SegmentId(offset + local_idx as u32),
                segment: seg,
                world_position,
            });
        }

        Ok(())
    }

    /// Evaluates all alive unit positions at `t` into a caller-owned output buffer `out`,
    /// reusing its allocation across frames and never touching [`ColdSideTable`].
    pub fn eval_alive_positions_into(
        &self,
        t: SimTime,
        out: &mut Vec<(UnitId, Vec3)>,
    ) -> Result<(), CoreError> {
        out.clear();
        self.for_each_alive_position(t, |sample| {
            out.push((sample.unit_id, sample.world_position));
        })
    }

    /// Builds a validated [`ChunkEvalContext`] for scanning columnar chunks at `t`.
    pub fn chunk_eval_context(&self, t: SimTime) -> Result<ChunkEvalContext<'_>, CoreError> {
        if !t.is_finite() {
            return Err(CoreError::NonFiniteTime {
                time: t,
                context: "SimulationWorld::chunk_eval_context",
            });
        }
        Ok(ChunkEvalContext {
            timestamp: t,
            t_kill: &self.units.t_kill,
            seg_count: &self.units.seg_count,
            has_kills: self.has_kills,
            has_splits: self.has_splits,
        })
    }

    /// Evaluates all archetype columnar chunks in parallel via `rayon`, reusing one
    /// [`ChunkPositionScratch`] per worker thread and returning per-chunk results in
    /// deterministic chunk order.
    pub fn par_map_chunks<T, F>(&self, t: SimTime, map_chunk: F) -> Result<Vec<T>, CoreError>
    where
        T: Send,
        F: Fn(ColumnChunkRef<'_>, ChunkEvalContext<'_>, &mut ChunkPositionScratch) -> T + Sync,
    {
        let ctx = self.chunk_eval_context(t)?;
        let chunks = self.columns.all_chunks();
        let results = chunks
            .par_iter()
            .map_init(ChunkPositionScratch::new, |scratch, &chunk| {
                map_chunk(chunk, ctx, scratch)
            })
            .collect();
        Ok(results)
    }

    /// Evaluates all alive units at `t` using archetype columnar chunks (SIMD-friendly
    /// contiguous `f64` columns) plus the exact fallback list for anchored and split units.
    pub fn for_each_alive_columnar<F>(&self, t: SimTime, mut visitor: F) -> Result<(), CoreError>
    where
        F: FnMut(ColumnarSample),
    {
        let ctx = self.chunk_eval_context(t)?;
        let mut scratch = ChunkPositionScratch::new();
        for chunk in self.columns.all_chunks() {
            chunk.for_each_alive(ctx, &mut scratch, &mut visitor);
        }

        self.for_each_alive_fallback(t, visitor)
    }

    /// Evaluates only the anchored and multi-segment fallback units at `t`.
    pub fn for_each_alive_fallback<F>(&self, t: SimTime, mut visitor: F) -> Result<(), CoreError>
    where
        F: FnMut(ColumnarSample),
    {
        if self.fallback_units.is_empty() {
            return Ok(());
        }
        if !t.is_finite() {
            return Err(CoreError::NonFiniteTime {
                time: t,
                context: "SimulationWorld::for_each_alive_fallback",
            });
        }

        for &unit_id in &self.fallback_units {
            let Some(seg_id) = self.locate_segment_random(unit_id, t)? else {
                continue;
            };
            let Some(seg) = self.segments.get(seg_id) else {
                continue;
            };
            let world_position = self.eval_segment_position(unit_id, seg_id, t)?;
            // Look up the interned AppearanceId via AppearanceTable (always present since
            // spawn_unit/split_unit intern every segment's appearance).
            let appearance_id = self
                .appearances
                .get(crate::storage::AppearanceId(0))
                .and_then(|_| {
                    // Fallback units are rare; find exact matching interned ID.
                    (0..self.appearances.len() as u32)
                        .map(crate::storage::AppearanceId)
                        .find(|&id| self.appearances.get(id) == Some(&seg.header.appearance))
                })
                .unwrap_or(crate::storage::AppearanceId(0));

            visitor(ColumnarSample {
                unit_id,
                world_position,
                bounding_radius: seg.header.bounding_radius,
                appearance_id,
                bounce_count: seg.header.bounce_count,
                trigger_generation: seg.header.trigger_generation,
                t_start: seg.t_start,
            });
        }

        Ok(())
    }

    /// Registers or returns the 64-bit mask for a logical entity tag name.
    pub fn tag_bit(&mut self, tag: &str) -> u64 {
        if let Some(&bit) = self.tag_bits_registry.get(tag) {
            return bit;
        }
        let next_shift = self.tag_bits_registry.len().min(63);
        let bit = 1_u64 << next_shift;
        self.tag_bits_registry.insert(tag.to_owned(), bit);
        bit
    }

    /// Records a timestamped external host [`EntitySnapshot`] in append-only chronological order.
    pub fn record_entity_snapshot(
        &mut self,
        t: SimTime,
        mut snapshot: EntitySnapshot,
    ) -> Result<(), CoreError> {
        if !t.is_finite() {
            return Err(CoreError::NonFiniteTime {
                time: t,
                context: "SimulationWorld::record_entity_snapshot",
            });
        }
        // Rewind any proximity watermark beyond `t` so newly arrived entity poses at `t` are re-probed.
        for &mut (_, ref mut checked_t) in &mut self.proximity_checked {
            if *checked_t > t {
                *checked_t = t;
            }
        }
        if !snapshot.tag.is_empty() {
            let auto_bit = self.tag_bit(&snapshot.tag);
            snapshot.tag_bits |= auto_bit;
        }
        let entries = self
            .entity_snapshots
            .entry(snapshot.tag.clone())
            .or_default();
        if let Some(&(prev_t, _)) = entries.last()
            && t < prev_t
        {
            return Err(CoreError::NonMonotonicEventTime {
                prev: prev_t,
                current: t,
            });
        }
        entries.push((t, snapshot));
        Ok(())
    }

    /// Returns the most recent [`EntitySnapshot`] for `tag` at or before `t` in `O(log n)` time.
    pub fn entity_snapshot_at(&self, tag: &str, t: SimTime) -> Option<&EntitySnapshot> {
        let entries = self.entity_snapshots.get(tag)?;
        let pos = entries.partition_point(|(ts, _)| *ts <= t);
        if pos == 0 {
            None
        } else {
            Some(&entries[pos - 1].1)
        }
    }

    /// Returns the [`EntitySnapshot`] for `tag` in the latest sample batch at or before `t`
    /// that is closest to `origin` (deterministic tie-break by `id`).
    pub fn nearest_entity_snapshot_at(
        &self,
        tag: &str,
        origin: Vec3,
        t: SimTime,
    ) -> Option<&EntitySnapshot> {
        let entries = self.entity_snapshots.get(tag)?;
        let pos = entries.partition_point(|(ts, _)| *ts <= t);
        if pos == 0 {
            return None;
        }
        let latest_t = entries[pos - 1].0;
        let mut best: Option<(&EntitySnapshot, f64)> = None;
        for (ts, snap) in entries[..pos].iter().rev() {
            if (latest_t - *ts) > 1e-9 {
                break;
            }
            let d = snap.position - origin;
            let dist_sq = d.x * d.x + d.y * d.y + d.z * d.z;
            if best.is_none_or(|(b, b_sq)| dist_sq < b_sq || (dist_sq == b_sq && snap.id < b.id)) {
                best = Some((snap, dist_sq));
            }
        }
        best.map(|(s, _)| s)
    }

    /// Returns `true` if any unit in this world has declarative trigger rules.
    pub fn has_triggers(&self) -> bool {
        !self.trigger_units.is_empty()
    }

    /// Returns the declarative [`TriggerRule`] slice attached to `unit`, if any.
    pub fn unit_triggers(&self, unit: UnitId) -> &[TriggerRule] {
        let Some(meta) = self.trigger_meta(unit) else {
            return &[];
        };
        self.trigger_programs
            .get(meta.program_id as usize)
            .map_or(&[], Vec::as_slice)
    }

    /// Returns the [`SegmentHeader`] of `unit`'s current tail segment.
    pub fn tail_segment_header(&self, unit: UnitId) -> Result<SegmentHeader, CoreError> {
        let idx = self.units.index(unit)?;
        let count = self.units.seg_count[idx];
        let seg_id = SegmentId(self.units.seg_offset[idx].wrapping_add(count.saturating_sub(1)));
        let rec = self
            .segment_record(seg_id)
            .ok_or(CoreError::UnknownUnit(unit))?;
        Ok(rec.header)
    }
}


