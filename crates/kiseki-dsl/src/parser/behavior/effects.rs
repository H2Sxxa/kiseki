//! Event headers, proximity tag filters, and effect call parsers for `behavior` `on` blocks.

use kiseki_ir::{
    AppearancePatch, LifecycleAction, ProximityKind, TagFilter, TriggerPatch, TriggerRule, Vec3,
};

use crate::error::DslError;
use crate::parser::const_expr::{ConstEnv, ConstVal};
use crate::parser::{
    parse_color_or_cycle, parse_f32, parse_f64, parse_u32, parse_vec3, split_top_level, strip_call,
};

pub(super) enum OnEventHeader {
    Spawn,
    LocalTime(f64),
    SpellTime(f64),
    Expire,
    Every {
        dt: f64,
        start: f64,
        count: Option<usize>,
    },
    WallHit,
    Proximity(ProximityKind, TagFilter, f64),
}

pub(super) fn parse_on_header(
    header: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<OnEventHeader, DslError> {
    let body_head = header
        .strip_prefix("on ")
        .and_then(|s| s.strip_suffix('{'))
        .map(str::trim)
        .ok_or_else(|| DslError::Parse {
            line,
            message: "expected 'on <spawn|wall_hit|expire|time(t)|spell_time(t)|every(dt, ...)|enter(...)|exit(...)> {'"
                .to_owned(),
        })?;

    if body_head == "spawn" {
        return Ok(OnEventHeader::Spawn);
    }
    if body_head == "wall_hit" {
        return Ok(OnEventHeader::WallHit);
    }
    if body_head == "expire" {
        return Ok(OnEventHeader::Expire);
    }
    if let Some(t_arg) = strip_call(body_head, "time") {
        let t = parse_f64(t_arg.trim(), line, consts)?;
        if !t.is_finite() || t <= 0.0 {
            return Err(DslError::Parse {
                line,
                message: "on time(dt) requires finite dt > 0".to_owned(),
            });
        }
        return Ok(OnEventHeader::LocalTime(t));
    }
    if let Some(t_arg) = strip_call(body_head, "spell_time") {
        let t = parse_f64(t_arg.trim(), line, consts)?;
        if !t.is_finite() || t <= 0.0 {
            return Err(DslError::Parse {
                line,
                message: "on spell_time(t) requires finite t > 0".to_owned(),
            });
        }
        return Ok(OnEventHeader::SpellTime(t));
    }
    if let Some(e_args) = strip_call(body_head, "every") {
        return parse_every_args(e_args, line, consts);
    }
    if let Some(a) = strip_call(body_head, "enter") {
        let (filter, radius) = parse_proximity_args(a, line, consts)?;
        return Ok(OnEventHeader::Proximity(ProximityKind::Enter, filter, radius));
    }
    if let Some(a) = strip_call(body_head, "exit") {
        let (filter, radius) = parse_proximity_args(a, line, consts)?;
        return Ok(OnEventHeader::Proximity(ProximityKind::Exit, filter, radius));
    }

    Err(DslError::Parse {
        line,
        message: format!(
            "unknown trigger event '{body_head}' (expected 'spawn', 'wall_hit', 'expire', 'time(dt)', 'spell_time(t)', 'every(dt, ...)', 'enter(...)', or 'exit(...)')"
        ),
    })
}

fn parse_every_args(
    args_str: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<OnEventHeader, DslError> {
    let raw_args: Vec<&str> = split_top_level(args_str, ',')
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if raw_args.is_empty() {
        return Err(DslError::Parse {
            line,
            message: "on every(...) requires 'every(dt [, start: t0, count: n])'".to_owned(),
        });
    }
    let mut dt: Option<f64> = None;
    let mut start: Option<f64> = None;
    let mut count: Option<usize> = None;
    for (k, v) in crate::parser::bind_call_args(&raw_args, &["dt", "start", "count"], "every", line)? {
        match k {
            "dt" => dt = Some(parse_f64(v, line, consts)?),
            "start" => start = Some(parse_f64(v, line, consts)?),
            "count" => {
                let n = parse_u32(v, line, consts)? as usize;
                if n == 0 || n > 64 {
                    return Err(DslError::Parse {
                        line,
                        message: format!("on every(...) count must be in 1..=64, found {n}"),
                    });
                }
                count = Some(n);
            }
            other => {
                return Err(DslError::Parse {
                    line,
                    message: format!("unknown on every(...) argument '{other}'"),
                });
            }
        }
    }
    let dt = dt.ok_or_else(|| DslError::Parse {
        line,
        message: "on every(...) requires 'dt' interval > 0".to_owned(),
    })?;
    if !dt.is_finite() || dt <= 0.0 {
        return Err(DslError::Parse {
            line,
            message: format!("on every(...) dt must be finite and > 0, found {dt}"),
        });
    }
    let start = start.unwrap_or(dt);
    if !start.is_finite() || start <= 0.0 {
        return Err(DslError::Parse {
            line,
            message: format!("on every(...) start must be finite and > 0, found {start}"),
        });
    }
    Ok(OnEventHeader::Every { dt, start, count })
}

fn parse_proximity_args(
    args: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<(TagFilter, f64), DslError> {
    let (filter_part, radius_part) = args.rsplit_once(',').ok_or_else(|| DslError::Parse {
        line,
        message: "proximity sensor expects '(<tag_filter>, <radius>)'".to_owned(),
    })?;
    let filter_raw = filter_part
        .trim()
        .strip_prefix("filter:")
        .unwrap_or(filter_part)
        .trim();
    let radius_raw = radius_part
        .trim()
        .strip_prefix("radius:")
        .unwrap_or(radius_part)
        .trim();
    let filter = parse_tag_filter(filter_raw, line, consts)?;
    let radius = parse_f64(radius_raw, line, consts)?;
    if !radius.is_finite() || radius <= 0.0 {
        return Err(DslError::Parse {
            line,
            message: "proximity sensor radius must be finite and > 0".to_owned(),
        });
    }
    Ok((filter, radius))
}

fn parse_tag_filter(expr: &str, line_no: usize, consts: &ConstEnv) -> Result<TagFilter, DslError> {
    let mut include = Vec::new();
    let mut exclude = Vec::new();
    for raw in expr.split('&') {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        let (is_neg, raw_name) = if let Some(rest) = token.strip_prefix('!') {
            (true, rest.trim())
        } else if let Some(inner) = strip_call(token, "not") {
            (true, inner.trim())
        } else {
            (false, token)
        };
        let resolved = resolve_symbol_ident(raw_name, consts);
        if resolved.is_empty()
            || !resolved
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(DslError::Parse {
                line: line_no,
                message: format!("invalid tag identifier '{resolved}' in sensor filter"),
            });
        }
        if is_neg {
            exclude.push(resolved);
        } else {
            include.push(resolved);
        }
    }
    if include.is_empty() && exclude.is_empty() {
        return Err(DslError::Parse {
            line: line_no,
            message: "sensor tag filter cannot be empty".to_owned(),
        });
    }
    Ok(TagFilter { include, exclude })
}

fn resolve_symbol_ident(raw: &str, consts: &ConstEnv) -> String {
    match consts.get(raw) {
        Some(ConstVal::Symbol(sym)) => sym.clone(),
        _ => raw.to_owned(),
    }
}

pub(super) fn parse_reflect_call(
    text: &str,
    line_no: usize,
    consts: &ConstEnv,
) -> Result<TriggerRule, DslError> {
    let args = strip_call(text, "reflect").ok_or_else(|| DslError::Parse {
        line: line_no,
        message: format!(
            "expected 'reflect([restitution [, max_bounces]])' inside 'on wall_hit', got '{text}'"
        ),
    })?;
    let mut restitution = 1.0_f64;
    let mut max_bounces = 3_u32;
    if !args.trim().is_empty() {
        for (i, part) in split_top_level(args, ',').into_iter().enumerate() {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            if let Some((k, v)) = part.split_once(':') {
                match k.trim() {
                    "restitution" => restitution = parse_f64(v.trim(), line_no, consts)?,
                    "max_bounces" => max_bounces = parse_u32(v.trim(), line_no, consts)?,
                    other => {
                        return Err(DslError::Parse {
                            line: line_no,
                            message: format!("unknown reflect(...) parameter '{other}'"),
                        });
                    }
                }
            } else if i == 0 {
                restitution = parse_f64(part, line_no, consts)?;
            } else if i == 1 {
                max_bounces = parse_u32(part, line_no, consts)?;
            } else {
                return Err(DslError::Parse {
                    line: line_no,
                    message: "reflect(...) expects at most 2 arguments (restitution, max_bounces)"
                        .to_owned(),
                });
            }
        }
    }
    if !restitution.is_finite() || restitution < 0.0 || max_bounces == 0 {
        return Err(DslError::Parse {
            line: line_no,
            message: "reflect(...) requires restitution >= 0 and max_bounces >= 1".to_owned(),
        });
    }
    Ok(TriggerRule::WallReflect {
        restitution,
        max_bounces,
    })
}

pub(super) fn parse_homing_call(
    text: &str,
    line_no: usize,
    consts: &ConstEnv,
) -> Result<(String, f64), DslError> {
    let args = strip_call(text, "homing").ok_or_else(|| DslError::Parse {
        line: line_no,
        message: format!("expected 'homing(<target_tag>, <speed>)', got '{text}'"),
    })?;
    let parts = split_top_level(args, ',');
    if parts.len() != 2 {
        return Err(DslError::Parse {
            line: line_no,
            message: "homing(...) expects 2 arguments: 'homing(<target_tag>, <speed>)'".to_owned(),
        });
    }
    let raw_tag = parts[0]
        .trim()
        .strip_prefix("target:")
        .unwrap_or(parts[0])
        .trim();
    let target_tag = resolve_symbol_ident(raw_tag, consts);
    let speed_raw = parts[1]
        .trim()
        .strip_prefix("speed:")
        .unwrap_or(parts[1])
        .trim();
    let speed = parse_f64(speed_raw, line_no, consts)?;
    if target_tag.is_empty() || !speed.is_finite() || speed <= 0.0 {
        return Err(DslError::Parse {
            line: line_no,
            message: "homing(...) requires a non-empty target tag and speed > 0".to_owned(),
        });
    }
    Ok((target_tag, speed))
}

pub(super) fn apply_effect_call(
    patch: &mut TriggerPatch,
    text: &str,
    line_no: usize,
    consts: &ConstEnv,
) -> Result<(), DslError> {
    if let Some(args) = strip_call(text, "stop") {
        if !args.trim().is_empty() {
            return Err(DslError::Parse {
                line: line_no,
                message: "stop() takes no arguments".to_owned(),
            });
        }
        patch.speed_scale = Some(0.0);
        patch.acceleration = Some(Vec3::ZERO);
        return Ok(());
    }
    if let Some(args) = strip_call(text, "kill") {
        if !args.trim().is_empty() {
            return Err(DslError::Parse {
                line: line_no,
                message: "kill() takes no arguments".to_owned(),
            });
        }
        patch.lifecycle = LifecycleAction::Kill;
        return Ok(());
    }
    if let Some(scope) = strip_call(text, "reset") {
        match scope.trim() {
            "" | "all" => {
                patch.appearance = AppearancePatch::RestoreBase;
                patch.speed_scale = Some(1.0);
            }
            "style" => {
                patch.appearance = AppearancePatch::RestoreBase;
            }
            "speed" => {
                patch.speed_scale = Some(1.0);
            }
            other => {
                return Err(DslError::Parse {
                    line: line_no,
                    message: format!(
                        "unknown reset(...) target '{other}' (expected 'all', 'style', or 'speed')"
                    ),
                });
            }
        }
        return Ok(());
    }
    if let Some(args) = strip_call(text, "speed") {
        let spd = parse_f64(args.trim(), line_no, consts)?;
        if !spd.is_finite() || spd < 0.0 {
            return Err(DslError::Parse {
                line: line_no,
                message: "speed(...) must be finite and >= 0".to_owned(),
            });
        }
        patch.set_speed = Some(spd);
        return Ok(());
    }
    if let Some(args) = strip_call(text, "speed_scale") {
        let factor = parse_f64(args.trim(), line_no, consts)?;
        if !factor.is_finite() || factor < 0.0 {
            return Err(DslError::Parse {
                line: line_no,
                message: "speed_scale(...) must be finite and >= 0".to_owned(),
            });
        }
        patch.speed_scale = Some(factor);
        return Ok(());
    }
    if let Some(args) = strip_call(text, "turn") {
        let (yaw_deg, pitch_deg) = parse_turn_args(args, line_no, consts)?;
        patch.turn_yaw_rad = Some(yaw_deg.to_radians());
        if pitch_deg != 0.0 {
            patch.turn_pitch_rad = Some(pitch_deg.to_radians());
        }
        return Ok(());
    }
    if let Some(args) = strip_call(text, "accel") {
        let trimmed = args.trim();
        let parts = split_top_level(trimmed, ',');
        let acc = if parts.len() == 3 {
            Vec3::new(
                parse_f64(parts[0].trim(), line_no, consts)?,
                parse_f64(parts[1].trim(), line_no, consts)?,
                parse_f64(parts[2].trim(), line_no, consts)?,
            )
        } else {
            parse_vec3(trimmed, line_no, consts)?
        };
        patch.acceleration = Some(acc);
        return Ok(());
    }
    if let Some(args) = strip_call(text, "omega") {
        let deg = parse_f64(args.trim(), line_no, consts)?;
        if !deg.is_finite() {
            return Err(DslError::Parse {
                line: line_no,
                message: "omega(...) must be finite (degrees/sec)".to_owned(),
            });
        }
        patch.angular_velocity_rad = Some(deg.to_radians());
        return Ok(());
    }
    if let Some(args) = strip_call(text, "omega_scale") {
        let factor = parse_f64(args.trim(), line_no, consts)?;
        if !factor.is_finite() {
            return Err(DslError::Parse {
                line: line_no,
                message: "omega_scale(...) must be finite".to_owned(),
            });
        }
        patch.angular_scale = Some(factor);
        return Ok(());
    }
    if let Some(args) = strip_call(text, "color") {
        let (rgba, cycle) = parse_color_or_cycle(args.trim(), line_no, consts)?;
        patch.appearance = match cycle {
            Some(c) => AppearancePatch::SetCycle(c),
            None => AppearancePatch::SetColor(rgba),
        };
        return Ok(());
    }
    if let Some(args) = strip_call(text, "emissive") {
        patch.emissive = Some(parse_f32(args.trim(), line_no, consts)?);
        return Ok(());
    }
    if let Some(args) = strip_call(text, "scale") {
        let s = parse_f32(args.trim(), line_no, consts)?;
        if !s.is_finite() || s <= 0.0 {
            return Err(DslError::Parse {
                line: line_no,
                message: "scale(...) must be finite and > 0".to_owned(),
            });
        }
        patch.scale = Some(s);
        return Ok(());
    }
    if let Some(args) = strip_call(text, "scale_rate") {
        let r = parse_f32(args.trim(), line_no, consts)?;
        if !r.is_finite() {
            return Err(DslError::Parse {
                line: line_no,
                message: "scale_rate(...) must be finite".to_owned(),
            });
        }
        patch.scale_rate = Some(r);
        return Ok(());
    }

    Err(DslError::Parse {
        line: line_no,
        message: format!(
            "unknown trigger effect '{text}' (expected effect function call like stop(), speed(...), speed_scale(...), turn(...), accel(...), omega(...), omega_scale(...), color(...), emissive(...), scale(...), scale_rate(...), homing(...), burst(...), reset(), or kill())"
        ),
    })
}

fn parse_turn_args(
    args: &str,
    line_no: usize,
    consts: &ConstEnv,
) -> Result<(f64, f64), DslError> {
    let parts = split_top_level(args, ',');
    if parts.is_empty() || parts.len() > 2 || args.trim().is_empty() {
        return Err(DslError::Parse {
            line: line_no,
            message: format!(
                "turn(...) expects 'turn(yaw_deg[, pitch_deg])' or 'turn(yaw: d, pitch: d)', found '{args}'"
            ),
        });
    }
    let mut yaw = 0.0;
    let mut pitch = 0.0;
    for (idx, raw) in parts.iter().enumerate() {
        let arg = raw.trim();
        if let Some((k, v)) = arg.split_once(':') {
            match k.trim() {
                "yaw" => yaw = parse_f64(v.trim(), line_no, consts)?,
                "pitch" => pitch = parse_f64(v.trim(), line_no, consts)?,
                other => {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: format!("unknown turn(...) argument '{other}'"),
                    });
                }
            }
        } else if idx == 0 {
            yaw = parse_f64(arg, line_no, consts)?;
        } else {
            pitch = parse_f64(arg, line_no, consts)?;
        }
    }
    Ok((yaw, pitch))
}

pub(super) fn validate_ident(name: &str, kind: &str, line: usize) -> Result<(), DslError> {
    if name.is_empty()
        || !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(DslError::Parse {
            line,
            message: format!("invalid {kind} identifier '{name}'"),
        });
    }
    Ok(())
}
