//! Parser for `.dmk` analytical trajectory and SDF expressions.

use crate::ast::{SdfExpr, TrajectoryExpr};
use crate::error::DslError;
use crate::parser::const_expr::ConstEnv;
use crate::parser::{parse_f64, parse_vec3, split_top_level};

pub(crate) fn parse_trajectory_expr(
    text: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<TrajectoryExpr, DslError> {
    if let Some(inner) = text.strip_prefix("static(").and_then(|s| s.strip_suffix(')')) {
        return Ok(TrajectoryExpr::Static {
            origin: parse_vec3(inner, line, consts)?,
        });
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
            origin: parse_vec3(parts[0], line, consts)?,
            velocity: parse_vec3(parts[1], line, consts)?,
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
            origin: parse_vec3(parts[0], line, consts)?,
            velocity: parse_vec3(parts[1], line, consts)?,
            acceleration: parse_vec3(parts[2], line, consts)?,
        });
    }
    if let Some(inner) = text.strip_prefix("arc(").and_then(|s| s.strip_suffix(')')) {
        let parts = split_top_level(inner, ';');
        if parts.len() != 4 && parts.len() != 5 {
            return Err(DslError::Parse {
                line,
                message: "arc(...) requires 'center; radius; angle_deg; omega_deg [; vy]'"
                    .to_string(),
            });
        }
        let axial_velocity = if parts.len() == 5 {
            parse_f64(parts[4].trim(), line, consts)?
        } else {
            0.0
        };
        return Ok(TrajectoryExpr::CircularArc {
            center: parse_vec3(parts[0], line, consts)?,
            radius: parse_f64(parts[1].trim(), line, consts)?,
            initial_angle_deg: parse_f64(parts[2].trim(), line, consts)?,
            angular_velocity_deg: parse_f64(parts[3].trim(), line, consts)?,
            axial_velocity,
        });
    }
    if let Some(inner) = text.strip_prefix("spline(").and_then(|s| s.strip_suffix(')')) {
        return parse_spline_expr(inner, line, consts);
    }
    Err(DslError::Parse {
        line,
        message: format!("unknown trajectory expression '{text}'"),
    })
}

fn parse_spline_expr(
    inner: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<TrajectoryExpr, DslError> {
    let parts = split_top_level(inner, ';');
    if parts.len() != 2 {
        return Err(DslError::Parse {
            line,
            message: "spline(...) requires '(x0,y0,z0), (x1,y1,z1), ...; duration'".to_string(),
        });
    }
    let mut waypoints = Vec::new();
    for raw_pt in split_top_level(parts[0], ',') {
        let trimmed = raw_pt.trim();
        let coords = trimmed
            .strip_prefix('(')
            .and_then(|s| s.strip_suffix(')'))
            .ok_or_else(|| DslError::Parse {
                line,
                message: format!(
                    "expected parenthesized spline waypoint '(x, y, z)', found '{trimmed}'"
                ),
            })?;
        waypoints.push(parse_vec3(coords, line, consts)?);
    }
    let duration = parse_f64(parts[1].trim(), line, consts)?;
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
        return Ok(SdfExpr::Sphere {
            radius: parse_f64(inner.trim(), line, consts)?,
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
            start: parse_vec3(parts[0], line, consts)?,
            end: parse_vec3(parts[1], line, consts)?,
            radius: parse_f64(parts[2].trim(), line, consts)?,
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
        return Ok(SdfExpr::SmoothUnion {
            a: Box::new(parse_sdf_expr(args[0], line, consts)?),
            b: Box::new(parse_sdf_expr(args[1], line, consts)?),
            k: parse_f64(args[2].trim(), line, consts)?,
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
