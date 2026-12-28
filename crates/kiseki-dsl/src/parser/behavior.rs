//! Parser, compile-time instantiation, and deterministic merging for `.dmk` v0.2 `behavior` templates.

use kiseki_ir::{
    AppearancePatch, LifecycleAction, ProximityKind, TagFilter, TriggerPatch, TriggerRule, Vec3,
};

use crate::ast::{ShotDecl, SpellTrigger};
use crate::error::DslError;
use crate::parser::const_expr::{ConstEnv, ConstVal};
use crate::parser::{
    EvalEnv, ParamDef, bind_template_args, parse_color_or_cycle, parse_f32, parse_f64,
    parse_param_list, parse_u32, parse_vec3, resolve_emitter_ref, split_top_level, strip_call,
};

const TIME_EPSILON: f64 = 1e-9;

/// Compile-time `behavior name[(p1 = d1, ...)] { ... }` template stored for instantiation.
#[derive(Clone, Debug)]
pub(crate) struct BehaviorTemplate {
    pub(crate) name: String,
    pub(crate) params: Vec<ParamDef>,
    pub(crate) start_idx: usize,
}

/// Resolved compile-time behavior value (triggers, bursts, and global spell-clock triggers).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BehaviorVal {
    pub(crate) triggers: Vec<TriggerRule>,
    pub(crate) bursts: Vec<(f64, String)>,
    pub(crate) spell_triggers: Vec<SpellTrigger>,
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
                return Ok((
                    BehaviorTemplate {
                        name,
                        params,
                        start_idx,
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
    let (val, _) = parse_behavior_body(env.lines, tmpl.start_idx, &local_consts, env)?;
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
    let header_line = lines[start_idx].0;
    let mut result = BehaviorVal::default();

    let mut idx = start_idx + 1;
    let mut closed = false;
    while idx < lines.len() {
        let (line_no, text) = lines[idx];
        idx += 1;
        if text.is_empty() {
            continue;
        }
        if text == "}" {
            closed = true;
            break;
        }
        if text.starts_with("on ") && text.ends_with('{') {
            let (block_val, next_idx) = parse_on_block(lines, idx - 1, consts, env)?;
            result = merge_behaviors(result, block_val, line_no)?;
            idx = next_idx;
            continue;
        }
        return Err(DslError::Parse {
            line: line_no,
            message: format!(
                "expected 'on <event> {{ ... }}' inside behavior block, found '{text}'"
            ),
        });
    }

    if !closed {
        return Err(DslError::Parse {
            line: header_line,
            message: "unclosed behavior block".to_owned(),
        });
    }

    Ok((result, idx))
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
    };
    let merged = merge_behaviors(existing, behavior.clone(), line)?;
    let mut out = base.clone();
    out.name = synthetic_name;
    out.triggers = merged.triggers;
    out.bursts = merged.bursts;
    out.spell_triggers = merged.spell_triggers;
    Ok(out)
}

enum OnEventHeader {
    Spawn,
    LocalTime(f64),
    SpellTime(f64),
    WallHit,
    Proximity(ProximityKind, TagFilter, f64),
}

fn parse_on_block(
    lines: &[(usize, &str)],
    start_idx: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<(BehaviorVal, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let event = parse_on_header(header, header_line, consts)?;

    let mut patch = TriggerPatch::default();
    let mut patch_modified = false;
    let mut val = BehaviorVal::default();

    let mut idx = start_idx + 1;
    let mut closed = false;
    while idx < lines.len() {
        let (line_no, text) = lines[idx];
        idx += 1;
        if text.is_empty() {
            continue;
        }
        if text == "}" {
            closed = true;
            break;
        }

        match &event {
            OnEventHeader::WallHit => {
                let rule = parse_reflect_call(text, line_no, consts)?;
                merge_trigger_rule(&mut val.triggers, rule, line_no)?;
            }
            OnEventHeader::Spawn => {
                let (target_tag, speed) = parse_homing_call(text, line_no, consts)?;
                merge_trigger_rule(
                    &mut val.triggers,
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
                    let emitter = resolve_emitter_ref(emitter_arg.trim(), line_no, consts, env)?;
                    val.bursts.push((*at_local_t, emitter));
                } else if strip_call(text, "homing").is_some() {
                    let (target_tag, speed) = parse_homing_call(text, line_no, consts)?;
                    merge_trigger_rule(
                        &mut val.triggers,
                        TriggerRule::Homing {
                            at_local_t: *at_local_t,
                            target_tag,
                            speed,
                        },
                        line_no,
                    )?;
                } else {
                    apply_effect_call(&mut patch, text, line_no, consts)?;
                    patch_modified = true;
                }
            }
            OnEventHeader::SpellTime(at_spell_t) => {
                if let Some(emitter_arg) = strip_call(text, "burst") {
                    let emitter = resolve_emitter_ref(emitter_arg.trim(), line_no, consts, env)?;
                    val.spell_triggers.push(SpellTrigger::Burst {
                        at_spell_t: *at_spell_t,
                        emitter,
                        line: line_no,
                    });
                } else if strip_call(text, "homing").is_some() {
                    let (target_tag, speed) = parse_homing_call(text, line_no, consts)?;
                    merge_spell_trigger(
                        &mut val.spell_triggers,
                        SpellTrigger::Homing {
                            at_spell_t: *at_spell_t,
                            target_tag,
                            speed,
                            line: line_no,
                        },
                        line_no,
                    )?;
                } else {
                    apply_effect_call(&mut patch, text, line_no, consts)?;
                    patch_modified = true;
                }
            }
            OnEventHeader::Proximity(..) => {
                apply_effect_call(&mut patch, text, line_no, consts)?;
                patch_modified = true;
            }
        }
    }

    if !closed {
        return Err(DslError::Parse {
            line: header_line,
            message: "unclosed 'on <event> { ... }' block".to_owned(),
        });
    }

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

    Ok((val, idx))
}

fn parse_on_header(
    header: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<OnEventHeader, DslError> {
    let body_head = header
        .strip_prefix("on ")
        .and_then(|s| s.strip_suffix('{'))
        .map(str::trim)
        .ok_or_else(|| DslError::Parse {
            line,
            message: "expected 'on <spawn|wall_hit|time(t)|spell_time(t)|enter(...)|exit(...)> {'"
                .to_owned(),
        })?;

    if body_head == "spawn" {
        return Ok(OnEventHeader::Spawn);
    }
    if body_head == "wall_hit" {
        return Ok(OnEventHeader::WallHit);
    }
    if let Some(t_arg) = strip_call(body_head, "time") {
        let t = parse_f64(t_arg.trim(), line, consts)?;
        if !t.is_finite() || t <= 0.0 {
            return Err(DslError::Parse {
                line,
                message: "on time(dt) requires finite dt > 0".to_owned(),
            });
        }
        return Ok(OnEventHeader::LocalTime(t));
    }
    if let Some(t_arg) = strip_call(body_head, "spell_time") {
        let t = parse_f64(t_arg.trim(), line, consts)?;
        if !t.is_finite() || t <= 0.0 {
            return Err(DslError::Parse {
                line,
                message: "on spell_time(t) requires finite t > 0".to_owned(),
            });
        }
        return Ok(OnEventHeader::SpellTime(t));
    }
    if let Some(a) = strip_call(body_head, "enter") {
        let (filter, radius) = parse_proximity_args(a, line, consts)?;
        return Ok(OnEventHeader::Proximity(ProximityKind::Enter, filter, radius));
    }
    if let Some(a) = strip_call(body_head, "exit") {
        let (filter, radius) = parse_proximity_args(a, line, consts)?;
        return Ok(OnEventHeader::Proximity(ProximityKind::Exit, filter, radius));
    }

    Err(DslError::Parse {
        line,
        message: format!(
            "unknown trigger event '{body_head}' (expected 'spawn', 'wall_hit', 'time(dt)', 'spell_time(t)', 'enter(...)', or 'exit(...)')"
        ),
    })
}

fn parse_proximity_args(
    args: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<(TagFilter, f64), DslError> {
    let (filter_raw, radius_raw) = args.rsplit_once(',').ok_or_else(|| DslError::Parse {
        line,
        message: "proximity sensor expects '(<tag_filter>, <radius>)'".to_owned(),
    })?;
    let filter = parse_tag_filter(filter_raw.trim(), line, consts)?;
    let radius = parse_f64(radius_raw.trim(), line, consts)?;
    if !radius.is_finite() || radius <= 0.0 {
        return Err(DslError::Parse {
            line,
            message: "proximity sensor radius must be finite and > 0".to_owned(),
        });
    }
    Ok((filter, radius))
}

fn parse_tag_filter(expr: &str, line_no: usize, consts: &ConstEnv) -> Result<TagFilter, DslError> {
    let mut include = Vec::new();
    let mut exclude = Vec::new();
    for raw in expr.split('&') {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        let (is_neg, raw_name) = if let Some(rest) = token.strip_prefix('!') {
            (true, rest.trim())
        } else if let Some(inner) = strip_call(token, "not") {
            (true, inner.trim())
        } else {
            (false, token)
        };
        let resolved = resolve_symbol_ident(raw_name, consts);
        if resolved.is_empty()
            || !resolved
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(DslError::Parse {
                line: line_no,
                message: format!("invalid tag identifier '{resolved}' in sensor filter"),
            });
        }
        if is_neg {
            exclude.push(resolved);
        } else {
            include.push(resolved);
        }
    }
    if include.is_empty() && exclude.is_empty() {
        return Err(DslError::Parse {
            line: line_no,
            message: "sensor tag filter cannot be empty".to_owned(),
        });
    }
    Ok(TagFilter { include, exclude })
}

fn resolve_symbol_ident(raw: &str, consts: &ConstEnv) -> String {
    match consts.get(raw) {
        Some(ConstVal::Symbol(sym)) => sym.clone(),
        _ => raw.to_owned(),
    }
}

fn parse_reflect_call(
    text: &str,
    line_no: usize,
    consts: &ConstEnv,
) -> Result<TriggerRule, DslError> {
    let args = strip_call(text, "reflect").ok_or_else(|| DslError::Parse {
        line: line_no,
        message: format!("expected 'reflect([restitution [, max_bounces]])' inside 'on wall_hit', got '{text}'"),
    })?;
    let mut restitution = 1.0_f64;
    let mut max_bounces = 3_u32;
    if !args.trim().is_empty() {
        for (i, part) in split_top_level(args, ',').into_iter().enumerate() {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            if let Some((k, v)) = part.split_once(':') {
                match k.trim() {
                    "restitution" => restitution = parse_f64(v.trim(), line_no, consts)?,
                    "max_bounces" => max_bounces = parse_u32(v.trim(), line_no, consts)?,
                    other => {
                        return Err(DslError::Parse {
                            line: line_no,
                            message: format!("unknown reflect(...) parameter '{other}'"),
                        });
                    }
                }
            } else if i == 0 {
                restitution = parse_f64(part, line_no, consts)?;
            } else if i == 1 {
                max_bounces = parse_u32(part, line_no, consts)?;
            } else {
                return Err(DslError::Parse {
                    line: line_no,
                    message: "reflect(...) expects at most 2 arguments (restitution, max_bounces)"
                        .to_owned(),
                });
            }
        }
    }
    if !restitution.is_finite() || restitution < 0.0 || max_bounces == 0 {
        return Err(DslError::Parse {
            line: line_no,
            message: "reflect(...) requires restitution >= 0 and max_bounces >= 1".to_owned(),
        });
    }
    Ok(TriggerRule::WallReflect {
        restitution,
        max_bounces,
    })
}

fn parse_homing_call(
    text: &str,
    line_no: usize,
    consts: &ConstEnv,
) -> Result<(String, f64), DslError> {
    let args = strip_call(text, "homing").ok_or_else(|| DslError::Parse {
        line: line_no,
        message: format!("expected 'homing(<target_tag>, <speed>)', got '{text}'"),
    })?;
    let parts = split_top_level(args, ',');
    if parts.len() != 2 {
        return Err(DslError::Parse {
            line: line_no,
            message: "homing(...) expects 2 arguments: 'homing(<target_tag>, <speed>)'".to_owned(),
        });
    }
    let raw_tag = parts[0]
        .trim()
        .strip_prefix("target:")
        .unwrap_or(parts[0])
        .trim();
    let target_tag = resolve_symbol_ident(raw_tag, consts);
    let speed_raw = parts[1]
        .trim()
        .strip_prefix("speed:")
        .unwrap_or(parts[1])
        .trim();
    let speed = parse_f64(speed_raw, line_no, consts)?;
    if target_tag.is_empty() || !speed.is_finite() || speed <= 0.0 {
        return Err(DslError::Parse {
            line: line_no,
            message: "homing(...) requires a non-empty target tag and speed > 0".to_owned(),
        });
    }
    Ok((target_tag, speed))
}

fn apply_effect_call(
    patch: &mut TriggerPatch,
    text: &str,
    line_no: usize,
    consts: &ConstEnv,
) -> Result<(), DslError> {
    if let Some(args) = strip_call(text, "stop") {
        if !args.trim().is_empty() {
            return Err(DslError::Parse {
                line: line_no,
                message: "stop() takes no arguments".to_owned(),
            });
        }
        patch.speed_scale = Some(0.0);
        patch.acceleration = Some(Vec3::ZERO);
        return Ok(());
    }
    if let Some(args) = strip_call(text, "kill") {
        if !args.trim().is_empty() {
            return Err(DslError::Parse {
                line: line_no,
                message: "kill() takes no arguments".to_owned(),
            });
        }
        patch.lifecycle = LifecycleAction::Kill;
        return Ok(());
    }
    if let Some(scope) = strip_call(text, "reset") {
        match scope.trim() {
            "" | "all" => {
                patch.appearance = AppearancePatch::RestoreBase;
                patch.speed_scale = Some(1.0);
            }
            "style" => {
                patch.appearance = AppearancePatch::RestoreBase;
            }
            "speed" => {
                patch.speed_scale = Some(1.0);
            }
            other => {
                return Err(DslError::Parse {
                    line: line_no,
                    message: format!(
                        "unknown reset(...) target '{other}' (expected 'all', 'style', or 'speed')"
                    ),
                });
            }
        }
        return Ok(());
    }
    if let Some(args) = strip_call(text, "speed") {
        let spd = parse_f64(args.trim(), line_no, consts)?;
        if !spd.is_finite() || spd < 0.0 {
            return Err(DslError::Parse {
                line: line_no,
                message: "speed(...) must be finite and >= 0".to_owned(),
            });
        }
        patch.set_speed = Some(spd);
        return Ok(());
    }
    if let Some(args) = strip_call(text, "speed_scale") {
        let factor = parse_f64(args.trim(), line_no, consts)?;
        if !factor.is_finite() || factor < 0.0 {
            return Err(DslError::Parse {
                line: line_no,
                message: "speed_scale(...) must be finite and >= 0".to_owned(),
            });
        }
        patch.speed_scale = Some(factor);
        return Ok(());
    }
    if let Some(args) = strip_call(text, "turn") {
        let (yaw_deg, pitch_deg) = parse_turn_args(args, line_no, consts)?;
        patch.turn_yaw_rad = Some(yaw_deg.to_radians());
        if pitch_deg != 0.0 {
            patch.turn_pitch_rad = Some(pitch_deg.to_radians());
        }
        return Ok(());
    }
    if let Some(args) = strip_call(text, "accel") {
        let trimmed = args.trim();
        let parts = split_top_level(trimmed, ',');
        let acc = if parts.len() == 3 {
            Vec3::new(
                parse_f64(parts[0].trim(), line_no, consts)?,
                parse_f64(parts[1].trim(), line_no, consts)?,
                parse_f64(parts[2].trim(), line_no, consts)?,
            )
        } else {
            parse_vec3(trimmed, line_no, consts)?
        };
        patch.acceleration = Some(acc);
        return Ok(());
    }
    if let Some(args) = strip_call(text, "omega") {
        let deg = parse_f64(args.trim(), line_no, consts)?;
        if !deg.is_finite() {
            return Err(DslError::Parse {
                line: line_no,
                message: "omega(...) must be finite (degrees/sec)".to_owned(),
            });
        }
        patch.angular_velocity_rad = Some(deg.to_radians());
        return Ok(());
    }
    if let Some(args) = strip_call(text, "omega_scale") {
        let factor = parse_f64(args.trim(), line_no, consts)?;
        if !factor.is_finite() {
            return Err(DslError::Parse {
                line: line_no,
                message: "omega_scale(...) must be finite".to_owned(),
            });
        }
        patch.angular_scale = Some(factor);
        return Ok(());
    }
    if let Some(args) = strip_call(text, "color") {
        let (rgba, cycle) = parse_color_or_cycle(args.trim(), line_no, consts)?;
        patch.appearance = match cycle {
            Some(c) => AppearancePatch::SetCycle(c),
            None => AppearancePatch::SetColor(rgba),
        };
        return Ok(());
    }
    if let Some(args) = strip_call(text, "emissive") {
        patch.emissive = Some(parse_f32(args.trim(), line_no, consts)?);
        return Ok(());
    }
    if let Some(args) = strip_call(text, "scale") {
        let s = parse_f32(args.trim(), line_no, consts)?;
        if !s.is_finite() || s <= 0.0 {
            return Err(DslError::Parse {
                line: line_no,
                message: "scale(...) must be finite and > 0".to_owned(),
            });
        }
        patch.scale = Some(s);
        return Ok(());
    }
    if let Some(args) = strip_call(text, "scale_rate") {
        let r = parse_f32(args.trim(), line_no, consts)?;
        if !r.is_finite() {
            return Err(DslError::Parse {
                line: line_no,
                message: "scale_rate(...) must be finite".to_owned(),
            });
        }
        patch.scale_rate = Some(r);
        return Ok(());
    }

    Err(DslError::Parse {
        line: line_no,
        message: format!(
            "unknown trigger effect '{text}' (expected effect function call like stop(), speed(...), speed_scale(...), turn(...), accel(...), omega(...), omega_scale(...), color(...), emissive(...), scale(...), scale_rate(...), homing(...), burst(...), reset(), or kill())"
        ),
    })
}

fn parse_turn_args(
    args: &str,
    line_no: usize,
    consts: &ConstEnv,
) -> Result<(f64, f64), DslError> {
    let parts = split_top_level(args, ',');
    if parts.is_empty() || parts.len() > 2 || args.trim().is_empty() {
        return Err(DslError::Parse {
            line: line_no,
            message: format!(
                "turn(...) expects 'turn(yaw_deg[, pitch_deg])' or 'turn(yaw: d, pitch: d)', found '{args}'"
            ),
        });
    }
    let mut yaw = 0.0;
    let mut pitch = 0.0;
    for (idx, raw) in parts.iter().enumerate() {
        let arg = raw.trim();
        if let Some((k, v)) = arg.split_once(':') {
            match k.trim() {
                "yaw" => yaw = parse_f64(v.trim(), line_no, consts)?,
                "pitch" => pitch = parse_f64(v.trim(), line_no, consts)?,
                other => {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: format!("unknown turn(...) argument '{other}'"),
                    });
                }
            }
        } else if idx == 0 {
            yaw = parse_f64(arg, line_no, consts)?;
        } else {
            pitch = parse_f64(arg, line_no, consts)?;
        }
    }
    Ok((yaw, pitch))
}

fn validate_ident(name: &str, kind: &str, line: usize) -> Result<(), DslError> {
    if name.is_empty()
        || !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(DslError::Parse {
            line,
            message: format!("invalid {kind} identifier '{name}'"),
        });
    }
    Ok(())
}
