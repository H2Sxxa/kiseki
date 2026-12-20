//! Deterministic timestamped [`HostEvent`] and append-only [`ReplayLog`] for
//! reproducible simulation replay (Axiom VII / Corollary 7.2).

use kiseki_ir::{TrajectoryPrimitive, Vec3};

use crate::environment::{
    AnalyticEnvironmentSnapshot, AnalyticSolidOp, CompositeEnvironmentSnapshot, VoxelDelta,
    VoxelEnvironmentSnapshot,
};
use crate::error::CoreError;
use crate::math::SimTime;
use crate::simulation::SimulationWorld;
use crate::storage::{SegmentHeader, UnitId};

/// Timestamped external host entity pose snapshot recorded in [`ReplayLog`] (Corollary 7.2).
///
/// Enables deterministic `homing`, `enter`/`exit` proximity sensors, and exact replay
/// without live host callbacks.
#[derive(Clone, Debug, PartialEq)]
pub struct EntitySnapshot {
    /// Opaque host entity identifier (e.g. MC entity ID, Bevy Entity bits, Godot RID).
    pub id: u64,
    /// Primary logical entity tag (e.g. `"player"` or `"sensor_target"`).
    pub tag: String,
    /// 64-bit role / IFF bitmask for O(1) `include & !exclude` tag filtering in hot loops.
    pub tag_bits: u64,
    /// World-space `f64` position at the event timestamp.
    pub position: Vec3,
    /// World-space `f64` velocity at the event timestamp.
    pub velocity: Vec3,
}

impl EntitySnapshot {
    /// Creates a tagged entity snapshot with default `id = 0` and `tag_bits = 0`.
    pub fn new(tag: impl Into<String>, position: Vec3, velocity: Vec3) -> Self {
        Self {
            id: 0,
            tag: tag.into(),
            tag_bits: 0,
            position,
            velocity,
        }
    }

    /// Attaches an opaque host entity ID and 64-bit role/IFF tag bitmask.
    pub const fn with_id_and_bits(mut self, id: u64, tag_bits: u64) -> Self {
        self.id = id;
        self.tag_bits = tag_bits;
        self
    }
}

/// Canonical alias matching `ARCHITECTURE.md` Corollary 7.2 (`ExternalInputEvent` replay log).
pub type ExternalInputEvent = HostEvent;

/// Semantic cause of a [`UnitEvent::Transition`] segment append.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionReason {
    /// Declarative `on time(...)` trajectory or appearance patch inside a `.dmk` spell.
    Timer,
    /// Declarative `on enter` / `on exit` proximity sensor trigger.
    Proximity,
    /// Declarative `on hit wall` specular reflection.
    WallReflect,
    /// Declarative `homing` target re-aiming trigger.
    Homing,
    /// Scripted redirect action from a `.world` scenario.
    WorldScript,
    /// Direct host game logic intervention (deflection, ability override, etc.).
    Host,
}

impl TransitionReason {
    /// Returns the concise category tag for UI inspection and diagnostics.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Timer => "Unit::TimerTransition",
            Self::Proximity => "Unit::ProximityTransition",
            Self::WallReflect => "Unit::WallReflect",
            Self::Homing => "Unit::Homing",
            Self::WorldScript => "Unit::ScriptTransition",
            Self::Host => "Unit::HostTransition",
        }
    }
}

/// Discrete unit lifecycle or trajectory-transition command inside [`HostEventKind::Unit`].
#[derive(Clone, Debug, PartialEq)]
pub enum UnitEvent {
    /// Writes a monotonic kill timestamp (`t_kill`) for `unit`.
    Kill {
        /// Target unit handle.
        unit: UnitId,
    },
    /// Transitions `unit` onto a new immutable trajectory/appearance segment at timestamp `t`
    /// (implemented internally via Copy-on-Time-Split).
    Transition {
        /// Target unit handle.
        unit: UnitId,
        /// Semantic cause of the transition.
        reason: TransitionReason,
        /// New closed-form trajectory active from the event timestamp.
        next_trajectory: TrajectoryPrimitive,
        /// Event-baked segment metadata and appearance program.
        next_header: Box<SegmentHeader>,
    },
}

/// Batched SDF terrain or analytical collider patch inside [`HostEventKind::Environment`].
#[derive(Clone, Debug, PartialEq)]
pub enum EnvironmentPatch {
    /// Voxel terrain edits applied atomically, incrementing `world_epoch` once.
    Voxels(Vec<VoxelDelta>),
    /// Analytical 3D solid collider insert/update/remove operations applied atomically.
    Solids(Vec<AnalyticSolidOp>),
}

/// Orthogonal domain payload of a timestamped [`HostEvent`].
#[derive(Clone, Debug, PartialEq)]
pub enum HostEventKind {
    /// Unit lifecycle (`Kill`) or trajectory/appearance transition (`Transition`).
    Unit(UnitEvent),
    /// Batched SDF terrain or collider patch (`Voxels` / `Solids`).
    Environment(EnvironmentPatch),
    /// External host entity pose observation (`EntitySnapshot`).
    Entity(EntitySnapshot),
}

/// Discrete, timestamped external host input recorded in a [`ReplayLog`] (Axiom VII / Corollary 7.2).
///
/// Events are grouped into three orthogonal domains via [`HostEventKind`]:
/// `Unit` (lifecycle/splits), `Environment` (terrain/collider patches), and `Entity` (pose snapshots).
#[derive(Clone, Debug, PartialEq)]
pub struct HostEvent {
    /// Event timestamp in global simulation seconds (`f64`).
    pub t: SimTime,
    /// Structured event payload grouped by domain.
    pub kind: HostEventKind,
}

impl HostEvent {
    /// Creates a unit-kill event at timestamp `t`.
    pub const fn kill_unit(t: SimTime, unit: UnitId) -> Self {
        Self {
            t,
            kind: HostEventKind::Unit(UnitEvent::Kill { unit }),
        }
    }

    /// Creates a host-initiated unit trajectory/appearance transition event at timestamp `t`.
    pub fn transition_unit(
        t: SimTime,
        unit: UnitId,
        next_trajectory: TrajectoryPrimitive,
        next_header: SegmentHeader,
    ) -> Self {
        Self::transition_unit_with_reason(
            t,
            unit,
            TransitionReason::Host,
            next_trajectory,
            next_header,
        )
    }

    /// Creates a unit trajectory/appearance transition event with an explicit [`TransitionReason`].
    pub fn transition_unit_with_reason(
        t: SimTime,
        unit: UnitId,
        reason: TransitionReason,
        next_trajectory: TrajectoryPrimitive,
        next_header: SegmentHeader,
    ) -> Self {
        Self {
            t,
            kind: HostEventKind::Unit(UnitEvent::Transition {
                unit,
                reason,
                next_trajectory,
                next_header: Box::new(next_header),
            }),
        }
    }

    /// Creates a batched voxel terrain patch event at timestamp `t`.
    pub const fn voxel_patch(t: SimTime, deltas: Vec<VoxelDelta>) -> Self {
        Self {
            t,
            kind: HostEventKind::Environment(EnvironmentPatch::Voxels(deltas)),
        }
    }

    /// Creates a batched analytical solid collider patch event at timestamp `t`.
    pub const fn solid_patch(t: SimTime, ops: Vec<AnalyticSolidOp>) -> Self {
        Self {
            t,
            kind: HostEventKind::Environment(EnvironmentPatch::Solids(ops)),
        }
    }

    /// Creates an external host entity pose snapshot event at timestamp `t`.
    pub const fn entity_snapshot(t: SimTime, snapshot: EntitySnapshot) -> Self {
        Self {
            t,
            kind: HostEventKind::Entity(snapshot),
        }
    }

    /// Returns the global simulation timestamp of this event.
    pub const fn timestamp(&self) -> SimTime {
        self.t
    }

    /// Returns a concise human-readable category tag for inspection and UI timelines.
    pub const fn label(&self) -> &'static str {
        match &self.kind {
            HostEventKind::Unit(UnitEvent::Kill { .. }) => "Unit::Kill",
            HostEventKind::Unit(UnitEvent::Transition { reason, .. }) => reason.label(),
            HostEventKind::Environment(EnvironmentPatch::Voxels(_)) => "Env::Voxels",
            HostEventKind::Environment(EnvironmentPatch::Solids(_)) => "Env::Solids",
            HostEventKind::Entity(_) => "Entity::Snapshot",
        }
    }
}

/// Environment snapshot capable of receiving deterministic [`ReplayLog`] terrain/solid patches.
pub trait ReplayEnvironment {
    /// Applies a batch of voxel deltas if supported by this environment.
    fn apply_replay_voxels(&mut self, _deltas: &[VoxelDelta]) {}

    /// Applies a batch of analytical solid operations if supported by this environment.
    fn apply_replay_solids(&mut self, _ops: &[AnalyticSolidOp]) {}
}

impl ReplayEnvironment for VoxelEnvironmentSnapshot {
    fn apply_replay_voxels(&mut self, deltas: &[VoxelDelta]) {
        self.apply_delta_batch(deltas);
    }
}

impl ReplayEnvironment for AnalyticEnvironmentSnapshot {
    fn apply_replay_solids(&mut self, ops: &[AnalyticSolidOp]) {
        self.apply_ops(ops);
    }
}

impl ReplayEnvironment for CompositeEnvironmentSnapshot {
    fn apply_replay_voxels(&mut self, deltas: &[VoxelDelta]) {
        self.apply_voxel_deltas(deltas);
    }

    fn apply_replay_solids(&mut self, ops: &[AnalyticSolidOp]) {
        self.apply_analytic_ops(ops);
    }
}

/// Append-only chronological log of [`HostEvent`]s enabling deterministic simulation replay.
///
/// Replaying the same `.kir` program and `ReplayLog` into a fresh `(SimulationWorld,
/// VoxelEnvironmentSnapshot)` reproduces identical trajectories, `world_epoch`,
/// `RegionVersion`s, and liveness at every timestamp.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReplayLog {
    events: Vec<HostEvent>,
}

impl ReplayLog {
    /// Creates an empty replay log.
    pub fn new() -> Self {
        Self::default()
    }

    /// Validates that `event` has a finite, monotonically non-decreasing timestamp and appends it.
    pub fn record(&mut self, event: HostEvent) -> Result<(), CoreError> {
        self.validate_next_timestamp(event.timestamp())?;
        self.events.push(event);
        Ok(())
    }

    /// Atomically validates timestamp order, applies `event` to `(world, env)`, and records it
    /// in the log only if application succeeds.
    pub fn apply_and_record<E: ReplayEnvironment>(
        &mut self,
        event: HostEvent,
        world: &mut SimulationWorld,
        env: &mut E,
    ) -> Result<(), CoreError> {
        self.validate_next_timestamp(event.timestamp())?;
        apply_event(&event, world, env)?;
        self.events.push(event);
        Ok(())
    }

    /// Replays all recorded events with `event.timestamp() <= up_to_t` in chronological order,
    /// returning the number of events applied.
    pub fn replay_up_to<E: ReplayEnvironment>(
        &self,
        world: &mut SimulationWorld,
        env: &mut E,
        up_to_t: SimTime,
    ) -> Result<usize, CoreError> {
        if !up_to_t.is_finite() {
            return Err(CoreError::NonFiniteTime {
                time: up_to_t,
                context: "ReplayLog::replay_up_to",
            });
        }
        let mut applied = 0usize;
        for event in &self.events {
            if event.timestamp() > up_to_t {
                break;
            }
            apply_event(event, world, env)?;
            applied += 1;
        }
        Ok(applied)
    }

    /// Replays all recorded events in chronological order, returning the number applied.
    pub fn replay_all<E: ReplayEnvironment>(
        &self,
        world: &mut SimulationWorld,
        env: &mut E,
    ) -> Result<usize, CoreError> {
        for event in &self.events {
            apply_event(event, world, env)?;
        }
        Ok(self.events.len())
    }

    /// Returns a read-only slice of recorded events in chronological order.
    pub fn events(&self) -> &[HostEvent] {
        &self.events
    }

    /// Returns the number of recorded events.
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// Returns `true` if no events have been recorded.
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    fn validate_next_timestamp(&self, t: SimTime) -> Result<(), CoreError> {
        if !t.is_finite() {
            return Err(CoreError::NonFiniteTime {
                time: t,
                context: "ReplayLog::record",
            });
        }
        if let Some(prev) = self.events.last().map(HostEvent::timestamp)
            && t < prev
        {
            return Err(CoreError::NonMonotonicEventTime { prev, current: t });
        }
        Ok(())
    }
}

fn apply_event<E: ReplayEnvironment>(
    event: &HostEvent,
    world: &mut SimulationWorld,
    env: &mut E,
) -> Result<(), CoreError> {
    let t = event.t;
    match &event.kind {
        HostEventKind::Unit(UnitEvent::Kill { unit }) => world.kill_unit(*unit, t),
        HostEventKind::Unit(UnitEvent::Transition {
            unit,
            next_trajectory,
            next_header,
            ..
        }) => {
            world.transition_unit(*unit, t, *next_trajectory, **next_header)?;
            Ok(())
        }
        HostEventKind::Environment(EnvironmentPatch::Voxels(deltas)) => {
            env.apply_replay_voxels(deltas);
            Ok(())
        }
        HostEventKind::Environment(EnvironmentPatch::Solids(ops)) => {
            env.apply_replay_solids(ops);
            Ok(())
        }
        HostEventKind::Entity(snapshot) => world.record_entity_snapshot(t, snapshot.clone()),
    }
}
