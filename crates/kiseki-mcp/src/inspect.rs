//! Headless `.dmk` / `.world` validation, deterministic simulation inspection, and asset discovery.

use std::fs;
use std::path::{Path, PathBuf};

use kiseki_core::{AdvancementConfig, BindingKind, HostBindings, SimulationWorld, WallBarrier};
use kiseki_dsl::{
    CompileBudget, FsModuleResolver, compile_dmk_to_program, compile_dmk_to_program_with_resolver,
};
use kiseki_ir::{BindingKind as IrBindingKind, KirProgram};
use kiseki_lsp::{diagnose_dmk_with_path, diagnose_world};
use kiseki_world::{CompiledWorld, extract_world_directive, parse_world_script};
use serde::Serialize;

/// Built-in Studio `@atlas` asset symbols resolved automatically during headless inspection.
const BUILTIN_ATLAS_ASSETS: &[(&str, f64)] = &[
    ("orb", 0.0),
    ("orb_glow", 1.0),
    ("star_5", 2.0),
    ("diamond", 3.0),
    ("energy_ring", 4.0),
    ("sparkle_4", 5.0),
    ("beam_rainbow", 6.0),
    ("beam_laser", 7.0),
    ("beam_solid", 8.0),
    ("rice", 9.0),
    ("amulet", 10.0),
    ("butterfly", 11.0),
    ("heart", 12.0),
    ("crescent", 13.0),
];

/// One diagnostic entry mapped to 1-based line and column numbers.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidationDiagnostic {
    /// 1-based line number.
    pub line: u32,
    /// 1-based column number.
    pub column: u32,
    /// Severity (`"error"` or `"warning"`).
    pub severity: &'static str,
    /// Human-readable message (including actionable authoring hint when available).
    pub message: String,
}

/// Validation report returned by `validate_dmk` and `validate_world`.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidationReport {
    /// Whether zero errors were reported.
    pub valid: bool,
    /// Language checked (`"dmk"` or `"world"`).
    pub language: &'static str,
    /// Optional `@world` directive detected in `.dmk` source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub world_directive: Option<String>,
    /// Diagnostics produced by `kiseki-lsp`.
    pub diagnostics: Vec<ValidationDiagnostic>,
}

/// Simulation state snapshot at one sampled timestamp.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeSampleReport {
    /// Sample timestamp in seconds.
    pub t: f64,
    /// Number of alive units at timestamp `t`.
    pub active_units: usize,
    /// World-space AABB minimum of alive units (`None` if 0 active units).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounds_min: Option<[f64; 3]>,
    /// World-space AABB maximum of alive units (`None` if 0 active units).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounds_max: Option<[f64; 3]>,
}

/// Full headless compilation and simulation inspection report for a `.dmk` spell.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpellInspectionReport {
    /// `.kir` schema version string.
    pub schema: String,
    /// Encoded `.kir` bytecode size in bytes.
    pub bytecode_bytes: usize,
    /// Number of compiled curve templates.
    pub template_count: usize,
    /// Total initial spawned units.
    pub total_spawns: usize,
    /// Maximum proven Lipschitz bound `L` across all template SDFs.
    pub max_lipschitz: f64,
    /// Number of units that underwent runtime splits (e.g. proximity/timed triggers).
    pub transitioned_units: usize,
    /// Total replay events executed from the paired `.world` scenario.
    pub replay_events: usize,
    /// Declared host bindings from the `.dmk` manifest.
    pub bindings: Vec<String>,
    /// Declared required entity tags from the `.dmk` manifest.
    pub required_tags: Vec<String>,
    /// Optional `@world` directive found in the `.dmk` source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub world_directive: Option<String>,
    /// Active unit counts and spatial bounds at each sampled timestamp.
    pub samples: Vec<TimeSampleReport>,
}

/// Categorized workspace asset listing returned by `list_workspace_assets`.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceAssetsReport {
    /// Resolved assets root directory.
    pub root: String,
    /// Discovered `.dmk` spell card paths (POSIX-style relative to `root`).
    pub spells: Vec<String>,
    /// Discovered `.world` scenario paths (POSIX-style relative to `root`).
    pub worlds: Vec<String>,
    /// Discovered `.wgsl` shader paths (POSIX-style relative to `root`).
    pub shaders: Vec<String>,
}

/// Validates `.dmk` source code using `kiseki-lsp`.
pub fn validate_dmk_source(source: &str) -> ValidationReport {
    validate_dmk_source_with_path(source, None)
}

/// Validates `.dmk` source code using `kiseki-lsp`, resolving relative `use ... from "./..."`
/// imports against `dmk_path` on disk when provided.
pub fn validate_dmk_source_with_path(source: &str, dmk_path: Option<&str>) -> ValidationReport {
    let diagnostics = convert_lsp_diagnostics(diagnose_dmk_with_path(source, dmk_path));
    ValidationReport {
        valid: diagnostics.is_empty(),
        language: "dmk",
        world_directive: extract_world_directive(source),
        diagnostics,
    }
}

/// Validates `.world` source code using `kiseki-lsp`.
pub fn validate_world_source(source: &str) -> ValidationReport {
    let diagnostics = convert_lsp_diagnostics(diagnose_world(source));
    ValidationReport {
        valid: diagnostics.is_empty(),
        language: "world",
        world_directive: None,
        diagnostics,
    }
}

/// Compiles `.dmk` (and optional `.world`), executes deterministic replay + triggers,
/// and samples active unit counts and spatial bounds at `sample_times`.
pub fn inspect_spell_simulation(
    dmk_source: &str,
    world_source: Option<&str>,
    sample_times: Option<&[f64]>,
) -> Result<SpellInspectionReport, String> {
    inspect_spell_simulation_with_path(dmk_source, None, world_source, sample_times)
}

/// Same as [`inspect_spell_simulation`], resolving relative `use ... from "./..."` imports
/// against `dmk_path` on disk when provided.
pub fn inspect_spell_simulation_with_path(
    dmk_source: &str,
    dmk_path: Option<&str>,
    world_source: Option<&str>,
    sample_times: Option<&[f64]>,
) -> Result<SpellInspectionReport, String> {
    let compile_res = match dmk_path {
        Some(path) => compile_dmk_to_program_with_resolver(
            dmk_source,
            path,
            CompileBudget::default(),
            &std::collections::HashMap::new(),
            &FsModuleResolver,
        ),
        None => compile_dmk_to_program(dmk_source),
    };
    let program = compile_res.map_err(|err| match err.hint() {
        Some(hint) => format!("{err}\n{hint}"),
        None => err.to_string(),
    })?;
    let kir_bytes = program
        .encode()
        .map_err(|err| format!("failed to encode .kir bytecode: {err}"))?;

    let compiled_world = match world_source {
        Some(src) if !src.trim().is_empty() => {
            parse_world_script(src).map_err(|err| format!("invalid .world script: {err}"))?
        }
        _ => CompiledWorld::default(),
    };

    let bindings = build_inspection_bindings(&program);
    let mut sim = SimulationWorld::new();
    let spawned = compiled_world
        .load_kir_into_world_with_bindings(&mut sim, &kir_bytes, &bindings)
        .map_err(|err| format!("failed to load spell into simulation world: {err}"))?;

    let replay_log = compiled_world.compile_replay_log(&sim);
    let mut env = compiled_world.build_environment_at(0.0);
    replay_log
        .replay_all(&mut sim, &mut env)
        .map_err(|err| format!("failed to replay world events: {err}"))?;

    let estimated_duration = estimate_spell_duration(&program);
    let eval_end = sample_times
        .and_then(|ts| ts.iter().copied().fold(None, |acc: Option<f64>, t| {
            Some(acc.map_or(t, |m| m.max(t)))
        }))
        .unwrap_or(estimated_duration)
        .max(estimated_duration);

    let mut trigger_log = kiseki_core::ReplayLog::new();
    if eval_end > 0.0 {
        let mut barrier = WallBarrier::new();
        let advancement = AdvancementConfig {
            max_iterations: 16,
            epsilon: 1e-4,
            normal_epsilon: 1e-3,
        };
        sim.evaluate_triggers_up_to(&mut env, &mut barrier, &advancement, eval_end, &mut trigger_log)
            .map_err(|err| format!("failed to evaluate runtime triggers: {err}"))?;
    }
    let replay_events = replay_log.events().len() + trigger_log.events().len();

    let times: Vec<f64> = match sample_times {
        Some(ts) if !ts.is_empty() => ts.iter().copied().filter(|t| t.is_finite() && *t >= 0.0).collect(),
        _ => default_sample_times(estimated_duration),
    };

    let mut samples = Vec::with_capacity(times.len());
    for t in times {
        let mut count = 0usize;
        let mut min_p = [f64::INFINITY; 3];
        let mut max_p = [f64::NEG_INFINITY; 3];
        sim.for_each_alive_position(t, |sample| {
            let pos = sample.world_position;
            count += 1;
            min_p[0] = min_p[0].min(pos.x);
            min_p[1] = min_p[1].min(pos.y);
            min_p[2] = min_p[2].min(pos.z);
            max_p[0] = max_p[0].max(pos.x);
            max_p[1] = max_p[1].max(pos.y);
            max_p[2] = max_p[2].max(pos.z);
        })
        .map_err(|err| format!("failed to sample simulation at t={t}: {err}"))?;

        samples.push(TimeSampleReport {
            t,
            active_units: count,
            bounds_min: (count > 0).then_some(min_p),
            bounds_max: (count > 0).then_some(max_p),
        });
    }

    let max_lipschitz = program
        .templates
        .iter()
        .map(|tpl| tpl.sdf.lipschitz_bound().value())
        .fold(0.0_f64, f64::max);

    let bindings_summary = program
        .manifest
        .bindings
        .iter()
        .map(|b| format!("{:?}:{}", b.kind, b.symbol))
        .collect();

    Ok(SpellInspectionReport {
        schema: program.schema.to_string(),
        bytecode_bytes: kir_bytes.len(),
        template_count: program.templates.len(),
        total_spawns: spawned.len(),
        max_lipschitz,
        transitioned_units: sim.fallback_units().len(),
        replay_events,
        bindings: bindings_summary,
        required_tags: program.manifest.required_tags.clone(),
        world_directive: extract_world_directive(dmk_source),
        samples,
    })
}

/// Discovers `.dmk`, `.world`, and `.wgsl` files under `workspace_root` (or `./assets` by default).
pub fn list_workspace_assets(workspace_root: Option<&str>) -> Result<WorkspaceAssetsReport, String> {
    let root = resolve_assets_root(workspace_root)?;
    let mut spells = Vec::new();
    let mut worlds = Vec::new();
    let mut shaders = Vec::new();
    collect_assets_recursive(&root, &root, &mut spells, &mut worlds, &mut shaders);
    spells.sort();
    worlds.sort();
    shaders.sort();

    Ok(WorkspaceAssetsReport {
        root: root.display().to_string(),
        spells,
        worlds,
        shaders,
    })
}

fn convert_lsp_diagnostics(
    items: Vec<lsp_types::Diagnostic>,
) -> Vec<ValidationDiagnostic> {
    items
        .into_iter()
        .map(|d| {
            let severity = match d.severity {
                Some(lsp_types::DiagnosticSeverity::WARNING) => "warning",
                _ => "error",
            };
            ValidationDiagnostic {
                line: d.range.start.line + 1,
                column: d.range.start.character + 1,
                severity,
                message: d.message,
            }
        })
        .collect()
}

fn build_inspection_bindings(program: &KirProgram) -> HostBindings {
    let mut bindings = HostBindings::new();
    for &(symbol, atlas_id) in BUILTIN_ATLAS_ASSETS {
        bindings = bindings.bind(BindingKind::Asset, symbol, atlas_id);
    }
    let mut next_custom_atlas = 14.0_f64;
    for entry in &program.manifest.bindings {
        match entry.kind {
            IrBindingKind::Asset => {
                if bindings.resolve(BindingKind::Asset, &entry.symbol).is_none() {
                    bindings = bindings.bind(BindingKind::Asset, &entry.symbol, next_custom_atlas);
                    next_custom_atlas += 1.0;
                }
            }
            IrBindingKind::Parameter => {
                let value = entry.default_value.unwrap_or(1.0);
                bindings = bindings.bind(BindingKind::Parameter, &entry.symbol, value);
            }
            IrBindingKind::Material => {
                let value = entry.default_value.unwrap_or(0.0);
                bindings = bindings.bind(BindingKind::Material, &entry.symbol, value);
            }
            IrBindingKind::Anchor => {
                // Anchors are registered from `.world` entities at load time.
            }
        }
    }
    for tag in &program.manifest.required_tags {
        bindings = bindings.support_tag(tag.as_str());
    }
    bindings
}

fn estimate_spell_duration(program: &KirProgram) -> f64 {
    program.estimated_max_end_time().clamp(2.0, 30.0)
}

fn default_sample_times(duration: f64) -> Vec<f64> {
    let steps = [0.1, 0.25, 0.5, 0.75, 0.9];
    steps
        .into_iter()
        .map(|frac| ((duration * frac) * 100.0).round() / 100.0)
        .collect()
}

fn resolve_assets_root(workspace_root: Option<&str>) -> Result<PathBuf, String> {
    if let Some(raw) = workspace_root
        && !raw.trim().is_empty()
    {
        let p = PathBuf::from(raw.trim());
        let assets_child = p.join("assets");
        if assets_child.is_dir() {
            return Ok(assets_child);
        }
        if p.is_dir() {
            return Ok(p);
        }
        return Err(format!("workspace directory not found: '{}'", p.display()));
    }

    for candidate in ["assets", "../assets"] {
        let p = PathBuf::from(candidate);
        if p.is_dir() {
            return Ok(p);
        }
    }
    std::env::current_dir().map_err(|err| format!("failed to resolve current directory: {err}"))
}

fn collect_assets_recursive(
    root: &Path,
    dir: &Path,
    spells: &mut Vec<String>,
    worlds: &mut Vec<String>,
    shaders: &mut Vec<String>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let name = entry.file_name();
            let skip = name == "target" || name == ".git" || name == "node_modules";
            if !skip {
                collect_assets_recursive(root, &path, spells, worlds, shaders);
            }
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        match ext {
            "dmk" => spells.push(rel),
            "world" => worlds.push(rel),
            "wgsl" => shaders.push(rel),
            _ => {}
        }
    }
}
