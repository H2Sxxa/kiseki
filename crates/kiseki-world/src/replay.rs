//! Deterministic `.world` scenario evaluation, environment construction, and `ReplayLog` lowering.

use std::collections::{BTreeMap, BTreeSet};

use kiseki_core::{
    AdvancementConfig, AnalyticSolid, AnalyticSolidOp, CompositeEnvironmentSnapshot, CoreError,
    EntitySnapshot, HostBindings, HostEvent, ProgramOrigin, ReplayLog, SegmentHeader, SimTime,
    SimulationWorld, TransitionReason, UnitId, Vec3, VoxelDelta, VoxelEnvironmentSnapshot,
    WallBarrier,
};
use kiseki_ir::TrajectoryPrimitive;

use crate::parser::solid_id_from_name;
use crate::{CompiledWorld, WorldAction, WorldSpawnBinding};

impl CompiledWorld {
    /// Evaluates the named entity's `f64` pose at `t`, defaulting to `[0.0, 0.9, 0.0]` if absent.
    pub fn entity_pose(&self, name: &str, t: SimTime) -> [f64; 3] {
        self.entities
            .iter()
            .find(|e| e.name == name)
            .map_or([0.0, 0.9, 0.0], |e| e.path.eval(t))
    }

    /// Returns the world-space `f64` emission origin of the paired `.dmk` spell at timestamp `t`.
    pub fn emitter_origin_at(&self, t: SimTime) -> [f64; 3] {
        match &self.spawn_binding {
            WorldSpawnBinding::WorldOrigin => [0.0, 0.0, 0.0],
            WorldSpawnBinding::FixedPos(p) => *p,
            WorldSpawnBinding::EntityBirth(name) | WorldSpawnBinding::EntityAnchor(name) => {
                self.entity_pose(name, t)
            }
        }
    }

    /// Loads a compiled `.kir` spell program into `sim` using this world's [`WorldSpawnBinding`]
    /// and an empty [`HostBindings`] set.
    pub fn load_kir_into_world(
        &self,
        sim: &mut SimulationWorld,
        kir_bytes: &[u8],
    ) -> Result<Vec<UnitId>, CoreError> {
        self.load_kir_into_world_with_bindings(sim, kir_bytes, &HostBindings::default())
    }

    /// Loads a compiled `.kir` spell program into `sim` using this world's [`WorldSpawnBinding`]
    /// and explicit host resource bindings (such as symbolic `BindingKind::Asset` mappings).
    pub fn load_kir_into_world_with_bindings(
        &self,
        sim: &mut SimulationWorld,
        kir_bytes: &[u8],
        host_bindings: &HostBindings,
    ) -> Result<Vec<UnitId>, CoreError> {
        let mut effective_bindings = host_bindings.clone();
        let mut entity_anchors = Vec::with_capacity(self.entities.len());
        for ent in &self.entities {
            let anchor_id = sim.add_anchor(None, 0.0, ent.path.to_trajectory())?;
            effective_bindings = effective_bindings
                .bind(
                    kiseki_core::BindingKind::Anchor,
                    ent.name.as_str(),
                    f64::from(anchor_id.0),
                )
                .support_tag(ent.name.as_str());
            for tag in &ent.tags {
                effective_bindings = effective_bindings.support_tag(tag.as_str());
            }
            entity_anchors.push((ent.name.as_str(), anchor_id));
        }

        let origin = match &self.spawn_binding {
            WorldSpawnBinding::WorldOrigin => ProgramOrigin::WorldOrigin,
            WorldSpawnBinding::FixedPos(p) => {
                ProgramOrigin::FixedOffset(Vec3::new(p[0], p[1], p[2]))
            }
            WorldSpawnBinding::EntityBirth(name) => entity_anchors
                .iter()
                .find(|&&(n, _)| n == *name)
                .map_or(ProgramOrigin::WorldOrigin, |&(_, id)| {
                    ProgramOrigin::BirthSampledAnchor(id)
                }),
            WorldSpawnBinding::EntityAnchor(name) => entity_anchors
                .iter()
                .find(|&&(n, _)| n == *name)
                .map_or(ProgramOrigin::WorldOrigin, |&(_, id)| {
                    ProgramOrigin::AttachedAnchor(id)
                }),
        };
        sim.load_kir_program_with_origin(kir_bytes, &effective_bindings, origin)
    }

    /// Computes the active solid voxel coordinates at timestamp `t` (deterministic forward/reverse).
    pub fn solid_voxels_at(&self, t: SimTime) -> Vec<[i32; 3]> {
        let mut set = BTreeSet::<[i32; 3]>::new();
        for d in &self.initial_voxels {
            if d.solid {
                set.insert([d.x, d.y, d.z]);
            } else {
                set.remove(&[d.x, d.y, d.z]);
            }
        }
        for ev in &self.events {
            if ev.t > t {
                break;
            }
            if let WorldAction::VoxelBox { min, max, solid } = ev.action {
                for_each_box_coord(min, max, |x, y, z| {
                    if solid {
                        set.insert([x, y, z]);
                    } else {
                        set.remove(&[x, y, z]);
                    }
                });
            }
        }
        set.into_iter().collect()
    }

    /// Computes the active analytical solids at timestamp `t` (deterministic forward/reverse).
    pub fn solids_at(&self, t: SimTime) -> Vec<(String, AnalyticSolid)> {
        let mut map = BTreeMap::<String, AnalyticSolid>::new();
        for (name, solid) in &self.initial_solids {
            map.insert(name.clone(), *solid);
        }
        for ev in &self.events {
            if ev.t > t {
                break;
            }
            match &ev.action {
                WorldAction::SolidUpsert { name, solid } => {
                    map.insert(name.clone(), *solid);
                }
                WorldAction::SolidRemove { name } => {
                    map.remove(name);
                }
                _ => {}
            }
        }
        map.into_iter().collect()
    }

    /// Builds a universal [`CompositeEnvironmentSnapshot`] combining analytical solids and
    /// optional voxel terrain changes up to `t`.
    pub fn build_environment_at(&self, t: SimTime) -> CompositeEnvironmentSnapshot {
        let mut env = CompositeEnvironmentSnapshot::new(8, 32);
        if !self.initial_solids.is_empty() {
            let ops: Vec<AnalyticSolidOp> = self
                .initial_solids
                .iter()
                .map(|(name, solid)| AnalyticSolidOp::Upsert {
                    id: solid_id_from_name(name),
                    solid: *solid,
                })
                .collect();
            env.apply_analytic_ops(&ops);
        }
        if !self.initial_voxels.is_empty() {
            env.apply_voxel_deltas(&self.initial_voxels);
        }
        for ev in &self.events {
            if ev.t > t {
                break;
            }
            match &ev.action {
                WorldAction::SolidUpsert { name, solid } => {
                    env.apply_analytic_ops(&[AnalyticSolidOp::Upsert {
                        id: solid_id_from_name(name),
                        solid: *solid,
                    }]);
                }
                WorldAction::SolidRemove { name } => {
                    env.apply_analytic_ops(&[AnalyticSolidOp::Remove {
                        id: solid_id_from_name(name),
                    }]);
                }
                WorldAction::VoxelBox { min, max, solid } => {
                    let deltas = expand_box_deltas(*min, *max, *solid);
                    env.apply_voxel_deltas(&deltas);
                }
                _ => {}
            }
        }
        env
    }

    /// Builds a [`VoxelEnvironmentSnapshot`] containing all voxel terrain changes up to `t`.
    pub fn build_terrain_at(&self, t: SimTime) -> VoxelEnvironmentSnapshot {
        let mut env = VoxelEnvironmentSnapshot::new(8, 32);
        if !self.initial_voxels.is_empty() {
            env.apply_delta_batch(&self.initial_voxels);
        }
        for ev in &self.events {
            if ev.t > t {
                break;
            }
            if let WorldAction::VoxelBox { min, max, solid } = ev.action {
                let deltas = expand_box_deltas(min, max, solid);
                env.apply_delta_batch(&deltas);
            }
        }
        env
    }

    /// Lowers all `.world` `at <t>` actions against `world` into a deterministic [`ReplayLog`].
    pub fn compile_replay_log(&self, world: &SimulationWorld) -> ReplayLog {
        let mut replay = ReplayLog::new();
        let mut sim_clone = world.clone();
        let mut env = self.build_environment_at(0.0);

        for ev in &self.events {
            self.lower_world_action(ev.t, &ev.action, &mut sim_clone, &mut env, &mut replay);
        }
        if !self.entities.is_empty() || sim_clone.has_triggers() {
            self.evaluate_entity_triggers(&mut sim_clone, &mut env, &mut replay);
        }
        replay
    }

    fn lower_world_action(
        &self,
        t: SimTime,
        action: &WorldAction,
        sim_clone: &mut SimulationWorld,
        env: &mut CompositeEnvironmentSnapshot,
        replay: &mut ReplayLog,
    ) {
        match action {
            WorldAction::SolidUpsert { name, solid } => {
                let ops = vec![AnalyticSolidOp::Upsert {
                    id: solid_id_from_name(name),
                    solid: *solid,
                }];
                record_and_replay_env(replay, HostEvent::solid_patch(t, ops), sim_clone, env, t);
            }
            WorldAction::SolidRemove { name } => {
                let ops = vec![AnalyticSolidOp::Remove {
                    id: solid_id_from_name(name),
                }];
                record_and_replay_env(replay, HostEvent::solid_patch(t, ops), sim_clone, env, t);
            }
            WorldAction::VoxelBox { min, max, solid } => {
                let deltas = expand_box_deltas(*min, *max, *solid);
                record_and_replay_env(replay, HostEvent::voxel_patch(t, deltas), sim_clone, env, t);
            }
            WorldAction::SplitNearestAim {
                source_entity,
                aim_entity,
                speed,
            } => {
                let src = self.entity_pose(source_entity, t);
                let aim = self.entity_pose(aim_entity, t);
                if let Some((unit, pos, mut next_header)) = pick_nearest_unit(sim_clone, t, src) {
                    let target = Vec3::new(aim[0], aim[1], aim[2]);
                    let delta = target - pos;
                    let len = (delta.x * delta.x + delta.y * delta.y + delta.z * delta.z).sqrt();
                    let vel = if len > 1e-6 {
                        let s = *speed / len;
                        Vec3::new(delta.x * s, delta.y * s, delta.z * s)
                    } else {
                        Vec3::new(0.0, *speed, 0.0)
                    };
                    next_header.trigger_generation =
                        next_header.trigger_generation.saturating_add(1);
                    let next_traj = TrajectoryPrimitive::Linear {
                        origin: pos,
                        velocity: vel,
                    };
                    let host_ev = HostEvent::transition_unit_with_reason(
                        t,
                        unit,
                        TransitionReason::WorldScript,
                        next_traj,
                        next_header,
                    );
                    if replay.record(host_ev).is_ok() {
                        let _ = sim_clone.transition_unit(unit, t, next_traj, next_header);
                    }
                }
            }
            WorldAction::KillNearest { entity } => {
                let center = self.entity_pose(entity, t);
                if let Some((unit, _, _)) = pick_nearest_unit(sim_clone, t, center) {
                    let host_ev = HostEvent::kill_unit(t, unit);
                    if replay.record(host_ev).is_ok() {
                        let _ = sim_clone.kill_unit(unit, t);
                    }
                }
            }
            WorldAction::KillRadius { entity, radius } => {
                let center = self.entity_pose(entity, t);
                let r2 = radius * radius;
                let mut to_kill: Vec<UnitId> = Vec::new();
                let _ = sim_clone.for_each_alive_position(t, |sample| {
                    let dx = sample.world_position.x - center[0];
                    let dy = sample.world_position.y - center[1];
                    let dz = sample.world_position.z - center[2];
                    if dx * dx + dy * dy + dz * dz <= r2 {
                        to_kill.push(sample.unit_id);
                    }
                });
                for unit in to_kill {
                    let host_ev = HostEvent::kill_unit(t, unit);
                    if replay.record(host_ev).is_ok() {
                        let _ = sim_clone.kill_unit(unit, t);
                    }
                }
            }
        }
    }

    fn evaluate_entity_triggers(
        &self,
        sim_clone: &mut SimulationWorld,
        env: &mut CompositeEnvironmentSnapshot,
        replay: &mut ReplayLog,
    ) {
        let sample_horizon = 12.0_f64;
        let dt = 0.2_f64;
        let mut t_s = 0.0_f64;
        while t_s <= sample_horizon + 1e-6 {
            for (ent_idx, ent) in self.entities.iter().enumerate() {
                let p0 = ent.path.eval(t_s);
                let p1 = ent.path.eval(t_s + 0.01);
                let vel = Vec3::new(
                    (p1[0] - p0[0]) * 100.0,
                    (p1[1] - p0[1]) * 100.0,
                    (p1[2] - p0[2]) * 100.0,
                );
                let mut bits = sim_clone.tag_bit(&ent.name);
                for tag in &ent.tags {
                    bits |= sim_clone.tag_bit(tag);
                }
                let snap = EntitySnapshot::new(
                    ent.name.as_str(),
                    Vec3::new(p0[0], p0[1], p0[2]),
                    vel,
                )
                .with_id_and_bits(ent_idx as u64, bits);
                let _ = sim_clone.record_entity_snapshot(t_s, snap);
            }
            t_s += dt;
        }
        let mut barrier = WallBarrier::new();
        let cfg = AdvancementConfig {
            max_iterations: 32,
            epsilon: 1e-3,
            normal_epsilon: 1e-3,
        };
        let _ = sim_clone.evaluate_triggers_up_to(env, &mut barrier, &cfg, sample_horizon, replay);
    }
}

fn record_and_replay_env(
    replay: &mut ReplayLog,
    ev: HostEvent,
    sim: &mut SimulationWorld,
    env: &mut CompositeEnvironmentSnapshot,
    t: SimTime,
) {
    if replay.record(ev).is_ok() {
        let _ = replay.replay_up_to(sim, env, t);
    }
}

pub(crate) fn for_each_box_coord(min: [i32; 3], max: [i32; 3], mut f: impl FnMut(i32, i32, i32)) {
    for x in min[0]..=max[0] {
        for y in min[1]..=max[1] {
            for z in min[2]..=max[2] {
                f(x, y, z);
            }
        }
    }
}

pub(crate) fn expand_box_deltas(min: [i32; 3], max: [i32; 3], solid: bool) -> Vec<VoxelDelta> {
    let mut out = Vec::new();
    for_each_box_coord(min, max, |x, y, z| {
        out.push(VoxelDelta { x, y, z, solid });
    });
    out
}

fn pick_nearest_unit(
    world: &SimulationWorld,
    t: SimTime,
    target: [f64; 3],
) -> Option<(UnitId, Vec3, SegmentHeader)> {
    let mut best: Option<(UnitId, Vec3, SegmentHeader, f64)> = None;
    let _ = world.for_each_alive_position(t, |sample| {
        let dx = sample.world_position.x - target[0];
        let dy = sample.world_position.y - target[1];
        let dz = sample.world_position.z - target[2];
        let d2 = dx * dx + dy * dy + dz * dz;
        if best.is_none_or(|(_, _, _, prev)| d2 < prev) {
            best = Some((
                sample.unit_id,
                sample.world_position,
                sample.segment.header,
                d2,
            ));
        }
    });
    best.map(|(id, pos, hdr, _)| (id, pos, hdr))
}
