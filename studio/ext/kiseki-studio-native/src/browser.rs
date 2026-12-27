//! Browser persistence uses a single atomic write per workspace operation.
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;

use wasm_bindgen::prelude::*;
use web_sys::Storage;

use crate::BridgeRuntimeState;
use crate::config::{DEFAULT_MCP_PORT, StudioConfig};
use crate::session::{SharedSession, WorkspaceFileEntry};

const WORKSPACE: &str = "dev.kiseki.studio.workspace.v1";
const ASSETS: &str = "dev.kiseki.studio.assets.v1";
const CONFIG: &str = "dev.kiseki.studio.config.v1";
type Files = BTreeMap<String, String>;

thread_local! {
    // Compare against the last successful read to detect stale tabs before writing.
    static LAST_READ: RefCell<Option<String>> = const { RefCell::new(None) };
    static STARTUP_ERROR: RefCell<String> = const { RefCell::new(String::new()) };
}

#[wasm_bindgen(inline_js = r#"
export function has_gpu_api() {
  return !!navigator.gpu;
}

export function download_text(name, content) {
  const link = document.createElement("a");
  link.download = name;
  link.href = URL.createObjectURL(new Blob([content], { type: "text/plain;charset=utf-8" }));
  try {
    link.click();
  } finally {
    setTimeout(() => URL.revokeObjectURL(link.href), 1000);
  }
}
"#)]
extern "C" {
    #[wasm_bindgen(catch)]
    fn download_text(name: &str, content: &str) -> Result<(), JsValue>;
    pub fn has_gpu_api() -> bool;
}

pub fn download(name: &str, content: &str) -> Result<(), String> {
    download_text(name, content).map_err(|err| format!("download failed: {err:?}"))
}

pub fn report_error(message: String) {
    web_sys::console::error_1(&JsValue::from_str(&message));
    STARTUP_ERROR.set(message);
}

pub fn startup_error() -> String {
    STARTUP_ERROR.take()
}

fn storage() -> Result<Storage, String> {
    web_sys::window()
        .ok_or("missing browser window")?
        .local_storage()
        .map_err(|err| format!("browser storage denied: {err:?}"))?
        .ok_or_else(|| "browser storage disabled".to_owned())
}

fn read(key: &str) -> Result<Option<String>, String> {
    storage()?
        .get_item(key)
        .map_err(|err| format!("cannot read {key}: {err:?}"))
}

fn write(key: &str, value: &str) -> Result<(), String> {
    storage()?
        .set_item(key, value)
        .map_err(|err| format!("cannot save {key}: {err:?}"))
}

pub fn load_config() -> Result<StudioConfig, String> {
    match read(CONFIG)? {
        Some(text) => serde_json::from_str(&text).map_err(|err| format!("invalid settings: {err}")),
        None => Ok(StudioConfig::default()),
    }
}

pub fn save_config(config: &StudioConfig) -> Result<(), String> {
    let text = serde_json::to_string(config).map_err(|err| err.to_string())?;
    write(CONFIG, &text)
}

fn examples() -> Files {
    macro_rules! assets {
        ($($path:literal),+ $(,)?) => {
            Files::from([$(
                ($path.to_owned(), include_str!(concat!("../../../../assets/", $path)).to_owned())
            ),+])
        };
    }
    assets!(
        "spells/starter.dmk",
        "spells/master_spark.dmk",
        "spells/sentinel_prism.dmk",
        "spells/touhou_phantasm.dmk",
        "worlds/arena_demo.world",
        "worlds/master_spark.world",
        "worlds/sentinel_prism.world",
        "worlds/touhou_phantasm.world",
    )
}

fn decode(raw: Option<&str>) -> Result<Files, String> {
    match raw {
        Some(text) => serde_json::from_str(text).map_err(|err| format!("invalid workspace: {err}")),
        None => Ok(examples()),
    }
}

pub fn discover_workspace_files(root: &Path) -> Result<Vec<WorkspaceFileEntry>, String> {
    let raw = read(WORKSPACE)?;
    let files = decode(raw.as_deref())?;
    let entries = files
        .into_iter()
        .map(|(path, content)| {
            let name = path.rsplit('/').next().ok_or("missing filename")?;
            let entry = WorkspaceFileEntry::from_text(root, name.to_owned(), content)?;
            if entry.rel_path != path {
                return Err(format!("invalid workspace path: {path}"));
            }
            Ok(entry)
        })
        .collect::<Result<Vec<_>, String>>()?;
    LAST_READ.set(raw);
    Ok(entries)
}

// Only change the persisted file in question. Other buffers may have unsaved edits.
fn update(change: impl FnOnce(&mut Files)) -> Result<(), String> {
    let raw = read(WORKSPACE)?;
    if LAST_READ.with_borrow(|previous| *previous != raw) {
        return Err("Workspace changed in another tab. Refresh before saving.".to_owned());
    }
    let mut files = decode(raw.as_deref())?;
    change(&mut files);
    let text = serde_json::to_string(&files).map_err(|err| err.to_string())?;
    write(WORKSPACE, &text)?;
    LAST_READ.set(Some(text));
    Ok(())
}

pub fn save(path: &str, content: &str) -> Result<(), String> {
    update(|files| {
        files.insert(path.to_owned(), content.to_owned());
    })
}

pub fn rename(old: &str, new: &str) -> Result<(), String> {
    update(|files| {
        if let Some(content) = files.remove(old) {
            files.insert(new.to_owned(), content);
        }
    })
}

pub fn delete(path: &str) -> Result<(), String> {
    update(|files| {
        files.remove(path);
    })
}

/// Discards persisted browser workspace edits and restores bundled built-in demo examples.
pub fn reset() -> Result<(), String> {
    storage()?
        .remove_item(WORKSPACE)
        .map_err(|err| format!("cannot reset {WORKSPACE}: {err:?}"))?;
    let _ = storage()?.remove_item(ASSETS);
    LAST_READ.set(None);
    Ok(())
}

/// Saves a Base64-encoded binary asset (e.g. PNG texture) into browser virtual storage.
pub fn save_binary_asset(rel_path: &str, base64: &str) -> Result<(), String> {
    let mut assets: Files = match read(ASSETS)? {
        Some(text) => serde_json::from_str(&text).unwrap_or_default(),
        None => Files::new(),
    };
    assets.insert(rel_path.to_owned(), base64.to_owned());
    let text = serde_json::to_string(&assets).map_err(|err| err.to_string())?;
    write(ASSETS, &text)
}

/// Loads a binary asset (e.g. PNG texture) from browser virtual storage.
pub fn load_binary_asset(rel_path: &str) -> Option<Vec<u8>> {
    let raw = read(ASSETS).ok()??;
    let assets: Files = serde_json::from_str(&raw).ok()?;
    let b64 = assets
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(rel_path))
        .map(|(_, v)| v)?;
    crate::textures::decode_base64(b64).ok()
}

pub fn runtime_state() -> BridgeRuntimeState {
    BridgeRuntimeState {
        enabled: false,
        running: false,
        port: DEFAULT_MCP_PORT,
        addr: String::new(),
        error: None,
    }
}

pub fn configure(_: SharedSession, _: bool, _: u16) -> Result<(), String> {
    Err("The MCP server requires desktop Studio".to_owned())
}
