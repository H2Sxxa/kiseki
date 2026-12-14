//! Persistent TOML configuration (`kiseki-studio.toml`) for Kiseki Studio.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Default loopback port for Kiseki Studio's live MCP control bridge.
pub const DEFAULT_MCP_PORT: u16 = 47321;

/// Persisted MCP live bridge configuration (`[mcp]` section).
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct McpConfig {
    /// Whether the loopback MCP live bridge starts automatically (defaults to `false`).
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

/// Persisted viewport preferences (`[viewport]` section).
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct ViewportConfig {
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
            render_style: "3d".to_owned(),
            auto_orbit: true,
            show_grid: true,
        }
    }
}

/// Root Kiseki Studio configuration serialized to `kiseki-studio.toml`.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct StudioConfig {
    /// MCP live bridge settings.
    pub mcp: McpConfig,
    /// 3D viewport preferences.
    pub viewport: ViewportConfig,
}

impl StudioConfig {
    /// Returns the canonical `kiseki-studio.toml` path under `project_root`.
    pub fn file_path(project_root: &Path) -> PathBuf {
        project_root.join("kiseki-studio.toml")
    }

    /// Loads `kiseki-studio.toml` from `path`, falling back to defaults if missing or invalid.
    pub fn load(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        toml::from_str(&raw).unwrap_or_default()
    }

    /// Writes `self` as formatted TOML to `path`.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let body = toml::to_string_pretty(self)
            .map_err(|err| format!("failed to serialize kiseki-studio.toml: {err}"))?;
        let full = format!("# Kiseki Studio configuration\n\n{body}");
        fs::write(path, full)
            .map_err(|err| format!("failed to write '{}': {err}", path.display()))
    }
}
