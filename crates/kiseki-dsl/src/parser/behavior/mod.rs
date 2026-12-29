//! Parser, compile-time instantiation, and deterministic merging for `.dmk` v0.2 `behavior` templates.

mod effects;

use kiseki_ir::{AppearancePatch, LifecycleAction, TriggerPatch, TriggerRule};

use crate::ast::{ShotDecl, SpellTrigger};
use crate::error::DslError;
use crate::parser::const_expr::ConstEnv;
use crate::parser::control::{find_matching_brace, parse_for_header, resolve_if_chain};
use crate::parser::{
    EvalEnv, ParamDef, bind_template_args, parse_local_let_decl, parse_param_list,
    resolve_emitter_ref, strip_call,
};

use effects::{
    OnEventHeader, apply_effect_call, parse_homing_call, parse_on_header, parse_reflect_call,
    validate_ident,
};

const TIME_EPSILON: f64 = 1e-9;

/// Compile-time `behavior name[(p1 = d1, ...)] { ... }` template stored for instantiation.
#[derive(Clone, Debug)]
pub(crate) struct BehaviorTemplate {
    pub(crate) name: String,
    pub(crate) params: Vec<ParamDef>,
    pub(crate) body_lines: Vec<(usize, String)>,
}

const MAX_PERIODIC_STEPS: usize = 64;

/// Lifetime-dependent deferred trigger lowered when a `behavior` is attached to a `shot`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DeferredTrigger {
    ExpireBurst {
        emitter: String,
    },
    ExpirePatch {
        patch: TriggerPatch,
        line: usize,
    },
    ExpireHoming {
        target_tag: String,
        speed: f64,
        line: usize,
    },
    EveryPatch {
        dt: f64,
        start: f64,
        count: Option<usize>,
        patch: TriggerPatch,
        line: usize,
    },
    EveryHoming {
        dt: f64,
        start: f64,
        count: Option<usize>,
        target_tag: String,
        speed: f64,
        line: usize,
    },
}

/// Resolved compile-time behavior value (triggers, bursts, and global spell-clock triggers).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BehaviorVal {
    pub(crate) triggers: Vec<TriggerRule>,
    pub(crate) bursts: Vec<(f64, String)>,
    pub(crate) spell_triggers: Vec<SpellTrigger>,
    pub(crate) deferred: Vec<DeferredTrigger>,
}

/// Parses a top-level `behavior <name>[(params)] { ... }` header and skips to its closing `}`,
/// returning the stored [`BehaviorTemplate`] and the next line index.
pub(crate) fn parse_behavior_template(
    lines: &[(usize, &str)],
    start_idx: usize,
) -> Result<(BehaviorTemplate, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let rest = header
        .strip_prefix("behavior ")
        .and_then(|s| s.strip_suffix('{'))
        .map(str::trim)
        .ok_or_else(|| DslError::Parse {
            line: header_line,
            message: "expected 'behavior <name>[(p1, p2 = default)] {'".to_owned(),
        })?;

    let (name, params) = if let Some((raw_name, param_rest)) = rest.split_once('(') {
        let name = raw_name.trim();
        let params_str = param_rest.strip_suffix(')').ok_or_else(|| DslError::Parse {
            line: header_line,
            message: format!("unclosed parameter list in 'behavior {rest}'"),
        })?;
        validate_ident(name, "behavior", header_line)?;
        let params = parse_param_list(params_str, header_line)?;
        (name.to_owned(), params)
    } else {
        validate_ident(rest, "behavior", header_line)?;
        (rest.to_owned(), Vec::new())
    };

    let mut depth = 1usize;
    let mut idx = start_idx + 1;
    while idx < lines.len() {
        let text = lines[idx].1;
        idx += 1;
        if text.ends_with('{') {
            depth += 1;
        } else if text == "}" {
            depth -= 1;
            if depth == 0 {
                let body_lines = lines[start_idx..idx]
                    .iter()
                    .map(|(ln, s)| (*ln, (*s).to_owned()))
                    .collect();
                return Ok((
                    BehaviorTemplate {
                        name,
                        params,
                        body_lines,
                    },
                    idx,
                ));
            }
        }
    }
    Err(DslError::Parse {
        line: header_line,
        message: format!("unclosed behavior block '{name}'"),
    })
}

/// Instantiates a `behavior` call `name(a1, k: a2)` or parameterless `name` at compile time.
pub(crate) fn instantiate_behavior(
    name: &str,
    args_str: Option<&str>,
    line_no: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<BehaviorVal, DslError> {
    let tmpl = env
        .behavior_templates
        .get(name)
        .cloned()
        .ok_or_else(|| DslError::UnknownBehavior {
            name: name.to_owned(),
            line: line_no,
        })?;

    let local_consts = bind_template_args(
        &tmpl.name,
        "behavior",
        &tmpl.params,
        args_str.unwrap_or(""),
        line_no,
        consts,
        env,
    )?;
    let line_refs: Vec<(usize, &str)> = tmpl
        .body_lines
        .iter()
        .map(|(ln, s)| (*ln, s.as_str()))
        .collect();
    let (val, _) = parse_behavior_body(&line_refs, 0, &local_consts, env)?;
    Ok(val)
}

/// Parses an inline anonymous behavior expression `{ on <event> { ... } ... }` (single-line or multi-line).
pub(crate) fn parse_inline_behavior(
    block_src: &str,
    base_line: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<BehaviorVal, DslError> {
    let trimmed = block_src.trim();
    let inner = trimmed
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .ok_or_else(|| DslError::Parse {
            line: base_line,
            message: format!("expected anonymous behavior block '{{ on ... }}', found '{trimmed}'"),
        })?;
    let mut synthetic_lines: Vec<(usize, String)> = Vec::new();
    synthetic_lines.push((base_line, "behavior __anon {".to_owned()));
    let mut offset = 0usize;
    for raw_part in inner.split('\n') {
        let line_no = base_line + offset;
        offset += 1;
        let part = raw_part.trim();
        if part.is_empty() {
            continue;
        }
        expand_inline_statements(part, line_no, &mut synthetic_lines);
    }
    synthetic_lines.push((base_line + offset.saturating_sub(1), "}".to_owned()));
    let line_refs: Vec<(usize, &str)> = synthetic_lines
        .iter()
        .map(|(ln, s)| (*ln, s.as_str()))
        .collect();
    let (val, _) = parse_behavior_body(&line_refs, 0, consts, env)?;
    Ok(val)
}

/// Splits single-line inline `on <event> { ... }` blocks inside an anonymous behavior into
/// standard multi-line logical statements understood by `parse_behavior_body`.
fn expand_inline_statements(text: &str, line_no: usize, out: &mut Vec<(usize, String)>) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }
    if trimmed.starts_with("on ") && trimmed.ends_with('}') {
        let mut in_quotes = false;
        let mut open_idx = None;
        for (i, ch) in trimmed.char_indices() {
            match ch {
                '"' => in_quotes = !in_quotes,
                '{' if !in_quotes => {
                    open_idx = Some(i);
                    break;
                }
                _ => {}
            }
        }
        if let Some(open) = open_idx {
            let head = trimmed[..=open].trim();
            let body = trimmed[open + 1..trimmed.len() - 1].trim();
            out.push((line_no, head.to_owned()));
            if !body.is_empty() {
                out.push((line_no, body.to_owned()));
            }
            out.push((line_no, "}".to_owned()));
            return;
        }
    }
    out.push((line_no, trimmed.to_owned()));
}

/// Evaluates the body of a `behavior` block under `consts`, returning its [`BehaviorVal`].
pub(crate) fn parse_behavior_body(
    lines: &[(usize, &str)],
    start_idx: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<(BehaviorVal, usize), DslError> {
    let close_idx = find_matching_brace(lines, start_idx)?;
    let mut result = BehaviorVal::default();
    parse_behavior_range(lines, start_idx + 1, close_idx, consts, env, &mut result)?;
    Ok((result, close_idx + 1))
}

fn parse_behavior_range(
    lines: &[(usize, &str)],
    start_idx: usize,
    end_idx: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
    result: &mut BehaviorVal,
) -> Result<(), DslError> {
    let mut local_consts = consts.clone();
    let mut idx = start_idx;
    while idx < end_idx {
        let (line_no, text) = lines[idx];
        if text.is_empty() {
            idx += 1;
            continue;
        }
        if let Some(rest) = text.strip_prefix("let ") {
            parse_local_let_decl(rest.trim(), line_no, &mut local_consts, env)?;
            idx += 1;
        } else if text.starts_with("for ") {
            let (var, iter_vals, close_idx) = parse_for_header(lines, idx, &local_consts, env)?;
            for iter_val in iter_vals {
                let mut iter_consts = local_consts.clone();
                iter_consts.insert(var.clone(), iter_val);
                parse_behavior_range(lines, idx + 1, close_idx, &iter_consts, env, result)?;
            }
            idx = close_idx + 1;
        } else if text.starts_with("if ") {
            let (chosen, next_idx) = resolve_if_chain(lines, idx, &local_consts)?;
            if let Some((b_start, b_end)) = chosen {
                parse_behavior_range(lines, b_start, b_end, &local_consts, env, result)?;
            }
            idx = next_idx;
        } else if text.starts_with("on ") && text.ends_with('{') {
            let (block_val, next_idx) = parse_on_block(lines, idx, &local_consts, env)?;
            let merged = merge_behaviors(std::mem::take(result), block_val, line_no)?;
            *result = merged;
            idx = next_idx;
        } else {
            return Err(DslError::Parse {
                line: line_no,
                message: format!(
                    "expected 'let', 'for', 'if', or 'on <event> {{ ... }}' inside behavior block, found '{text}'"
                ),
            });
        }
    }
    Ok(())
}

/// Deterministically merges two [`BehaviorVal`] values left-to-right, rejecting same-timestamp
/// field conflicts and duplicate `wall_hit` reflection rules.
pub(crate) fn merge_behaviors(
    mut lhs: BehaviorVal,
    rhs: BehaviorVal,
    line: usize,
) -> Result<BehaviorVal, DslError> {
    for rule in rhs.triggers {
        merge_trigger_rule(&mut lhs.triggers, rule, line)?;
    }
    for st in rhs.spell_triggers {
        merge_spell_trigger(&mut lhs.spell_triggers, st, line)?;
    }
    lhs.bursts.extend(rhs.bursts);
    lhs.deferred.extend(rhs.deferred);
    Ok(lhs)
}

/// Merges a single [`TriggerRule`] into `rules`, combining disjoint patches at identical timestamps
/// and returning [`DslError::TriggerConflict`] on overlapping field writes.
pub(crate) fn merge_trigger_rule(
    rules: &mut Vec<TriggerRule>,
    incoming: TriggerRule,
    line: usize,
) -> Result<(), DslError> {
    match incoming {
        TriggerRule::WallReflect { .. } => {
            if rules
                .iter()
                .any(|r| matches!(r, TriggerRule::WallReflect { .. }))
            {
                return Err(DslError::TriggerConflict {
                    line,
                    message: "duplicate 'on wall_hit' reflect rule in composed behaviors"
                        .to_owned(),
                });
            }
            rules.push(incoming);
        }
        TriggerRule::Homing { at_local_t, .. } => {
            if rules.iter().any(|r| {
                matches!(r, TriggerRule::Homing { at_local_t: t, .. } if (*t - at_local_t).abs() <= TIME_EPSILON)
            }) {
                return Err(DslError::TriggerConflict {
                    line,
                    message: format!(
                        "conflicting 'homing(...)' triggers at local time {at_local_t:.4}s"
                    ),
                });
            }
            rules.push(incoming);
        }
        TriggerRule::TimedPatch { at_local_t, patch } => {
            for existing in rules.iter_mut() {
                if let TriggerRule::TimedPatch {
                    at_local_t: t,
                    patch: dst,
                } = existing
                    && (*t - at_local_t).abs() <= TIME_EPSILON
                {
                    return merge_trigger_patches(
                        dst,
                        &patch,
                        line,
                        &format!("local time {at_local_t:.4}s"),
                    );
                }
            }
            rules.push(TriggerRule::TimedPatch { at_local_t, patch });
        }
        TriggerRule::Proximity {
            kind,
            filter,
            radius,
            patch,
        } => {
            for existing in rules.iter_mut() {
                if let TriggerRule::Proximity {
                    kind: ek,
                    filter: ef,
                    radius: er,
                    patch: dst,
                } = existing
                    && *ek == kind
                    && *ef == filter
                    && (*er - radius).abs() <= TIME_EPSILON
                {
                    return merge_trigger_patches(dst, &patch, line, "identical proximity sensor");
                }
            }
            rules.push(TriggerRule::Proximity {
                kind,
                filter,
                radius,
                patch,
            });
        }
    }
    Ok(())
}

fn merge_spell_trigger(
    triggers: &mut Vec<SpellTrigger>,
    incoming: SpellTrigger,
    line: usize,
) -> Result<(), DslError> {
    match incoming {
        SpellTrigger::Patch {
            at_spell_t,
            patch,
            line: src_line,
        } => {
            for existing in triggers.iter_mut() {
                if let SpellTrigger::Patch {
                    at_spell_t: t,
                    patch: dst,
                    ..
                } = existing
                    && (*t - at_spell_t).abs() <= TIME_EPSILON
                {
                    return merge_trigger_patches(
                        dst,
                        &patch,
                        line,
                        &format!("spell_time {at_spell_t:.4}s"),
                    );
                }
            }
            triggers.push(SpellTrigger::Patch {
                at_spell_t,
                patch,
                line: src_line,
            });
        }
        SpellTrigger::Homing { at_spell_t, .. } => {
            if triggers.iter().any(|r| {
                matches!(r, SpellTrigger::Homing { at_spell_t: t, .. } if (*t - at_spell_t).abs() <= TIME_EPSILON)
            }) {
                return Err(DslError::TriggerConflict {
                    line,
                    message: format!(
                        "conflicting 'homing(...)' triggers at spell_time {at_spell_t:.4}s"
                    ),
                });
            }
            triggers.push(incoming);
        }
        SpellTrigger::Burst { .. } => {
            triggers.push(incoming);
        }
    }
    Ok(())
}

fn merge_opt<T: Copy>(
    dst: &mut Option<T>,
    src: Option<T>,
    field: &str,
    line: usize,
    ctx: &str,
) -> Result<(), DslError> {
    if let Some(val) = src {
        if dst.is_some() {
            return Err(DslError::TriggerConflict {
                line,
                message: format!("conflicting '{field}' effect at {ctx}"),
            });
        }
        *dst = Some(val);
    }
    Ok(())
}

pub(crate) fn merge_trigger_patches(
    dst: &mut TriggerPatch,
    src: &TriggerPatch,
    line: usize,
    ctx: &str,
) -> Result<(), DslError> {
    merge_opt(&mut dst.speed_scale, src.speed_scale, "speed_scale/stop", line, ctx)?;
    merge_opt(&mut dst.set_speed, src.set_speed, "speed", line, ctx)?;
    merge_opt(&mut dst.turn_yaw_rad, src.turn_yaw_rad, "turn", line, ctx)?;
    merge_opt(&mut dst.turn_pitch_rad, src.turn_pitch_rad, "turn", line, ctx)?;
    merge_opt(&mut dst.angular_scale, src.angular_scale, "omega_scale", line, ctx)?;
    merge_opt(&mut dst.angular_velocity_rad, src.angular_velocity_rad, "omega", line, ctx)?;
    merge_opt(&mut dst.acceleration, src.acceleration, "accel/stop", line, ctx)?;
    merge_opt(&mut dst.emissive, src.emissive, "emissive", line, ctx)?;
    merge_opt(&mut dst.scale, src.scale, "scale", line, ctx)?;
    merge_opt(&mut dst.scale_rate, src.scale_rate, "scale_rate", line, ctx)?;
    if src.appearance != AppearancePatch::Keep {
        if dst.appearance != AppearancePatch::Keep {
            return Err(DslError::TriggerConflict {
                line,
                message: format!("conflicting 'color/reset' effect at {ctx}"),
            });
        }
        dst.appearance = src.appearance;
    }
    if src.lifecycle != LifecycleAction::Continue {
        if dst.lifecycle != LifecycleAction::Continue {
            return Err(DslError::TriggerConflict {
                line,
                message: format!("conflicting 'kill' effect at {ctx}"),
            });
        }
        dst.lifecycle = src.lifecycle;
    }
    Ok(())
}

/// Attaches a [`BehaviorVal`] onto a [`ShotDecl`], returning a new synthetic [`ShotDecl`].
pub(crate) fn apply_behavior_to_shot(
    base: &ShotDecl,
    behavior: &BehaviorVal,
    synthetic_name: String,
    line: usize,
) -> Result<ShotDecl, DslError> {
    let existing = BehaviorVal {
        triggers: base.triggers.clone(),
        bursts: base.bursts.clone(),
        spell_triggers: base.spell_triggers.clone(),
        deferred: Vec::new(),
    };
    let mut merged = merge_behaviors(existing, behavior.clone(), line)?;
    let deferred = std::mem::take(&mut merged.deferred);
    for item in deferred {
        match item {
            DeferredTrigger::ExpireBurst { emitter } => {
                merged.bursts.push((base.lifetime, emitter));
            }
            DeferredTrigger::ExpirePatch { patch, line: d_line } => {
                merge_trigger_rule(
                    &mut merged.triggers,
                    TriggerRule::TimedPatch {
                        at_local_t: base.lifetime,
                        patch,
                    },
                    d_line,
                )?;
            }
            DeferredTrigger::ExpireHoming {
                target_tag,
                speed,
                line: d_line,
            } => {
                merge_trigger_rule(
                    &mut merged.triggers,
                    TriggerRule::Homing {
                        at_local_t: base.lifetime,
                        target_tag,
                        speed,
                    },
                    d_line,
                )?;
            }
            DeferredTrigger::EveryPatch {
                dt,
                start,
                count,
                patch,
                line: d_line,
            } => {
                let limit = count.unwrap_or(MAX_PERIODIC_STEPS).min(MAX_PERIODIC_STEPS);
                for k in 0..limit {
                    let t = start + (k as f64) * dt;
                    if count.is_none() && t >= base.lifetime - TIME_EPSILON {
                        break;
                    }
                    merge_trigger_rule(
                        &mut merged.triggers,
                        TriggerRule::TimedPatch {
                            at_local_t: t,
                            patch: patch.clone(),
                        },
                        d_line,
                    )?;
                }
            }
            DeferredTrigger::EveryHoming {
                dt,
                start,
                count,
                target_tag,
                speed,
                line: d_line,
            } => {
                let limit = count.unwrap_or(MAX_PERIODIC_STEPS).min(MAX_PERIODIC_STEPS);
                for k in 0..limit {
                    let t = start + (k as f64) * dt;
                    if count.is_none() && t >= base.lifetime - TIME_EPSILON {
                        break;
                    }
                    merge_trigger_rule(
                        &mut merged.triggers,
                        TriggerRule::Homing {
                            at_local_t: t,
                            target_tag: target_tag.clone(),
                            speed,
                        },
                        d_line,
                    )?;
                }
            }
        }
    }
    let mut out = base.clone();
    out.name = synthetic_name;
    out.triggers = merged.triggers;
    out.bursts = merged.bursts;
    out.spell_triggers = merged.spell_triggers;
    Ok(out)
}

fn parse_on_block(
    lines: &[(usize, &str)],
    start_idx: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<(BehaviorVal, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let event = parse_on_header(header, header_line, consts)?;
    let close_idx = find_matching_brace(lines, start_idx)?;

    let mut acc = OnBlockAcc::default();
    parse_on_range(lines, start_idx + 1, close_idx, &event, consts, env, &mut acc)?;
    let OnBlockAcc {
        patch,
        patch_modified,
        val,
    } = acc;

    let mut patch_rules = BehaviorVal::default();
    match event {
        OnEventHeader::Spawn | OnEventHeader::WallHit => {}
        OnEventHeader::LocalTime(at_local_t) => {
            if patch_modified || (val.triggers.is_empty() && val.bursts.is_empty()) {
                merge_trigger_rule(
                    &mut patch_rules.triggers,
                    TriggerRule::TimedPatch { at_local_t, patch },
                    header_line,
                )?;
            }
        }
        OnEventHeader::SpellTime(at_spell_t) => {
            if patch_modified || val.spell_triggers.is_empty() {
                merge_spell_trigger(
                    &mut patch_rules.spell_triggers,
                    SpellTrigger::Patch {
                        at_spell_t,
                        patch,
                        line: header_line,
                    },
                    header_line,
                )?;
            }
        }
        OnEventHeader::Expire => {
            if patch_modified || val.deferred.is_empty() {
                patch_rules.deferred.push(DeferredTrigger::ExpirePatch {
                    patch,
                    line: header_line,
                });
            }
        }
        OnEventHeader::Every { dt, start, count } => {
            if patch_modified || val.deferred.is_empty() {
                patch_rules.deferred.push(DeferredTrigger::EveryPatch {
                    dt,
                    start,
                    count,
                    patch,
                    line: header_line,
                });
            }
        }
        OnEventHeader::Proximity(kind, filter, radius) => {
            merge_trigger_rule(
                &mut patch_rules.triggers,
                TriggerRule::Proximity {
                    kind,
                    filter,
                    radius,
                    patch,
                },
                header_line,
            )?;
        }
    }
    let val = merge_behaviors(patch_rules, val, header_line)?;

    Ok((val, close_idx + 1))
}

#[derive(Default)]
struct OnBlockAcc {
    patch: TriggerPatch,
    patch_modified: bool,
    val: BehaviorVal,
}

fn parse_on_range(
    lines: &[(usize, &str)],
    start_idx: usize,
    end_idx: usize,
    event: &OnEventHeader,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
    acc: &mut OnBlockAcc,
) -> Result<(), DslError> {
    let mut local_consts = consts.clone();
    let mut idx = start_idx;
    while idx < end_idx {
        let (line_no, text) = lines[idx];
        if text.is_empty() {
            idx += 1;
            continue;
        }
        if let Some(rest) = text.strip_prefix("let ") {
            parse_local_let_decl(rest.trim(), line_no, &mut local_consts, env)?;
            idx += 1;
            continue;
        }
        if text.starts_with("if ") {
            let (chosen, next_idx) = resolve_if_chain(lines, idx, &local_consts)?;
            if let Some((b_start, b_end)) = chosen {
                parse_on_range(lines, b_start, b_end, event, &local_consts, env, acc)?;
            }
            idx = next_idx;
            continue;
        }
        idx += 1;
        match event {
            OnEventHeader::WallHit => {
                let rule = parse_reflect_call(text, line_no, &local_consts)?;
                merge_trigger_rule(&mut acc.val.triggers, rule, line_no)?;
            }
            OnEventHeader::Spawn => {
                let (target_tag, speed) = parse_homing_call(text, line_no, &local_consts)?;
                merge_trigger_rule(
                    &mut acc.val.triggers,
                    TriggerRule::Homing {
                        at_local_t: 0.0,
                        target_tag,
                        speed,
                    },
                    line_no,
                )?;
            }
            OnEventHeader::LocalTime(at_local_t) => {
                if let Some(emitter_arg) = strip_call(text, "burst") {
                    let emitter =
                        resolve_emitter_ref(emitter_arg.trim(), line_no, &local_consts, env)?;
                    acc.val.bursts.push((*at_local_t, emitter));
                } else if strip_call(text, "homing").is_some() {
                    let (target_tag, speed) = parse_homing_call(text, line_no, &local_consts)?;
                    merge_trigger_rule(
                        &mut acc.val.triggers,
                        TriggerRule::Homing {
                            at_local_t: *at_local_t,
                            target_tag,
                            speed,
                        },
                        line_no,
                    )?;
                } else {
                    apply_effect_call(&mut acc.patch, text, line_no, &local_consts)?;
                    acc.patch_modified = true;
                }
            }
            OnEventHeader::SpellTime(at_spell_t) => {
                if let Some(emitter_arg) = strip_call(text, "burst") {
                    let emitter =
                        resolve_emitter_ref(emitter_arg.trim(), line_no, &local_consts, env)?;
                    acc.val.spell_triggers.push(SpellTrigger::Burst {
                        at_spell_t: *at_spell_t,
                        emitter,
                        line: line_no,
                    });
                } else if strip_call(text, "homing").is_some() {
                    let (target_tag, speed) = parse_homing_call(text, line_no, &local_consts)?;
                    merge_spell_trigger(
                        &mut acc.val.spell_triggers,
                        SpellTrigger::Homing {
                            at_spell_t: *at_spell_t,
                            target_tag,
                            speed,
                            line: line_no,
                        },
                        line_no,
                    )?;
                } else {
                    apply_effect_call(&mut acc.patch, text, line_no, &local_consts)?;
                    acc.patch_modified = true;
                }
            }
            OnEventHeader::Expire => {
                if let Some(emitter_arg) = strip_call(text, "burst") {
                    let emitter =
                        resolve_emitter_ref(emitter_arg.trim(), line_no, &local_consts, env)?;
                    acc.val.deferred.push(DeferredTrigger::ExpireBurst { emitter });
                } else if strip_call(text, "homing").is_some() {
                    let (target_tag, speed) = parse_homing_call(text, line_no, &local_consts)?;
                    acc.val.deferred.push(DeferredTrigger::ExpireHoming {
                        target_tag,
                        speed,
                        line: line_no,
                    });
                } else {
                    apply_effect_call(&mut acc.patch, text, line_no, &local_consts)?;
                    acc.patch_modified = true;
                }
            }
            OnEventHeader::Every { dt, start, count } => {
                if strip_call(text, "burst").is_some() {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: "'burst(...)' splits/ends the parent bullet and cannot be used inside 'on every(...)'; use 'on time(...)' or 'on expire' instead".to_owned(),
                    });
                } else if strip_call(text, "homing").is_some() {
                    let (target_tag, speed) = parse_homing_call(text, line_no, &local_consts)?;
                    acc.val.deferred.push(DeferredTrigger::EveryHoming {
                        dt: *dt,
                        start: *start,
                        count: *count,
                        target_tag,
                        speed,
                        line: line_no,
                    });
                } else {
                    apply_effect_call(&mut acc.patch, text, line_no, &local_consts)?;
                    acc.patch_modified = true;
                }
            }
            OnEventHeader::Proximity(..) => {
                apply_effect_call(&mut acc.patch, text, line_no, &local_consts)?;
                acc.patch_modified = true;
            }
        }
    }
    Ok(())
}
