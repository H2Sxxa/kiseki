//! Persistent unified TOML configuration (`kiseki-studio.toml`) for Kiseki Studio.

#[cfg(not(target_arch = "wasm32"))]
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Default loopback port for Kiseki Studio's live MCP control bridge.
pub const DEFAULT_MCP_PORT: u16 = 47321;

/// Persisted appearance and locale settings (`[general]` section).
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct GeneralConfig {
    /// UI color theme (`"dark"`, `"light"`, or `"system"`).
    pub theme: String,
    /// Interface locale (`"zh-CN"` or `"en-US"`).
    pub locale: String,
    /// Primary interface font (`"google-sans-flex"`, `"system"`, or an installed system font family name).
    pub ui_font: String,
    /// Fallback interface font for CJK / missing glyphs (`"system"` or an installed system font family name).
    pub ui_fallback_font: String,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            theme: "dark".to_owned(),
            locale: "zh-CN".to_owned(),
            ui_font: "google-sans-flex".to_owned(),
            ui_fallback_font: "system".to_owned(),
        }
    }
}

/// Policy for preparing viewport instances. Rasterization always uses the GPU.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AccelerationMode {
    #[default]
    Auto,
    Cpu,
    Gpu,
}

/// Persisted viewport preferences (`[viewport]` section).
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct ViewportConfig {
    pub acceleration_mode: AccelerationMode,
    /// Built-in bullet render style (`"3d"` or `"2d"`).
    pub render_style: String,
    /// Whether the camera gently orbits during playback.
    pub auto_orbit: bool,
    /// Whether the analytical ground grid is visible.
    pub show_grid: bool,
}

impl Default for ViewportConfig {
    fn default() -> Self {
        Self {
            acceleration_mode: AccelerationMode::Auto,
            render_style: "3d".to_owned(),
            auto_orbit: true,
            show_grid: true,
        }
    }
}

/// Persisted code editor preferences (`[editor]` section).
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct EditorConfig {
    /// Automatically write edits after typing stops.
    pub auto_save: bool,
    /// Editor font size in pixels.
    pub font_size: u32,
    /// Soft wrap long lines.
    pub soft_wrap: bool,
    /// Show line numbers in the gutter.
    pub line_numbers: bool,
    /// Render indent guides.
    pub indent_guides: bool,
    /// Highlight active emit and world event lines during playback.
    pub live_exec_highlight: bool,
    /// Show inline parameter hints before positional primitive arguments.
    pub param_hints: bool,
}

impl Default for EditorConfig {
    fn default() -> Self {
        Self {
            auto_save: true,
            font_size: 12,
            soft_wrap: false,
            line_numbers: true,
            indent_guides: false,
            live_exec_highlight: true,
            param_hints: true,
        }
    }
}

/// Persisted workspace pane and player overlay visibility (`[widgets]` section).
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct WidgetsConfig {
    /// Show File Tree Explorer pane.
    pub file_tree: bool,
    /// Show DMK/World Code Editor pane.
    pub editor: bool,
    /// Show 3D Player Stage pane.
    pub player: bool,
    /// Show live execution trace diagnostic overlay (default: `false`).
    pub exec_overlay: bool,
    /// Show World & SDF diagnostic overlay (default: `false`).
    pub sandbox_overlay: bool,
    /// Show bottom timeline playbar (default: `true`).
    pub timeline: bool,
}

impl Default for WidgetsConfig {
    fn default() -> Self {
        Self {
            file_tree: true,
            editor: true,
            player: true,
            exec_overlay: false,
            sandbox_overlay: false,
            timeline: true,
        }
    }
}

/// Persisted MCP live bridge configuration (`[mcp]` section).
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct McpConfig {
    /// Whether the loopback MCP live bridge starts automatically (default: `false`).
    pub enabled: bool,
    /// Loopback `127.0.0.1` port (`1024..=65535`).
    pub port: u16,
}

impl Default for McpConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            port: DEFAULT_MCP_PORT,
        }
    }
}

/// Persisted workspace history (`[workspace]` section).
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct WorkspaceConfig {
    /// Last opened workspace directory path (auto-opened on desktop startup when valid).
    pub last_workspace: Option<String>,
    /// Recently opened workspace directory paths (most recent first, up to 8).
    pub recent_workspaces: Vec<String>,
}

/// Root Kiseki Studio configuration serialized to `kiseki-studio.toml`.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct StudioConfig {
    /// Workspace history and last active directory.
    pub workspace: WorkspaceConfig,
    /// Appearance and locale preferences.
    pub general: GeneralConfig,
    /// 3D viewport preferences.
    pub viewport: ViewportConfig,
    /// Code editor preferences.
    pub editor: EditorConfig,
    /// Workspace panes and player overlays.
    pub widgets: WidgetsConfig,
    /// MCP live bridge settings.
    pub mcp: McpConfig,
}

/// Subset of [`StudioConfig`] owned by the TSX UI layer (saved via `save_ui_config_json`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UiConfigPatch {
    pub general: Option<GeneralConfig>,
    pub editor: Option<EditorConfig>,
    pub widgets: Option<WidgetsConfig>,
}

impl StudioConfig {
    /// Returns the stable application config path (`kiseki-studio.toml`).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn app_config_path() -> PathBuf {
        let local = PathBuf::from("kiseki-studio.toml");
        if local.exists() {
            return local;
        }
        let parent = PathBuf::from("../kiseki-studio.toml");
        if parent.exists() {
            return parent;
        }
        if let Some(base) = std::env::var_os("APPDATA")
            .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        {
            let dir = PathBuf::from(base).join("kiseki-studio");
            let _ = fs::create_dir_all(&dir);
            return dir.join("kiseki-studio.toml");
        }
        if let Some(home) = std::env::var_os("HOME") {
            let dir = PathBuf::from(home).join(".config").join("kiseki-studio");
            let _ = fs::create_dir_all(&dir);
            return dir.join("kiseki-studio.toml");
        }
        local
    }

    #[cfg(target_arch = "wasm32")]
    pub fn app_config_path() -> PathBuf {
        PathBuf::from("kiseki-studio.toml")
    }

    /// Records `path` as both `last_workspace` and the top entry of `recent_workspaces` (max 8).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn record_recent_workspace(&mut self, path: &str) {
        let normalized = path.replace('\\', "/");
        self.workspace
            .recent_workspaces
            .retain(|p| !p.eq_ignore_ascii_case(&normalized));
        self.workspace.recent_workspaces.insert(0, normalized.clone());
        self.workspace.recent_workspaces.truncate(8);
        self.workspace.last_workspace = Some(normalized);
    }

    /// Removes `path` from `recent_workspaces` and clears `last_workspace` if it matched.
    pub fn remove_recent_workspace(&mut self, path: &str) {
        let normalized = path.replace('\\', "/");
        self.workspace
            .recent_workspaces
            .retain(|p| !p.eq_ignore_ascii_case(&normalized));
        if self
            .workspace
            .last_workspace
            .as_deref()
            .is_some_and(|p| p.eq_ignore_ascii_case(&normalized))
        {
            self.workspace.last_workspace = None;
        }
    }

    /// Loads `kiseki-studio.toml` from `path`, falling back to defaults if missing or invalid.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        toml::from_str(&raw).unwrap_or_default()
    }

    #[cfg(target_arch = "wasm32")]
    pub fn load(_: &Path) -> Self {
        crate::browser::load_config().unwrap_or_else(|error| {
            crate::browser::report_error(error);
            Self::default()
        })
    }

    #[cfg(target_arch = "wasm32")]
    pub fn save(&self, _: &Path) -> Result<(), String> {
        crate::browser::save_config(self)
    }

    /// Writes `self` as formatted TOML to `path`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let body = toml::to_string_pretty(self)
            .map_err(|err| format!("failed to serialize kiseki-studio.toml: {err}"))?;
        let full = format!("# Kiseki Studio configuration\n\n{body}");
        fs::write(path, full)
            .map_err(|err| format!("failed to write '{}': {err}", path.display()))
    }
}
