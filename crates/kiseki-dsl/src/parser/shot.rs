//! Parser for `.dmk` v0.2 pure static `shot` declarations, `cycle(...)`, and `envelope(...)`.

use kiseki_ir::{AttachMode, ColorCycle, ColorCycleMode, HitPolicy, LifecycleEnvelope, ScaleSpec};

use crate::ast::{SdfExpr, ShotDecl, TrajectoryExpr};
use crate::error::DslError;
use crate::parser::const_expr::ConstEnv;
use crate::parser::expr::{parse_sdf_expr, parse_trajectory_expr};
use crate::parser::{
    EvalEnv, ParamDef, bind_template_args, parse_color, parse_color_or_cycle, parse_f32, parse_f64,
    parse_local_let_decl, parse_param_list, resolve_shot_expr, split_top_level, strip_call,
};

/// Parameterized `shot name(p1, p2 = default) [: base] { ... }` template stored for compile-time expansion.
#[derive(Clone, Debug)]
pub(crate) struct ShotTemplate {
    pub(crate) name: String,
    pub(crate) params: Vec<ParamDef>,
    pub(crate) start_idx: usize,
}

/// Checks if `lines[start_idx]` declares a parameterized `shot name(p1, ...) { ... }`.
/// If so, records the template and returns `(Some(template), next_idx)` after its closing `}`.
pub(crate) fn try_parse_shot_template(
    lines: &[(usize, &str)],
    start_idx: usize,
) -> Result<Option<(ShotTemplate, usize)>, DslError> {
    let (header_line, header) = lines[start_idx];
    let (name, params, _) = parse_shot_header_full(header, header_line)?;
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
                    ShotTemplate {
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
        message: format!("unclosed parameterized shot template '{name}'"),
    })
}

/// Instantiates a parameterized shot call `name(a1, k: a2)` at compile time.
pub(crate) fn instantiate_shot_call(
    name: &str,
    args_str: &str,
    line_no: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<String, DslError> {
    let tmpl = env
        .shot_templates
        .get(name)
        .cloned()
        .ok_or_else(|| DslError::UnknownShot {
            name: name.to_owned(),
            line: line_no,
        })?;

    let local_consts = bind_template_args(
        &tmpl.name,
        "shot",
        &tmpl.params,
        args_str,
        line_no,
        consts,
        env,
    )?;

    let synthetic_name = format!("__inst_{name}_{}", env.shots.len());
    let (decl, _) = parse_shot_block(
        env.lines,
        tmpl.start_idx,
        Some(synthetic_name.clone()),
        &local_consts,
        env,
    )?;
    env.shots.push(decl);
    Ok(synthetic_name)
}

pub(crate) fn parse_shot_block(
    lines: &[(usize, &str)],
    start_idx: usize,
    override_name: Option<String>,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<(ShotDecl, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let (parsed_name, _, base_expr) = parse_shot_header_full(header, header_line)?;
    let name = override_name.unwrap_or(parsed_name);

    let inherited_owned = match base_expr {
        Some(base) => {
            let resolved_base = resolve_shot_expr(&base, header_line, consts, env)?;
            Some(
                env.shots
                    .iter()
                    .find(|s| s.name == resolved_base)
                    .cloned()
                    .ok_or_else(|| DslError::UnknownShot {
                        name: resolved_base,
                        line: header_line,
                    })?,
            )
        }
        None => None,
    };
    let inherited = inherited_owned.as_ref();

    let mut trajectory: Option<TrajectoryExpr> = inherited.map(|b| b.trajectory.clone());
    let mut sdf: Option<SdfExpr> = inherited.map(|b| b.sdf.clone());
    let mut bounding_radius: Option<f64> = inherited.and_then(|b| b.bounding_radius);
    let mut lifetime: f64 = inherited.map_or(5.0, |b| b.lifetime);
    let mut color_rgba: [f32; 4] = inherited.map_or([1.0, 1.0, 1.0, 1.0], |b| b.color_rgba);
    let mut emissive: f32 = inherited.map_or(1.0, |b| b.emissive);
    let mut asset_symbol: Option<String> = inherited.and_then(|b| b.asset_symbol.clone());
    let mut attach_mode = inherited.map_or(AttachMode::Default, |b| b.attach_mode);
    let mut explicit_attach = false;
    let mut anchor_symbol: Option<String> = inherited.and_then(|b| b.anchor_symbol.clone());
    let mut color_cycle: Option<ColorCycle> = inherited.and_then(|b| b.color_cycle);
    let mut envelope: Option<LifecycleEnvelope> = inherited.and_then(|b| b.envelope);
    let mut hit_policy: HitPolicy = inherited.map_or(HitPolicy::Despawn, |b| b.hit_policy);
    let mut scale: ScaleSpec = inherited.map_or(ScaleSpec::IDENTITY, |b| b.scale);
    let mut spin_rad: f32 = inherited.map_or(0.0, |b| b.spin_rad);

    let mut local_consts = consts.clone();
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
        if let Some(rest) = text.strip_prefix("let ") {
            parse_local_let_decl(rest.trim(), line_no, &mut local_consts, env)?;
            continue;
        }
        if text.starts_with("on ") {
            return Err(DslError::Parse {
                line: line_no,
                message: format!(
                    "triggers ('on ...') are forbidden inside 'shot {name}'; declare a 'behavior' and attach it with 'with'"
                ),
            });
        }
        let (key, value) = text.split_once(':').ok_or_else(|| DslError::Parse {
            line: line_no,
            message: format!("expected 'let' or 'key: value' inside shot '{name}', found '{text}'"),
        })?;
        let key = key.trim();
        let value = value.trim();
        match key {
            "trajectory" => trajectory = Some(parse_trajectory_expr(value, line_no, &local_consts)?),
            "sdf" => sdf = Some(parse_sdf_expr(value, line_no, &local_consts)?),
            "radius" => bounding_radius = Some(parse_f64(value, line_no, &local_consts)?),
            "lifetime" => {
                let (lt, env_opt) = parse_lifetime_or_envelope(value, line_no, &local_consts)?;
                lifetime = lt;
                envelope = env_opt;
            }
            "color" => {
                let (rgba, cycle_opt) = parse_color_or_cycle(value, line_no, &local_consts)?;
                color_rgba = rgba;
                color_cycle = cycle_opt;
            }
            "hit" => hit_policy = parse_hit_policy(value, line_no)?,
            "scale" => {
                let s = parse_f32(value, line_no, &local_consts)?;
                if !s.is_finite() || s <= 0.0 {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: "shot 'scale' must be finite and > 0".to_owned(),
                    });
                }
                scale.base = s;
            }
            "scale_rate" => {
                let r = parse_f32(value, line_no, &local_consts)?;
                if !r.is_finite() {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: "shot 'scale_rate' must be finite".to_owned(),
                    });
                }
                scale.rate = r;
            }
            "spin" => {
                let deg = parse_f32(value, line_no, &local_consts)?;
                if !deg.is_finite() {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: "shot 'spin' must be finite (degrees/sec)".to_owned(),
                    });
                }
                spin_rad = deg.to_radians();
            }
            "emissive" => emissive = parse_f32(value, line_no, &local_consts)?,
            "asset" => asset_symbol = Some(parse_symbol(value, "asset", line_no)?),
            "attach" => {
                let parsed = parse_attach_mode(value, line_no)?;
                if parsed == AttachMode::World && anchor_symbol.is_some() {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: "cannot combine 'attach: world' with an explicit anchor/spawn_origin symbol".to_owned(),
                    });
                }
                attach_mode = parsed;
                explicit_attach = true;
            }
            "anchor" | "spawn_origin" => {
                let sym = parse_symbol(value, key, line_no)?;
                if anchor_symbol.is_some() && inherited.is_none() {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: format!("shot '{name}' already specifies an anchor or spawn_origin"),
                    });
                }
                let implied = if key == "anchor" {
                    AttachMode::Follow
                } else {
                    AttachMode::Spawn
                };
                if explicit_attach && attach_mode != implied {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: format!("'{key}: {value}' conflicts with explicit 'attach:' mode"),
                    });
                }
                attach_mode = implied;
                anchor_symbol = Some(sym);
            }
            "aim" => {
                return Err(DslError::Parse {
                    line: line_no,
                    message: "'aim:' was removed in v0.2; use a behavior with 'on spawn { homing(target, spd) }'"
                        .to_owned(),
                });
            }
            "color_cycle" => {
                return Err(DslError::Parse {
                    line: line_no,
                    message: "'color_cycle:' was removed in v0.2; use 'color: cycle([...], freq: <hz>, mode: smooth|step)'"
                        .to_owned(),
                });
            }
            "envelope" => {
                return Err(DslError::Parse {
                    line: line_no,
                    message: "'envelope:' was removed in v0.2; use 'lifetime: envelope(<total>, telegraph: ..., expand: ..., collapse: ...)'"
                        .to_owned(),
                });
            }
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
            asset_symbol,
            attach_mode,
            anchor_symbol,
            triggers: Vec::new(),
            spell_triggers: Vec::new(),
            color_cycle,
            envelope,
            hit_policy,
            scale,
            spin_rad,
            bursts: Vec::new(),
        },
        idx,
    ))
}

fn parse_shot_header_full(
    header: &str,
    line: usize,
) -> Result<(String, Vec<ParamDef>, Option<String>), DslError> {
    let rest = header
        .strip_prefix("shot ")
        .and_then(|s| s.strip_suffix('{'))
        .map(str::trim)
        .ok_or_else(|| DslError::Parse {
            line,
            message: "expected 'shot <name>[(p1, p2 = default)] [: <base>] {'".to_owned(),
        })?;
    let (lhs, base) = match split_header_inheritance(rest) {
        Some((c, b)) => {
            let b = b.trim();
            if b.is_empty() {
                return Err(DslError::Parse {
                    line,
                    message: format!("missing base shot after ':' in 'shot {rest}'"),
                });
            }
            (c.trim(), Some(b.to_owned()))
        }
        None => (rest, None),
    };
    if let Some((raw_name, param_rest)) = lhs.split_once('(') {
        let raw_name = raw_name.trim();
        let params_str = param_rest.strip_suffix(')').ok_or_else(|| DslError::Parse {
            line,
            message: format!("unclosed parameter list in 'shot {rest}'"),
        })?;
        if raw_name.is_empty() || raw_name.contains(char::is_whitespace) {
            return Err(DslError::Parse {
                line,
                message: format!("invalid shot identifier '{raw_name}'"),
            });
        }
        let params = parse_param_list(params_str, line)?;
        if params.is_empty() {
            return Err(DslError::Parse {
                line,
                message: format!("empty parameter list in 'shot {rest}'"),
            });
        }
        return Ok((raw_name.to_owned(), params, base));
    }
    if lhs.is_empty() || lhs.contains(char::is_whitespace) {
        return Err(DslError::Parse {
            line,
            message: format!("invalid shot identifier '{lhs}'"),
        });
    }
    Ok((lhs.to_owned(), Vec::new(), base))
}

fn split_header_inheritance(rest: &str) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    for (idx, ch) in rest.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ':' if depth == 0 => return Some((&rest[..idx], &rest[idx + 1..])),
            _ => {}
        }
    }
    None
}

fn parse_symbol(value: &str, field: &str, line_no: usize) -> Result<String, DslError> {
    if value.is_empty()
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(DslError::Parse {
            line: line_no,
            message: format!("invalid {field} symbol '{value}'"),
        });
    }
    Ok(value.to_string())
}

fn parse_attach_mode(value: &str, line_no: usize) -> Result<AttachMode, DslError> {
    match value {
        "spawn" => Ok(AttachMode::Spawn),
        "follow" => Ok(AttachMode::Follow),
        "world" => Ok(AttachMode::World),
        _ => Err(DslError::Parse {
            line: line_no,
            message: format!(
                "unknown attach mode '{value}' (expected 'spawn', 'follow', or 'world')"
            ),
        }),
    }
}

fn parse_hit_policy(value: &str, line_no: usize) -> Result<HitPolicy, DslError> {
    match value {
        "despawn" => Ok(HitPolicy::Despawn),
        "pierce" => Ok(HitPolicy::Pierce),
        "none" => Ok(HitPolicy::None),
        _ => Err(DslError::Parse {
            line: line_no,
            message: format!(
                "unknown hit policy '{value}' (expected 'despawn', 'pierce', or 'none')"
            ),
        }),
    }
}

/// Parses `cycle([c1, c2, ...], freq: <hz> [, mode: smooth|step])`.
pub(crate) fn parse_cycle_ctor(
    inner: &str,
    line_no: usize,
    consts: &ConstEnv,
) -> Result<ColorCycle, DslError> {
    let args: Vec<&str> = split_top_level(inner, ',')
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if args.len() < 2 {
        return Err(DslError::Parse {
            line: line_no,
            message: "cycle(...) expects 'cycle([c1, c2, ...], freq: <hz> [, mode: smooth|step])'"
                .to_owned(),
        });
    }
    let list_inner = args[0]
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .ok_or_else(|| DslError::Parse {
            line: line_no,
            message: "cycle(...) palette must be a '[...]' list of colors".to_owned(),
        })?;

    let mut colors = [[1.0_f32; 4]; 4];
    let mut count = 0usize;
    for raw_stop in split_top_level(list_inner, ',') {
        let stop = raw_stop.trim();
        if stop.is_empty() {
            continue;
        }
        if count >= 4 {
            return Err(DslError::Parse {
                line: line_no,
                message: "cycle(...) supports at most 4 color stops".to_owned(),
            });
        }
        colors[count] = parse_color(stop, line_no, consts)?;
        count += 1;
    }
    if count < 2 {
        return Err(DslError::Parse {
            line: line_no,
            message: "cycle(...) requires at least 2 color stops".to_owned(),
        });
    }

    let mut freq_hz: Option<f32> = None;
    let mut mode = ColorCycleMode::Smooth;
    for arg in &args[1..] {
        let (k, v) = arg.split_once(':').ok_or_else(|| DslError::Parse {
            line: line_no,
            message: format!("expected 'freq: <hz>' or 'mode: smooth|step', found '{arg}'"),
        })?;
        match k.trim() {
            "freq" => freq_hz = Some(parse_f32(v.trim(), line_no, consts)?),
            "mode" => {
                mode = match v.trim() {
                    "smooth" => ColorCycleMode::Smooth,
                    "step" => ColorCycleMode::Step,
                    other => {
                        return Err(DslError::Parse {
                            line: line_no,
                            message: format!(
                                "unknown cycle(...) mode '{other}' (expected 'smooth' or 'step')"
                            ),
                        });
                    }
                };
            }
            other => {
                return Err(DslError::Parse {
                    line: line_no,
                    message: format!("unknown cycle(...) argument '{other}'"),
                });
            }
        }
    }
    let freq_hz = freq_hz.ok_or_else(|| DslError::Parse {
        line: line_no,
        message: "cycle(...) requires 'freq: <hz>'".to_owned(),
    })?;
    if !freq_hz.is_finite() || freq_hz <= 0.0 {
        return Err(DslError::Parse {
            line: line_no,
            message: "cycle(...) frequency must be > 0".to_owned(),
        });
    }

    Ok(ColorCycle {
        colors,
        count: count as u8,
        freq_hz,
        mode,
    })
}

/// Parses either a plain scalar lifetime `<secs>` or
/// `envelope(<secs>, telegraph: <s?>, expand: <s?>, collapse: <s?>)`.
fn parse_lifetime_or_envelope(
    value: &str,
    line_no: usize,
    consts: &ConstEnv,
) -> Result<(f64, Option<LifecycleEnvelope>), DslError> {
    let trimmed = value.trim();
    let Some(inner) = strip_call(trimmed, "envelope") else {
        return Ok((parse_f64(trimmed, line_no, consts)?, None));
    };

    let parts: Vec<&str> = split_top_level(inner, ',')
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return Err(DslError::Parse {
            line: line_no,
            message: "envelope(...) requires a total lifetime as its first argument".to_owned(),
        });
    }

    let mut total_lifetime: Option<f64> = None;
    let mut env = LifecycleEnvelope::NONE;
    for (idx, part) in parts.iter().enumerate() {
        if let Some((k, v)) = part.split_once(':') {
            let secs = parse_f64(v.trim(), line_no, consts)?;
            if !secs.is_finite() || secs < 0.0 {
                return Err(DslError::Parse {
                    line: line_no,
                    message: format!("envelope '{}' duration must be finite and >= 0", k.trim()),
                });
            }
            match k.trim() {
                "duration" | "lifetime" => total_lifetime = Some(secs),
                "telegraph" => env.telegraph = secs as f32,
                "expand" => env.expand = secs as f32,
                "collapse" => env.collapse = secs as f32,
                other => {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: format!(
                            "unknown envelope(...) argument '{other}' (expected 'telegraph', 'expand', or 'collapse')"
                        ),
                    });
                }
            }
        } else if idx == 0 {
            total_lifetime = Some(parse_f64(part, line_no, consts)?);
        } else {
            return Err(DslError::Parse {
                line: line_no,
                message: format!("expected 'key: value' inside envelope(...), found '{part}'"),
            });
        }
    }

    let total = total_lifetime.ok_or_else(|| DslError::Parse {
        line: line_no,
        message: "envelope(...) requires a total lifetime duration".to_owned(),
    })?;
    if !total.is_finite() || total <= 0.0 {
        return Err(DslError::Parse {
            line: line_no,
            message: format!("envelope(...) total lifetime must be finite and > 0, found {total}"),
        });
    }
    let phase_sum = f64::from(env.telegraph) + f64::from(env.expand) + f64::from(env.collapse);
    if phase_sum > total + 1e-9 {
        return Err(DslError::Parse {
            line: line_no,
            message: format!(
                "envelope durations (telegraph + expand + collapse = {phase_sum:.3}s) exceed total lifetime ({total:.3}s)"
            ),
        });
    }
    Ok((total, Some(env)))
}
