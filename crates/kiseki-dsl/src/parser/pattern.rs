//! Parser for `.dmk` v0.2 `emitter`, `main`, `phase`, `for`, `emit(...)`, `repeat`, and 2D/3D spawn shapes.

use std::collections::HashMap;

use kiseki_ir::{BindingKind, PoseMode, Vec3};

use crate::ast::{
    BindingDecl, EmissionDecl, EmitterDecl, MainDecl, PhaseDecl, PhaseEmitDecl, SpawnPattern,
};
use crate::error::DslError;
use crate::parser::const_expr::{ConstEnv, ConstVal};
use crate::parser::{
    EvalEnv, ParamDef, bind_template_args, parse_f64, parse_local_let_decl,
    parse_named_block_header, parse_param_list, parse_u32, parse_vec3, resolve_emit_target,
    resolve_shot_expr, split_top_level, strip_call,
};

const MAX_FOR_ITERATIONS: i64 = 4096;

/// Parameterized `emitter name(p1, p2 = default) { ... }` template stored for compile-time expansion.
#[derive(Clone, Debug)]
pub(crate) struct EmitterTemplate {
    pub(crate) name: String,
    pub(crate) params: Vec<ParamDef>,
    pub(crate) start_idx: usize,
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
                return Ok(Some((
                    EmitterTemplate {
                        name,
                        params,
                        start_idx,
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
    let (decl, _) = parse_emitter_block(
        env.lines,
        tmpl.start_idx,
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

fn parse_emitter_for_block(
    lines: &[(usize, &str)],
    start_idx: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
    out_emissions: &mut Vec<EmissionDecl>,
) -> Result<usize, DslError> {
    let (var, start_i, end_i, close_idx) = parse_for_header(lines, start_idx, consts)?;
    for iter_val in start_i..end_i {
        let mut iter_consts = consts.clone();
        iter_consts.insert(var.clone(), ConstVal::Scalar(iter_val as f64));
        let mut body_idx = start_idx + 1;
        while body_idx < close_idx {
            let (line_no, text) = lines[body_idx];
            if text.is_empty() {
                body_idx += 1;
                continue;
            }
            if let Some(let_rest) = text.strip_prefix("let ") {
                parse_local_let_decl(let_rest.trim(), line_no, &mut iter_consts, env)?;
                body_idx += 1;
            } else if text.starts_with("for ") {
                body_idx =
                    parse_emitter_for_block(lines, body_idx, &iter_consts, env, out_emissions)?;
            } else if text.starts_with("repeat ") {
                let (em, next_idx) = parse_repeat_line(lines, body_idx, &iter_consts, env)?;
                out_emissions.push(em);
                body_idx = next_idx;
            } else {
                return Err(DslError::Parse {
                    line: line_no,
                    message: format!(
                        "expected 'let', 'for', or 'repeat' inside emitter for loop, found '{text}'"
                    ),
                });
            }
        }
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

fn find_matching_brace(lines: &[(usize, &str)], open_idx: usize) -> Result<usize, DslError> {
    let mut depth = 1usize;
    let mut idx = open_idx + 1;
    while idx < lines.len() {
        let text = lines[idx].1;
        if text.ends_with('{') {
            depth += 1;
        } else if text == "}" {
            depth -= 1;
            if depth == 0 {
                return Ok(idx);
            }
        }
        idx += 1;
    }
    Err(DslError::Parse {
        line: lines[open_idx].0,
        message: "unclosed 'for' block".to_string(),
    })
}

fn parse_for_header(
    lines: &[(usize, &str)],
    start_idx: usize,
    consts: &ConstEnv,
) -> Result<(String, i64, i64, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let rest = header
        .strip_prefix("for ")
        .and_then(|s| s.strip_suffix('{'))
        .ok_or_else(|| DslError::Parse {
            line: header_line,
            message: format!("expected 'for <var> in <start>..<end> {{', found '{header}'"),
        })?
        .trim();
    let (var_raw, range_raw) = rest.split_once(" in ").ok_or_else(|| DslError::Parse {
        line: header_line,
        message: format!("expected 'for <var> in <start>..<end> {{', found '{header}'"),
    })?;
    let var = var_raw.trim();
    if var.is_empty()
        || !var.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        || !var.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(DslError::Parse {
            line: header_line,
            message: format!("invalid loop variable '{var}'"),
        });
    }
    let (start_expr, end_expr) = range_raw.split_once("..").ok_or_else(|| DslError::Parse {
        line: header_line,
        message: format!("expected '<start>..<end>' range in for loop, found '{range_raw}'"),
    })?;
    let start_f = parse_f64(start_expr.trim(), header_line, consts)?;
    let end_f = parse_f64(end_expr.trim(), header_line, consts)?;
    let start_i = start_f.round() as i64;
    let end_i = end_f.round() as i64;
    if end_i < start_i {
        return Err(DslError::Parse {
            line: header_line,
            message: format!("for loop range {start_i}..{end_i} has end < start"),
        });
    }
    if end_i - start_i > MAX_FOR_ITERATIONS {
        return Err(DslError::Parse {
            line: header_line,
            message: format!(
                "for loop exceeds compile-time cap ({} > {MAX_FOR_ITERATIONS})",
                end_i - start_i
            ),
        });
    }
    let close_idx = find_matching_brace(lines, start_idx)?;
    Ok((var.to_owned(), start_i, end_i, close_idx))
}

fn parse_timeline_for_block(
    lines: &[(usize, &str)],
    start_idx: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
    out_emits: &mut Vec<PhaseEmitDecl>,
) -> Result<usize, DslError> {
    let (var, start_i, end_i, close_idx) = parse_for_header(lines, start_idx, consts)?;
    for iter_val in start_i..end_i {
        let mut iter_consts = consts.clone();
        iter_consts.insert(var.clone(), ConstVal::Scalar(iter_val as f64));
        let mut body_idx = start_idx + 1;
        while body_idx < close_idx {
            let (line_no, text) = lines[body_idx];
            if text.is_empty() {
                body_idx += 1;
                continue;
            }
            if let Some(let_rest) = text.strip_prefix("let ") {
                parse_local_let_decl(let_rest.trim(), line_no, &mut iter_consts, env)?;
                body_idx += 1;
            } else if text.starts_with("for ") {
                body_idx =
                    parse_timeline_for_block(lines, body_idx, &iter_consts, env, out_emits)?;
            } else if strip_call(text, "emit").is_some() {
                out_emits.push(parse_emit_call(text, line_no, &iter_consts, env)?);
                body_idx += 1;
            } else {
                return Err(DslError::Parse {
                    line: line_no,
                    message: format!(
                        "expected 'let', 'for', or 'emit(...)' inside for loop, found '{text}'"
                    ),
                });
            }
        }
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

    for arg in &args[1..] {
        let (k, v) = arg.split_once(':').ok_or_else(|| DslError::Parse {
            line,
            message: format!("expected 'key: value' scheduling argument in emit(...), found '{arg}'"),
        })?;
        match k.trim() {
            "at" => t_start = parse_f64(v.trim(), line, consts)?,
            "repeat" => repeat_count = parse_u32(v.trim(), line, consts)?,
            "every" => every = parse_f64(v.trim(), line, consts)?,
            "phase" => phase_deg = parse_f64(v.trim(), line, consts)?,
            "phase_step" => phase_step_deg = parse_f64(v.trim(), line, consts)?,
            "origin" => origin = parse_vec3(v.trim(), line, consts)?,
            "yaw" => yaw_deg = parse_f64(v.trim(), line, consts)?,
            "pitch" => pitch_deg = parse_f64(v.trim(), line, consts)?,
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

fn split_top_level_once(input: &str, delim: char) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    for (idx, ch) in input.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            c if c == delim && depth == 0 => {
                return Some((&input[..idx], &input[idx + ch.len_utf8()..]));
            }
            _ => {}
        }
    }
    None
}

fn parse_pattern_call(
    text: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<(SpawnPattern, f64, u32, u32), DslError> {
    let (kind, rest) = text.split_once('(').ok_or_else(|| DslError::Parse {
        line,
        message: format!("expected shape call '<point|ring|fan|spiral|sphere|line|polygon|star|helix|grid>(...)', found '{text}'"),
    })?;
    let args_str = rest.strip_suffix(')').ok_or_else(|| DslError::Parse {
        line,
        message: format!("missing closing ')' in shape '{text}'"),
    })?;

    let mut t_birth = 0.0;
    let mut collision_group = 1u32;
    let mut collision_mask = 0u32;
    let mut pairs: Vec<(&str, &str)> = Vec::new();
    if !args_str.trim().is_empty() {
        for arg in split_top_level(args_str, ',') {
            let arg = arg.trim();
            if arg.is_empty() {
                continue;
            }
            let (k, v) = arg.split_once(':').ok_or_else(|| DslError::Parse {
                line,
                message: format!("expected 'key: value' in shape args, found '{arg}'"),
            })?;
            let key = k.trim();
            let val = v.trim();
            match key {
                "at" => t_birth = parse_f64(val, line, consts)?,
                "group" => collision_group = parse_u32(val, line, consts)?,
                "mask" => collision_mask = parse_u32(val, line, consts)?,
                _ => pairs.push((key, val)),
            }
        }
    }

    let pattern = match kind.trim() {
        "point" => parse_point_pattern(&pairs, line, consts)?,
        "ring" => parse_ring_pattern(&pairs, line, consts)?,
        "fan" => parse_fan_pattern(&pairs, line, consts)?,
        "sphere" => parse_sphere_pattern(&pairs, line, consts)?,
        "spiral" => parse_spiral_pattern(&pairs, line, consts)?,
        "line" => parse_line_pattern(&pairs, line, consts)?,
        "polygon" => parse_polygon_pattern(&pairs, line, consts)?,
        "star" => parse_star_pattern(&pairs, line, consts)?,
        "helix" => parse_helix_pattern(&pairs, line, consts)?,
        "grid" => parse_grid_pattern(&pairs, line, consts)?,
        other => {
            return Err(DslError::Parse {
                line,
                message: format!(
                    "unknown spawn shape '{other}' (expected point, ring, fan, spiral, sphere, line, polygon, star, helix, or grid)"
                ),
            });
        }
    };
    Ok((pattern, t_birth, collision_group, collision_mask))
}

fn parse_point_pattern(
    pairs: &[(&str, &str)],
    line: usize,
    consts: &ConstEnv,
) -> Result<SpawnPattern, DslError> {
    let (mut x, mut y, mut z, mut yaw_deg, mut pitch_deg) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for &(k, v) in pairs {
        match k {
            "x" => x = parse_f64(v, line, consts)?,
            "y" => y = parse_f64(v, line, consts)?,
            "z" => z = parse_f64(v, line, consts)?,
            "yaw" => yaw_deg = parse_f64(v, line, consts)?,
            "pitch" => pitch_deg = parse_f64(v, line, consts)?,
            other => {
                return Err(DslError::Parse {
                    line,
                    message: format!("unknown point argument '{other}'"),
                });
            }
        }
    }
    Ok(SpawnPattern::Point {
        origin: Vec3::new(x, y, z),
        yaw_deg,
        pitch_deg,
    })
}

fn parse_ring_pattern(
    pairs: &[(&str, &str)],
    line: usize,
    consts: &ConstEnv,
) -> Result<SpawnPattern, DslError> {
    let (mut radius, mut phase_deg, mut tilt_deg) = (0.0, 0.0, 0.0);
    for &(k, v) in pairs {
        match k {
            "radius" => radius = parse_f64(v, line, consts)?,
            "phase" => phase_deg = parse_f64(v, line, consts)?,
            "tilt" => tilt_deg = parse_f64(v, line, consts)?,
            other => {
                return Err(DslError::Parse {
                    line,
                    message: format!("unknown ring argument '{other}'"),
                });
            }
        }
    }
    Ok(SpawnPattern::Ring {
        radius,
        phase_deg,
        tilt_deg,
    })
}

fn parse_fan_pattern(
    pairs: &[(&str, &str)],
    line: usize,
    consts: &ConstEnv,
) -> Result<SpawnPattern, DslError> {
    let (mut spread_deg, mut radius, mut phase_deg, mut pitch_deg) = (90.0, 0.0, 0.0, 0.0);
    for &(k, v) in pairs {
        match k {
            "spread" => spread_deg = parse_f64(v, line, consts)?,
            "radius" => radius = parse_f64(v, line, consts)?,
            "phase" => phase_deg = parse_f64(v, line, consts)?,
            "pitch" => pitch_deg = parse_f64(v, line, consts)?,
            other => {
                return Err(DslError::Parse {
                    line,
                    message: format!("unknown fan argument '{other}'"),
                });
            }
        }
    }
    Ok(SpawnPattern::Fan {
        spread_deg,
        radius,
        phase_deg,
        pitch_deg,
    })
}

fn parse_sphere_pattern(
    pairs: &[(&str, &str)],
    line: usize,
    consts: &ConstEnv,
) -> Result<SpawnPattern, DslError> {
    let (mut radius, mut phase_deg) = (0.0, 0.0);
    for &(k, v) in pairs {
        match k {
            "radius" => radius = parse_f64(v, line, consts)?,
            "phase" => phase_deg = parse_f64(v, line, consts)?,
            other => {
                return Err(DslError::Parse {
                    line,
                    message: format!("unknown sphere argument '{other}'"),
                });
            }
        }
    }
    Ok(SpawnPattern::Sphere { radius, phase_deg })
}

fn parse_spiral_pattern(
    pairs: &[(&str, &str)],
    line: usize,
    consts: &ConstEnv,
) -> Result<SpawnPattern, DslError> {
    let (mut turns, mut radius_start, mut radius_end, mut dt, mut phase_deg) =
        (1.0, 0.0, 1.0, 0.05, 0.0);
    for &(k, v) in pairs {
        match k {
            "turns" => turns = parse_f64(v, line, consts)?,
            "radius_start" => radius_start = parse_f64(v, line, consts)?,
            "radius_end" => radius_end = parse_f64(v, line, consts)?,
            "dt" => dt = parse_f64(v, line, consts)?,
            "phase" => phase_deg = parse_f64(v, line, consts)?,
            other => {
                return Err(DslError::Parse {
                    line,
                    message: format!("unknown spiral argument '{other}'"),
                });
            }
        }
    }
    Ok(SpawnPattern::Spiral {
        turns,
        radius_start,
        radius_end,
        dt,
        phase_deg,
    })
}

fn parse_line_pattern(
    pairs: &[(&str, &str)],
    line: usize,
    consts: &ConstEnv,
) -> Result<SpawnPattern, DslError> {
    let (mut start, mut end, mut yaw_deg, mut pitch_deg) = (Vec3::ZERO, Vec3::ZERO, 0.0, 0.0);
    for &(k, v) in pairs {
        match k {
            "start" => start = parse_vec3(v, line, consts)?,
            "end" => end = parse_vec3(v, line, consts)?,
            "yaw" => yaw_deg = parse_f64(v, line, consts)?,
            "pitch" => pitch_deg = parse_f64(v, line, consts)?,
            other => {
                return Err(DslError::Parse {
                    line,
                    message: format!("unknown line argument '{other}'"),
                });
            }
        }
    }
    Ok(SpawnPattern::Line {
        start,
        end,
        yaw_deg,
        pitch_deg,
    })
}

fn parse_polygon_pattern(
    pairs: &[(&str, &str)],
    line: usize,
    consts: &ConstEnv,
) -> Result<SpawnPattern, DslError> {
    let (mut sides, mut radius, mut phase_deg, mut tilt_deg) = (6u32, 1.0, 0.0, 0.0);
    for &(k, v) in pairs {
        match k {
            "sides" => sides = parse_u32(v, line, consts)?,
            "radius" => radius = parse_f64(v, line, consts)?,
            "phase" => phase_deg = parse_f64(v, line, consts)?,
            "tilt" => tilt_deg = parse_f64(v, line, consts)?,
            other => {
                return Err(DslError::Parse {
                    line,
                    message: format!("unknown polygon argument '{other}'"),
                });
            }
        }
    }
    if sides < 3 {
        return Err(DslError::Parse {
            line,
            message: format!("polygon requires sides >= 3, found {sides}"),
        });
    }
    Ok(SpawnPattern::Polygon {
        sides,
        radius,
        inner_radius: 0.0,
        phase_deg,
        tilt_deg,
    })
}

fn parse_star_pattern(
    pairs: &[(&str, &str)],
    line: usize,
    consts: &ConstEnv,
) -> Result<SpawnPattern, DslError> {
    let (mut points, mut outer, mut inner, mut phase_deg, mut tilt_deg) = (5u32, 1.5, 0.65, 0.0, 0.0);
    for &(k, v) in pairs {
        match k {
            "points" => points = parse_u32(v, line, consts)?,
            "outer" => outer = parse_f64(v, line, consts)?,
            "inner" => inner = parse_f64(v, line, consts)?,
            "phase" => phase_deg = parse_f64(v, line, consts)?,
            "tilt" => tilt_deg = parse_f64(v, line, consts)?,
            other => {
                return Err(DslError::Parse {
                    line,
                    message: format!("unknown star argument '{other}'"),
                });
            }
        }
    }
    if points < 2 {
        return Err(DslError::Parse {
            line,
            message: format!("star requires points >= 2, found {points}"),
        });
    }
    Ok(SpawnPattern::Polygon {
        sides: points,
        radius: outer,
        inner_radius: inner,
        phase_deg,
        tilt_deg,
    })
}

fn parse_helix_pattern(
    pairs: &[(&str, &str)],
    line: usize,
    consts: &ConstEnv,
) -> Result<SpawnPattern, DslError> {
    let (mut radius, mut height, mut turns, mut dt, mut phase_deg) = (1.5, 4.0, 2.0, 0.03, 0.0);
    for &(k, v) in pairs {
        match k {
            "radius" => radius = parse_f64(v, line, consts)?,
            "height" => height = parse_f64(v, line, consts)?,
            "turns" => turns = parse_f64(v, line, consts)?,
            "dt" => dt = parse_f64(v, line, consts)?,
            "phase" => phase_deg = parse_f64(v, line, consts)?,
            other => {
                return Err(DslError::Parse {
                    line,
                    message: format!("unknown helix argument '{other}'"),
                });
            }
        }
    }
    Ok(SpawnPattern::Helix {
        radius,
        height,
        turns,
        dt,
        phase_deg,
    })
}

fn parse_grid_pattern(
    pairs: &[(&str, &str)],
    line: usize,
    consts: &ConstEnv,
) -> Result<SpawnPattern, DslError> {
    let (mut cols, mut rows, mut spacing_x, mut spacing_y, mut yaw_deg, mut pitch_deg) =
        (3u32, 3u32, 1.0, 1.0, 0.0, 0.0);
    for &(k, v) in pairs {
        match k {
            "cols" => cols = parse_u32(v, line, consts)?,
            "rows" => rows = parse_u32(v, line, consts)?,
            "spacing" => {
                let s = parse_f64(v, line, consts)?;
                spacing_x = s;
                spacing_y = s;
            }
            "spacing_x" => spacing_x = parse_f64(v, line, consts)?,
            "spacing_y" => spacing_y = parse_f64(v, line, consts)?,
            "yaw" => yaw_deg = parse_f64(v, line, consts)?,
            "pitch" => pitch_deg = parse_f64(v, line, consts)?,
            other => {
                return Err(DslError::Parse {
                    line,
                    message: format!("unknown grid argument '{other}'"),
                });
            }
        }
    }
    if cols == 0 || rows == 0 {
        return Err(DslError::Parse {
            line,
            message: format!("grid requires cols >= 1 and rows >= 1, found {cols}x{rows}"),
        });
    }
    Ok(SpawnPattern::Grid {
        cols,
        rows,
        spacing_x,
        spacing_y,
        yaw_deg,
        pitch_deg,
    })
}
