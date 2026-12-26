//! Parser for `.dmk` `emitter`, `pattern`, `phase`, `repeat`, and 2D/3D spawn pattern calls.

use kiseki_ir::{PoseMode, Vec3};

use crate::ast::{EmissionDecl, EmitterDecl, PatternDecl, PhaseDecl, PhaseEmitDecl, SpawnPattern};
use crate::error::DslError;
use crate::parser::const_expr::ConstEnv;
use crate::parser::{
    ShotEnv, parse_f64, parse_named_block_header, parse_u32, parse_vec3, resolve_shot_ref,
    split_top_level,
};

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
) -> Result<(PatternDecl, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let name = parse_named_block_header(header, "pattern", header_line)?.to_string();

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
            let (phase, next_idx) = parse_phase_block(lines, idx, consts)?;
            phases.push(phase);
            idx = next_idx;
        } else if let Some(rest) = text.strip_prefix("emit ") {
            emits.push(parse_phase_emit(rest.trim(), line_no, consts)?);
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
                    "expected 'pose:', 'emit <target>(...)', or 'phase <name> {{ ... }}' inside pattern '{name}', found '{text}'"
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
) -> Result<(PhaseDecl, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let name = parse_named_block_header(header, "phase", header_line)?.to_string();

    let mut emits = Vec::new();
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
        if let Some(rest) = text.strip_prefix("emit ") {
            emits.push(parse_phase_emit(rest.trim(), line_no, consts)?);
        } else {
            return Err(DslError::Parse {
                line: line_no,
                message: format!(
                    "expected 'emit <emitter>(...)' inside phase '{name}', found '{text}'"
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

fn parse_phase_emit(
    text: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<PhaseEmitDecl, DslError> {
    let mut t_start = 0.0;
    let mut repeat_count = 1u32;
    let mut every = 0.0;
    let mut phase_deg = 0.0;
    let mut phase_step_deg = 0.0;

    let emitter = if let Some((name, rest)) = text.split_once('(') {
        let args = rest.strip_suffix(')').ok_or_else(|| DslError::Parse {
            line,
            message: format!("missing closing ')' in phase emit '{text}'"),
        })?;
        if !args.trim().is_empty() {
            for arg in split_top_level(args, ',') {
                let arg = arg.trim();
                if arg.is_empty() {
                    continue;
                }
                let (k, v) = arg.split_once(':').ok_or_else(|| DslError::Parse {
                    line,
                    message: format!("expected 'key: value' in emit args, found '{arg}'"),
                })?;
                match k.trim() {
                    "at" => t_start = parse_f64(v.trim(), line, consts)?,
                    "repeat" => repeat_count = parse_u32(v.trim(), line, consts)?,
                    "every" => every = parse_f64(v.trim(), line, consts)?,
                    "phase" => phase_deg = parse_f64(v.trim(), line, consts)?,
                    "phase_step" => phase_step_deg = parse_f64(v.trim(), line, consts)?,
                    other => {
                        return Err(DslError::Parse {
                            line,
                            message: format!("unknown phase emit argument '{other}'"),
                        });
                    }
                }
            }
        }
        name.trim().to_string()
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
