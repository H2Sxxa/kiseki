//! Line-structured parser and compile-time evaluator for `.dmk` v0.2 modules.

pub(crate) mod behavior;
mod const_expr;
mod expr;
mod pattern;
mod shot;

use std::collections::HashMap;

use kiseki_ir::{BindingKind, ColorCycle, PoseMode, Vec3};

use crate::ast::{BindingDecl, DmkModule, EmitterDecl, ShotDecl};
use crate::error::DslError;
use crate::parser::behavior::{
    BehaviorTemplate, BehaviorVal, apply_behavior_to_shot, instantiate_behavior, merge_behaviors,
    parse_behavior_template, parse_inline_behavior,
};
use crate::parser::const_expr::{ConstEnv, ConstVal, eval_f64_expr};
use crate::parser::pattern::{
    EmitterTemplate, instantiate_emitter_call, parse_emitter_block, parse_main_block,
    try_parse_emitter_template,
};
use crate::parser::shot::{
    ShotTemplate, instantiate_shot_call, parse_cycle_ctor, parse_shot_block,
    try_parse_shot_template,
};

/// Single template parameter definition with optional default value expression.
#[derive(Clone, Debug)]
pub(crate) struct ParamDef {
    pub(crate) name: String,
    pub(crate) default_expr: Option<String>,
}

/// Mutable compile-time evaluation environment shared across `shot`, `behavior`, `emitter`, and `main`.
pub(crate) struct EvalEnv<'a> {
    pub(crate) lines: &'a [(usize, &'a str)],
    pub(crate) shots: &'a mut Vec<ShotDecl>,
    pub(crate) emitters: &'a mut Vec<EmitterDecl>,
    pub(crate) shot_templates: &'a HashMap<String, ShotTemplate>,
    pub(crate) behavior_templates: &'a HashMap<String, BehaviorTemplate>,
    pub(crate) emitter_templates: &'a HashMap<String, EmitterTemplate>,
}

/// Parses a `.dmk` v0.2 source string into a [`DmkModule`] AST.
pub fn parse_dmk(source: &str) -> Result<DmkModule, DslError> {
    parse_dmk_with_params(source, &HashMap::new())
}

/// Parses a `.dmk` v0.2 source string into a [`DmkModule`] AST with optional runtime overrides
/// for `main(...)` parameters.
pub fn parse_dmk_with_params(
    source: &str,
    param_overrides: &HashMap<String, f64>,
) -> Result<DmkModule, DslError> {
    let logical = collect_logical_lines(source);
    let lines: Vec<(usize, &str)> = logical.iter().map(|(ln, s)| (*ln, s.as_str())).collect();

    let mut idx = 0;
    let mut consts = ConstEnv::new();
    let mut bindings = Vec::new();
    let mut required_tags = Vec::new();
    let mut shots = Vec::new();
    let mut emitters = Vec::new();
    let mut shot_templates: HashMap<String, ShotTemplate> = HashMap::new();
    let mut behavior_templates: HashMap<String, BehaviorTemplate> = HashMap::new();
    let mut emitter_templates: HashMap<String, EmitterTemplate> = HashMap::new();
    let mut main_decl = None;
    let mut pending_pose: Option<(usize, PoseMode)> = None;

    while idx < lines.len() {
        let (line_no, text) = lines[idx];
        if text.is_empty() {
            idx += 1;
            continue;
        }

        if let Some(pose_args) = strip_call(text, "@pose") {
            if pending_pose.is_some() {
                return Err(DslError::Parse {
                    line: line_no,
                    message: "duplicate '@pose(...)' annotation before 'main'".to_owned(),
                });
            }
            let pose = match pose_args.trim() {
                "look" => PoseMode::Look,
                "horizontal" => PoseMode::Horizontal,
                "world" => PoseMode::World,
                other => {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: format!(
                            "unknown pose mode '{other}' in @pose(...) (expected 'look', 'horizontal', or 'world')"
                        ),
                    });
                }
            };
            pending_pose = Some((line_no, pose));
            idx += 1;
            continue;
        }

        if let Some((ann_line, _)) = pending_pose
            && !(text == "main {" || text.starts_with("main(") || text.starts_with("main "))
        {
            return Err(DslError::Parse {
                line: ann_line,
                message: "'@pose(...)' annotation must immediately precede 'main'".to_owned(),
            });
        }

        if text == "extern {" || text.starts_with("extern ") {
            let (parsed_bindings, parsed_tags, next_idx) = parse_extern_block(&lines, idx)?;
            bindings.extend(parsed_bindings);
            required_tags.extend(parsed_tags);
            idx = next_idx;
        } else if text.starts_with("import ") {
            return Err(DslError::Parse {
                line: line_no,
                message: "'import <asset|anchor|tag|param>' was removed in v0.2; use 'extern { asset { ... } anchor { ... } tag { ... } }' and 'main(param = default)'"
                    .to_owned(),
            });
        } else if let Some(rest) = text.strip_prefix("let ") {
            let mut env = EvalEnv {
                lines: &lines,
                shots: &mut shots,
                emitters: &mut emitters,
                shot_templates: &shot_templates,
                behavior_templates: &behavior_templates,
                emitter_templates: &emitter_templates,
            };
            parse_top_let_decl(rest.trim(), line_no, &mut consts, &mut env)?;
            idx += 1;
        } else if text.starts_with("shot ") {
            if let Some((tmpl, next_idx)) = try_parse_shot_template(&lines, idx)? {
                if shot_templates.contains_key(&tmpl.name) {
                    return Err(DslError::DuplicateShot {
                        name: tmpl.name,
                        line: line_no,
                    });
                }
                shot_templates.insert(tmpl.name.clone(), tmpl);
                idx = next_idx;
            } else {
                let mut env = EvalEnv {
                    lines: &lines,
                    shots: &mut shots,
                    emitters: &mut emitters,
                    shot_templates: &shot_templates,
                    behavior_templates: &behavior_templates,
                    emitter_templates: &emitter_templates,
                };
                let (parsed, next_idx) =
                    parse_shot_block(&lines, idx, None, &consts, &mut env)?;
                shots.push(parsed);
                idx = next_idx;
            }
        } else if text.starts_with("behavior ") {
            let (tmpl, next_idx) = parse_behavior_template(&lines, idx)?;
            if behavior_templates.contains_key(&tmpl.name) {
                return Err(DslError::DuplicateBehavior {
                    name: tmpl.name,
                    line: line_no,
                });
            }
            behavior_templates.insert(tmpl.name.clone(), tmpl);
            idx = next_idx;
        } else if text.starts_with("emitter ") {
            if let Some((tmpl, next_idx)) = try_parse_emitter_template(&lines, idx)? {
                if emitter_templates.contains_key(&tmpl.name) {
                    return Err(DslError::DuplicateEmitter {
                        name: tmpl.name,
                        line: line_no,
                    });
                }
                emitter_templates.insert(tmpl.name.clone(), tmpl);
                idx = next_idx;
            } else {
                let mut env = EvalEnv {
                    lines: &lines,
                    shots: &mut shots,
                    emitters: &mut emitters,
                    shot_templates: &shot_templates,
                    behavior_templates: &behavior_templates,
                    emitter_templates: &emitter_templates,
                };
                let (parsed, next_idx) =
                    parse_emitter_block(&lines, idx, None, &consts, &mut env)?;
                emitters.push(parsed);
                idx = next_idx;
            }
        } else if text == "main {" || text.starts_with("main(") || text.starts_with("main ") {
            if main_decl.is_some() {
                return Err(DslError::DuplicateMain { line: line_no });
            }
            let pose = pending_pose.take().map_or(PoseMode::Look, |(_, p)| p);
            let mut env = EvalEnv {
                lines: &lines,
                shots: &mut shots,
                emitters: &mut emitters,
                shot_templates: &shot_templates,
                behavior_templates: &behavior_templates,
                emitter_templates: &emitter_templates,
            };
            let (parsed_main, param_bindings, next_idx) =
                parse_main_block(&lines, idx, pose, &consts, param_overrides, &mut env)?;
            bindings.extend(param_bindings);
            main_decl = Some(parsed_main);
            idx = next_idx;
        } else if text.starts_with("pattern ") {
            return Err(DslError::Parse {
                line: line_no,
                message: "'pattern <name> { ... }' was removed in v0.2; use '@pose(...) main(...) { ... }'"
                    .to_owned(),
            });
        } else {
            return Err(DslError::Parse {
                line: line_no,
                message: format!("unexpected top-level declaration: '{text}'"),
            });
        }
    }

    if let Some((ann_line, _)) = pending_pose {
        return Err(DslError::Parse {
            line: ann_line,
            message: "dangling '@pose(...)' annotation without a following 'main' block".to_owned(),
        });
    }

    Ok(DmkModule {
        bindings,
        required_tags,
        shots,
        emitters,
        main: main_decl,
    })
}

/// Parses `extern { asset { ... } anchor { ... } material { ... } tag { ... } }`.
fn parse_extern_block(
    lines: &[(usize, &str)],
    start_idx: usize,
) -> Result<(Vec<BindingDecl>, Vec<String>, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    if header.trim() != "extern {" {
        return Err(DslError::Parse {
            line: header_line,
            message: format!("expected 'extern {{' block, found '{header}'"),
        });
    }

    let mut bindings = Vec::new();
    let mut tags = Vec::new();
    let mut idx = start_idx + 1;
    let mut closed = false;

    while idx < lines.len() {
        let (line_no, text) = lines[idx];
        if text.is_empty() {
            idx += 1;
            continue;
        }
        if text == "}" {
            closed = true;
            idx += 1;
            break;
        }
        let (kind_str, after_kind) = text
            .split_once(|c: char| c.is_whitespace() || c == '{')
            .ok_or_else(|| DslError::Parse {
                line: line_no,
                message: format!(
                    "expected 'asset {{ ... }}', 'anchor {{ ... }}', 'material {{ ... }}', or 'tag {{ ... }}' inside extern block, found '{text}'"
                ),
            })?;
        let after_brace_head = text[kind_str.len()..].trim();
        let (entries, next_idx) =
            collect_brace_csv_entries(lines, idx, line_no, kind_str, after_kind, after_brace_head)?;

        if entries.is_empty() {
            return Err(DslError::Parse {
                line: line_no,
                message: format!("empty '{kind_str}' section inside extern block"),
            });
        }

        if kind_str == "tag" {
            for (ln, entry) in entries {
                if entry.contains('=') || entry.split_whitespace().count() != 1 {
                    return Err(DslError::Parse {
                        line: ln,
                        message: format!("invalid tag name '{entry}' inside extern tag"),
                    });
                }
                tags.push(entry);
            }
        } else {
            let kind = match kind_str {
                "asset" => BindingKind::Asset,
                "anchor" => BindingKind::Anchor,
                "material" => BindingKind::Material,
                "param" | "parameter" => {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: "runtime parameters belong in 'main(name = default)', not in 'extern'"
                            .to_owned(),
                    });
                }
                other => {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: format!(
                            "unknown extern section '{other}' (expected 'asset', 'anchor', 'material', or 'tag')"
                        ),
                    });
                }
            };
            for (ln, entry) in entries {
                if entry.contains('=') || entry.split_whitespace().count() != 1 {
                    return Err(DslError::Parse {
                        line: ln,
                        message: format!("invalid extern {kind_str} symbol '{entry}'"),
                    });
                }
                bindings.push(BindingDecl {
                    line: ln,
                    kind,
                    symbol: entry,
                    required: true,
                    default_value: None,
                });
            }
        }
        idx = next_idx;
    }

    if !closed {
        return Err(DslError::Parse {
            line: header_line,
            message: "unclosed 'extern {' block".to_owned(),
        });
    }

    Ok((bindings, tags, idx))
}

fn collect_brace_csv_entries(
    lines: &[(usize, &str)],
    start_idx: usize,
    header_line: usize,
    kind_str: &str,
    _tail: &str,
    after_kind: &str,
) -> Result<(Vec<(usize, String)>, usize), DslError> {
    let mut entries = Vec::new();
    let mut next_idx = start_idx + 1;

    let Some(after_brace) = after_kind.strip_prefix('{') else {
        return Err(DslError::Parse {
            line: header_line,
            message: format!("expected '{kind_str} {{ ... }}' inside extern block"),
        });
    };

    if let Some(inner) = after_brace.strip_suffix('}') {
        push_csv_items(inner, header_line, &mut entries);
        return Ok((entries, next_idx));
    }

    push_csv_items(after_brace.trim(), header_line, &mut entries);
    let mut closed = false;
    while next_idx < lines.len() {
        let (ln, text) = lines[next_idx];
        next_idx += 1;
        if text.is_empty() {
            continue;
        }
        if let Some(before) = text.strip_suffix('}') {
            push_csv_items(before, ln, &mut entries);
            closed = true;
            break;
        }
        push_csv_items(text, ln, &mut entries);
    }
    if !closed {
        return Err(DslError::Parse {
            line: header_line,
            message: format!("unclosed '{kind_str} {{ ... }}' section inside extern block"),
        });
    }
    Ok((entries, next_idx))
}

fn push_csv_items(slice: &str, line_no: usize, out: &mut Vec<(usize, String)>) {
    for item in slice.split(',') {
        let t = item.trim();
        if !t.is_empty() {
            out.push((line_no, t.to_string()));
        }
    }
}

/// Parses a comma-separated parameter list `p1, p2 = default_expr, ...`.
pub(crate) fn parse_param_list(params_str: &str, line: usize) -> Result<Vec<ParamDef>, DslError> {
    let mut params = Vec::new();
    for raw in split_top_level(params_str, ',') {
        let item = raw.trim();
        if item.is_empty() {
            continue;
        }
        let (name_raw, default_expr) = match split_top_level_eq(item) {
            Some((n, d)) => (n.trim(), Some(d.trim().to_owned())),
            None => (item, None),
        };
        if name_raw.is_empty()
            || !name_raw.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            || !name_raw.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err(DslError::Parse {
                line,
                message: format!("invalid parameter name '{name_raw}'"),
            });
        }
        if params.iter().any(|p: &ParamDef| p.name == name_raw) {
            return Err(DslError::Parse {
                line,
                message: format!("duplicate parameter '{name_raw}'"),
            });
        }
        params.push(ParamDef {
            name: name_raw.to_owned(),
            default_expr,
        });
    }
    Ok(params)
}

fn split_top_level_eq(input: &str) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    for (idx, ch) in input.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            '=' if depth == 0 => return Some((&input[..idx], &input[idx + 1..])),
            _ => {}
        }
    }
    None
}

/// Binds positional, named, and default arguments for any `shot`, `behavior`, or `emitter` template.
pub(crate) fn bind_template_args(
    tmpl_name: &str,
    kind: &str,
    params: &[ParamDef],
    args_str: &str,
    line_no: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<ConstEnv, DslError> {
    let mut local_consts = consts.clone();
    let mut bound = vec![false; params.len()];

    let raw_args: Vec<&str> = split_top_level(args_str, ',')
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();

    if raw_args.len() > params.len() {
        return Err(DslError::Parse {
            line: line_no,
            message: format!(
                "{kind} template '{tmpl_name}' accepts at most {} argument(s), found {}",
                params.len(),
                raw_args.len()
            ),
        });
    }

    let mut seen_named = false;
    for (idx, arg) in raw_args.iter().enumerate() {
        let (param_idx, val_expr) = if let Some((k, v)) = split_top_level_colon(arg) {
            seen_named = true;
            let key = k.trim();
            let pos = params
                .iter()
                .position(|p| p.name == key)
                .ok_or_else(|| DslError::Parse {
                    line: line_no,
                    message: format!("unknown parameter '{key}' for {kind} template '{tmpl_name}'"),
                })?;
            (pos, v.trim())
        } else {
            if seen_named {
                return Err(DslError::Parse {
                    line: line_no,
                    message: format!(
                        "positional argument '{arg}' cannot follow named arguments in {kind} '{tmpl_name}'"
                    ),
                });
            }
            (idx, *arg)
        };
        if bound[param_idx] {
            return Err(DslError::Parse {
                line: line_no,
                message: format!(
                    "duplicate argument for parameter '{}' in {kind} template '{tmpl_name}'",
                    params[param_idx].name
                ),
            });
        }
        bound[param_idx] = true;
        let val = eval_any_val(val_expr, consts, env, line_no)?;
        local_consts.insert(params[param_idx].name.clone(), val);
    }

    for (idx, param) in params.iter().enumerate() {
        if !bound[idx] {
            let Some(ref default_expr) = param.default_expr else {
                return Err(DslError::Parse {
                    line: line_no,
                    message: format!(
                        "missing required argument '{}' for {kind} template '{tmpl_name}'",
                        param.name
                    ),
                });
            };
            let val = eval_any_val(default_expr, &local_consts, env, line_no)?;
            local_consts.insert(param.name.clone(), val);
        }
    }

    Ok(local_consts)
}

fn split_top_level_colon(input: &str) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    for (idx, ch) in input.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ':' if depth == 0 => {
                let lhs = input[..idx].trim();
                if !lhs.is_empty()
                    && lhs.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                    && lhs.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    return Some((lhs, &input[idx + 1..]));
                }
                return None;
            }
            _ => {}
        }
    }
    None
}

/// Evaluates any compile-time expression: `Shot`, `Behavior`, `Emitter`, `Color`, `Vec3`, `Scalar`, or `Symbol`.
pub(crate) fn eval_any_val(
    expr: &str,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
    line_no: usize,
) -> Result<ConstVal, DslError> {
    let trimmed = expr.trim();

    if let Some(existing) = consts.get(trimmed) {
        return Ok(existing.clone());
    }

    // 1. Shot with Behavior composition (`s with b1 + b2`)
    if split_top_level_word(trimmed, "with").len() > 1 {
        let name = resolve_shot_expr(trimmed, line_no, consts, env)?;
        return Ok(ConstVal::Shot(name));
    }

    // 2. Behavior sum (`b1 + b2`) or single behavior call/reference
    if let Some(bval) = try_eval_behavior_expr(trimmed, consts, env, line_no)? {
        return Ok(ConstVal::Behavior(bval));
    }

    // 3. Shot call or declared shot reference
    if let Some((call_name, call_args)) = split_call_expr(trimmed) {
        if env.shot_templates.contains_key(call_name) {
            let name = instantiate_shot_call(call_name, call_args, line_no, consts, env)?;
            return Ok(ConstVal::Shot(name));
        }
        if env.emitter_templates.contains_key(call_name) {
            let name = instantiate_emitter_call(call_name, call_args, line_no, consts, env)?;
            return Ok(ConstVal::Emitter(name));
        }
    }
    if env.shots.iter().any(|s| s.name == trimmed) {
        return Ok(ConstVal::Shot(trimmed.to_owned()));
    }
    if env.emitters.iter().any(|e| e.name == trimmed) {
        return Ok(ConstVal::Emitter(trimmed.to_owned()));
    }

    // 4. Color constructor
    if trimmed.starts_with("rgb(")
        || trimmed.starts_with("rgba(")
        || trimmed.starts_with("hsv(")
        || trimmed.starts_with("hsva(")
        || trimmed.starts_with("hex(")
    {
        return Ok(ConstVal::Color(parse_color(trimmed, line_no, consts)?));
    }

    // 5. 3D vector literal `(x, y, z)`
    if let Some(inner) = trimmed.strip_prefix('(').and_then(|s| s.strip_suffix(')'))
        && split_top_level(inner, ',').len() == 3
    {
        return Ok(ConstVal::Vec3(parse_vec3(trimmed, line_no, consts)?));
    }

    // 6. Scalar numeric expression
    if let Ok(scalar) = eval_f64_expr(trimmed, consts, line_no) {
        return Ok(ConstVal::Scalar(scalar));
    }

    // 7. Plain identifier fallback as opaque symbol (e.g. entity tag passed to behavior)
    if !trimmed.is_empty()
        && trimmed.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && trimmed.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Ok(ConstVal::Symbol(trimmed.to_owned()));
    }

    // Surface the numeric expression error for malformed expressions.
    eval_f64_expr(trimmed, consts, line_no).map(ConstVal::Scalar)
}

/// Resolves a shot expression (plain name, `let`-bound shot, `shot_tmpl(...)`, or `s with b1 + b2`).
pub(crate) fn resolve_shot_expr(
    expr: &str,
    line_no: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<String, DslError> {
    let trimmed = expr.trim();
    let with_parts = split_top_level_word(trimmed, "with");
    if with_parts.len() > 1 {
        let mut current_name = resolve_shot_atom(with_parts[0].trim(), line_no, consts, env)?;
        for beh_part in &with_parts[1..] {
            let beh_val = eval_behavior_expr(beh_part.trim(), consts, env, line_no)?;
            let base_shot = env
                .shots
                .iter()
                .find(|s| s.name == current_name)
                .cloned()
                .ok_or_else(|| DslError::UnknownShot {
                    name: current_name.clone(),
                    line: line_no,
                })?;
            let logical_base = strip_inst_prefix(&base_shot.name);
            let synthetic = format!("__inst_{logical_base}_{}", env.shots.len());
            let composed = apply_behavior_to_shot(&base_shot, &beh_val, synthetic.clone(), line_no)?;
            env.shots.push(composed);
            current_name = synthetic;
        }
        return Ok(current_name);
    }

    resolve_shot_atom(trimmed, line_no, consts, env)
}

fn resolve_shot_atom(
    expr: &str,
    line_no: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<String, DslError> {
    let trimmed = expr.trim();
    if let Some(ConstVal::Shot(name)) = consts.get(trimmed) {
        return Ok(name.clone());
    }
    if let Some((call_name, call_args)) = split_call_expr(trimmed) {
        return instantiate_shot_call(call_name, call_args, line_no, consts, env);
    }
    Ok(trimmed.to_owned())
}

/// Resolves an emitter reference (plain name, `let`-bound emitter, or `emitter_tmpl(...)`).
pub(crate) fn resolve_emitter_ref(
    expr: &str,
    line_no: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<String, DslError> {
    let trimmed = expr.trim();
    if let Some(ConstVal::Emitter(name)) = consts.get(trimmed) {
        return Ok(name.clone());
    }
    if let Some((call_name, call_args)) = split_call_expr(trimmed) {
        return instantiate_emitter_call(call_name, call_args, line_no, consts, env);
    }
    Ok(trimmed.to_owned())
}

/// Resolves the first argument of `emit(target, ...)`, which may be an emitter OR a shot expression.
pub(crate) fn resolve_emit_target(
    expr: &str,
    line_no: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<String, DslError> {
    let trimmed = expr.trim();
    if split_top_level_word(trimmed, "with").len() > 1 {
        return resolve_shot_expr(trimmed, line_no, consts, env);
    }
    if let Some(val) = consts.get(trimmed) {
        return match val {
            ConstVal::Emitter(name) | ConstVal::Shot(name) => Ok(name.clone()),
            _ => Err(DslError::Parse {
                line: line_no,
                message: format!("'{trimmed}' is not an emitter or shot and cannot be emitted"),
            }),
        };
    }
    if let Some((call_name, call_args)) = split_call_expr(trimmed) {
        if env.emitter_templates.contains_key(call_name) {
            return instantiate_emitter_call(call_name, call_args, line_no, consts, env);
        }
        if env.shot_templates.contains_key(call_name) {
            return instantiate_shot_call(call_name, call_args, line_no, consts, env);
        }
        return Err(DslError::UnknownEmitter {
            name: call_name.to_owned(),
            line: line_no,
        });
    }
    Ok(trimmed.to_owned())
}

fn try_eval_behavior_expr(
    expr: &str,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
    line_no: usize,
) -> Result<Option<BehaviorVal>, DslError> {
    let parts = split_top_level(expr, '+');
    if !is_behavior_atom(parts[0].trim(), consts, env) {
        return Ok(None);
    }
    let mut acc = eval_behavior_atom(parts[0].trim(), consts, env, line_no)?;
    for part in &parts[1..] {
        let rhs = eval_behavior_atom(part.trim(), consts, env, line_no)?;
        acc = merge_behaviors(acc, rhs, line_no)?;
    }
    Ok(Some(acc))
}

fn eval_behavior_expr(
    expr: &str,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
    line_no: usize,
) -> Result<BehaviorVal, DslError> {
    let parts = split_top_level(expr, '+');
    let mut acc = eval_behavior_atom(parts[0].trim(), consts, env, line_no)?;
    for part in &parts[1..] {
        let rhs = eval_behavior_atom(part.trim(), consts, env, line_no)?;
        acc = merge_behaviors(acc, rhs, line_no)?;
    }
    Ok(acc)
}

fn is_behavior_atom(atom: &str, consts: &ConstEnv, env: &EvalEnv<'_>) -> bool {
    let trimmed = atom.trim();
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        return true;
    }
    if matches!(consts.get(trimmed), Some(ConstVal::Behavior(_))) {
        return true;
    }
    if let Some((name, _)) = split_call_expr(trimmed) {
        return env.behavior_templates.contains_key(name);
    }
    env.behavior_templates.contains_key(trimmed)
}

fn eval_behavior_atom(
    atom: &str,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
    line_no: usize,
) -> Result<BehaviorVal, DslError> {
    let trimmed = atom.trim();
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        return parse_inline_behavior(trimmed, line_no, consts, env);
    }
    if let Some(ConstVal::Behavior(val)) = consts.get(trimmed) {
        return Ok(val.clone());
    }
    if let Some((name, args)) = split_call_expr(trimmed) {
        return instantiate_behavior(name, Some(args), line_no, consts, env);
    }
    instantiate_behavior(trimmed, None, line_no, consts, env)
}

fn split_call_expr(expr: &str) -> Option<(&str, &str)> {
    let trimmed = expr.trim();
    let open = trimmed.find('(')?;
    if !trimmed.ends_with(')') {
        return None;
    }
    let name = trimmed[..open].trim();
    if name.is_empty()
        || !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    // Verify the opening '(' matches the final ')'.
    let mut depth = 0usize;
    for (i, ch) in trimmed[open..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    if open + i + 1 == trimmed.len() {
                        return Some((name, &trimmed[open + 1..trimmed.len() - 1]));
                    }
                    return None;
                }
            }
            _ => {}
        }
    }
    None
}

/// Splits `input` by a standalone keyword `word` (surrounded by ASCII whitespace) at depth 0.
pub(crate) fn split_top_level_word<'a>(input: &'a str, word: &str) -> Vec<&'a str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let bytes = input.as_bytes();
    let wlen = word.len();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            _ if depth == 0 && i + wlen <= bytes.len() && &input[i..i + wlen] == word => {
                let prev_ws = i > 0 && bytes[i - 1].is_ascii_whitespace();
                let next_ws = i + wlen < bytes.len() && bytes[i + wlen].is_ascii_whitespace();
                if prev_ws && next_ws {
                    parts.push(&input[start..i]);
                    start = i + wlen;
                    i += wlen;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(&input[start..]);
    parts
}

fn strip_inst_prefix(raw: &str) -> &str {
    if let Some(rest) = raw.strip_prefix("__inst_")
        && let Some((base, suffix)) = rest.rsplit_once('_')
        && !base.is_empty()
        && suffix.chars().all(|c| c.is_ascii_digit())
    {
        return base;
    }
    raw
}

pub(crate) fn parse_local_let_decl(
    rest: &str,
    line_no: usize,
    consts: &mut ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<(), DslError> {
    let (name_raw, expr_raw) = rest.split_once('=').ok_or_else(|| DslError::Parse {
        line: line_no,
        message: format!("expected 'let <name> = <expr>', found 'let {rest}'"),
    })?;
    let name = name_raw.trim();
    if name.is_empty()
        || !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(DslError::Parse {
            line: line_no,
            message: format!("invalid local constant identifier '{name}'"),
        });
    }
    let val = eval_any_val(expr_raw.trim(), consts, env, line_no)?;
    consts.insert(name.to_owned(), val);
    Ok(())
}

fn parse_top_let_decl(
    rest: &str,
    line_no: usize,
    consts: &mut ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<(), DslError> {
    let (name_raw, expr_raw) = rest.split_once('=').ok_or_else(|| DslError::Parse {
        line: line_no,
        message: format!("expected 'let <name> = <expr>', found 'let {rest}'"),
    })?;
    let name = name_raw.trim();
    if name.is_empty()
        || !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(DslError::Parse {
            line: line_no,
            message: format!("invalid constant identifier '{name}'"),
        });
    }
    if consts.contains_key(name) {
        return Err(DslError::Parse {
            line: line_no,
            message: format!("duplicate constant '{name}'"),
        });
    }
    let val = eval_any_val(expr_raw.trim(), consts, env, line_no)?;
    consts.insert(name.to_owned(), val);
    Ok(())
}

pub(crate) fn strip_comment(line: &str) -> &str {
    match line.find("//") {
        Some(pos) => &line[..pos],
        None => line,
    }
}

/// Merges physical lines into logical statements whenever `(...)`, `[...]`, or inline
/// anonymous behavior `{ ... }` blocks span multiple lines.
fn collect_logical_lines(source: &str) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = Vec::new();
    let mut buf = String::new();
    let mut start_line = 0usize;
    let mut paren_depth: usize = 0;
    let mut bracket_depth: usize = 0;
    let mut inline_brace_depth: usize = 0;

    for (idx, raw) in source.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = strip_comment(raw).trim();
        if trimmed.is_empty() {
            if paren_depth == 0
                && bracket_depth == 0
                && inline_brace_depth == 0
                && !buf.is_empty()
            {
                push_logical_statement(&mut out, start_line, std::mem::take(&mut buf));
            }
            continue;
        }
        let starting_inline_brace = inline_brace_depth == 0 && starts_inline_behavior_brace(trimmed);
        if buf.is_empty() {
            start_line = line_no;
            buf.push_str(trimmed);
        } else if inline_brace_depth > 0 {
            buf.push('\n');
            buf.push_str(trimmed);
        } else {
            buf.push(' ');
            buf.push_str(trimmed);
        }
        let track_braces = inline_brace_depth > 0 || starting_inline_brace || paren_depth > 0;
        for ch in trimmed.chars() {
            match ch {
                '(' => paren_depth += 1,
                ')' => paren_depth = paren_depth.saturating_sub(1),
                '[' => bracket_depth += 1,
                ']' => bracket_depth = bracket_depth.saturating_sub(1),
                '{' if track_braces => inline_brace_depth += 1,
                '}' if track_braces => inline_brace_depth = inline_brace_depth.saturating_sub(1),
                _ => {}
            }
        }
        if paren_depth == 0 && bracket_depth == 0 && inline_brace_depth == 0 {
            push_logical_statement(&mut out, start_line, std::mem::take(&mut buf));
        }
    }
    if !buf.is_empty() {
        push_logical_statement(&mut out, start_line, buf);
    }
    out
}

fn starts_inline_behavior_brace(line: &str) -> bool {
    if !line.contains('{') {
        return false;
    }
    // Block headers (`shot`, `behavior`, `emitter`, `main`, `phase`, `for`, `on`, `extern`,
    // and `extern` sections `asset`/`anchor`/`material`/`tag`) are structural blocks, not inline behaviors.
    let is_structural = line.starts_with("shot ")
        || line.starts_with("behavior ")
        || line.starts_with("emitter ")
        || line == "main {"
        || line.starts_with("main(")
        || line.starts_with("phase ")
        || line.starts_with("for ")
        || line.starts_with("on ")
        || line == "extern {"
        || line.starts_with("asset ")
        || line.starts_with("asset{")
        || line.starts_with("anchor ")
        || line.starts_with("anchor{")
        || line.starts_with("material ")
        || line.starts_with("material{")
        || line.starts_with("tag ")
        || line.starts_with("tag{");
    !is_structural && (line.contains(" with {") || line.contains("= {") || line.contains("+ {"))
}

/// Splits single-line `{ ... }` blocks (e.g. `on wall_hit { reflect(0.92, 3) }` or
/// `shot a : b { color: rgb(...) }`) into standard multi-line logical statements,
/// leaving single-line `asset/anchor/material/tag { ... }` sections and inline anonymous
/// behaviors (`with { ... }`, `= { ... }`, `+ { ... }`) intact.
fn push_logical_statement(out: &mut Vec<(usize, String)>, line_no: usize, stmt: String) {
    let is_extern_section = stmt.starts_with("asset ")
        || stmt.starts_with("asset{")
        || stmt.starts_with("anchor ")
        || stmt.starts_with("anchor{")
        || stmt.starts_with("material ")
        || stmt.starts_with("material{")
        || stmt.starts_with("tag ")
        || stmt.starts_with("tag{");
    let is_inline_beh = starts_inline_behavior_brace(&stmt) || stmt.contains('\n');
    if !is_extern_section && !is_inline_beh && stmt.ends_with('}') {
        let mut in_quotes = false;
        let mut open_idx = None;
        for (i, ch) in stmt.char_indices() {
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
            let head = stmt[..=open].trim();
            let inner = stmt[open + 1..stmt.len() - 1].trim();
            if !head.is_empty() {
                out.push((line_no, head.to_owned()));
                if !inner.is_empty() {
                    out.push((line_no, inner.to_owned()));
                }
                out.push((line_no, "}".to_owned()));
                return;
            }
        }
    }
    out.push((line_no, stmt));
}

pub(crate) fn parse_named_block_header<'a>(
    header: &'a str,
    keyword: &str,
    line: usize,
) -> Result<&'a str, DslError> {
    let prefix = format!("{keyword} ");
    let rest = header
        .strip_prefix(&prefix)
        .and_then(|s| s.strip_suffix('{'))
        .map(str::trim)
        .ok_or_else(|| DslError::Parse {
            line,
            message: format!("expected '{keyword} <name> {{'"),
        })?;
    if rest.is_empty() || rest.contains(char::is_whitespace) {
        return Err(DslError::Parse {
            line,
            message: format!("invalid {keyword} identifier '{rest}'"),
        });
    }
    Ok(rest)
}

pub(crate) fn strip_call<'a>(expr: &'a str, name: &str) -> Option<&'a str> {
    let rest = expr.strip_prefix(name)?.trim_start();
    rest.strip_prefix('(')?.strip_suffix(')')
}

/// Splits `input` by `delim` only at parenthesis/bracket/brace depth 0.
pub(crate) fn split_top_level(input: &str, delim: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in input.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            c if c == delim && depth == 0 => {
                parts.push(&input[start..idx]);
                start = idx + ch.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(&input[start..]);
    parts
}

/// Parses a 3D vector `(x, y, z)` (outer parentheses optional) or a `let` vector constant.
pub(crate) fn parse_vec3(
    text: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<Vec3, DslError> {
    let trimmed = text.trim();
    if let Some(val) = consts.get(trimmed) {
        return match val {
            ConstVal::Vec3(v) => Ok(*v),
            _ => Err(DslError::Parse {
                line,
                message: format!("constant '{trimmed}' is not a 3D vector"),
            }),
        };
    }
    let inner = trimmed
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .unwrap_or(trimmed);
    let coords = split_top_level(inner, ',');
    if coords.len() != 3 {
        return Err(DslError::Parse {
            line,
            message: format!("expected 3 vector components '(x, y, z)', found '{text}'"),
        });
    }
    Ok(Vec3::new(
        parse_f64(coords[0].trim(), line, consts)?,
        parse_f64(coords[1].trim(), line, consts)?,
        parse_f64(coords[2].trim(), line, consts)?,
    ))
}

/// Parses either a static color constructor/constant or `cycle([c1, c2, ...], freq: <hz> [, mode: smooth|step])`.
pub(crate) fn parse_color_or_cycle(
    text: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<([f32; 4], Option<ColorCycle>), DslError> {
    let trimmed = text.trim();
    if let Some(inner) = strip_call(trimmed, "cycle") {
        let cycle = parse_cycle_ctor(inner, line, consts)?;
        return Ok((cycle.colors[0], Some(cycle)));
    }
    Ok((parse_color(trimmed, line, consts)?, None))
}

/// Parses an explicit color constructor (`rgb`, `rgba`, `hsv`, `hsva`, `hex`) or `let` color constant.
pub(crate) fn parse_color(
    text: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<[f32; 4], DslError> {
    let trimmed = text.trim();
    if let Some(val) = consts.get(trimmed) {
        return match val {
            ConstVal::Color(rgba) => Ok(*rgba),
            _ => Err(DslError::Parse {
                line,
                message: format!("constant '{trimmed}' is not a color"),
            }),
        };
    }
    if let Some(inner) = strip_call(trimmed, "rgb") {
        let comps = split_top_level(inner, ',');
        if comps.len() != 3 {
            return Err(DslError::Parse {
                line,
                message: format!("rgb(...) requires 3 u8 channels (r, g, b), found '{trimmed}'"),
            });
        }
        return Ok([
            parse_u8_channel(comps[0].trim(), line, consts)?,
            parse_u8_channel(comps[1].trim(), line, consts)?,
            parse_u8_channel(comps[2].trim(), line, consts)?,
            1.0,
        ]);
    }
    if let Some(inner) = strip_call(trimmed, "rgba") {
        let comps = split_top_level(inner, ',');
        if comps.len() != 4 {
            return Err(DslError::Parse {
                line,
                message: format!(
                    "rgba(...) requires 3 u8 RGB channels + alpha (r, g, b, a), found '{trimmed}'"
                ),
            });
        }
        let a = parse_f32(comps[3].trim(), line, consts)?;
        if !(0.0..=1.0).contains(&a) {
            return Err(DslError::Parse {
                line,
                message: format!("rgba(...) alpha must be in 0.0..=1.0, found '{a}'"),
            });
        }
        return Ok([
            parse_u8_channel(comps[0].trim(), line, consts)?,
            parse_u8_channel(comps[1].trim(), line, consts)?,
            parse_u8_channel(comps[2].trim(), line, consts)?,
            a,
        ]);
    }
    if let Some(inner) = strip_call(trimmed, "hsv") {
        let comps = split_top_level(inner, ',');
        if comps.len() != 3 {
            return Err(DslError::Parse {
                line,
                message: format!(
                    "hsv(...) requires 3 arguments (h_deg, s, v), found '{trimmed}'"
                ),
            });
        }
        let h = parse_f64(comps[0].trim(), line, consts)?;
        let s = parse_unit_f32(comps[1].trim(), "hsv saturation", line, consts)?;
        let v = parse_unit_f32(comps[2].trim(), "hsv value", line, consts)?;
        let [r, g, b] = hsv_to_rgb(h, s, v);
        return Ok([r, g, b, 1.0]);
    }
    if let Some(inner) = strip_call(trimmed, "hsva") {
        let comps = split_top_level(inner, ',');
        if comps.len() != 4 {
            return Err(DslError::Parse {
                line,
                message: format!(
                    "hsva(...) requires 4 arguments (h_deg, s, v, a), found '{trimmed}'"
                ),
            });
        }
        let h = parse_f64(comps[0].trim(), line, consts)?;
        let s = parse_unit_f32(comps[1].trim(), "hsva saturation", line, consts)?;
        let v = parse_unit_f32(comps[2].trim(), "hsva value", line, consts)?;
        let a = parse_unit_f32(comps[3].trim(), "hsva alpha", line, consts)?;
        let [r, g, b] = hsv_to_rgb(h, s, v);
        return Ok([r, g, b, a]);
    }
    if let Some(inner) = strip_call(trimmed, "hex") {
        let raw = inner.trim().trim_matches('"');
        let Some(hex_digits) = raw.strip_prefix('#') else {
            return Err(DslError::Parse {
                line,
                message: format!(
                    "hex(...) expects '\"#RRGGBB\"' or '\"#RRGGBBAA\"', found '{trimmed}'"
                ),
            });
        };
        let bytes = hex_digits.as_bytes();
        let parse_pair = |hi: u8, lo: u8| -> Result<f32, DslError> {
            let buf = [hi, lo];
            let pair = std::str::from_utf8(&buf).unwrap_or("");
            let v = u8::from_str_radix(pair, 16).map_err(|_| DslError::Parse {
                line,
                message: format!("invalid hex color literal '{trimmed}'"),
            })?;
            Ok(f32::from(v) / 255.0)
        };
        return match bytes.len() {
            6 => Ok([
                parse_pair(bytes[0], bytes[1])?,
                parse_pair(bytes[2], bytes[3])?,
                parse_pair(bytes[4], bytes[5])?,
                1.0,
            ]),
            8 => Ok([
                parse_pair(bytes[0], bytes[1])?,
                parse_pair(bytes[2], bytes[3])?,
                parse_pair(bytes[4], bytes[5])?,
                parse_pair(bytes[6], bytes[7])?,
            ]),
            _ => Err(DslError::Parse {
                line,
                message: format!(
                    "hex(...) expects 6 or 8 hex digits ('\"#RRGGBB\"' or '\"#RRGGBBAA\"'), found '{trimmed}'"
                ),
            }),
        };
    }

    Err(DslError::Parse {
        line,
        message: format!(
            "expected explicit color constructor 'rgb(r, g, b)', 'rgba(r, g, b, a)', 'hsv(h, s, v)', 'hsva(h, s, v, a)', 'hex(\"#RRGGBB[AA]\")', or 'cycle(...)', found '{trimmed}'"
        ),
    })
}

fn parse_unit_f32(
    text: &str,
    label: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<f32, DslError> {
    let v = parse_f32(text, line, consts)?;
    if !(0.0..=1.0).contains(&v) {
        return Err(DslError::Parse {
            line,
            message: format!("{label} must be in 0.0..=1.0, found '{v}'"),
        });
    }
    Ok(v)
}

fn hsv_to_rgb(h_deg: f64, s: f32, v: f32) -> [f32; 3] {
    let h = h_deg.rem_euclid(360.0) as f32;
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    [r1 + m, g1 + m, b1 + m]
}

fn parse_u8_channel(text: &str, line: usize, consts: &ConstEnv) -> Result<f32, DslError> {
    let raw = parse_u32(text, line, consts)?;
    if raw > 255 {
        return Err(DslError::Parse {
            line,
            message: format!("RGB color channel must be in 0..=255, found '{raw}'"),
        });
    }
    Ok((raw as f32) / 255.0)
}

pub(crate) fn parse_f64(text: &str, line: usize, consts: &ConstEnv) -> Result<f64, DslError> {
    eval_f64_expr(text, consts, line)
}

pub(crate) fn parse_f32(text: &str, line: usize, consts: &ConstEnv) -> Result<f32, DslError> {
    let val = eval_f64_expr(text, consts, line)? as f32;
    if !val.is_finite() {
        return Err(DslError::Parse {
            line,
            message: format!("non-finite f32 expression '{text}'"),
        });
    }
    Ok(val)
}

pub(crate) fn parse_u32(text: &str, line: usize, consts: &ConstEnv) -> Result<u32, DslError> {
    if let Ok(v) = text.trim().parse::<u32>() {
        return Ok(v);
    }
    let val = eval_f64_expr(text, consts, line)?;
    if !val.is_finite() || val < 0.0 || val > f64::from(u32::MAX) || (val - val.round()).abs() > 1e-9
    {
        return Err(DslError::Parse {
            line,
            message: format!("expected non-negative integer u32 expression, got '{text}'"),
        });
    }
    Ok(val.round() as u32)
}
