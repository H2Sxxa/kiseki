//! Native Rust module (`nshm`) for Kiseki Studio.
//!
//! Exports:
//! - Direct2D hardware stage component [`stage::KisekiStage`];
//! - GPU renderer `"kiseki/viewport"` ([`viewport::KisekiViewportRenderer`]);
//! - Native module [`KisekiStudio`] for `.dmk` + `.world` file management, live compilation,
//!   deterministic `f64` timeline control, and programmable `ReplayLog` / SDF terrain inspection.

mod session;
mod stage;
mod viewport;

use std::sync::{Arc, Mutex, OnceLock};

use kiseki_lsp::{
    LanguageKind, complete_dmk, complete_world, param_hints, rich_hover_dmk, rich_hover_world,
    semantic_tokens, strip_lsp_snippet,
};
use nsh_core::prelude::*;
use nsh_gpu::GpuRegistry;
use serde::Serialize;
use tower_lsp::lsp_types::{CompletionItemKind, Documentation, Position};

use crate::session::{SharedSession, StudioSession};
use crate::stage::KisekiStage;
use crate::viewport::KisekiViewportRenderer;

static STUDIO_SESSION: OnceLock<SharedSession> = OnceLock::new();

pub(crate) fn shared_session() -> SharedSession {
    Arc::clone(STUDIO_SESSION.get_or_init(|| Arc::new(Mutex::new(StudioSession::new()))))
}

/// Registers Kiseki Studio's native viewport, Direct2D stage component, and Rust simulation bridge.
#[native_module("kiseki-studio-native")]
fn native(registry: &mut Registry) {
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

        let dto = StudioSnapshotDto {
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

    /// Toggles automatic gentle camera orbiting during playback.
    pub fn set_auto_orbit(enabled: bool) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.auto_orbit = enabled;
        }
    }

    /// Toggles the 3D analytical ground grid in the viewport.
    pub fn set_show_grid(enabled: bool) {
        if let Ok(mut guard) = shared_session().lock() {
            guard.show_grid = enabled;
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
            return "[]".to_owned();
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

fn wgsl_semantic_tokens(source: &str) -> Vec<SemanticTokenDto> {
    let mut out = Vec::new();
    for (line_idx, raw) in source.lines().enumerate() {
        let line = line_idx as u32;
        let bytes = raw.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                out.push(SemanticTokenDto {
                    line,
                    start_col: i as u32,
                    end_col: bytes.len() as u32,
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
                    start_col: start as u32,
                    end_col: i as u32,
                    token: "property",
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
                    start_col: start as u32,
                    end_col: i as u32,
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
                    | "mat3x3" | "array" | "uniform" => Some("type"),
                    _ if i < bytes.len() && bytes[i] == b'(' => Some("function"),
                    _ => None,
                };
                if let Some(tok) = token {
                    out.push(SemanticTokenDto {
                        line,
                        start_col: start as u32,
                        end_col: i as u32,
                        token: tok,
                    });
                }
                continue;
            }
            i += 1;
        }
    }
    out
}
