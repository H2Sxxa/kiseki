//! Extended workspace file/folder/asset operations for [`StudioSession`]:
//! - Create file in arbitrary directory, create/rename/move/delete folders
//! - Move files and PNG assets across directories
//! - Reveal in OS file manager (desktop only)
//! - Lightweight desktop external filesystem change detection

#[cfg(not(target_arch = "wasm32"))]
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use std::process::Command;
#[cfg(not(target_arch = "wasm32"))]
use std::time::UNIX_EPOCH;

use super::workspace::{WorkspaceFileEntry, WorkspaceFileKind, discover_workspace_assets};
use super::{DEFAULT_BILLBOARD_WGSL, DEFAULT_DMK_SOURCE, DEFAULT_WORLD_SOURCE, StudioSession};

/// Snapshot of a deleted file, asset, or folder for instant `Ctrl+Z` restore.
#[derive(Clone, Debug)]
pub(super) struct DeletedSnapshot {
    pub label: String,
    pub dirs: Vec<String>,
    pub text_files: Vec<(String, WorkspaceFileKind, String)>,
    pub binary_assets: Vec<(String, Vec<u8>)>,
}

const MAX_UNDO_DELETE: usize = 20;

/// Validates and normalizes a workspace-relative POSIX path (no leading/trailing `/`, no `..`).
pub(super) fn normalize_rel_path(raw: &str) -> Result<String, String> {
    let cleaned = raw.trim().replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for seg in cleaned.split('/') {
        let s = seg.trim();
        if s.is_empty() || s == "." {
            continue;
        }
        if s == ".." || s.contains('\0') || s.contains(':') {
            return Err(format!("invalid path segment '{s}'"));
        }
        parts.push(s);
    }
    if parts.is_empty() {
        return Err("path must not be empty".to_owned());
    }
    Ok(parts.join("/"))
}

/// Validates and normalizes an optional directory path (empty string means workspace root).
pub(super) fn normalize_optional_dir(raw: &str) -> Result<String, String> {
    if raw.trim().is_empty() {
        return Ok(String::new());
    }
    normalize_rel_path(raw)
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn discover_workspace_dirs(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    collect_workspace_dirs(root, root, &mut out);
    out.sort();
    out.dedup();
    out
}

#[cfg(target_arch = "wasm32")]
pub(super) fn discover_workspace_dirs(root: &Path) -> Vec<String> {
    crate::browser::discover_workspace_dirs(root)
}

#[cfg(not(target_arch = "wasm32"))]
fn collect_workspace_dirs(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() || super::workspace::is_ignored_dir(&path) {
            continue;
        }
        if let Ok(rel) = path.strip_prefix(root) {
            let posix = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            if !posix.is_empty() {
                out.push(posix);
            }
        }
        collect_workspace_dirs(root, &path, out);
    }
}

fn starter_content_for(kind: WorkspaceFileKind, name: &str) -> String {
    match kind {
        WorkspaceFileKind::Dmk => DEFAULT_DMK_SOURCE.to_owned(),
        WorkspaceFileKind::World => format!(
            "// Programmable Kiseki World ({name})\n\n{DEFAULT_WORLD_SOURCE}"
        ),
        WorkspaceFileKind::Wgsl => format!(
            "// Custom Kiseki Studio Billboard Shader ({name})\n\n{DEFAULT_BILLBOARD_WGSL}"
        ),
    }
}

fn path_in_dir(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

fn remap_prefix(path: &str, old_dir: &str, new_dir: &str) -> Option<String> {
    if path.eq_ignore_ascii_case(old_dir) {
        return Some(new_dir.to_owned());
    }
    let old_prefix = format!("{old_dir}/");
    if path.len() > old_prefix.len()
        && path[..old_prefix.len()].eq_ignore_ascii_case(&old_prefix)
    {
        return Some(format!("{new_dir}/{}", &path[old_prefix.len()..]));
    }
    None
}

fn is_under_dir(path: &str, dir: &str) -> bool {
    if path.eq_ignore_ascii_case(dir) {
        return true;
    }
    let prefix = format!("{dir}/");
    path.len() > prefix.len() && path[..prefix.len()].eq_ignore_ascii_case(&prefix)
}

impl StudioSession {
    /// Creates a new `.dmk`, `.world`, or `.wgsl` file inside `dir_rel` (empty = workspace root).
    ///
    /// Supports nested relative names such as `sub/my_spell.dmk`; defaults to `.dmk` if no
    /// extension is provided.
    pub fn create_file_in_dir(&mut self, dir_rel: &str, raw_name: &str) -> Result<usize, String> {
        self.finish_edit();
        let dir = normalize_optional_dir(dir_rel)?;
        let rel_input = normalize_rel_path(raw_name)?;
        let mut rel_path = path_in_dir(&dir, &rel_input);

        let ext_lower = Path::new(&rel_path)
            .extension()
            .and_then(|s| s.to_str())
            .map(str::to_ascii_lowercase);
        let kind = match ext_lower.as_deref() {
            Some("dmk") => WorkspaceFileKind::Dmk,
            Some("world") => WorkspaceFileKind::World,
            Some("wgsl") => WorkspaceFileKind::Wgsl,
            None => {
                rel_path.push_str(".dmk");
                WorkspaceFileKind::Dmk
            }
            Some(other) => {
                return Err(format!(
                    "unsupported file extension '.{other}' (expected .dmk, .world, or .wgsl)"
                ));
            }
        };

        if self
            .files
            .iter()
            .any(|f| f.rel_path.eq_ignore_ascii_case(&rel_path))
        {
            return Err(format!("file '{rel_path}' already exists"));
        }

        let name = rel_path.rsplit('/').next().unwrap_or(&rel_path).to_owned();
        let content = starter_content_for(kind, &name);

        #[cfg(target_arch = "wasm32")]
        crate::browser::save(&rel_path, &content)?;
        #[cfg(not(target_arch = "wasm32"))]
        if !self.is_demo_workspace && self.has_workspace {
            let full = self.workspace_dir.join(&rel_path);
            if let Some(parent) = full.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            fs::write(&full, &content).map_err(|e| e.to_string())?;
        }

        let full_path = self.workspace_dir.join(&rel_path);
        self.files.push(WorkspaceFileEntry {
            name,
            rel_path,
            kind,
            path: Some(full_path),
            content,
            dirty: false,
        });
        let idx = self.files.len() - 1;
        if !self.is_demo_workspace {
            self.dirs = discover_workspace_dirs(&self.workspace_dir);
        }
        self.select_file(idx);
        self.sync_fs_fingerprint();
        Ok(idx)
    }

    /// Moves a workspace file to `target_dir` (empty string = workspace root).
    pub fn move_file(&mut self, index: usize, target_dir: &str) -> Result<(), String> {
        let Some(entry) = self.files.get(index) else {
            return Err("file index out of range".to_owned());
        };
        let dir = normalize_optional_dir(target_dir)?;
        let new_rel = path_in_dir(&dir, &entry.name);
        if new_rel.eq_ignore_ascii_case(&entry.rel_path) {
            return Ok(());
        }
        if self
            .files
            .iter()
            .enumerate()
            .any(|(i, f)| i != index && f.rel_path.eq_ignore_ascii_case(&new_rel))
        {
            return Err(format!("file '{new_rel}' already exists"));
        }

        let new_path = self.workspace_dir.join(&new_rel);
        #[cfg(target_arch = "wasm32")]
        crate::browser::rename(&entry.rel_path, &new_rel)?;
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(old_path) = &entry.path
            && old_path.exists()
        {
            if let Some(parent) = new_path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            fs::rename(old_path, &new_path).map_err(|e| e.to_string())?;
        }

        let entry = &mut self.files[index];
        entry.rel_path = new_rel;
        entry.path = Some(new_path);

        if !self.is_demo_workspace {
            self.dirs = discover_workspace_dirs(&self.workspace_dir);
        }
        if self.world_override.is_none() {
            self.apply_world_for_active_dmk();
        }
        self.apply_shader_for_active_dmk();
        self.rebuild_world_and_replay();
        self.sync_fs_fingerprint();
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }

    /// Creates a new directory (and any intermediate parent directories) inside the workspace.
    pub fn create_dir(&mut self, raw_rel: &str) -> Result<(), String> {
        let rel = normalize_rel_path(raw_rel)?;
        #[cfg(target_arch = "wasm32")]
        crate::browser::create_dir(&rel)?;
        #[cfg(not(target_arch = "wasm32"))]
        if !self.is_demo_workspace && self.has_workspace {
            let full = self.workspace_dir.join(&rel);
            fs::create_dir_all(&full).map_err(|e| e.to_string())?;
        }
        if !self.dirs.iter().any(|d| d.eq_ignore_ascii_case(&rel)) {
            self.dirs.push(rel);
            self.dirs.sort();
            self.dirs.dedup();
        }
        if !self.is_demo_workspace {
            self.dirs = discover_workspace_dirs(&self.workspace_dir);
        }
        self.sync_fs_fingerprint();
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }

    /// Renames or moves a workspace directory from `old_raw` to `new_raw`.
    pub fn rename_dir(&mut self, old_raw: &str, new_raw: &str) -> Result<(), String> {
        let old_rel = normalize_rel_path(old_raw)?;
        let new_rel = normalize_rel_path(new_raw)?;
        if old_rel.eq_ignore_ascii_case(&new_rel) {
            return Ok(());
        }
        if is_under_dir(&new_rel, &old_rel) {
            return Err("cannot move a folder into itself".to_owned());
        }

        #[cfg(target_arch = "wasm32")]
        crate::browser::rename_dir(&old_rel, &new_rel)?;
        #[cfg(not(target_arch = "wasm32"))]
        if !self.is_demo_workspace && self.has_workspace {
            let old_full = self.workspace_dir.join(&old_rel);
            let new_full = self.workspace_dir.join(&new_rel);
            if new_full.exists() {
                return Err(format!("destination '{new_rel}' already exists"));
            }
            if old_full.exists() {
                if let Some(parent) = new_full.parent() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                fs::rename(&old_full, &new_full).map_err(|e| e.to_string())?;
            }
        }

        for file in &mut self.files {
            if let Some(mapped) = remap_prefix(&file.rel_path, &old_rel, &new_rel) {
                file.rel_path = mapped.clone();
                file.path = Some(self.workspace_dir.join(&mapped));
            }
        }
        if !self.is_demo_workspace {
            self.assets = discover_workspace_assets(&self.workspace_dir);
            self.dirs = discover_workspace_dirs(&self.workspace_dir);
        }
        if self.world_override.is_none() {
            self.apply_world_for_active_dmk();
        }
        self.apply_shader_for_active_dmk();
        self.rebuild_world_and_replay();
        self.sync_fs_fingerprint();
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }

    /// Moves directory `src_dir` inside `target_parent_dir` (empty string = workspace root).
    pub fn move_dir(&mut self, src_dir: &str, target_parent_dir: &str) -> Result<(), String> {
        let src = normalize_rel_path(src_dir)?;
        let parent = normalize_optional_dir(target_parent_dir)?;
        let leaf = src.rsplit('/').next().unwrap_or(&src);
        let dest = path_in_dir(&parent, leaf);
        self.rename_dir(&src, &dest)
    }

    /// Recursively deletes a directory, refusing to remove the last `.dmk` spell in the workspace.
    pub fn delete_dir(&mut self, raw_rel: &str) -> Result<(), String> {
        let rel = normalize_rel_path(raw_rel)?;
        let remaining_dmk = self
            .files
            .iter()
            .filter(|f| f.kind == WorkspaceFileKind::Dmk && !is_under_dir(&f.rel_path, &rel))
            .count();
        if remaining_dmk == 0 {
            return Err("cannot delete folder containing the only .dmk spell".to_owned());
        }

        // Capture snapshot before removal for instant Ctrl+Z undo.
        let mut snap_dirs: Vec<String> = self
            .dirs
            .iter()
            .filter(|d| is_under_dir(d, &rel))
            .cloned()
            .collect();
        if !snap_dirs.iter().any(|d| d.eq_ignore_ascii_case(&rel)) {
            snap_dirs.push(rel.clone());
        }
        let snap_files: Vec<(String, WorkspaceFileKind, String)> = self
            .files
            .iter()
            .filter(|f| is_under_dir(&f.rel_path, &rel))
            .map(|f| (f.rel_path.clone(), f.kind, f.content.clone()))
            .collect();
        let snap_assets: Vec<(String, Vec<u8>)> = self
            .assets
            .iter()
            .filter(|a| is_under_dir(a, &rel))
            .filter_map(|a| self.read_workspace_bytes(a).map(|b| (a.clone(), b)))
            .collect();
        let label = rel.rsplit('/').next().unwrap_or(&rel).to_owned();
        self.push_delete_undo(DeletedSnapshot {
            label,
            dirs: snap_dirs,
            text_files: snap_files,
            binary_assets: snap_assets,
        });

        #[cfg(target_arch = "wasm32")]
        crate::browser::delete_dir(&rel)?;
        #[cfg(not(target_arch = "wasm32"))]
        if !self.is_demo_workspace && self.has_workspace {
            let full = self.workspace_dir.join(&rel);
            if full.exists() {
                fs::remove_dir_all(&full).map_err(|e| e.to_string())?;
            }
        }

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

        self.files.retain(|f| !is_under_dir(&f.rel_path, &rel));
        if !self.is_demo_workspace {
            self.assets = discover_workspace_assets(&self.workspace_dir);
            self.dirs = discover_workspace_dirs(&self.workspace_dir);
        }

        self.active_dmk = dmk_rel
            .as_deref()
            .and_then(|r| self.files.iter().position(|f| f.rel_path == r))
            .or_else(|| self.files.iter().position(|f| f.kind == WorkspaceFileKind::Dmk))
            .unwrap_or(0);
        self.active_file = active_rel
            .as_deref()
            .and_then(|r| self.files.iter().position(|f| f.rel_path == r))
            .unwrap_or(self.active_dmk);
        self.active_world = world_rel
            .as_deref()
            .and_then(|r| self.files.iter().position(|f| f.rel_path == r));
        if let Some(Some(prev_override)) = self.world_override {
            self.world_override = if self.active_world.is_some() && prev_override < self.files.len() {
                Some(self.active_world)
            } else {
                None
            };
        }
        self.active_shader = shader_rel
            .as_deref()
            .and_then(|r| self.files.iter().position(|f| f.rel_path == r));

        let dmk_src = self.files[self.active_dmk].content.clone();
        self.compile_dmk_source(&dmk_src, self.active_file == self.active_dmk);
        self.sync_fs_fingerprint();
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }

    /// Renames a `.png` asset in place.
    pub fn rename_asset(&mut self, old_raw: &str, raw_new_name: &str) -> Result<(), String> {
        let old_rel = normalize_rel_path(old_raw)?;
        let trimmed = raw_new_name.trim();
        if trimmed.is_empty() || trimmed.contains(['/', '\\', '\0']) || trimmed.contains("..") {
            return Err("invalid asset name".to_owned());
        }
        let new_name = if trimmed.to_ascii_lowercase().ends_with(".png") {
            trimmed.to_owned()
        } else {
            format!("{trimmed}.png")
        };
        let parent = old_rel.rsplit_once('/').map_or("", |(p, _)| p);
        let new_rel = path_in_dir(parent, &new_name);
        self.relocate_asset(&old_rel, &new_rel)
    }

    /// Moves a `.png` asset into `target_dir` (empty string = workspace root).
    pub fn move_asset(&mut self, old_raw: &str, target_dir: &str) -> Result<(), String> {
        let old_rel = normalize_rel_path(old_raw)?;
        let dir = normalize_optional_dir(target_dir)?;
        let name = old_rel.rsplit('/').next().unwrap_or(&old_rel);
        let new_rel = path_in_dir(&dir, name);
        self.relocate_asset(&old_rel, &new_rel)
    }

    fn relocate_asset(&mut self, old_rel: &str, new_rel: &str) -> Result<(), String> {
        if old_rel.eq_ignore_ascii_case(new_rel) {
            return Ok(());
        }
        #[cfg(target_arch = "wasm32")]
        crate::browser::rename_binary_asset(old_rel, new_rel)?;
        #[cfg(not(target_arch = "wasm32"))]
        if !self.is_demo_workspace && self.has_workspace {
            let old_full = self.workspace_dir.join(old_rel);
            let new_full = self.workspace_dir.join(new_rel);
            if new_full.exists() {
                return Err(format!("asset '{new_rel}' already exists"));
            }
            if let Some(parent) = new_full.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            fs::rename(&old_full, &new_full).map_err(|e| e.to_string())?;
        }
        if !self.is_demo_workspace {
            self.assets = discover_workspace_assets(&self.workspace_dir);
            self.dirs = discover_workspace_dirs(&self.workspace_dir);
        }
        self.rebuild_world_and_replay();
        self.sync_fs_fingerprint();
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }

    /// Deletes a `.png` asset from the workspace.
    pub fn delete_asset(&mut self, raw_rel: &str) -> Result<(), String> {
        let rel = normalize_rel_path(raw_rel)?;
        if let Some(bytes) = self.read_workspace_bytes(&rel) {
            let label = rel.rsplit('/').next().unwrap_or(&rel).to_owned();
            self.push_delete_undo(DeletedSnapshot {
                label,
                dirs: Vec::new(),
                text_files: Vec::new(),
                binary_assets: vec![(rel.clone(), bytes)],
            });
        }
        #[cfg(target_arch = "wasm32")]
        crate::browser::delete_binary_asset(&rel)?;
        #[cfg(not(target_arch = "wasm32"))]
        if !self.is_demo_workspace && self.has_workspace {
            let full = self.workspace_dir.join(&rel);
            if full.exists() {
                fs::remove_file(&full).map_err(|e| e.to_string())?;
            }
        }
        if !self.is_demo_workspace {
            self.assets = discover_workspace_assets(&self.workspace_dir);
        }
        self.rebuild_world_and_replay();
        self.sync_fs_fingerprint();
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }

    /// Pushes a deleted file/asset/folder snapshot onto the undo stack.
    pub(super) fn push_delete_undo(&mut self, snap: DeletedSnapshot) {
        if self.delete_undo_stack.len() >= MAX_UNDO_DELETE {
            self.delete_undo_stack.remove(0);
        }
        self.delete_undo_stack.push(snap);
    }

    /// Restores the most recently deleted file, asset, or folder (`Ctrl+Z`).
    ///
    /// Returns the restored item label, or `Ok(None)` when the undo stack is empty.
    pub fn undo_delete(&mut self) -> Result<Option<String>, String> {
        let Some(snap) = self.delete_undo_stack.pop() else {
            return Ok(None);
        };

        for dir in &snap.dirs {
            #[cfg(target_arch = "wasm32")]
            crate::browser::create_dir(dir)?;
            #[cfg(not(target_arch = "wasm32"))]
            if !self.is_demo_workspace && self.has_workspace {
                fs::create_dir_all(self.workspace_dir.join(dir)).map_err(|e| e.to_string())?;
            }
        }

        for (rel_path, _kind, content) in &snap.text_files {
            #[cfg(target_arch = "wasm32")]
            crate::browser::save(rel_path, content)?;
            #[cfg(not(target_arch = "wasm32"))]
            if !self.is_demo_workspace && self.has_workspace {
                let full = self.workspace_dir.join(rel_path);
                if let Some(parent) = full.parent() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                fs::write(&full, content).map_err(|e| e.to_string())?;
            }
        }

        for (rel_path, bytes) in &snap.binary_assets {
            #[cfg(target_arch = "wasm32")]
            {
                let b64 = crate::textures::encode_base64(bytes);
                crate::browser::save_binary_asset(rel_path, &b64)?;
            }
            #[cfg(not(target_arch = "wasm32"))]
            if !self.is_demo_workspace && self.has_workspace {
                let full = self.workspace_dir.join(rel_path);
                if let Some(parent) = full.parent() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                fs::write(&full, bytes).map_err(|e| e.to_string())?;
            }
        }

        if self.is_demo_workspace {
            for (rel_path, kind, content) in snap.text_files {
                let name = rel_path.rsplit('/').next().unwrap_or(&rel_path).to_owned();
                if !self.files.iter().any(|f| f.rel_path.eq_ignore_ascii_case(&rel_path)) {
                    self.files.push(WorkspaceFileEntry {
                        name,
                        rel_path,
                        kind,
                        path: None,
                        content,
                        dirty: false,
                    });
                }
            }
            self.revision = self.revision.wrapping_add(1);
        } else {
            self.refresh_workspace()?;
            if let Some((first_rel, _, _)) = snap.text_files.first()
                && let Some(idx) = self
                    .files
                    .iter()
                    .position(|f| f.rel_path.eq_ignore_ascii_case(first_rel))
            {
                self.select_file(idx);
            }
            self.sync_fs_fingerprint();
        }
        Ok(Some(snap.label))
    }

    /// Reveals a workspace file, asset, or directory in the OS file manager (desktop only).
    pub fn reveal_in_explorer(&self, raw_rel: &str) -> Result<(), String> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = raw_rel;
            Err("Reveal in file manager is only available on desktop Studio".to_owned())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.is_demo_workspace || !self.has_workspace {
                return Err("No local workspace folder is currently open".to_owned());
            }
            let target: PathBuf = if raw_rel.trim().is_empty() {
                self.workspace_dir.clone()
            } else {
                let rel = normalize_rel_path(raw_rel)?;
                self.workspace_dir.join(rel)
            };
            let existing = if target.exists() {
                target
            } else {
                self.workspace_dir.clone()
            };
            let is_file = existing.is_file();

            #[cfg(target_os = "windows")]
            {
                let raw = existing.to_string_lossy();
                let stripped = if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
                    format!(r"\\{unc}")
                } else if let Some(local) = raw.strip_prefix(r"\\?\") {
                    local.to_owned()
                } else {
                    raw.into_owned()
                };
                let win_path = stripped.replace('/', r"\");
                let mut cmd = Command::new("explorer");
                if is_file {
                    cmd.arg("/select,").arg(&win_path);
                } else {
                    cmd.arg(&win_path);
                }
                cmd.spawn().map_err(|e| format!("failed to launch explorer: {e}"))?;
            }
            #[cfg(target_os = "macos")]
            {
                let mut cmd = Command::new("open");
                if is_file {
                    cmd.arg("-R");
                }
                cmd.arg(&existing);
                cmd.spawn().map_err(|e| format!("failed to launch Finder: {e}"))?;
            }
            #[cfg(all(unix, not(target_os = "macos")))]
            {
                let dir = if is_file {
                    existing.parent().unwrap_or(&self.workspace_dir)
                } else {
                    existing.as_path()
                };
                Command::new("xdg-open")
                    .arg(dir)
                    .spawn()
                    .map_err(|e| format!("failed to launch file manager: {e}"))?;
            }
            Ok(())
        }
    }

    /// Refreshes the cached desktop filesystem fingerprint after an internal mutation.
    pub(super) fn sync_fs_fingerprint(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.last_fs_fingerprint = self.compute_fs_fingerprint();
            self.last_fs_poll = std::time::Instant::now();
        }
    }

    /// Periodically checks for external filesystem changes on desktop (every 2.5s) and refreshes
    /// the workspace automatically when files/folders are added, modified, or deleted outside Studio.
    pub fn poll_external_fs_changes(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.is_demo_workspace || !self.has_workspace {
                return;
            }
            if self.last_fs_poll.elapsed().as_millis() < 2500 {
                return;
            }
            self.last_fs_poll = std::time::Instant::now();
            let fp = self.compute_fs_fingerprint();
            if fp != self.last_fs_fingerprint {
                self.last_fs_fingerprint = fp;
                let _ = self.refresh_workspace();
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn compute_fs_fingerprint(&self) -> u64 {
        if self.is_demo_workspace || !self.has_workspace {
            return 0;
        }
        let mut items: Vec<(String, u64, u64)> = Vec::new();
        collect_fs_fingerprint(&self.workspace_dir, &self.workspace_dir, &mut items);
        items.sort_by(|a, b| a.0.cmp(&b.0));
        let mut h: u64 = 0xcbf29ce484222325;
        for (rel, len, mtime_ms) in items {
            for b in rel.as_bytes() {
                h ^= u64::from(*b);
                h = h.wrapping_mul(0x100000001b3);
            }
            h ^= len;
            h = h.wrapping_mul(0x100000001b3);
            h ^= mtime_ms;
            h = h.wrapping_mul(0x100000001b3);
        }
        h
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn collect_fs_fingerprint(root: &Path, dir: &Path, out: &mut Vec<(String, u64, u64)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if super::workspace::is_ignored_dir(&path) {
                continue;
            }
            if let Ok(rel) = path.strip_prefix(root) {
                out.push((rel.to_string_lossy().into_owned(), 0, 0));
            }
            collect_fs_fingerprint(root, &path, out);
            continue;
        }
        let tracked = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| {
                ext.eq_ignore_ascii_case("dmk")
                    || ext.eq_ignore_ascii_case("world")
                    || ext.eq_ignore_ascii_case("wgsl")
                    || ext.eq_ignore_ascii_case("png")
            });
        if !tracked {
            continue;
        }
        if let (Ok(rel), Ok(meta)) = (path.strip_prefix(root), fs::metadata(&path)) {
            let mtime_ms = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as u64);
            out.push((rel.to_string_lossy().into_owned(), meta.len(), mtime_ms));
        }
    }
}
