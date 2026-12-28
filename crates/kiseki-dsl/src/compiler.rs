//! Static lowering, compile-time Lipschitz validation, isomorphic branch folding,
//! short-horizon spline baking, parametric `EmitOp` emission, and `.kir` bytecode generation.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use kiseki_ir::{
    BindingEntry, BindingManifest, BranchSegment, BurstTrigger, CurveTemplate, EmitBranch, EmitOp,
    KirProgram, MAX_BAKED_SPLINE_SEGMENTS, MAX_BURST_DEPTH, TrajectoryPrimitive, Vec3,
    bake_hermite_chain, count_emit_op_instances,
};

/// Versioned header emitted with compiled `.kir` bytecode.
pub use kiseki_ir::ProgramHeader;

use crate::ast::{DmkModule, EmissionDecl, EmitterDecl, ShotDecl, SpellTrigger, TrajectoryExpr};
use crate::error::{DslError, DslWarning};
use crate::parser::behavior::merge_trigger_rule;
use crate::parser::parse_dmk;
use crate::sdf::{conservative_bounding_radius, lower_and_validate_sdf};

/// Default compile-time hard cap on total expanded instances per `.kir` program (1M scale).
pub const MAX_COMPILED_INSTANCES: usize = 1_000_000;

/// Configurable compile-time resource budgets enforced during `.dmk` lowering.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompileBudget {
    /// Maximum total expanded instances across all parametric `emit_ops` and `burst_ops`.
    pub max_instances: usize,
    /// Maximum short-horizon baked spline segments per `shot`.
    pub max_spline_segments: usize,
}

impl Default for CompileBudget {
    fn default() -> Self {
        Self {
            max_instances: MAX_COMPILED_INSTANCES,
            max_spline_segments: MAX_BAKED_SPLINE_SEGMENTS,
        }
    }
}

/// One or more time-sliced [`CurveTemplate`] segments lowered from a single `shot` declaration.
struct LoweredShot {
    segments: Vec<(f64, CurveTemplate)>,
    bursts: Vec<(f64, String)>,
    spell_triggers: Vec<SpellTrigger>,
}

/// `O(1)` amortized structural deduplicator for [`CurveTemplate`] values.
#[derive(Default)]
struct TemplateInterner {
    pool: Vec<CurveTemplate>,
    buckets: HashMap<u64, Vec<u32>>,
}

impl TemplateInterner {
    fn intern(&mut self, candidate: &CurveTemplate) -> u32 {
        let key = hash_curve_template(candidate);
        if let Some(indices) = self.buckets.get(&key) {
            for &idx in indices {
                if self.pool[idx as usize] == *candidate {
                    return idx;
                }
            }
        }
        let id = self.pool.len() as u32;
        self.pool.push(candidate.clone());
        self.buckets.entry(key).or_default().push(id);
        id
    }

    fn into_vec(self) -> Vec<CurveTemplate> {
        self.pool
    }
}

/// Parses, statically validates, folds isomorphic branches, and compiles `.dmk`
/// source into a [`KirProgram`] using [`CompileBudget::default()`].
pub fn compile_dmk_to_program(source: &str) -> Result<KirProgram, DslError> {
    compile_dmk_to_program_with_budget(source, CompileBudget::default())
}

/// Parses, validates, and compiles `.dmk` source into a [`KirProgram`] under an explicit [`CompileBudget`].
pub fn compile_dmk_to_program_with_budget(
    source: &str,
    budget: CompileBudget,
) -> Result<KirProgram, DslError> {
    let module = parse_dmk(source)?;
    lower_module_with_budget(&module, budget)
}

/// Compiles `.dmk` source into a [`KirProgram`] with explicit `import param` overrides.
pub fn compile_dmk_to_program_with_params(
    source: &str,
    budget: CompileBudget,
    params: &HashMap<String, f64>,
) -> Result<KirProgram, DslError> {
    let module = crate::parser::parse_dmk_with_params(source, params)?;
    lower_module_with_budget(&module, budget)
}

/// Compiles `.dmk` source directly into deterministic versioned `.kir` binary bytes.
pub fn compile_dmk_to_kir(source: &str) -> Result<Vec<u8>, DslError> {
    compile_dmk_to_kir_with_budget(source, CompileBudget::default())
}

/// Compiles `.dmk` source into versioned `.kir` binary bytes under an explicit [`CompileBudget`].
pub fn compile_dmk_to_kir_with_budget(
    source: &str,
    budget: CompileBudget,
) -> Result<Vec<u8>, DslError> {
    let program = compile_dmk_to_program_with_budget(source, budget)?;
    Ok(program.encode()?)
}

/// Compiles `.dmk` source into versioned `.kir` binary bytes with explicit `import param` overrides.
pub fn compile_dmk_to_kir_with_params(
    source: &str,
    budget: CompileBudget,
    params: &HashMap<String, f64>,
) -> Result<Vec<u8>, DslError> {
    let program = compile_dmk_to_program_with_params(source, budget, params)?;
    Ok(program.encode()?)
}

/// Parses `.dmk` source and returns non-blocking static lint warnings (e.g. unused `extern` bindings).
pub fn lint_dmk(source: &str) -> Result<Vec<DslWarning>, DslError> {
    let module = parse_dmk(source)?;
    let mut warnings = lint_module(&module);
    // Resolve best-effort 1-based line numbers for unused `extern tag` entries (which default to 1).
    for w in &mut warnings {
        if w.line == 0 {
            if let Some(tag_name) = w
                .message
                .strip_prefix("unused extern tag '")
                .and_then(|s| s.strip_suffix('\''))
            {
                w.line = source
                    .lines()
                    .enumerate()
                    .find(|(_, l)| {
                        let code = l.split("//").next().unwrap_or(l);
                        code.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
                            .any(|tok| tok == tag_name)
                    })
                    .map_or(1, |(i, _)| i + 1);
            } else {
                w.line = 1;
            }
        }
    }
    Ok(warnings)
}

/// Inspects a parsed [`DmkModule`] for non-blocking static warnings (unused `extern` assets, anchors, tags).
pub fn lint_module(module: &DmkModule) -> Vec<DslWarning> {
    let mut used_assets: HashSet<&str> = HashSet::new();
    let mut used_anchors: HashSet<&str> = HashSet::new();
    let mut used_tags: HashSet<&str> = HashSet::new();

    for shot in &module.shots {
        if let Some(asset) = &shot.asset_symbol {
            used_assets.insert(asset.as_str());
        }
        if let Some(anchor) = &shot.anchor_symbol {
            used_anchors.insert(anchor.as_str());
        }
        for rule in &shot.triggers {
            match rule {
                kiseki_ir::TriggerRule::Homing { target_tag, .. } => {
                    used_tags.insert(target_tag.as_str());
                }
                kiseki_ir::TriggerRule::Proximity { filter, .. } => {
                    for t in &filter.include {
                        used_tags.insert(t.as_str());
                    }
                    for t in &filter.exclude {
                        used_tags.insert(t.as_str());
                    }
                }
                _ => {}
            }
        }
        for st in &shot.spell_triggers {
            if let SpellTrigger::Homing { target_tag, .. } = st {
                used_tags.insert(target_tag.as_str());
            }
        }
    }

    let mut warnings = Vec::new();
    for b in &module.bindings {
        match b.kind {
            kiseki_ir::BindingKind::Asset if !used_assets.contains(b.symbol.as_str()) => {
                warnings.push(DslWarning {
                    line: b.line,
                    message: format!("unused extern asset '{}'", b.symbol),
                });
            }
            kiseki_ir::BindingKind::Anchor if !used_anchors.contains(b.symbol.as_str()) => {
                warnings.push(DslWarning {
                    line: b.line,
                    message: format!("unused extern anchor '{}'", b.symbol),
                });
            }
            _ => {}
        }
    }
    for tag in &module.required_tags {
        if !used_tags.contains(tag.as_str()) {
            warnings.push(DslWarning {
                line: 0,
                message: format!("unused extern tag '{tag}'"),
            });
        }
    }
    warnings
}

/// Lowers a parsed [`DmkModule`] into a [`KirProgram`] with deduplicated shared curve templates
/// and compact parametric [`EmitOp`] instructions using [`CompileBudget::default()`].
pub fn lower_module(module: &DmkModule) -> Result<KirProgram, DslError> {
    lower_module_with_budget(module, CompileBudget::default())
}

/// Lowers a parsed [`DmkModule`] into a [`KirProgram`] under an explicit [`CompileBudget`].
pub fn lower_module_with_budget(
    module: &DmkModule,
    budget: CompileBudget,
) -> Result<KirProgram, DslError> {
    let declared_assets: HashSet<&str> = module
        .bindings
        .iter()
        .filter(|b| b.kind == kiseki_ir::BindingKind::Asset)
        .map(|b| b.symbol.as_str())
        .collect();
    let declared_anchors: HashSet<&str> = module
        .bindings
        .iter()
        .filter(|b| b.kind == kiseki_ir::BindingKind::Anchor)
        .map(|b| b.symbol.as_str())
        .collect();
    let declared_tags: HashSet<&str> = module.required_tags.iter().map(String::as_str).collect();
    let declared_shots: HashSet<&str> = module
        .shots
        .iter()
        .map(|s| logical_shot_name(&s.name))
        .collect();

    let mut shot_templates: HashMap<String, LoweredShot> = HashMap::with_capacity(module.shots.len());
    for shot in &module.shots {
        if shot_templates.contains_key(&shot.name) {
            return Err(DslError::DuplicateShot {
                name: shot.name.clone(),
                line: shot.line,
            });
        }
        if let Some(asset) = &shot.asset_symbol
            && !declared_assets.contains(asset.as_str())
        {
            return Err(DslError::UnknownAsset {
                name: asset.clone(),
                line: shot.line,
            });
        }
        if let Some(anchor) = &shot.anchor_symbol
            && !declared_anchors.contains(anchor.as_str())
        {
            return Err(DslError::UnknownAnchor {
                name: anchor.clone(),
                line: shot.line,
            });
        }
        let mut resolved_triggers = shot.triggers.clone();
        for rule in &mut resolved_triggers {
            if let kiseki_ir::TriggerRule::Proximity { filter, .. } = rule {
                for tag in &mut filter.include {
                    if !declared_tags.contains(tag.as_str()) {
                        if declared_shots.contains(tag.as_str()) {
                            *tag = format!("shot:{tag}");
                        } else {
                            return Err(DslError::UnknownTag {
                                name: tag.clone(),
                                line: shot.line,
                            });
                        }
                    }
                }
                for tag in &filter.exclude {
                    if !declared_tags.contains(tag.as_str()) {
                        return Err(DslError::UnknownTag {
                            name: tag.clone(),
                            line: shot.line,
                        });
                    }
                }
            }
        }
        let sdf = lower_and_validate_sdf(&shot.sdf)?;
        let bounding_radius = shot
            .bounding_radius
            .unwrap_or_else(|| conservative_bounding_radius(&shot.sdf));

        let mut segments = lower_shot_segments(
            shot,
            &resolved_triggers,
            &sdf,
            bounding_radius,
            budget.max_spline_segments,
        )?;
        if let Some(min_burst) = shot.bursts.iter().map(|(t, _)| *t).reduce(f64::min)
            && segments.len() == 1
        {
            segments[0].1.lifetime = segments[0].1.lifetime.min(min_burst);
        }
        shot_templates.insert(
            shot.name.clone(),
            LoweredShot {
                segments,
                bursts: shot.bursts.clone(),
                spell_triggers: shot.spell_triggers.clone(),
            },
        );
    }

    let mut emitter_map: HashMap<String, &EmitterDecl> =
        HashMap::with_capacity(module.emitters.len());
    for emitter in &module.emitters {
        if emitter_map.contains_key(&emitter.name) {
            return Err(DslError::DuplicateEmitter {
                name: emitter.name.clone(),
                line: emitter.line,
            });
        }
        emitter_map.insert(emitter.name.clone(), emitter);
    }

    let mut ctx = LoweringContext {
        shot_templates: &shot_templates,
        emitter_map: &emitter_map,
        interner: TemplateInterner::default(),
        spawns: Vec::new(),
        emit_ops: Vec::new(),
        burst_ops: Vec::new(),
        burst_cache: HashMap::new(),
        total_instances: 0,
        max_instances: budget.max_instances,
    };

    // Lower `main` -> direct `emit(...)` and/or `phase` -> `emit(...)` schedules.
    if let Some(main_decl) = &module.main {
        let all_emits = main_decl
            .emits
            .iter()
            .chain(main_decl.phases.iter().flat_map(|phase| phase.emits.iter()));
        for invoke in all_emits {
            if let Some(emitter) = emitter_map.get(&invoke.emitter) {
                for emission in &emitter.emissions {
                    ctx.lower_root_emission(
                        emission,
                        invoke.repeat_count,
                        invoke.t_start,
                        invoke.every,
                        invoke.phase_deg + invoke.yaw_deg,
                        invoke.phase_step_deg,
                        invoke.origin,
                        invoke.pitch_deg,
                    )?;
                }
            } else if shot_templates.contains_key(&invoke.emitter) {
                let direct = EmissionDecl {
                    line: invoke.line,
                    count: 1,
                    pattern: kiseki_ir::SpawnPattern::Point {
                        origin: invoke.origin,
                        yaw_deg: invoke.yaw_deg,
                        pitch_deg: invoke.pitch_deg,
                    },
                    t_birth: 0.0,
                    collision_group: 1,
                    collision_mask: 0,
                    branches: vec![invoke.emitter.clone()],
                };
                ctx.lower_root_emission(
                    &direct,
                    invoke.repeat_count,
                    invoke.t_start,
                    invoke.every,
                    invoke.phase_deg,
                    invoke.phase_step_deg,
                    Vec3::ZERO,
                    0.0,
                )?;
            } else {
                return Err(DslError::UnknownEmitter {
                    name: invoke.emitter.clone(),
                    line: invoke.line,
                });
            }
        }
    }

    let mut seen_bindings = HashSet::with_capacity(module.bindings.len());
    let mut manifest_bindings = Vec::with_capacity(module.bindings.len());
    for b in &module.bindings {
        if !seen_bindings.insert((b.kind, b.symbol.as_str())) {
            return Err(DslError::Parse {
                line: b.line,
                message: format!("duplicate {:?} binding '{}'", b.kind, b.symbol),
            });
        }
        manifest_bindings.push(BindingEntry {
            kind: b.kind,
            symbol: b.symbol.clone(),
            required: b.required,
            default_value: b.default_value,
        });
    }

    let mut seen_tags = HashSet::with_capacity(module.required_tags.len());
    let mut required_tags = Vec::with_capacity(module.required_tags.len());
    for tag in &module.required_tags {
        if seen_tags.insert(tag.as_str()) {
            required_tags.push(tag.clone());
        }
    }

    let manifest = BindingManifest {
        bindings: manifest_bindings,
        required_tags,
    };

    Ok(KirProgram::with_emit_ops(
        ctx.interner.into_vec(),
        ctx.spawns,
        ctx.emit_ops,
        ctx.burst_ops,
        manifest,
    )
    .with_pose(module.main.as_ref().map(|m| m.pose).unwrap_or_default()))
}

struct LoweringContext<'a> {
    shot_templates: &'a HashMap<String, LoweredShot>,
    emitter_map: &'a HashMap<String, &'a EmitterDecl>,
    interner: TemplateInterner,
    spawns: Vec<kiseki_ir::SpawnInstance>,
    emit_ops: Vec<EmitOp>,
    burst_ops: Vec<EmitOp>,
    burst_cache: HashMap<(String, usize, u8), u32>,
    total_instances: usize,
    max_instances: usize,
}

impl<'a> LoweringContext<'a> {
    #[allow(clippy::too_many_arguments)]
    fn lower_root_emission(
        &mut self,
        emission: &EmissionDecl,
        wave_count: u32,
        t_offset: f64,
        wave_dt: f64,
        phase_offset_deg: f64,
        phase_step_deg: f64,
        origin_offset: Vec3,
        pitch_offset_deg: f64,
    ) -> Result<(), DslError> {
        if emission.count == 0 || wave_count == 0 {
            // Still validate branch shot references even when count is 0.
            for branch_name in &emission.branches {
                if !self.shot_templates.contains_key(branch_name) {
                    return Err(DslError::UnknownShot {
                        name: branch_name.clone(),
                        line: emission.line,
                    });
                }
            }
            return Ok(());
        }

        // If any branch uses `on spell_time(t)` and multiple waves have different birth times,
        // split per wave so each wave gets its exact `at_local_t = t - t_wave`.
        let has_spell_triggers = emission.branches.iter().any(|name| {
            self.shot_templates
                .get(name)
                .is_some_and(|s| !s.spell_triggers.is_empty())
        });
        if has_spell_triggers && wave_count > 1 && wave_dt > 0.0 {
            for w in 0..wave_count {
                let w_f = f64::from(w);
                self.lower_root_emission(
                    emission,
                    1,
                    t_offset + w_f * wave_dt,
                    0.0,
                    phase_offset_deg + w_f * phase_step_deg,
                    0.0,
                    origin_offset,
                    pitch_offset_deg,
                )?;
            }
            return Ok(());
        }

        let op = self.build_emit_op(
            emission,
            wave_count,
            t_offset,
            wave_dt,
            phase_offset_deg,
            phase_step_deg,
            0,
        )?;
        let added = count_emit_op_instances(&op, &self.burst_ops, 0).map_err(|_| {
            DslError::BudgetExceeded {
                resource: "instance",
                actual: usize::MAX,
                limit: self.max_instances,
                line: emission.line,
            }
        })?;
        let projected = self.total_instances.saturating_add(added);
        if projected > self.max_instances {
            return Err(DslError::BudgetExceeded {
                resource: "instance",
                actual: projected,
                limit: self.max_instances,
                line: emission.line,
            });
        }
        self.total_instances = projected;
        if origin_offset == Vec3::ZERO && pitch_offset_deg == 0.0 {
            self.emit_ops.push(op);
        } else {
            let extra_pitch = pitch_offset_deg.to_radians();
            let temp = KirProgram::with_emit_ops(
                Vec::new(),
                Vec::new(),
                vec![op],
                self.burst_ops.clone(),
                BindingManifest::default(),
            );
            temp.for_each_expanded_spawn::<DslError, _>(|mut s| {
                s.position_offset = s.position_offset + origin_offset;
                s.pitch_rad += extra_pitch;
                self.spawns.push(s);
                Ok(())
            })?;
        }
        Ok(())
    }

    fn build_emit_op(
        &mut self,
        emission: &EmissionDecl,
        wave_count: u32,
        t_offset: f64,
        wave_dt: f64,
        phase_offset_deg: f64,
        phase_step_deg: f64,
        burst_depth: u8,
    ) -> Result<EmitOp, DslError> {
        let wave_t_start = emission.t_birth + t_offset;
        let mut branches = Vec::with_capacity(emission.branches.len());
        for branch_name in &emission.branches {
            let lowered = self
                .shot_templates
                .get(branch_name)
                .ok_or_else(|| DslError::UnknownShot {
                    name: branch_name.clone(),
                    line: emission.line,
                })?;

            let mut resolved_bursts = lowered.bursts.clone();
            let mut resolved_segments = lowered.segments.clone();
            if !lowered.spell_triggers.is_empty() {
                for st in &lowered.spell_triggers {
                    match st {
                        SpellTrigger::Patch {
                            at_spell_t,
                            patch,
                            line,
                        } => {
                            let local_t = *at_spell_t - wave_t_start;
                            if local_t <= 0.0 {
                                return Err(DslError::Parse {
                                    line: *line,
                                    message: format!(
                                        "on spell_time({at_spell_t}) must be strictly greater than projectile spawn time {wave_t_start:.4}"
                                    ),
                                });
                            }
                            for (_, tpl) in &mut resolved_segments {
                                merge_trigger_rule(
                                    &mut tpl.triggers,
                                    kiseki_ir::TriggerRule::TimedPatch {
                                        at_local_t: local_t,
                                        patch: *patch,
                                    },
                                    *line,
                                )?;
                            }
                        }
                        SpellTrigger::Homing {
                            at_spell_t,
                            target_tag,
                            speed,
                            line,
                        } => {
                            let local_t = *at_spell_t - wave_t_start;
                            if local_t <= 0.0 {
                                return Err(DslError::Parse {
                                    line: *line,
                                    message: format!(
                                        "on spell_time({at_spell_t}) must be strictly greater than projectile spawn time {wave_t_start:.4}"
                                    ),
                                });
                            }
                            for (_, tpl) in &mut resolved_segments {
                                merge_trigger_rule(
                                    &mut tpl.triggers,
                                    kiseki_ir::TriggerRule::Homing {
                                        at_local_t: local_t,
                                        target_tag: target_tag.clone(),
                                        speed: *speed,
                                    },
                                    *line,
                                )?;
                            }
                        }
                        SpellTrigger::Burst {
                            at_spell_t,
                            emitter,
                            line,
                        } => {
                            let local_t = *at_spell_t - wave_t_start;
                            if local_t <= 0.0 {
                                return Err(DslError::Parse {
                                    line: *line,
                                    message: format!(
                                        "on spell_time({at_spell_t}) must be strictly greater than projectile spawn time {wave_t_start:.4}"
                                    ),
                                });
                            }
                            resolved_bursts.push((local_t, emitter.clone()));
                        }
                    }
                }
                if let Some(min_burst) = resolved_bursts.iter().map(|(t, _)| *t).reduce(f64::min)
                    && resolved_segments.len() == 1
                {
                    resolved_segments[0].1.lifetime =
                        resolved_segments[0].1.lifetime.min(min_burst);
                }
            }

            let mut segments = Vec::with_capacity(resolved_segments.len());
            for (seg_t_offset, tpl) in &resolved_segments {
                let template_id = self.interner.intern(tpl);
                segments.push(BranchSegment {
                    t_offset: *seg_t_offset,
                    template_id,
                });
            }

            let mut bursts = Vec::new();
            if !resolved_bursts.is_empty() && burst_depth < MAX_BURST_DEPTH {
                for (t_burst, child_name) in &resolved_bursts {
                    let child_emitter = self.emitter_map.get(child_name).ok_or_else(|| {
                        DslError::UnknownEmitter {
                            name: child_name.clone(),
                            line: emission.line,
                        }
                    })?;
                    let local_pos = eval_lowered_shot_pos(lowered, *t_burst)?;
                    for (em_idx, child_em) in child_emitter.emissions.iter().enumerate() {
                        if child_em.count == 0 {
                            continue;
                        }
                        let cache_key = (child_name.clone(), em_idx, burst_depth + 1);
                        let child_op_index = if let Some(&cached) = self.burst_cache.get(&cache_key)
                        {
                            cached
                        } else {
                            let child_op = self.build_emit_op(
                                child_em,
                                1,
                                0.0,
                                0.0,
                                0.0,
                                0.0,
                                burst_depth + 1,
                            )?;
                            let idx = self.burst_ops.len() as u32;
                            self.burst_ops.push(child_op);
                            self.burst_cache.insert(cache_key, idx);
                            idx
                        };
                        bursts.push(BurstTrigger {
                            t_burst: *t_burst,
                            local_pos,
                            child_op_index,
                        });
                    }
                }
            }

            branches.push(EmitBranch { segments, bursts });
        }

        Ok(EmitOp {
            pattern: offset_pattern_phase(emission.pattern, phase_offset_deg),
            count: emission.count,
            wave_count,
            t_start: emission.t_birth + t_offset,
            wave_dt,
            phase_step_deg,
            collision_group: emission.collision_group,
            collision_mask: emission.collision_mask,
            branches,
        })
    }
}

fn offset_pattern_phase(pattern: kiseki_ir::SpawnPattern, delta_deg: f64) -> kiseki_ir::SpawnPattern {
    if delta_deg == 0.0 {
        return pattern;
    }
    match pattern {
        kiseki_ir::SpawnPattern::Point {
            origin,
            yaw_deg,
            pitch_deg,
        } => kiseki_ir::SpawnPattern::Point {
            origin,
            yaw_deg: yaw_deg + delta_deg,
            pitch_deg,
        },
        kiseki_ir::SpawnPattern::Ring {
            radius,
            phase_deg,
            tilt_deg,
        } => kiseki_ir::SpawnPattern::Ring {
            radius,
            phase_deg: phase_deg + delta_deg,
            tilt_deg,
        },
        kiseki_ir::SpawnPattern::Fan {
            spread_deg,
            radius,
            phase_deg,
            pitch_deg,
        } => kiseki_ir::SpawnPattern::Fan {
            spread_deg,
            radius,
            phase_deg: phase_deg + delta_deg,
            pitch_deg,
        },
        kiseki_ir::SpawnPattern::Sphere { radius, phase_deg } => kiseki_ir::SpawnPattern::Sphere {
            radius,
            phase_deg: phase_deg + delta_deg,
        },
        kiseki_ir::SpawnPattern::Spiral {
            turns,
            radius_start,
            radius_end,
            dt,
            phase_deg,
        } => kiseki_ir::SpawnPattern::Spiral {
            turns,
            radius_start,
            radius_end,
            dt,
            phase_deg: phase_deg + delta_deg,
        },
        kiseki_ir::SpawnPattern::Line {
            start,
            end,
            yaw_deg,
            pitch_deg,
        } => kiseki_ir::SpawnPattern::Line {
            start,
            end,
            yaw_deg: yaw_deg + delta_deg,
            pitch_deg,
        },
        kiseki_ir::SpawnPattern::Polygon {
            sides,
            radius,
            inner_radius,
            phase_deg,
            tilt_deg,
        } => kiseki_ir::SpawnPattern::Polygon {
            sides,
            radius,
            inner_radius,
            phase_deg: phase_deg + delta_deg,
            tilt_deg,
        },
        kiseki_ir::SpawnPattern::Helix {
            radius,
            height,
            turns,
            dt,
            phase_deg,
        } => kiseki_ir::SpawnPattern::Helix {
            radius,
            height,
            turns,
            dt,
            phase_deg: phase_deg + delta_deg,
        },
        kiseki_ir::SpawnPattern::Grid {
            cols,
            rows,
            spacing_x,
            spacing_y,
            yaw_deg,
            pitch_deg,
        } => kiseki_ir::SpawnPattern::Grid {
            cols,
            rows,
            spacing_x,
            spacing_y,
            yaw_deg: yaw_deg + delta_deg,
            pitch_deg,
        },
    }
}

fn eval_lowered_shot_pos(shot: &LoweredShot, tau: f64) -> Result<Vec3, DslError> {
    let mut chosen = &shot.segments[0];
    for seg in &shot.segments {
        if tau >= seg.0 {
            chosen = seg;
        }
    }
    Ok(chosen.1.trajectory.eval((tau - chosen.0).max(0.0))?)
}

/// Maps synthetic parameterized-shot names (`__inst_<base>_<idx>`) back to `<base>` so
/// isomorphic templates fold cleanly and host hit events report the author's logical shot name.
fn logical_shot_name(raw: &str) -> &str {
    if let Some(rest) = raw.strip_prefix("__inst_")
        && let Some((base, suffix)) = rest.rsplit_once('_')
        && !base.is_empty()
        && suffix.chars().all(|c| c.is_ascii_digit())
    {
        return base;
    }
    raw
}

fn lower_shot_segments(
    shot: &ShotDecl,
    triggers: &[kiseki_ir::TriggerRule],
    sdf: &kiseki_ir::ValidatedSdf,
    bounding_radius: f64,
    max_spline_segments: usize,
) -> Result<Vec<(f64, CurveTemplate)>, DslError> {
    match &shot.trajectory {
        TrajectoryExpr::Spline {
            waypoints,
            duration,
        } => {
            let cap = max_spline_segments.min(MAX_BAKED_SPLINE_SEGMENTS);
            if waypoints.len().saturating_sub(1) > cap {
                return Err(DslError::BudgetExceeded {
                    resource: "spline_segment",
                    actual: waypoints.len().saturating_sub(1),
                    limit: cap,
                    line: shot.line,
                });
            }
            let chain = bake_hermite_chain(waypoints, *duration, cap)?;
            let seg_dt = *duration / (chain.len() as f64);
            let mut out = Vec::with_capacity(chain.len());
            for (idx, traj) in chain.into_iter().enumerate() {
                out.push((
                    (idx as f64) * seg_dt,
                    build_shot_template(shot, traj, sdf.clone(), bounding_radius, seg_dt, triggers),
                ));
            }
            Ok(out)
        }
        other => {
            let trajectory = lower_single_trajectory(other)?;
            Ok(vec![(
                0.0,
                build_shot_template(
                    shot,
                    trajectory,
                    sdf.clone(),
                    bounding_radius,
                    shot.lifetime,
                    triggers,
                ),
            )])
        }
    }
}

fn build_shot_template(
    shot: &ShotDecl,
    trajectory: TrajectoryPrimitive,
    sdf: kiseki_ir::ValidatedSdf,
    bounding_radius: f64,
    lifetime: f64,
    triggers: &[kiseki_ir::TriggerRule],
) -> CurveTemplate {
    let mut tpl = CurveTemplate::new(trajectory, sdf, bounding_radius, lifetime);
    tpl.color_rgba = shot.color_rgba;
    tpl.emissive = shot.emissive;
    tpl.asset_symbol = shot.asset_symbol.clone();
    tpl.attach_mode = shot.attach_mode;
    tpl.anchor_symbol = shot.anchor_symbol.clone();
    tpl.triggers = triggers.to_vec();
    tpl.color_cycle = shot.color_cycle;
    tpl.envelope = shot.envelope;
    tpl.hit_policy = shot.hit_policy;
    tpl.scale = shot.scale;
    tpl.spin_rad = shot.spin_rad;
    tpl.shot_name = Some(logical_shot_name(&shot.name).to_owned());
    tpl
}

fn lower_single_trajectory(expr: &TrajectoryExpr) -> Result<TrajectoryPrimitive, DslError> {
    match *expr {
        TrajectoryExpr::Static { origin } => Ok(TrajectoryPrimitive::static_at(origin)?),
        TrajectoryExpr::Linear { origin, velocity } => {
            Ok(TrajectoryPrimitive::linear(origin, velocity)?)
        }
        TrajectoryExpr::ConstantAcceleration {
            origin,
            velocity,
            acceleration,
        } => Ok(TrajectoryPrimitive::constant_acceleration(
            origin,
            velocity,
            acceleration,
        )?),
        TrajectoryExpr::CircularArc {
            center,
            radius,
            initial_angle_deg,
            angular_velocity_deg,
            axial_velocity,
        } => Ok(TrajectoryPrimitive::circular_arc(
            center,
            radius,
            initial_angle_deg.to_radians(),
            angular_velocity_deg.to_radians(),
            axial_velocity,
        )?),
        TrajectoryExpr::Spline { .. } => unreachable!("handled by lower_shot_segments"),
    }
}

#[inline]
fn norm_f64(v: f64) -> u64 {
    if v == 0.0 { 0.0_f64.to_bits() } else { v.to_bits() }
}

#[inline]
fn norm_f32(v: f32) -> u32 {
    if v == 0.0 { 0.0_f32.to_bits() } else { v.to_bits() }
}

#[inline]
fn hash_vec3(v: Vec3, h: &mut DefaultHasher) {
    norm_f64(v.x).hash(h);
    norm_f64(v.y).hash(h);
    norm_f64(v.z).hash(h);
}

fn hash_curve_template(tpl: &CurveTemplate) -> u64 {
    let mut h = DefaultHasher::new();
    match tpl.trajectory {
        TrajectoryPrimitive::Static { origin } => {
            0u8.hash(&mut h);
            hash_vec3(origin, &mut h);
        }
        TrajectoryPrimitive::Linear { origin, velocity } => {
            1u8.hash(&mut h);
            hash_vec3(origin, &mut h);
            hash_vec3(velocity, &mut h);
        }
        TrajectoryPrimitive::ConstantAcceleration {
            origin,
            velocity,
            acceleration,
        } => {
            2u8.hash(&mut h);
            hash_vec3(origin, &mut h);
            hash_vec3(velocity, &mut h);
            hash_vec3(acceleration, &mut h);
        }
        TrajectoryPrimitive::CircularArc {
            center,
            radius,
            initial_angle,
            angular_velocity,
            axial_velocity,
        } => {
            3u8.hash(&mut h);
            hash_vec3(center, &mut h);
            norm_f64(radius).hash(&mut h);
            norm_f64(initial_angle).hash(&mut h);
            norm_f64(angular_velocity).hash(&mut h);
            norm_f64(axial_velocity).hash(&mut h);
        }
        TrajectoryPrimitive::CubicHermite {
            p0,
            v0,
            p1,
            v1,
            duration,
        } => {
            4u8.hash(&mut h);
            hash_vec3(p0, &mut h);
            hash_vec3(v0, &mut h);
            hash_vec3(p1, &mut h);
            hash_vec3(v1, &mut h);
            norm_f64(duration).hash(&mut h);
        }
    }
    norm_f64(tpl.bounding_radius).hash(&mut h);
    norm_f64(tpl.lifetime).hash(&mut h);
    for c in tpl.color_rgba {
        norm_f32(c).hash(&mut h);
    }
    norm_f32(tpl.emissive).hash(&mut h);
    tpl.atlas_id.hash(&mut h);
    tpl.asset_symbol.hash(&mut h);
    tpl.shot_name.hash(&mut h);
    tpl.attach_mode.hash(&mut h);
    tpl.hit_policy.hash(&mut h);
    norm_f32(tpl.scale.base).hash(&mut h);
    norm_f32(tpl.scale.rate).hash(&mut h);
    norm_f32(tpl.spin_rad).hash(&mut h);
    tpl.anchor_symbol.hash(&mut h);
    tpl.triggers.len().hash(&mut h);
    tpl.color_cycle.is_some().hash(&mut h);
    if let Some(env) = tpl.envelope {
        1u8.hash(&mut h);
        env.telegraph.to_bits().hash(&mut h);
        env.expand.to_bits().hash(&mut h);
        env.collapse.to_bits().hash(&mut h);
    } else {
        0u8.hash(&mut h);
    }
    norm_f64(tpl.sdf.lipschitz_bound().value()).hash(&mut h);
    h.finish()
}
