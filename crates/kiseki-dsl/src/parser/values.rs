//! Compile-time template parameter binding, `let` declarations, and value/composition resolution.

use crate::error::DslError;
use crate::parser::EvalEnv;
use crate::parser::behavior::{
    BehaviorVal, apply_behavior_to_shot, instantiate_behavior, merge_behaviors,
    parse_inline_behavior,
};
use crate::parser::color::parse_color;
use crate::parser::const_expr::{
    ConstEnv, ConstVal, FnDef, apply_list_slice, eval_f64_expr, eval_if_expr_branch,
    eval_list_fill_count, eval_list_index_value, eval_list_range, eval_vec3_expr,
    is_list_namespace_call, split_trailing_index,
};
use crate::parser::lexer::{split_call_expr, split_top_level, split_top_level_word};
use crate::parser::timeline::instantiate_emitter_call;
use crate::parser::types::{TypeSpec, validate_val_type};
use crate::parser::shot::{apply_inline_shot_override, instantiate_shot_call};

/// Single template or function parameter definition with optional type annotation and default value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ParamDef {
    pub(crate) name: String,
    pub(crate) ty: Option<TypeSpec>,
    pub(crate) default_expr: Option<String>,
}

/// Parses a comma-separated parameter list `p1[: Type], p2[: Type] = default_expr, ...`.
pub(crate) fn parse_param_list(params_str: &str, line: usize) -> Result<Vec<ParamDef>, DslError> {
    let mut params = Vec::new();
    for raw in split_top_level(params_str, ',') {
        let item = raw.trim();
        if item.is_empty() {
            continue;
        }
        let (lhs_raw, default_expr) = match split_top_level_eq(item) {
            Some((n, d)) => (n.trim(), Some(d.trim().to_owned())),
            None => (item, None),
        };
        let (name_raw, ty) = match lhs_raw.split_once(':') {
            Some((n, t)) => (n.trim(), Some(TypeSpec::parse(t, line)?)),
            None => (lhs_raw, None),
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
            ty,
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
        let param = &params[param_idx];
        let ctx = format!("parameter '{}' in {kind} template '{tmpl_name}'", param.name);
        let val = eval_typed_val(val_expr, param.ty.as_ref(), &ctx, consts, env, line_no)?;
        local_consts.insert(param.name.clone(), val);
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
            let ctx = format!(
                "default value of parameter '{}' in {kind} template '{tmpl_name}'",
                param.name
            );
            let val = eval_typed_val(
                default_expr,
                param.ty.as_ref(),
                &ctx,
                &local_consts,
                env,
                line_no,
            )?;
            local_consts.insert(param.name.clone(), val);
        }
    }

    Ok(local_consts)
}

/// Evaluates `expr` and validates it against an optional expected [`TypeSpec`].
///
/// When `expected` is an `extern` symbol type (`asset`, `anchor`, `material`, `tag`), bare
/// identifiers resolve directly as symbols (avoiding collisions with same-named `shot`/`emitter`
/// templates) and are checked against declared `extern` contracts.
pub(crate) fn eval_typed_val(
    expr: &str,
    expected: Option<&TypeSpec>,
    context: &str,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
    line_no: usize,
) -> Result<ConstVal, DslError> {
    let trimmed = expr.trim();
    if let Some(ty) = expected
        && ty.is_extern_symbol()
    {
        if let Some(existing) = consts.get(trimmed) {
            validate_val_type(existing, ty, context, env, line_no)?;
            return Ok(existing.clone());
        }
        if is_bare_symbol(trimmed) {
            let sym = ConstVal::Symbol(trimmed.to_owned());
            validate_val_type(&sym, ty, context, env, line_no)?;
            return Ok(sym);
        }
    }
    let val = eval_any_val(trimmed, consts, env, line_no)?;
    if let Some(ty) = expected {
        validate_val_type(&val, ty, context, env, line_no)?;
    }
    Ok(val)
}

fn is_bare_symbol(s: &str) -> bool {
    !s.is_empty()
        && s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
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

/// Evaluates any compile-time expression: `List`, `Shot`, `Behavior`, `Emitter`, `Color`, `Vec3`, `Scalar`, or `Symbol`.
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

    if let Some((base, idx_expr)) = split_trailing_index(trimmed) {
        let items = eval_list_expr(base, consts, env, line_no)?;
        let idx = eval_list_index_value(idx_expr, items.len(), consts, line_no, 0)?;
        return Ok(items[idx].clone());
    }

    if (trimmed.starts_with('[') && trimmed.ends_with(']')) || is_list_namespace_call(trimmed) {
        return Ok(ConstVal::List(eval_list_expr(trimmed, consts, env, line_no)?));
    }

    if let Some(existing) = consts.get(trimmed) {
        return Ok(existing.clone());
    }

    if split_top_level_word(trimmed, "with").len() > 1 {
        let name = resolve_shot_expr(trimmed, line_no, consts, env)?;
        return Ok(ConstVal::Shot(name));
    }

    if let Some((base_expr, fields_inner)) = split_trailing_override_block(trimmed) {
        let name = apply_inline_shot_override(base_expr, fields_inner, line_no, consts, env)?;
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

    if crate::parser::expr::is_trajectory_ctor(trimmed) {
        return crate::parser::expr::parse_trajectory_expr(trimmed, line_no, consts)
            .map(ConstVal::Trajectory);
    }

    if crate::parser::expr::is_sdf_ctor(trimmed) {
        return crate::parser::expr::parse_sdf_expr(trimmed, line_no, consts).map(ConstVal::Sdf);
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

/// Evaluates any compile-time list expression (`[a, ...b, c]`, `list.*(...)`, list constant, or indexed list).
pub(crate) fn eval_list_expr(
    expr: &str,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
    line_no: usize,
) -> Result<Vec<ConstVal>, DslError> {
    let trimmed = expr.trim();
    if let Some(branch) = eval_if_expr_branch(trimmed, consts, line_no, 0)? {
        return eval_list_expr(branch, consts, env, line_no);
    }
    if let Some(inner) = trimmed.strip_prefix("list.rev(").and_then(|s| s.strip_suffix(')')) {
        let mut items = eval_list_expr(inner, consts, env, line_no)?;
        items.reverse();
        return Ok(items);
    }
    if let Some(inner) = trimmed.strip_prefix("list.slice(").and_then(|s| s.strip_suffix(')')) {
        let args: Vec<&str> = split_top_level(inner, ',')
            .into_iter()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if !(2..=3).contains(&args.len()) {
            return Err(DslError::Parse {
                line: line_no,
                message: format!(
                    "list.slice(xs, start [, end]) expects 2 or 3 arguments, found {}",
                    args.len()
                ),
            });
        }
        let items = eval_list_expr(args[0], consts, env, line_no)?;
        return apply_list_slice(items, args[1], args.get(2).copied(), consts, line_no);
    }
    if let Some(inner) = trimmed.strip_prefix("list.range(").and_then(|s| s.strip_suffix(')')) {
        return eval_list_range(inner, consts, line_no);
    }
    if let Some(inner) = trimmed.strip_prefix("list.fill(").and_then(|s| s.strip_suffix(')')) {
        let args: Vec<&str> = split_top_level(inner, ',')
            .into_iter()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if args.len() != 2 {
            return Err(DslError::Parse {
                line: line_no,
                message: format!("list.fill(val, n) expects 2 arguments, found {}", args.len()),
            });
        }
        let val = eval_any_val(args[0], consts, env, line_no)?;
        let n = eval_list_fill_count(args[1], consts, line_no)?;
        return Ok(vec![val; n]);
    }
    if let Some((base, idx_expr)) = split_trailing_index(trimmed) {
        let items = eval_list_expr(base, consts, env, line_no)?;
        let idx = eval_list_index_value(idx_expr, items.len(), consts, line_no, 0)?;
        return match &items[idx] {
            ConstVal::List(inner) => Ok(inner.clone()),
            _ => Err(DslError::Parse {
                line: line_no,
                message: format!("indexed value '{trimmed}' is not a list"),
            }),
        };
    }
    if let Some(existing) = consts.get(trimmed) {
        return match existing {
            ConstVal::List(items) => Ok(items.clone()),
            _ => Err(DslError::Parse {
                line: line_no,
                message: format!("constant '{trimmed}' is not a list"),
            }),
        };
    }
    let inner = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .ok_or_else(|| DslError::Parse {
            line: line_no,
            message: format!("expected list expression '[...]', found '{trimmed}'"),
        })?;
    let mut items = Vec::new();
    for raw in split_top_level(inner, ',') {
        let elem = raw.trim();
        if elem.is_empty() {
            continue;
        }
        if let Some(spread_expr) = elem.strip_prefix("...") {
            let spread_items = eval_list_expr(spread_expr.trim(), consts, env, line_no)?;
            items.extend(spread_items);
        } else {
            items.push(eval_any_val(elem, consts, env, line_no)?);
        }
    }
    Ok(items)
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
    if let Some((base_expr, fields_inner)) = split_trailing_override_block(trimmed) {
        return apply_inline_shot_override(base_expr, fields_inner, line_no, consts, env);
    }
    if let Some((base, idx_expr)) = split_trailing_index(trimmed) {
        let items = eval_list_expr(base, consts, env, line_no)?;
        let idx = eval_list_index_value(idx_expr, items.len(), consts, line_no, 0)?;
        return match &items[idx] {
            ConstVal::Shot(name) => Ok(name.clone()),
            _ => Err(DslError::Parse {
                line: line_no,
                message: format!("indexed value '{trimmed}' is not a shot"),
            }),
        };
    }
    if let Some(ConstVal::Shot(name)) = consts.get(trimmed) {
        return Ok(name.clone());
    }
    if let Some((call_name, call_args)) = split_call_expr(trimmed) {
        return instantiate_shot_call(call_name, call_args, line_no, consts, env);
    }
    Ok(trimmed.to_owned())
}

/// Resolves an emitter reference (plain name, `let`-bound emitter, indexed list, or `emitter_tmpl(...)`).
pub(crate) fn resolve_emitter_ref(
    expr: &str,
    line_no: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<String, DslError> {
    let trimmed = expr.trim();
    if let Some((base, idx_expr)) = split_trailing_index(trimmed) {
        let items = eval_list_expr(base, consts, env, line_no)?;
        let idx = eval_list_index_value(idx_expr, items.len(), consts, line_no, 0)?;
        return match &items[idx] {
            ConstVal::Emitter(name) => Ok(name.clone()),
            _ => Err(DslError::Parse {
                line: line_no,
                message: format!("indexed value '{trimmed}' is not an emitter"),
            }),
        };
    }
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
    if let Some((base_expr, fields_inner)) = split_trailing_override_block(trimmed) {
        return apply_inline_shot_override(base_expr, fields_inner, line_no, consts, env);
    }
    if let Some((base, idx_expr)) = split_trailing_index(trimmed) {
        let items = eval_list_expr(base, consts, env, line_no)?;
        let idx = eval_list_index_value(idx_expr, items.len(), consts, line_no, 0)?;
        return match &items[idx] {
            ConstVal::Emitter(name) | ConstVal::Shot(name) => Ok(name.clone()),
            _ => Err(DslError::Parse {
                line: line_no,
                message: format!("'{trimmed}' is not an emitter or shot and cannot be emitted"),
            }),
        };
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

/// Splits a trailing inline shot field override `base_expr { field: val, ... }`.
/// Returns `None` for anonymous behavior blocks (`{ on ... }`) and `if ... { ... } else { ... }`.
fn split_trailing_override_block(expr: &str) -> Option<(&str, &str)> {
    let trimmed = expr.trim();
    if !trimmed.ends_with('}') || trimmed.starts_with("if ") {
        return None;
    }
    let bytes = trimmed.as_bytes();
    let mut depth = 0usize;
    let mut open_idx = None;
    for i in (0..bytes.len()).rev() {
        match bytes[i] {
            b'}' => depth += 1,
            b'{' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    open_idx = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let open = open_idx?;
    let base = trimmed[..open].trim();
    if base.is_empty() || base.ends_with("else") {
        return None;
    }
    let inner = trimmed[open + 1..trimmed.len() - 1].trim();
    Some((base, inner))
}

fn is_behavior_atom(atom: &str, consts: &ConstEnv, env: &EvalEnv<'_>) -> bool {
    let trimmed = atom.trim();
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        return true;
    }
    if let Some((base, _)) = split_trailing_index(trimmed) {
        if let Some(ConstVal::List(items)) = consts.get(base) {
            return matches!(items.first(), Some(ConstVal::Behavior(_)));
        }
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
    if let Some((base, idx_expr)) = split_trailing_index(trimmed) {
        let items = eval_list_expr(base, consts, env, line_no)?;
        let idx = eval_list_index_value(idx_expr, items.len(), consts, line_no, 0)?;
        return match &items[idx] {
            ConstVal::Behavior(b) => Ok(b.clone()),
            _ => Err(DslError::Parse {
                line: line_no,
                message: format!("indexed value '{trimmed}' is not a behavior"),
            }),
        };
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
    let (lhs_raw, expr_raw) = split_top_level_eq(rest).ok_or_else(|| DslError::Parse {
        line: line_no,
        message: format!("expected 'let <name>[: <type>] = <expr>', found 'let {rest}'"),
    })?;
    let (name_raw, ty) = match lhs_raw.trim().split_once(':') {
        Some((n, t)) => (n.trim(), Some(TypeSpec::parse(t, line_no)?)),
        None => (lhs_raw.trim(), None),
    };
    if name_raw.is_empty()
        || !name_raw.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        || !name_raw.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(DslError::Parse {
            line: line_no,
            message: format!("invalid local constant identifier '{name_raw}'"),
        });
    }
    let ctx = format!("let binding '{name_raw}'");
    let val = eval_typed_val(expr_raw.trim(), ty.as_ref(), &ctx, consts, env, line_no)?;
    consts.insert(name_raw.to_owned(), val);
    Ok(())
}

pub(crate) fn parse_top_let_decl(
    rest: &str,
    line_no: usize,
    consts: &mut ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<(), DslError> {
    let (lhs_raw, expr_raw) = split_top_level_eq(rest).ok_or_else(|| DslError::Parse {
        line: line_no,
        message: format!("expected 'let <name>[: <type>] = <expr>', found 'let {rest}'"),
    })?;
    let (name_raw, ty) = match lhs_raw.trim().split_once(':') {
        Some((n, t)) => (n.trim(), Some(TypeSpec::parse(t, line_no)?)),
        None => (lhs_raw.trim(), None),
    };
    if name_raw.is_empty()
        || !name_raw.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        || !name_raw.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(DslError::Parse {
            line: line_no,
            message: format!("invalid constant identifier '{name_raw}'"),
        });
    }
    if consts.contains_key(name_raw) {
        return Err(DslError::Parse {
            line: line_no,
            message: format!("duplicate constant '{name_raw}'"),
        });
    }
    let ctx = format!("let binding '{name_raw}'");
    let val = eval_typed_val(expr_raw.trim(), ty.as_ref(), &ctx, consts, env, line_no)?;
    consts.insert(name_raw.to_owned(), val);
    Ok(())
}

/// Parses a top-level pure formula function `fn <name>(p1[: type], ...) [-> type] = <expr>`.
pub(crate) fn parse_fn_decl(
    rest: &str,
    line_no: usize,
    consts: &mut ConstEnv,
) -> Result<(), DslError> {
    let (sig_raw, body_raw) = split_top_level_eq(rest).ok_or_else(|| DslError::Parse {
        line: line_no,
        message: format!("expected 'fn <name>(p1, ...) [-> type] = <expr>', found 'fn {rest}'"),
    })?;
    let (call_sig, return_type) = match split_top_level_arrow(sig_raw.trim()) {
        Some((lhs, rhs)) => {
            let ret_ty = TypeSpec::parse(rhs, line_no)?;
            if !ret_ty.is_fn_compatible() {
                return Err(DslError::Parse {
                    line: line_no,
                    message: format!(
                        "pure formula 'fn' only supports 'num', 'vec3', or 'any' return types, found '{ret_ty}'"
                    ),
                });
            }
            (lhs.trim(), Some(ret_ty))
        }
        None => (sig_raw.trim(), None),
    };
    let (name, params_str) = split_call_expr(call_sig).ok_or_else(|| DslError::Parse {
        line: line_no,
        message: format!("expected 'fn <name>(p1, ...) [-> type] = <expr>', found 'fn {rest}'"),
    })?;
    if consts.contains_key(name) {
        return Err(DslError::Parse {
            line: line_no,
            message: format!("duplicate constant or function '{name}'"),
        });
    }
    let params = parse_param_list(params_str, line_no)?;
    for p in &params {
        if let Some(ref ty) = p.ty
            && !ty.is_fn_compatible()
        {
            return Err(DslError::Parse {
                line: line_no,
                message: format!(
                    "pure formula 'fn {name}' only supports 'num', 'vec3', or 'any' parameter types, found '{ty}' on parameter '{}'",
                    p.name
                ),
            });
        }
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
            return_type,
            body: body.to_owned(),
        }),
    );
    Ok(())
}

fn split_top_level_arrow(input: &str) -> Option<(&str, &str)> {
    let bytes = input.as_bytes();
    let mut depth = 0usize;
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        match bytes[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b'-' if depth == 0 && bytes[i + 1] == b'>' => {
                return Some((&input[..i], &input[i + 2..]));
            }
            _ => {}
        }
        i += 1;
    }
    None
}
