//! Parser for `.dmk` v0.2 `emitter`, `main`, `phase`, `emit(...)`, and `repeat` statements.

use std::collections::HashMap;

use kiseki_ir::{BindingKind, PoseMode, Vec3};

use crate::ast::{BindingDecl, EmissionDecl, EmitterDecl, MainDecl, PhaseDecl, PhaseEmitDecl};
use crate::error::DslError;
use crate::parser::const_expr::{ConstEnv, ConstVal};
use crate::parser::control::{parse_for_header, resolve_if_chain};
use crate::parser::shapes::parse_pattern_call;
use crate::parser::{
    EvalEnv, ParamDef, bind_call_args, bind_template_args, parse_f64, parse_local_let_decl,
    parse_named_block_header, parse_param_list, parse_u32, parse_vec3, resolve_emit_target,
    resolve_shot_expr, split_top_level, split_top_level_once, strip_call,
};

/// Parameterized `emitter name(p1, p2 = default) { ... }` template stored for compile-time expansion.
#[derive(Clone, Debug)]
pub(crate) struct EmitterTemplate {
    pub(crate) name: String,
    pub(crate) params: Vec<ParamDef>,
    pub(crate) body_lines: Vec<(usize, String)>,
}

/// Checks if `lines[start_idx]` declares a parameterized `emitter name(p1, ...) { ... }`.
pub(crate) fn try_parse_emitter_template(
    lines: &[(usize, &str)],
    start_idx: usize,
) -> Result<Option<(EmitterTemplate, usize)>, DslError> {
    let (header_line, header) = lines[start_idx];
    let (name, params) = parse_emitter_header(header, header_line)?;
    if params.is_empty() {
        return Ok(None);
    }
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
                return Ok(Some((
                    EmitterTemplate {
                        name,
                        params,
                        body_lines,
                    },
                    idx,
                )));
            }
        }
    }
    Err(DslError::Parse {
        line: header_line,
        message: format!("unclosed parameterized emitter template '{name}'"),
    })
}

/// Instantiates a parameterized emitter call `name(a1, k: a2)` at compile time.
pub(crate) fn instantiate_emitter_call(
    name: &str,
    args_str: &str,
    line_no: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<String, DslError> {
    let tmpl = env
        .emitter_templates
        .get(name)
        .cloned()
        .ok_or_else(|| DslError::UnknownEmitter {
            name: name.to_owned(),
            line: line_no,
        })?;

    let local_consts = bind_template_args(
        &tmpl.name,
        "emitter",
        &tmpl.params,
        args_str,
        line_no,
        consts,
        env,
    )?;

    let synthetic_name = format!("__em_{name}_{}", env.emitters.len());
    let line_refs: Vec<(usize, &str)> = tmpl
        .body_lines
        .iter()
        .map(|(ln, s)| (*ln, s.as_str()))
        .collect();
    let (decl, _) = parse_emitter_block(
        &line_refs,
        0,
        Some(synthetic_name.clone()),
        &local_consts,
        env,
    )?;
    env.emitters.push(decl);
    Ok(synthetic_name)
}

pub(crate) fn parse_emitter_block(
    lines: &[(usize, &str)],
    start_idx: usize,
    override_name: Option<String>,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<(EmitterDecl, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let (parsed_name, _) = parse_emitter_header(header, header_line)?;
    let name = override_name.unwrap_or(parsed_name);

    let mut local_consts = consts.clone();
    let mut emissions = Vec::new();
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
        if let Some(rest) = text.strip_prefix("let ") {
            parse_local_let_decl(rest.trim(), line_no, &mut local_consts, env)?;
            idx += 1;
        } else if text.starts_with("for ") {
            idx = parse_emitter_for_block(lines, idx, &local_consts, env, &mut emissions)?;
        } else if text.starts_with("if ") {
            let (chosen, next_idx) = resolve_if_chain(lines, idx, &local_consts)?;
            if let Some((b_start, b_end)) = chosen {
                parse_emitter_body_range(lines, b_start, b_end, &local_consts, env, &mut emissions)?;
            }
            idx = next_idx;
        } else if text.starts_with("repeat ") {
            let (emission, next_idx) = parse_repeat_line(lines, idx, &local_consts, env)?;
            emissions.push(emission);
            idx = next_idx;
        } else {
            return Err(DslError::Parse {
                line: line_no,
                message: format!(
                    "expected 'let', 'for', or 'repeat <count> <shape>(...): <shot>' inside emitter '{name}', found '{text}'"
                ),
            });
        }
    }

    if !closed {
        return Err(DslError::Parse {
            line: header_line,
            message: format!("unclosed emitter block '{name}'"),
        });
    }

    Ok((
        EmitterDecl {
            name,
            line: header_line,
            emissions,
        },
        idx,
    ))
}

fn parse_emitter_header(header: &str, line: usize) -> Result<(String, Vec<ParamDef>), DslError> {
    let rest = header
        .strip_prefix("emitter ")
        .and_then(|s| s.strip_suffix('{'))
        .map(str::trim)
        .ok_or_else(|| DslError::Parse {
            line,
            message: "expected 'emitter <name>[(p1, p2 = default)] {'".to_owned(),
        })?;
    if let Some((raw_name, param_rest)) = rest.split_once('(') {
        let name = raw_name.trim();
        let params_str = param_rest.strip_suffix(')').ok_or_else(|| DslError::Parse {
            line,
            message: format!("unclosed parameter list in 'emitter {rest}'"),
        })?;
        if name.is_empty() || name.contains(char::is_whitespace) {
            return Err(DslError::Parse {
                line,
                message: format!("invalid emitter identifier '{name}'"),
            });
        }
        let params = parse_param_list(params_str, line)?;
        if params.is_empty() {
            return Err(DslError::Parse {
                line,
                message: format!("empty parameter list in 'emitter {rest}'"),
            });
        }
        return Ok((name.to_owned(), params));
    }
    if rest.is_empty() || rest.contains(char::is_whitespace) {
        return Err(DslError::Parse {
            line,
            message: format!("invalid emitter identifier '{rest}'"),
        });
    }
    Ok((rest.to_owned(), Vec::new()))
}

fn parse_emitter_body_range(
    lines: &[(usize, &str)],
    start_idx: usize,
    end_idx: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
    out_emissions: &mut Vec<EmissionDecl>,
) -> Result<(), DslError> {
    let mut local_consts = consts.clone();
    let mut body_idx = start_idx;
    while body_idx < end_idx {
        let (line_no, text) = lines[body_idx];
        if text.is_empty() {
            body_idx += 1;
            continue;
        }
        if let Some(let_rest) = text.strip_prefix("let ") {
            parse_local_let_decl(let_rest.trim(), line_no, &mut local_consts, env)?;
            body_idx += 1;
        } else if text.starts_with("for ") {
            body_idx =
                parse_emitter_for_block(lines, body_idx, &local_consts, env, out_emissions)?;
        } else if text.starts_with("if ") {
            let (chosen, next_idx) = resolve_if_chain(lines, body_idx, &local_consts)?;
            if let Some((b_start, b_end)) = chosen {
                parse_emitter_body_range(
                    lines,
                    b_start,
                    b_end,
                    &local_consts,
                    env,
                    out_emissions,
                )?;
            }
            body_idx = next_idx;
        } else if text.starts_with("repeat ") {
            let (em, next_idx) = parse_repeat_line(lines, body_idx, &local_consts, env)?;
            out_emissions.push(em);
            body_idx = next_idx;
        } else {
            return Err(DslError::Parse {
                line: line_no,
                message: format!(
                    "expected 'let', 'for', 'if', or 'repeat' inside emitter block, found '{text}'"
                ),
            });
        }
    }
    Ok(())
}

fn parse_emitter_for_block(
    lines: &[(usize, &str)],
    start_idx: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
    out_emissions: &mut Vec<EmissionDecl>,
) -> Result<usize, DslError> {
    let (var, iter_vals, close_idx) = parse_for_header(lines, start_idx, consts, env)?;
    for iter_val in iter_vals {
        let mut iter_consts = consts.clone();
        iter_consts.insert(var.clone(), iter_val);
        parse_emitter_body_range(lines, start_idx + 1, close_idx, &iter_consts, env, out_emissions)?;
    }
    Ok(close_idx + 1)
}

/// Parses `main[(p1 = d1, p2)] { ... }`, returning `(MainDecl, param_bindings, next_idx)`.
pub(crate) fn parse_main_block(
    lines: &[(usize, &str)],
    start_idx: usize,
    pose: PoseMode,
    consts: &ConstEnv,
    param_overrides: &HashMap<String, f64>,
    env: &mut EvalEnv<'_>,
) -> Result<(MainDecl, Vec<BindingDecl>, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let rest = header
        .strip_prefix("main")
        .and_then(|s| s.strip_suffix('{'))
        .map(str::trim)
        .ok_or_else(|| DslError::Parse {
            line: header_line,
            message: "expected 'main {' or 'main(param = default, ...) {'".to_owned(),
        })?;

    let mut local_consts = consts.clone();
    let mut param_bindings = Vec::new();
    if !rest.is_empty() {
        let params_str = rest
            .strip_prefix('(')
            .and_then(|s| s.strip_suffix(')'))
            .ok_or_else(|| DslError::Parse {
                line: header_line,
                message: format!("invalid main header '{header}' (expected 'main(... ) {{')"),
            })?;
        let params = parse_param_list(params_str, header_line)?;
        for p in params {
            if let Some(ref ty) = p.ty
                && !matches!(ty, crate::parser::TypeSpec::Num | crate::parser::TypeSpec::Any)
            {
                return Err(DslError::Parse {
                    line: header_line,
                    message: format!(
                        "main(...) parameter '{}' only supports type 'num' (or untyped), found '{ty}'",
                        p.name
                    ),
                });
            }
            let default_value = match p.default_expr {
                Some(ref expr) => Some(parse_f64(expr, header_line, &local_consts)?),
                None => None,
            };
            let resolved = param_overrides.get(&p.name).copied().or(default_value);
            if let Some(val) = resolved {
                local_consts.insert(p.name.clone(), ConstVal::Scalar(val));
            }
            param_bindings.push(BindingDecl {
                line: header_line,
                kind: BindingKind::Parameter,
                symbol: p.name,
                required: default_value.is_none(),
                default_value,
            });
        }
    }

    let mut emits = Vec::new();
    let mut phases = Vec::new();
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
        if text.starts_with("phase ") {
            let (phase, next_idx) = parse_phase_block(lines, idx, &local_consts, env)?;
            phases.push(phase);
            idx = next_idx;
        } else if let Some(rest) = text.strip_prefix("let ") {
            parse_local_let_decl(rest.trim(), line_no, &mut local_consts, env)?;
            idx += 1;
        } else if text.starts_with("for ") {
            idx = parse_timeline_for_block(lines, idx, &local_consts, env, &mut emits)?;
        } else if text.starts_with("if ") {
            let (chosen, next_idx) = resolve_if_chain(lines, idx, &local_consts)?;
            if let Some((b_start, b_end)) = chosen {
                parse_timeline_body_range(lines, b_start, b_end, &local_consts, env, &mut emits)?;
            }
            idx = next_idx;
        } else if strip_call(text, "emit").is_some() {
            emits.push(parse_emit_call(text, line_no, &local_consts, env)?);
            idx += 1;
        } else if text.starts_with("pose:") {
            return Err(DslError::Parse {
                line: line_no,
                message: "'pose:' inside main was removed in v0.2; place '@pose(look|horizontal|world)' directly above 'main'"
                    .to_owned(),
            });
        } else {
            return Err(DslError::Parse {
                line: line_no,
                message: format!(
                    "expected 'let', 'for', 'emit(...)', or 'phase <name> {{ ... }}' inside main, found '{text}'"
                ),
            });
        }
    }

    if !closed {
        return Err(DslError::Parse {
            line: header_line,
            message: "unclosed 'main' block".to_owned(),
        });
    }

    Ok((
        MainDecl {
            line: header_line,
            pose,
            emits,
            phases,
        },
        param_bindings,
        idx,
    ))
}

fn parse_phase_block(
    lines: &[(usize, &str)],
    start_idx: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<(PhaseDecl, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let name = parse_named_block_header(header, "phase", header_line)?.to_string();

    let mut local_consts = consts.clone();
    let mut emits = Vec::new();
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
        if let Some(rest) = text.strip_prefix("let ") {
            parse_local_let_decl(rest.trim(), line_no, &mut local_consts, env)?;
            idx += 1;
        } else if text.starts_with("for ") {
            idx = parse_timeline_for_block(lines, idx, &local_consts, env, &mut emits)?;
        } else if text.starts_with("if ") {
            let (chosen, next_idx) = resolve_if_chain(lines, idx, &local_consts)?;
            if let Some((b_start, b_end)) = chosen {
                parse_timeline_body_range(lines, b_start, b_end, &local_consts, env, &mut emits)?;
            }
            idx = next_idx;
        } else if strip_call(text, "emit").is_some() {
            emits.push(parse_emit_call(text, line_no, &local_consts, env)?);
            idx += 1;
        } else {
            return Err(DslError::Parse {
                line: line_no,
                message: format!(
                    "expected 'let', 'for', or 'emit(...)' inside phase '{name}', found '{text}'"
                ),
            });
        }
    }

    if !closed {
        return Err(DslError::Parse {
            line: header_line,
            message: format!("unclosed phase block '{name}'"),
        });
    }

    Ok((
        PhaseDecl {
            name,
            line: header_line,
            emits,
        },
        idx,
    ))
}

fn parse_timeline_body_range(
    lines: &[(usize, &str)],
    start_idx: usize,
    end_idx: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
    out_emits: &mut Vec<PhaseEmitDecl>,
) -> Result<(), DslError> {
    let mut local_consts = consts.clone();
    let mut body_idx = start_idx;
    while body_idx < end_idx {
        let (line_no, text) = lines[body_idx];
        if text.is_empty() {
            body_idx += 1;
            continue;
        }
        if let Some(let_rest) = text.strip_prefix("let ") {
            parse_local_let_decl(let_rest.trim(), line_no, &mut local_consts, env)?;
            body_idx += 1;
        } else if text.starts_with("for ") {
            body_idx =
                parse_timeline_for_block(lines, body_idx, &local_consts, env, out_emits)?;
        } else if text.starts_with("if ") {
            let (chosen, next_idx) = resolve_if_chain(lines, body_idx, &local_consts)?;
            if let Some((b_start, b_end)) = chosen {
                parse_timeline_body_range(lines, b_start, b_end, &local_consts, env, out_emits)?;
            }
            body_idx = next_idx;
        } else if strip_call(text, "emit").is_some() {
            out_emits.push(parse_emit_call(text, line_no, &local_consts, env)?);
            body_idx += 1;
        } else {
            return Err(DslError::Parse {
                line: line_no,
                message: format!(
                    "expected 'let', 'for', 'if', or 'emit(...)' inside timeline block, found '{text}'"
                ),
            });
        }
    }
    Ok(())
}

fn parse_timeline_for_block(
    lines: &[(usize, &str)],
    start_idx: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
    out_emits: &mut Vec<PhaseEmitDecl>,
) -> Result<usize, DslError> {
    let (var, iter_vals, close_idx) = parse_for_header(lines, start_idx, consts, env)?;
    for iter_val in iter_vals {
        let mut iter_consts = consts.clone();
        iter_consts.insert(var.clone(), iter_val);
        parse_timeline_body_range(lines, start_idx + 1, close_idx, &iter_consts, env, out_emits)?;
    }

    Ok(close_idx + 1)
}

/// Parses `emit(target, [at: t, repeat: n, every: dt, phase: deg, phase_step: deg, origin: v, yaw: deg, pitch: deg])`.
fn parse_emit_call(
    text: &str,
    line: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<PhaseEmitDecl, DslError> {
    let inner = strip_call(text, "emit").ok_or_else(|| DslError::Parse {
        line,
        message: format!("expected 'emit(<target>, [at: <t>, ...])', found '{text}'"),
    })?;
    let args: Vec<&str> = split_top_level(inner, ',')
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if args.is_empty() {
        return Err(DslError::Parse {
            line,
            message: "emit(...) requires a target emitter or shot as its first argument".to_owned(),
        });
    }

    let emitter = resolve_emit_target(args[0], line, consts, env)?;
    let mut t_start = 0.0;
    let mut repeat_count = 1u32;
    let mut every = 0.0;
    let mut phase_deg = 0.0;
    let mut phase_step_deg = 0.0;
    let mut origin = Vec3::ZERO;
    let mut yaw_deg = 0.0;
    let mut pitch_deg = 0.0;

    for (k, v) in bind_call_args(
        &args[1..],
        &[
            "at",
            "repeat",
            "every",
            "phase",
            "phase_step",
            "origin",
            "yaw",
            "pitch",
        ],
        "emit",
        line,
    )? {
        match k {
            "at" => t_start = parse_f64(v, line, consts)?,
            "repeat" => repeat_count = parse_u32(v, line, consts)?,
            "every" => every = parse_f64(v, line, consts)?,
            "phase" => phase_deg = parse_f64(v, line, consts)?,
            "phase_step" => phase_step_deg = parse_f64(v, line, consts)?,
            "origin" => origin = parse_vec3(v, line, consts)?,
            "yaw" => yaw_deg = parse_f64(v, line, consts)?,
            "pitch" => pitch_deg = parse_f64(v, line, consts)?,
            other => {
                return Err(DslError::Parse {
                    line,
                    message: format!("unknown emit(...) argument '{other}'"),
                });
            }
        }
    }

    if repeat_count == 0 {
        return Err(DslError::Parse {
            line,
            message: "emit(...) 'repeat' count must be >= 1".to_string(),
        });
    }

    Ok(PhaseEmitDecl {
        line,
        emitter,
        t_start,
        repeat_count,
        every,
        phase_deg,
        phase_step_deg,
        origin,
        yaw_deg,
        pitch_deg,
    })
}

fn parse_repeat_line(
    lines: &[(usize, &str)],
    start_idx: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<(EmissionDecl, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let after_kw = header.strip_prefix("repeat ").ok_or_else(|| DslError::Parse {
        line: header_line,
        message: "expected 'repeat <count> <shape>(...): <shot_expr>'".to_string(),
    })?;

    if after_kw.ends_with('{') {
        return Err(DslError::Parse {
            line: header_line,
            message: "multi-line 'repeat ... { ... }' block form was removed in v0.2; use 'repeat <count> <shape>(...): <shot_expr>'".to_owned(),
        });
    }

    let (head_part, body_part) =
        split_top_level_once(after_kw, ':').ok_or_else(|| DslError::Parse {
            line: header_line,
            message: "expected 'repeat <count> <shape>(...): <shot_expr>'".to_string(),
        })?;
    let (count_str, pattern_part) = head_part
        .trim()
        .split_once(char::is_whitespace)
        .ok_or_else(|| DslError::Parse {
            line: header_line,
            message: "expected repeat count followed by '<shape>(...)'".to_string(),
        })?;
    let count = parse_u32(count_str.trim(), header_line, consts)?;
    let (pattern, t_birth, collision_group, collision_mask) =
        parse_pattern_call(pattern_part.trim(), header_line, consts)?;

    let mut branches = Vec::new();
    let trimmed_body = body_part.trim();
    if let Some(inner) = strip_call(trimmed_body, "alt") {
        for item in split_top_level(inner, ',') {
            let t = item.trim();
            if !t.is_empty() {
                branches.push(resolve_shot_expr(t, header_line, consts, env)?);
            }
        }
    } else if !trimmed_body.is_empty() {
        branches.push(resolve_shot_expr(trimmed_body, header_line, consts, env)?);
    }

    if branches.is_empty() {
        return Err(DslError::Parse {
            line: header_line,
            message: "repeat directive must specify at least one shot branch".to_string(),
        });
    }

    Ok((
        EmissionDecl {
            line: header_line,
            count,
            pattern,
            t_birth,
            collision_group,
            collision_mask,
            branches,
        },
        start_idx + 1,
    ))
}
