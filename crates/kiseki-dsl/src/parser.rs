//! Minimal line-structured parser for `.dmk` shot and `repeat ring` declarations.

use kiseki_ir::Vec3;

use crate::ast::{DmkModule, RepeatRingDecl, SdfExpr, ShotDecl, TrajectoryExpr};
use crate::error::DslError;

/// Parses a `.dmk` source string into a [`DmkModule`] AST.
pub fn parse_dmk(source: &str) -> Result<DmkModule, DslError> {
    let lines: Vec<(usize, &str)> = source
        .lines()
        .enumerate()
        .map(|(i, raw)| (i + 1, strip_comment(raw).trim()))
        .collect();

    let mut idx = 0;
    let mut shots = Vec::new();
    let mut emissions = Vec::new();

    while idx < lines.len() {
        let (line_no, text) = lines[idx];
        if text.is_empty() {
            idx += 1;
            continue;
        }
        if text.starts_with("shot ") {
            let (shot, next_idx) = parse_shot_block(&lines, idx)?;
            shots.push(shot);
            idx = next_idx;
        } else if text.starts_with("repeat ") {
            let (repeat, next_idx) = parse_repeat_block(&lines, idx)?;
            emissions.push(repeat);
            idx = next_idx;
        } else {
            return Err(DslError::Parse {
                line: line_no,
                message: format!("unexpected top-level declaration: '{text}'"),
            });
        }
    }

    Ok(DmkModule { shots, emissions })
}

fn strip_comment(line: &str) -> &str {
    match line.find("//") {
        Some(pos) => &line[..pos],
        None => line,
    }
}

fn parse_shot_block(lines: &[(usize, &str)], start_idx: usize) -> Result<(ShotDecl, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let rest = header
        .strip_prefix("shot ")
        .and_then(|s| s.strip_suffix('{'))
        .map(str::trim)
        .ok_or_else(|| DslError::Parse {
            line: header_line,
            message: "expected 'shot <name> {'".to_string(),
        })?;
    if rest.is_empty() || rest.contains(char::is_whitespace) {
        return Err(DslError::Parse {
            line: header_line,
            message: format!("invalid shot identifier '{rest}'"),
        });
    }
    let name = rest.to_string();

    let mut trajectory: Option<TrajectoryExpr> = None;
    let mut sdf: Option<SdfExpr> = None;
    let mut bounding_radius: Option<f64> = None;
    let mut lifetime: f64 = 5.0;
    let mut color_rgba: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
    let mut emissive: f32 = 1.0;
    let mut atlas_id: u32 = 0;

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
        let (key, value) = text.split_once(':').ok_or_else(|| DslError::Parse {
            line: line_no,
            message: format!("expected 'key: value' inside shot '{name}'"),
        })?;
        let key = key.trim();
        let value = value.trim();
        match key {
            "trajectory" => trajectory = Some(parse_trajectory_expr(value, line_no)?),
            "sdf" => sdf = Some(parse_sdf_expr(value, line_no)?),
            "radius" => bounding_radius = Some(parse_f64(value, line_no)?),
            "lifetime" => lifetime = parse_f64(value, line_no)?,
            "color" => color_rgba = parse_rgba(value, line_no)?,
            "emissive" => emissive = parse_f32(value, line_no)?,
            "atlas" => atlas_id = parse_u32(value, line_no)?,
            _ => {
                return Err(DslError::Parse {
                    line: line_no,
                    message: format!("unknown shot field '{key}'"),
                });
            }
        }
    }

    if !closed {
        return Err(DslError::Parse {
            line: header_line,
            message: format!("unclosed shot block '{name}'"),
        });
    }

    let trajectory = trajectory.ok_or_else(|| DslError::MissingField {
        shot: name.clone(),
        field: "trajectory",
    })?;
    let sdf = sdf.ok_or_else(|| DslError::MissingField {
        shot: name.clone(),
        field: "sdf",
    })?;

    Ok((
        ShotDecl {
            name,
            line: header_line,
            trajectory,
            sdf,
            bounding_radius,
            lifetime,
            color_rgba,
            emissive,
            atlas_id,
        },
        idx,
    ))
}

fn parse_repeat_block(
    lines: &[(usize, &str)],
    start_idx: usize,
) -> Result<(RepeatRingDecl, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let rest = header
        .strip_prefix("repeat ")
        .and_then(|s| s.strip_suffix('{'))
        .map(str::trim)
        .ok_or_else(|| DslError::Parse {
            line: header_line,
            message: "expected 'repeat <count> ring(...) {'".to_string(),
        })?;

    let (count_str, ring_part) = rest.split_once(char::is_whitespace).ok_or_else(|| DslError::Parse {
        line: header_line,
        message: "expected repeat count followed by 'ring(...)'".to_string(),
    })?;
    let count = parse_u32(count_str.trim(), header_line)?;
    let ring_args = ring_part
        .trim()
        .strip_prefix("ring(")
        .and_then(|s| s.strip_suffix(')'))
        .ok_or_else(|| DslError::Parse {
            line: header_line,
            message: "expected 'ring(radius: ..., t_birth: ...)'".to_string(),
        })?;

    let mut radius = 0.0;
    let mut t_birth = 0.0;
    let mut collision_group = 1u32;
    let mut collision_mask = 0u32;

    if !ring_args.trim().is_empty() {
        for arg in split_top_level(ring_args, ',') {
            let (k, v) = arg.split_once(':').ok_or_else(|| DslError::Parse {
                line: header_line,
                message: format!("expected 'key: value' in ring args, found '{arg}'"),
            })?;
            match k.trim() {
                "radius" => radius = parse_f64(v.trim(), header_line)?,
                "t_birth" => t_birth = parse_f64(v.trim(), header_line)?,
                "group" => collision_group = parse_u32(v.trim(), header_line)?,
                "mask" => collision_mask = parse_u32(v.trim(), header_line)?,
                other => {
                    return Err(DslError::Parse {
                        line: header_line,
                        message: format!("unknown ring argument '{other}'"),
                    });
                }
            }
        }
    }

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
        if let Some(inner) = text.strip_prefix("alt(").and_then(|s| s.strip_suffix(')')) {
            for item in split_top_level(inner, ',') {
                let trimmed = item.trim();
                if !trimmed.is_empty() {
                    branches.push(trimmed.to_string());
                }
            }
        } else if let Some(inner) = text.strip_prefix("emit(").and_then(|s| s.strip_suffix(')')) {
            let trimmed = inner.trim();
            if !trimmed.is_empty() {
                branches.push(trimmed.to_string());
            }
        } else {
            return Err(DslError::Parse {
                line: line_no,
                message: format!("expected 'alt(...)' or 'emit(...)' inside repeat block, found '{text}'"),
            });
        }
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
        RepeatRingDecl {
            line: header_line,
            count,
            radius,
            t_birth,
            collision_group,
            collision_mask,
            branches,
        },
        idx,
    ))
}

fn parse_trajectory_expr(text: &str, line: usize) -> Result<TrajectoryExpr, DslError> {
    if let Some(inner) = text.strip_prefix("static(").and_then(|s| s.strip_suffix(')')) {
        let origin = parse_vec3(inner, line)?;
        return Ok(TrajectoryExpr::Static { origin });
    }
    if let Some(inner) = text.strip_prefix("linear(").and_then(|s| s.strip_suffix(')')) {
        let parts = split_top_level(inner, ';');
        if parts.len() != 2 {
            return Err(DslError::Parse {
                line,
                message: "linear(...) requires 'origin; velocity'".to_string(),
            });
        }
        return Ok(TrajectoryExpr::Linear {
            origin: parse_vec3(parts[0], line)?,
            velocity: parse_vec3(parts[1], line)?,
        });
    }
    if let Some(inner) = text.strip_prefix("accel(").and_then(|s| s.strip_suffix(')')) {
        let parts = split_top_level(inner, ';');
        if parts.len() != 3 {
            return Err(DslError::Parse {
                line,
                message: "accel(...) requires 'origin; velocity; acceleration'".to_string(),
            });
        }
        return Ok(TrajectoryExpr::ConstantAcceleration {
            origin: parse_vec3(parts[0], line)?,
            velocity: parse_vec3(parts[1], line)?,
            acceleration: parse_vec3(parts[2], line)?,
        });
    }
    Err(DslError::Parse {
        line,
        message: format!("unknown trajectory expression '{text}'"),
    })
}

fn parse_sdf_expr(text: &str, line: usize) -> Result<SdfExpr, DslError> {
    let text = text.trim();
    if let Some(inner) = text.strip_prefix("sphere(").and_then(|s| s.strip_suffix(')')) {
        return Ok(SdfExpr::Sphere {
            radius: parse_f64(inner.trim(), line)?,
        });
    }
    if let Some(inner) = text.strip_prefix("capsule(").and_then(|s| s.strip_suffix(')')) {
        let parts = split_top_level(inner, ';');
        if parts.len() != 3 {
            return Err(DslError::Parse {
                line,
                message: "capsule(...) requires 'start; end; radius'".to_string(),
            });
        }
        return Ok(SdfExpr::Capsule {
            start: parse_vec3(parts[0], line)?,
            end: parse_vec3(parts[1], line)?,
            radius: parse_f64(parts[2].trim(), line)?,
        });
    }
    if let Some(inner) = text.strip_prefix("union(").and_then(|s| s.strip_suffix(')')) {
        let args = split_top_level(inner, ',');
        if args.len() != 2 {
            return Err(DslError::Parse {
                line,
                message: "union(a, b) requires 2 arguments".to_string(),
            });
        }
        return Ok(SdfExpr::Union {
            a: Box::new(parse_sdf_expr(args[0], line)?),
            b: Box::new(parse_sdf_expr(args[1], line)?),
        });
    }
    if let Some(inner) = text
        .strip_prefix("smooth_union(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let args = split_top_level(inner, ',');
        if args.len() != 3 {
            return Err(DslError::Parse {
                line,
                message: "smooth_union(a, b, k) requires 3 arguments".to_string(),
            });
        }
        return Ok(SdfExpr::SmoothUnion {
            a: Box::new(parse_sdf_expr(args[0], line)?),
            b: Box::new(parse_sdf_expr(args[1], line)?),
            k: parse_f64(args[2].trim(), line)?,
        });
    }
    if let Some(inner) = text
        .strip_prefix("domain_scale(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let args = split_top_level(inner, ',');
        if args.len() != 2 {
            return Err(DslError::Parse {
                line,
                message: "domain_scale(child, factor) requires 2 arguments".to_string(),
            });
        }
        return Ok(SdfExpr::DomainScale {
            child: Box::new(parse_sdf_expr(args[0], line)?),
            factor: parse_f64(args[1].trim(), line)?,
        });
    }
    if let Some(inner) = text
        .strip_prefix("output_scale(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let args = split_top_level(inner, ',');
        if args.len() != 2 {
            return Err(DslError::Parse {
                line,
                message: "output_scale(child, factor) requires 2 arguments".to_string(),
            });
        }
        return Ok(SdfExpr::OutputScale {
            child: Box::new(parse_sdf_expr(args[0], line)?),
            factor: parse_f64(args[1].trim(), line)?,
        });
    }
    if let Some(inner) = text.strip_prefix("warp(").and_then(|s| s.strip_suffix(')')) {
        let args = split_top_level(inner, ',');
        if args.len() == 1 {
            return Ok(SdfExpr::Warp {
                child: Box::new(parse_sdf_expr(args[0], line)?),
                explicit_bound: None,
            });
        }
        if args.len() == 2 {
            let bound_str = args[1]
                .trim()
                .strip_prefix("bound:")
                .ok_or_else(|| DslError::Parse {
                    line,
                    message: "warp second argument must be 'bound: <L>'".to_string(),
                })?;
            return Ok(SdfExpr::Warp {
                child: Box::new(parse_sdf_expr(args[0], line)?),
                explicit_bound: Some(parse_f64(bound_str.trim(), line)?),
            });
        }
        return Err(DslError::Parse {
            line,
            message: "warp(...) requires 1 or 2 arguments".to_string(),
        });
    }

    Err(DslError::Parse {
        line,
        message: format!("unknown SDF expression '{text}'"),
    })
}

/// Splits `input` by `delim` only at parenthesis depth 0.
fn split_top_level(input: &str, delim: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in input.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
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

fn parse_vec3(text: &str, line: usize) -> Result<Vec3, DslError> {
    let coords = split_top_level(text, ',');
    if coords.len() != 3 {
        return Err(DslError::Parse {
            line,
            message: format!("expected 3 vector components, found '{text}'"),
        });
    }
    Ok(Vec3::new(
        parse_f64(coords[0].trim(), line)?,
        parse_f64(coords[1].trim(), line)?,
        parse_f64(coords[2].trim(), line)?,
    ))
}

fn parse_rgba(text: &str, line: usize) -> Result<[f32; 4], DslError> {
    let comps = split_top_level(text, ',');
    if comps.len() != 4 {
        return Err(DslError::Parse {
            line,
            message: format!("expected 4 RGBA components, found '{text}'"),
        });
    }
    Ok([
        parse_f32(comps[0].trim(), line)?,
        parse_f32(comps[1].trim(), line)?,
        parse_f32(comps[2].trim(), line)?,
        parse_f32(comps[3].trim(), line)?,
    ])
}

fn parse_f64(text: &str, line: usize) -> Result<f64, DslError> {
    text.parse::<f64>().map_err(|_| DslError::Parse {
        line,
        message: format!("invalid f64 literal '{text}'"),
    })
}

fn parse_f32(text: &str, line: usize) -> Result<f32, DslError> {
    text.parse::<f32>().map_err(|_| DslError::Parse {
        line,
        message: format!("invalid f32 literal '{text}'"),
    })
}

fn parse_u32(text: &str, line: usize) -> Result<u32, DslError> {
    text.parse::<u32>().map_err(|_| DslError::Parse {
        line,
        message: format!("invalid u32 literal '{text}'"),
    })
}
