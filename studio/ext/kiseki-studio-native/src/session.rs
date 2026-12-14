//! Deterministic `kiseki` simulation session, `.dmk` + `.world` workspace file manager,
//! live execution line tracker, and programmable `ReplayLog` / SDF terrain sandbox.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use kiseki_core::{
    AdvancementConfig, AnalyticSolid, BindingKind, CompositeEnvironmentSnapshot, EnvironmentField,
    HostBindings, ReplayLog, SimulationWorld, Vec3, WallBarrier,
};
use kiseki_dsl::compile_dmk_to_kir;
use kiseki_ir::CURRENT_SCHEMA_VERSION;
use kiseki_lsp::{LanguageKind, diagnose_dmk, diagnose_world};
use kiseki_render::{
    CameraSnapshot, ExportBatch, KisekiEngine, LodThresholds, TerrainBarrierContext,
};

use kiseki_world::{
    CompiledWorld, WorldBindingSource, WorldCandidate, parse_world_script_diagnostics,
    resolve_world_binding,
};

/// Default bundled `.dmk` spell card used when `assets/spells/spell_demo.dmk` is absent.
pub const DEFAULT_DMK_SOURCE: &str = include_str!("../../../../assets/spells/spell_demo.dmk");

/// Default bundled `.world` scenario used when `assets/worlds/arena_demo.world` is absent.
pub const DEFAULT_WORLD_SOURCE: &str = include_str!("../../../../assets/worlds/arena_demo.world");

/// Default built-in WGSL billboard shader with procedural 2D SDF `atlas` shapes.
pub const DEFAULT_BILLBOARD_WGSL: &str = include_str!("../shaders/billboard.wgsl");

/// Default built-in WGSL line shader for analytical grid, colliders, and entity gizmos.
pub const DEFAULT_LINE_WGSL: &str = include_str!("../shaders/line.wgsl");

/// Built-in viewport bullet rendering style selectable in Studio Settings or toolbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RenderStyle {
    /// DanmakuCore-style dual-shell 3D instanced crystal meshes with Depth32Float occlusion.
    #[default]
    Mesh3d,
    /// Classic 2D camera-facing procedural SDF billboards (traditional STG look).
    Billboard2d,
}

impl RenderStyle {
    /// Lowercase tag serialized to TSX (`"3d"` or `"2d"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mesh3d => "3d",
            Self::Billboard2d => "2d",
        }
    }

    /// Parses `"2d"` / `"billboard"` as `Billboard2d`, otherwise `Mesh3d`.
    pub fn from_str_tag(s: &str) -> Self {
        if s.eq_ignore_ascii_case("2d") || s.eq_ignore_ascii_case("billboard") {
            Self::Billboard2d
        } else {
            Self::Mesh3d
        }
    }
}

/// Kind of declarative file managed in the studio workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceFileKind {
    /// Spell card script (`.dmk`).
    Dmk,
    /// Programmable world / scenario script (`.world`).
    World,
    /// Custom WGSL billboard shader (`.wgsl`).
    Wgsl,
}

impl WorkspaceFileKind {
    /// Lowercase string tag for TSX serialization.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dmk => "dmk",
            Self::World => "world",
            Self::Wgsl => "wgsl",
        }
    }

    /// Default subdirectory under `{workspace}` for this resource kind.
    pub const fn subdir(self) -> &'static str {
        match self {
            Self::Dmk => "spells",
            Self::World => "worlds",
            Self::Wgsl => "shaders",
        }
    }

    /// Canonical file extension (without leading dot) for this resource kind.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Dmk => "dmk",
            Self::World => "world",
            Self::Wgsl => "wgsl",
        }
    }

    /// Maps this workspace file kind to `kiseki-lsp`'s [`LanguageKind`], if supported.
    pub const fn lsp_language(self) -> Option<LanguageKind> {
        match self {
            Self::Dmk => Some(LanguageKind::Dmk),
            Self::World => Some(LanguageKind::World),
            Self::Wgsl => None,
        }
    }
}

/// A `.dmk`, `.world`, or `.wgsl` file managed in the studio workspace.
#[derive(Clone, Debug)]
pub struct WorkspaceFileEntry {
    /// Display file name (e.g. `spell_demo.dmk` or `arena_demo.world`).
    pub name: String,
    /// Workspace-relative POSIX path (e.g. `spells/spell_demo.dmk`).
    pub rel_path: String,
    /// File kind (`dmk`, `world`, or `wgsl`).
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
    /// Workspace `.dmk`, `.world`, and `.wgsl` files.
    pub files: Vec<WorkspaceFileEntry>,
    /// Discovered workspace root directory (`{workspace}/spells`, `worlds`, `shaders`).
    workspace_dir: PathBuf,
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
    /// Index of the active custom `.wgsl` shader (`None` = built-in `billboard.wgsl`).
    pub active_shader: Option<usize>,
    /// Monotonic revision bumped whenever the active `.wgsl` shader changes.
    pub shader_revision: u64,
    /// Whether the active `.wgsl` shader passed pre-flight structural validation.
    pub shader_valid: bool,
    /// Deterministic global simulation clock `t` (`f64`, seconds).
    pub sim_time: f64,
    /// Wall-clock timestamp of the most recent clock advancement (prevents double-ticking between GPU and UI).
    last_clock_instant: Instant,
    /// Whether playback is advancing automatically.
    pub playing: bool,
    /// Playback time-scale multiplier (e.g. `0.25`, `0.5`, `1.0`, `2.0`).
    pub playback_speed: f64,
    /// Whether the camera gently orbits during playback.
    pub auto_orbit: bool,
    /// Whether the 3D analytical ground grid is drawn.
    pub show_grid: bool,
    /// Built-in bullet rendering style (`Mesh3d` vs `Billboard2d`).
    pub render_style: RenderStyle,
    /// Camera yaw angle in radians.
    pub orbit_yaw: f64,
    /// Camera pitch angle in radians.
    pub orbit_pitch: f64,
    /// Camera orbit distance in world units.
    pub orbit_distance: f64,
    /// Camera look-at target `[x, y, z]` in world space.
    pub camera_target: [f64; 3],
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
    /// Initializes a studio session from `{workspace}/{spells,worlds,shaders}`.
    pub fn new() -> Self {
        let mut workspace_dir = PathBuf::from("assets");
        let mut files = discover_workspace_files(&workspace_dir);
        if files.is_empty() {
            workspace_dir = PathBuf::from("../assets");
            files = discover_workspace_files(&workspace_dir);
        }
        if !files.iter().any(|f| f.kind == WorkspaceFileKind::Dmk) {
            files.push(WorkspaceFileEntry {
                name: "spell_demo.dmk".to_owned(),
                rel_path: "spells/spell_demo.dmk".to_owned(),
                kind: WorkspaceFileKind::Dmk,
                path: Some(workspace_dir.join("spells").join("spell_demo.dmk")),
                content: DEFAULT_DMK_SOURCE.to_owned(),
                dirty: false,
            });
        }
        if !files.iter().any(|f| f.kind == WorkspaceFileKind::World) {
            files.push(WorkspaceFileEntry {
                name: "arena_demo.world".to_owned(),
                rel_path: "worlds/arena_demo.world".to_owned(),
                kind: WorkspaceFileKind::World,
                path: Some(workspace_dir.join("worlds").join("arena_demo.world")),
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
            workspace_dir,
            active_file: active_dmk,
            active_dmk,
            active_world: None,
            world_binding: WorldBindingSource::Empty,
            world_override: None,
            active_shader: None,
            shader_revision: 1,
            shader_valid: true,
            sim_time: 2.48,
            last_clock_instant: Instant::now(),
            playing: true,
            playback_speed: 1.0,
            auto_orbit: true,
            show_grid: true,
            render_style: RenderStyle::Mesh3d,
            orbit_yaw: 0.58,
            orbit_pitch: 0.42,
            orbit_distance: 15.5,
            camera_target: [0.0, 0.8, 0.0],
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
        session.apply_shader_for_active_dmk();
        session.compile_dmk_source(&dmk_src, true);
        session
    }

    /// Advances `sim_time` (and optional `auto_orbit`) by real elapsed wall time since the last call.
    ///
    /// Safe to call from both the high-FPS `wgpu` render thread and the UI timer without double-ticking.
    pub fn advance_clock(&mut self) {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_clock_instant)
            .as_secs_f64()
            .min(0.05);
        self.last_clock_instant = now;
        if self.playing && dt > 0.0 {
            let dur = self.telemetry.duration.max(1.0);
            let speed = self.playback_speed.clamp(0.1, 4.0);
            self.sim_time = (self.sim_time + dt * speed) % dur;
            if self.auto_orbit {
                self.orbit_yaw += dt * 0.18;
            }
        }
    }

    /// Returns the display name of the active workspace root directory.
    pub fn workspace_name(&self) -> String {
        self.workspace_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("workspace")
            .to_owned()
    }

    /// Returns the absolute project root directory (parent of `assets/` when applicable), POSIX-formatted.
    pub fn project_root_path(&self) -> String {
        let abs = fs::canonicalize(&self.workspace_dir).unwrap_or_else(|_| self.workspace_dir.clone());
        let root = if abs.file_name().and_then(|n| n.to_str()) == Some("assets") {
            abs.parent().unwrap_or(&abs)
        } else {
            &abs
        };
        let s = root.to_string_lossy().replace('\\', "/");
        s.strip_prefix("//?/").unwrap_or(&s).to_owned()
    }

    /// Returns the currently open file in the code editor.
    pub fn current_file(&self) -> &WorkspaceFileEntry {
        &self.files[self.active_file]
    }

    /// Returns the active WGSL billboard shader source (custom `.wgsl` or built-in default).
    pub fn active_shader_source(&self) -> &str {
        if let Some(idx) = self.active_shader
            && let Some(file) = self.files.get(idx)
            && file.kind == WorkspaceFileKind::Wgsl
        {
            return file.content.as_str();
        }
        DEFAULT_BILLBOARD_WGSL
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
            .map(|ev| (ev.timestamp(), ev.label()))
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
                self.apply_shader_for_active_dmk();
                self.compile_dmk_source(&src, true);
            }
            WorkspaceFileKind::World => {
                self.world_override = Some(Some(index));
                self.active_world = Some(index);
                self.world_binding = WorldBindingSource::ManualOverride;
                self.compile_world_source(&src, true);
            }
            WorkspaceFileKind::Wgsl => {
                self.active_shader = Some(index);
                self.compile_wgsl_source(&src, true);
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

    /// Creates a new starter `.dmk` spell card file in `{workspace}/spells/` and activates it.
    pub fn create_new_dmk_file(&mut self) {
        let name = self.next_unique_name(WorkspaceFileKind::Dmk, "spell_custom");
        let stem = name.trim_end_matches(".dmk");
        let content = format!(
            "// New Kiseki spell card ({name})\n\nshot azure_orb {{\n    trajectory: arc(0.0, 0.0, 0.0; 2.0; 0.0; 95.0; 0.30)\n    sdf: sphere(0.22)\n    lifetime: 5.5\n    color: 0.45, 0.78, 1.0, 1.0\n    emissive: 1.8\n    atlas: 1\n}}\n\nemitter azure_ring {{\n    repeat 20 ring(radius: 1.0, phase: 0.0, group: 1, mask: 2) {{\n        emit(azure_orb)\n    }}\n}}\n\nspell {stem} {{\n    duration: 10.0\n    phase opening {{\n        emit azure_ring(at: 0.0, repeat: 3, every: 1.2, phase_step: 12.0)\n    }}\n}}\n"
        );
        let subdir = WorkspaceFileKind::Dmk.subdir();
        let path = self.workspace_dir.join(subdir).join(&name);
        self.files.push(WorkspaceFileEntry {
            rel_path: format!("{subdir}/{name}"),
            name,
            kind: WorkspaceFileKind::Dmk,
            path: Some(path),
            content: content.clone(),
            dirty: true,
        });
        let idx = self.files.len() - 1;
        self.active_file = idx;
        self.active_dmk = idx;
        self.world_override = None;
        self.apply_world_for_active_dmk();
        self.apply_shader_for_active_dmk();
        self.compile_dmk_source(&content, true);
    }

    /// Creates a new starter `.world` scenario file in `{workspace}/worlds/` and activates it.
    pub fn create_new_world_file(&mut self) {
        let name = self.next_unique_name(WorkspaceFileKind::World, "arena_custom");
        let stem = name.trim_end_matches(".world");
        let content = format!(
            "// Programmable Kiseki World ({name})\n\nworld {stem} {{\n    voxel_box (2, 0, -2) .. (2, 1, 2)\n\n    entity player_0 {{\n        arc: (0.0, 0.9, 0.0; 3.6; 0.0; 42.0)\n    }}\n\n    at 2.00 {{\n        split nearest(player_0) -> aim(player_0, 6.0)\n    }}\n\n    at 3.50 {{\n        kill radius(player_0, 2.2)\n    }}\n}}\n"
        );
        let subdir = WorkspaceFileKind::World.subdir();
        let path = self.workspace_dir.join(subdir).join(&name);
        self.files.push(WorkspaceFileEntry {
            rel_path: format!("{subdir}/{name}"),
            name,
            kind: WorkspaceFileKind::World,
            path: Some(path),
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

    /// Creates a new starter `.wgsl` billboard shader file in `{workspace}/shaders/`.
    pub fn create_new_shader_file(&mut self) {
        let name = self.next_unique_name(WorkspaceFileKind::Wgsl, "shader_custom");
        let content = DEFAULT_BILLBOARD_WGSL.to_owned();
        let subdir = WorkspaceFileKind::Wgsl.subdir();
        let path = self.workspace_dir.join(subdir).join(&name);
        self.files.push(WorkspaceFileEntry {
            rel_path: format!("{subdir}/{name}"),
            name,
            kind: WorkspaceFileKind::Wgsl,
            path: Some(path),
            content: content.clone(),
            dirty: true,
        });
        let idx = self.files.len() - 1;
        self.active_file = idx;
        self.active_shader = Some(idx);
        self.compile_wgsl_source(&content, true);
    }

    /// Generates a unique `<prefix>_NN.<ext>` filename across existing workspace entries.
    fn next_unique_name(&self, kind: WorkspaceFileKind, prefix: &str) -> String {
        let ext = kind.extension();
        for n in 1..1000 {
            let candidate = format!("{prefix}_{n:02}.{ext}");
            if !self
                .files
                .iter()
                .any(|f| f.kind == kind && f.name.eq_ignore_ascii_case(&candidate))
            {
                return candidate;
            }
        }
        format!("{prefix}_new.{ext}")
    }

    /// Overrides the active `.wgsl` shader without switching the open editor file (`-1` = built-in).
    pub fn set_shader_override(&mut self, shader_index: i32) {
        let next = if shader_index < 0 {
            None
        } else {
            let idx = shader_index as usize;
            if idx < self.files.len() && self.files[idx].kind == WorkspaceFileKind::Wgsl {
                Some(idx)
            } else {
                return;
            }
        };
        if self.active_shader != next {
            self.active_shader = next;
            let src = self.active_shader_source().to_owned();
            let update_diags = next == Some(self.active_file);
            self.compile_wgsl_source(&src, update_diags);
        }
    }

    /// Saves a workspace file by index back to disk when a path is known.
    pub fn save_file(&mut self, index: usize) -> Result<(), String> {
        let Some(entry) = self.files.get_mut(index) else {
            return Err("file index out of range".to_owned());
        };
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

    /// Renames a workspace file in-place (preserving its subdirectory and extension).
    pub fn rename_file(&mut self, index: usize, raw_name: &str) -> Result<(), String> {
        let Some(entry) = self.files.get(index) else {
            return Err("file index out of range".to_owned());
        };
        let trimmed = raw_name.trim();
        if trimmed.is_empty()
            || trimmed.contains('/')
            || trimmed.contains('\\')
            || trimmed.contains("..")
        {
            return Err("invalid file name".to_owned());
        }
        let kind = entry.kind;
        let ext = kind.extension();
        let suffix = format!(".{ext}");
        let new_name = if trimmed.to_ascii_lowercase().ends_with(&suffix) {
            trimmed.to_owned()
        } else {
            format!("{trimmed}{suffix}")
        };
        if new_name == entry.name {
            return Ok(());
        }

        let new_path = match &entry.path {
            Some(old) => old
                .parent()
                .map_or_else(|| self.workspace_dir.join(kind.subdir()), Path::to_path_buf)
                .join(&new_name),
            None => self.workspace_dir.join(kind.subdir()).join(&new_name),
        };
        let new_rel = relative_posix_path(&self.workspace_dir, &new_path, kind, &new_name);

        if self
            .files
            .iter()
            .enumerate()
            .any(|(i, f)| i != index && f.rel_path.eq_ignore_ascii_case(&new_rel))
        {
            return Err(format!("file '{new_name}' already exists"));
        }

        if let Some(old_path) = &entry.path
            && old_path.exists()
        {
            if let Some(parent) = new_path.parent() {
                fs::create_dir_all(parent).map_err(|err| err.to_string())?;
            }
            fs::rename(old_path, &new_path).map_err(|err| err.to_string())?;
        }

        let entry = &mut self.files[index];
        entry.name = new_name;
        entry.rel_path = new_rel;
        entry.path = Some(new_path);

        if self.world_override.is_none() {
            self.apply_world_for_active_dmk();
        }
        self.apply_shader_for_active_dmk();
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }

    /// Duplicates a workspace file into the same directory with a unique `_copy` suffix.
    pub fn duplicate_file(&mut self, index: usize) -> Result<usize, String> {
        let Some(src_entry) = self.files.get(index).cloned() else {
            return Err("file index out of range".to_owned());
        };
        let ext = src_entry.kind.extension();
        let stem = src_entry
            .name
            .strip_suffix(&format!(".{ext}"))
            .unwrap_or(&src_entry.name);
        let parent_dir = src_entry
            .path
            .as_deref()
            .and_then(Path::parent)
            .map_or_else(
                || self.workspace_dir.join(src_entry.kind.subdir()),
                Path::to_path_buf,
            );

        let mut new_name = format!("{stem}_copy.{ext}");
        let mut suffix_n = 2usize;
        while self
            .files
            .iter()
            .any(|f| f.kind == src_entry.kind && f.name.eq_ignore_ascii_case(&new_name))
        {
            new_name = format!("{stem}_copy_{suffix_n}.{ext}");
            suffix_n += 1;
        }
        let new_path = parent_dir.join(&new_name);
        let new_rel = relative_posix_path(&self.workspace_dir, &new_path, src_entry.kind, &new_name);

        if let Some(parent) = new_path.parent() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        fs::write(&new_path, &src_entry.content).map_err(|err| err.to_string())?;

        self.files.push(WorkspaceFileEntry {
            name: new_name,
            rel_path: new_rel,
            kind: src_entry.kind,
            path: Some(new_path),
            content: src_entry.content,
            dirty: false,
        });
        let new_idx = self.files.len() - 1;
        self.select_file(new_idx);
        Ok(new_idx)
    }

    /// Deletes a workspace file from memory and disk, adjusting active indices safely.
    pub fn delete_file(&mut self, index: usize) -> Result<(), String> {
        let Some(target) = self.files.get(index) else {
            return Err("file index out of range".to_owned());
        };
        if target.kind == WorkspaceFileKind::Dmk
            && self
                .files
                .iter()
                .filter(|f| f.kind == WorkspaceFileKind::Dmk)
                .count()
                <= 1
        {
            return Err("cannot delete the last .dmk spell card".to_owned());
        }

        if let Some(path) = &target.path
            && path.exists()
        {
            fs::remove_file(path).map_err(|err| err.to_string())?;
        }

        let was_active_file = self.active_file == index;
        let was_active_dmk = self.active_dmk == index;
        let was_active_world = self.active_world == Some(index);
        let was_active_shader = self.active_shader == Some(index);

        self.files.remove(index);

        self.active_file = adjust_index_after_remove(self.active_file, index, self.files.len());
        self.active_dmk = if was_active_dmk {
            self.files
                .iter()
                .position(|f| f.kind == WorkspaceFileKind::Dmk)
                .unwrap_or(0)
        } else if self.active_dmk > index {
            self.active_dmk - 1
        } else {
            self.active_dmk
        };
        self.active_world = adjust_opt_index_after_remove(self.active_world, index);
        self.world_override = self
            .world_override
            .map(|inner| adjust_opt_index_after_remove(inner, index));
        self.active_shader = adjust_opt_index_after_remove(self.active_shader, index);

        if was_active_dmk || was_active_world {
            if was_active_world {
                self.world_override = None;
            }
            self.apply_world_for_active_dmk();
        }
        if was_active_dmk || was_active_shader {
            self.apply_shader_for_active_dmk();
            if was_active_shader && self.active_shader.is_none() {
                let src = self.active_shader_source().to_owned();
                self.compile_wgsl_source(&src, false);
            }
        }
        if was_active_file || was_active_dmk {
            let next_idx = if was_active_dmk {
                self.active_dmk
            } else {
                self.active_file
            };
            self.select_file(next_idx);
        } else {
            self.revision = self.revision.wrapping_add(1);
        }
        Ok(())
    }

    /// Rescans `{workspace}` recursively from disk while preserving unsaved dirty buffers.
    pub fn refresh_workspace(&mut self) {
        let active_rel = self.files.get(self.active_file).map(|f| f.rel_path.clone());
        let dmk_rel = self.files.get(self.active_dmk).map(|f| f.rel_path.clone());
        let world_rel = self
            .active_world
            .and_then(|i| self.files.get(i))
            .map(|f| f.rel_path.clone());
        let shader_rel = self
            .active_shader
            .and_then(|i| self.files.get(i))
            .map(|f| f.rel_path.clone());

        let dirty_entries: Vec<WorkspaceFileEntry> =
            self.files.iter().filter(|f| f.dirty).cloned().collect();

        let mut scanned = discover_workspace_files(&self.workspace_dir);
        for dirty in dirty_entries {
            if let Some(existing) = scanned
                .iter_mut()
                .find(|f| f.rel_path.eq_ignore_ascii_case(&dirty.rel_path))
            {
                existing.content = dirty.content;
                existing.dirty = true;
            } else {
                scanned.push(dirty);
            }
        }

        if !scanned.iter().any(|f| f.kind == WorkspaceFileKind::Dmk) {
            scanned.push(WorkspaceFileEntry {
                name: "spell_demo.dmk".to_owned(),
                rel_path: "spells/spell_demo.dmk".to_owned(),
                kind: WorkspaceFileKind::Dmk,
                path: Some(self.workspace_dir.join("spells").join("spell_demo.dmk")),
                content: DEFAULT_DMK_SOURCE.to_owned(),
                dirty: false,
            });
        }
        scanned.sort_by(|a, b| (a.kind as u8, &a.rel_path).cmp(&(b.kind as u8, &b.rel_path)));
        self.files = scanned;

        self.active_dmk = dmk_rel
            .as_deref()
            .and_then(|r| {
                self.files
                    .iter()
                    .position(|f| f.rel_path.eq_ignore_ascii_case(r))
            })
            .or_else(|| {
                self.files
                    .iter()
                    .position(|f| f.kind == WorkspaceFileKind::Dmk)
            })
            .unwrap_or(0);
        self.active_file = active_rel
            .as_deref()
            .and_then(|r| {
                self.files
                    .iter()
                    .position(|f| f.rel_path.eq_ignore_ascii_case(r))
            })
            .unwrap_or(self.active_dmk);
        self.active_world = world_rel.as_deref().and_then(|r| {
            self.files
                .iter()
                .position(|f| f.rel_path.eq_ignore_ascii_case(r))
        });
        if self.world_override.is_some() {
            self.world_override = Some(self.active_world);
        }
        self.active_shader = shader_rel.as_deref().and_then(|r| {
            self.files
                .iter()
                .position(|f| f.rel_path.eq_ignore_ascii_case(r))
        });

        self.apply_world_for_active_dmk();
        self.apply_shader_for_active_dmk();
        let src = self.files[self.active_dmk].content.clone();
        self.compile_dmk_source(&src, self.active_file == self.active_dmk);
    }

    /// Resolves `// @shader <filename>` from the active `.dmk` file (falls back to built-in WGSL).
    fn apply_shader_for_active_dmk(&mut self) {
        let directive = parse_shader_directive(&self.files[self.active_dmk].content);
        let resolved = directive.and_then(|target| {
            self.files.iter().position(|f| {
                f.kind == WorkspaceFileKind::Wgsl
                    && (f.name.eq_ignore_ascii_case(&target)
                        || f.name.trim_end_matches(".wgsl").eq_ignore_ascii_case(
                            target.trim_end_matches(".wgsl"),
                        ))
            })
        });
        if self.active_shader != resolved {
            self.active_shader = resolved;
            let src = self.active_shader_source().to_owned();
            self.compile_wgsl_source(&src, false);
        }
    }

    /// Validates a `.wgsl` shader and bumps `shader_revision` for live GPU hot-reload.
    fn compile_wgsl_source(&mut self, source: &str, update_diagnostics: bool) {
        let diags = validate_wgsl_source(source);
        self.shader_valid = diags.is_empty();
        if update_diagnostics {
            self.diagnostics = diags;
        }
        if self.shader_valid {
            self.shader_revision = self.shader_revision.wrapping_add(1);
            self.rebuild_world_and_replay();
        }
        self.revision = self.revision.wrapping_add(1);
    }

    /// Applies an edit from the `nsh` code editor and immediately recompiles `.dmk`, `.world`, or `.wgsl`.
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
                self.apply_shader_for_active_dmk();
                self.compile_dmk_source(&new_source, true);
            }
            WorkspaceFileKind::World => self.compile_world_source(&new_source, true),
            WorkspaceFileKind::Wgsl => {
                self.active_shader = Some(self.active_file);
                self.compile_wgsl_source(&new_source, true);
            }
        }
    }

    /// Saves the currently open file back to disk when a path is known.
    pub fn save_active_file(&mut self) -> Result<(), String> {
        self.save_file(self.active_file)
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
            Err(_) => {
                if update_diagnostics {
                    self.diagnostics = diagnose_dmk(source)
                        .into_iter()
                        .map(|d| CompileDiagnostic {
                            line: d.range.start.line,
                            column: d.range.start.character,
                            message: d.message,
                        })
                        .collect();
                }
            }
        }
        self.revision = self.revision.wrapping_add(1);
    }

    /// Compiles `.world` declarative source into terrain, analytical entities, and `ReplayLog`.
    fn compile_world_source(&mut self, source: &str, update_diagnostics: bool) {
        match parse_world_script_diagnostics(source) {
            Ok(compiled) => {
                if update_diagnostics {
                    self.diagnostics.clear();
                }
                self.telemetry.world_name = compiled.name.clone();
                self.compiled_world = compiled;
                self.rebuild_world_and_replay();
            }
            Err(_) => {
                if update_diagnostics {
                    self.diagnostics = diagnose_world(source)
                        .into_iter()
                        .map(|d| CompileDiagnostic {
                            line: d.range.start.line,
                            column: d.range.start.character,
                            message: d.message,
                        })
                        .collect();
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
        let host_bindings = parse_wgsl_asset_bindings(self.active_shader_source());
        let mut world = SimulationWorld::new();
        if let Err(err) = self.compiled_world.load_kir_into_world_with_bindings(
            &mut world,
            kir_bytes,
            &host_bindings,
        ) {
            if self.current_file().kind == WorkspaceFileKind::Dmk && self.diagnostics.is_empty() {
                self.diagnostics.push(CompileDiagnostic {
                    line: 0,
                    column: 0,
                    message: format!(
                        "{err} (declare '// @atlas <id> = <name>' in the active .wgsl shader)"
                    ),
                });
            }
            return;
        }
        let replay = self.compiled_world.compile_replay_log(&world);
        let mut replay_env = self.compiled_world.build_environment_at(0.0);
        if let Err(err) = replay.replay_all(&mut world, &mut replay_env)
            && self.diagnostics.is_empty()
        {
            self.diagnostics.push(CompileDiagnostic {
                line: 0,
                column: 0,
                message: format!("replay application failed: {err}"),
            });
        }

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
            WorkspaceFileKind::Wgsl => Vec::new(),
        }
    }

    /// Builds the perspective camera snapshot from the studio orbit + pan parameters.
    pub fn camera(&self, aspect: f64) -> CameraSnapshot {
        let cos_p = self.orbit_pitch.cos();
        let target = Vec3::new(
            self.camera_target[0],
            self.camera_target[1],
            self.camera_target[2],
        );
        let eye = Vec3::new(
            target.x + self.orbit_distance * cos_p * self.orbit_yaw.cos(),
            target.y + self.orbit_distance * self.orbit_pitch.sin(),
            target.z + self.orbit_distance * cos_p * self.orbit_yaw.sin(),
        );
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
            far: 240.0,
            fov_y_rad: 52.0_f64.to_radians(),
            aspect: aspect.max(0.1),
        }
    }

    /// Pans the camera look-at target in the camera's local `(right, up)` plane.
    pub fn pan_by(&mut self, dx_px: f64, dy_px: f64) {
        let cam = self.camera(1.5);
        let scale = self.orbit_distance * 0.0022;
        self.camera_target[0] += (-cam.right.x * dx_px + cam.up.x * dy_px) * scale;
        self.camera_target[1] += (-cam.right.y * dx_px + cam.up.y * dy_px) * scale;
        self.camera_target[2] += (-cam.right.z * dx_px + cam.up.z * dy_px) * scale;
        self.auto_orbit = false;
    }

    /// Applies multiplicative zoom to `orbit_distance` (`< 1.0` zooms in, `> 1.0` zooms out).
    pub fn zoom_by(&mut self, factor: f64) {
        if factor.is_finite() && factor > 0.0 {
            self.orbit_distance = (self.orbit_distance * factor).clamp(2.5, 65.0);
        }
    }

    /// Frames the camera target onto the active `.world`'s spell emission origin.
    pub fn focus_emitter(&mut self) {
        let origin = self.emitter_origin();
        self.camera_target = [origin[0], origin[1] + 0.6, origin[2]];
        self.orbit_distance = 15.0;
    }

    /// Applies a named camera preset (`"persp"`, `"top"`, or `"side"`).
    pub fn set_camera_preset(&mut self, preset: &str) {
        let origin = self.emitter_origin();
        self.camera_target = [origin[0], origin[1] + 0.6, origin[2]];
        self.auto_orbit = false;
        match preset {
            "top" => {
                self.orbit_yaw = 0.0;
                self.orbit_pitch = 1.50;
                self.orbit_distance = 18.0;
            }
            "side" => {
                self.orbit_yaw = 0.0;
                self.orbit_pitch = 0.04;
                self.orbit_distance = 16.0;
            }
            _ => {
                self.orbit_yaw = 0.58;
                self.orbit_pitch = 0.42;
                self.orbit_distance = 15.5;
            }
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

fn adjust_index_after_remove(current: usize, removed: usize, new_len: usize) -> usize {
    if new_len == 0 {
        return 0;
    }
    if current > removed {
        current - 1
    } else {
        current.min(new_len - 1)
    }
}

fn adjust_opt_index_after_remove(current: Option<usize>, removed: usize) -> Option<usize> {
    current.and_then(|idx| {
        if idx == removed {
            None
        } else if idx > removed {
            Some(idx - 1)
        } else {
            Some(idx)
        }
    })
}

fn relative_posix_path(
    root: &Path,
    path: &Path,
    kind: WorkspaceFileKind,
    name: &str,
) -> String {
    path.strip_prefix(root)
        .ok()
        .map(|p| {
            p.components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/")
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("{}/{name}", kind.subdir()))
}

fn discover_workspace_files(root: &Path) -> Vec<WorkspaceFileEntry> {
    let mut out = Vec::new();
    collect_workspace_files(root, root, &mut out);
    out.sort_by(|a, b| (a.kind as u8, &a.rel_path).cmp(&(b.kind as u8, &b.rel_path)));
    out
}

fn collect_workspace_files(root: &Path, dir: &Path, out: &mut Vec<WorkspaceFileEntry>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let is_hidden = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with('.'));
            if !is_hidden {
                collect_workspace_files(root, &path, out);
            }
            continue;
        }
        let kind = match path.extension().and_then(|e| e.to_str()) {
            Some("dmk") => WorkspaceFileKind::Dmk,
            Some("world") => WorkspaceFileKind::World,
            Some("wgsl") => WorkspaceFileKind::Wgsl,
            _ => continue,
        };
        if let Ok(content) = fs::read_to_string(&path) {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("untitled")
                .to_owned();
            let rel_path = relative_posix_path(root, &path, kind, &name);
            out.push(WorkspaceFileEntry {
                name,
                rel_path,
                kind,
                path: Some(path),
                content,
                dirty: false,
            });
        }
    }
}

fn parse_wgsl_asset_bindings(source: &str) -> HostBindings {
    let mut bindings = HostBindings::new();
    for line in source.lines() {
        let trimmed = line.trim();
        let Some(comment) = trimmed.strip_prefix("//") else {
            continue;
        };
        let Some(rest) = comment.trim().strip_prefix("@atlas") else {
            continue;
        };
        let Some((lhs, rhs)) = rest.split_once('=') else {
            continue;
        };
        if let Ok(id) = lhs.trim().parse::<u32>() {
            let symbol = rhs.trim();
            if !symbol.is_empty() {
                bindings = bindings.bind(BindingKind::Asset, symbol, f64::from(id));
            }
        }
    }
    bindings
}

fn parse_shader_directive(source: &str) -> Option<String> {
    for line in source.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("//") {
            let body = rest.trim();
            if let Some(target) = body.strip_prefix("@shader") {
                let name = target.trim();
                if !name.is_empty() {
                    return Some(name.to_owned());
                }
            }
        }
    }
    None
}

fn validate_wgsl_source(source: &str) -> Vec<CompileDiagnostic> {
    let mut diags = Vec::new();
    let mut brace_depth: i32 = 0;
    let mut paren_depth: i32 = 0;
    let mut bracket_depth: i32 = 0;
    let mut has_vertex = false;
    let mut has_fragment = false;
    let mut has_vs_main = false;
    let mut has_fs_main = false;
    let mut in_block_comment = false;

    for (line_idx, raw) in source.lines().enumerate() {
        let bytes = raw.as_bytes();
        let mut i = 0;
        let mut code_line = String::with_capacity(raw.len());
        while i < bytes.len() {
            if in_block_comment {
                if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    in_block_comment = false;
                    i += 2;
                } else {
                    i += 1;
                }
                continue;
            }
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                break;
            }
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                in_block_comment = true;
                i += 2;
                continue;
            }
            let ch = bytes[i] as char;
            code_line.push(ch);
            match ch {
                '{' => brace_depth += 1,
                '}' => {
                    brace_depth -= 1;
                    if brace_depth < 0 {
                        diags.push(CompileDiagnostic {
                            line: line_idx as u32,
                            column: i as u32,
                            message: "unexpected closing '}' in WGSL shader".to_owned(),
                        });
                        brace_depth = 0;
                    }
                }
                '(' => paren_depth += 1,
                ')' => {
                    paren_depth -= 1;
                    if paren_depth < 0 {
                        diags.push(CompileDiagnostic {
                            line: line_idx as u32,
                            column: i as u32,
                            message: "unexpected closing ')' in WGSL shader".to_owned(),
                        });
                        paren_depth = 0;
                    }
                }
                '[' => bracket_depth += 1,
                ']' => {
                    bracket_depth -= 1;
                    if bracket_depth < 0 {
                        diags.push(CompileDiagnostic {
                            line: line_idx as u32,
                            column: i as u32,
                            message: "unexpected closing ']' in WGSL shader".to_owned(),
                        });
                        bracket_depth = 0;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        if code_line.contains("@vertex") {
            has_vertex = true;
        }
        if code_line.contains("@fragment") {
            has_fragment = true;
        }
        if code_line.contains("fn vs_main") {
            has_vs_main = true;
        }
        if code_line.contains("fn fs_main") {
            has_fs_main = true;
        }
    }

    let last_line = source.lines().count().saturating_sub(1) as u32;
    if in_block_comment {
        diags.push(CompileDiagnostic {
            line: last_line,
            column: 0,
            message: "unclosed block comment '/* ... */' in WGSL shader".to_owned(),
        });
    }
    if brace_depth > 0 {
        diags.push(CompileDiagnostic {
            line: last_line,
            column: 0,
            message: format!("unclosed '{{' ({brace_depth} missing '}}') in WGSL shader"),
        });
    }
    if paren_depth > 0 {
        diags.push(CompileDiagnostic {
            line: last_line,
            column: 0,
            message: format!("unclosed '(' ({paren_depth} missing ')') in WGSL shader"),
        });
    }
    if bracket_depth > 0 {
        diags.push(CompileDiagnostic {
            line: last_line,
            column: 0,
            message: format!("unclosed '[' ({bracket_depth} missing ']') in WGSL shader"),
        });
    }
    if !has_vertex || !has_vs_main {
        diags.push(CompileDiagnostic {
            line: 0,
            column: 0,
            message: "WGSL shader must define '@vertex fn vs_main(...)'".to_owned(),
        });
    }
    if !has_fragment || !has_fs_main {
        diags.push(CompileDiagnostic {
            line: 0,
            column: 0,
            message: "WGSL shader must define '@fragment fn fs_main(...)'".to_owned(),
        });
    }
    diags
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
