//! Native Rust module (`nshm`) for Kiseki Studio.
//!
//! Exports:
//! - Direct2D hardware stage component [`stage::KisekiStage`];
//! - GPU renderer `"kiseki/viewport"` ([`viewport::KisekiViewportRenderer`]);
//! - Native module [`KisekiStudio`] for `.dmk` + `.world` file management, live compilation,
//!   deterministic `f64` timeline control, and programmable `ReplayLog` / SDF terrain inspection.

#[cfg(not(target_arch = "wasm32"))]
mod bridge;
#[cfg(not(target_arch = "wasm32"))]
mod exporter;
#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(target_arch = "wasm32")]
use browser as bridge;
mod bloom;
mod config;
mod directives;
mod docs;
mod gpu_driven;
mod mesh3d;
mod scene_lines;
mod session;
mod stage;
mod textures;
mod viewport;
mod wgsl;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use kiseki_lsp::{
    LanguageKind, complete_dmk, complete_world, param_hints, resolve_definition_dmk,
    rich_hover_dmk_with_resolver, rich_hover_world, semantic_tokens, strip_lsp_snippet,
};
use nsh_core::prelude::*;
use nsh_gpu::GpuRegistry;
use serde::Serialize;
use lsp_types::{CompletionItemKind, Documentation, Position};

use crate::config::{AccelerationMode, McpConfig, StudioConfig, UiConfigPatch, ViewportConfig};
use crate::session::{RendererStatus, SharedSession, StudioSession};
use crate::stage::KisekiStage;
use crate::viewport::KisekiViewportRenderer;

/// Snapshot of the Studio MCP loopback bridge state exposed to Studio Settings UI.
#[derive(Clone, Debug)]
pub struct BridgeRuntimeState {
    pub enabled: bool,
    pub running: bool,
    pub port: u16,
    pub addr: String,
    pub error: Option<String>,
}

static STUDIO_SESSION: OnceLock<SharedSession> = OnceLock::new();

pub(crate) fn shared_session() -> SharedSession {
    Arc::clone(STUDIO_SESSION.get_or_init(|| {
        let cfg_path = StudioConfig::app_config_path();
        let cfg = StudioConfig::load(&cfg_path);
        let initial_dir = cfg.workspace.last_workspace.as_ref().map(PathBuf::from);
        let mut session = StudioSession::new(initial_dir);
        session.acceleration_mode = cfg.viewport.acceleration_mode;
        session.auto_orbit = cfg.viewport.auto_orbit;
        session.show_grid = cfg.viewport.show_grid;
        Arc::new(Mutex::new(session))
    }))
}

fn persist_studio_config(ui_patch: Option<UiConfigPatch>) -> Result<(), String> {
    let session = shared_session();
    let Ok(guard) = session.lock() else {
        return Err("studio session lock poisoned".to_owned());
    };
    let path = StudioConfig::app_config_path();
    let mut cfg = StudioConfig::load(&path);
    if let Some(patch) = ui_patch {
        if let Some(general) = patch.general {
            cfg.general = general;
        }
        if let Some(editor) = patch.editor {
            cfg.editor = editor;
        }
        if let Some(widgets) = patch.widgets {
            cfg.widgets = widgets;
        }
    }
    let mcp = bridge::runtime_state();
    cfg.mcp = McpConfig {
        enabled: mcp.enabled,
        port: mcp.port,
    };
    cfg.viewport = ViewportConfig {
        acceleration_mode: guard.acceleration_mode,
        auto_orbit: guard.auto_orbit,
        show_grid: guard.show_grid,
    };
    cfg.save(&path)
}

/// Registers Kiseki Studio's native viewport, Direct2D stage component, and Rust simulation bridge.
#[native_module("kiseki-studio-native")]
fn native(registry: &mut Registry) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let session = shared_session();
        let mcp_cfg = StudioConfig::load(&StudioConfig::app_config_path()).mcp;
        bridge::init_from_config(session, &mcp_cfg);
    }
    registry
        .register::<KisekiStage>()
        .module::<KisekiStudio>()
        .gpu_renderer("kiseki/viewport", || {
            KisekiViewportRenderer::new(shared_session())
        });
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FileSummaryDto {
    name: String,
    rel_path: String,
    kind: &'static str,
    dirty: bool,
    lines: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DiagnosticDto {
    line: u32,
    column: u32,
    message: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ActiveLineDto {
    line: u32,
    phase: String,
    emitter: String,
    active_units: usize,
    dot_color: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReplayMarkerDto {
    t: f64,
    kind: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EntityPoseDto {
    name: String,
    pose: [f64; 3],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SemanticTokenDto {
    pub(crate) line: u32,
    pub(crate) start_col: u32,
    pub(crate) end_col: u32,
    pub(crate) token: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ParamHintDto {
    line: u32,
    start_col: u32,
    end_col: u32,
    label: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HoverParamDto {
    name: String,
    desc: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DefinitionDto {
    file_index: usize,
    line: u32,
    col: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RichHoverDto {
    badge: String,
    signature: String,
    summary: String,
    params: Vec<HoverParamDto>,
    example: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LspCompletionItemDto {
    pub(crate) label: String,
    pub(crate) kind: &'static str,
    pub(crate) detail: Option<String>,
    pub(crate) documentation: Option<String>,
    pub(crate) insert_text: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TelemetryDto {
    renderer_status: Option<RendererStatus>,
    revision: u64,
    sim_time: f64,
    duration: f64,
    playing: bool,
    active_units: usize,
    wall_clamped: usize,
    voxel_count: usize,
    lipschitz_bound: f64,
    entities: Vec<EntityPoseDto>,
    active_lines: Vec<ActiveLineDto>,
    mcp_enabled: bool,
    mcp_running: bool,
    mcp_port: u16,
    mcp_addr: String,
    mcp_error: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RecentWorkspaceDto {
    name: String,
    path: String,
    exists: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StudioSnapshotDto {
    acceleration_mode: AccelerationMode,
    renderer_status: Option<RendererStatus>,
    revision: u64,
    has_workspace: bool,
    is_demo_workspace: bool,
    workspace_name: String,
    workspace_path: String,
    recent_workspaces: Vec<RecentWorkspaceDto>,
    project_root: String,
    mcp_enabled: bool,
    mcp_running: bool,
    mcp_port: u16,
    mcp_addr: String,
    mcp_error: String,
    files: Vec<FileSummaryDto>,
    assets: Vec<String>,
    dirs: Vec<String>,
    active_file: usize,
    active_dmk: usize,
    active_world: i32,
    active_shader: i32,
    world_binding: &'static str,
    source: String,
    sim_time: f64,
    duration: f64,
    playing: bool,
    playback_speed: f64,
    auto_orbit: bool,
    show_grid: bool,
    show_emitter: bool,
    orbit_distance: f64,
    show_target: bool,
    target_pose: [f64; 3],
    entities: Vec<EntityPoseDto>,
    show_terrain: bool,
    voxel_count: usize,
    active_units: usize,
    wall_clamped: usize,
    lipschitz_bound: f64,
    replay_events: usize,
    kir_version: String,
    world_name: String,
    diagnostics: Vec<DiagnosticDto>,
    active_lines: Vec<ActiveLineDto>,
    replay_markers: Vec<ReplayMarkerDto>,
}

/// Native Kiseki simulation kernel bridge callable from TSX.
#[module]
pub struct KisekiStudio;

#[module]
impl KisekiStudio {
    /// Returns the full studio state snapshot serialized as JSON.
    pub fn snapshot_json() -> String {
        let session = shared_session();
        let Ok(guard) = session.lock() else {
            return "{}".to_owned();
        };
        let files = guard
            .files
            .iter()
            .map(|f| FileSummaryDto {
                name: f.name.clone(),
                rel_path: f.rel_path.clone(),
                kind: f.kind.as_str(),
                dirty: f.dirty,
                lines: f.content.lines().count(),
            })
            .collect();
        let diagnostics = guard
            .diagnostics
            .iter()
            .map(|d| DiagnosticDto {
                line: d.line,
                column: d.column,
                message: d.message.clone(),
            })
            .collect();
        let active_lines = guard
            .active_emit_lines()
            .into_iter()
            .map(|a| ActiveLineDto {
                line: a.line,
                phase: a.phase,
                emitter: a.emitter,
                active_units: a.active_units,
                dot_color: a.dot_color,
            })
            .collect();
        let replay_markers = guard
            .replay_markers()
            .into_iter()
            .map(|(t, kind)| ReplayMarkerDto { t, kind })
            .collect();
        let entities = guard
            .evaluated_entities()
            .into_iter()
            .map(|(name, pose)| EntityPoseDto { name, pose })
            .collect();

        let cfg = StudioConfig::load(&StudioConfig::app_config_path());
        let recent_workspaces = cfg
            .workspace
            .recent_workspaces
            .iter()
            .map(|p| {
                let pb = PathBuf::from(p);
                let name = pb
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(p.as_str())
                    .to_owned();
                #[cfg(not(target_arch = "wasm32"))]
                let exists = pb.is_dir();
                #[cfg(target_arch = "wasm32")]
                let exists = true;
                RecentWorkspaceDto {
                    name,
                    path: p.clone(),
                    exists,
                }
            })
            .collect();

        let mcp = bridge::runtime_state();
        let dto = StudioSnapshotDto {
            acceleration_mode: guard.acceleration_mode,
            renderer_status: guard.renderer_status.clone(),
            revision: guard.revision,
            has_workspace: guard.has_workspace,
            is_demo_workspace: guard.is_demo_workspace,
            workspace_name: guard.workspace_name(),
            workspace_path: guard.workspace_path_string(),
            recent_workspaces,
            project_root: guard.project_root_path(),
            mcp_enabled: mcp.enabled,
            mcp_running: mcp.running,
            mcp_port: mcp.port,
            mcp_addr: mcp.addr,
            mcp_error: mcp.error.unwrap_or_default(),
            files,
            assets: guard.assets.clone(),
            dirs: guard.dirs.clone(),
            active_file: guard.active_file,
            active_dmk: guard.active_dmk,
            active_world: guard.active_world.map_or(-1, |idx| idx as i32),
            active_shader: guard.active_shader.map_or(-1, |idx| idx as i32),
            world_binding: guard.world_binding.as_str(),
            source: guard.current_file().content.clone(),
            sim_time: guard.sim_time,
            duration: guard.telemetry.duration,
            playing: guard.playing,
            playback_speed: guard.playback_speed,
            auto_orbit: guard.auto_orbit,
            show_grid: guard.show_grid,
            show_emitter: guard.show_emitter,
            orbit_distance: guard.orbit_distance,
            show_target: guard.show_target,
            target_pose: guard.primary_target_pose(),
            entities,
            show_terrain: guard.show_terrain,
            voxel_count: guard.telemetry.voxel_count,
            active_units: guard.telemetry.active_units,
            wall_clamped: guard.telemetry.wall_clamped,
            lipschitz_bound: guard.telemetry.lipschitz_bound,
            replay_events: guard.telemetry.replay_events,
            kir_version: guard.telemetry.kir_version.clone(),
            world_name: guard.telemetry.world_name.clone(),
            diagnostics,
            active_lines,
            replay_markers,
        };
        serde_json::to_string(&dto).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Returns lightweight 10 Hz HUD telemetry + workspace revision serialized as JSON.
    pub fn telemetry_json() -> String {
        let session = shared_session();
        let Ok(guard) = session.lock() else {
            return "{}".to_owned();
        };
        let active_lines = guard
            .active_emit_lines()
            .into_iter()
            .map(|a| ActiveLineDto {
                line: a.line,
                phase: a.phase,
                emitter: a.emitter,
                active_units: a.active_units,
                dot_color: a.dot_color,
            })
            .collect();
        let entities = guard
            .evaluated_entities()
            .into_iter()
            .map(|(name, pose)| EntityPoseDto { name, pose })
            .collect();
        let mcp = bridge::runtime_state();
        let dto = TelemetryDto {
            renderer_status: guard.renderer_status.clone(),
            revision: guard.revision,
            sim_time: guard.sim_time,
            duration: guard.telemetry.duration,
            playing: guard.playing,
            active_units: guard.telemetry.active_units,
            wall_clamped: guard.telemetry.wall_clamped,
            voxel_count: guard.telemetry.voxel_count,
            lipschitz_bound: guard.telemetry.lipschitz_bound,
            entities,
            active_lines,
            mcp_enabled: mcp.enabled,
            mcp_running: mcp.running,
            mcp_port: mcp.port,
            mcp_addr: mcp.addr,
            mcp_error: mcp.error.unwrap_or_default(),
        };
        serde_json::to_string(&dto).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Selects a `.dmk` or `.world` file by index and recompiles it.
    pub fn select_file(index: u32) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.select_file(index as usize);
        }
    }

    /// Imports a text file without replacing an existing workspace entry.
    pub fn import_file(name: String, content: String) -> String {
        let shared = shared_session();
        let Ok(mut session) = shared.lock() else {
            return "studio session lock poisoned".to_owned();
        };
        session.import_file(name, content).err().unwrap_or_default()
    }

    /// Imports a Base64-encoded PNG texture into `{workspace}/textures/<name>` (Desktop & Web).
    pub fn import_texture(name: String, base64_png: String) -> String {
        let shared = shared_session();
        let Ok(mut session) = shared.lock() else {
            return "studio session lock poisoned".to_owned();
        };
        session
            .import_texture(name, base64_png)
            .err()
            .unwrap_or_default()
    }

    /// Downloads the current editor buffer, including unsaved changes.
    pub fn download_file() -> String {
        #[cfg(target_arch = "wasm32")]
        {
            let shared = shared_session();
            let Ok(session) = shared.lock() else {
                return "studio session lock poisoned".to_owned();
            };
            let file = session.current_file();
            browser::download(&file.name, &file.content).err().unwrap_or_default()
        }
        #[cfg(not(target_arch = "wasm32"))]
        "downloads require the web host".to_owned()
    }

    /// Returns any browser storage error encountered during startup.
    pub fn startup_error() -> String {
        #[cfg(target_arch = "wasm32")]
        return browser::startup_error();
        #[cfg(not(target_arch = "wasm32"))]
        String::new()
    }

    /// Reports whether the host exposes the WebGPU API.
    pub fn has_gpu_api() -> bool {
        #[cfg(target_arch = "wasm32")]
        return browser::has_gpu_api();
        #[cfg(not(target_arch = "wasm32"))]
        true
    }

    /// Creates a new starter `.dmk` spell card file and activates it.
    pub fn create_new_file() {
        if let Ok(mut guard) = shared_session().lock() {
            guard.create_new_dmk_file();
        }
    }

    /// Creates a new starter `.world` scenario file and activates it.
    pub fn create_new_world_file() {
        if let Ok(mut guard) = shared_session().lock() {
            guard.create_new_world_file();
        }
    }

    /// Creates a new custom `.wgsl` billboard shader file and activates it.
    pub fn create_new_shader_file() {
        if let Ok(mut guard) = shared_session().lock() {
            guard.create_new_shader_file();
        }
    }

    /// Overrides the active `.world` without switching the open editor file (`-2` = auto, `-1` = empty).
    pub fn set_world_override(world_index: i32) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.set_world_override(world_index);
        }
    }

    /// Overrides the active `.wgsl` shader without switching the open editor file (`-1` = built-in).
    pub fn set_shader_override(shader_index: i32) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.set_shader_override(shader_index);
        }
    }

    /// Saves a workspace file by index to disk; returns an empty string on success or an error message.
    pub fn save_file(index: u32) -> String {
        match shared_session().lock() {
            Ok(mut guard) => match guard.save_file(index as usize) {
                Ok(()) => String::new(),
                Err(err) => err,
            },
            Err(_) => "studio session lock poisoned".to_owned(),
        }
    }

    /// Renames a workspace file by index; returns an empty string on success or an error message.
    pub fn rename_file(index: u32, new_name: String) -> String {
        match shared_session().lock() {
            Ok(mut guard) => match guard.rename_file(index as usize, &new_name) {
                Ok(()) => String::new(),
                Err(err) => err,
            },
            Err(_) => "studio session lock poisoned".to_owned(),
        }
    }

    /// Duplicates a workspace file by index; returns an empty string on success or an error message.
    pub fn duplicate_file(index: u32) -> String {
        match shared_session().lock() {
            Ok(mut guard) => match guard.duplicate_file(index as usize) {
                Ok(_) => String::new(),
                Err(err) => err,
            },
            Err(_) => "studio session lock poisoned".to_owned(),
        }
    }

    /// Deletes a workspace file by index; returns an empty string on success or an error message.
    pub fn delete_file(index: u32) -> String {
        match shared_session().lock() {
            Ok(mut guard) => match guard.delete_file(index as usize) {
                Ok(()) => String::new(),
                Err(err) => err,
            },
            Err(_) => "studio session lock poisoned".to_owned(),
        }
    }

    /// Creates a new `.dmk`, `.world`, or `.wgsl` file inside `dir_rel`.
    pub fn create_file_in_dir(dir_rel: String, name: String) -> String {
        match shared_session().lock() {
            Ok(mut guard) => match guard.create_file_in_dir(&dir_rel, &name) {
                Ok(_) => String::new(),
                Err(err) => err,
            },
            Err(_) => "studio session lock poisoned".to_owned(),
        }
    }

    /// Moves a workspace file by index into `target_dir`.
    pub fn move_file(index: u32, target_dir: String) -> String {
        match shared_session().lock() {
            Ok(mut guard) => match guard.move_file(index as usize, &target_dir) {
                Ok(()) => String::new(),
                Err(err) => err,
            },
            Err(_) => "studio session lock poisoned".to_owned(),
        }
    }

    /// Creates a new directory inside the workspace.
    pub fn create_dir(rel_path: String) -> String {
        match shared_session().lock() {
            Ok(mut guard) => match guard.create_dir(&rel_path) {
                Ok(()) => String::new(),
                Err(err) => err,
            },
            Err(_) => "studio session lock poisoned".to_owned(),
        }
    }

    /// Renames or moves a workspace directory.
    pub fn rename_dir(old_rel: String, new_rel: String) -> String {
        match shared_session().lock() {
            Ok(mut guard) => match guard.rename_dir(&old_rel, &new_rel) {
                Ok(()) => String::new(),
                Err(err) => err,
            },
            Err(_) => "studio session lock poisoned".to_owned(),
        }
    }

    /// Moves a workspace directory into `target_parent_dir`.
    pub fn move_dir(src_dir: String, target_parent_dir: String) -> String {
        match shared_session().lock() {
            Ok(mut guard) => match guard.move_dir(&src_dir, &target_parent_dir) {
                Ok(()) => String::new(),
                Err(err) => err,
            },
            Err(_) => "studio session lock poisoned".to_owned(),
        }
    }

    /// Recursively deletes a workspace directory.
    pub fn delete_dir(rel_path: String) -> String {
        match shared_session().lock() {
            Ok(mut guard) => match guard.delete_dir(&rel_path) {
                Ok(()) => String::new(),
                Err(err) => err,
            },
            Err(_) => "studio session lock poisoned".to_owned(),
        }
    }

    /// Renames a `.png` asset in place.
    pub fn rename_asset(old_rel: String, new_name: String) -> String {
        match shared_session().lock() {
            Ok(mut guard) => match guard.rename_asset(&old_rel, &new_name) {
                Ok(()) => String::new(),
                Err(err) => err,
            },
            Err(_) => "studio session lock poisoned".to_owned(),
        }
    }

    /// Moves a `.png` asset into `target_dir`.
    pub fn move_asset(old_rel: String, target_dir: String) -> String {
        match shared_session().lock() {
            Ok(mut guard) => match guard.move_asset(&old_rel, &target_dir) {
                Ok(()) => String::new(),
                Err(err) => err,
            },
            Err(_) => "studio session lock poisoned".to_owned(),
        }
    }

    /// Deletes a `.png` asset from the workspace.
    pub fn delete_asset(rel_path: String) -> String {
        match shared_session().lock() {
            Ok(mut guard) => match guard.delete_asset(&rel_path) {
                Ok(()) => String::new(),
                Err(err) => err,
            },
            Err(_) => "studio session lock poisoned".to_owned(),
        }
    }

    /// Undoes the most recent file/asset/folder deletion (`Ctrl+Z`).
    ///
    /// Returns `"ok:<label>"` on restore, `""` if nothing to undo, or `"err:<message>"`.
    pub fn undo_delete() -> String {
        match shared_session().lock() {
            Ok(mut guard) => match guard.undo_delete() {
                Ok(Some(label)) => format!("ok:{label}"),
                Ok(None) => String::new(),
                Err(err) => format!("err:{err}"),
            },
            Err(_) => "err:studio session lock poisoned".to_owned(),
        }
    }

    /// Reveals a workspace file, asset, or directory in the OS file manager (desktop only).
    pub fn reveal_in_explorer(rel_path: String) -> String {
        match shared_session().lock() {
            Ok(guard) => match guard.reveal_in_explorer(&rel_path) {
                Ok(()) => String::new(),
                Err(err) => err,
            },
            Err(_) => "studio session lock poisoned".to_owned(),
        }
    }

    /// Rescans `{workspace}` from disk while preserving unsaved dirty buffers.
    pub fn refresh_workspace() -> String {
        let shared = shared_session();
        let Ok(mut guard) = shared.lock() else {
            return "studio session lock poisoned".to_owned();
        };
        guard.refresh_workspace().err().unwrap_or_default()
    }

    /// Discards the persisted browser workspace (`localStorage`) and reloads bundled demo examples.
    pub fn reset_browser_workspace() -> String {
        #[cfg(target_arch = "wasm32")]
        {
            if let Err(err) = browser::reset() {
                return err;
            }
            let shared = shared_session();
            let Ok(mut guard) = shared.lock() else {
                return "studio session lock poisoned".to_owned();
            };
            guard.files.clear();
            guard.refresh_workspace().err().unwrap_or_default()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            "Resetting browser workspace is only supported on web".to_owned()
        }
    }

    /// Opens the OS native folder picker dialog; returns the chosen path or empty string if cancelled.
    pub fn pick_workspace_folder() -> String {
        #[cfg(not(target_arch = "wasm32"))]
        {
            rfd::FileDialog::new()
                .set_title("Open Kiseki Workspace")
                .pick_folder()
                .map(|p| {
                    let s = p.to_string_lossy().replace('\\', "/");
                    s.strip_prefix("//?/").unwrap_or(&s).to_owned()
                })
                .unwrap_or_default()
        }
        #[cfg(target_arch = "wasm32")]
        {
            String::new()
        }
    }

    /// Opens an existing local directory as the active workspace and records it in `kiseki-studio.toml`.
    pub fn open_workspace(path: String) -> String {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let trimmed = path.trim();
            if trimmed.is_empty() {
                return "empty workspace path".to_owned();
            }
            let shared = shared_session();
            let Ok(mut guard) = shared.lock() else {
                return "studio session lock poisoned".to_owned();
            };
            match guard.open_workspace_dir(PathBuf::from(trimmed)) {
                Ok(canonical) => {
                    let cfg_path = StudioConfig::app_config_path();
                    let mut cfg = StudioConfig::load(&cfg_path);
                    cfg.record_recent_workspace(&canonical);
                    let _ = cfg.save(&cfg_path);
                    String::new()
                }
                Err(err) => err,
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = path;
            "Opening local folders is only supported on desktop".to_owned()
        }
    }

    /// Initializes `{path}/{spells,worlds,shaders}` with starter files, opens it, and records it.
    pub fn create_workspace(path: String) -> String {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let trimmed = path.trim();
            if trimmed.is_empty() {
                return "empty workspace path".to_owned();
            }
            let shared = shared_session();
            let Ok(mut guard) = shared.lock() else {
                return "studio session lock poisoned".to_owned();
            };
            match guard.create_workspace_dir(PathBuf::from(trimmed)) {
                Ok(canonical) => {
                    let cfg_path = StudioConfig::app_config_path();
                    let mut cfg = StudioConfig::load(&cfg_path);
                    cfg.record_recent_workspace(&canonical);
                    let _ = cfg.save(&cfg_path);
                    String::new()
                }
                Err(err) => err,
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = path;
            "Creating local folders is only supported on desktop".to_owned()
        }
    }

    /// Opens the built-in demo sandbox workspace without modifying recent folders.
    pub fn open_demo_workspace() -> String {
        let shared = shared_session();
        let Ok(mut guard) = shared.lock() else {
            return "studio session lock poisoned".to_owned();
        };
        guard.open_demo_workspace();
        String::new()
    }

    /// Closes the active workspace, returning to the Welcome screen and clearing `last_workspace`.
    pub fn close_workspace() {
        let shared = shared_session();
        if let Ok(mut guard) = shared.lock() {
            guard.close_workspace();
        }
        let cfg_path = StudioConfig::app_config_path();
        let mut cfg = StudioConfig::load(&cfg_path);
        cfg.workspace.last_workspace = None;
        let _ = cfg.save(&cfg_path);
    }

    /// Removes an entry from `recent_workspaces` in `kiseki-studio.toml`.
    pub fn remove_recent_workspace(path: String) {
        let cfg_path = StudioConfig::app_config_path();
        let mut cfg = StudioConfig::load(&cfg_path);
        cfg.remove_recent_workspace(&path);
        let _ = cfg.save(&cfg_path);
        let shared = shared_session();
        if let Ok(mut guard) = shared.lock() {
            guard.revision = guard.revision.saturating_add(1);
        }
    }

    /// Updates the current draft for saving and completion without compiling.
    pub fn edit_source(source: String) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.edit_source(source);
        }
    }

    /// Compiles the pending editor buffer and reports the first error.
    pub fn compile_draft() {
        if let Ok(mut guard) = shared_session().lock() {
            guard.compile_draft();
        }
    }

    /// Collects additional errors after typing stops.
    pub fn recover_diagnostics() {
        if let Ok(mut guard) = shared_session().lock() {
            guard.recover_diagnostics();
        }
    }

    /// Updates the active `.dmk` or `.world` source text and immediately recompiles it.
    pub fn update_source(source: String) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.edit_source(source);
            guard.compile_draft();
            guard.recover_diagnostics();
        }
    }

    /// Saves the active file to disk; returns an empty string on success or an error message.
    pub fn save_active_file() -> String {
        match shared_session().lock() {
            Ok(mut guard) => match guard.save_active_file() {
                Ok(()) => String::new(),
                Err(err) => err,
            },
            Err(_) => "studio session lock poisoned".to_owned(),
        }
    }

    /// Advances the deterministic playback clock when `playing` is enabled.
    pub fn tick(_dt_secs: f64) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.advance_clock();
            guard.poll_external_fs_changes();
        }
    }

    /// Sets the playback time-scale multiplier (e.g. `0.25`, `0.5`, `1.0`, `2.0`).
    pub fn set_playback_speed(speed: f64) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.playback_speed = speed.clamp(0.1, 4.0);
        }
    }

    /// Loads the unified `kiseki-studio.toml` configuration serialized as JSON.
    pub fn load_config_json() -> String {
        let path = StudioConfig::app_config_path();
        let cfg = StudioConfig::load(&path);
        serde_json::to_string(&cfg).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Persists UI-owned configuration sections (`general`, `editor`, `widgets`) to `kiseki-studio.toml`.
    pub fn save_ui_config_json(patch_json: String) -> String {
        let patch: UiConfigPatch = match serde_json::from_str(&patch_json) {
            Ok(p) => p,
            Err(err) => return format!("invalid config JSON: {err}"),
        };
        match persist_studio_config(Some(patch)) {
            Ok(()) => String::new(),
            Err(err) => err,
        }
    }

    /// Toggles automatic gentle camera orbiting during playback.
    pub fn set_auto_orbit(enabled: bool) -> String {
        if let Ok(mut guard) = shared_session().lock() {
            guard.auto_orbit = enabled;
        }
        persist_studio_config(None).err().unwrap_or_default()
    }

    /// Toggles the 3D analytical ground grid in the viewport.
    pub fn set_show_grid(enabled: bool) -> String {
        if let Ok(mut guard) = shared_session().lock() {
            guard.show_grid = enabled;
        }
        persist_studio_config(None).err().unwrap_or_default()
    }

    /// Toggles the center spell emitter origin anchor gizmo in the viewport and exports.
    pub fn set_show_emitter(enabled: bool) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.show_emitter = enabled;
        }
    }

    /// Applies the new compute policy on the next frame without restarting playback.
    pub fn set_acceleration_mode(mode: String) -> String {
        let mode = match mode.as_str() {
            "auto" => AccelerationMode::Auto,
            "cpu" => AccelerationMode::Cpu,
            "gpu" => AccelerationMode::Gpu,
            _ => return format!("invalid acceleration mode: {mode}"),
        };
        let session = shared_session();
        let Ok(mut guard) = session.lock() else {
            return "studio session lock poisoned".to_owned();
        };
        guard.acceleration_mode = mode;
        drop(guard);
        persist_studio_config(None).err().unwrap_or_default()
    }

    /// Enables/disables or rebinds the Studio loopback MCP bridge (`port` in `1024..=65535`).
    pub fn set_mcp_bridge(enabled: bool, port: u32) -> String {
        let Ok(port_u16) = u16::try_from(port) else {
            return "port must be between 1024 and 65535".to_owned();
        };
        if let Err(err) = bridge::configure(shared_session(), enabled, port_u16) {
            return err;
        }
        match persist_studio_config(None) {
            Ok(()) => String::new(),
            Err(err) => err,
        }
    }

    /// Sets the camera orbit distance in world units (`2.5..=65.0`).
    pub fn set_orbit_distance(distance: f64) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.orbit_distance = distance.clamp(2.5, 65.0);
        }
    }

    /// Resets the 3D viewport camera to its default perspective framing around the emitter origin.
    pub fn reset_camera() {
        if let Ok(mut guard) = shared_session().lock() {
            guard.set_camera_preset("persp");
        }
    }

    /// Applies a named camera preset (`"persp"`, `"top"`, or `"side"`).
    pub fn set_camera_preset(preset: String) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.set_camera_preset(&preset);
        }
    }

    /// Frames the camera onto the active `.world` emission origin.
    pub fn focus_emitter() {
        if let Ok(mut guard) = shared_session().lock() {
            guard.focus_emitter();
        }
    }

    /// Pans the camera target in screen-space pixel deltas.
    pub fn pan_by(dx_px: f64, dy_px: f64) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.pan_by(dx_px, dy_px);
        }
    }

    /// Applies multiplicative zoom to the camera distance (`< 1.0` in, `> 1.0` out).
    pub fn zoom_by(factor: f64) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.zoom_by(factor);
        }
    }

    /// Sets whether the deterministic simulation clock is playing.
    pub fn set_playing(playing: bool) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.playing = playing;
        }
    }

    /// Scrubs the deterministic `f64` simulation clock to `t` seconds.
    pub fn set_sim_time(t: f64) {
        if let Ok(mut guard) = shared_session().lock() {
            let dur = guard.telemetry.duration.max(1.0);
            guard.sim_time = t.clamp(0.0, dur);
        }
    }

    /// Steps the deterministic `f64` simulation clock by `delta` seconds.
    pub fn step_time(delta: f64) {
        if let Ok(mut guard) = shared_session().lock() {
            let dur = guard.telemetry.duration.max(1.0);
            guard.sim_time = (guard.sim_time + delta).rem_euclid(dur);
        }
    }

    /// Toggles rendering of programmable world entities in the viewport.
    pub fn set_show_target(enabled: bool) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.show_target = enabled;
        }
    }

    /// Toggles programmable SDF voxel terrain barriers (`t_wall` clamping).
    pub fn set_show_terrain(enabled: bool) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.show_terrain = enabled;
        }
    }

    /// Orbits the 3D viewport camera by `(dyaw, dpitch)` radians and disables auto-orbit.
    pub fn orbit_by(dyaw: f64, dpitch: f64) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.orbit_yaw += dyaw;
            guard.orbit_pitch = (guard.orbit_pitch + dpitch).clamp(-1.48, 1.52);
            guard.auto_orbit = false;
        }
    }

    /// Returns semantic highlight tokens for the currently open `.dmk`, `.world`, or `.wgsl` file.
    pub fn semantic_tokens_json() -> String {
        let session = shared_session();
        let Ok(guard) = session.lock() else {
            return "[]".to_owned();
        };
        let file = guard.current_file();
        let spans: Vec<SemanticTokenDto> = match file.kind.lsp_language() {
            Some(lang) => semantic_tokens(&file.content, lang)
                .into_iter()
                .map(|s| SemanticTokenDto {
                    line: s.line,
                    start_col: s.start_col,
                    end_col: s.end_col,
                    token: s.kind.as_str(),
                })
                .collect(),
            None => wgsl::wgsl_semantic_tokens(&file.content),
        };
        serde_json::to_string(&spans).unwrap_or_else(|_| "[]".to_owned())
    }

    /// Returns `kiseki-lsp` context-aware completions at `(line, column)` for the currently open file.
    pub fn completions_json(line: u32, column: u32) -> String {
        let session = shared_session();
        let Ok(guard) = session.lock() else {
            return "[]".to_owned();
        };
        let file = guard.current_file();
        let Some(lang) = file.kind.lsp_language() else {
            let items = wgsl::wgsl_completions(&file.content, line, column);
            return serde_json::to_string(&items).unwrap_or_else(|_| "[]".to_owned());
        };
        let pos = Position::new(line, column);
        let raw_items = match lang {
            LanguageKind::Dmk => complete_dmk(&file.content, pos),
            LanguageKind::World => complete_world(&file.content, pos),
        };
        let items: Vec<LspCompletionItemDto> = raw_items
            .into_iter()
            .map(|item| {
                let kind = match item.kind {
                    Some(CompletionItemKind::SNIPPET) => "snippet",
                    Some(CompletionItemKind::KEYWORD) => "keyword",
                    Some(CompletionItemKind::FUNCTION) => "function",
                    Some(CompletionItemKind::REFERENCE) => "reference",
                    Some(CompletionItemKind::VARIABLE) => "variable",
                    Some(CompletionItemKind::FIELD) => "field",
                    Some(CompletionItemKind::PROPERTY) => "property",
                    Some(CompletionItemKind::VALUE) => "value",
                    _ => "text",
                };
                let documentation = item.documentation.map(|d| match d {
                    Documentation::String(s) => s,
                    Documentation::MarkupContent(m) => m.value,
                });
                let insert_text = item.insert_text.map(|s| strip_lsp_snippet(&s));
                LspCompletionItemDto {
                    label: item.label,
                    kind,
                    detail: item.detail,
                    documentation,
                    insert_text,
                }
            })
            .collect();
        serde_json::to_string(&items).unwrap_or_else(|_| "[]".to_owned())
    }

    /// Returns `kiseki-lsp` inline parameter label spans for the currently open file.
    pub fn param_hints_json() -> String {
        let session = shared_session();
        let Ok(guard) = session.lock() else {
            return "[]".to_owned();
        };
        let file = guard.current_file();
        let Some(lang) = file.kind.lsp_language() else {
            return "[]".to_owned();
        };
        let hints: Vec<ParamHintDto> = param_hints(&file.content, lang)
            .into_iter()
            .map(|h| ParamHintDto {
                line: h.line,
                start_col: h.start_col,
                end_col: h.end_col,
                label: h.label,
            })
            .collect();
        serde_json::to_string(&hints).unwrap_or_else(|_| "[]".to_owned())
    }

    /// Returns structured `kiseki-lsp` hover documentation JSON at `(line, column)` (empty string if none).
    pub fn hover_json(line: u32, column: u32) -> String {
        let session = shared_session();
        let Ok(guard) = session.lock() else {
            return String::new();
        };
        let file = guard.current_file();
        let Some(lang) = file.kind.lsp_language() else {
            return String::new();
        };
        let pos = Position::new(line, column);
        let doc = match lang {
            LanguageKind::Dmk => {
                let mut resolver = kiseki_dsl::MemoryModuleResolver::new();
                for f in &guard.files {
                    if f.kind == session::WorkspaceFileKind::Dmk {
                        resolver.insert(f.rel_path.clone(), f.content.clone());
                    }
                }
                rich_hover_dmk_with_resolver(&file.content, &file.rel_path, pos, &resolver)
            }
            LanguageKind::World => rich_hover_world(&file.content, pos),
        };
        let Some(doc) = doc else {
            return String::new();
        };
        let dto = RichHoverDto {
            badge: doc.badge,
            signature: doc.signature,
            summary: doc.summary,
            params: doc
                .params
                .into_iter()
                .map(|(name, desc)| HoverParamDto { name, desc })
                .collect(),
            example: doc.example,
        };
        serde_json::to_string(&dto).unwrap_or_default()
    }

    /// Resolves Go-to-Definition at `(line, column)` across the workspace, returning JSON
    /// `{ fileIndex, line, col }` or empty string if no definition exists.
    pub fn definition_json(line: u32, column: u32) -> String {
        let session = shared_session();
        let Ok(guard) = session.lock() else {
            return String::new();
        };
        let file = guard.current_file();
        if file.kind != session::WorkspaceFileKind::Dmk {
            return String::new();
        }
        let mut resolver = kiseki_dsl::MemoryModuleResolver::new();
        for f in &guard.files {
            if f.kind == session::WorkspaceFileKind::Dmk {
                resolver.insert(f.rel_path.clone(), f.content.clone());
            }
        }
        let pos = Position::new(line, column);
        let Some(target) = resolve_definition_dmk(&file.content, &file.rel_path, pos, &resolver)
        else {
            return String::new();
        };
        let normalized_target = target.file_path.replace('\\', "/");
        let Some(file_index) = guard
            .files
            .iter()
            .position(|f| f.rel_path.replace('\\', "/") == normalized_target)
        else {
            return String::new();
        };
        let dto = DefinitionDto {
            file_index,
            line: target.line,
            col: target.col,
        };
        serde_json::to_string(&dto).unwrap_or_default()
    }

    /// Returns all built-in Kiseki reference guides as a JSON array of `{ id, markdown }`.
    pub fn guides_json() -> String {
        let guides = docs::builtin_guides();
        serde_json::to_string(&guides).unwrap_or_else(|_| "[]".to_owned())
    }

    /// Returns semantic highlight spans for a standalone code snippet (`dmk`, `world`, or `wgsl`).
    pub fn highlight_snippet_json(source: String, lang: String) -> String {
        let spans: Vec<SemanticTokenDto> = match lang.to_ascii_lowercase().as_str() {
            "dmk" => semantic_tokens(&source, LanguageKind::Dmk)
                .into_iter()
                .map(|s| SemanticTokenDto {
                    line: s.line,
                    start_col: s.start_col,
                    end_col: s.end_col,
                    token: s.kind.as_str(),
                })
                .collect(),
            "world" => semantic_tokens(&source, LanguageKind::World)
                .into_iter()
                .map(|s| SemanticTokenDto {
                    line: s.line,
                    start_col: s.start_col,
                    end_col: s.end_col,
                    token: s.kind.as_str(),
                })
                .collect(),
            "wgsl" => wgsl::wgsl_semantic_tokens(&source),
            _ => Vec::new(),
        };
        serde_json::to_string(&spans).unwrap_or_else(|_| "[]".to_owned())
    }

    /// Returns the current offline video export status and FFmpeg availability as JSON.
    pub fn export_status_json(reprobe: bool, ffmpeg_path: String) -> String {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let status = exporter::current_status(reprobe, &ffmpeg_path);
            serde_json::to_string(&status).unwrap_or_else(|_| "{}".to_owned())
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (reprobe, ffmpeg_path);
            r#"{"running":false,"done":false,"cancelled":false,"currentFrame":0,"totalFrames":0,"elapsedSecs":0,"outputPath":"","error":"","ffmpegAvailable":false,"ffmpegVersion":""}"#.to_owned()
        }
    }

    /// Opens the OS save file/folder dialog for offline video or PNG sequence export.
    pub fn pick_export_destination(format: String, default_stem: String) -> String {
        #[cfg(not(target_arch = "wasm32"))]
        {
            exporter::pick_export_destination(&format, &default_stem)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (format, default_stem);
            String::new()
        }
    }

    /// Starts a background offline headless `wgpu` export job from a JSON [`exporter::ExportRequest`].
    pub fn start_video_export(request_json: String) -> String {
        #[cfg(not(target_arch = "wasm32"))]
        {
            match serde_json::from_str::<exporter::ExportRequest>(&request_json) {
                Ok(req) => exporter::start_export(shared_session(), req),
                Err(err) => format!("invalid export request JSON: {err}"),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = request_json;
            "Offline video export is only supported on desktop".to_owned()
        }
    }

    /// Requests cancellation of an active background video export job.
    pub fn cancel_video_export() {
        #[cfg(not(target_arch = "wasm32"))]
        exporter::cancel_export();
    }
}
