//! SoA hot control tables, append-only segment pool, anchor table, and cold side-tables.

use std::collections::HashMap;

use kiseki_ir::{HitPolicy, TrajectoryPrimitive, Vec3, WallPolicy, validate_anchor_depth};

use crate::appearance::AppearanceProgram;
use crate::error::CoreError;
use crate::math::SimTime;

/// Opaque handle identifying a simulation unit in [`UnitTable`].
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct UnitId(pub u32);

/// Opaque handle identifying an immutable segment record in [`SegmentPool`] or a
/// columnar-backed unanchored single-segment slot in [`crate::ColumnarStore`].
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SegmentId(pub u32);

impl SegmentId {
    /// High bit flagging a segment handle backed directly by [`crate::ColumnarStore`]
    /// (eliminates duplicate `SegmentPool` storage for unanchored single-segment units).
    pub const COLUMNAR_BIT: u32 = 1 << 31;

    /// Returns `true` if this segment handle points directly into [`crate::ColumnarStore`].
    #[inline]
    pub const fn is_columnar(self) -> bool {
        (self.0 & Self::COLUMNAR_BIT) != 0
    }

    /// Packs a columnar `(archetype, chunk_idx, lane_idx)` slot into a tagged [`SegmentId`].
    ///
    /// Bit layout: `[31: columnar=1] [30..28: arch (3b)] [27..15: chunk (13b)] [14..0: lane (15b = 32,768)]`.
    #[inline]
    pub(crate) const fn from_columnar_slot(archetype: u8, chunk: u32, lane: u16) -> Self {
        Self(
            Self::COLUMNAR_BIT
                | (((archetype as u32) & 0x7) << 28)
                | ((chunk & 0x1FFF) << 15)
                | ((lane as u32) & 0x7FFF),
        )
    }

    /// Unpacks `(archetype, chunk_idx, lane_idx)` if this handle is columnar-backed.
    #[inline]
    pub(crate) const fn to_columnar_slot(self) -> Option<(u8, usize, usize)> {
        if !self.is_columnar() {
            return None;
        }
        let arch = ((self.0 >> 28) & 0x7) as u8;
        let chunk = ((self.0 >> 15) & 0x1FFF) as usize;
        let lane = (self.0 & 0x7FFF) as usize;
        Some((arch, chunk, lane))
    }
}

const _: () = assert!(
    crate::columns::COLUMN_CHUNK_CAPACITY <= (1 << 15),
    "COLUMN_CHUNK_CAPACITY must fit in SegmentId's 15-bit lane field"
);

/// Opaque handle identifying an immutable transform anchor in [`AnchorTable`].
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct AnchorId(pub u32);

/// Opaque handle identifying a deduplicated [`AppearanceProgram`] in [`AppearanceTable`].
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct AppearanceId(pub u32);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct AppearanceKey {
    base_color: [u32; 4],
    color_rate: [u32; 4],
    base_emissive: u32,
    emissive_per_bounce: u32,
    dissolve_start: u64,
    dissolve_duration: u64,
    atlas_id: u32,
    base_params: [u32; 4],
    shape_extent: [u32; 4],
    cycle_meta: u64,
    cycle_colors: [[u32; 4]; 4],
    envelope_bits: [u32; 3],
    envelope_lifetime: u64,
    scale_bits: [u32; 2],
}

impl From<&AppearanceProgram> for AppearanceKey {
    fn from(p: &AppearanceProgram) -> Self {
        let (cycle_meta, cycle_colors) = match p.color_cycle {
            Some(c) => (
                ((c.count as u64) << 40)
                    | ((c.mode as u64) << 32)
                    | (c.freq_hz.to_bits() as u64),
                c.colors.map(|rgba| rgba.map(f32::to_bits)),
            ),
            None => (0, [[0; 4]; 4]),
        };
        let (envelope_bits, envelope_lifetime) = match p.envelope {
            Some(e) if !e.is_none() => (
                [
                    e.telegraph.to_bits(),
                    e.expand.to_bits(),
                    e.collapse.to_bits(),
                ],
                p.envelope_lifetime.to_bits(),
            ),
            _ => ([0; 3], 0),
        };
        Self {
            base_color: p.base_color.map(f32::to_bits),
            color_rate: p.color_rate.map(f32::to_bits),
            base_emissive: p.base_emissive.to_bits(),
            emissive_per_bounce: p.emissive_per_bounce.to_bits(),
            dissolve_start: p.dissolve_start.to_bits(),
            dissolve_duration: p.dissolve_duration.to_bits(),
            atlas_id: p.atlas_id,
            base_params: p.base_params.map(f32::to_bits),
            shape_extent: p.shape_extent.map(f32::to_bits),
            cycle_meta,
            cycle_colors,
            envelope_bits,
            envelope_lifetime,
            scale_bits: [p.scale.base.to_bits(), p.scale.rate.to_bits()],
        }
    }
}

/// Append-only deduplicated table of immutable [`AppearanceProgram`] descriptors.
///
/// Separates material programs from hot kinematic columns so position evaluation
/// and frustum culling never load 80-byte appearance structs into L1/L2 cache.
#[derive(Clone, Debug, Default)]
pub struct AppearanceTable {
    programs: Vec<AppearanceProgram>,
    index: HashMap<AppearanceKey, AppearanceId>,
}

impl AppearanceTable {
    /// Creates an empty appearance table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Interns `program` in amortized `O(1)` time, returning an existing [`AppearanceId`]
    /// if a bit-identical program was already registered.
    pub fn intern(&mut self, program: AppearanceProgram) -> AppearanceId {
        let key = AppearanceKey::from(&program);
        if let Some(&id) = self.index.get(&key) {
            return id;
        }
        let id = AppearanceId(self.programs.len() as u32);
        self.programs.push(program);
        self.index.insert(key, id);
        id
    }

    /// Returns the immutable [`AppearanceProgram`] for `id`.
    #[inline]
    pub fn get(&self, id: AppearanceId) -> Option<&AppearanceProgram> {
        self.programs.get(id.0 as usize)
    }

    /// Returns the number of unique appearance programs stored.
    pub fn len(&self) -> usize {
        self.programs.len()
    }

    /// Returns `true` if no appearance programs have been registered.
    pub fn is_empty(&self) -> bool {
        self.programs.is_empty()
    }
}

/// Immutable event-baked metadata stored alongside each trajectory segment.
///
/// Counters such as `bounce_count` and `trigger_generation` are baked at segment
/// creation or split time so `eval_appearance` remains strictly `O(1)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SegmentHeader {
    /// Number of prior bounces baked into this segment.
    pub bounce_count: u32,
    /// Number of discrete trigger transitions baked into this segment.
    pub trigger_generation: u32,
    /// Conservative bounding radius around the trajectory centerline for spatial queries.
    pub bounding_radius: f64,
    /// Declarative appearance program active during this segment.
    pub appearance: AppearanceProgram,
}

/// Immutable trajectory segment record stored in the append-only [`SegmentPool`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SegmentRecord {
    /// Inclusive global start timestamp of this segment.
    pub t_start: SimTime,
    /// Exclusive global end timestamp of this segment (`f64::INFINITY` if unbounded).
    pub t_end: SimTime,
    /// Closed-form analytical trajectory evaluated from local time `tau = t - t_start`.
    pub trajectory: TrajectoryPrimitive,
    /// Event-baked segment metadata and appearance program.
    pub header: SegmentHeader,
}

impl SegmentRecord {
    /// Returns the unscaled collision radius (capsule tube radius if capsule, else `bounding_radius`).
    #[inline]
    pub fn base_collision_radius(&self) -> f64 {
        if self.header.appearance.shape_extent[3] > 0.0 {
            f64::from(self.header.appearance.shape_extent[3])
        } else {
            self.header.bounding_radius
        }
    }

    /// Evaluates the instantaneous scaled bounding radius at global timestamp `t`.
    #[inline]
    pub fn radius_at(&self, t: SimTime) -> f64 {
        self.header.bounding_radius * self.header.appearance.scale.eval(t - self.t_start)
    }

    /// Evaluates the instantaneous scaled collision radius at global timestamp `t`.
    #[inline]
    pub fn collision_radius_at(&self, t: SimTime) -> f64 {
        self.base_collision_radius() * self.header.appearance.scale.eval(t - self.t_start)
    }

    /// Returns a conservative upper bound of the scaled bounding radius over `local_window`.
    #[inline]
    pub fn max_radius_over(&self, local_window: kiseki_ir::TimeInterval) -> f64 {
        self.header.bounding_radius * self.header.appearance.scale.max_over(local_window.end())
    }

    /// Returns the upper bound on radial expansion speed (`>= 0.0`) for conservative advancement.
    #[inline]
    pub fn radius_growth_bound(&self) -> f64 {
        self.base_collision_radius() * f64::from(self.header.appearance.scale.rate.max(0.0))
    }

    /// Evaluates the conservative local-space swept AABB over `local_window`, accounting for `scale`.
    #[inline]
    pub fn swept_aabb_local(
        &self,
        local_window: kiseki_ir::TimeInterval,
    ) -> Result<kiseki_ir::Aabb3, CoreError> {
        Ok(self
            .trajectory
            .swept_aabb(local_window, self.max_radius_over(local_window))?)
    }
}

/// Append-only pool of immutable [`SegmentRecord`] entries.
///
/// Existing records are never overwritten in place; Copy-on-Time-Split appends
/// truncated/new slices and updates unit control metadata (`seg_offset`, `seg_count`).
#[derive(Clone, Debug, Default)]
pub struct SegmentPool {
    records: Vec<SegmentRecord>,
}

impl SegmentPool {
    /// Creates an empty append-only segment pool.
    pub fn new() -> Self {
        Self {
            records: Vec::new(),
        }
    }

    /// Appends a single immutable segment record and returns its [`SegmentId`].
    pub fn push(&mut self, record: SegmentRecord) -> SegmentId {
        let id = SegmentId(self.records.len() as u32);
        self.records.push(record);
        id
    }

    /// Appends a contiguous slice of immutable records and returns `(offset, count)`.
    pub fn extend_slice(&mut self, records: &[SegmentRecord]) -> (u32, u32) {
        let offset = self.records.len() as u32;
        self.records.extend_from_slice(records);
        (offset, records.len() as u32)
    }

    /// Returns a segment record by handle.
    pub fn get(&self, id: SegmentId) -> Option<&SegmentRecord> {
        self.records.get(id.0 as usize)
    }

    /// Returns a contiguous slice of segment records for a unit's `(offset, count)` range.
    pub fn slice(&self, offset: u32, count: u32) -> &[SegmentRecord] {
        let start = offset as usize;
        let end = start + count as usize;
        &self.records[start..end]
    }

    /// Returns total number of immutable segment records allocated in the pool.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Returns `true` if no segments have been allocated.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

/// Immutable transform anchor program with statically bounded parent depth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnchorRecord {
    /// Optional parent anchor handle.
    pub parent: Option<AnchorId>,
    /// Depth from root (`0` for a root anchor, `<= MAX_ANCHOR_DEPTH`).
    pub depth: u16,
    /// Global start timestamp for local time `tau = t - t_origin`.
    pub t_origin: SimTime,
    /// Closed-form anchor translation trajectory.
    pub trajectory: TrajectoryPrimitive,
    /// Optional live orientation `(yaw_rad, pitch_rad)` for host-driven rotating anchors.
    /// When `None`, the anchor applies pure translation (zero rotation overhead).
    pub orientation: Option<[f64; 2]>,
}

/// Append-only table of immutable transform anchors enforcing [`kiseki_ir::MAX_ANCHOR_DEPTH`].
#[derive(Clone, Debug, Default)]
pub struct AnchorTable {
    anchors: Vec<AnchorRecord>,
}

impl AnchorTable {
    /// Creates an empty anchor table.
    pub fn new() -> Self {
        Self {
            anchors: Vec::new(),
        }
    }

    /// Registers a new immutable anchor, verifying parent existence and `MAX_ANCHOR_DEPTH`.
    pub fn insert(
        &mut self,
        parent: Option<AnchorId>,
        t_origin: SimTime,
        trajectory: TrajectoryPrimitive,
    ) -> Result<AnchorId, CoreError> {
        if !t_origin.is_finite() {
            return Err(CoreError::NonFiniteTime {
                time: t_origin,
                context: "AnchorTable::insert",
            });
        }
        let depth = match parent {
            None => 0,
            Some(parent_id) => {
                let parent_rec = self
                    .anchors
                    .get(parent_id.0 as usize)
                    .ok_or(CoreError::UnknownAnchor(parent_id))?;
                let next_depth = parent_rec.depth.saturating_add(1);
                validate_anchor_depth(next_depth)?;
                next_depth
            }
        };

        let id = AnchorId(self.anchors.len() as u32);
        self.anchors.push(AnchorRecord {
            parent,
            depth,
            t_origin,
            trajectory,
            orientation: None,
        });
        Ok(id)
    }

    /// Evaluates the cumulative world-space translation of `anchor` at time `t` in `O(depth)` time.
    pub fn eval_world_offset(&self, anchor: AnchorId, t: SimTime) -> Result<Vec3, CoreError> {
        if !t.is_finite() {
            return Err(CoreError::NonFiniteTime {
                time: t,
                context: "AnchorTable::eval_world_offset",
            });
        }
        let mut total = Vec3::ZERO;
        let mut current = Some(anchor);
        while let Some(id) = current {
            let rec = self
                .anchors
                .get(id.0 as usize)
                .ok_or(CoreError::UnknownAnchor(id))?;
            let local = rec.trajectory.eval(t - rec.t_origin)?;
            total = total + local;
            current = rec.parent;
        }
        Ok(total)
    }

    /// Evaluates the cumulative world-space analytical velocity of `anchor` at time `t` in `O(depth)` time.
    pub fn eval_world_velocity(&self, anchor: AnchorId, t: SimTime) -> Result<Vec3, CoreError> {
        if !t.is_finite() {
            return Err(CoreError::NonFiniteTime {
                time: t,
                context: "AnchorTable::eval_world_velocity",
            });
        }
        let mut total = Vec3::ZERO;
        let mut current = Some(anchor);
        while let Some(id) = current {
            let rec = self
                .anchors
                .get(id.0 as usize)
                .ok_or(CoreError::UnknownAnchor(id))?;
            let local = crate::simulation::eval_trajectory_velocity(&rec.trajectory, t - rec.t_origin);
            total = total + local;
            current = rec.parent;
        }
        Ok(total)
    }

    /// Returns the number of registered anchors.
    pub fn len(&self) -> usize {
        self.anchors.len()
    }

    /// Returns `true` if no anchors have been registered.
    pub fn is_empty(&self) -> bool {
        self.anchors.is_empty()
    }

    /// Ensures `anchor` exists in the table by padding missing root slots with static zero
    /// trajectories. Used when loading programs that bind host-driven dynamic anchors.
    pub fn ensure_slot(&mut self, anchor: AnchorId) -> Result<(), CoreError> {
        let target_len = (anchor.0 as usize).saturating_add(1);
        while self.anchors.len() < target_len {
            self.anchors.push(AnchorRecord {
                parent: None,
                depth: 0,
                t_origin: 0.0,
                trajectory: TrajectoryPrimitive::Static { origin: Vec3::ZERO },
                orientation: None,
            });
        }
        Ok(())
    }

    /// Updates an existing anchor's origin timestamp and closed-form trajectory (for host-driven
    /// dynamic entity anchors whose pose is sampled periodically and analytically extrapolated).
    pub fn update_trajectory(
        &mut self,
        anchor: AnchorId,
        t_origin: SimTime,
        trajectory: TrajectoryPrimitive,
    ) -> Result<(), CoreError> {
        if !t_origin.is_finite() {
            return Err(CoreError::NonFiniteTime {
                time: t_origin,
                context: "AnchorTable::update_trajectory",
            });
        }
        let rec = self
            .anchors
            .get_mut(anchor.0 as usize)
            .ok_or(CoreError::UnknownAnchor(anchor))?;
        rec.t_origin = t_origin;
        rec.trajectory = trajectory;
        Ok(())
    }

    /// Updates an existing anchor's origin timestamp, trajectory, and live orientation `(yaw_rad, pitch_rad)`.
    pub fn update_pose(
        &mut self,
        anchor: AnchorId,
        t_origin: SimTime,
        trajectory: TrajectoryPrimitive,
        yaw_rad: f64,
        pitch_rad: f64,
    ) -> Result<(), CoreError> {
        if !t_origin.is_finite() {
            return Err(CoreError::NonFiniteTime {
                time: t_origin,
                context: "AnchorTable::update_pose",
            });
        }
        if !yaw_rad.is_finite() || !pitch_rad.is_finite() {
            return Err(CoreError::NonFiniteTime {
                time: if !yaw_rad.is_finite() { yaw_rad } else { pitch_rad },
                context: "AnchorTable::update_pose(orientation)",
            });
        }
        let rec = self
            .anchors
            .get_mut(anchor.0 as usize)
            .ok_or(CoreError::UnknownAnchor(anchor))?;
        rec.t_origin = t_origin;
        rec.trajectory = trajectory;
        rec.orientation = Some([yaw_rad, pitch_rad]);
        Ok(())
    }

    /// Seeds a default static pose on `anchor` only if it is currently at the zero unoriented default.
    pub fn seed_default_pose_if_unset(
        &mut self,
        anchor: AnchorId,
        origin: Vec3,
        yaw_rad: f64,
        pitch_rad: f64,
    ) -> Result<(), CoreError> {
        let rec = self
            .anchors
            .get_mut(anchor.0 as usize)
            .ok_or(CoreError::UnknownAnchor(anchor))?;
        let is_zero_static = matches!(
            rec.trajectory,
            TrajectoryPrimitive::Static { origin: o } if o == Vec3::ZERO
        );
        if is_zero_static && rec.orientation.is_none() {
            rec.trajectory = TrajectoryPrimitive::Static { origin };
            rec.orientation = Some([yaw_rad, pitch_rad]);
        }
        Ok(())
    }

    /// Evaluates the cumulative `(yaw_rad, pitch_rad)` orientation along `anchor`'s parent chain.
    /// Returns `Ok(None)` when no anchor in the chain specifies a live orientation.
    pub fn eval_world_orientation(&self, anchor: AnchorId) -> Result<Option<[f64; 2]>, CoreError> {
        let mut any = false;
        let mut yaw = 0.0_f64;
        let mut pitch = 0.0_f64;
        let mut current = Some(anchor);
        while let Some(id) = current {
            let rec = self
                .anchors
                .get(id.0 as usize)
                .ok_or(CoreError::UnknownAnchor(id))?;
            if let Some([y, p]) = rec.orientation {
                any = true;
                yaw += y;
                pitch += p;
            }
            current = rec.parent;
        }
        Ok(if any { Some([yaw, pitch]) } else { None })
    }

    /// Transforms an anchor-local direction vector (velocity or capsule half-axis) into world space
    /// using `anchor`'s live orientation filtered by `pose` (`PoseMode::World` leaves it unchanged).
    pub fn apply_anchor_direction(
        &self,
        anchor: AnchorId,
        local_dir: Vec3,
        pose: kiseki_ir::PoseMode,
    ) -> Result<Vec3, CoreError> {
        if pose == kiseki_ir::PoseMode::World {
            return Ok(local_dir);
        }
        let Some([yaw, pitch]) = self.eval_world_orientation(anchor)? else {
            return Ok(local_dir);
        };
        let eff_pitch = if pose == kiseki_ir::PoseMode::Horizontal {
            0.0
        } else {
            pitch
        };
        let pitched = kiseki_ir::rotate_pitch_vec3(local_dir, eff_pitch);
        Ok(kiseki_ir::rotate_yaw_vec3(pitched, yaw))
    }

    /// Transforms an anchor-local point into world space at `t`, applying `anchor`'s filtered live
    /// orientation (when present) followed by cumulative world translation.
    pub fn apply_anchor_point(
        &self,
        anchor: AnchorId,
        t: SimTime,
        local_pos: Vec3,
        pose: kiseki_ir::PoseMode,
    ) -> Result<Vec3, CoreError> {
        let rotated = self.apply_anchor_direction(anchor, local_pos, pose)?;
        let offset = self.eval_world_offset(anchor, t)?;
        Ok(rotated + offset)
    }

    /// Returns the depth of a registered anchor.
    pub fn depth(&self, anchor: AnchorId) -> Result<u16, CoreError> {
        self.anchors
            .get(anchor.0 as usize)
            .map(|rec| rec.depth)
            .ok_or(CoreError::UnknownAnchor(anchor))
    }
}

/// Fixed-width cold host payload isolated from hot simulation arrays (Corollary 8.1/8.2).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ColdPayload {
    /// Fixed-width host-defined metadata slots (never accessed in hot evaluation loops).
    pub slots: [u64; 4],
}

/// Cold side-table indexed by [`UnitId`], physically isolated from hot SoA control arrays.
#[derive(Clone, Debug, Default)]
pub struct ColdSideTable {
    payloads: Vec<ColdPayload>,
}

impl ColdSideTable {
    /// Creates an empty cold side-table.
    pub fn new() -> Self {
        Self {
            payloads: Vec::new(),
        }
    }

    /// Appends a cold payload aligned with a newly spawned unit.
    pub fn push(&mut self, payload: ColdPayload) {
        self.payloads.push(payload);
    }

    /// Reserves capacity for at least `additional` more cold payloads.
    pub fn reserve(&mut self, additional: usize) {
        self.payloads.reserve(additional);
    }

    /// Returns the cold payload for `unit`.
    pub fn get(&self, unit: UnitId) -> Option<&ColdPayload> {
        self.payloads.get(unit.0 as usize)
    }
}

/// Structure-of-Arrays (SoA) hot control metadata for all simulation units.
///
/// Holds event-written lifecycle bounds, active segment slice handles, anchor handles,
/// and collision bitmasks—never per-tick integrated kinematic state.
#[derive(Clone, Debug, Default)]
pub struct UnitTable {
    /// Birth timestamps (`t_birth`).
    pub t_birth: Vec<SimTime>,
    /// Uninterrupted natural death timestamps (`t_raw_death`).
    pub t_raw_death: Vec<SimTime>,
    /// Event-written kill timestamps (`t_kill`, `f64::INFINITY` while unkilled).
    pub t_kill: Vec<SimTime>,
    /// Starting index into [`SegmentPool`] for each unit's contiguous timeline slice.
    pub seg_offset: Vec<u32>,
    /// Number of segments in each unit's timeline slice.
    pub seg_count: Vec<u32>,
    /// Optional parent [`AnchorId`] for each unit.
    pub anchor: Vec<Option<AnchorId>>,
    /// Bitmask identifying the unit's collision group.
    pub collision_group: Vec<u32>,
    /// Bitmask specifying which collision groups this unit interacts with.
    pub collision_mask: Vec<u32>,
    /// Per-unit entity collision & despawn policy (`Despawn`, `Pierce`, or `None`).
    pub hit_policy: Vec<HitPolicy>,
    /// Per-unit terrain/wall interaction policy (`Pass` or `Despawn`).
    pub wall_policy: Vec<WallPolicy>,
}

impl UnitTable {
    /// Creates an empty SoA unit control table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the number of registered units.
    pub fn len(&self) -> usize {
        self.t_birth.len()
    }

    /// Returns `true` if no units are registered.
    pub fn is_empty(&self) -> bool {
        self.t_birth.is_empty()
    }

    /// Reserves capacity across all SoA unit control columns for `additional` new units.
    pub fn reserve(&mut self, additional: usize) {
        self.t_birth.reserve(additional);
        self.t_raw_death.reserve(additional);
        self.t_kill.reserve(additional);
        self.seg_offset.reserve(additional);
        self.seg_count.reserve(additional);
        self.anchor.reserve(additional);
        self.collision_group.reserve(additional);
        self.collision_mask.reserve(additional);
        self.hit_policy.reserve(additional);
        self.wall_policy.reserve(additional);
    }

    /// Validates that `unit` exists and returns its dense array index.
    pub fn index(&self, unit: UnitId) -> Result<usize, CoreError> {
        let idx = unit.0 as usize;
        if idx < self.t_birth.len() {
            Ok(idx)
        } else {
            Err(CoreError::UnknownUnit(unit))
        }
    }
}
