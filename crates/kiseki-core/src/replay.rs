//! Deterministic timestamped [`HostEvent`] and append-only [`ReplayLog`] for
//! reproducible simulation replay (Axiom VII / Corollary 7.2).

use kiseki_ir::TrajectoryPrimitive;

use crate::environment::{VoxelDelta, VoxelEnvironmentSnapshot};
use crate::error::CoreError;
use crate::math::SimTime;
use crate::simulation::SimulationWorld;
use crate::storage::{SegmentHeader, UnitId};

/// Discrete, timestamped external host input recorded in a [`ReplayLog`].
#[derive(Clone, Debug, PartialEq)]
pub enum HostEvent {
    /// Writes a monotonic kill timestamp (`t_kill`) for `unit`.
    KillUnit {
        /// Event timestamp in global simulation seconds.
        t: SimTime,
        /// Target unit handle.
        unit: UnitId,
    },
    /// Performs Copy-on-Time-Split on `unit` at timestamp `t`, appending an immutable segment.
    SplitUnit {
        /// Split timestamp in global simulation seconds.
        t: SimTime,
        /// Target unit handle.
        unit: UnitId,
        /// New closed-form trajectory active from `t`.
        next_trajectory: TrajectoryPrimitive,
        /// Event-baked segment metadata and appearance program.
        next_header: SegmentHeader,
    },
    /// Applies a batched voxel terrain edit at timestamp `t`, incrementing `world_epoch` once.
    VoxelBatch {
        /// Event timestamp in global simulation seconds.
        t: SimTime,
        /// Voxel edits applied atomically in this batch.
        deltas: Vec<VoxelDelta>,
    },
}

impl HostEvent {
    /// Returns the global simulation timestamp of this event.
    pub const fn timestamp(&self) -> SimTime {
        match *self {
            Self::KillUnit { t, .. } | Self::SplitUnit { t, .. } | Self::VoxelBatch { t, .. } => t,
        }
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
    pub fn apply_and_record(
        &mut self,
        event: HostEvent,
        world: &mut SimulationWorld,
        env: &mut VoxelEnvironmentSnapshot,
    ) -> Result<(), CoreError> {
        self.validate_next_timestamp(event.timestamp())?;
        apply_event(&event, world, env)?;
        self.events.push(event);
        Ok(())
    }

    /// Replays all recorded events with `event.timestamp() <= up_to_t` in chronological order,
    /// returning the number of events applied.
    pub fn replay_up_to(
        &self,
        world: &mut SimulationWorld,
        env: &mut VoxelEnvironmentSnapshot,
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
    pub fn replay_all(
        &self,
        world: &mut SimulationWorld,
        env: &mut VoxelEnvironmentSnapshot,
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

fn apply_event(
    event: &HostEvent,
    world: &mut SimulationWorld,
    env: &mut VoxelEnvironmentSnapshot,
) -> Result<(), CoreError> {
    match event {
        HostEvent::KillUnit { t, unit } => world.kill_unit(*unit, *t),
        HostEvent::SplitUnit {
            t,
            unit,
            next_trajectory,
            next_header,
        } => {
            world.split_unit(*unit, *t, *next_trajectory, *next_header)?;
            Ok(())
        }
        HostEvent::VoxelBatch { deltas, .. } => {
            env.apply_delta_batch(deltas);
            Ok(())
        }
    }
}
