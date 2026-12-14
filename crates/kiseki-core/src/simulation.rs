//! Append-only piecewise analytic evaluation, Copy-on-Time-Split, and lifecycle queries.

use std::collections::{HashMap, HashSet};

use kiseki_ir::{
    AppearancePatch, AttachMode, BindingKind, BindingManifest, CURRENT_SCHEMA_VERSION, KirProgram,
    LifecycleAction, ProximityKind, SdfNode, SdfPrimitive, TagFilter, TrajectoryPrimitive,
    TriggerRule, Vec3,
};

/// Versioned header of a compiled simulation program.
pub use kiseki_ir::ProgramHeader;

use rayon::prelude::*;

use crate::appearance::{AppearanceProgram, AppearanceState, eval_appearance};
use crate::collision::{AdvancementConfig, WallBarrier};
use crate::columns::{ChunkEvalContext, ChunkPositionScratch, ColumnChunkRef, ColumnarSample, ColumnarStore};
use crate::environment::EnvironmentField;
use crate::error::CoreError;
use crate::math::SimTime;
use crate::replay::{EntitySnapshot, HostEvent, ReplayEnvironment, ReplayLog};
use crate::storage::{
    AnchorId, AnchorTable, AppearanceTable, ColdPayload, ColdSideTable, SegmentHeader, SegmentId,
    SegmentPool, SegmentRecord, UnitId, UnitTable,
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

/// Host-supplied static bindings and supported entity tag capabilities validated atomically
/// when loading a `.kir` program into [`SimulationWorld`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HostBindings {
    provided: HashMap<(BindingKind, String), f64>,
    supported_tags: HashSet<String>,
}

impl HostBindings {
    /// Creates an empty host binding set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a static binding `(kind, symbol)` with an associated numeric value (`0.0` for handles).
    pub fn bind(mut self, kind: BindingKind, symbol: impl Into<String>, value: f64) -> Self {
        self.provided.insert((kind, symbol.into()), value);
        self
    }

    /// Declares that the host's snapshot pipeline supports `tag`.
    pub fn support_tag(mut self, tag: impl Into<String>) -> Self {
        self.supported_tags.insert(tag.into());
        self
    }

    /// Resolves a binding value from the host, falling back to an optional entry's explicit default.
    pub fn resolve(&self, kind: BindingKind, symbol: &str) -> Option<f64> {
        self.provided.get(&(kind, symbol.to_string())).copied()
    }

    /// Atomically validates `manifest` against this host capability set.
    pub fn validate_manifest(&self, manifest: &BindingManifest) -> Result<(), CoreError> {
        for entry in &manifest.bindings {
            if entry.required && !self.provided.contains_key(&(entry.kind, entry.symbol.clone())) {
                return Err(CoreError::MissingRequiredBinding {
                    kind: entry.kind,
                    symbol: entry.symbol.clone(),
                });
            }
        }
        for tag in &manifest.required_tags {
            if !self.supported_tags.contains(tag) {
                return Err(CoreError::UnsupportedRequiredTag { tag: tag.clone() });
            }
        }
        Ok(())
    }
}

/// Core analytical simulation world owning hot SoA control tables, append-only segments,
/// bounded anchors, and isolated cold side-tables.
#[derive(Clone, Debug, Default)]
pub struct SimulationWorld {
    units: UnitTable,
    segments: SegmentPool,
    anchors: AnchorTable,
    appearances: AppearanceTable,
    columns: ColumnarStore,
    fallback_units: Vec<UnitId>,
    has_kills: bool,
    has_splits: bool,
    cold: ColdSideTable,
    entity_snapshots: HashMap<String, Vec<(SimTime, EntitySnapshot)>>,
    tag_bits_registry: HashMap<String, u64>,
    unit_triggers: HashMap<UnitId, Vec<TriggerRule>>,
    unit_base_appearance: HashMap<UnitId, AppearanceProgram>,
    unit_base_speed: HashMap<UnitId, f64>,
    unit_base_dir: HashMap<UnitId, Vec3>,
    unit_base_omega: HashMap<UnitId, f64>,
    unit_in_zone: HashMap<UnitId, bool>,
    fired_rules: HashSet<(UnitId, usize)>,
}

impl SimulationWorld {
    /// Creates an empty simulation world.
    pub fn new() -> Self {
        Self::default()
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
        self.cold.push(spec.cold_payload);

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
        Ok(())
    }

    /// Performs Copy-on-Time-Split at `t_split`: truncates the unit's active tail interval
    /// without mutating existing pool records, appends the new immutable segment starting at
    /// `t_split`, and updates the unit's `(seg_offset, seg_count)` control metadata.
    pub fn split_unit(
        &mut self,
        unit: UnitId,
        t_split: SimTime,
        next_trajectory: TrajectoryPrimitive,
        next_header: SegmentHeader,
    ) -> Result<SegmentId, CoreError> {
        if !t_split.is_finite() {
            return Err(CoreError::NonFiniteTime {
                time: t_split,
                context: "SimulationWorld::split_unit",
            });
        }
        let idx = self.units.index(unit)?;
        let offset = self.units.seg_offset[idx];
        let count = self.units.seg_count[idx];
        if count == 0 {
            return Err(CoreError::EmptySegmentSlice(unit));
        }

        let existing = if count == 1 && SegmentId(offset).is_columnar() {
            let rec = self
                .columns
                .reconstruct_record(SegmentId(offset), &self.appearances)
                .ok_or(CoreError::EmptySegmentSlice(unit))?;
            vec![rec]
        } else {
            self.segments.slice(offset, count).to_vec()
        };
        let tail = existing[existing.len() - 1];
        if t_split <= tail.t_start || t_split >= tail.t_end {
            return Err(CoreError::InvalidSplitTime {
                unit,
                t_split,
                seg_start: tail.t_start,
                seg_end: tail.t_end,
            });
        }

        let _appearance_id = self.appearances.intern(next_header.appearance);
        // Copy-on-Time-Split: never mutate existing SegmentPool entries in place.
        let mut updated = existing;
        let last_idx = updated.len() - 1;
        let original_end = updated[last_idx].t_end;
        updated[last_idx].t_end = t_split;
        updated.push(SegmentRecord {
            t_start: t_split,
            t_end: original_end,
            trajectory: next_trajectory,
            header: next_header,
        });

        let (new_offset, new_count) = self.segments.extend_slice(&updated);
        self.units.seg_offset[idx] = new_offset;
        self.units.seg_count[idx] = new_count;
        self.has_splits = true;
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
            Some(anchor_id) => {
                let offset = self.anchors.eval_world_offset(anchor_id, t)?;
                Ok(local_pos + offset)
            }
        }
    }

    /// Evaluates a unit's world-space position at arbitrary timestamp `t` (`O(log n)` locate + `O(1)` eval).
    pub fn eval_position_at(&self, unit: UnitId, t: SimTime) -> Result<Option<Vec3>, CoreError> {
        match self.locate_segment_random(unit, t)? {
            None => Ok(None),
            Some(seg_id) => Ok(Some(self.eval_segment_position(unit, seg_id, t)?)),
        }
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
                Some(anchor_id) => local_pos + self.anchors.eval_world_offset(anchor_id, t)?,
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

    /// Atomically validates and loads a compiled `.kir` binary program into this world
    /// using an empty [`HostBindings`] set.
    ///
    /// Programs declaring required bindings or required entity tags are rejected atomically;
    /// use [`Self::load_kir_program_with_bindings`] when loading programs with manifest requirements.
    pub fn load_kir_program(&mut self, bytes: &[u8]) -> Result<Vec<UnitId>, CoreError> {
        self.load_kir_program_with_bindings(bytes, &HostBindings::default())
    }

    /// Atomically validates schema version, [`BindingManifest`], and payloads before
    /// loading a compiled `.kir` binary program into this world at the world origin.
    ///
    /// Any schema incompatibility, missing required binding, unsupported entity tag, or
    /// malformed payload rejects the load before mutating any world state.
    pub fn load_kir_program_with_bindings(
        &mut self,
        bytes: &[u8],
        host_bindings: &HostBindings,
    ) -> Result<Vec<UnitId>, CoreError> {
        self.load_kir_program_with_origin(bytes, host_bindings, ProgramOrigin::WorldOrigin)
    }

    /// Atomically validates schema version, [`BindingManifest`], `origin` anchor validity, and
    /// payloads before loading a compiled `.kir` binary program into this world.
    pub fn load_kir_program_with_origin(
        &mut self,
        bytes: &[u8],
        host_bindings: &HostBindings,
        origin: ProgramOrigin,
    ) -> Result<Vec<UnitId>, CoreError> {
        let program = KirProgram::decode(bytes, CURRENT_SCHEMA_VERSION)?;
        host_bindings.validate_manifest(&program.manifest)?;

        if let ProgramOrigin::AttachedAnchor(anchor_id)
        | ProgramOrigin::BirthSampledAnchor(anchor_id) = origin
        {
            let _depth = self.anchors.depth(anchor_id)?;
        }

        // Resolve symbolic asset & anchor bindings once per template at load time (zero hot-path cost).
        let mut resolved_atlas_ids = Vec::with_capacity(program.templates.len());
        let mut resolved_anchors = Vec::with_capacity(program.templates.len());
        for tpl in &program.templates {
            let atlas_id = if let Some(symbol) = &tpl.asset_symbol {
                if let Some(val) = host_bindings.resolve(BindingKind::Asset, symbol) {
                    val.max(0.0).round() as u32
                } else if let Some(default_val) = program
                    .manifest
                    .bindings
                    .iter()
                    .find(|b| b.kind == BindingKind::Asset && b.symbol == *symbol)
                    .and_then(|b| b.default_value)
                {
                    default_val.max(0.0).round() as u32
                } else {
                    return Err(CoreError::MissingRequiredBinding {
                        kind: BindingKind::Asset,
                        symbol: symbol.clone(),
                    });
                }
            } else {
                tpl.atlas_id
            };
            resolved_atlas_ids.push(atlas_id);

            let anchor_opt = if let Some(symbol) = &tpl.anchor_symbol {
                if let Some(val) = host_bindings.resolve(BindingKind::Anchor, symbol) {
                    let anchor_id = AnchorId(val.max(0.0).round() as u32);
                    let _depth = self.anchors.depth(anchor_id)?;
                    Some(anchor_id)
                } else {
                    return Err(CoreError::MissingRequiredBinding {
                        kind: BindingKind::Anchor,
                        symbol: symbol.clone(),
                    });
                }
            } else {
                None
            };
            resolved_anchors.push(anchor_opt);
        }

        let origin_anchor = match origin {
            ProgramOrigin::AttachedAnchor(id) | ProgramOrigin::BirthSampledAnchor(id) => Some(id),
            ProgramOrigin::WorldOrigin | ProgramOrigin::FixedOffset(_) => None,
        };

        // Prepare all spawn specs up front so any validation error leaves `self` untouched.
        let mut specs = Vec::with_capacity(program.spawns.len());
        for spawn in &program.spawns {
            let tpl_idx = spawn.template_id as usize;
            let tpl = &program.templates[tpl_idx];
            let resolved_atlas_id = resolved_atlas_ids[tpl_idx];
            let effective_anchor = resolved_anchors[tpl_idx].or(origin_anchor);
            let capsule_geom = extract_capsule_geometry(tpl.sdf.node());
            let (world_offset, unit_anchor) = match tpl.attach_mode {
                AttachMode::Default => match origin {
                    ProgramOrigin::WorldOrigin => (spawn.position_offset, None),
                    ProgramOrigin::FixedOffset(off) => (spawn.position_offset + off, None),
                    ProgramOrigin::AttachedAnchor(anchor_id) => {
                        (spawn.position_offset, Some(anchor_id))
                    }
                    ProgramOrigin::BirthSampledAnchor(anchor_id) => {
                        let birth_pos = self
                            .anchors
                            .eval_world_offset(anchor_id, spawn.origin_sample_time())?;
                        (spawn.position_offset + birth_pos, None)
                    }
                },
                AttachMode::World => (spawn.position_offset, None),
                AttachMode::Follow => {
                    if let Some(anchor_id) = effective_anchor {
                        (spawn.position_offset, Some(anchor_id))
                    } else if let ProgramOrigin::FixedOffset(off) = origin {
                        (spawn.position_offset + off, None)
                    } else {
                        (spawn.position_offset, None)
                    }
                }
                AttachMode::Spawn => {
                    if let Some(anchor_id) = effective_anchor {
                        let birth_pos = self
                            .anchors
                            .eval_world_offset(anchor_id, spawn.origin_sample_time())?;
                        (spawn.position_offset + birth_pos, None)
                    } else if let ProgramOrigin::FixedOffset(off) = origin {
                        (spawn.position_offset + off, None)
                    } else {
                        (spawn.position_offset, None)
                    }
                }
            };
            let (final_offset, bounding_radius, appearance) =
                if let Some((local_mid, local_half, tube_radius)) = capsule_geom {
                    let rot_mid = rotate_yaw(local_mid, spawn.yaw_rad);
                    let rot_half = rotate_yaw(local_half, spawn.yaw_rad);
                    let half_len = (rot_half.x * rot_half.x
                        + rot_half.y * rot_half.y
                        + rot_half.z * rot_half.z)
                        .sqrt();
                    let tight_radius = half_len + tube_radius;
                    let mut app = AppearanceProgram::solid(
                        tpl.color_rgba,
                        tpl.emissive,
                        resolved_atlas_id,
                    )
                    .with_capsule_extent(
                        [rot_half.x as f32, rot_half.y as f32, rot_half.z as f32],
                        tube_radius as f32,
                    );
                    if let Some(cycle) = tpl.color_cycle {
                        app = app.with_color_cycle(cycle);
                    }
                    (world_offset + rot_mid, tight_radius, app)
                } else {
                    let mut app = AppearanceProgram::solid(
                        tpl.color_rgba,
                        tpl.emissive,
                        resolved_atlas_id,
                    );
                    if let Some(cycle) = tpl.color_cycle {
                        app = app.with_color_cycle(cycle);
                    }
                    (world_offset, tpl.bounding_radius, app)
                };
            let trajectory =
                transform_trajectory(&tpl.trajectory, final_offset, spawn.yaw_rad)?;
            let t_raw_death = if tpl.lifetime.is_infinite() {
                f64::INFINITY
            } else {
                spawn.t_birth + tpl.lifetime
            };
            specs.push(SpawnUnitSpec {
                t_birth: spawn.t_birth,
                t_raw_death,
                trajectory,
                header: SegmentHeader {
                    bounce_count: 0,
                    trigger_generation: 0,
                    bounding_radius,
                    appearance,
                },
                anchor: unit_anchor,
                collision_group: spawn.collision_group,
                collision_mask: spawn.collision_mask,
                cold_payload: ColdPayload::default(),
            });
        }

        let mut spawned = Vec::with_capacity(specs.len());
        for (spec, spawn) in specs.into_iter().zip(program.spawns.iter()) {
            let base_app = spec.header.appearance;
            let base_vel = eval_trajectory_velocity(&spec.trajectory, 0.0);
            let base_speed = (base_vel.x * base_vel.x
                + base_vel.y * base_vel.y
                + base_vel.z * base_vel.z)
                .sqrt();
            let base_dir = if base_speed > 1e-9 {
                Vec3::new(
                    base_vel.x / base_speed,
                    base_vel.y / base_speed,
                    base_vel.z / base_speed,
                )
            } else {
                Vec3::new(1.0, 0.0, 0.0)
            };
            let base_omega = match spec.trajectory {
                TrajectoryPrimitive::CircularArc {
                    angular_velocity, ..
                } => Some(angular_velocity),
                _ => None,
            };
            let unit_id = self.spawn_unit(spec)?;
            let triggers = &program.templates[spawn.template_id as usize].triggers;
            if !triggers.is_empty() {
                self.unit_triggers.insert(unit_id, triggers.clone());
                self.unit_base_appearance.insert(unit_id, base_app);
                self.unit_base_speed.insert(unit_id, base_speed);
                self.unit_base_dir.insert(unit_id, base_dir);
                if let Some(omega) = base_omega {
                    self.unit_base_omega.insert(unit_id, omega);
                }
            }
            spawned.push(unit_id);
        }
        Ok(spawned)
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

    /// Returns the declarative [`TriggerRule`] slice attached to `unit`, if any.
    pub fn unit_triggers(&self, unit: UnitId) -> &[TriggerRule] {
        self.unit_triggers
            .get(&unit)
            .map_or(&[], Vec::as_slice)
    }

    /// Evaluates all declarative [`TriggerRule`]s (`WallReflect`, `Homing`) up to `t_horizon`
    /// in deterministic chronological order, applying and recording each Copy-on-Time-Split
    /// as a [`HostEvent::SplitUnit`] in `replay`.
    ///
    /// Replaying `replay` on a fresh world reproduces identical trajectories without re-sweeping.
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
        if self.unit_triggers.is_empty() {
            return Ok(0);
        }

        let mut trigger_units: Vec<UnitId> = self.unit_triggers.keys().copied().collect();
        trigger_units.sort_unstable();

        let mut total_fired = 0usize;
        let max_passes = trigger_units.len().saturating_mul(16).max(16);

        struct PendingTriggerEvent {
            t: SimTime,
            unit: UnitId,
            split: Option<(TrajectoryPrimitive, SegmentHeader)>,
            zone_update: Option<bool>,
            fired_rule: Option<usize>,
        }

        for _ in 0..max_passes {
            let mut next_event: Option<PendingTriggerEvent> = None;

            for &unit in &trigger_units {
                let idx = self.units.index(unit)?;
                let t_birth = self.units.t_birth[idx];
                let t_death = self.units.t_raw_death[idx].min(self.units.t_kill[idx]);
                if t_birth >= t_horizon || t_birth >= t_death {
                    continue;
                }

                let offset = self.units.seg_offset[idx];
                let count = self.units.seg_count[idx];
                if count == 0 {
                    continue;
                }
                let tail_seg_id = if count == 1 && SegmentId(offset).is_columnar() {
                    SegmentId(offset)
                } else {
                    SegmentId(offset + count - 1)
                };
                let Some(seg) = self.segment_record(tail_seg_id) else {
                    continue;
                };
                let seg_end = seg.t_end.min(t_death).min(t_horizon);
                if seg.t_start >= seg_end {
                    continue;
                }

                let rules = self.unit_triggers.get(&unit).cloned().unwrap_or_default();
                for (rule_idx, rule) in rules.into_iter().enumerate() {
                    match rule {
                        TriggerRule::WallReflect {
                            restitution,
                            max_bounces,
                        } => {
                            if seg.header.bounce_count >= max_bounces {
                                continue;
                            }
                            let Some(hit) = barrier.resolve_wall_hit(
                                self,
                                env,
                                unit,
                                seg.t_start,
                                seg_end,
                                cfg,
                            )?
                            else {
                                continue;
                            };
                            if hit.t_hit <= seg.t_start || hit.t_hit >= seg.t_end {
                                continue;
                            }
                            let vel = eval_trajectory_velocity(&seg.trajectory, hit.t_hit - seg.t_start);
                            let vn = vel.x * hit.normal.x
                                + vel.y * hit.normal.y
                                + vel.z * hit.normal.z;
                            if vn >= 0.0 {
                                continue;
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
                            let next_traj = match seg.trajectory {
                                TrajectoryPrimitive::ConstantAcceleration { acceleration, .. } => {
                                    TrajectoryPrimitive::constant_acceleration(
                                        start_pos,
                                        reflected,
                                        acceleration,
                                    )?
                                }
                                _ => TrajectoryPrimitive::linear(start_pos, reflected)?,
                            };
                            let mut next_header = seg.header;
                            next_header.bounce_count = next_header.bounce_count.saturating_add(1);
                            next_header.trigger_generation =
                                next_header.trigger_generation.saturating_add(1);

                            if next_event
                                .as_ref()
                                .is_none_or(|best| (hit.t_hit, unit) < (best.t, best.unit))
                            {
                                next_event = Some(PendingTriggerEvent {
                                    t: hit.t_hit,
                                    unit,
                                    split: Some((next_traj, next_header)),
                                    zone_update: None,
                                    fired_rule: None,
                                });
                            }
                        }
                        TriggerRule::Homing {
                            at_local_t,
                            target_tag,
                            speed,
                        } => {
                            if self.fired_rules.contains(&(unit, rule_idx)) {
                                continue;
                            }
                            let is_birth_aim = at_local_t <= 1e-9;
                            let t_split = if is_birth_aim {
                                t_birth + 1e-4
                            } else {
                                t_birth + at_local_t
                            };
                            if t_split <= seg.t_start || t_split >= seg_end {
                                continue;
                            }
                            let Some(snap) = self.entity_snapshot_at(&target_tag, t_split) else {
                                continue;
                            };
                            let cur_pos = self.eval_segment_position(unit, tail_seg_id, t_split)?;
                            let delta = snap.position - cur_pos;
                            let len = (delta.x * delta.x + delta.y * delta.y + delta.z * delta.z)
                                .sqrt();
                            if len <= 1e-9 {
                                continue;
                            }
                            let mut aim_dir =
                                Vec3::new(delta.x / len, delta.y / len, delta.z / len);
                            // For birth-time aimed shots (`aim:`), preserve any `fan`/`ring` yaw spread!
                            if is_birth_aim
                                && let Some(&base_dir) = self.unit_base_dir.get(&unit)
                            {
                                let spread_yaw = base_dir.z.atan2(base_dir.x);
                                if spread_yaw.abs() > 1e-6 {
                                    aim_dir = rotate_yaw(aim_dir, spread_yaw);
                                }
                            }
                            let vel = Vec3::new(
                                aim_dir.x * speed,
                                aim_dir.y * speed,
                                aim_dir.z * speed,
                            );
                            let next_traj = TrajectoryPrimitive::linear(cur_pos, vel)?;
                            let mut next_header = seg.header;
                            next_header.trigger_generation =
                                next_header.trigger_generation.saturating_add(1);

                            if next_event
                                .as_ref()
                                .is_none_or(|best| (t_split, unit) < (best.t, best.unit))
                            {
                                next_event = Some(PendingTriggerEvent {
                                    t: t_split,
                                    unit,
                                    split: Some((next_traj, next_header)),
                                    zone_update: None,
                                    fired_rule: Some(rule_idx),
                                });
                            }
                        }
                        TriggerRule::TimedPatch { at_local_t, patch } => {
                            if self.fired_rules.contains(&(unit, rule_idx)) {
                                continue;
                            }
                            let t_split = t_birth + at_local_t;
                            if t_split <= seg.t_start || t_split >= seg_end {
                                continue;
                            }
                            if patch.lifecycle == LifecycleAction::Kill {
                                if next_event
                                    .as_ref()
                                    .is_none_or(|best| (t_split, unit) < (best.t, best.unit))
                                {
                                    next_event = Some(PendingTriggerEvent {
                                        t: t_split,
                                        unit,
                                        split: None,
                                        zone_update: None,
                                        fired_rule: Some(rule_idx),
                                    });
                                }
                                continue;
                            }
                            let (next_traj, next_header) = self.build_patched_segment(
                                unit,
                                tail_seg_id,
                                &seg,
                                t_split,
                                &patch,
                            )?;
                            if next_event
                                .as_ref()
                                .is_none_or(|best| (t_split, unit) < (best.t, best.unit))
                            {
                                next_event = Some(PendingTriggerEvent {
                                    t: t_split,
                                    unit,
                                    split: Some((next_traj, next_header)),
                                    zone_update: None,
                                    fired_rule: Some(rule_idx),
                                });
                            }
                        }
                        TriggerRule::Proximity {
                            kind,
                            filter,
                            radius,
                            patch,
                        } => {
                            const MAX_PROXIMITY_TRANSITIONS: u32 = 8;
                            const EXIT_HYSTERESIS: f64 = 0.15;
                            const SAMPLE_STEP: f64 = 0.04;

                            if seg.header.trigger_generation >= MAX_PROXIMITY_TRANSITIONS {
                                continue;
                            }
                            let currently_in = self
                                .unit_in_zone
                                .get(&unit)
                                .copied()
                                .unwrap_or(false);
                            let want_enter = kind == ProximityKind::Enter;
                            if want_enter == currently_in {
                                continue;
                            }

                            let Some((inc_mask, exc_mask)) = self.resolve_tag_filter(&filter)
                            else {
                                continue;
                            };
                            let thresh = if want_enter {
                                radius
                            } else {
                                radius + EXIT_HYSTERESIS
                            };
                            let thresh_sq = thresh * thresh;

                            let mut probe_t = seg.t_start + SAMPLE_STEP;
                            let mut found_t: Option<SimTime> = None;
                            while probe_t < seg_end {
                                let up =
                                    self.eval_segment_position(unit, tail_seg_id, probe_t)?;
                                let any_near = self.any_matching_entity_within_sq(
                                    inc_mask, exc_mask, up, probe_t, thresh_sq,
                                );
                                if (want_enter && any_near) || (!want_enter && !any_near) {
                                    found_t = Some(probe_t);
                                    break;
                                }
                                probe_t += SAMPLE_STEP;
                            }
                            let Some(t_split) = found_t else {
                                continue;
                            };

                            if patch.lifecycle == LifecycleAction::Kill {
                                if next_event
                                    .as_ref()
                                    .is_none_or(|best| (t_split, unit) < (best.t, best.unit))
                                {
                                    next_event = Some(PendingTriggerEvent {
                                        t: t_split,
                                        unit,
                                        split: None,
                                        zone_update: Some(want_enter),
                                        fired_rule: None,
                                    });
                                }
                                continue;
                            }

                            let (next_traj, next_header) = self.build_patched_segment(
                                unit,
                                tail_seg_id,
                                &seg,
                                t_split,
                                &patch,
                            )?;

                            if next_event
                                .as_ref()
                                .is_none_or(|best| (t_split, unit) < (best.t, best.unit))
                            {
                                next_event = Some(PendingTriggerEvent {
                                    t: t_split,
                                    unit,
                                    split: Some((next_traj, next_header)),
                                    zone_update: Some(want_enter),
                                    fired_rule: None,
                                });
                            }
                        }
                    }
                }
            }

            let Some(PendingTriggerEvent {
                t: t_ev,
                unit,
                split: split_payload,
                zone_update,
                fired_rule,
            }) = next_event
            else {
                break;
            };
            let host_ev = match split_payload {
                Some((next_traj, next_header)) => {
                    HostEvent::split_unit(t_ev, unit, next_traj, next_header)
                }
                None => HostEvent::kill_unit(t_ev, unit),
            };
            replay.apply_and_record(host_ev, self, env)?;
            if let Some(in_zone) = zone_update {
                self.unit_in_zone.insert(unit, in_zone);
            }
            if let Some(r_idx) = fired_rule {
                self.fired_rules.insert((unit, r_idx));
            }
            total_fired += 1;
        }

        Ok(total_fired)
    }

    fn build_patched_segment(
        &self,
        unit: UnitId,
        tail_seg_id: SegmentId,
        seg: &SegmentRecord,
        t_split: SimTime,
        patch: &kiseki_ir::TriggerPatch,
    ) -> Result<(TrajectoryPrimitive, SegmentHeader), CoreError> {
        let tau_split = t_split - seg.t_start;
        let cur_pos = self.eval_segment_position(unit, tail_seg_id, t_split)?;
        let next_traj = match seg.trajectory {
            TrajectoryPrimitive::CircularArc {
                center,
                radius: arc_r,
                initial_angle,
                angular_velocity,
                axial_velocity,
            } if patch.acceleration.is_none() => {
                let base_w = self
                    .unit_base_omega
                    .get(&unit)
                    .copied()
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
                let new_axial = if let Some(spd_s) = patch.speed_scale {
                    axial_velocity * spd_s
                } else {
                    axial_velocity
                };
                let theta_now = initial_angle + angular_velocity * tau_split;
                let new_center = Vec3::new(
                    center.x,
                    center.y + axial_velocity * tau_split,
                    center.z,
                );
                TrajectoryPrimitive::circular_arc(
                    new_center, arc_r, theta_now, new_omega, new_axial,
                )?
            }
            _ => {
                let cur_vel = eval_trajectory_velocity(&seg.trajectory, tau_split);
                let cur_speed = (cur_vel.x * cur_vel.x
                    + cur_vel.y * cur_vel.y
                    + cur_vel.z * cur_vel.z)
                    .sqrt();
                let base_speed = self
                    .unit_base_speed
                    .get(&unit)
                    .copied()
                    .unwrap_or(cur_speed);
                let base_dir = self
                    .unit_base_dir
                    .get(&unit)
                    .copied()
                    .unwrap_or(Vec3::new(1.0, 0.0, 0.0));
                let next_vel = if let Some(scale) = patch.speed_scale {
                    let target_speed = base_speed * scale;
                    if target_speed <= 1e-9 {
                        Vec3::ZERO
                    } else if cur_speed > 1e-9 {
                        let s = target_speed / cur_speed;
                        Vec3::new(cur_vel.x * s, cur_vel.y * s, cur_vel.z * s)
                    } else {
                        // Resuming from a time-stop (`speed_scale: 0.0`) along saved base direction!
                        Vec3::new(
                            base_dir.x * target_speed,
                            base_dir.y * target_speed,
                            base_dir.z * target_speed,
                        )
                    }
                } else {
                    cur_vel
                };
                if let Some(acc) = patch.acceleration {
                    TrajectoryPrimitive::constant_acceleration(cur_pos, next_vel, acc)?
                } else if next_vel == Vec3::ZERO {
                    TrajectoryPrimitive::static_at(cur_pos)?
                } else {
                    TrajectoryPrimitive::linear(cur_pos, next_vel)?
                }
            }
        };

        let mut next_header = seg.header;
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
                if let Some(&base_app) = self.unit_base_appearance.get(&unit) {
                    next_header.appearance = base_app;
                }
            }
        }
        if let Some(em) = patch.emissive {
            next_header.appearance.base_emissive = em;
        }
        next_header.trigger_generation = next_header.trigger_generation.saturating_add(1);
        Ok((next_traj, next_header))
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
            let ex = snap.position.x + snap.velocity.x * dt;
            let ey = snap.position.y + snap.velocity.y * dt;
            let ez = snap.position.z + snap.velocity.z * dt;
            let dx = pos.x - ex;
            let dy = pos.y - ey;
            let dz = pos.z - ez;
            if dx * dx + dy * dy + dz * dz <= radius_sq {
                return true;
            }
        }
        false
    }
}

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

fn extract_capsule_geometry(node: &SdfNode) -> Option<(Vec3, Vec3, f64)> {
    match node {
        SdfNode::Primitive(SdfPrimitive::Capsule { start, end, radius }) => {
            let mid = (*start + *end).scale(0.5);
            let half = (*end - *start).scale(0.5);
            Some((mid, half, *radius))
        }
        SdfNode::Translate { child, offset } => {
            let (mid, half, radius) = extract_capsule_geometry(child)?;
            Some((mid + *offset, half, radius))
        }
        _ => None,
    }
}

fn rotate_yaw(v: Vec3, yaw_rad: f64) -> Vec3 {
    if yaw_rad == 0.0 {
        return v;
    }
    let (sin_y, cos_y) = yaw_rad.sin_cos();
    Vec3::new(v.x * cos_y + v.z * sin_y, v.y, -v.x * sin_y + v.z * cos_y)
}

fn transform_trajectory(
    base: &TrajectoryPrimitive,
    offset: Vec3,
    yaw_rad: f64,
) -> Result<TrajectoryPrimitive, CoreError> {
    match *base {
        TrajectoryPrimitive::Static { origin } => {
            Ok(TrajectoryPrimitive::static_at(rotate_yaw(origin, yaw_rad) + offset)?)
        }
        TrajectoryPrimitive::Linear { origin, velocity } => Ok(TrajectoryPrimitive::linear(
            rotate_yaw(origin, yaw_rad) + offset,
            rotate_yaw(velocity, yaw_rad),
        )?),
        TrajectoryPrimitive::ConstantAcceleration {
            origin,
            velocity,
            acceleration,
        } => Ok(TrajectoryPrimitive::constant_acceleration(
            rotate_yaw(origin, yaw_rad) + offset,
            rotate_yaw(velocity, yaw_rad),
            rotate_yaw(acceleration, yaw_rad),
        )?),
        TrajectoryPrimitive::CircularArc {
            center,
            radius,
            initial_angle,
            angular_velocity,
            axial_velocity,
        } => Ok(TrajectoryPrimitive::circular_arc(
            rotate_yaw(center, yaw_rad) + offset,
            radius,
            initial_angle - yaw_rad,
            angular_velocity,
            axial_velocity,
        )?),
        TrajectoryPrimitive::CubicHermite {
            p0,
            v0,
            p1,
            v1,
            duration,
        } => Ok(TrajectoryPrimitive::cubic_hermite(
            rotate_yaw(p0, yaw_rad) + offset,
            rotate_yaw(v0, yaw_rad),
            rotate_yaw(p1, yaw_rad) + offset,
            rotate_yaw(v1, yaw_rad),
            duration,
        )?),
    }
}
