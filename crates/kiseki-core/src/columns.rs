//! Immutable, append-only, 32k-chunked archetype columnar storage for 1M-scale
//! SIMD-friendly batch evaluation and lock-free parallel rendering extraction.

use kiseki_ir::{TrajectoryPrimitive, Vec3};

use crate::math::SimTime;
use crate::appearance::AppearanceProgram;
use crate::storage::{AppearanceId, AppearanceTable, SegmentHeader, SegmentId, SegmentRecord, UnitId};

/// Maximum number of units stored per archetype column chunk (fits L2/L3 cache and
/// provides natural work-stealing granularity for parallel evaluation).
pub const COLUMN_CHUNK_CAPACITY: usize = 32_768;

/// Compact per-unit metadata columns shared across every archetype chunk.
///
/// Material programs are referenced via 4-byte [`AppearanceId`] handles rather than
/// stored inline, keeping position evaluation and culling free of 80-byte material structs.
#[derive(Clone, Debug)]
pub struct ChunkMeta {
    /// Canonical [`UnitId`] back-reference.
    pub unit_id: Vec<u32>,
    /// Inclusive segment start timestamp (`t_birth`).
    pub t_start: Vec<f64>,
    /// Exclusive natural segment end timestamp (`t_raw_death`).
    pub t_end: Vec<f64>,
    /// Conservative bounding radius.
    pub radius: Vec<f64>,
    /// Deduplicated appearance program handle.
    pub appearance_id: Vec<AppearanceId>,
    /// Event-baked bounce count.
    pub bounce_count: Vec<u32>,
    /// Event-baked trigger generation.
    pub trigger_generation: Vec<u32>,
    /// Minimum `t_start` across all lanes in this chunk (for `O(1)` whole-chunk time culling).
    pub min_t_start: f64,
    /// Maximum `t_end` across all lanes in this chunk (for `O(1)` whole-chunk time culling).
    pub max_t_end: f64,
}

impl Default for ChunkMeta {
    fn default() -> Self {
        Self {
            unit_id: Vec::new(),
            t_start: Vec::new(),
            t_end: Vec::new(),
            radius: Vec::new(),
            appearance_id: Vec::new(),
            bounce_count: Vec::new(),
            trigger_generation: Vec::new(),
            min_t_start: f64::INFINITY,
            max_t_end: f64::NEG_INFINITY,
        }
    }
}

impl ChunkMeta {
    fn push(
        &mut self,
        unit_id: UnitId,
        t_start: f64,
        t_end: f64,
        header: &SegmentHeader,
        appearance_id: AppearanceId,
    ) {
        self.unit_id.push(unit_id.0);
        self.t_start.push(t_start);
        self.t_end.push(t_end);
        self.radius.push(header.bounding_radius);
        self.appearance_id.push(appearance_id);
        self.bounce_count.push(header.bounce_count);
        self.trigger_generation.push(header.trigger_generation);
        if t_start < self.min_t_start {
            self.min_t_start = t_start;
        }
        if t_end > self.max_t_end {
            self.max_t_end = t_end;
        }
    }

    /// Returns the number of entries in this chunk.
    #[inline]
    pub fn len(&self) -> usize {
        self.unit_id.len()
    }

    /// Returns `true` if this chunk has no entries.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.unit_id.is_empty()
    }
}

/// Columnar chunk for [`TrajectoryPrimitive::Static`] units.
#[derive(Clone, Debug, Default)]
pub struct StaticChunk {
    /// Shared metadata columns.
    pub meta: ChunkMeta,
    /// Origin X coordinates.
    pub ox: Vec<f64>,
    /// Origin Y coordinates.
    pub oy: Vec<f64>,
    /// Origin Z coordinates.
    pub oz: Vec<f64>,
}

/// Columnar chunk for [`TrajectoryPrimitive::Linear`] units.
#[derive(Clone, Debug, Default)]
pub struct LinearChunk {
    /// Shared metadata columns.
    pub meta: ChunkMeta,
    /// Origin X coordinates.
    pub ox: Vec<f64>,
    /// Origin Y coordinates.
    pub oy: Vec<f64>,
    /// Origin Z coordinates.
    pub oz: Vec<f64>,
    /// Constant velocity X components.
    pub vx: Vec<f64>,
    /// Constant velocity Y components.
    pub vy: Vec<f64>,
    /// Constant velocity Z components.
    pub vz: Vec<f64>,
}

/// Columnar chunk for [`TrajectoryPrimitive::ConstantAcceleration`] units.
#[derive(Clone, Debug, Default)]
pub struct AccelChunk {
    /// Shared metadata columns.
    pub meta: ChunkMeta,
    /// Origin X coordinates.
    pub ox: Vec<f64>,
    /// Origin Y coordinates.
    pub oy: Vec<f64>,
    /// Origin Z coordinates.
    pub oz: Vec<f64>,
    /// Initial velocity X components.
    pub vx: Vec<f64>,
    /// Initial velocity Y components.
    pub vy: Vec<f64>,
    /// Initial velocity Z components.
    pub vz: Vec<f64>,
    /// Constant acceleration X components.
    pub ax: Vec<f64>,
    /// Constant acceleration Y components.
    pub ay: Vec<f64>,
    /// Constant acceleration Z components.
    pub az: Vec<f64>,
}

/// Columnar chunk for [`TrajectoryPrimitive::CircularArc`] units.
#[derive(Clone, Debug, Default)]
pub struct ArcChunk {
    /// Shared metadata columns.
    pub meta: ChunkMeta,
    /// Orbital center X coordinates.
    pub cx: Vec<f64>,
    /// Orbital center Y coordinates.
    pub cy: Vec<f64>,
    /// Orbital center Z coordinates.
    pub cz: Vec<f64>,
    /// Orbital radii.
    pub orbit_radius: Vec<f64>,
    /// Initial azimuth angles in radians.
    pub initial_angle: Vec<f64>,
    /// Constant angular velocities in radians per second.
    pub angular_velocity: Vec<f64>,
    /// Constant Y-axis velocities.
    pub axial_velocity: Vec<f64>,
}

/// Columnar chunk for [`TrajectoryPrimitive::CubicHermite`] units.
#[derive(Clone, Debug, Default)]
pub struct HermiteChunk {
    /// Shared metadata columns.
    pub meta: ChunkMeta,
    /// Start position X.
    pub p0x: Vec<f64>,
    /// Start position Y.
    pub p0y: Vec<f64>,
    /// Start position Z.
    pub p0z: Vec<f64>,
    /// Start velocity X.
    pub v0x: Vec<f64>,
    /// Start velocity Y.
    pub v0y: Vec<f64>,
    /// Start velocity Z.
    pub v0z: Vec<f64>,
    /// End position X.
    pub p1x: Vec<f64>,
    /// End position Y.
    pub p1y: Vec<f64>,
    /// End position Z.
    pub p1z: Vec<f64>,
    /// End velocity X.
    pub v1x: Vec<f64>,
    /// End velocity Y.
    pub v1y: Vec<f64>,
    /// End velocity Z.
    pub v1z: Vec<f64>,
    /// Positive segment durations.
    pub duration: Vec<f64>,
}

/// Reusable per-thread scratch buffer holding branchlessly evaluated `f64` world positions
/// for one columnar chunk (up to [`COLUMN_CHUNK_CAPACITY`] entries).
#[derive(Clone, Debug, Default)]
pub struct ChunkPositionScratch {
    /// Evaluated world X coordinates.
    pub x: Vec<f64>,
    /// Evaluated world Y coordinates.
    pub y: Vec<f64>,
    /// Evaluated world Z coordinates.
    pub z: Vec<f64>,
}

impl ChunkPositionScratch {
    /// Creates an empty reusable position scratch buffer.
    pub fn new() -> Self {
        Self::default()
    }

    fn resize_for(&mut self, len: usize) {
        if self.x.len() < len {
            self.x.resize(len, 0.0);
            self.y.resize(len, 0.0);
            self.z.resize(len, 0.0);
        }
    }
}

/// Evaluated hot sample yielded by columnar batch traversal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnarSample {
    /// Canonical unit handle.
    pub unit_id: UnitId,
    /// Evaluated `f64` world-space position.
    pub world_position: Vec3,
    /// Conservative bounding radius.
    pub bounding_radius: f64,
    /// Deduplicated appearance program handle (looked up only post-cull).
    pub appearance_id: AppearanceId,
    /// Event-baked bounce count.
    pub bounce_count: u32,
    /// Event-baked trigger generation.
    pub trigger_generation: u32,
    /// Segment start timestamp (`tau = t - t_start`).
    pub t_start: SimTime,
}

/// Read-only evaluation context passed when scanning a [`ColumnChunkRef`].
#[derive(Clone, Copy, Debug)]
pub struct ChunkEvalContext<'a> {
    /// Continuous query timestamp.
    pub timestamp: SimTime,
    /// Canonical `t_kill` slice from [`crate::UnitTable`].
    pub t_kill: &'a [SimTime],
    /// Canonical `seg_count` slice from [`crate::UnitTable`].
    pub seg_count: &'a [u32],
    /// Whether any unit in the world has a recorded kill timestamp.
    pub has_kills: bool,
    /// Whether any unit in the world has undergone Copy-on-Time-Split.
    pub has_splits: bool,
}

/// Borrowed handle to any archetype columnar chunk for uniform sequential or parallel iteration.
#[derive(Clone, Copy, Debug)]
pub enum ColumnChunkRef<'a> {
    /// Static trajectory chunk.
    Static(&'a StaticChunk),
    /// Linear trajectory chunk.
    Linear(&'a LinearChunk),
    /// Constant-acceleration trajectory chunk.
    Accel(&'a AccelChunk),
    /// Circular/helical arc trajectory chunk.
    Arc(&'a ArcChunk),
    /// Cubic Hermite spline trajectory chunk.
    Hermite(&'a HermiteChunk),
}

impl<'a> ColumnChunkRef<'a> {
    /// Returns the shared metadata columns of this chunk.
    #[inline]
    pub fn meta(&self) -> &'a ChunkMeta {
        match *self {
            Self::Static(c) => &c.meta,
            Self::Linear(c) => &c.meta,
            Self::Accel(c) => &c.meta,
            Self::Arc(c) => &c.meta,
            Self::Hermite(c) => &c.meta,
        }
    }

/// Evaluates a sub-range `[base..base+len]` of this chunk into stack-local L1 tile slices.
    #[inline]
    fn eval_tile_into(
        &self,
        t: SimTime,
        base: usize,
        len: usize,
        out_x: &mut [f64],
        out_y: &mut [f64],
        out_z: &mut [f64],
    ) {
        let end = base + len;
        match *self {
            Self::Static(c) => {
                out_x[..len].copy_from_slice(&c.ox[base..end]);
                out_y[..len].copy_from_slice(&c.oy[base..end]);
                out_z[..len].copy_from_slice(&c.oz[base..end]);
            }
            Self::Linear(c) => {
                let t_start = &c.meta.t_start[base..end];
                let ox = &c.ox[base..end];
                let oy = &c.oy[base..end];
                let oz = &c.oz[base..end];
                let vx = &c.vx[base..end];
                let vy = &c.vy[base..end];
                let vz = &c.vz[base..end];
                let ox_out = &mut out_x[..len];
                let oy_out = &mut out_y[..len];
                let oz_out = &mut out_z[..len];
                for i in 0..len {
                    let tau = t - t_start[i];
                    ox_out[i] = ox[i] + vx[i] * tau;
                    oy_out[i] = oy[i] + vy[i] * tau;
                    oz_out[i] = oz[i] + vz[i] * tau;
                }
            }
            Self::Accel(c) => {
                let t_start = &c.meta.t_start[base..end];
                let ox = &c.ox[base..end];
                let oy = &c.oy[base..end];
                let oz = &c.oz[base..end];
                let vx = &c.vx[base..end];
                let vy = &c.vy[base..end];
                let vz = &c.vz[base..end];
                let ax = &c.ax[base..end];
                let ay = &c.ay[base..end];
                let az = &c.az[base..end];
                let ox_out = &mut out_x[..len];
                let oy_out = &mut out_y[..len];
                let oz_out = &mut out_z[..len];
                for i in 0..len {
                    let tau = t - t_start[i];
                    let half_t2 = 0.5 * tau * tau;
                    ox_out[i] = ox[i] + vx[i] * tau + ax[i] * half_t2;
                    oy_out[i] = oy[i] + vy[i] * tau + ay[i] * half_t2;
                    oz_out[i] = oz[i] + vz[i] * tau + az[i] * half_t2;
                }
            }
            Self::Arc(c) => {
                let t_start = &c.meta.t_start[base..end];
                let cx = &c.cx[base..end];
                let cy = &c.cy[base..end];
                let cz = &c.cz[base..end];
                let orbit_radius = &c.orbit_radius[base..end];
                let initial_angle = &c.initial_angle[base..end];
                let angular_velocity = &c.angular_velocity[base..end];
                let axial_velocity = &c.axial_velocity[base..end];
                let ox_out = &mut out_x[..len];
                let oy_out = &mut out_y[..len];
                let oz_out = &mut out_z[..len];
                for i in 0..len {
                    let tau = t - t_start[i];
                    let theta = initial_angle[i] + angular_velocity[i] * tau;
                    let (sin_t, cos_t) = theta.sin_cos();
                    let r = orbit_radius[i];
                    ox_out[i] = cx[i] + r * cos_t;
                    oy_out[i] = cy[i] + axial_velocity[i] * tau;
                    oz_out[i] = cz[i] + r * sin_t;
                }
            }
            Self::Hermite(c) => {
                let t_start = &c.meta.t_start[base..end];
                let duration = &c.duration[base..end];
                let p0x = &c.p0x[base..end];
                let p0y = &c.p0y[base..end];
                let p0z = &c.p0z[base..end];
                let v0x = &c.v0x[base..end];
                let v0y = &c.v0y[base..end];
                let v0z = &c.v0z[base..end];
                let p1x = &c.p1x[base..end];
                let p1y = &c.p1y[base..end];
                let p1z = &c.p1z[base..end];
                let v1x = &c.v1x[base..end];
                let v1y = &c.v1y[base..end];
                let v1z = &c.v1z[base..end];
                let ox_out = &mut out_x[..len];
                let oy_out = &mut out_y[..len];
                let oz_out = &mut out_z[..len];
                for i in 0..len {
                    let tau = t - t_start[i];
                    let dur = duration[i];
                    let u = tau / dur;
                    let u2 = u * u;
                    let u3 = u2 * u;
                    let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
                    let h10 = (u3 - 2.0 * u2 + u) * dur;
                    let h01 = -2.0 * u3 + 3.0 * u2;
                    let h11 = (u3 - u2) * dur;
                    ox_out[i] = p0x[i] * h00 + v0x[i] * h10 + p1x[i] * h01 + v1x[i] * h11;
                    oy_out[i] = p0y[i] * h00 + v0y[i] * h10 + p1y[i] * h01 + v1y[i] * h11;
                    oz_out[i] = p0z[i] * h00 + v0z[i] * h10 + p1z[i] * h01 + v1z[i] * h11;
                }
            }
        }
    }

    /// Evaluates world positions for every slot in this chunk into `scratch` using
    /// branchless contiguous column loops (enabling LLVM SIMD auto-vectorization).
    pub fn eval_positions_into(&self, t: SimTime, scratch: &mut ChunkPositionScratch) {
        let n = self.meta().len();
        scratch.resize_for(n);
        self.eval_tile_into(t, 0, n, &mut scratch.x, &mut scratch.y, &mut scratch.z);
    }

    /// Evaluates this chunk in L1-cache-resident 512-unit stack tiles (12 KB working set)
    /// and invokes `visitor` for every alive, non-split unit in the chunk.
    pub fn for_each_alive<F>(
        &self,
        ctx: ChunkEvalContext<'_>,
        _scratch: &mut ChunkPositionScratch,
        mut visitor: F,
    ) where
        F: FnMut(ColumnarSample),
    {
        const TILE_SIZE: usize = 512;
        let t = ctx.timestamp;
        let meta = self.meta();
        let n = meta.len();
        if n == 0 || t < meta.min_t_start || t >= meta.max_t_end {
            return;
        }

        let mut tx = [0.0f64; TILE_SIZE];
        let mut ty = [0.0f64; TILE_SIZE];
        let mut tz = [0.0f64; TILE_SIZE];

        let mut base = 0usize;
        while base < n {
            let len = (n - base).min(TILE_SIZE);
            self.eval_tile_into(t, base, len, &mut tx, &mut ty, &mut tz);

            let t_start_slice = &meta.t_start[base..base + len];
            let t_end_slice = &meta.t_end[base..base + len];
            let uid_slice = &meta.unit_id[base..base + len];
            let rad_slice = &meta.radius[base..base + len];
            let app_slice = &meta.appearance_id[base..base + len];
            let bounce_slice = &meta.bounce_count[base..base + len];
            let trig_slice = &meta.trigger_generation[base..base + len];

            for i in 0..len {
                let t_start = t_start_slice[i];
                if t < t_start || t >= t_end_slice[i] {
                    continue;
                }
                let uid = uid_slice[i];
                if ctx.has_kills && t >= ctx.t_kill[uid as usize] {
                    continue;
                }
                if ctx.has_splits && ctx.seg_count[uid as usize] != 1 {
                    continue;
                }
                visitor(ColumnarSample {
                    unit_id: UnitId(uid),
                    world_position: Vec3::new(tx[i], ty[i], tz[i]),
                    bounding_radius: rad_slice[i],
                    appearance_id: app_slice[i],
                    bounce_count: bounce_slice[i],
                    trigger_generation: trig_slice[i],
                    t_start,
                });
            }

            base += len;
        }
    }
}

/// Append-only archetype columnar store backing 1M-scale evaluation.
///
/// Unused trajectory archetypes allocate zero bytes.
#[derive(Clone, Debug, Default)]
pub struct ColumnarStore {
    static_chunks: Vec<StaticChunk>,
    linear_chunks: Vec<LinearChunk>,
    accel_chunks: Vec<AccelChunk>,
    arc_chunks: Vec<ArcChunk>,
    hermite_chunks: Vec<HermiteChunk>,
}

impl ColumnarStore {
    /// Creates an empty archetype columnar store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends an immutable unanchored single-segment unit to its matching archetype chunk
    /// and returns a tagged columnar [`SegmentId`] referencing its slot directly.
    pub fn push_unanchored(
        &mut self,
        unit_id: UnitId,
        t_start: f64,
        t_end: f64,
        trajectory: TrajectoryPrimitive,
        header: &SegmentHeader,
        appearance_id: AppearanceId,
    ) -> SegmentId {
        match trajectory {
            TrajectoryPrimitive::Static { origin } => {
                if self
                    .static_chunks
                    .last()
                    .is_none_or(|c| c.meta.len() >= COLUMN_CHUNK_CAPACITY)
                {
                    self.static_chunks.push(StaticChunk::default());
                }
                let chunk_idx = (self.static_chunks.len() - 1) as u32;
                let chunk = self
                    .static_chunks
                    .last_mut()
                    .unwrap_or_else(|| unreachable!());
                let lane = chunk.meta.len() as u16;
                chunk.meta.push(unit_id, t_start, t_end, header, appearance_id);
                chunk.ox.push(origin.x);
                chunk.oy.push(origin.y);
                chunk.oz.push(origin.z);
                SegmentId::from_columnar_slot(0, chunk_idx, lane)
            }
            TrajectoryPrimitive::Linear { origin, velocity } => {
                if self
                    .linear_chunks
                    .last()
                    .is_none_or(|c| c.meta.len() >= COLUMN_CHUNK_CAPACITY)
                {
                    self.linear_chunks.push(LinearChunk::default());
                }
                let chunk_idx = (self.linear_chunks.len() - 1) as u32;
                let chunk = self
                    .linear_chunks
                    .last_mut()
                    .unwrap_or_else(|| unreachable!());
                let lane = chunk.meta.len() as u16;
                chunk.meta.push(unit_id, t_start, t_end, header, appearance_id);
                chunk.ox.push(origin.x);
                chunk.oy.push(origin.y);
                chunk.oz.push(origin.z);
                chunk.vx.push(velocity.x);
                chunk.vy.push(velocity.y);
                chunk.vz.push(velocity.z);
                SegmentId::from_columnar_slot(1, chunk_idx, lane)
            }
            TrajectoryPrimitive::ConstantAcceleration {
                origin,
                velocity,
                acceleration,
            } => {
                if self
                    .accel_chunks
                    .last()
                    .is_none_or(|c| c.meta.len() >= COLUMN_CHUNK_CAPACITY)
                {
                    self.accel_chunks.push(AccelChunk::default());
                }
                let chunk_idx = (self.accel_chunks.len() - 1) as u32;
                let chunk = self
                    .accel_chunks
                    .last_mut()
                    .unwrap_or_else(|| unreachable!());
                let lane = chunk.meta.len() as u16;
                chunk.meta.push(unit_id, t_start, t_end, header, appearance_id);
                chunk.ox.push(origin.x);
                chunk.oy.push(origin.y);
                chunk.oz.push(origin.z);
                chunk.vx.push(velocity.x);
                chunk.vy.push(velocity.y);
                chunk.vz.push(velocity.z);
                chunk.ax.push(acceleration.x);
                chunk.ay.push(acceleration.y);
                chunk.az.push(acceleration.z);
                SegmentId::from_columnar_slot(2, chunk_idx, lane)
            }
            TrajectoryPrimitive::CircularArc {
                center,
                radius,
                initial_angle,
                angular_velocity,
                axial_velocity,
            } => {
                if self
                    .arc_chunks
                    .last()
                    .is_none_or(|c| c.meta.len() >= COLUMN_CHUNK_CAPACITY)
                {
                    self.arc_chunks.push(ArcChunk::default());
                }
                let chunk_idx = (self.arc_chunks.len() - 1) as u32;
                let chunk = self
                    .arc_chunks
                    .last_mut()
                    .unwrap_or_else(|| unreachable!());
                let lane = chunk.meta.len() as u16;
                chunk.meta.push(unit_id, t_start, t_end, header, appearance_id);
                chunk.cx.push(center.x);
                chunk.cy.push(center.y);
                chunk.cz.push(center.z);
                chunk.orbit_radius.push(radius);
                chunk.initial_angle.push(initial_angle);
                chunk.angular_velocity.push(angular_velocity);
                chunk.axial_velocity.push(axial_velocity);
                SegmentId::from_columnar_slot(3, chunk_idx, lane)
            }
            TrajectoryPrimitive::CubicHermite {
                p0,
                v0,
                p1,
                v1,
                duration,
            } => {
                if self
                    .hermite_chunks
                    .last()
                    .is_none_or(|c| c.meta.len() >= COLUMN_CHUNK_CAPACITY)
                {
                    self.hermite_chunks.push(HermiteChunk::default());
                }
                let chunk_idx = (self.hermite_chunks.len() - 1) as u32;
                let chunk = self
                    .hermite_chunks
                    .last_mut()
                    .unwrap_or_else(|| unreachable!());
                let lane = chunk.meta.len() as u16;
                chunk.meta.push(unit_id, t_start, t_end, header, appearance_id);
                chunk.p0x.push(p0.x);
                chunk.p0y.push(p0.y);
                chunk.p0z.push(p0.z);
                chunk.v0x.push(v0.x);
                chunk.v0y.push(v0.y);
                chunk.v0z.push(v0.z);
                chunk.p1x.push(p1.x);
                chunk.p1y.push(p1.y);
                chunk.p1z.push(p1.z);
                chunk.v1x.push(v1.x);
                chunk.v1y.push(v1.y);
                chunk.v1z.push(v1.z);
                chunk.duration.push(duration);
                SegmentId::from_columnar_slot(4, chunk_idx, lane)
            }
        }
    }

    /// Reconstructs an immutable [`SegmentRecord`] in `O(1)` time from a tagged columnar [`SegmentId`].
    pub fn reconstruct_record(
        &self,
        seg_id: SegmentId,
        appearances: &AppearanceTable,
    ) -> Option<SegmentRecord> {
        let (arch, chunk_idx, lane) = seg_id.to_columnar_slot()?;
        let (meta, trajectory) = match arch {
            0 => {
                let c = self.static_chunks.get(chunk_idx)?;
                if lane >= c.meta.len() {
                    return None;
                }
                (
                    &c.meta,
                    TrajectoryPrimitive::Static {
                        origin: Vec3::new(c.ox[lane], c.oy[lane], c.oz[lane]),
                    },
                )
            }
            1 => {
                let c = self.linear_chunks.get(chunk_idx)?;
                if lane >= c.meta.len() {
                    return None;
                }
                (
                    &c.meta,
                    TrajectoryPrimitive::Linear {
                        origin: Vec3::new(c.ox[lane], c.oy[lane], c.oz[lane]),
                        velocity: Vec3::new(c.vx[lane], c.vy[lane], c.vz[lane]),
                    },
                )
            }
            2 => {
                let c = self.accel_chunks.get(chunk_idx)?;
                if lane >= c.meta.len() {
                    return None;
                }
                (
                    &c.meta,
                    TrajectoryPrimitive::ConstantAcceleration {
                        origin: Vec3::new(c.ox[lane], c.oy[lane], c.oz[lane]),
                        velocity: Vec3::new(c.vx[lane], c.vy[lane], c.vz[lane]),
                        acceleration: Vec3::new(c.ax[lane], c.ay[lane], c.az[lane]),
                    },
                )
            }
            3 => {
                let c = self.arc_chunks.get(chunk_idx)?;
                if lane >= c.meta.len() {
                    return None;
                }
                (
                    &c.meta,
                    TrajectoryPrimitive::CircularArc {
                        center: Vec3::new(c.cx[lane], c.cy[lane], c.cz[lane]),
                        radius: c.orbit_radius[lane],
                        initial_angle: c.initial_angle[lane],
                        angular_velocity: c.angular_velocity[lane],
                        axial_velocity: c.axial_velocity[lane],
                    },
                )
            }
            4 => {
                let c = self.hermite_chunks.get(chunk_idx)?;
                if lane >= c.meta.len() {
                    return None;
                }
                (
                    &c.meta,
                    TrajectoryPrimitive::CubicHermite {
                        p0: Vec3::new(c.p0x[lane], c.p0y[lane], c.p0z[lane]),
                        v0: Vec3::new(c.v0x[lane], c.v0y[lane], c.v0z[lane]),
                        p1: Vec3::new(c.p1x[lane], c.p1y[lane], c.p1z[lane]),
                        v1: Vec3::new(c.v1x[lane], c.v1y[lane], c.v1z[lane]),
                        duration: c.duration[lane],
                    },
                )
            }
            _ => return None,
        };

        let appearance = appearances
            .get(meta.appearance_id[lane])
            .copied()
            .unwrap_or_else(|| AppearanceProgram::solid([1.0, 1.0, 1.0, 1.0], 1.0, 0));

        Some(SegmentRecord {
            t_start: meta.t_start[lane],
            t_end: meta.t_end[lane],
            trajectory,
            header: SegmentHeader {
                bounce_count: meta.bounce_count[lane],
                trigger_generation: meta.trigger_generation[lane],
                bounding_radius: meta.radius[lane],
                appearance,
            },
        })
    }

    /// Collects borrowed handles to all non-empty chunks across all trajectory archetypes
    /// in deterministic archetype and chunk order.
    pub fn all_chunks(&self) -> Vec<ColumnChunkRef<'_>> {
        let total = self.static_chunks.len()
            + self.linear_chunks.len()
            + self.accel_chunks.len()
            + self.arc_chunks.len()
            + self.hermite_chunks.len();
        let mut out = Vec::with_capacity(total);
        out.extend(self.static_chunks.iter().map(ColumnChunkRef::Static));
        out.extend(self.linear_chunks.iter().map(ColumnChunkRef::Linear));
        out.extend(self.accel_chunks.iter().map(ColumnChunkRef::Accel));
        out.extend(self.arc_chunks.iter().map(ColumnChunkRef::Arc));
        out.extend(self.hermite_chunks.iter().map(ColumnChunkRef::Hermite));
        out
    }

    /// Returns the total number of allocated chunks across all archetypes.
    pub fn chunk_count(&self) -> usize {
        self.static_chunks.len()
            + self.linear_chunks.len()
            + self.accel_chunks.len()
            + self.arc_chunks.len()
            + self.hermite_chunks.len()
    }
}
