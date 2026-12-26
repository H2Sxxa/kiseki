//! Parser for `.dmk` `emitter`, `pattern`, `phase`, `repeat`, and 2D/3D spawn pattern calls.

use kiseki_ir::{PoseMode, Vec3};

use crate::ast::{EmissionDecl, EmitterDecl, PatternDecl, PhaseDecl, PhaseEmitDecl, SpawnPattern};
use crate::error::DslError;
use crate::parser::const_expr::{ConstEnv, ConstVal};
use crate::parser::{
    ShotEnv, parse_f64, parse_local_let_decl, parse_named_block_header, parse_u32, parse_vec3,
    resolve_shot_ref, split_top_level,
};

const MAX_FOR_ITERATIONS: i64 = 4096;

pub(crate) fn parse_emitter_block(
    lines: &[(usize, &str)],
    start_idx: usize,
    consts: &ConstEnv,
    shot_env: &mut ShotEnv<'_>,
) -> Result<(EmitterDecl, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let name = parse_named_block_header(header, "emitter", header_line)?.to_string();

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
        if text.starts_with("repeat ") {
            let (emission, next_idx) = parse_repeat_block(lines, idx, consts, shot_env)?;
            emissions.push(emission);
            idx = next_idx;
        } else {
            return Err(DslError::Parse {
                line: line_no,
                message: format!(
                    "expected 'repeat <count> <pattern>(...) {{' inside emitter '{name}', found '{text}'"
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

pub(crate) fn parse_pattern_block(
    lines: &[(usize, &str)],
    start_idx: usize,
    consts: &ConstEnv,
    shot_env: &mut ShotEnv<'_>,
) -> Result<(PatternDecl, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let name = parse_named_block_header(header, "pattern", header_line)?.to_string();

    let mut local_consts = consts.clone();
    let mut pose = PoseMode::Look;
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
            let (phase, next_idx) = parse_phase_block(lines, idx, &local_consts, shot_env)?;
            phases.push(phase);
            idx = next_idx;
        } else if let Some(rest) = text.strip_prefix("let ") {
            parse_local_let_decl(rest.trim(), line_no, &mut local_consts)?;
            idx += 1;
        } else if text.starts_with("for ") {
            idx = parse_for_block(lines, idx, &local_consts, shot_env, &mut emits)?;
        } else if let Some(rest) = text.strip_prefix("emit ") {
            emits.push(parse_phase_emit(rest.trim(), line_no, &local_consts, shot_env)?);
            idx += 1;
        } else if let Some(rest) = text.strip_prefix("pose:") {
            pose = match rest.trim() {
                "look" => PoseMode::Look,
                "horizontal" => PoseMode::Horizontal,
                "world" => PoseMode::World,
                other => {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: format!(
                            "unknown pose mode '{other}' (expected 'look', 'horizontal', or 'world')"
                        ),
                    });
                }
            };
            idx += 1;
        } else {
            return Err(DslError::Parse {
                line: line_no,
                message: format!(
                    "expected 'pose:', 'let', 'for', 'emit <target>(...)', or 'phase <name> {{ ... }}' inside pattern '{name}', found '{text}'"
                ),
            });
        }
    }

    if !closed {
        return Err(DslError::Parse {
            line: header_line,
            message: format!("unclosed pattern block '{name}'"),
        });
    }

    Ok((
        PatternDecl {
            name,
            line: header_line,
            pose,
            emits,
            phases,
        },
        idx,
    ))
}

fn parse_phase_block(
    lines: &[(usize, &str)],
    start_idx: usize,
    consts: &ConstEnv,
    shot_env: &mut ShotEnv<'_>,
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
            parse_local_let_decl(rest.trim(), line_no, &mut local_consts)?;
            idx += 1;
        } else if text.starts_with("for ") {
            idx = parse_for_block(lines, idx, &local_consts, shot_env, &mut emits)?;
        } else if let Some(rest) = text.strip_prefix("emit ") {
            emits.push(parse_phase_emit(rest.trim(), line_no, &local_consts, shot_env)?);
            idx += 1;
        } else {
            return Err(DslError::Parse {
                line: line_no,
                message: format!(
                    "expected 'let', 'for', or 'emit <target>(...)' inside phase '{name}', found '{text}'"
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

fn parse_for_block(
    lines: &[(usize, &str)],
    start_idx: usize,
    consts: &ConstEnv,
    shot_env: &mut ShotEnv<'_>,
    out_emits: &mut Vec<PhaseEmitDecl>,
) -> Result<usize, DslError> {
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
    for iter_val in start_i..end_i {
        let mut iter_consts = consts.clone();
        iter_consts.insert(var.to_owned(), ConstVal::Scalar(iter_val as f64));
        let mut body_idx = start_idx + 1;
        while body_idx < close_idx {
            let (line_no, text) = lines[body_idx];
            if text.is_empty() {
                body_idx += 1;
                continue;
            }
            if let Some(let_rest) = text.strip_prefix("let ") {
                parse_local_let_decl(let_rest.trim(), line_no, &mut iter_consts)?;
                body_idx += 1;
            } else if text.starts_with("for ") {
                body_idx = parse_for_block(lines, body_idx, &iter_consts, shot_env, out_emits)?;
            } else if let Some(emit_rest) = text.strip_prefix("emit ") {
                out_emits.push(parse_phase_emit(
                    emit_rest.trim(),
                    line_no,
                    &iter_consts,
                    shot_env,
                )?);
                body_idx += 1;
            } else {
                return Err(DslError::Parse {
                    line: line_no,
                    message: format!(
                        "expected 'let', 'for', or 'emit' inside for loop, found '{text}'"
                    ),
                });
            }
        }
    }

    Ok(close_idx + 1)
}

fn parse_phase_emit(
    text: &str,
    line: usize,
    consts: &ConstEnv,
    shot_env: &mut ShotEnv<'_>,
) -> Result<PhaseEmitDecl, DslError> {
    let mut t_start = 0.0;
    let mut repeat_count = 1u32;
    let mut every = 0.0;
    let mut phase_deg = 0.0;
    let mut phase_step_deg = 0.0;
    let mut origin = Vec3::ZERO;
    let mut yaw_deg = 0.0;
    let mut pitch_deg = 0.0;

    let emitter = if let Some((name_raw, rest)) = text.split_once('(') {
        let raw_name = name_raw.trim();
        let args = rest.strip_suffix(')').ok_or_else(|| DslError::Parse {
            line,
            message: format!("missing closing ')' in phase emit '{text}'"),
        })?;
        let is_param_shot = shot_env.templates.contains_key(raw_name);
        let mut shot_args: Vec<&str> = Vec::new();
        if !args.trim().is_empty() {
            for arg in split_top_level(args, ',') {
                let arg = arg.trim();
                if arg.is_empty() {
                    continue;
                }
                if let Some((k, v)) = arg.split_once(':') {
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
                            if is_param_shot {
                                shot_args.push(arg);
                            } else {
                                return Err(DslError::Parse {
                                    line,
                                    message: format!("unknown phase emit argument '{other}'"),
                                });
                            }
                        }
                    }
                } else if is_param_shot {
                    shot_args.push(arg);
                } else {
                    return Err(DslError::Parse {
                        line,
                        message: format!("expected 'key: value' in emit args, found '{arg}'"),
                    });
                }
            }
        }
        if is_param_shot {
            let call_expr = format!("{raw_name}({})", shot_args.join(", "));
            resolve_shot_ref(&call_expr, line, consts, shot_env)?
        } else {
            raw_name.to_string()
        }
    } else {
        text.trim().to_string()
    };

    if emitter.is_empty() || emitter.contains(char::is_whitespace) {
        return Err(DslError::Parse {
            line,
            message: format!("invalid emitter reference '{emitter}'"),
        });
    }
    if repeat_count == 0 {
        return Err(DslError::Parse {
            line,
            message: "phase emit 'repeat' count must be >= 1".to_string(),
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

pub(crate) fn parse_repeat_block(
    lines: &[(usize, &str)],
    start_idx: usize,
    consts: &ConstEnv,
    shot_env: &mut ShotEnv<'_>,
) -> Result<(EmissionDecl, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let after_kw = header.strip_prefix("repeat ").ok_or_else(|| DslError::Parse {
        line: header_line,
        message: "expected 'repeat <count> <pattern>(...) {' or 'repeat <count> <pattern>(...): <shot>'"
            .to_string(),
    })?;

    // Support concise single-line form: `repeat 24 ring(radius: 1.2): orb` or `: alt(a, b)`
    if !after_kw.ends_with('{') {
        let (head_part, body_part) =
            split_top_level_once(after_kw, ':').ok_or_else(|| DslError::Parse {
                line: header_line,
                message:
                    "expected 'repeat <count> <pattern>(...) {' or 'repeat <count> <pattern>(...): <shot>'"
                        .to_string(),
            })?;
        let (count_str, pattern_part) = head_part
            .trim()
            .split_once(char::is_whitespace)
            .ok_or_else(|| DslError::Parse {
                line: header_line,
                message: "expected repeat count followed by '<pattern>(...)'".to_string(),
            })?;
        let count = parse_u32(count_str.trim(), header_line, consts)?;
        let (pattern, t_birth, collision_group, collision_mask) =
            parse_pattern_call(pattern_part.trim(), header_line, consts)?;
        let mut branches = Vec::new();
        parse_repeat_branch_stmt(body_part.trim(), header_line, &mut branches, true, consts, shot_env)?;
        return Ok((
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
        ));
    }

    let rest = after_kw
        .strip_suffix('{')
        .map(str::trim)
        .ok_or_else(|| DslError::Parse {
            line: header_line,
            message: "expected 'repeat <count> <pattern>(...) {'".to_string(),
        })?;

    let (count_str, pattern_part) =
        rest.split_once(char::is_whitespace)
            .ok_or_else(|| DslError::Parse {
                line: header_line,
                message: "expected repeat count followed by '<pattern>(...)'".to_string(),
            })?;
    let count = parse_u32(count_str.trim(), header_line, consts)?;
    let (pattern, t_birth, collision_group, collision_mask) =
        parse_pattern_call(pattern_part.trim(), header_line, consts)?;

    let mut branches = Vec::new();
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
        parse_repeat_branch_stmt(text, line_no, &mut branches, false, consts, shot_env)?;
    }

    if !closed {
        return Err(DslError::Parse {
            line: header_line,
            message: "unclosed repeat block".to_string(),
        });
    }
    if branches.is_empty() {
        return Err(DslError::Parse {
            line: header_line,
            message: "repeat block must specify at least one shot branch".to_string(),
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
        idx,
    ))
}

fn split_top_level_once(input: &str, delim: char) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    for (idx, ch) in input.char_indices() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            c if c == delim && depth == 0 => {
                return Some((&input[..idx], &input[idx + ch.len_utf8()..]));
            }
            _ => {}
        }
    }
    None
}

fn parse_repeat_branch_stmt(
    text: &str,
    line_no: usize,
    branches: &mut Vec<String>,
    allow_bare_shot: bool,
    consts: &ConstEnv,
    shot_env: &mut ShotEnv<'_>,
) -> Result<(), DslError> {
    if let Some(inner) = text.strip_prefix("alt(").and_then(|s| s.strip_suffix(')')) {
        for item in split_top_level(inner, ',') {
            let trimmed = item.trim();
            if !trimmed.is_empty() {
                branches.push(resolve_shot_ref(trimmed, line_no, consts, shot_env)?);
            }
        }
        return Ok(());
    }
    if let Some(inner) = text.strip_prefix("emit(").and_then(|s| s.strip_suffix(')')) {
        let trimmed = inner.trim();
        if !trimmed.is_empty() {
            branches.push(resolve_shot_ref(trimmed, line_no, consts, shot_env)?);
        }
        return Ok(());
    }
    if allow_bare_shot && !text.is_empty() {
        if text.contains('(') && text.ends_with(')') {
            branches.push(resolve_shot_ref(text, line_no, consts, shot_env)?);
            return Ok(());
        }
        if !text.contains(char::is_whitespace) && !text.contains('(') {
            branches.push(text.to_string());
            return Ok(());
        }
    }
    Err(DslError::Parse {
        line: line_no,
        message: format!("expected 'alt(...)' or 'emit(...)' inside repeat block, found '{text}'"),
    })
}

fn parse_pattern_call(
    text: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<(SpawnPattern, f64, u32, u32), DslError> {
    let (kind, rest) = text.split_once('(').ok_or_else(|| DslError::Parse {
        line,
        message: format!("expected pattern call '<point|ring|fan|spiral|sphere>(...)', found '{text}'"),
    })?;
    let args_str = rest.strip_suffix(')').ok_or_else(|| DslError::Parse {
        line,
        message: format!("missing closing ')' in pattern '{text}'"),
    })?;

    let mut t_birth = 0.0;
    let mut collision_group = 1u32;
    let mut collision_mask = 0u32;
    let mut pairs: Vec<(&str, &str)> = Vec::new();
    if !args_str.trim().is_empty() {
        for arg in split_top_level(args_str, ',') {
            let (k, v) = arg.split_once(':').ok_or_else(|| DslError::Parse {
                line,
                message: format!("expected 'key: value' in pattern args, found '{arg}'"),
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
                    "unknown spawn pattern '{other}' (expected point, ring, fan, spiral, sphere, line, polygon, star, helix, or grid)"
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
    let (mut sides, mut radius, mut inner, mut phase_deg, mut tilt_deg) =
        (5u32, 1.0, None::<f64>, 0.0, 0.0);
    for &(k, v) in pairs {
        match k {
            "sides" => sides = parse_u32(v, line, consts)?,
            "radius" => radius = parse_f64(v, line, consts)?,
            "inner" => inner = Some(parse_f64(v, line, consts)?),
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
        inner_radius: inner.unwrap_or(radius),
        phase_deg,
        tilt_deg,
    })
}

fn parse_star_pattern(
    pairs: &[(&str, &str)],
    line: usize,
    consts: &ConstEnv,
) -> Result<SpawnPattern, DslError> {
    let (mut points, mut outer, mut inner, mut phase_deg, mut tilt_deg) =
        (5u32, 2.0, None::<f64>, 0.0, 0.0);
    for &(k, v) in pairs {
        match k {
            "points" | "sides" => points = parse_u32(v, line, consts)?,
            "outer" | "radius" => outer = parse_f64(v, line, consts)?,
            "inner" => inner = Some(parse_f64(v, line, consts)?),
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
    if points < 3 {
        return Err(DslError::Parse {
            line,
            message: format!("star requires points >= 3, found {points}"),
        });
    }
    Ok(SpawnPattern::Polygon {
        sides: points,
        radius: outer,
        inner_radius: inner.unwrap_or(outer * 0.4),
        phase_deg,
        tilt_deg,
    })
}

fn parse_helix_pattern(
    pairs: &[(&str, &str)],
    line: usize,
    consts: &ConstEnv,
) -> Result<SpawnPattern, DslError> {
    let (mut radius, mut height, mut turns, mut dt, mut phase_deg) = (1.5, 4.0, 2.0, 0.0, 0.0);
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
            message: "grid requires cols >= 1 and rows >= 1".to_owned(),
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
