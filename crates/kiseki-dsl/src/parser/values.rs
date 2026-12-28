//! Compile-time template parameter binding, `let` declarations, and value/composition resolution.

use crate::error::DslError;
use crate::parser::EvalEnv;
use crate::parser::behavior::{
    BehaviorVal, apply_behavior_to_shot, instantiate_behavior, merge_behaviors,
    parse_inline_behavior,
};
use crate::parser::color::parse_color;
use crate::parser::const_expr::{
    ConstEnv, ConstVal, FnDef, eval_f64_expr, eval_if_expr_branch, eval_vec3_expr,
};
use crate::parser::lexer::{split_call_expr, split_top_level, split_top_level_word};
use crate::parser::timeline::instantiate_emitter_call;
use crate::parser::shot::instantiate_shot_call;

/// Single template parameter definition with optional default value expression.
#[derive(Clone, Debug)]
pub(crate) struct ParamDef {
    pub(crate) name: String,
    pub(crate) default_expr: Option<String>,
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

    if let Some(branch) = eval_if_expr_branch(trimmed, consts, line_no, 0)? {
        return eval_any_val(branch, consts, env, line_no);
    }

    if let Some(existing) = consts.get(trimmed) {
        return Ok(existing.clone());
    }

    if split_top_level_word(trimmed, "with").len() > 1 {
        let name = resolve_shot_expr(trimmed, line_no, consts, env)?;
        return Ok(ConstVal::Shot(name));
    }

    if let Some(bval) = try_eval_behavior_expr(trimmed, consts, env, line_no)? {
        return Ok(ConstVal::Behavior(bval));
    }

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

    if trimmed.starts_with("rgb(")
        || trimmed.starts_with("rgba(")
        || trimmed.starts_with("hsv(")
        || trimmed.starts_with("hsva(")
        || trimmed.starts_with("hex(")
    {
        return Ok(ConstVal::Color(parse_color(trimmed, line_no, consts)?));
    }

    if let Ok(v) = eval_vec3_expr(trimmed, consts, line_no) {
        return Ok(ConstVal::Vec3(v));
    }

    if let Ok(scalar) = eval_f64_expr(trimmed, consts, line_no) {
        return Ok(ConstVal::Scalar(scalar));
    }

    if !trimmed.is_empty()
        && trimmed.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Ok(ConstVal::Symbol(trimmed.to_owned()));
    }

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

pub(crate) fn parse_top_let_decl(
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

/// Parses a top-level pure formula function `fn <name>(p1, p2) = <expr>`.
pub(crate) fn parse_fn_decl(
    rest: &str,
    line_no: usize,
    consts: &mut ConstEnv,
) -> Result<(), DslError> {
    let (sig_raw, body_raw) = split_top_level_eq(rest).ok_or_else(|| DslError::Parse {
        line: line_no,
        message: format!("expected 'fn <name>(p1, ...) = <expr>', found 'fn {rest}'"),
    })?;
    let (name, params_str) = split_call_expr(sig_raw.trim()).ok_or_else(|| DslError::Parse {
        line: line_no,
        message: format!("expected 'fn <name>(p1, ...) = <expr>', found 'fn {rest}'"),
    })?;
    if consts.contains_key(name) {
        return Err(DslError::Parse {
            line: line_no,
            message: format!("duplicate constant or function '{name}'"),
        });
    }
    let mut params = Vec::new();
    for raw in split_top_level(params_str, ',') {
        let p = raw.trim();
        if p.is_empty() {
            continue;
        }
        if !p.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            || !p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err(DslError::Parse {
                line: line_no,
                message: format!("invalid parameter name '{p}' in 'fn {name}(...)'"),
            });
        }
        if params.iter().any(|existing: &String| existing == p) {
            return Err(DslError::Parse {
                line: line_no,
                message: format!("duplicate parameter '{p}' in 'fn {name}(...)'"),
            });
        }
        params.push(p.to_owned());
    }
    let body = body_raw.trim();
    if body.is_empty() {
        return Err(DslError::Parse {
            line: line_no,
            message: format!("empty formula body in 'fn {name}(...)'"),
        });
    }
    consts.insert(
        name.to_owned(),
        ConstVal::Fn(FnDef {
            params,
            body: body.to_owned(),
        }),
    );
    Ok(())
}
