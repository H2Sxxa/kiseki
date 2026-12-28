//! Parser for semicolon-free v1 `.dmk` analytical trajectory and SDF expressions.

use kiseki_ir::Vec3;

use crate::ast::{SdfExpr, TrajectoryExpr};
use crate::error::DslError;
use crate::parser::const_expr::ConstEnv;
use crate::parser::{parse_f64, parse_vec3, split_top_level};

pub(crate) fn parse_trajectory_expr(
    text: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<TrajectoryExpr, DslError> {
    let text = text.trim();
    if let Some(inner) = text.strip_prefix("static(").and_then(|s| s.strip_suffix(')')) {
        return parse_static_expr(inner.trim(), line, consts);
    }
    if let Some(inner) = text.strip_prefix("linear(").and_then(|s| s.strip_suffix(')')) {
        return parse_linear_expr(inner.trim(), line, consts);
    }
    if let Some(inner) = text.strip_prefix("accel(").and_then(|s| s.strip_suffix(')')) {
        return parse_accel_expr(inner.trim(), line, consts);
    }
    if let Some(inner) = text.strip_prefix("arc(").and_then(|s| s.strip_suffix(')')) {
        return parse_arc_expr(inner.trim(), line, consts);
    }
    if let Some(inner) = text.strip_prefix("spline(").and_then(|s| s.strip_suffix(')')) {
        return parse_spline_expr(inner.trim(), line, consts);
    }
    if let Some(inner) = text.strip_prefix("wave(").and_then(|s| s.strip_suffix(')')) {
        return parse_wave_expr(inner.trim(), line, consts);
    }
    Err(DslError::Parse {
        line,
        message: format!("unknown trajectory expression '{text}'"),
    })
}

fn parse_static_expr(
    inner: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<TrajectoryExpr, DslError> {
    if inner.is_empty() {
        return Ok(TrajectoryExpr::Static { origin: Vec3::ZERO });
    }
    let val = if let Some((k, v)) = inner.split_once(':') {
        if k.trim() != "origin" {
            return Err(DslError::Parse {
                line,
                message: format!("unknown static(...) argument '{}'", k.trim()),
            });
        }
        v.trim()
    } else {
        inner
    };
    Ok(TrajectoryExpr::Static {
        origin: parse_vec3(val, line, consts)?,
    })
}

fn parse_linear_expr(
    inner: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<TrajectoryExpr, DslError> {
    let args: Vec<&str> = split_top_level(inner, ',')
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if args.is_empty() {
        return Err(DslError::Parse {
            line,
            message: "linear(...) requires a speed, velocity vector '(vx, vy, vz)', or named args"
                .to_owned(),
        });
    }
    // Single positional shorthand: `linear(7.5)`, `linear((7.5, 0, 0))`, or `linear(vel_vec)`
    if args.len() == 1 && !args[0].contains(':') {
        let velocity = if let Ok(v) = parse_vec3(args[0], line, consts) {
            v
        } else {
            let speed = parse_f64(args[0], line, consts)?;
            Vec3::new(speed, 0.0, 0.0)
        };
        return Ok(TrajectoryExpr::Linear {
            origin: Vec3::ZERO,
            velocity,
        });
    }
    let mut origin = Vec3::ZERO;
    let mut velocity: Option<Vec3> = None;
    for arg in args {
        let (k, v) = arg.split_once(':').ok_or_else(|| DslError::Parse {
            line,
            message: format!("expected 'key: value' in linear(...), found '{arg}'"),
        })?;
        match k.trim() {
            "origin" => origin = parse_vec3(v.trim(), line, consts)?,
            "vel" => velocity = Some(parse_vec3(v.trim(), line, consts)?),
            "speed" => {
                let s = parse_f64(v.trim(), line, consts)?;
                velocity = Some(Vec3::new(s, 0.0, 0.0));
            }
            other => {
                return Err(DslError::Parse {
                    line,
                    message: format!("unknown linear(...) argument '{other}'"),
                });
            }
        }
    }
    let velocity = velocity.ok_or_else(|| DslError::Parse {
        line,
        message: "linear(...) requires 'vel: (vx, vy, vz)' or 'speed: <f64>'".to_owned(),
    })?;
    Ok(TrajectoryExpr::Linear { origin, velocity })
}

fn parse_accel_expr(
    inner: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<TrajectoryExpr, DslError> {
    let args: Vec<&str> = split_top_level(inner, ',')
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if args.is_empty() {
        return Err(DslError::Parse {
            line,
            message: "accel(...) requires named arguments 'vel: (...), acc: (...)'".to_owned(),
        });
    }
    let mut origin = Vec3::ZERO;
    let mut velocity = Vec3::ZERO;
    let mut acceleration: Option<Vec3> = None;
    for arg in args {
        let (k, v) = arg.split_once(':').ok_or_else(|| DslError::Parse {
            line,
            message: format!("expected 'key: value' in accel(...), found '{arg}'"),
        })?;
        match k.trim() {
            "origin" => origin = parse_vec3(v.trim(), line, consts)?,
            "vel" => velocity = parse_vec3(v.trim(), line, consts)?,
            "acc" => acceleration = Some(parse_vec3(v.trim(), line, consts)?),
            other => {
                return Err(DslError::Parse {
                    line,
                    message: format!("unknown accel(...) argument '{other}'"),
                });
            }
        }
    }
    let acceleration = acceleration.ok_or_else(|| DslError::Parse {
        line,
        message: "accel(...) requires 'acc: (ax, ay, az)'".to_owned(),
    })?;
    Ok(TrajectoryExpr::ConstantAcceleration {
        origin,
        velocity,
        acceleration,
    })
}

fn parse_arc_expr(
    inner: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<TrajectoryExpr, DslError> {
    let args: Vec<&str> = split_top_level(inner, ',')
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if args.is_empty() {
        return Err(DslError::Parse {
            line,
            message: "arc(...) requires named arguments (e.g. 'radius: 2.5, omega: 120.0')"
                .to_owned(),
        });
    }
    let mut center = Vec3::ZERO;
    let mut radius: Option<f64> = None;
    let mut initial_angle_deg = 0.0;
    let mut angular_velocity_deg = 0.0;
    let mut axial_velocity = 0.0;

    for arg in args {
        let (k, v) = arg.split_once(':').ok_or_else(|| DslError::Parse {
            line,
            message: format!("expected 'key: value' in arc(...), found '{arg}'"),
        })?;
        match k.trim() {
            "center" => center = parse_vec3(v.trim(), line, consts)?,
            "radius" => radius = Some(parse_f64(v.trim(), line, consts)?),
            "angle" => initial_angle_deg = parse_f64(v.trim(), line, consts)?,
            "omega" => angular_velocity_deg = parse_f64(v.trim(), line, consts)?,
            "vy" => axial_velocity = parse_f64(v.trim(), line, consts)?,
            other => {
                return Err(DslError::Parse {
                    line,
                    message: format!("unknown arc(...) argument '{other}'"),
                });
            }
        }
    }
    let radius = radius.ok_or_else(|| DslError::Parse {
        line,
        message: "arc(...) requires 'radius: <f64>'".to_owned(),
    })?;
    Ok(TrajectoryExpr::CircularArc {
        center,
        radius,
        initial_angle_deg,
        angular_velocity_deg,
        axial_velocity,
    })
}

fn parse_spline_expr(
    inner: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<TrajectoryExpr, DslError> {
    let args: Vec<&str> = split_top_level(inner, ',')
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if args.len() != 2 {
        return Err(DslError::Parse {
            line,
            message: "spline(...) requires '[(x0, y0, z0), ...], duration: <f64>'".to_owned(),
        });
    }
    let list_inner = args[0]
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .ok_or_else(|| DslError::Parse {
            line,
            message: format!(
                "spline(...) first argument must be a '[...]' waypoint list, found '{}'",
                args[0]
            ),
        })?;
    let mut waypoints = Vec::new();
    for raw_pt in split_top_level(list_inner, ',') {
        let trimmed = raw_pt.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !trimmed.starts_with('(') || !trimmed.ends_with(')') {
            return Err(DslError::Parse {
                line,
                message: format!(
                    "expected parenthesized spline waypoint '(x, y, z)', found '{trimmed}'"
                ),
            });
        }
        waypoints.push(parse_vec3(trimmed, line, consts)?);
    }
    let dur_str = if let Some((k, v)) = args[1].split_once(':') {
        if k.trim() != "duration" {
            return Err(DslError::Parse {
                line,
                message: format!("expected 'duration: <f64>' in spline(...), found '{}'", args[1]),
            });
        }
        v.trim()
    } else {
        args[1]
    };
    let duration = parse_f64(dur_str, line, consts)?;
    Ok(TrajectoryExpr::Spline {
        waypoints,
        duration,
    })
}

fn parse_wave_expr(
    inner: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<TrajectoryExpr, DslError> {
    let mut speed = 10.0_f64;
    let mut amp = 1.0_f64;
    let mut freq = 1.5_f64;
    let mut duration = 3.0_f64;
    let mut phase_deg = 0.0_f64;
    let mut axis_y = false;
    let mut steps = 16usize;

    for raw in split_top_level(inner, ',') {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (k, v) = trimmed.split_once(':').ok_or_else(|| DslError::Parse {
            line,
            message: format!("expected 'key: value' inside wave(...), found '{trimmed}'"),
        })?;
        match k.trim() {
            "speed" => speed = parse_f64(v.trim(), line, consts)?,
            "amp" => amp = parse_f64(v.trim(), line, consts)?,
            "freq" => freq = parse_f64(v.trim(), line, consts)?,
            "duration" => duration = parse_f64(v.trim(), line, consts)?,
            "phase" => phase_deg = parse_f64(v.trim(), line, consts)?,
            "axis" => match v.trim() {
                "y" | "Y" => axis_y = true,
                "z" | "Z" => axis_y = false,
                other => {
                    return Err(DslError::Parse {
                        line,
                        message: format!("wave(...) axis must be 'y' or 'z', found '{other}'"),
                    });
                }
            },
            "steps" => {
                let s = parse_f64(v.trim(), line, consts)? as usize;
                if !(4..=32).contains(&s) {
                    return Err(DslError::Parse {
                        line,
                        message: format!("wave(...) steps must be in 4..=32, found {s}"),
                    });
                }
                steps = s;
            }
            other => {
                return Err(DslError::Parse {
                    line,
                    message: format!("unknown wave(...) argument '{other}'"),
                });
            }
        }
    }

    if duration <= 0.0 {
        return Err(DslError::Parse {
            line,
            message: format!("wave(...) duration must be > 0, found {duration}"),
        });
    }

    let phase = phase_deg.to_radians();
    let mut waypoints = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = duration * (i as f64) / (steps as f64);
        let x = speed * t;
        let osc = amp * (core::f64::consts::TAU * freq * t + phase).sin();
        let pt = if axis_y {
            Vec3::new(x, osc, 0.0)
        } else {
            Vec3::new(x, 0.0, osc)
        };
        waypoints.push(pt);
    }

    Ok(TrajectoryExpr::Spline {
        waypoints,
        duration,
    })
}

pub(crate) fn parse_sdf_expr(
    text: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<SdfExpr, DslError> {
    let text = text.trim();
    if let Some(inner) = text.strip_prefix("sphere(").and_then(|s| s.strip_suffix(')')) {
        let inner = inner.trim();
        let r_str = if let Some((k, v)) = inner.split_once(':') {
            if k.trim() != "radius" {
                return Err(DslError::Parse {
                    line,
                    message: format!("unknown sphere(...) argument '{}'", k.trim()),
                });
            }
            v.trim()
        } else {
            inner
        };
        return Ok(SdfExpr::Sphere {
            radius: parse_f64(r_str, line, consts)?,
        });
    }
    if let Some(inner) = text.strip_prefix("capsule(").and_then(|s| s.strip_suffix(')')) {
        return parse_capsule_expr(inner.trim(), line, consts);
    }
    if let Some(inner) = text.strip_prefix("beam(").and_then(|s| s.strip_suffix(')')) {
        return parse_beam_sdf_expr(inner.trim(), line, consts);
    }
    if let Some(inner) = text.strip_prefix("ring(").and_then(|s| s.strip_suffix(')')) {
        let inner = inner.trim();
        let r_str = if let Some((k, v)) = inner.split_once(':') {
            if k.trim() != "radius" {
                return Err(DslError::Parse {
                    line,
                    message: format!("unknown ring(...) SDF argument '{}'", k.trim()),
                });
            }
            v.trim()
        } else {
            inner
        };
        let radius = parse_f64(r_str, line, consts)?;
        return Ok(SdfExpr::Capsule {
            start: Vec3::ZERO,
            end: Vec3::new(0.04, 0.0, 0.0),
            radius,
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
            a: Box::new(parse_sdf_expr(args[0], line, consts)?),
            b: Box::new(parse_sdf_expr(args[1], line, consts)?),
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
        let k_raw = args[2].trim();
        let k_str = if let Some((k, v)) = k_raw.split_once(':') {
            if k.trim() != "k" {
                return Err(DslError::Parse {
                    line,
                    message: format!("unknown smooth_union argument '{}'", k.trim()),
                });
            }
            v.trim()
        } else {
            k_raw
        };
        return Ok(SdfExpr::SmoothUnion {
            a: Box::new(parse_sdf_expr(args[0], line, consts)?),
            b: Box::new(parse_sdf_expr(args[1], line, consts)?),
            k: parse_f64(k_str, line, consts)?,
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
            child: Box::new(parse_sdf_expr(args[0], line, consts)?),
            factor: parse_f64(args[1].trim(), line, consts)?,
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
            child: Box::new(parse_sdf_expr(args[0], line, consts)?),
            factor: parse_f64(args[1].trim(), line, consts)?,
        });
    }
    if let Some(inner) = text.strip_prefix("warp(").and_then(|s| s.strip_suffix(')')) {
        return parse_warp_expr(inner, line, consts);
    }

    Err(DslError::Parse {
        line,
        message: format!("unknown SDF expression '{text}'"),
    })
}

fn parse_beam_sdf_expr(
    inner: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<SdfExpr, DslError> {
    let args = split_top_level(inner, ',');
    if args.is_empty() || args.len() > 3 {
        return Err(DslError::Parse {
            line,
            message: format!(
                "beam(...) expects 'beam(length: L, radius: R)' or 'beam(L, R)', found '{inner}'"
            ),
        });
    }
    let mut length: Option<f64> = None;
    let mut radius: Option<f64> = None;
    let mut centered = false;
    for (idx, raw) in args.iter().enumerate() {
        let arg = raw.trim();
        if let Some((k, v)) = arg.split_once(':') {
            match k.trim() {
                "length" | "len" => length = Some(parse_f64(v.trim(), line, consts)?),
                "radius" | "r" => radius = Some(parse_f64(v.trim(), line, consts)?),
                "centered" => {
                    centered = match v.trim() {
                        "true" => true,
                        "false" => false,
                        other => {
                            return Err(DslError::Parse {
                                line,
                                message: format!("beam centered must be true or false, found '{other}'"),
                            });
                        }
                    };
                }
                other => {
                    return Err(DslError::Parse {
                        line,
                        message: format!("unknown beam(...) argument '{other}'"),
                    });
                }
            }
        } else {
            match idx {
                0 => length = Some(parse_f64(arg, line, consts)?),
                1 => radius = Some(parse_f64(arg, line, consts)?),
                _ => {
                    return Err(DslError::Parse {
                        line,
                        message: format!("unexpected positional argument '{arg}' in beam(...)"),
                    });
                }
            }
        }
    }
    let len = length.ok_or_else(|| DslError::Parse {
        line,
        message: "beam(...) is missing required 'length'".to_owned(),
    })?;
    let r = radius.ok_or_else(|| DslError::Parse {
        line,
        message: "beam(...) is missing required 'radius'".to_owned(),
    })?;
    let (start, end) = if centered {
        let half = 0.5 * len;
        (Vec3::new(-half, 0.0, 0.0), Vec3::new(half, 0.0, 0.0))
    } else {
        (Vec3::ZERO, Vec3::new(len, 0.0, 0.0))
    };
    Ok(SdfExpr::Capsule {
        start,
        end,
        radius: r,
    })
}

fn parse_capsule_expr(
    inner: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<SdfExpr, DslError> {
    let args: Vec<&str> = split_top_level(inner, ',')
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if args.len() != 3 {
        return Err(DslError::Parse {
            line,
            message: "capsule(...) requires 3 arguments: '(ax, ay, az), (bx, by, bz), radius: r'"
                .to_owned(),
        });
    }
    let mut start: Option<Vec3> = None;
    let mut end: Option<Vec3> = None;
    let mut radius: Option<f64> = None;
    for (idx, arg) in args.iter().enumerate() {
        if let Some((k, v)) = arg.split_once(':') {
            match k.trim() {
                "start" => start = Some(parse_vec3(v.trim(), line, consts)?),
                "end" => end = Some(parse_vec3(v.trim(), line, consts)?),
                "radius" => radius = Some(parse_f64(v.trim(), line, consts)?),
                other => {
                    return Err(DslError::Parse {
                        line,
                        message: format!("unknown capsule(...) argument '{other}'"),
                    });
                }
            }
        } else {
            match idx {
                0 => start = Some(parse_vec3(arg, line, consts)?),
                1 => end = Some(parse_vec3(arg, line, consts)?),
                2 => radius = Some(parse_f64(arg, line, consts)?),
                _ => unreachable!(),
            }
        }
    }
    let start = start.ok_or_else(|| DslError::Parse {
        line,
        message: "capsule(...) missing 'start' vector".to_owned(),
    })?;
    let end = end.ok_or_else(|| DslError::Parse {
        line,
        message: "capsule(...) missing 'end' vector".to_owned(),
    })?;
    let radius = radius.ok_or_else(|| DslError::Parse {
        line,
        message: "capsule(...) missing 'radius'".to_owned(),
    })?;
    Ok(SdfExpr::Capsule { start, end, radius })
}

fn parse_warp_expr(
    inner: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<SdfExpr, DslError> {
    let args = split_top_level(inner, ',');
    if args.len() == 1 {
        return Ok(SdfExpr::Warp {
            child: Box::new(parse_sdf_expr(args[0], line, consts)?),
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
            child: Box::new(parse_sdf_expr(args[0], line, consts)?),
            explicit_bound: Some(parse_f64(bound_str.trim(), line, consts)?),
        });
    }
    Err(DslError::Parse {
        line,
        message: "warp(...) requires 1 or 2 arguments".to_string(),
    })
}
