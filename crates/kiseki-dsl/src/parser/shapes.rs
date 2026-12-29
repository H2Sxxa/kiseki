//! Parsers for 2D/3D spawn shapes inside `repeat <count> <shape>(...): <shot>`.

use kiseki_ir::Vec3;

use crate::ast::SpawnPattern;
use crate::error::DslError;
use crate::parser::const_expr::ConstEnv;
use crate::parser::{bind_call_args, parse_f64, parse_u32, parse_vec3, split_top_level};

/// Parses `<shape>(...)`, returning `(SpawnPattern, t_birth, collision_group, collision_mask)`.
pub(crate) fn parse_pattern_call(
    text: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<(SpawnPattern, f64, u32, u32), DslError> {
    let (kind, rest) = text.split_once('(').ok_or_else(|| DslError::Parse {
        line,
        message: format!(
            "expected shape call '<point|ring|fan|spiral|sphere|line|polygon|star|helix|grid>(...)', found '{text}'"
        ),
    })?;
    let args_str = rest.strip_suffix(')').ok_or_else(|| DslError::Parse {
        line,
        message: format!("missing closing ')' in shape '{text}'"),
    })?;

    let shape_kind = kind.trim();
    let param_order: &[&str] = match shape_kind {
        "point" => &["x", "y", "z", "yaw", "pitch", "at", "group", "mask"],
        "ring" => &["radius", "phase", "tilt", "at", "group", "mask"],
        "fan" => &["spread", "radius", "phase", "pitch", "at", "group", "mask"],
        "sphere" => &["radius", "phase", "at", "group", "mask"],
        "spiral" => &[
            "turns",
            "radius_start",
            "radius_end",
            "dt",
            "phase",
            "at",
            "group",
            "mask",
        ],
        "line" => &["start", "end", "yaw", "pitch", "at", "group", "mask"],
        "polygon" => &["sides", "radius", "inner", "phase", "tilt", "at", "group", "mask"],
        "star" => &["points", "outer", "inner", "phase", "tilt", "at", "group", "mask"],
        "helix" => &["radius", "height", "turns", "dt", "phase", "at", "group", "mask"],
        "grid" => &["cols", "rows", "spacing", "yaw", "pitch", "at", "group", "mask"],
        other => {
            return Err(DslError::Parse {
                line,
                message: format!(
                    "unknown spawn shape '{other}' (expected point, ring, fan, spiral, sphere, line, polygon, star, helix, or grid)"
                ),
            });
        }
    };

    let mut t_birth = 0.0;
    let mut collision_group = 1u32;
    let mut collision_mask = 0u32;
    let mut pairs: Vec<(&str, &str)> = Vec::new();
    if !args_str.trim().is_empty() {
        let raw_args: Vec<&str> = split_top_level(args_str, ',')
            .into_iter()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        for (key, val) in bind_call_args(&raw_args, param_order, shape_kind, line)? {
            match key {
                "at" => t_birth = parse_f64(val, line, consts)?,
                "group" => collision_group = parse_u32(val, line, consts)?,
                "mask" => collision_mask = parse_u32(val, line, consts)?,
                _ => pairs.push((key, val)),
            }
        }
    }

    let pattern = match shape_kind {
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
        _ => unreachable!(),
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
