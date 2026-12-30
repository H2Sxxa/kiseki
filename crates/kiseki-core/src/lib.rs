//! Pure simulation and collision kernel for kiseki.
//!
//! This crate is deliberately independent of graphics APIs, hosts, and
//! rendering backends. It owns continuous-time analytic evaluation, immutable
//! lifecycle truncation, storage layout, and unified SDF collision.

pub mod appearance;
pub mod collision;
pub mod columns;
pub mod environment;
pub mod error;
pub mod math;
pub mod replay;
pub mod simulation;
pub mod spatial;
pub mod storage;

pub use appearance::{AppearanceProgram, AppearanceState, eval_appearance, eval_appearance_program};
pub use collision::{
    AdvancementConfig, ContactHit, EntityContact, EntityContactScratch, EntityVolume, PairContact,
    WallBarrier, WallHitCacheEntry, query_entity_contacts, query_entity_contacts_direct,
    query_entity_contacts_into, resolve_pair_interactions, sweep_environment,
};
pub use columns::{
    COLUMN_CHUNK_CAPACITY, ChunkEvalContext, ChunkMeta, ChunkPositionScratch, ColumnChunkRef,
    ColumnarSample, ColumnarStore,
};
pub use environment::{
    AnalyticEnvironmentSnapshot, AnalyticSolid, AnalyticSolidOp, CompositeEnvironmentSnapshot,
    DirtyRegionIndex, DirtyRegionRecord, EnvironmentField, RegionCoord, RegionVersion, VoxelDelta,
    VoxelEnvironmentSnapshot,
};
pub use error::CoreError;
pub use kiseki_ir::{
    AppearancePatch, AttachMode, BindingKind, ColorCycle, ColorCycleMode, HitPolicy,
    LifecycleAction,
    ProximityKind, TagFilter, TrajectoryPrimitive, TriggerPatch, TriggerRule, Vec3, WallPolicy,
};
pub use math::SimTime;
pub use replay::{
    EntitySnapshot, EnvironmentPatch, ExternalInputEvent, HostEvent, HostEventKind,
    ReplayEnvironment, ReplayLog, TransitionReason, UnitEvent,
};
pub use simulation::{
    ActiveUnitSample, HostBindings, ProgramHeader, ProgramOrigin, SequentialCursor,
    SimulationWorld, SpawnUnitSpec, eval_trajectory_velocity, stream_static_kir_segments,
    stream_static_kir_segments_with_pose,
};
pub use spatial::{CellCoord, SlidingSpatialHash, SpatialIndexEntry, SpatialQueryScratch};
pub use storage::{
    AnchorId, AnchorRecord, AnchorTable, AppearanceId, AppearanceTable, ColdPayload,
    ColdSideTable, SegmentHeader, SegmentId, SegmentPool, SegmentRecord, UnitId, UnitTable,
};
