//! Deterministic `kiseki` simulation session, `.dmk` + `.world` workspace file manager,
//! live execution line tracker, and programmable `ReplayLog` / SDF terrain sandbox.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use kiseki_core::{
    AdvancementConfig, AnalyticSolid, CompositeEnvironmentSnapshot, EnvironmentField, HostEvent,
    ReplayLog, SimulationWorld, Vec3, WallBarrier,
};
use kiseki_dsl::{DslError, compile_dmk_to_kir};
use kiseki_ir::CURRENT_SCHEMA_VERSION;
use kiseki_render::{
    CameraSnapshot, ExportBatch, KisekiEngine, LodThresholds, TerrainBarrierContext,
};

use kiseki_world::{
    CompiledWorld, WorldBindingSource, WorldCandidate, parse_world_script, resolve_world_binding,
};

/// Default bundled `.dmk` spell card used when `assets/spell_demo.dmk` is absent.
pub const DEFAULT_DMK_SOURCE: &str = include_str!("../../../../assets/spell_demo.dmk");

/// Default bundled `.world` scenario used when `assets/arena_demo.world` is absent.
pub const DEFAULT_WORLD_SOURCE: &str = include_str!("../../../../assets/arena_demo.world");

/// Kind of declarative file managed in the studio workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceFileKind {
    /// Spell card script (`.dmk`).
    Dmk,
    /// Programmable world / scenario script (`.world`).
    World,
}

impl WorkspaceFileKind {
    /// Lowercase string tag for TSX serialization.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dmk => "dmk",
            Self::World => "world",
        }
    }
}

/// A `.dmk` or `.world` file managed in the studio workspace.
#[derive(Clone, Debug)]
pub struct WorkspaceFileEntry {
    /// Display file name (e.g. `spell_demo.dmk` or `arena_demo.world`).
    pub name: String,
    /// File kind (`dmk` or `world`).
    pub kind: WorkspaceFileKind,
    /// Optional path on disk for saving back changes.
    pub path: Option<PathBuf>,
    /// Current source text.
    pub content: String,
    /// Whether unsaved edits exist.
    pub dirty: bool,
}

/// Parsed `emit` statement schedule extracted from `.dmk` source for live line tracking.
#[derive(Clone, Debug)]
pub struct EmitLineSchedule {
    /// 1-based line number in the `.dmk` source.
    pub line: u32,
    /// Enclosing `phase` name (or `"root"`).
    pub phase: String,
    /// Emitter identifier referenced by `emit`.
    pub emitter: String,
    /// First emission timestamp in seconds.
    pub start_t: f64,
    /// Active end timestamp in seconds (including shot lifetime estimate).
    pub end_t: f64,
    /// Approximate unit count per burst for display.
    pub burst_units: usize,
    /// Accent hex color for the live trace dot.
    pub dot_color: &'static str,
}

/// Active `.dmk` or `.world` line currently executing at timestamp `t`.
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveEmitLine {
    /// 1-based source line number.
    pub line: u32,
    /// Enclosing phase or world tag.
    pub phase: String,
    /// Emitter or world action identifier.
    pub emitter: String,
    /// Estimated active units from this line.
    pub active_units: usize,
    /// Accent dot hex color.
    pub dot_color: &'static str,
}

/// Actionable compiler diagnostic mapped to a 0-based editor line/column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompileDiagnostic {
    /// 0-based line index.
    pub line: u32,
    /// 0-based column index.
    pub column: u32,
    /// Human-readable error message with hint.
    pub message: String,
}

/// Live telemetry snapshot exposed to the UI widgets.
#[derive(Clone, Debug)]
pub struct StudioTelemetry {
    /// Total live rendered units at the current timestamp.
    pub active_units: usize,
    /// Units clamped by the SDF voxel terrain barrier (`t_wall`).
    pub wall_clamped: usize,
    /// Active solid voxel count at the current timestamp.
    pub voxel_count: usize,
    /// Proven Lipschitz upper bound `L` of the active SDF environment.
    pub lipschitz_bound: f64,
    /// Number of recorded `HostEvent`s in the `ReplayLog`.
    pub replay_events: usize,
    /// Active spell duration in seconds.
    pub duration: f64,
    /// Active compiled `.kir` schema version string.
    pub kir_version: String,
    /// Name of the active `.world` scenario.
    pub world_name: String,
}

/// Thread-safe shared handle between the `nsh` UI thread and renderers.
pub type SharedSession = Arc<Mutex<StudioSession>>;

/// Full deterministic `kiseki-studio` simulation state pairing a `.dmk` spell with a `.world` scenario.
pub struct StudioSession {
    /// Workspace `.dmk` and `.world` files.
    pub files: Vec<WorkspaceFileEntry>,
    /// Index of the file currently open in the code editor.
    pub active_file: usize,
    /// Index of the active `.dmk` spell card loaded into the kernel.
    pub active_dmk: usize,
    /// Index of the active `.world` scenario loaded into the kernel (`None` = empty world).
    pub active_world: Option<usize>,
    /// How `active_world` was bound (`directive`, `sibling`, `override`, or `empty`).
    pub world_binding: WorldBindingSource,
    /// Optional manual override (`None` = auto-resolve, `Some(None)` = forced empty, `Some(Some(i))` = forced world).
    world_override: Option<Option<usize>>,
    /// Deterministic global simulation clock `t` (`f64`, seconds).
    pub sim_time: f64,
    /// Whether playback is advancing automatically.
    pub playing: bool,
    /// Playback time-scale multiplier (e.g. `0.25`, `0.5`, `1.0`, `2.0`).
    pub playback_speed: f64,
    /// Whether the camera gently orbits during playback.
    pub auto_orbit: bool,
    /// Whether the 3D analytical ground grid is drawn.
    pub show_grid: bool,
    /// Camera yaw angle in radians.
    pub orbit_yaw: f64,
    /// Camera pitch angle in radians.
    pub orbit_pitch: f64,
    /// Camera orbit distance in world units.
    pub orbit_distance: f64,
    /// Whether programmable world entities (`player_0`, etc.) are drawn in the viewport.
    pub show_target: bool,
    /// Whether programmable SDF voxel terrain barriers are active and drawn.
    pub show_terrain: bool,
    /// Active compiler diagnostics for the currently open editor file.
    pub diagnostics: Vec<CompileDiagnostic>,
    /// Parsed `emit` schedules for live `.dmk` line highlighting.
    pub emit_schedules: Vec<EmitLineSchedule>,
    /// Latest live telemetry numbers updated on each render extraction.
    pub telemetry: StudioTelemetry,
    /// Monotonic revision counter bumped whenever `.kir`, `.world`, or replay state changes.
    pub revision: u64,

    // Deterministic kernel state
    kir_bytes: Option<Vec<u8>>,
    compiled_world: CompiledWorld,
    world: SimulationWorld,
    replay_log: ReplayLog,
    barrier: WallBarrier,
    advancement: AdvancementConfig,
    engine: KisekiEngine,
    lod_thresholds: LodThresholds,
}

impl StudioSession {
    /// Initializes a studio session from `assets/*.dmk` and `assets/*.world`.
    pub fn new() -> Self {
        let mut files = discover_workspace_files(Path::new("assets"));
        if files.is_empty() {
            files = discover_workspace_files(Path::new("../assets"));
        }
        if !files.iter().any(|f| f.kind == WorkspaceFileKind::Dmk) {
            files.push(WorkspaceFileEntry {
                name: "spell_demo.dmk".to_owned(),
                kind: WorkspaceFileKind::Dmk,
                path: Some(PathBuf::from("assets/spell_demo.dmk")),
                content: DEFAULT_DMK_SOURCE.to_owned(),
                dirty: false,
            });
        }
        if !files.iter().any(|f| f.kind == WorkspaceFileKind::World) {
            files.push(WorkspaceFileEntry {
                name: "arena_demo.world".to_owned(),
                kind: WorkspaceFileKind::World,
                path: Some(PathBuf::from("assets/arena_demo.world")),
                content: DEFAULT_WORLD_SOURCE.to_owned(),
                dirty: false,
            });
        }

        let active_dmk = files
            .iter()
            .position(|f| f.kind == WorkspaceFileKind::Dmk)
            .unwrap_or(0);

        let mut session = Self {
            files,
            active_file: active_dmk,
            active_dmk,
            active_world: None,
            world_binding: WorldBindingSource::Empty,
            world_override: None,
            sim_time: 2.48,
            playing: true,
            playback_speed: 1.0,
            auto_orbit: true,
            show_grid: true,
            orbit_yaw: 0.58,
            orbit_pitch: 0.42,
            orbit_distance: 15.5,
            show_target: true,
            show_terrain: true,
            diagnostics: Vec::new(),
            emit_schedules: Vec::new(),
            telemetry: StudioTelemetry {
                active_units: 0,
                wall_clamped: 0,
                voxel_count: 0,
                lipschitz_bound: 1.0,
                replay_events: 0,
                duration: 12.0,
                kir_version: "0.2.0".to_owned(),
                world_name: String::new(),
            },
            revision: 1,
            kir_bytes: None,
            compiled_world: CompiledWorld::default(),
            world: SimulationWorld::new(),
            replay_log: ReplayLog::new(),
            barrier: WallBarrier::new(),
            advancement: AdvancementConfig {
                max_iterations: 16,
                epsilon: 1e-4,
                normal_epsilon: 1e-3,
            },
            engine: KisekiEngine::new(),
            lod_thresholds: LodThresholds {
                high_max_dist: 28.0,
                medium_max_dist: 64.0,
                low_max_dist: 220.0,
            },
        };

        let dmk_src = session.files[active_dmk].content.clone();
        session.apply_world_for_active_dmk();
        session.compile_dmk_source(&dmk_src, true);
        session
    }

    /// Returns the currently open file in the code editor.
    pub fn current_file(&self) -> &WorkspaceFileEntry {
        &self.files[self.active_file]
    }

    /// Evaluates all programmable world entities at `self.sim_time`.
    pub fn evaluated_entities(&self) -> Vec<(String, [f64; 3])> {
        self.compiled_world
            .entities
            .iter()
            .map(|e| (e.name.clone(), e.path.eval(self.sim_time)))
            .collect()
    }

    /// Returns the primary target pose (`player_0`, or first entity) at `self.sim_time`.
    pub fn primary_target_pose(&self) -> [f64; 3] {
        if let Some(first) = self.compiled_world.entities.first() {
            first.path.eval(self.sim_time)
        } else {
            [0.0, 0.9, 0.0]
        }
    }

    /// Returns the world-space `f64` emission origin of the paired `.dmk` spell at `self.sim_time`.
    pub fn emitter_origin(&self) -> [f64; 3] {
        self.compiled_world.emitter_origin_at(self.sim_time)
    }

    /// Returns the deterministic active solid voxel coordinates at `self.sim_time`.
    pub fn current_terrain_blocks(&self) -> Vec<[i32; 3]> {
        self.compiled_world.solid_voxels_at(self.sim_time)
    }

    /// Returns the deterministic active analytical 3D solids at `self.sim_time`.
    pub fn current_solids(&self) -> Vec<(String, AnalyticSolid)> {
        self.compiled_world.solids_at(self.sim_time)
    }

    /// Returns the timestamps and labels of recorded `HostEvent`s in the `ReplayLog`.
    pub fn replay_markers(&self) -> Vec<(f64, &'static str)> {
        self.replay_log
            .events()
            .iter()
            .map(|ev| {
                let label = match ev {
                    HostEvent::KillUnit { .. } => "KillUnit",
                    HostEvent::SplitUnit { .. } => "SplitUnit",
                    HostEvent::VoxelBatch { .. } => "VoxelBatch",
                    HostEvent::SolidBatch { .. } => "SolidBatch",
                };
                (ev.timestamp(), label)
            })
            .collect()
    }

    /// Selects a `.dmk` or `.world` file by index.
    ///
    /// Selecting a `.dmk` resets any temporary world override and resolves its paired `.world`
    /// (`// @world` directive -> sibling match -> empty world). Selecting a `.world` opens it
    /// in the editor and previews it as a manual override against the active `.dmk`.
    pub fn select_file(&mut self, index: usize) {
        if index >= self.files.len() {
            return;
        }
        self.active_file = index;
        let kind = self.files[index].kind;
        let src = self.files[index].content.clone();
        match kind {
            WorkspaceFileKind::Dmk => {
                self.active_dmk = index;
                self.world_override = None;
                self.apply_world_for_active_dmk();
                self.compile_dmk_source(&src, true);
            }
            WorkspaceFileKind::World => {
                self.world_override = Some(Some(index));
                self.active_world = Some(index);
                self.world_binding = WorldBindingSource::ManualOverride;
                self.compile_world_source(&src, true);
            }
        }
    }

    /// Manually overrides or restores the active `.world` without changing the open editor file.
    ///
    /// - `world_index <= -2`: clear override and restore automatic binding for the active `.dmk`.
    /// - `world_index == -1`: override to a clean empty world (no terrain or host events).
    /// - `world_index >= 0`: override to the specified `.world` file index.
    pub fn set_world_override(&mut self, world_index: i32) {
        if world_index <= -2 {
            self.world_override = None;
        } else if world_index == -1 {
            self.world_override = Some(None);
        } else {
            let idx = world_index as usize;
            if idx < self.files.len() && self.files[idx].kind == WorkspaceFileKind::World {
                self.world_override = Some(Some(idx));
            } else {
                return;
            }
        }
        self.apply_world_for_active_dmk();
    }

    /// Resolves and applies the `.world` (or clean empty world) for the currently active `.dmk`.
    fn apply_world_for_active_dmk(&mut self) {
        if let Some(forced) = self.world_override {
            self.active_world = forced;
            self.world_binding = WorldBindingSource::ManualOverride;
        } else {
            let dmk = &self.files[self.active_dmk];
            let mut world_indices = Vec::new();
            let mut candidates = Vec::new();
            for (idx, f) in self.files.iter().enumerate() {
                if f.kind == WorkspaceFileKind::World {
                    world_indices.push(idx);
                    candidates.push(WorldCandidate {
                        path: f.path.as_deref(),
                        name: f.name.as_str(),
                    });
                }
            }
            if let Some((cand_pos, source)) =
                resolve_world_binding(dmk.path.as_deref(), &dmk.name, &dmk.content, &candidates)
            {
                self.active_world = Some(world_indices[cand_pos]);
                self.world_binding = source;
            } else {
                self.active_world = None;
                self.world_binding = WorldBindingSource::Empty;
            }
        }

        if let Some(w_idx) = self.active_world {
            let src = self.files[w_idx].content.clone();
            let update_diags = self.active_file == w_idx;
            self.compile_world_source(&src, update_diags);
        } else {
            self.compiled_world = CompiledWorld::default();
            self.telemetry.world_name.clear();
            self.rebuild_world_and_replay();
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// Creates a new starter `.dmk` spell card file and activates it.
    pub fn create_new_dmk_file(&mut self) {
        let count = self
            .files
            .iter()
            .filter(|f| f.kind == WorkspaceFileKind::Dmk)
            .count()
            + 1;
        let name = format!("spell_custom_{count:02}.dmk");
        let content = format!(
            "// New Kiseki spell card ({name})\n\nshot azure_orb {{\n    trajectory: arc(0.0, 0.0, 0.0; 2.0; 0.0; 95.0; 0.30)\n    sdf: sphere(0.22)\n    lifetime: 5.5\n    color: 0.45, 0.78, 1.0, 1.0\n    emissive: 1.8\n    atlas: 1\n}}\n\nemitter azure_ring {{\n    repeat 20 ring(radius: 1.0, phase: 0.0, group: 1, mask: 2) {{\n        emit(azure_orb)\n    }}\n}}\n\nspell custom_card_{count:02} {{\n    duration: 10.0\n    phase opening {{\n        emit azure_ring(at: 0.0, repeat: 3, every: 1.2, phase_step: 12.0)\n    }}\n}}\n"
        );
        self.files.push(WorkspaceFileEntry {
            name: name.clone(),
            kind: WorkspaceFileKind::Dmk,
            path: Some(PathBuf::from("assets").join(name)),
            content: content.clone(),
            dirty: true,
        });
        let idx = self.files.len() - 1;
        self.active_file = idx;
        self.active_dmk = idx;
        self.world_override = None;
        self.apply_world_for_active_dmk();
        self.compile_dmk_source(&content, true);
    }

    /// Creates a new starter `.world` scenario file and activates it.
    pub fn create_new_world_file(&mut self) {
        let count = self
            .files
            .iter()
            .filter(|f| f.kind == WorkspaceFileKind::World)
            .count()
            + 1;
        let name = format!("arena_custom_{count:02}.world");
        let content = format!(
            "// Programmable Kiseki World ({name})\n\nworld arena_custom_{count:02} {{\n    voxel_box (2, 0, -2) .. (2, 1, 2)\n\n    entity player_0 {{\n        arc: (0.0, 0.9, 0.0; 3.6; 0.0; 42.0)\n    }}\n\n    at 2.00 {{\n        split nearest(player_0) -> aim(player_0, 6.0)\n    }}\n\n    at 3.50 {{\n        kill radius(player_0, 2.2)\n    }}\n}}\n"
        );
        self.files.push(WorkspaceFileEntry {
            name: name.clone(),
            kind: WorkspaceFileKind::World,
            path: Some(PathBuf::from("assets").join(name)),
            content: content.clone(),
            dirty: true,
        });
        let idx = self.files.len() - 1;
        self.active_file = idx;
        self.world_override = Some(Some(idx));
        self.active_world = Some(idx);
        self.world_binding = WorldBindingSource::ManualOverride;
        self.compile_world_source(&content, true);
    }

    /// Applies an edit from the `nsh` code editor and immediately recompiles `.dmk` or `.world`.
    pub fn update_active_source(&mut self, new_source: String) {
        if self.files[self.active_file].content == new_source {
            return;
        }
        let kind = self.files[self.active_file].kind;
        self.files[self.active_file].content = new_source.clone();
        self.files[self.active_file].dirty = true;
        match kind {
            WorkspaceFileKind::Dmk => {
                if self.world_override.is_none() {
                    self.apply_world_for_active_dmk();
                }
                self.compile_dmk_source(&new_source, true);
            }
            WorkspaceFileKind::World => self.compile_world_source(&new_source, true),
        }
    }

    /// Saves the currently open file back to disk when a path is known.
    pub fn save_active_file(&mut self) -> Result<(), String> {
        let entry = &mut self.files[self.active_file];
        let Some(path) = &entry.path else {
            return Err("no disk path assigned".to_owned());
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        fs::write(path, &entry.content).map_err(|err| err.to_string())?;
        entry.dirty = false;
        Ok(())
    }

    /// Compiles `.dmk` source into `.kir` and rebuilds the simulation with the active `.world`.
    fn compile_dmk_source(&mut self, source: &str, update_diagnostics: bool) {
        self.emit_schedules = parse_emit_schedules(source);
        self.telemetry.duration = parse_spell_duration(source).unwrap_or(12.0).max(1.0);

        match compile_dmk_to_kir(source) {
            Ok(kir_bytes) => {
                if update_diagnostics {
                    self.diagnostics.clear();
                }
                self.telemetry.kir_version = format!(
                    "{}.{}.{}",
                    CURRENT_SCHEMA_VERSION.major,
                    CURRENT_SCHEMA_VERSION.minor,
                    CURRENT_SCHEMA_VERSION.patch
                );
                self.kir_bytes = Some(kir_bytes);
                self.rebuild_world_and_replay();
            }
            Err(err) => {
                if update_diagnostics {
                    let line = resolve_dsl_error_line(&err, source);
                    let hint = err.hint().unwrap_or("");
                    let message = if hint.is_empty() {
                        err.to_string()
                    } else {
                        format!("{err} ({hint})")
                    };
                    self.diagnostics = vec![CompileDiagnostic {
                        line,
                        column: 0,
                        message,
                    }];
                }
            }
        }
        self.revision = self.revision.wrapping_add(1);
    }

    /// Compiles `.world` declarative source into terrain, analytical entities, and `ReplayLog`.
    fn compile_world_source(&mut self, source: &str, update_diagnostics: bool) {
        match parse_world_script(source) {
            Ok(compiled) => {
                if update_diagnostics {
                    self.diagnostics.clear();
                }
                self.telemetry.world_name = compiled.name.clone();
                self.compiled_world = compiled;
                self.rebuild_world_and_replay();
            }
            Err(err) => {
                if update_diagnostics {
                    self.diagnostics = vec![CompileDiagnostic {
                        line: err.line().saturating_sub(1) as u32,
                        column: 0,
                        message: err.message().to_owned(),
                    }];
                }
            }
        }
        self.revision = self.revision.wrapping_add(1);
    }

    /// Rebuilds the deterministic `SimulationWorld` and compiles the `.world` `ReplayLog`.
    fn rebuild_world_and_replay(&mut self) {
        let Some(kir_bytes) = &self.kir_bytes else {
            return;
        };
        let mut world = SimulationWorld::new();
        if self
            .compiled_world
            .load_kir_into_world(&mut world, kir_bytes)
            .is_err()
        {
            return;
        }
        let replay = self.compiled_world.compile_replay_log(&world);
        let mut replay_env = self.compiled_world.build_environment_at(0.0);
        let _ = replay.replay_up_to(&mut world, &mut replay_env, f64::INFINITY);

        self.world = world;
        self.replay_log = replay;
        self.barrier = WallBarrier::new();
        self.telemetry.lipschitz_bound = replay_env.lipschitz_bound().value();
        self.telemetry.replay_events = self.replay_log.len();
    }

    /// Returns the currently executing lines for whichever file (`.dmk` or `.world`) is open.
    pub fn active_emit_lines(&self) -> Vec<ActiveEmitLine> {
        let t = self.sim_time;
        match self.current_file().kind {
            WorkspaceFileKind::Dmk => self
                .emit_schedules
                .iter()
                .filter(|s| t >= s.start_t && t <= s.end_t)
                .map(|s| ActiveEmitLine {
                    line: s.line,
                    phase: s.phase.clone(),
                    emitter: s.emitter.clone(),
                    active_units: s.burst_units,
                    dot_color: s.dot_color,
                })
                .collect(),
            WorkspaceFileKind::World => self
                .compiled_world
                .events
                .iter()
                .filter(|ev| t >= ev.t && t <= ev.t + 0.75)
                .map(|ev| ActiveEmitLine {
                    line: ev.line,
                    phase: format!("t={:.2}s", ev.t),
                    emitter: ev.action.tag().to_owned(),
                    active_units: 1,
                    dot_color: "#4ade80",
                })
                .collect(),
        }
    }

    /// Builds the perspective camera snapshot from the studio orbit parameters.
    pub fn camera(&self, aspect: f64) -> CameraSnapshot {
        let cos_p = self.orbit_pitch.cos();
        let eye = Vec3::new(
            self.orbit_distance * cos_p * self.orbit_yaw.cos(),
            self.orbit_distance * self.orbit_pitch.sin() + 1.4,
            self.orbit_distance * cos_p * self.orbit_yaw.sin(),
        );
        let target = Vec3::new(0.0, 0.8, 0.0);
        let forward = normalize_vec3(target - eye);
        let world_up = Vec3::new(0.0, 1.0, 0.0);
        let right = normalize_vec3(cross_vec3(forward, world_up));
        let up = cross_vec3(right, forward);
        CameraSnapshot {
            position: eye,
            forward,
            right,
            up,
            near: 0.1,
            far: 200.0,
            fov_y_rad: 52.0_f64.to_radians(),
            aspect: aspect.max(0.1),
        }
    }

    /// Extracts a Tier-2 [`ExportBatch`] at `self.sim_time` using dynamic `.world` SDF terrain
    /// clamping when `self.show_terrain` is enabled.
    pub fn extract_batch(&mut self, camera: &CameraSnapshot) -> ExportBatch {
        let t = self.sim_time;
        let raw_batch = self
            .engine
            .extract_export_batch(&self.world, camera, &self.lod_thresholds, t)
            .unwrap_or(ExportBatch {
                instances: Vec::new(),
            });

        let voxels_now = self.compiled_world.solid_voxels_at(t);
        let solids_now = self.compiled_world.solids_at(t);
        self.telemetry.voxel_count = voxels_now.len() + solids_now.len();

        if !self.show_terrain || (voxels_now.is_empty() && solids_now.is_empty()) {
            self.telemetry.active_units = raw_batch.instances.len();
            self.telemetry.wall_clamped = 0;
            return raw_batch;
        }

        let terrain_now: CompositeEnvironmentSnapshot = self.compiled_world.build_environment_at(t);
        self.telemetry.lipschitz_bound = terrain_now.lipschitz_bound().value();

        let mut terrain_ctx = TerrainBarrierContext {
            env: &terrain_now,
            barrier: &mut self.barrier,
            advancement: &self.advancement,
        };
        let terrain_batch = self
            .engine
            .extract_export_batch_with_terrain(
                &self.world,
                &mut terrain_ctx,
                camera,
                &self.lod_thresholds,
                t,
            )
            .unwrap_or_else(|_| raw_batch.clone());

        let clamped = raw_batch
            .instances
            .len()
            .saturating_sub(terrain_batch.instances.len());
        self.telemetry.active_units = terrain_batch.instances.len();
        self.telemetry.wall_clamped = clamped;
        terrain_batch
    }
}

impl Default for StudioSession {
    fn default() -> Self {
        Self::new()
    }
}

fn discover_workspace_files(dir: &Path) -> Vec<WorkspaceFileEntry> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let kind = match path.extension().and_then(|e| e.to_str()) {
            Some("dmk") => WorkspaceFileKind::Dmk,
            Some("world") => WorkspaceFileKind::World,
            _ => continue,
        };
        if let Ok(content) = fs::read_to_string(&path) {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("untitled")
                .to_owned();
            out.push(WorkspaceFileEntry {
                name,
                kind,
                path: Some(path),
                content,
                dirty: false,
            });
        }
    }
    out.sort_by(|a, b| (a.kind as u8, &a.name).cmp(&(b.kind as u8, &b.name)));
    out
}

fn parse_spell_duration(source: &str) -> Option<f64> {
    for line in source.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("duration:")
            && let Ok(val) = rest.trim().parse::<f64>()
        {
            return Some(val);
        }
    }
    None
}

fn parse_emit_schedules(source: &str) -> Vec<EmitLineSchedule> {
    let palette = ["#38bdf8", "#fbbf24", "#fb7185", "#4ade80", "#a78bfa"];
    let mut current_phase = "root".to_owned();
    let mut schedules = Vec::new();

    for (idx, raw) in source.lines().enumerate() {
        let line_no = (idx + 1) as u32;
        let trimmed = raw.trim();
        if let Some(rest) = trimmed.strip_prefix("phase ") {
            let phase_name = rest
                .split(|c: char| c.is_whitespace() || c == '{')
                .next()
                .unwrap_or("phase");
            current_phase = phase_name.to_owned();
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("emit ")
            && let Some(paren) = rest.find('(')
        {
            let emitter = rest[..paren].trim().to_owned();
            let args = rest[paren + 1..].trim_end_matches(')');
            let start_t = extract_named_f64(args, "at:").unwrap_or(0.0);
            let repeat = extract_named_f64(args, "repeat:").unwrap_or(1.0).max(1.0);
            let every = extract_named_f64(args, "every:").unwrap_or(0.0).max(0.0);
            let end_t = start_t + (repeat - 1.0) * every + 5.0;
            let color = palette[schedules.len() % palette.len()];
            schedules.push(EmitLineSchedule {
                line: line_no,
                phase: current_phase.clone(),
                emitter,
                start_t,
                end_t,
                burst_units: (repeat as usize) * 18,
                dot_color: color,
            });
        }
    }

    schedules
}

fn extract_named_f64(args: &str, key: &str) -> Option<f64> {
    let pos = args.find(key)?;
    let tail = &args[pos + key.len()..];
    let token = tail
        .trim_start()
        .split(|c: char| c == ',' || c == ')' || c.is_whitespace())
        .next()?;
    token.parse::<f64>().ok()
}

fn resolve_dsl_error_line(err: &DslError, source: &str) -> u32 {
    match err {
        DslError::Parse { line, .. }
        | DslError::UnknownShot { line, .. }
        | DslError::DuplicateShot { line, .. }
        | DslError::UnknownEmitter { line, .. }
        | DslError::DuplicateEmitter { line, .. }
        | DslError::DuplicateSpell { line, .. }
        | DslError::BudgetExceeded { line, .. } => line.saturating_sub(1) as u32,
        DslError::MissingField { shot, .. } => {
            let needle = format!("shot {shot}");
            source
                .lines()
                .enumerate()
                .find(|(_, l)| l.trim_start().starts_with(&needle))
                .map_or(0, |(idx, _)| idx as u32)
        }
        DslError::Ir(_) => 0,
    }
}

fn len_sq(v: Vec3) -> f64 {
    v.x * v.x + v.y * v.y + v.z * v.z
}

fn scale_vec3(v: Vec3, s: f64) -> Vec3 {
    Vec3::new(v.x * s, v.y * s, v.z * s)
}

fn normalize_vec3(v: Vec3) -> Vec3 {
    let len = len_sq(v).sqrt();
    if len > 1e-12 {
        scale_vec3(v, 1.0 / len)
    } else {
        Vec3::new(0.0, 0.0, -1.0)
    }
}

fn cross_vec3(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(
        a.y * b.z - a.z * b.y,
        a.z * b.x - a.x * b.z,
        a.x * b.y - a.y * b.x,
    )
}
