//! Workspace file discovery, CRUD operations, and active shader binding for [`StudioSession`].

#[cfg(not(target_arch = "wasm32"))]
use std::fs;
#[cfg(target_arch = "wasm32")]
pub(super) use crate::browser::{discover_workspace_assets, discover_workspace_files};
use std::path::{Path, PathBuf};

use kiseki_lsp::LanguageKind;
use kiseki_world::{WorldBindingSource, parse_world_script_diagnostics};

use super::{DEFAULT_BILLBOARD_WGSL, DEFAULT_DMK_SOURCE, StudioSession};
use crate::wgsl::{parse_shader_directive, validate_wgsl_source};

/// Kind of declarative file managed in the studio workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceFileKind {
    /// Spell card script (`.dmk`).
    Dmk,
    /// Programmable world / scenario script (`.world`).
    World,
    /// Custom WGSL billboard shader (`.wgsl`).
    Wgsl,
}

impl WorkspaceFileKind {
    /// Lowercase string tag for TSX serialization.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dmk => "dmk",
            Self::World => "world",
            Self::Wgsl => "wgsl",
        }
    }

    /// Default subdirectory under `{workspace}` for this resource kind.
    pub const fn subdir(self) -> &'static str {
        match self {
            Self::Dmk => "spells",
            Self::World => "worlds",
            Self::Wgsl => "shaders",
        }
    }

    /// Canonical file extension (without leading dot) for this resource kind.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Dmk => "dmk",
            Self::World => "world",
            Self::Wgsl => "wgsl",
        }
    }

    /// Maps this workspace file kind to `kiseki-lsp`'s [`LanguageKind`], if supported.
    pub const fn lsp_language(self) -> Option<LanguageKind> {
        match self {
            Self::Dmk => Some(LanguageKind::Dmk),
            Self::World => Some(LanguageKind::World),
            Self::Wgsl => None,
        }
    }
}

/// A `.dmk`, `.world`, or `.wgsl` file managed in the studio workspace.
#[derive(Clone, Debug)]
pub struct WorkspaceFileEntry {
    /// Display file name (e.g. `starter.dmk` or `arena_demo.world`).
    pub name: String,
    /// Workspace-relative POSIX path (e.g. `spells/starter.dmk`).
    pub rel_path: String,
    /// File kind (`dmk`, `world`, or `wgsl`).
    pub kind: WorkspaceFileKind,
    /// Optional path on disk for saving back changes.
    pub path: Option<PathBuf>,
    /// Current source text.
    pub content: String,
    /// Whether unsaved edits exist.
    pub dirty: bool,
}

impl WorkspaceFileEntry {
    pub(crate) fn from_text(root: &Path, name: String, content: String) -> Result<Self, String> {
        if name.trim().is_empty() || name.contains(['/', '\\', '\0']) || name.contains("..") {
            return Err("invalid file name".to_owned());
        }
        let extension = Path::new(&name).extension().and_then(|s| s.to_str());
        let kind = match extension.map(str::to_ascii_lowercase).as_deref() {
            Some("dmk") => WorkspaceFileKind::Dmk,
            Some("world") => WorkspaceFileKind::World,
            Some("wgsl") => WorkspaceFileKind::Wgsl,
            _ => return Err("expected a .dmk, .world or .wgsl file".to_owned()),
        };
        let rel_path = format!("{}/{name}", kind.subdir());
        Ok(Self {
            path: Some(root.join(&rel_path)),
            rel_path,
            name,
            kind,
            content,
            dirty: false,
        })
    }
}

impl StudioSession {
    pub fn import_file(&mut self, name: String, content: String) -> Result<(), String> {
        let entry = WorkspaceFileEntry::from_text(&self.workspace_dir, name, content)?;
        if self.files.iter().any(|f| f.rel_path.eq_ignore_ascii_case(&entry.rel_path)) {
            return Err(format!("file '{}' already exists", entry.name));
        }
        self.write_file(&entry.rel_path, &entry.content)?;
        self.files.push(entry);
        self.select_file(self.files.len() - 1);
        Ok(())
    }

    /// Imports a Base64-encoded PNG texture into `textures/<name>` and refreshes preview bindings.
    pub fn import_texture(&mut self, name: String, base64_png: String) -> Result<(), String> {
        let trimmed = name.trim();
        if trimmed.is_empty()
            || trimmed.contains(['/', '\\', '\0'])
            || trimmed.contains("..")
            || !trimmed.to_ascii_lowercase().ends_with(".png")
        {
            return Err("expected a valid .png file name".to_owned());
        }
        let bytes = crate::textures::decode_base64(&base64_png)?;
        let _ = crate::textures::decode_png_rgba(&bytes)?;
        let rel_path = format!("textures/{trimmed}");
        #[cfg(target_arch = "wasm32")]
        crate::browser::save_binary_asset(&rel_path, &base64_png)?;
        #[cfg(not(target_arch = "wasm32"))]
        {
            let full = self.workspace_dir.join(&rel_path);
            if let Some(parent) = full.parent() {
                fs::create_dir_all(parent).map_err(|err| err.to_string())?;
            }
            fs::write(&full, &bytes).map_err(|err| err.to_string())?;
        }
        self.assets = discover_workspace_assets(&self.workspace_dir);
        self.rebuild_world_and_replay();
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }

    /// Reads raw bytes for a workspace-relative POSIX path (used by `// @texture` directives).
    pub(super) fn read_workspace_bytes(&self, rel_path: &str) -> Option<Vec<u8>> {
        #[cfg(target_arch = "wasm32")]
        {
            crate::browser::load_binary_asset(rel_path)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.is_demo_workspace || !self.has_workspace {
                return None;
            }
            fs::read(self.workspace_dir.join(rel_path)).ok()
        }
    }

    fn write_file(&self, relative: &str, content: &str) -> Result<(), String> {
        #[cfg(target_arch = "wasm32")]
        return crate::browser::save(relative, content);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let path = self.workspace_dir.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|err| err.to_string())?;
            }
            fs::write(path, content).map_err(|err| err.to_string())
        }
    }

    /// Creates a new starter `.dmk` spell card file in `{workspace}/spells/` and activates it.
    pub fn create_new_dmk_file(&mut self) {
        self.finish_edit();
        let name = self.next_unique_name(WorkspaceFileKind::Dmk, "spell_custom");
        let content = format!(
            "// New Kiseki spell ({name})\n\nextern {{\n    asset {{ orb_glow }}\n}}\n\nshot azure_orb {{\n    trajectory: arc(radius: 2.0, omega: 95.0, vy: 0.30)\n    sdf: sphere(0.22)\n    lifetime: 5.5\n    color: hex(\"#73C7FF\")\n    emissive: 1.8\n    asset: orb_glow\n}}\n\nemitter azure_ring {{\n    repeat 20 ring(radius: 1.0, phase: 0.0, group: 1, mask: 2): azure_orb\n}}\n\nmain {{\n    phase opening {{\n        emit(azure_ring, at: 0.0, repeat: 3, every: 1.2, phase_step: 12.0)\n    }}\n}}\n"
        );
        let subdir = WorkspaceFileKind::Dmk.subdir();
        let rel_path = format!("{subdir}/{name}");
        let path = self.workspace_dir.join(subdir).join(&name);
        let persisted = !self.is_demo_workspace
            && self.has_workspace
            && self.write_file(&rel_path, &content).is_ok();
        self.files.push(WorkspaceFileEntry {
            rel_path,
            name,
            kind: WorkspaceFileKind::Dmk,
            path: Some(path),
            content: content.clone(),
            dirty: !persisted,
        });
        let idx = self.files.len() - 1;
        if !self.is_demo_workspace {
            self.dirs = super::workspace_ops::discover_workspace_dirs(&self.workspace_dir);
        }
        self.active_file = idx;
        self.active_dmk = idx;
        self.reset_sim_clock();
        self.world_override = None;
        self.compile_dmk_source(&content, true);
        self.sync_fs_fingerprint();
    }

    /// Creates a new starter `.world` scenario file in `{workspace}/worlds/` and activates it.
    pub fn create_new_world_file(&mut self) {
        self.finish_edit();
        let name = self.next_unique_name(WorkspaceFileKind::World, "arena_custom");
        let stem = name.trim_end_matches(".world");
        let content = format!(
            "// Programmable Kiseki World ({name})\n\nworld {stem} {{\n    voxel_box (2, 0, -2) .. (2, 1, 2)\n\n    entity player_0 {{\n        arc: (center: (0.0, 0.9, 0.0), radius: 3.6, angle: 0.0, omega: 42.0)\n    }}\n\n    at 2.00 {{\n        split nearest(player_0) -> aim(player_0, 6.0)\n    }}\n\n    at 3.50 {{\n        kill radius(player_0, 2.2)\n    }}\n}}\n"
        );
        let subdir = WorkspaceFileKind::World.subdir();
        let rel_path = format!("{subdir}/{name}");
        let path = self.workspace_dir.join(subdir).join(&name);
        let persisted = !self.is_demo_workspace
            && self.has_workspace
            && self.write_file(&rel_path, &content).is_ok();
        self.files.push(WorkspaceFileEntry {
            rel_path,
            name,
            kind: WorkspaceFileKind::World,
            path: Some(path),
            content: content.clone(),
            dirty: !persisted,
        });
        let idx = self.files.len() - 1;
        if !self.is_demo_workspace {
            self.dirs = super::workspace_ops::discover_workspace_dirs(&self.workspace_dir);
        }
        self.active_file = idx;
        self.world_override = Some(Some(idx));
        self.active_world = Some(idx);
        self.world_binding = WorldBindingSource::ManualOverride;
        self.compile_world_source(&content, true);
        self.sync_fs_fingerprint();
    }

    /// Creates a new starter `.wgsl` billboard shader file in `{workspace}/shaders/`.
    pub fn create_new_shader_file(&mut self) {
        self.finish_edit();
        let name = self.next_unique_name(WorkspaceFileKind::Wgsl, "shader_custom");
        let content = DEFAULT_BILLBOARD_WGSL.to_owned();
        let subdir = WorkspaceFileKind::Wgsl.subdir();
        let rel_path = format!("{subdir}/{name}");
        let path = self.workspace_dir.join(subdir).join(&name);
        let persisted = !self.is_demo_workspace
            && self.has_workspace
            && self.write_file(&rel_path, &content).is_ok();
        self.files.push(WorkspaceFileEntry {
            rel_path,
            name,
            kind: WorkspaceFileKind::Wgsl,
            path: Some(path),
            content: content.clone(),
            dirty: !persisted,
        });
        let idx = self.files.len() - 1;
        if !self.is_demo_workspace {
            self.dirs = super::workspace_ops::discover_workspace_dirs(&self.workspace_dir);
        }
        self.active_file = idx;
        self.active_shader = Some(idx);
        self.compile_wgsl_source(&content, true);
        self.sync_fs_fingerprint();
    }

    /// Generates a unique `<prefix>_NN.<ext>` filename across existing workspace entries.
    fn next_unique_name(&self, kind: WorkspaceFileKind, prefix: &str) -> String {
        let ext = kind.extension();
        for n in 1..1000 {
            let candidate = format!("{prefix}_{n:02}.{ext}");
            if !self
                .files
                .iter()
                .any(|f| f.kind == kind && f.name.eq_ignore_ascii_case(&candidate))
            {
                return candidate;
            }
        }
        format!("{prefix}_new.{ext}")
    }

    /// Overrides the active `.wgsl` shader without switching the open editor file (`-1` = built-in).
    pub fn set_shader_override(&mut self, shader_index: i32) {
        let next = if shader_index < 0 {
            None
        } else {
            let idx = shader_index as usize;
            if idx < self.files.len() && self.files[idx].kind == WorkspaceFileKind::Wgsl {
                Some(idx)
            } else {
                return;
            }
        };
        if self.active_shader != next {
            self.active_shader = next;
            let src = self.active_shader_source().to_owned();
            let update_diags = next == Some(self.active_file);
            self.compile_wgsl_source(&src, update_diags);
        }
    }

    /// Saves a workspace file by index back to disk when a path is known.
    pub fn save_file(&mut self, index: usize) -> Result<(), String> {
        let Some(entry) = self.files.get(index) else {
            return Err("file index out of range".to_owned());
        };
        if entry.path.is_none() {
            return Err("no disk path assigned".to_owned());
        }
        self.write_file(&entry.rel_path, &entry.content)?;
        self.files[index].dirty = false;
        Ok(())
    }

    /// Renames a workspace file in-place (preserving its subdirectory and extension).
    pub fn rename_file(&mut self, index: usize, raw_name: &str) -> Result<(), String> {
        let Some(entry) = self.files.get(index) else {
            return Err("file index out of range".to_owned());
        };
        let trimmed = raw_name.trim();
        if trimmed.is_empty()
            || trimmed.contains('/')
            || trimmed.contains('\\')
            || trimmed.contains("..")
        {
            return Err("invalid file name".to_owned());
        }
        let kind = entry.kind;
        let ext = kind.extension();
        let suffix = format!(".{ext}");
        let new_name = if trimmed.to_ascii_lowercase().ends_with(&suffix) {
            trimmed.to_owned()
        } else {
            format!("{trimmed}{suffix}")
        };
        if new_name == entry.name {
            return Ok(());
        }

        let new_path = match &entry.path {
            Some(old) => old
                .parent()
                .map_or_else(|| self.workspace_dir.join(kind.subdir()), Path::to_path_buf)
                .join(&new_name),
            None => self.workspace_dir.join(kind.subdir()).join(&new_name),
        };
        let new_rel = relative_posix_path(&self.workspace_dir, &new_path, kind, &new_name);

        if self
            .files
            .iter()
            .enumerate()
            .any(|(i, f)| i != index && f.rel_path.eq_ignore_ascii_case(&new_rel))
        {
            return Err(format!("file '{new_name}' already exists"));
        }

        #[cfg(target_arch = "wasm32")]
        crate::browser::rename(&entry.rel_path, &new_rel)?;
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(old_path) = &entry.path
            && old_path.exists()
        {
            if let Some(parent) = new_path.parent() {
                fs::create_dir_all(parent).map_err(|err| err.to_string())?;
            }
            fs::rename(old_path, &new_path).map_err(|err| err.to_string())?;
        }

        let entry = &mut self.files[index];
        entry.name = new_name;
        entry.rel_path = new_rel;
        entry.path = Some(new_path);

        if self.world_override.is_none() {
            self.apply_world_for_active_dmk();
        }
        self.apply_shader_for_active_dmk();
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }

    /// Duplicates a workspace file into the same directory with a unique `_copy` suffix.
    pub fn duplicate_file(&mut self, index: usize) -> Result<usize, String> {
        let Some(src_entry) = self.files.get(index).cloned() else {
            return Err("file index out of range".to_owned());
        };
        let ext = src_entry.kind.extension();
        let stem = src_entry
            .name
            .strip_suffix(&format!(".{ext}"))
            .unwrap_or(&src_entry.name);
        let parent_dir = src_entry
            .path
            .as_deref()
            .and_then(Path::parent)
            .map_or_else(
                || self.workspace_dir.join(src_entry.kind.subdir()),
                Path::to_path_buf,
            );

        let mut new_name = format!("{stem}_copy.{ext}");
        let mut suffix_n = 2usize;
        while self
            .files
            .iter()
            .any(|f| f.kind == src_entry.kind && f.name.eq_ignore_ascii_case(&new_name))
        {
            new_name = format!("{stem}_copy_{suffix_n}.{ext}");
            suffix_n += 1;
        }
        let new_path = parent_dir.join(&new_name);
        let new_rel = relative_posix_path(&self.workspace_dir, &new_path, src_entry.kind, &new_name);

        self.write_file(&new_rel, &src_entry.content)?;

        self.files.push(WorkspaceFileEntry {
            name: new_name,
            rel_path: new_rel,
            kind: src_entry.kind,
            path: Some(new_path),
            content: src_entry.content,
            dirty: false,
        });
        let new_idx = self.files.len() - 1;
        self.select_file(new_idx);
        self.sync_fs_fingerprint();
        Ok(new_idx)
    }

    /// Deletes a workspace file from memory and disk, adjusting active indices safely.
    pub fn delete_file(&mut self, index: usize) -> Result<(), String> {
        self.finish_edit();
        let Some(target) = self.files.get(index) else {
            return Err("file index out of range".to_owned());
        };
        if target.kind == WorkspaceFileKind::Dmk
            && self
                .files
                .iter()
                .filter(|f| f.kind == WorkspaceFileKind::Dmk)
                .count()
                <= 1
        {
            return Err("cannot delete the last .dmk spell card".to_owned());
        }

        let undo_snap = super::workspace_ops::DeletedSnapshot {
            label: target.name.clone(),
            dirs: Vec::new(),
            text_files: vec![(target.rel_path.clone(), target.kind, target.content.clone())],
            binary_assets: Vec::new(),
        };

        #[cfg(target_arch = "wasm32")]
        crate::browser::delete(&target.rel_path)?;
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = &target.path
            && path.exists()
        {
            fs::remove_file(path).map_err(|err| err.to_string())?;
        }

        let was_active_file = self.active_file == index;
        let was_active_dmk = self.active_dmk == index;
        let was_active_world = self.active_world == Some(index);
        let was_active_shader = self.active_shader == Some(index);

        self.files.remove(index);
        self.push_delete_undo(undo_snap);
        self.sync_fs_fingerprint();

        self.active_file = adjust_index_after_remove(self.active_file, index, self.files.len());
        self.active_dmk = if was_active_dmk {
            self.files
                .iter()
                .position(|f| f.kind == WorkspaceFileKind::Dmk)
                .unwrap_or(0)
        } else if self.active_dmk > index {
            self.active_dmk - 1
        } else {
            self.active_dmk
        };
        self.active_world = adjust_opt_index_after_remove(self.active_world, index);
        self.world_override = self
            .world_override
            .map(|inner| adjust_opt_index_after_remove(inner, index));
        self.active_shader = adjust_opt_index_after_remove(self.active_shader, index);

        if was_active_dmk || was_active_world {
            if was_active_world {
                self.world_override = None;
            }
            self.apply_world_for_active_dmk();
        }
        if was_active_dmk || was_active_shader {
            self.apply_shader_for_active_dmk();
            if was_active_shader && self.active_shader.is_none() {
                let src = self.active_shader_source().to_owned();
                self.compile_wgsl_source(&src, false);
            }
        }
        if was_active_file || was_active_dmk {
            if was_active_dmk {
                self.reset_sim_clock();
            }
            let next_idx = if was_active_dmk {
                self.active_dmk
            } else {
                self.active_file
            };
            self.select_file(next_idx);
        } else {
            self.revision = self.revision.wrapping_add(1);
        }
        Ok(())
    }

    /// Rescans `{workspace}` recursively from disk while preserving unsaved dirty buffers.
    pub fn refresh_workspace(&mut self) -> Result<(), String> {
        self.finish_edit();
        let active_rel = self.files.get(self.active_file).map(|f| f.rel_path.clone());
        let dmk_rel = self.files.get(self.active_dmk).map(|f| f.rel_path.clone());
        let world_rel = self
            .active_world
            .and_then(|i| self.files.get(i))
            .map(|f| f.rel_path.clone());
        let previous_shader = self.active_shader_source().to_owned();
        let shader_rel = self
            .active_shader
            .and_then(|i| self.files.get(i))
            .map(|f| f.rel_path.clone());

        let dirty_entries: Vec<WorkspaceFileEntry> =
            self.files.iter().filter(|f| f.dirty).cloned().collect();

        #[cfg(not(target_arch = "wasm32"))]
        let mut scanned = discover_workspace_files(&self.workspace_dir);
        #[cfg(target_arch = "wasm32")]
        let mut scanned = discover_workspace_files(&self.workspace_dir)?;
        for dirty in dirty_entries {
            if let Some(existing) = scanned
                .iter_mut()
                .find(|f| f.rel_path.eq_ignore_ascii_case(&dirty.rel_path))
            {
                existing.content = dirty.content;
                existing.dirty = true;
            } else {
                scanned.push(dirty);
            }
        }

        if !scanned.iter().any(|f| f.kind == WorkspaceFileKind::Dmk) {
            scanned.push(WorkspaceFileEntry {
                name: "starter.dmk".to_owned(),
                rel_path: "spells/starter.dmk".to_owned(),
                kind: WorkspaceFileKind::Dmk,
                path: Some(self.workspace_dir.join("spells").join("starter.dmk")),
                content: DEFAULT_DMK_SOURCE.to_owned(),
                dirty: false,
            });
        }
        scanned.sort_by(|a, b| (a.kind as u8, &a.rel_path).cmp(&(b.kind as u8, &b.rel_path)));
        self.files = scanned;
        self.assets = if self.is_demo_workspace {
            Vec::new()
        } else {
            discover_workspace_assets(&self.workspace_dir)
        };
        self.dirs = if self.is_demo_workspace {
            Vec::new()
        } else {
            super::workspace_ops::discover_workspace_dirs(&self.workspace_dir)
        };

        self.active_dmk = dmk_rel
            .as_deref()
            .and_then(|r| {
                self.files
                    .iter()
                    .position(|f| f.rel_path.eq_ignore_ascii_case(r))
            })
            .or_else(|| {
                self.files
                    .iter()
                    .position(|f| f.kind == WorkspaceFileKind::Dmk)
            })
            .unwrap_or(0);
        self.active_file = active_rel
            .as_deref()
            .and_then(|r| {
                self.files
                    .iter()
                    .position(|f| f.rel_path.eq_ignore_ascii_case(r))
            })
            .unwrap_or(self.active_dmk);
        self.active_world = world_rel.as_deref().and_then(|r| {
            self.files
                .iter()
                .position(|f| f.rel_path.eq_ignore_ascii_case(r))
        });
        if self.world_override.is_some() {
            self.world_override = Some(self.active_world);
        }
        self.active_shader = shader_rel.as_deref().and_then(|r| {
            self.files
                .iter()
                .position(|f| f.rel_path.eq_ignore_ascii_case(r))
        });

        if previous_shader != self.active_shader_source() {
            self.shader_valid = validate_wgsl_source(self.active_shader_source()).is_empty();
            if self.shader_valid {
                self.shader_revision = self.shader_revision.wrapping_add(1);
            }
            self.rebuild_pending = true;
        }
        let src = self.files[self.active_dmk].content.clone();
        self.compile_dmk_source(&src, self.active_file == self.active_dmk);
        match self.current_file().kind {
            WorkspaceFileKind::Dmk => self.recover_diagnostics(),
            WorkspaceFileKind::Wgsl => {
                self.diagnostics = validate_wgsl_source(&self.current_file().content);
            }
            WorkspaceFileKind::World => {
                self.diagnostics.clear();
                if let Err(errors) = parse_world_script_diagnostics(&self.current_file().content) {
                    self.world_errors(errors);
                }
            }
        }
        Ok(())
    }

    /// Resolves `// @shader <filename>` from the active `.dmk` file (falls back to built-in WGSL).
    pub(super) fn resolve_active_shader(&mut self) -> bool {
        let directive = parse_shader_directive(&self.files[self.active_dmk].content);
        let resolved = directive.and_then(|target| {
            self.files.iter().position(|f| {
                f.kind == WorkspaceFileKind::Wgsl
                    && (f.name.eq_ignore_ascii_case(&target)
                        || f.name.trim_end_matches(".wgsl").eq_ignore_ascii_case(
                            target.trim_end_matches(".wgsl"),
                        ))
            })
        });
        if self.active_shader == resolved {
            return false;
        }
        self.active_shader = resolved;
        self.shader_valid = validate_wgsl_source(self.active_shader_source()).is_empty();
        if self.shader_valid {
            self.shader_revision = self.shader_revision.wrapping_add(1);
        }
        true
    }

    pub(super) fn apply_shader_for_active_dmk(&mut self) {
        if self.resolve_active_shader() && self.shader_valid {
            self.rebuild_world_and_replay();
        }
    }

    /// Validates a `.wgsl` shader and bumps `shader_revision` for live GPU hot-reload.
    pub(super) fn compile_wgsl_source(&mut self, source: &str, update_diagnostics: bool) {
        let diags = validate_wgsl_source(source);
        self.shader_valid = diags.is_empty();
        if update_diagnostics {
            self.diagnostics = diags;
        }
        if self.shader_valid {
            self.shader_revision = self.shader_revision.wrapping_add(1);
            self.rebuild_world_and_replay();
        }
        self.revision = self.revision.wrapping_add(1);
    }
}

fn adjust_index_after_remove(current: usize, removed: usize, new_len: usize) -> usize {
    if new_len == 0 {
        return 0;
    }
    if current > removed {
        current - 1
    } else {
        current.min(new_len - 1)
    }
}

fn adjust_opt_index_after_remove(current: Option<usize>, removed: usize) -> Option<usize> {
    current.and_then(|idx| {
        if idx == removed {
            None
        } else if idx > removed {
            Some(idx - 1)
        } else {
            Some(idx)
        }
    })
}

fn relative_posix_path(
    root: &Path,
    path: &Path,
    kind: WorkspaceFileKind,
    name: &str,
) -> String {
    path.strip_prefix(root)
        .ok()
        .map(|p| {
            p.components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/")
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("{}/{name}", kind.subdir()))
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn discover_workspace_files(root: &Path) -> Vec<WorkspaceFileEntry> {
    let mut out = Vec::new();
    collect_workspace_files(root, root, &mut out);
    out.sort_by(|a, b| (a.kind as u8, &a.rel_path).cmp(&(b.kind as u8, &b.rel_path)));
    out
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn is_ignored_dir(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
        n.starts_with('.')
            || matches!(n, "target" | "node_modules" | "build" | "dist" | "out")
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn discover_workspace_assets(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    collect_workspace_assets(root, root, &mut out);
    out.sort();
    out.dedup();
    out
}

#[cfg(not(target_arch = "wasm32"))]
fn collect_workspace_assets(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if !is_ignored_dir(&path) {
                collect_workspace_assets(root, &path, out);
            }
            continue;
        }
        let is_png = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"));
        if !is_png {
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
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn collect_workspace_files(root: &Path, dir: &Path, out: &mut Vec<WorkspaceFileEntry>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if !is_ignored_dir(&path) {
                collect_workspace_files(root, &path, out);
            }
            continue;
        }
        let kind = match path.extension().and_then(|e| e.to_str()) {
            Some("dmk") => WorkspaceFileKind::Dmk,
            Some("world") => WorkspaceFileKind::World,
            Some("wgsl") => WorkspaceFileKind::Wgsl,
            _ => continue,
        };
        if let Ok(content) = fs::read_to_string(&path) {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("untitled")
                .to_owned();
            let rel_path = relative_posix_path(root, &path, kind, &name);
            out.push(WorkspaceFileEntry {
                name,
                rel_path,
                kind,
                path: Some(path),
                content,
                dirty: false,
            });
        }
    }
}
