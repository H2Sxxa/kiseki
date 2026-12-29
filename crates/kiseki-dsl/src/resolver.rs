//! Relative module resolution for `.dmk` v0.3 `use ... from "./..."` imports.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

/// Abstraction for resolving relative `.dmk` module imports (`use ... from "./..."`).
pub trait ModuleResolver {
    /// Resolves `import_spec` relative to `from_path`, returning `(normalized_path, source_text)`.
    fn resolve(&self, from_path: &str, import_spec: &str) -> Result<(String, String), String>;
}

/// Normalizes a relative import specifier (e.g. `"./common"`, `"../shared/bullets"`) against
/// `from_path` into a canonical `/`-separated path with a `.dmk` extension.
pub fn normalize_import_path(from_path: &str, import_spec: &str) -> Result<String, String> {
    let spec = import_spec.trim();
    if spec.is_empty() {
        return Err("empty module import path".to_owned());
    }
    let with_ext = if spec.ends_with(".dmk") {
        spec.to_owned()
    } else {
        format!("{spec}.dmk")
    };

    let base_dir = Path::new(&from_path.replace('\\', "/"))
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let joined = if Path::new(&with_ext).is_absolute() {
        PathBuf::from(&with_ext)
    } else {
        base_dir.join(with_ext.replace('\\', "/"))
    };

    Ok(normalize_path_buf(&joined))
}

fn normalize_path_buf(path: &Path) -> String {
    let mut prefix: Option<String> = None;
    let mut has_root = false;
    let mut parts: Vec<String> = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => {
                prefix = Some(p.as_os_str().to_string_lossy().replace('\\', "/"));
            }
            Component::RootDir => has_root = true,
            Component::CurDir => {}
            Component::ParentDir => {
                if let Some(last) = parts.last()
                    && last != ".."
                {
                    parts.pop();
                } else if !has_root {
                    parts.push("..".to_owned());
                }
            }
            Component::Normal(seg) => {
                parts.push(seg.to_string_lossy().into_owned());
            }
        }
    }
    let mut out = String::new();
    if let Some(p) = prefix {
        out.push_str(&p);
    }
    if has_root {
        out.push('/');
    }
    out.push_str(&parts.join("/"));
    out
}

/// Filesystem-backed [`ModuleResolver`] resolving relative `.dmk` imports on disk.
#[derive(Clone, Debug, Default)]
pub struct FsModuleResolver;

impl ModuleResolver for FsModuleResolver {
    fn resolve(&self, from_path: &str, import_spec: &str) -> Result<(String, String), String> {
        let normalized = normalize_import_path(from_path, import_spec)?;
        let source = std::fs::read_to_string(&normalized)
            .map_err(|err| format!("failed to read module '{normalized}': {err}"))?;
        Ok((normalized, source))
    }
}

/// In-memory [`ModuleResolver`] backed by normalized `/`-separated paths (for WASM, Studio buffers, and tests).
#[derive(Clone, Debug, Default)]
pub struct MemoryModuleResolver {
    files: HashMap<String, String>,
}

impl MemoryModuleResolver {
    /// Creates an empty in-memory module resolver.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a module source under `path` (normalized with `/` separators).
    pub fn insert(&mut self, path: impl Into<String>, source: impl Into<String>) {
        let key = normalize_path_buf(Path::new(&path.into().replace('\\', "/")));
        self.files.insert(key, source.into());
    }
}

impl ModuleResolver for MemoryModuleResolver {
    fn resolve(&self, from_path: &str, import_spec: &str) -> Result<(String, String), String> {
        let normalized = normalize_import_path(from_path, import_spec)?;
        let source = self
            .files
            .get(&normalized)
            .cloned()
            .ok_or_else(|| format!("module '{normalized}' not found"))?;
        Ok((normalized, source))
    }
}
