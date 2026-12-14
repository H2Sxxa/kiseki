//! Lightweight stdlib-only loopback HTTP/1.1 bridge exposing Kiseki Studio's live
//! [`StudioSession`] to `kiseki-mcp` (`studio_status`, `studio_open_scene`, `studio_control`).

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::{DEFAULT_MCP_PORT, McpConfig};
use crate::session::{RenderStyle, SharedSession, StudioSession, WorkspaceFileKind};

const IO_TIMEOUT: Duration = Duration::from_secs(2);
const POLL_SLEEP: Duration = Duration::from_millis(80);
const MAX_REQUEST_BYTES: usize = 64 * 1024;

/// Snapshot of the Studio MCP loopback bridge state exposed to Studio Settings UI.
#[derive(Clone, Debug)]
pub struct BridgeRuntimeState {
    pub enabled: bool,
    pub running: bool,
    pub port: u16,
    pub addr: String,
    pub error: Option<String>,
}

struct BridgeController {
    enabled: bool,
    running: bool,
    port: u16,
    error: Option<String>,
    stop_flag: Option<Arc<AtomicBool>>,
}

static BRIDGE_CTRL: OnceLock<Mutex<BridgeController>> = OnceLock::new();

fn controller() -> &'static Mutex<BridgeController> {
    BRIDGE_CTRL.get_or_init(|| {
        Mutex::new(BridgeController {
            enabled: false,
            running: false,
            port: DEFAULT_MCP_PORT,
            error: None,
            stop_flag: None,
        })
    })
}

/// Initializes the loopback Studio control bridge from `kiseki-studio.toml` (default: disabled).
///
/// An explicit `KISEKI_STUDIO_BRIDGE_ADDR` env var (`"off"` or `host:port`/`port`) overrides the file.
pub fn init_from_config(session: SharedSession, cfg: &McpConfig) {
    let raw = std::env::var("KISEKI_STUDIO_BRIDGE_ADDR")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());

    let (enabled, port) = match raw.as_deref() {
        Some(v) if v.eq_ignore_ascii_case("off") => (false, cfg.port),
        Some(v) => {
            let parsed_port = v
                .parse::<SocketAddr>()
                .map(|sa| sa.port())
                .or_else(|_| v.parse::<u16>())
                .unwrap_or(cfg.port);
            (true, parsed_port)
        }
        None => (cfg.enabled, cfg.port),
    };
    let _ = configure(session, enabled, port);
}

/// Reconfigures the loopback MCP bridge at runtime (start, stop, or rebind port).
pub fn configure(session: SharedSession, enabled: bool, port: u16) -> Result<(), String> {
    if port < 1024 {
        return Err("port must be between 1024 and 65535".to_owned());
    }
    let Ok(mut ctrl) = controller().lock() else {
        return Err("bridge controller lock poisoned".to_owned());
    };

    if ctrl.enabled == enabled && ctrl.port == port && (!enabled || ctrl.running) {
        return Ok(());
    }

    if let Some(prev_stop) = ctrl.stop_flag.take() {
        prev_stop.store(true, Ordering::Relaxed);
    }
    ctrl.enabled = enabled;
    ctrl.port = port;
    ctrl.running = false;
    ctrl.error = None;

    if !enabled {
        return Ok(());
    }

    let addr = format!("127.0.0.1:{port}");
    let listener = match TcpListener::bind(&addr) {
        Ok(l) => l,
        Err(err) => {
            let msg = format!("failed to bind {addr}: {err}");
            ctrl.error = Some(msg.clone());
            return Err(msg);
        }
    };
    if let Err(err) = listener.set_nonblocking(true) {
        let msg = format!("failed to configure listener: {err}");
        ctrl.error = Some(msg.clone());
        return Err(msg);
    }

    let stop = Arc::new(AtomicBool::new(false));
    let stop_worker = Arc::clone(&stop);
    match thread::Builder::new()
        .name(format!("kiseki-studio-bridge-{port}"))
        .spawn(move || serve_loop(listener, session, stop_worker))
    {
        Ok(_) => {
            ctrl.stop_flag = Some(stop);
            ctrl.running = true;
            Ok(())
        }
        Err(err) => {
            let msg = format!("failed to spawn bridge thread: {err}");
            ctrl.error = Some(msg.clone());
            Err(msg)
        }
    }
}

/// Returns the current runtime state of the Studio MCP bridge.
pub fn runtime_state() -> BridgeRuntimeState {
    match controller().lock() {
        Ok(ctrl) => BridgeRuntimeState {
            enabled: ctrl.enabled,
            running: ctrl.running,
            port: ctrl.port,
            addr: format!("127.0.0.1:{}", ctrl.port),
            error: ctrl.error.clone(),
        },
        Err(_) => BridgeRuntimeState {
            enabled: false,
            running: false,
            port: DEFAULT_MCP_PORT,
            addr: format!("127.0.0.1:{DEFAULT_MCP_PORT}"),
            error: Some("bridge controller lock poisoned".to_owned()),
        },
    }
}

fn serve_loop(listener: TcpListener, session: SharedSession, stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let _ = handle_connection(stream, &session);
            }
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                thread::sleep(POLL_SLEEP);
            }
            Err(_) => {
                thread::sleep(POLL_SLEEP);
            }
        }
    }
}

fn handle_connection(mut stream: TcpStream, session: &SharedSession) -> std::io::Result<()> {
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));

    let Some((method, path, body)) = read_http_request(&mut stream)? else {
        return write_json_response(&mut stream, 400, &json!({ "error": "malformed HTTP request" }));
    };

    let (status, payload) = match (method.as_str(), path.as_str()) {
        ("GET", "/v1/status") => match session.lock() {
            Ok(guard) => (200, status_value(&guard)),
            Err(_) => (500, json!({ "error": "studio session lock poisoned" })),
        },
        ("POST", "/v1/open") => handle_open(session, &body),
        ("POST", "/v1/control") => handle_control(session, &body),
        _ => (404, json!({ "error": format!("unknown endpoint: {method} {path}") })),
    };

    write_json_response(&mut stream, status, &payload)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OpenSceneRequest {
    dmk: Option<String>,
    world: Option<String>,
    shader: Option<String>,
    #[serde(default)]
    refresh: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ControlRequest {
    sim_time: Option<f64>,
    playing: Option<bool>,
    playback_speed: Option<f64>,
    render_style: Option<String>,
    camera_preset: Option<String>,
    auto_orbit: Option<bool>,
    show_grid: Option<bool>,
    show_target: Option<bool>,
    show_terrain: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BridgeDiagnostic {
    line: u32,
    column: u32,
    message: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BridgeStatus {
    workspace_name: String,
    active_dmk: Option<String>,
    active_world: Option<String>,
    active_shader: Option<String>,
    world_binding: &'static str,
    sim_time: f64,
    duration: f64,
    playing: bool,
    playback_speed: f64,
    render_style: &'static str,
    active_units: usize,
    wall_clamped: usize,
    replay_events: usize,
    lipschitz_bound: f64,
    diagnostics: Vec<BridgeDiagnostic>,
    files: Vec<String>,
}

fn handle_open(session: &SharedSession, body: &[u8]) -> (u16, Value) {
    let req: OpenSceneRequest = match serde_json::from_slice(body) {
        Ok(req) => req,
        Err(err) => return (400, json!({ "error": format!("invalid JSON body: {err}") })),
    };
    let Ok(mut guard) = session.lock() else {
        return (500, json!({ "error": "studio session lock poisoned" }));
    };

    if req.refresh {
        guard.refresh_workspace();
    }

    if let Some(dmk_query) = req.dmk.as_deref() {
        let Some(idx) = find_file_index(&guard, dmk_query, WorkspaceFileKind::Dmk) else {
            return (
                404,
                json!({ "error": format!("spell file not found: '{dmk_query}'") }),
            );
        };
        guard.select_file(idx);
    }

    if let Some(world_query) = req.world.as_deref() {
        if world_query.eq_ignore_ascii_case("auto") {
            guard.set_world_override(-2);
        } else if world_query.eq_ignore_ascii_case("empty") {
            guard.set_world_override(-1);
        } else {
            let Some(idx) = find_file_index(&guard, world_query, WorkspaceFileKind::World) else {
                return (
                    404,
                    json!({ "error": format!("world file not found: '{world_query}'") }),
                );
            };
            guard.set_world_override(idx as i32);
        }
    }

    if let Some(shader_query) = req.shader.as_deref() {
        if shader_query.eq_ignore_ascii_case("builtin") {
            guard.set_shader_override(-1);
        } else {
            let Some(idx) = find_file_index(&guard, shader_query, WorkspaceFileKind::Wgsl) else {
                return (
                    404,
                    json!({ "error": format!("shader file not found: '{shader_query}'") }),
                );
            };
            guard.set_shader_override(idx as i32);
        }
    }

    (200, status_value(&guard))
}

fn handle_control(session: &SharedSession, body: &[u8]) -> (u16, Value) {
    let req: ControlRequest = match serde_json::from_slice(body) {
        Ok(req) => req,
        Err(err) => return (400, json!({ "error": format!("invalid JSON body: {err}") })),
    };
    let Ok(mut guard) = session.lock() else {
        return (500, json!({ "error": "studio session lock poisoned" }));
    };

    if let Some(t) = req.sim_time
        && t.is_finite()
    {
        let dur = guard.telemetry.duration.max(1.0);
        guard.sim_time = t.clamp(0.0, dur);
    }
    if let Some(playing) = req.playing {
        guard.playing = playing;
    }
    if let Some(speed) = req.playback_speed
        && speed.is_finite()
    {
        guard.playback_speed = speed.clamp(0.1, 4.0);
    }
    if let Some(style) = req.render_style.as_deref() {
        guard.render_style = RenderStyle::from_str_tag(style);
    }
    if let Some(preset) = req.camera_preset.as_deref() {
        guard.set_camera_preset(preset);
    }
    if let Some(auto_orbit) = req.auto_orbit {
        guard.auto_orbit = auto_orbit;
    }
    if let Some(show_grid) = req.show_grid {
        guard.show_grid = show_grid;
    }
    if let Some(show_target) = req.show_target {
        guard.show_target = show_target;
    }
    if let Some(show_terrain) = req.show_terrain {
        guard.show_terrain = show_terrain;
    }

    (200, status_value(&guard))
}

fn find_file_index(session: &StudioSession, query: &str, kind: WorkspaceFileKind) -> Option<usize> {
    let needle = query.trim().replace('\\', "/");
    let needle_with_ext = format!("{needle}.{}", kind.extension());
    session.files.iter().position(|f| {
        f.kind == kind
            && (f.rel_path.eq_ignore_ascii_case(&needle)
                || f.name.eq_ignore_ascii_case(&needle)
                || f.name.eq_ignore_ascii_case(&needle_with_ext))
    })
}

fn status_value(session: &StudioSession) -> Value {
    let active_dmk = session
        .files
        .get(session.active_dmk)
        .map(|f| f.rel_path.clone());
    let active_world = session
        .active_world
        .and_then(|idx| session.files.get(idx))
        .map(|f| f.rel_path.clone());
    let active_shader = session
        .active_shader
        .and_then(|idx| session.files.get(idx))
        .map(|f| f.rel_path.clone());
    let diagnostics = session
        .diagnostics
        .iter()
        .map(|d| BridgeDiagnostic {
            line: d.line + 1,
            column: d.column + 1,
            message: d.message.clone(),
        })
        .collect();
    let files = session.files.iter().map(|f| f.rel_path.clone()).collect();

    let status = BridgeStatus {
        workspace_name: session.workspace_name(),
        active_dmk,
        active_world,
        active_shader,
        world_binding: session.world_binding.as_str(),
        sim_time: session.sim_time,
        duration: session.telemetry.duration,
        playing: session.playing,
        playback_speed: session.playback_speed,
        render_style: session.render_style.as_str(),
        active_units: session.telemetry.active_units,
        wall_clamped: session.telemetry.wall_clamped,
        replay_events: session.telemetry.replay_events,
        lipschitz_bound: session.telemetry.lipschitz_bound,
        diagnostics,
        files,
    };
    serde_json::to_value(status).unwrap_or_else(|_| json!({}))
}

fn read_http_request(stream: &mut TcpStream) -> std::io::Result<Option<(String, String, Vec<u8>)>> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    let header_end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if buf.len() >= MAX_REQUEST_BYTES {
            return Ok(None);
        }
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
    };

    let header_str = match std::str::from_utf8(&buf[..header_end]) {
        Ok(s) => s,
        Err(_) => return Ok(None),
    };
    let mut lines = header_str.lines();
    let Some(request_line) = lines.next() else {
        return Ok(None);
    };
    let mut parts = request_line.split_whitespace();
    let (Some(method), Some(path)) = (parts.next(), parts.next()) else {
        return Ok(None);
    };

    let content_length: usize = lines
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            if name.trim().eq_ignore_ascii_case("content-length") {
                value.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0)
        .min(MAX_REQUEST_BYTES);

    let body_start = header_end + 4;
    let mut body = buf[body_start..].to_vec();
    while body.len() < content_length {
        let remaining = content_length - body.len();
        let to_read = remaining.min(chunk.len());
        let n = stream.read(&mut chunk[..to_read])?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);

    Ok(Some((method.to_owned(), path.to_owned(), body)))
}

fn write_json_response(stream: &mut TcpStream, status: u16, payload: &Value) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        _ => "Internal Server Error",
    };
    let body = serde_json::to_string(payload).unwrap_or_else(|_| "{}".to_owned());
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n\
         {body}",
        body.len()
    );
    stream.write_all(response.as_bytes())?;
    stream.flush()
}
