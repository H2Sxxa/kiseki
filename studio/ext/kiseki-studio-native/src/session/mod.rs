//! Deterministic `kiseki` simulation session, `.dmk` + `.world` workspace file manager,
//! live execution line tracker, and programmable `ReplayLog` / SDF terrain sandbox.

mod camera;
mod workspace;
mod workspace_ops;

#[cfg(not(target_arch = "wasm32"))]
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use nsh_core::time::Instant;

use kiseki_core::{
    AdvancementConfig, AnalyticSolid, BindingKind, CompositeEnvironmentSnapshot, EnvironmentField,
    ReplayLog, SimulationWorld, WallBarrier,
};
use kiseki_dsl::{DslError, MemoryModuleResolver, ModuleResolver, compile_dmk_to_kir_with_resolver};
use kiseki_ir::{CURRENT_SCHEMA_VERSION, KirProgram};
use kiseki_lsp::diagnostics::{dmk_diagnostic, recover_dmk_diagnostics};
use kiseki_render::{
    CameraSnapshot, ExportBatch, KisekiEngine, LodThresholds, TerrainBarrierContext,
};

use kiseki_world::{
    CompiledWorld, WorldAction, WorldBindingSource, WorldCandidate, parse_world_script_diagnostics,
    resolve_world_binding,
};

use crate::config::AccelerationMode;
use crate::directives::{PreviewDirectives, parse_preview_directives, resolve_directive_path};
use crate::textures::{
    CUSTOM_TEXTURE_ATLAS_BASE, CustomTextureAsset, MAX_CUSTOM_TEXTURES, decode_png_rgba,
};
use crate::wgsl::parse_wgsl_asset_bindings;
use workspace::{discover_workspace_assets, discover_workspace_files};
use workspace_ops::discover_workspace_dirs;

pub use workspace::{WorkspaceFileEntry, WorkspaceFileKind};

/// Default bundled `.dmk` spell card used when `assets/spells/starter.dmk` is absent.
pub const DEFAULT_DMK_SOURCE: &str = include_str!("../../../../../assets/spells/starter.dmk");

/// Default bundled `.world` scenario used when `assets/worlds/arena_demo.world` is absent.
pub const DEFAULT_WORLD_SOURCE: &str = include_str!("../../../../../assets/worlds/arena_demo.world");

/// Default built-in WGSL billboard shader with procedural 2D SDF `atlas` shapes.
pub const DEFAULT_BILLBOARD_WGSL: &str = include_str!("../../shaders/billboard.wgsl");

/// Default built-in WGSL line shader for analytical grid, colliders, and entity gizmos.
pub const DEFAULT_LINE_WGSL: &str = include_str!("../../shaders/line.wgsl");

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

impl From<lsp_types::Diagnostic> for CompileDiagnostic {
    fn from(diagnostic: lsp_types::Diagnostic) -> Self {
        Self {
            line: diagnostic.range.start.line,
            column: diagnostic.range.start.character,
            message: diagnostic.message,
        }
    }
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

/// Preparation path used by the most recently rendered viewport frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum InstancePath {
    Idle,
    Cpu,
    Gpu,
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RendererStatus {
    pub device: String,
    pub backend: String,
    pub compute_supported: bool,
    pub path: InstancePath,
}

/// Visible instances and the matching terrain overlays for one render timestamp.
pub struct SceneBatch {
    pub batch: ExportBatch,
    pub blocks: Arc<[[i32; 3]]>,
    pub solids: Arc<[(String, AnalyticSolid)]>,
}

struct TerrainSnapshot {
    event_count: usize,
    blocks: Arc<[[i32; 3]]>,
    solids: Arc<[(String, AnalyticSolid)]>,
    environment: CompositeEnvironmentSnapshot,
}

/// Full deterministic `kiseki-studio` simulation state pairing a `.dmk` spell with a `.world` scenario.
pub struct StudioSession {
    /// Workspace `.dmk`, `.world`, and `.wgsl` files.
    pub files: Vec<WorkspaceFileEntry>,
    /// Workspace-relative POSIX paths of discovered `.png` texture assets.
    pub assets: Vec<String>,
    /// Workspace-relative POSIX paths of all discovered directories (including empty ones).
    pub dirs: Vec<String>,
    /// Active workspace root directory (`{workspace}/spells`, `worlds`, `shaders`).
    workspace_dir: PathBuf,
    /// Whether an explicit workspace (or demo sandbox) is currently open.
    pub has_workspace: bool,
    /// Whether the active workspace is the built-in demo sandbox rather than a user folder.
    pub is_demo_workspace: bool,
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
    /// Whether the center spell emitter origin anchor crosshair is rendered.
    pub show_emitter: bool,
    pub acceleration_mode: AccelerationMode,
    pub renderer_status: Option<RendererStatus>,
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
    /// Monotonic revision counter bumped strictly when `self.world` is rebuilt.
    pub world_revision: u64,
    /// Decoded custom PNG textures referenced by `// @texture` directives in the active `.dmk`.
    pub custom_textures: Arc<[CustomTextureAsset]>,
    /// Monotonic revision counter bumped whenever `custom_textures` changes.
    pub texture_revision: u64,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) last_fs_poll: Instant,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) last_fs_fingerprint: u64,
    delete_undo_stack: Vec<workspace_ops::DeletedSnapshot>,

    // The draft is immediately available to completions and saves. Only the current
    // document can have a pending compile or a pending multi-error recovery.
    draft_pending: bool,
    recovery_error: Option<DslError>,

    // Deterministic kernel state
    kir_bytes: Option<Vec<u8>>,
    active_directives: PreviewDirectives,
    rebuild_pending: bool,
    terrain: Option<TerrainSnapshot>,
    compiled_world: CompiledWorld,
    compiled_world_source: Option<String>,
    world: SimulationWorld,
    replay_log: ReplayLog,
    barrier: WallBarrier,
    advancement: AdvancementConfig,
    engine: KisekiEngine,
    lod_thresholds: LodThresholds,
}

impl StudioSession {
    /// Initializes a studio session from an optional persisted workspace directory.
    ///
    /// On desktop, when `initial_dir` is `None` or no longer exists on disk, the session starts
    /// with `has_workspace = false` so the Welcome/Onboarding screen lets the user choose a folder.
    pub fn new(initial_dir: Option<PathBuf>) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let (workspace_dir, has_workspace, is_demo_workspace, mut files) = match initial_dir {
            Some(dir) if dir.is_dir() => {
                let discovered = discover_workspace_files(&dir);
                (dir, true, false, discovered)
            }
            _ => (PathBuf::from("demo"), false, true, Vec::new()),
        };
        #[cfg(target_arch = "wasm32")]
        let (workspace_dir, has_workspace, is_demo_workspace, mut files) = {
            let _ = initial_dir;
            let dir = PathBuf::from("assets");
            let discovered = discover_workspace_files(&dir).unwrap_or_else(|err| {
                crate::browser::report_error(err);
                Vec::new()
            });
            (dir, true, false, discovered)
        };
        if !files.iter().any(|f| f.kind == WorkspaceFileKind::Dmk) {
            files.push(WorkspaceFileEntry {
                name: "starter.dmk".to_owned(),
                rel_path: "spells/starter.dmk".to_owned(),
                kind: WorkspaceFileKind::Dmk,
                path: if has_workspace && !is_demo_workspace {
                    Some(workspace_dir.join("spells").join("starter.dmk"))
                } else {
                    None
                },
                content: DEFAULT_DMK_SOURCE.to_owned(),
                dirty: false,
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        if is_demo_workspace && !files.iter().any(|f| f.kind == WorkspaceFileKind::World) {
            files.push(WorkspaceFileEntry {
                name: "arena_demo.world".to_owned(),
                rel_path: "worlds/arena_demo.world".to_owned(),
                kind: WorkspaceFileKind::World,
                path: None,
                content: DEFAULT_WORLD_SOURCE.to_owned(),
                dirty: false,
            });
        }

        let active_dmk = files
            .iter()
            .position(|f| f.kind == WorkspaceFileKind::Dmk)
            .unwrap_or(0);

        let assets = if has_workspace && !is_demo_workspace {
            discover_workspace_assets(&workspace_dir)
        } else {
            Vec::new()
        };
        let dirs = if has_workspace && !is_demo_workspace {
            discover_workspace_dirs(&workspace_dir)
        } else {
            Vec::new()
        };
        let mut session = Self {
            files,
            assets,
            dirs,
            workspace_dir,
            has_workspace,
            is_demo_workspace,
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
            playing: has_workspace,
            playback_speed: 1.0,
            auto_orbit: true,
            show_grid: true,
            show_emitter: true,
            acceleration_mode: AccelerationMode::Auto,
            renderer_status: None,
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
                kir_version: CURRENT_SCHEMA_VERSION.to_string(),
                world_name: String::new(),
            },
            revision: 1,
            world_revision: 1,
            custom_textures: Arc::from([]),
            texture_revision: 1,
            #[cfg(not(target_arch = "wasm32"))]
            last_fs_poll: Instant::now(),
            #[cfg(not(target_arch = "wasm32"))]
            last_fs_fingerprint: 0,
            delete_undo_stack: Vec::new(),
            draft_pending: false,
            recovery_error: None,
            kir_bytes: None,
            active_directives: PreviewDirectives::default(),
            rebuild_pending: false,
            terrain: None,
            compiled_world: CompiledWorld::default(),
            compiled_world_source: None,
            world: SimulationWorld::new(),
            replay_log: ReplayLog::new(),
            barrier: WallBarrier::new(),
            advancement: AdvancementConfig {
                max_iterations: 64,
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
        session.compile_dmk_source(&dmk_src, true);
        session.recover_diagnostics();
        session.sync_fs_fingerprint();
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
        if self.is_demo_workspace {
            return "Demo".to_owned();
        }
        self.workspace_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("workspace")
            .to_owned()
    }

    /// Returns the normalized path of the active workspace directory.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn workspace_path_string(&self) -> String {
        if !self.has_workspace {
            return String::new();
        }
        if self.is_demo_workspace {
            return "demo".to_owned();
        }
        let abs = fs::canonicalize(&self.workspace_dir).unwrap_or_else(|_| self.workspace_dir.clone());
        let s = abs.to_string_lossy().replace('\\', "/");
        s.strip_prefix("//?/").unwrap_or(&s).to_owned()
    }

    #[cfg(target_arch = "wasm32")]
    pub fn workspace_path_string(&self) -> String {
        "browser".to_owned()
    }

    /// Opens an existing local directory as the active workspace.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_workspace_dir(&mut self, dir: PathBuf) -> Result<String, String> {
        if !dir.is_dir() {
            return Err(format!("directory not found: {}", dir.display()));
        }
        let canonical = fs::canonicalize(&dir).unwrap_or(dir);
        let mut files = discover_workspace_files(&canonical);
        if !files.iter().any(|f| f.kind == WorkspaceFileKind::Dmk) {
            files.push(WorkspaceFileEntry {
                name: "starter.dmk".to_owned(),
                rel_path: "spells/starter.dmk".to_owned(),
                kind: WorkspaceFileKind::Dmk,
                path: Some(canonical.join("spells").join("starter.dmk")),
                content: DEFAULT_DMK_SOURCE.to_owned(),
                dirty: true,
            });
        }
        self.load_workspace_entries(canonical, files, false);
        Ok(self.workspace_path_string())
    }

    /// Creates `{dir}/{spells,worlds,shaders}` with starter files if empty, then opens it.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn create_workspace_dir(&mut self, dir: PathBuf) -> Result<String, String> {
        fs::create_dir_all(dir.join("spells")).map_err(|e| format!("create spells/: {e}"))?;
        fs::create_dir_all(dir.join("worlds")).map_err(|e| format!("create worlds/: {e}"))?;
        fs::create_dir_all(dir.join("shaders")).map_err(|e| format!("create shaders/: {e}"))?;
        let existing = discover_workspace_files(&dir);
        if !existing.iter().any(|f| f.kind == WorkspaceFileKind::Dmk) {
            fs::write(dir.join("spells").join("starter.dmk"), DEFAULT_DMK_SOURCE)
                .map_err(|e| format!("write starter spell: {e}"))?;
        }
        if !existing.iter().any(|f| f.kind == WorkspaceFileKind::World) {
            fs::write(dir.join("worlds").join("arena_demo.world"), DEFAULT_WORLD_SOURCE)
                .map_err(|e| format!("write starter world: {e}"))?;
        }
        self.open_workspace_dir(dir)
    }

    /// Opens the built-in demo sandbox (uses bundled `assets/` if present, else in-memory demo).
    pub fn open_demo_workspace(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        let (dir, mut files) = {
            let mut candidate = PathBuf::from("assets");
            let mut found = discover_workspace_files(&candidate);
            if found.is_empty() {
                candidate = PathBuf::from("../assets");
                found = discover_workspace_files(&candidate);
            }
            (candidate, found)
        };
        #[cfg(target_arch = "wasm32")]
        let (dir, mut files) = {
            let dir = PathBuf::from("assets");
            let files = discover_workspace_files(&dir).unwrap_or_default();
            (dir, files)
        };

        if !files.iter().any(|f| f.kind == WorkspaceFileKind::Dmk) {
            files.push(WorkspaceFileEntry {
                name: "starter.dmk".to_owned(),
                rel_path: "spells/starter.dmk".to_owned(),
                kind: WorkspaceFileKind::Dmk,
                path: None,
                content: DEFAULT_DMK_SOURCE.to_owned(),
                dirty: false,
            });
        }
        if !files.iter().any(|f| f.kind == WorkspaceFileKind::World) {
            files.push(WorkspaceFileEntry {
                name: "arena_demo.world".to_owned(),
                rel_path: "worlds/arena_demo.world".to_owned(),
                kind: WorkspaceFileKind::World,
                path: None,
                content: DEFAULT_WORLD_SOURCE.to_owned(),
                dirty: false,
            });
        }
        self.load_workspace_entries(dir, files, true);
    }

    /// Leaves the active workspace and returns to the unopened Welcome state.
    pub fn close_workspace(&mut self) {
        self.has_workspace = false;
        self.playing = false;
        self.revision = self.revision.saturating_add(1);
    }

    fn load_workspace_entries(
        &mut self,
        dir: PathBuf,
        files: Vec<WorkspaceFileEntry>,
        is_demo: bool,
    ) {
        let active_dmk = files
            .iter()
            .position(|f| f.kind == WorkspaceFileKind::Dmk)
            .unwrap_or(0);
        self.workspace_dir = dir;
        self.files = files;
        self.assets = if is_demo {
            Vec::new()
        } else {
            discover_workspace_assets(&self.workspace_dir)
        };
        self.dirs = if is_demo {
            Vec::new()
        } else {
            discover_workspace_dirs(&self.workspace_dir)
        };
        self.has_workspace = true;
        self.is_demo_workspace = is_demo;
        self.active_file = active_dmk;
        self.active_dmk = active_dmk;
        self.active_world = None;
        self.world_binding = WorldBindingSource::Empty;
        self.world_override = None;
        self.active_shader = None;
        self.shader_revision = self.shader_revision.saturating_add(1);
        self.shader_valid = true;
        self.sim_time = 2.48;
        self.last_clock_instant = Instant::now();
        self.playing = true;
        self.draft_pending = false;
        self.recovery_error = None;
        self.delete_undo_stack.clear();
        let dmk_src = self.files[active_dmk].content.clone();
        self.compile_dmk_source(&dmk_src, true);
        self.recover_diagnostics();
        self.sync_fs_fingerprint();
        self.revision = self.revision.saturating_add(1);
    }

    /// Returns the absolute project root directory (parent of `assets/` when applicable), POSIX-formatted.
    #[cfg(not(target_arch = "wasm32"))]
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

    #[cfg(target_arch = "wasm32")]
    pub fn project_root_path(&self) -> String {
        "browser".to_owned()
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
    /// Resets the deterministic simulation clock to `0.0` without changing play/pause state.
    pub(super) fn reset_sim_clock(&mut self) {
        self.sim_time = 0.0;
        self.last_clock_instant = Instant::now();
    }

    pub fn select_file(&mut self, index: usize) {
        if index >= self.files.len() {
            return;
        }
        self.finish_edit();
        self.active_file = index;
        let kind = self.files[index].kind;
        let src = self.files[index].content.clone();
        match kind {
            WorkspaceFileKind::Dmk => {
                if is_dmk_library_source(&src)
                    && self.active_dmk < self.files.len()
                    && self.active_dmk != index
                {
                    // Opening a shared library `.dmk` (without `main`) keeps the active spell
                    // preview running in the 3D viewport while validating the library file.
                    self.validate_dmk_library(&src, &self.files[index].rel_path.clone());
                } else {
                    let switched_dmk = self.active_dmk != index;
                    self.active_dmk = index;
                    if switched_dmk {
                        self.reset_sim_clock();
                    }
                    self.world_override = None;
                    self.compile_dmk_source(&src, true);
                    self.recover_diagnostics();
                }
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
    fn resolve_active_world(&mut self) {
        if let Some(forced) = self.world_override {
            if forced.is_some_and(|idx| idx >= self.files.len()) {
                self.world_override = None;
            } else {
                self.active_world = forced;
                self.world_binding = WorldBindingSource::ManualOverride;
                return;
            }
        }
        {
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
    }

    fn apply_world_for_active_dmk(&mut self) {
        self.resolve_active_world();
        if let Some(w_idx) = self.active_world {
            let src = self.files[w_idx].content.clone();
            let update_diags = self.active_file == w_idx;
            self.compile_world_source(&src, update_diags);
        } else {
            self.compiled_world = CompiledWorld::default();
            self.compiled_world_source = None;
            self.telemetry.world_name.clear();
            self.rebuild_world_and_replay();
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// Record the new buffer without scheduling a full workspace snapshot.
    pub fn edit_source(&mut self, source: String) {
        let file = &mut self.files[self.active_file];
        if file.content == source {
            return;
        }
        file.content = source;
        file.dirty = true;
        self.draft_pending = true;
        self.recovery_error = None;
        self.diagnostics.clear();
    }

    pub fn compile_draft(&mut self) {
        if !std::mem::take(&mut self.draft_pending) {
            return;
        }
        let source = self.current_file().content.clone();
        match self.current_file().kind {
            WorkspaceFileKind::Dmk => {
                if self.active_file != self.active_dmk
                    && self.active_dmk < self.files.len()
                    && is_dmk_library_source(&source)
                {
                    let lib_rel = self.current_file().rel_path.clone();
                    if self.validate_dmk_library(&source, &lib_rel) {
                        let active_src = self.files[self.active_dmk].content.clone();
                        self.compile_dmk_source(&active_src, false);
                    }
                } else {
                    self.compile_dmk_source(&source, true);
                }
            }
            WorkspaceFileKind::World => self.compile_world_source(&source, true),
            WorkspaceFileKind::Wgsl => {
                self.active_shader = Some(self.active_file);
                self.compile_wgsl_source(&source, true);
            }
        }
    }

    fn finish_edit(&mut self) {
        self.compile_draft();
        self.recovery_error = None;
    }

    pub fn recover_diagnostics(&mut self) {
        if let Some(error) = self.recovery_error.take() {
            self.diagnostics = recover_dmk_diagnostics(&self.current_file().content, error)
                .into_iter()
                .map(CompileDiagnostic::from)
                .collect();
        }
    }

    /// Validates a library `.dmk` file (without `main`) and updates editor diagnostics.
    /// Returns `true` when the library parses cleanly so the active spell preview can be rebuilt.
    fn validate_dmk_library(&mut self, source: &str, rel_path: &str) -> bool {
        let mut mem_resolver = MemoryModuleResolver::new();
        for f in &self.files {
            if f.kind == WorkspaceFileKind::Dmk {
                mem_resolver.insert(f.rel_path.clone(), f.content.clone());
            }
        }
        let resolver = StudioModuleResolver {
            memory: mem_resolver,
            #[cfg(not(target_arch = "wasm32"))]
            workspace_dir: self.has_workspace.then(|| self.workspace_dir.clone()),
        };
        let empty = std::collections::HashMap::new();
        match kiseki_dsl::parse_dmk_with_resolver(source, rel_path, &empty, &resolver) {
            Ok(_) => {
                self.diagnostics.clear();
                self.recovery_error = None;
                true
            }
            Err(error) => {
                self.diagnostics = vec![dmk_diagnostic(source, &error).into()];
                self.recovery_error = Some(error);
                false
            }
        }
    }

    /// Saves the currently open file back to disk when a path is known.
    pub fn save_active_file(&mut self) -> Result<(), String> {
        self.save_file(self.active_file)
    }

    /// Compiles `.dmk` source into `.kir` and rebuilds the simulation with the active `.world`.
    fn compile_dmk_source(&mut self, source: &str, update_diagnostics: bool) {
        self.recovery_error = None;
        self.revision = self.revision.wrapping_add(1);
        let directives = parse_preview_directives(source);
        let directives_changed = self.active_directives != directives;
        let param_map: std::collections::HashMap<String, f64> = directives
            .params
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        let current_rel_path = self
            .files
            .get(self.active_dmk)
            .map(|f| f.rel_path.clone())
            .unwrap_or_else(|| "spell.dmk".to_owned());
        let mut mem_resolver = MemoryModuleResolver::new();
        for f in &self.files {
            if f.kind == WorkspaceFileKind::Dmk {
                mem_resolver.insert(f.rel_path.clone(), f.content.clone());
            }
        }
        let resolver = StudioModuleResolver {
            memory: mem_resolver,
            #[cfg(not(target_arch = "wasm32"))]
            workspace_dir: self.has_workspace.then(|| self.workspace_dir.clone()),
        };
        let kir_bytes = match compile_dmk_to_kir_with_resolver(
            source,
            &current_rel_path,
            kiseki_dsl::CompileBudget::default(),
            &param_map,
            &resolver,
        ) {
            Ok(bytes) => bytes,
            Err(error) => {
                if update_diagnostics {
                    self.diagnostics = vec![dmk_diagnostic(source, &error).into()];
                    self.recovery_error = Some(error);
                }
                return;
            }
        };
        self.active_directives = directives;
        if update_diagnostics {
            self.diagnostics.clear();
        }

        // Resolve dependencies before rebuilding so the old KIR is never replayed
        // just to apply a binding that the new program might have changed.
        let previous = (self.active_world, self.world_binding);
        self.resolve_active_world();
        let world_source = self.active_world.map(|index| self.files[index].content.as_str());
        let world_changed = self.compiled_world_source.as_deref() != world_source;
        if world_changed {
            let world = match world_source.map(parse_world_script_diagnostics).transpose() {
                Ok(world) => world.unwrap_or_default(),
                Err(errors) => {
                    (self.active_world, self.world_binding) = previous;
                    if update_diagnostics {
                        self.world_errors(errors);
                    }
                    return;
                }
            };
            self.compiled_world_source = world_source.map(str::to_owned);
            self.telemetry.world_name = world.name.clone();
            self.compiled_world = world;
        }

        let shader_changed = self.resolve_active_shader();
        self.emit_schedules = parse_emit_schedules(source);
        self.telemetry.duration = parse_spell_duration(source).unwrap_or(12.0).max(1.0);
        if self.rebuild_pending
            || directives_changed
            || world_changed
            || shader_changed
            || self.kir_bytes.as_ref() != Some(&kir_bytes)
        {
            self.kir_bytes = Some(kir_bytes);
            self.rebuild_world_and_replay();
        }
    }

    fn world_errors(&mut self, errors: Vec<kiseki_world::WorldError>) {
        self.diagnostics = errors
            .into_iter()
            .map(|err| CompileDiagnostic {
                line: err.line().saturating_sub(1) as u32,
                column: 0,
                message: err.message().to_owned(),
            })
            .collect();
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
                self.compiled_world_source = Some(source.to_owned());
                self.rebuild_world_and_replay();
            }
            Err(errors) => {
                if update_diagnostics {
                    self.world_errors(errors);
                }
            }
        }
        self.revision = self.revision.wrapping_add(1);
    }

    /// Rebuilds the deterministic `SimulationWorld` and compiles the `.world` `ReplayLog`.
    fn rebuild_world_and_replay(&mut self) {
        self.terrain = None;
        self.barrier = WallBarrier::new();
        let Some(kir_bytes) = &self.kir_bytes else {
            return;
        };
        let mut host_bindings = parse_wgsl_asset_bindings(self.active_shader_source());
        for tag in self.active_directives.tags.keys() {
            host_bindings = host_bindings.support_tag(tag.as_str());
        }
        let dmk_rel = self
            .files
            .get(self.active_dmk)
            .map(|f| f.rel_path.as_str())
            .unwrap_or("");
        let mut loaded_textures: Vec<CustomTextureAsset> = Vec::new();
        let mut texture_warnings: Vec<CompileDiagnostic> = Vec::new();
        for (sym, tex_dir) in &self.active_directives.textures {
            let mut bound_custom = false;
            if loaded_textures.len() >= MAX_CUSTOM_TEXTURES {
                texture_warnings.push(CompileDiagnostic {
                    line: tex_dir.line,
                    column: 0,
                    message: format!(
                        "Warning: @texture '{sym}' skipped (max {MAX_CUSTOM_TEXTURES} custom textures per file)"
                    ),
                });
            } else {
                match resolve_directive_path(dmk_rel, &tex_dir.path) {
                    None => {
                        texture_warnings.push(CompileDiagnostic {
                            line: tex_dir.line,
                            column: 0,
                            message: format!(
                                "Warning: @texture '{sym}' path '{}' escapes the opened workspace root (open a parent folder or adjust the path)",
                                tex_dir.path
                            ),
                        });
                    }
                    Some(resolved_rel) => match self.read_workspace_bytes(&resolved_rel) {
                        None => {
                            texture_warnings.push(CompileDiagnostic {
                                line: tex_dir.line,
                                column: 0,
                                message: format!(
                                    "Warning: @texture '{sym}' file not found at '{resolved_rel}' relative to workspace root"
                                ),
                            });
                        }
                        Some(raw_bytes) => match decode_png_rgba(&raw_bytes) {
                            Ok((width, height, rgba)) => {
                                let atlas_id =
                                    CUSTOM_TEXTURE_ATLAS_BASE + loaded_textures.len() as u32;
                                loaded_textures.push(CustomTextureAsset {
                                    atlas_id,
                                    carrier: tex_dir.carrier,
                                    width,
                                    height,
                                    rgba: Arc::from(rgba),
                                });
                                host_bindings = host_bindings.bind(
                                    BindingKind::Asset,
                                    sym.as_str(),
                                    f64::from(atlas_id),
                                );
                                bound_custom = true;
                            }
                            Err(err) => {
                                texture_warnings.push(CompileDiagnostic {
                                    line: tex_dir.line,
                                    column: 0,
                                    message: format!(
                                        "Warning: @texture '{sym}' failed to decode PNG '{resolved_rel}': {err}"
                                    ),
                                });
                            }
                        },
                    },
                }
            }
            if !bound_custom && host_bindings.resolve(BindingKind::Asset, sym).is_none() {
                host_bindings = host_bindings.bind(BindingKind::Asset, sym.as_str(), 0.0);
            }
        }
        if self.active_file == self.active_dmk {
            self.diagnostics
                .retain(|d| !d.message.starts_with("Warning: @texture "));
            self.diagnostics.extend(texture_warnings);
        }
        self.custom_textures = Arc::from(loaded_textures);
        self.texture_revision = self.texture_revision.wrapping_add(1);
        for (idx, (sym, target)) in self.active_directives.anchors.iter().enumerate() {
            let slot = target.parse::<f64>().unwrap_or(idx as f64);
            if host_bindings.resolve(BindingKind::Anchor, sym).is_none() {
                host_bindings = host_bindings.bind(BindingKind::Anchor, sym.as_str(), slot);
            }
        }
        // Gracefully bind any remaining host-custom `extern { asset / anchor / tag }` symbols (e.g.
        // standalone MC datapack `.dmk` files without a sibling `.world`) so both Desktop and Web
        // Studio preview them cleanly out of the box.
        let mut fallback_target_tags: Vec<String> = Vec::new();
        if let Ok(program) = KirProgram::decode(kir_bytes, CURRENT_SCHEMA_VERSION) {
            for entry in &program.manifest.bindings {
                match entry.kind {
                    BindingKind::Asset
                        if host_bindings
                            .resolve(BindingKind::Asset, &entry.symbol)
                            .is_none() =>
                    {
                        host_bindings =
                            host_bindings.bind(BindingKind::Asset, entry.symbol.as_str(), 0.0);
                    }
                    BindingKind::Anchor
                        if host_bindings
                            .resolve(BindingKind::Anchor, &entry.symbol)
                            .is_none() =>
                    {
                        host_bindings =
                            host_bindings.bind(BindingKind::Anchor, entry.symbol.as_str(), 0.0);
                    }
                    _ => {}
                }
            }
            for tag in &program.manifest.required_tags {
                host_bindings = host_bindings.support_tag(tag.as_str());
                let world_has_tag = self.compiled_world.entities.iter().any(|ent| {
                    ent.name == *tag || ent.tags.iter().any(|t| t == tag)
                });
                if !world_has_tag {
                    fallback_target_tags.push(tag.clone());
                }
            }
        }
        let mut world = SimulationWorld::new();
        let _ = world.ensure_anchor_slot(kiseki_core::AnchorId(0));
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
            self.rebuild_pending = true;
            return;
        }
        for (idx, (tag, target_entity)) in self.active_directives.tags.iter().enumerate() {
            if let Some(ent_name) = target_entity {
                let pos = self.compiled_world.entity_pose(ent_name, 0.0);
                let _ = world.record_entity_snapshot(
                    0.0,
                    kiseki_core::EntitySnapshot::new(
                        tag.as_str(),
                        kiseki_ir::Vec3::new(pos[0], pos[1], pos[2]),
                        kiseki_ir::Vec3::ZERO,
                    )
                    .with_id_and_bits(8500 + idx as u64, 0),
                );
            }
        }
        let emitter_origin = self.emitter_origin();
        for (idx, tag) in fallback_target_tags.iter().enumerate() {
            if self
                .active_directives
                .tags
                .get(tag)
                .is_some_and(Option::is_some)
            {
                continue;
            }
            let pos = if tag == "caster" {
                kiseki_ir::Vec3::new(emitter_origin[0], emitter_origin[1], emitter_origin[2])
            } else if tag == "ally" {
                kiseki_ir::Vec3::new(
                    emitter_origin[0],
                    emitter_origin[1],
                    emitter_origin[2] + 3.0,
                )
            } else {
                kiseki_ir::Vec3::new(
                    emitter_origin[0] + 8.0,
                    emitter_origin[1],
                    emitter_origin[2],
                )
            };
            let _ = world.record_entity_snapshot(
                0.0,
                kiseki_core::EntitySnapshot::new(tag.as_str(), pos, kiseki_ir::Vec3::ZERO)
                    .with_id_and_bits(9000 + idx as u64, 0),
            );
        }
        let replay = self.compiled_world.compile_replay_log(&world);
        let mut replay_env = self.compiled_world.build_environment_at(0.0);
        if let Err(err) = replay.replay_all(&mut world, &mut replay_env) {
            self.diagnostics.push(CompileDiagnostic {
                line: 0,
                column: 0,
                message: format!("replay application failed: {err}"),
            });
            self.rebuild_pending = true;
            return;
        }

        self.rebuild_pending = false;
        self.world = world;
        self.world_revision = self.world_revision.wrapping_add(1);
        self.replay_log = replay;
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

    /// Extracts a Tier-2 [`ExportBatch`] at `self.sim_time` using dynamic `.world` SDF terrain
    /// clamping when `self.show_terrain` is enabled.
    pub fn extract_batch(&mut self, camera: &CameraSnapshot) -> SceneBatch {
        let t = self.sim_time;
        let world = &self.compiled_world;
        // Terrain is piecewise constant between replay events.
        let event_count = world.events.partition_point(|event| event.t <= t);
        if let Some(previous) = &mut self.terrain {
            let start = event_count.min(previous.event_count);
            let end = event_count.max(previous.event_count);
            let terrain_changed = world.events[start..end].iter().any(|event| {
                matches!(
                    event.action,
                    WorldAction::VoxelBox { .. }
                        | WorldAction::SolidUpsert { .. }
                        | WorldAction::SolidRemove { .. }
                )
            });
            if terrain_changed {
                if event_count < previous.event_count {
                    // Rewinding can reuse an earlier epoch with a shorter dirty history.
                    self.barrier = WallBarrier::new();
                }
                self.terrain = None;
            } else {
                previous.event_count = event_count;
            }
        }
        let snapshot = self.terrain.get_or_insert_with(|| TerrainSnapshot {
            event_count,
            blocks: world.solid_voxels_at(t).into(),
            solids: world.solids_at(t).into(),
            environment: world.build_environment_at(t),
        });
        self.telemetry.voxel_count = snapshot.blocks.len() + snapshot.solids.len();
        let extracted = if self.show_terrain && self.telemetry.voxel_count > 0 {
            self.telemetry.lipschitz_bound = snapshot.environment.lipschitz_bound().value();
            let mut terrain = TerrainBarrierContext {
                env: &snapshot.environment,
                barrier: &mut self.barrier,
                advancement: &self.advancement,
            };
            self.engine.extract_terrain_batch_with_count(
                &self.world,
                &mut terrain,
                camera,
                &self.lod_thresholds,
                t,
            )
        } else {
            self.engine
                .extract_export_batch(&self.world, camera, &self.lod_thresholds, t)
                .map(|batch| (batch, 0))
        };
        let batch = match extracted {
            Ok((batch, clamped)) => {
                self.telemetry.active_units = batch.instances.len();
                self.telemetry.wall_clamped = clamped;
                batch
            }
            Err(err) => {
                self.telemetry.active_units = 0;
                self.telemetry.wall_clamped = 0;
                let message = format!("Render extraction failed: {err}");
                if !self.diagnostics.iter().any(|d| d.message == message) {
                    self.diagnostics.push(CompileDiagnostic {
                        line: 0,
                        column: 0,
                        message,
                    });
                    self.revision = self.revision.wrapping_add(1);
                }
                ExportBatch::default()
            }
        };
        SceneBatch {
            batch,
            blocks: Arc::clone(&snapshot.blocks),
            solids: Arc::clone(&snapshot.solids),
        }
    }

    /// Refreshes terrain overlays without running CPU trajectory evaluation (used by the
    /// GPU-resident closed-form evaluation path). Returns `(blocks, solids, terrain_active)`.
    pub fn refresh_terrain_snapshot(
        &mut self,
    ) -> (Arc<[[i32; 3]]>, Arc<[(String, AnalyticSolid)]>, bool) {
        let t = self.sim_time;
        let world = &self.compiled_world;
        let event_count = world.events.partition_point(|event| event.t <= t);
        if let Some(previous) = &mut self.terrain {
            let start = event_count.min(previous.event_count);
            let end = event_count.max(previous.event_count);
            let terrain_changed = world.events[start..end].iter().any(|event| {
                matches!(
                    event.action,
                    WorldAction::VoxelBox { .. }
                        | WorldAction::SolidUpsert { .. }
                        | WorldAction::SolidRemove { .. }
                )
            });
            if terrain_changed {
                if event_count < previous.event_count {
                    self.barrier = WallBarrier::new();
                }
                self.terrain = None;
            } else {
                previous.event_count = event_count;
            }
        }
        let snapshot = self.terrain.get_or_insert_with(|| TerrainSnapshot {
            event_count,
            blocks: world.solid_voxels_at(t).into(),
            solids: world.solids_at(t).into(),
            environment: world.build_environment_at(t),
        });
        let voxel_count = snapshot.blocks.len() + snapshot.solids.len();
        self.telemetry.voxel_count = voxel_count;
        let terrain_active = self.show_terrain && voxel_count > 0;
        if !terrain_active {
            // Fast O(N_units) liveness count for HUD telemetry without evaluating trajectories.
            let units = self.world.units();
            let alive = (0..units.len())
                .filter(|&i| t >= units.t_birth[i] && t < units.t_raw_death[i].min(units.t_kill[i]))
                .count();
            self.telemetry.active_units = alive;
            self.telemetry.wall_clamped = 0;
        }
        (
            Arc::clone(&snapshot.blocks),
            Arc::clone(&snapshot.solids),
            terrain_active,
        )
    }

    /// Packs all immutable closed-form segments from `self.world` via `kiseki-render`'s standard ABI.
    pub fn pack_gpu_segments(&self) -> Option<kiseki_render::GpuSegmentBatch> {
        self.engine
            .export_gpu_segments(&self.world, crate::gpu_driven::MAX_GPU_SEGMENTS)
    }

    /// Returns the active camera distance LOD thresholds.
    pub fn lod_thresholds(&self) -> LodThresholds {
        self.lod_thresholds
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn export_world_clone(&self) -> SimulationWorld {
        self.world.clone()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn export_compiled_world_clone(&self) -> CompiledWorld {
        self.compiled_world.clone()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn export_advancement(&self) -> AdvancementConfig {
        self.advancement
    }
}

impl Default for StudioSession {
    fn default() -> Self {
        Self::new(None)
    }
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

/// Returns `true` if a `.dmk` source defines reusable declarations without a `main` block.
fn is_dmk_library_source(source: &str) -> bool {
    !source.lines().any(|raw| {
        let t = raw.split("//").next().unwrap_or(raw).trim();
        t == "main {" || t.starts_with("main(") || t.starts_with("main ")
    })
}

/// Resolves relative `.dmk` module imports against open Studio buffers first (reflecting unsaved
/// edits immediately on both desktop and WASM), falling back to disk on desktop when needed.
struct StudioModuleResolver {
    memory: MemoryModuleResolver,
    #[cfg(not(target_arch = "wasm32"))]
    workspace_dir: Option<std::path::PathBuf>,
}

impl ModuleResolver for StudioModuleResolver {
    fn resolve(&self, from_path: &str, import_spec: &str) -> Result<(String, String), String> {
        if let Ok(hit) = self.memory.resolve(from_path, import_spec) {
            return Ok(hit);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(root) = &self.workspace_dir {
            let normalized = kiseki_dsl::normalize_import_path(from_path, import_spec)?;
            let disk_path = root.join(&normalized);
            if let Ok(content) = std::fs::read_to_string(&disk_path) {
                return Ok((normalized, content));
            }
        }
        self.memory.resolve(from_path, import_spec)
    }
}
