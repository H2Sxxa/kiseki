//! Immutable, append-only, 32k-chunked archetype columnar storage for 1M-scale
//! SIMD-friendly batch evaluation and lock-free parallel rendering extraction.

use kiseki_ir::{TrajectoryPrimitive, Vec3};

use crate::math::SimTime;
use crate::storage::{AppearanceId, SegmentHeader, UnitId};

/// Maximum number of units stored per archetype column chunk (fits L2/L3 cache and
/// provides natural work-stealing granularity for parallel evaluation).
pub const COLUMN_CHUNK_CAPACITY: usize = 32_768;

/// Compact per-unit metadata columns shared across every archetype chunk.
///
/// Material programs are referenced via 4-byte [`AppearanceId`] handles rather than
/// stored inline, keeping position evaluation and culling free of 80-byte material structs.
#[derive(Clone, Debug, Default)]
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

    /// Evaluates world positions for every slot in this chunk into `scratch` using
    /// branchless contiguous column loops (enabling LLVM SIMD auto-vectorization).
    pub fn eval_positions_into(&self, t: SimTime, scratch: &mut ChunkPositionScratch) {
        let n = self.meta().len();
        scratch.resize_for(n);
        let out_x = &mut scratch.x[..n];
        let out_y = &mut scratch.y[..n];
        let out_z = &mut scratch.z[..n];

        match *self {
            Self::Static(c) => {
                out_x.copy_from_slice(&c.ox[..n]);
                out_y.copy_from_slice(&c.oy[..n]);
                out_z.copy_from_slice(&c.oz[..n]);
            }
            Self::Linear(c) => {
                let t_start = &c.meta.t_start[..n];
                let ox = &c.ox[..n];
                let oy = &c.oy[..n];
                let oz = &c.oz[..n];
                let vx = &c.vx[..n];
                let vy = &c.vy[..n];
                let vz = &c.vz[..n];
                for i in 0..n {
                    let tau = t - t_start[i];
                    out_x[i] = ox[i] + vx[i] * tau;
                    out_y[i] = oy[i] + vy[i] * tau;
                    out_z[i] = oz[i] + vz[i] * tau;
                }
            }
            Self::Accel(c) => {
                let t_start = &c.meta.t_start[..n];
                let ox = &c.ox[..n];
                let oy = &c.oy[..n];
                let oz = &c.oz[..n];
                let vx = &c.vx[..n];
                let vy = &c.vy[..n];
                let vz = &c.vz[..n];
                let ax = &c.ax[..n];
                let ay = &c.ay[..n];
                let az = &c.az[..n];
                for i in 0..n {
                    let tau = t - t_start[i];
                    let half_t2 = 0.5 * tau * tau;
                    out_x[i] = ox[i] + vx[i] * tau + ax[i] * half_t2;
                    out_y[i] = oy[i] + vy[i] * tau + ay[i] * half_t2;
                    out_z[i] = oz[i] + vz[i] * tau + az[i] * half_t2;
                }
            }
            Self::Arc(c) => {
                let t_start = &c.meta.t_start[..n];
                for i in 0..n {
                    let tau = t - t_start[i];
                    let theta = c.initial_angle[i] + c.angular_velocity[i] * tau;
                    let (sin_t, cos_t) = theta.sin_cos();
                    let r = c.orbit_radius[i];
                    out_x[i] = c.cx[i] + r * cos_t;
                    out_y[i] = c.cy[i] + c.axial_velocity[i] * tau;
                    out_z[i] = c.cz[i] + r * sin_t;
                }
            }
            Self::Hermite(c) => {
                let t_start = &c.meta.t_start[..n];
                for i in 0..n {
                    let tau = t - t_start[i];
                    let dur = c.duration[i];
                    let u = tau / dur;
                    let u2 = u * u;
                    let u3 = u2 * u;
                    let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
                    let h10 = (u3 - 2.0 * u2 + u) * dur;
                    let h01 = -2.0 * u3 + 3.0 * u2;
                    let h11 = (u3 - u2) * dur;
                    out_x[i] = c.p0x[i] * h00 + c.v0x[i] * h10 + c.p1x[i] * h01 + c.v1x[i] * h11;
                    out_y[i] = c.p0y[i] * h00 + c.v0y[i] * h10 + c.p1y[i] * h01 + c.v1y[i] * h11;
                    out_z[i] = c.p0z[i] * h00 + c.v0z[i] * h10 + c.p1z[i] * h01 + c.v1z[i] * h11;
                }
            }
        }
    }

    /// Evaluates this chunk into `scratch` and invokes `visitor` for every alive,
    /// non-split unit in the chunk.
    pub fn for_each_alive<F>(
        &self,
        ctx: ChunkEvalContext<'_>,
        scratch: &mut ChunkPositionScratch,
        mut visitor: F,
    ) where
        F: FnMut(ColumnarSample),
    {
        let t = ctx.timestamp;
        self.eval_positions_into(t, scratch);
        let meta = self.meta();
        let n = meta.len();
        let xs = &scratch.x[..n];
        let ys = &scratch.y[..n];
        let zs = &scratch.z[..n];

        for i in 0..n {
            let t_start = meta.t_start[i];
            if t < t_start || t >= meta.t_end[i] {
                continue;
            }
            let uid = meta.unit_id[i];
            if ctx.has_kills && t >= ctx.t_kill[uid as usize] {
                continue;
            }
            if ctx.has_splits && ctx.seg_count[uid as usize] != 1 {
                continue;
            }
            visitor(ColumnarSample {
                unit_id: UnitId(uid),
                world_position: Vec3::new(xs[i], ys[i], zs[i]),
                bounding_radius: meta.radius[i],
                appearance_id: meta.appearance_id[i],
                bounce_count: meta.bounce_count[i],
                trigger_generation: meta.trigger_generation[i],
                t_start,
            });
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

    /// Appends an immutable unanchored single-segment unit to its matching archetype chunk.
    pub fn push_unanchored(
        &mut self,
        unit_id: UnitId,
        t_start: f64,
        t_end: f64,
        trajectory: TrajectoryPrimitive,
        header: &SegmentHeader,
        appearance_id: AppearanceId,
    ) {
        match trajectory {
            TrajectoryPrimitive::Static { origin } => {
                if self
                    .static_chunks
                    .last()
                    .is_none_or(|c| c.meta.len() >= COLUMN_CHUNK_CAPACITY)
                {
                    self.static_chunks.push(StaticChunk::default());
                }
                let chunk = self
                    .static_chunks
                    .last_mut()
                    .unwrap_or_else(|| unreachable!());
                chunk.meta.push(unit_id, t_start, t_end, header, appearance_id);
                chunk.ox.push(origin.x);
                chunk.oy.push(origin.y);
                chunk.oz.push(origin.z);
            }
            TrajectoryPrimitive::Linear { origin, velocity } => {
                if self
                    .linear_chunks
                    .last()
                    .is_none_or(|c| c.meta.len() >= COLUMN_CHUNK_CAPACITY)
                {
                    self.linear_chunks.push(LinearChunk::default());
                }
                let chunk = self
                    .linear_chunks
                    .last_mut()
                    .unwrap_or_else(|| unreachable!());
                chunk.meta.push(unit_id, t_start, t_end, header, appearance_id);
                chunk.ox.push(origin.x);
                chunk.oy.push(origin.y);
                chunk.oz.push(origin.z);
                chunk.vx.push(velocity.x);
                chunk.vy.push(velocity.y);
                chunk.vz.push(velocity.z);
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
                let chunk = self
                    .accel_chunks
                    .last_mut()
                    .unwrap_or_else(|| unreachable!());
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
                let chunk = self
                    .arc_chunks
                    .last_mut()
                    .unwrap_or_else(|| unreachable!());
                chunk.meta.push(unit_id, t_start, t_end, header, appearance_id);
                chunk.cx.push(center.x);
                chunk.cy.push(center.y);
                chunk.cz.push(center.z);
                chunk.orbit_radius.push(radius);
                chunk.initial_angle.push(initial_angle);
                chunk.angular_velocity.push(angular_velocity);
                chunk.axial_velocity.push(axial_velocity);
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
                let chunk = self
                    .hermite_chunks
                    .last_mut()
                    .unwrap_or_else(|| unreachable!());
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
            }
        }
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
