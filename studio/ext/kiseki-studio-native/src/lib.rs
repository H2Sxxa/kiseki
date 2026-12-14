//! Native Rust module (`nshm`) for Kiseki Studio.
//!
//! Exports:
//! - Direct2D hardware stage component [`stage::KisekiStage`];
//! - GPU renderer `"kiseki/viewport"` ([`viewport::KisekiViewportRenderer`]);
//! - Native module [`KisekiStudio`] for `.dmk` + `.world` file management, live compilation,
//!   deterministic `f64` timeline control, and programmable `ReplayLog` / SDF terrain inspection.

mod bridge;
mod config;
mod mesh3d;
mod session;
mod stage;
mod viewport;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use kiseki_lsp::{
    LanguageKind, complete_dmk, complete_world, param_hints, rich_hover_dmk, rich_hover_world,
    semantic_tokens, strip_lsp_snippet,
};
use nsh_core::prelude::*;
use nsh_gpu::GpuRegistry;
use serde::Serialize;
use tower_lsp::lsp_types::{CompletionItemKind, Documentation, Position};

use crate::config::{McpConfig, StudioConfig, UiConfigPatch, ViewportConfig};
use crate::session::{SharedSession, StudioSession};
use crate::stage::KisekiStage;
use crate::viewport::KisekiViewportRenderer;

static STUDIO_SESSION: OnceLock<SharedSession> = OnceLock::new();

pub(crate) fn shared_session() -> SharedSession {
    Arc::clone(STUDIO_SESSION.get_or_init(|| {
        let mut session = StudioSession::new();
        let cfg_path = StudioConfig::file_path(&PathBuf::from(session.project_root_path()));
        let cfg = StudioConfig::load(&cfg_path);
        session.render_style = crate::session::RenderStyle::from_str_tag(&cfg.viewport.render_style);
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
    let path = StudioConfig::file_path(&PathBuf::from(guard.project_root_path()));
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
        render_style: guard.render_style.as_str().to_owned(),
        auto_orbit: guard.auto_orbit,
        show_grid: guard.show_grid,
    };
    cfg.save(&path)
}

/// Registers Kiseki Studio's native viewport, Direct2D stage component, and Rust simulation bridge.
#[native_module("kiseki-studio-native")]
fn native(registry: &mut Registry) {
    let session = shared_session();
    let mcp_cfg = session
        .lock()
        .ok()
        .map(|g| StudioConfig::load(&StudioConfig::file_path(&PathBuf::from(g.project_root_path()))).mcp)
        .unwrap_or_default();
    bridge::init_from_config(session, &mcp_cfg);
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
struct SemanticTokenDto {
    line: u32,
    start_col: u32,
    end_col: u32,
    token: &'static str,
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
struct RichHoverDto {
    badge: String,
    signature: String,
    summary: String,
    params: Vec<HoverParamDto>,
    example: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LspCompletionItemDto {
    label: String,
    kind: &'static str,
    detail: Option<String>,
    documentation: Option<String>,
    insert_text: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StudioSnapshotDto {
    workspace_name: String,
    project_root: String,
    mcp_enabled: bool,
    mcp_running: bool,
    mcp_port: u16,
    mcp_addr: String,
    mcp_error: String,
    files: Vec<FileSummaryDto>,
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
    render_style: &'static str,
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

        let mcp = bridge::runtime_state();
        let dto = StudioSnapshotDto {
            workspace_name: guard.workspace_name(),
            project_root: guard.project_root_path(),
            mcp_enabled: mcp.enabled,
            mcp_running: mcp.running,
            mcp_port: mcp.port,
            mcp_addr: mcp.addr,
            mcp_error: mcp.error.unwrap_or_default(),
            files,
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
            render_style: guard.render_style.as_str(),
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

    /// Selects a `.dmk` or `.world` file by index and recompiles it.
    pub fn select_file(index: u32) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.select_file(index as usize);
        }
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

    /// Rescans `{workspace}` from disk while preserving unsaved dirty buffers.
    pub fn refresh_workspace() {
        if let Ok(mut guard) = shared_session().lock() {
            guard.refresh_workspace();
        }
    }

    /// Updates the active `.dmk` or `.world` source text and immediately recompiles it.
    pub fn update_source(source: String) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.update_active_source(source);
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
        let session = shared_session();
        let Ok(guard) = session.lock() else {
            return "{}".to_owned();
        };
        let path = StudioConfig::file_path(&PathBuf::from(guard.project_root_path()));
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
    pub fn set_auto_orbit(enabled: bool) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.auto_orbit = enabled;
        }
        let _ = persist_studio_config(None);
    }

    /// Toggles the 3D analytical ground grid in the viewport.
    pub fn set_show_grid(enabled: bool) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.show_grid = enabled;
        }
        let _ = persist_studio_config(None);
    }

    /// Switches the built-in bullet rendering style between `"3d"` (instanced meshes) and `"2d"` (SDF billboards).
    pub fn set_render_style(style: String) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.render_style = crate::session::RenderStyle::from_str_tag(&style);
        }
        let _ = persist_studio_config(None);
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
            None => wgsl_semantic_tokens(&file.content),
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
            let items = wgsl_completions(&file.content, line, column);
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
            LanguageKind::Dmk => rich_hover_dmk(&file.content, pos),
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
}

fn wgsl_completions(source: &str, line: u32, column: u32) -> Vec<LspCompletionItemDto> {
    let line_text = source.lines().nth(line as usize).unwrap_or("");
    let col = (column as usize).min(line_text.len());
    let prefix = line_text[..col].trim_start();
    if prefix.starts_with("//") {
        if prefix.contains('@') {
            return vec![LspCompletionItemDto {
                label: "@atlas".to_owned(),
                kind: "property",
                detail: Some("// @atlas <id> = <symbol>".to_owned()),
                documentation: Some(
                    "Expose a numeric atlas branch to `.dmk` files via `import asset { <symbol> }`."
                        .to_owned(),
                ),
                insert_text: Some("@atlas 8 = custom_shape".to_owned()),
            }];
        }
        return Vec::new();
    }
    let entries: &[(&str, &str, &str, &str)] = &[
        ("u_camera.cam_right.w", "variable", "f32 (sim_time)", "Current simulation time in seconds."),
        ("in.local_uv", "field", "vec2<f32>", "Local quad/capsule UV coordinates."),
        ("in.color", "field", "vec4<f32>", "Linear RGBA color from ExportInstanceAbi."),
        ("in.emissive", "field", "f32", "HDR emissive multiplier."),
        ("in.atlas_id", "field", "f32", "Resolved host atlas/asset ID."),
        ("in.dissolve", "field", "f32", "Dissolve progress in 0.0..1.0."),
        ("in.capsule_meta", "field", "vec2<f32>", "[half_len, tube_r] for capsules (tube_r < 0 for 3D rings)."),
        ("smoothstep", "function", "smoothstep(e0, e1, x)", "Hermite interpolation between e0 and e1."),
        ("clamp", "function", "clamp(x, min, max)", "Clamp value to [min, max]."),
        ("mix", "function", "mix(a, b, t)", "Linear interpolation between a and b."),
        ("length", "function", "length(v)", "Euclidean vector length."),
        ("dot", "function", "dot(a, b)", "Vector dot product."),
        ("normalize", "function", "normalize(v)", "Unit-length vector."),
        ("exp", "function", "exp(x)", "Natural exponential e^x."),
        ("vec2<f32>", "keyword", "type", "2D f32 vector."),
        ("vec3<f32>", "keyword", "type", "3D f32 vector."),
        ("vec4<f32>", "keyword", "type", "4D f32 vector."),
    ];
    entries
        .iter()
        .map(|&(label, kind, detail, doc)| LspCompletionItemDto {
            label: label.to_owned(),
            kind,
            detail: Some(detail.to_owned()),
            documentation: Some(doc.to_owned()),
            insert_text: Some(label.to_owned()),
        })
        .collect()
}

fn wgsl_semantic_tokens(source: &str) -> Vec<SemanticTokenDto> {
    let mut out = Vec::new();
    for (line_idx, raw) in source.lines().enumerate() {
        let line = line_idx as u32;
        let bytes = raw.as_bytes();
        let to_u16 = |b: usize| raw[..b.min(raw.len())].encode_utf16().count() as u32;
        let mut i = 0;
        while i < bytes.len() {
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                out.push(SemanticTokenDto {
                    line,
                    start_col: to_u16(i),
                    end_col: to_u16(bytes.len()),
                    token: "comment",
                });
                break;
            }
            if bytes[i] == b'@' {
                let start = i;
                i += 1;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                out.push(SemanticTokenDto {
                    line,
                    start_col: to_u16(start),
                    end_col: to_u16(i),
                    token: "attr",
                });
                continue;
            }
            if bytes[i].is_ascii_digit() {
                let start = i;
                while i < bytes.len()
                    && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.')
                {
                    i += 1;
                }
                out.push(SemanticTokenDto {
                    line,
                    start_col: to_u16(start),
                    end_col: to_u16(i),
                    token: "number",
                });
                continue;
            }
            if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let word = &raw[start..i];
                let token = match word {
                    "fn" | "struct" | "let" | "var" | "const" | "return" | "if" | "else"
                    | "for" | "while" | "loop" | "break" | "continue" | "discard" | "switch"
                    | "case" | "default" => Some("keyword"),
                    "f32" | "u32" | "i32" | "bool" | "vec2" | "vec3" | "vec4" | "mat4x4"
                    | "mat3x3" | "array" | "uniform" => Some("built"),
                    _ if i < bytes.len() && bytes[i] == b'(' => Some("title"),
                    _ => None,
                };
                if let Some(tok) = token {
                    out.push(SemanticTokenDto {
                        line,
                        start_col: to_u16(start),
                        end_col: to_u16(i),
                        token: tok,
                    });
                }
                continue;
            }
            i += raw[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    out
}
