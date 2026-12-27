//! Parser for `.dmk` `shot` declarations, `color_cycle`, tag filters, and triggers.

use kiseki_ir::{
    AppearancePatch, AttachMode, ColorCycle, ColorCycleMode, HitPolicy, LifecycleAction,
    LifecycleEnvelope, ProximityKind, ScaleSpec, TagFilter, TriggerPatch, TriggerRule,
};

use crate::ast::{SdfExpr, ShotDecl, TrajectoryExpr};
use crate::error::DslError;
use crate::parser::const_expr::ConstEnv;
use crate::parser::expr::{parse_sdf_expr, parse_trajectory_expr};
use crate::parser::{
    ShotEnv, eval_const_val, parse_color, parse_f32, parse_f64, parse_u32, parse_vec3,
    resolve_shot_ref, split_top_level, strip_call,
};

/// Parameterized `shot name(p1, p2) [: base] { ... }` template stored for compile-time expansion.
#[derive(Clone, Debug)]
pub(crate) struct ShotTemplate {
    pub(crate) name: String,
    pub(crate) params: Vec<String>,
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

/// Instantiates a parameterized shot call `name(a1, a2)` or `name(p1: a1, p2: a2)` at compile time.
pub(crate) fn instantiate_shot_call(
    call: &str,
    line_no: usize,
    consts: &ConstEnv,
    shot_env: &mut ShotEnv<'_>,
) -> Result<String, DslError> {
    let (raw_name, rest) = call.split_once('(').ok_or_else(|| DslError::Parse {
        line: line_no,
        message: format!("expected parameterized shot call 'name(...)', found '{call}'"),
    })?;
    let args_str = rest.strip_suffix(')').ok_or_else(|| DslError::Parse {
        line: line_no,
        message: format!("missing closing ')' in shot call '{call}'"),
    })?;
    let tmpl_name = raw_name.trim();
    let tmpl = shot_env
        .templates
        .get(tmpl_name)
        .cloned()
        .ok_or_else(|| DslError::UnknownShot {
            name: tmpl_name.to_owned(),
            line: line_no,
        })?;

    let mut local_consts = consts.clone();
    let mut bound = vec![false; tmpl.params.len()];
    let raw_args: Vec<&str> = if args_str.trim().is_empty() {
        Vec::new()
    } else {
        split_top_level(args_str, ',')
    };
    if raw_args.len() != tmpl.params.len() {
        return Err(DslError::Parse {
            line: line_no,
            message: format!(
                "shot template '{tmpl_name}' expects {} argument(s), found {}",
                tmpl.params.len(),
                raw_args.len()
            ),
        });
    }
    for (idx, raw) in raw_args.iter().enumerate() {
        let arg = raw.trim();
        let (param_idx, val_expr) = if let Some((k, v)) = arg.split_once(':') {
            let key = k.trim();
            let pos = tmpl
                .params
                .iter()
                .position(|p| p == key)
                .ok_or_else(|| DslError::Parse {
                    line: line_no,
                    message: format!("unknown parameter '{key}' for shot template '{tmpl_name}'"),
                })?;
            (pos, v.trim())
        } else {
            (idx, arg)
        };
        if bound[param_idx] {
            return Err(DslError::Parse {
                line: line_no,
                message: format!(
                    "duplicate argument for parameter '{}' in shot template '{tmpl_name}'",
                    tmpl.params[param_idx]
                ),
            });
        }
        bound[param_idx] = true;
        let val = eval_const_val(val_expr, consts, line_no)?;
        local_consts.insert(tmpl.params[param_idx].clone(), val);
    }

    let synthetic_name = format!("__inst_{tmpl_name}_{}", shot_env.shots.len());
    let (decl, _) = parse_shot_block(
        shot_env.lines,
        tmpl.start_idx,
        Some(synthetic_name.clone()),
        &local_consts,
        shot_env,
    )?;
    shot_env.shots.push(decl);
    Ok(synthetic_name)
}

pub(crate) fn parse_shot_block(
    lines: &[(usize, &str)],
    start_idx: usize,
    override_name: Option<String>,
    consts: &ConstEnv,
    shot_env: &mut ShotEnv<'_>,
) -> Result<(ShotDecl, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let (parsed_name, _, base_expr) = parse_shot_header_full(header, header_line)?;
    let name = override_name.unwrap_or(parsed_name);

    let inherited_owned = match base_expr {
        Some(base) => {
            let resolved_base = resolve_shot_ref(&base, header_line, consts, shot_env)?;
            Some(
                shot_env
                    .shots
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
    let mut triggers: Vec<TriggerRule> = inherited.map_or_else(Vec::new, |b| b.triggers.clone());
    let mut color_cycle: Option<ColorCycle> = inherited.and_then(|b| b.color_cycle);
    let mut envelope: Option<LifecycleEnvelope> = inherited.and_then(|b| b.envelope);
    let mut hit_policy: HitPolicy = inherited.map_or(HitPolicy::Despawn, |b| b.hit_policy);
    let mut scale: ScaleSpec = inherited.map_or(ScaleSpec::IDENTITY, |b| b.scale);
    let mut spin_rad: f32 = inherited.map_or(0.0, |b| b.spin_rad);
    let mut bursts: Vec<(f64, String)> = inherited.map_or_else(Vec::new, |b| b.bursts.clone());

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
        if text.starts_with("on ") && text.ends_with('{') {
            let (block_rules, block_bursts, next_idx) =
                parse_trigger_block(lines, idx - 1, consts)?;
            triggers.extend(block_rules);
            bursts.extend(block_bursts);
            idx = next_idx;
            continue;
        }
        let (key, value) = text.split_once(':').ok_or_else(|| DslError::Parse {
            line: line_no,
            message: format!("expected 'key: value' inside shot '{name}'"),
        })?;
        let key = key.trim();
        let value = value.trim();
        match key {
            "trajectory" => trajectory = Some(parse_trajectory_expr(value, line_no, consts)?),
            "sdf" => sdf = Some(parse_sdf_expr(value, line_no, consts)?),
            "radius" => bounding_radius = Some(parse_f64(value, line_no, consts)?),
            "lifetime" => lifetime = parse_f64(value, line_no, consts)?,
            "color" => color_rgba = parse_color(value, line_no, consts)?,
            "color_cycle" => color_cycle = Some(parse_color_cycle(value, line_no, consts)?),
            "envelope" => envelope = Some(parse_envelope(value, line_no, consts)?),
            "hit" => hit_policy = parse_hit_policy(value, line_no)?,
            "scale" => {
                let s = parse_f32(value, line_no, consts)?;
                if !s.is_finite() || s <= 0.0 {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: "shot 'scale' must be finite and > 0".to_owned(),
                    });
                }
                scale.base = s;
            }
            "scale_rate" => {
                let r = parse_f32(value, line_no, consts)?;
                if !r.is_finite() {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: "shot 'scale_rate' must be finite".to_owned(),
                    });
                }
                scale.rate = r;
            }
            "spin" => {
                let deg = parse_f32(value, line_no, consts)?;
                if !deg.is_finite() {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: "shot 'spin' must be finite (degrees/sec)".to_owned(),
                    });
                }
                spin_rad = deg.to_radians();
            }
            "emissive" => emissive = parse_f32(value, line_no, consts)?,
            "aim" => triggers.push(parse_aim_field(value, line_no, consts)?),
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
            _ if key.starts_with("on ") => {
                if let Some((t_burst, emitter_name)) =
                    parse_shot_burst_trigger(key, value, line_no, consts)?
                {
                    bursts.push((t_burst, emitter_name));
                } else {
                    triggers.push(parse_shot_trigger(key, value, line_no, consts)?);
                }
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
            triggers,
            color_cycle,
            envelope,
            hit_policy,
            scale,
            spin_rad,
            bursts,
        },
        idx,
    ))
}

fn parse_shot_header_full(
    header: &str,
    line: usize,
) -> Result<(String, Vec<String>, Option<String>), DslError> {
    let rest = header
        .strip_prefix("shot ")
        .and_then(|s| s.strip_suffix('{'))
        .map(str::trim)
        .ok_or_else(|| DslError::Parse {
            line,
            message: "expected 'shot <name>[(p1, ...)] [: <base>] {'".to_owned(),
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
        let mut params = Vec::new();
        for p in params_str.split(',') {
            let p = p.trim();
            if p.is_empty() {
                continue;
            }
            if !p.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                || !p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                return Err(DslError::Parse {
                    line,
                    message: format!("invalid shot parameter name '{p}'"),
                });
            }
            params.push(p.to_owned());
        }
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

fn parse_aim_field(
    value: &str,
    line_no: usize,
    consts: &ConstEnv,
) -> Result<TriggerRule, DslError> {
    let parts: Vec<&str> = value.split(',').map(str::trim).collect();
    if parts.len() != 2 {
        return Err(DslError::Parse {
            line: line_no,
            message: "aim expects 'aim: <target_tag>, <speed>'".to_owned(),
        });
    }
    let target_tag = parts[0].to_owned();
    let speed = parse_f64(parts[1], line_no, consts)?;
    if target_tag.is_empty() || !speed.is_finite() || speed <= 0.0 {
        return Err(DslError::Parse {
            line: line_no,
            message: "aim requires non-empty target tag and speed > 0".to_owned(),
        });
    }
    Ok(TriggerRule::Homing {
        at_local_t: 0.0,
        target_tag,
        speed,
    })
}

fn parse_color_cycle(
    value: &str,
    line_no: usize,
    consts: &ConstEnv,
) -> Result<ColorCycle, DslError> {
    let args: Vec<&str> = split_top_level(value, ',')
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if args.len() < 2 {
        return Err(DslError::Parse {
            line: line_no,
            message: "color_cycle expects '[c1, c2, ...], freq: <hz> [, mode: smooth|step]'"
                .to_owned(),
        });
    }
    let list_inner = args[0]
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .ok_or_else(|| DslError::Parse {
            line: line_no,
            message: "color_cycle palette must be a '[...]' list of colors".to_owned(),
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
                message: "color_cycle supports at most 4 color stops".to_owned(),
            });
        }
        colors[count] = parse_color(stop, line_no, consts)?;
        count += 1;
    }
    if count < 2 {
        return Err(DslError::Parse {
            line: line_no,
            message: "color_cycle requires at least 2 color stops".to_owned(),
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
                                "unknown color_cycle mode '{other}' (expected 'smooth' or 'step')"
                            ),
                        });
                    }
                };
            }
            other => {
                return Err(DslError::Parse {
                    line: line_no,
                    message: format!("unknown color_cycle argument '{other}'"),
                });
            }
        }
    }
    let freq_hz = freq_hz.ok_or_else(|| DslError::Parse {
        line: line_no,
        message: "color_cycle requires 'freq: <hz>'".to_owned(),
    })?;
    if !freq_hz.is_finite() || freq_hz <= 0.0 {
        return Err(DslError::Parse {
            line: line_no,
            message: "color_cycle frequency must be > 0".to_owned(),
        });
    }

    Ok(ColorCycle {
        colors,
        count: count as u8,
        freq_hz,
        mode,
    })
}

fn parse_envelope(
    value: &str,
    line_no: usize,
    consts: &ConstEnv,
) -> Result<LifecycleEnvelope, DslError> {
    let trimmed = value.trim();
    let inner = trimmed
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .ok_or_else(|| DslError::Parse {
            line: line_no,
            message: "envelope expects '(telegraph: <s?>, expand: <s?>, collapse: <s?>)'"
                .to_owned(),
        })?;
    let mut env = LifecycleEnvelope::NONE;
    for raw in split_top_level(inner, ',') {
        let part = raw.trim();
        if part.is_empty() {
            continue;
        }
        let (k, v) = part.split_once(':').ok_or_else(|| DslError::Parse {
            line: line_no,
            message: format!("expected 'key: value' inside envelope(...), found '{part}'"),
        })?;
        let secs = parse_f64(v.trim(), line_no, consts)?;
        if !secs.is_finite() || secs < 0.0 {
            return Err(DslError::Parse {
                line: line_no,
                message: format!("envelope '{}' duration must be finite and >= 0", k.trim()),
            });
        }
        match k.trim() {
            "telegraph" => env.telegraph = secs as f32,
            "expand" => env.expand = secs as f32,
            "collapse" => env.collapse = secs as f32,
            other => {
                return Err(DslError::Parse {
                    line: line_no,
                    message: format!(
                        "unknown envelope argument '{other}' (expected 'telegraph', 'expand', or 'collapse')"
                    ),
                });
            }
        }
    }
    Ok(env)
}

fn parse_tag_filter(expr: &str, line_no: usize) -> Result<TagFilter, DslError> {
    let mut include = Vec::new();
    let mut exclude = Vec::new();
    for raw in expr.split('&') {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        let (is_neg, name) = if let Some(rest) = token.strip_prefix('!') {
            (true, rest.trim())
        } else if let Some(inner) = strip_call(token, "not") {
            (true, inner.trim())
        } else {
            (false, token)
        };
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(DslError::Parse {
                line: line_no,
                message: format!("invalid tag identifier '{name}' in sensor filter"),
            });
        }
        if is_neg {
            exclude.push(name.to_owned());
        } else {
            include.push(name.to_owned());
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

enum TriggerBlockHeader {
    Proximity(ProximityKind, TagFilter, f64),
    Timed(f64),
}

fn parse_trigger_block(
    lines: &[(usize, &str)],
    start_idx: usize,
    consts: &ConstEnv,
) -> Result<(Vec<TriggerRule>, Vec<(f64, String)>, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let parsed_head = parse_trigger_block_header(header, header_line, consts)?;

    let mut patch = TriggerPatch::default();
    let mut patch_modified = false;
    let mut extra_rules = Vec::new();
    let mut extra_bursts = Vec::new();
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
        if let TriggerBlockHeader::Timed(at_local_t) = parsed_head {
            if let Some(emitter_arg) = strip_call(text, "burst") {
                let emitter_name = emitter_arg.trim().to_owned();
                if emitter_name.is_empty() {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: "burst(...) requires a target emitter name".to_owned(),
                    });
                }
                extra_bursts.push((at_local_t, emitter_name));
                continue;
            }
            if strip_call(text, "homing").is_some() {
                extra_rules.push(parse_timed_action(at_local_t, text, line_no, consts)?);
                continue;
            }
        }
        apply_trigger_patch_line(&mut patch, text, line_no, consts)?;
        patch_modified = true;
    }

    if !closed {
        return Err(DslError::Parse {
            line: header_line,
            message: "unclosed trigger block".to_owned(),
        });
    }

    let mut rules = Vec::new();
    match parsed_head {
        TriggerBlockHeader::Proximity(kind, filter, radius) => {
            rules.push(TriggerRule::Proximity {
                kind,
                filter,
                radius,
                patch,
            });
        }
        TriggerBlockHeader::Timed(at_local_t) => {
            if patch_modified || (extra_rules.is_empty() && extra_bursts.is_empty()) {
                rules.push(TriggerRule::TimedPatch { at_local_t, patch });
            }
        }
    }
    rules.extend(extra_rules);
    Ok((rules, extra_bursts, idx))
}

fn parse_trigger_block_header(
    header: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<TriggerBlockHeader, DslError> {
    let body_head = header
        .strip_prefix("on ")
        .and_then(|s| s.strip_suffix('{'))
        .map(str::trim)
        .ok_or_else(|| DslError::Parse {
            line,
            message: "expected 'on enter(...) {', 'on exit(...) {', or 'on time(t) {'".to_owned(),
        })?;

    if let Some(a) = strip_call(body_head, "enter") {
        let (filter, radius) = parse_proximity_args(a, line, consts)?;
        return Ok(TriggerBlockHeader::Proximity(
            ProximityKind::Enter,
            filter,
            radius,
        ));
    }
    if let Some(a) = strip_call(body_head, "exit") {
        let (filter, radius) = parse_proximity_args(a, line, consts)?;
        return Ok(TriggerBlockHeader::Proximity(
            ProximityKind::Exit,
            filter,
            radius,
        ));
    }
    if let Some(t_arg) = strip_call(body_head, "time") {
        let at_local_t = parse_f64(t_arg.trim(), line, consts)?;
        if !at_local_t.is_finite() || at_local_t <= 0.0 {
            return Err(DslError::Parse {
                line,
                message: "on time(t) requires finite t > 0".to_owned(),
            });
        }
        return Ok(TriggerBlockHeader::Timed(at_local_t));
    }
    Err(DslError::Parse {
        line,
        message: format!(
            "unknown trigger block '{body_head}' (expected 'enter(...)', 'exit(...)', or 'time(t)')"
        ),
    })
}

fn parse_proximity_args(
    args: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<(TagFilter, f64), DslError> {
    let (filter_raw, radius_raw) = args.rsplit_once(',').ok_or_else(|| DslError::Parse {
        line,
        message: "proximity sensor expects '(<tag_filter>, <radius>)'".to_owned(),
    })?;
    let filter = parse_tag_filter(filter_raw.trim(), line)?;
    let radius = parse_f64(radius_raw.trim(), line, consts)?;
    if !radius.is_finite() || radius <= 0.0 {
        return Err(DslError::Parse {
            line,
            message: "proximity sensor radius must be finite and > 0".to_owned(),
        });
    }
    Ok((filter, radius))
}

fn apply_trigger_patch_line(
    patch: &mut TriggerPatch,
    text: &str,
    line_no: usize,
    consts: &ConstEnv,
) -> Result<(), DslError> {
    if text == "reset" {
        patch.appearance = AppearancePatch::RestoreBase;
        patch.speed_scale = Some(1.0);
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
                        "unknown reset target '{other}' (expected 'all', 'style', or 'speed')"
                    ),
                });
            }
        }
        return Ok(());
    }
    if text == "kill" {
        patch.lifecycle = LifecycleAction::Kill;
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
    let (k, v) = text.split_once(':').ok_or_else(|| DslError::Parse {
        line: line_no,
        message: format!(
            "expected 'key: value', 'turn(...)', 'reset[(all|style|speed)]', or 'kill' inside trigger block, got '{text}'"
        ),
    })?;
    match k.trim() {
        "speed_scale" => {
            let scale = parse_f64(v.trim(), line_no, consts)?;
            if !scale.is_finite() || scale < 0.0 {
                return Err(DslError::Parse {
                    line: line_no,
                    message: "speed_scale must be finite and >= 0".to_owned(),
                });
            }
            patch.speed_scale = Some(scale);
        }
        "set_speed" | "speed" => {
            let spd = parse_f64(v.trim(), line_no, consts)?;
            if !spd.is_finite() || spd < 0.0 {
                return Err(DslError::Parse {
                    line: line_no,
                    message: "set_speed must be finite and >= 0".to_owned(),
                });
            }
            patch.set_speed = Some(spd);
        }
        "angular_scale" => {
            let scale = parse_f64(v.trim(), line_no, consts)?;
            if !scale.is_finite() {
                return Err(DslError::Parse {
                    line: line_no,
                    message: "angular_scale must be finite".to_owned(),
                });
            }
            patch.angular_scale = Some(scale);
        }
        "angular_velocity" => {
            let deg_per_sec = parse_f64(v.trim(), line_no, consts)?;
            if !deg_per_sec.is_finite() {
                return Err(DslError::Parse {
                    line: line_no,
                    message: "angular_velocity must be finite".to_owned(),
                });
            }
            patch.angular_velocity_rad = Some(deg_per_sec.to_radians());
        }
        "accel" => {
            let trimmed_v = v.trim().trim_start_matches('(').trim_end_matches(')');
            patch.acceleration = Some(parse_vec3(trimmed_v, line_no, consts)?);
        }
        "color" => patch.appearance = AppearancePatch::SetColor(parse_color(v.trim(), line_no, consts)?),
        "color_cycle" => {
            patch.appearance = AppearancePatch::SetCycle(parse_color_cycle(v.trim(), line_no, consts)?);
        }
        "emissive" => patch.emissive = Some(parse_f32(v.trim(), line_no, consts)?),
        "scale" => {
            let s = parse_f32(v.trim(), line_no, consts)?;
            if !s.is_finite() || s <= 0.0 {
                return Err(DslError::Parse {
                    line: line_no,
                    message: "trigger patch 'scale' must be finite and > 0".to_owned(),
                });
            }
            patch.scale = Some(s);
        }
        "scale_rate" => {
            let r = parse_f32(v.trim(), line_no, consts)?;
            if !r.is_finite() {
                return Err(DslError::Parse {
                    line: line_no,
                    message: "trigger patch 'scale_rate' must be finite".to_owned(),
                });
            }
            patch.scale_rate = Some(r);
        }
        other => {
            return Err(DslError::Parse {
                line: line_no,
                message: format!("unknown trigger patch field '{other}'"),
            });
        }
    }
    Ok(())
}

fn parse_shot_burst_trigger(
    key: &str,
    value: &str,
    line_no: usize,
    consts: &ConstEnv,
) -> Result<Option<(f64, String)>, DslError> {
    let event = key.trim_start_matches("on ").trim();
    let Some(time_arg) = strip_call(event, "time") else {
        return Ok(None);
    };
    let Some(emitter_arg) = strip_call(value, "burst") else {
        return Ok(None);
    };
    let t_burst = parse_f64(time_arg.trim(), line_no, consts)?;
    if !t_burst.is_finite() || t_burst <= 0.0 {
        return Err(DslError::Parse {
            line: line_no,
            message: "on time(t): burst(...) requires finite t > 0".to_owned(),
        });
    }
    let emitter_name = emitter_arg.trim().to_owned();
    if emitter_name.is_empty() {
        return Err(DslError::Parse {
            line: line_no,
            message: "burst(...) requires a target emitter name".to_owned(),
        });
    }
    Ok(Some((t_burst, emitter_name)))
}

fn parse_shot_trigger(
    key: &str,
    value: &str,
    line_no: usize,
    consts: &ConstEnv,
) -> Result<TriggerRule, DslError> {
    let event = key.trim_start_matches("on ").trim();
    if event == "wall_hit" {
        return parse_wall_hit_action(value, line_no, consts);
    }
    if let Some(time_arg) = strip_call(event, "time") {
        let at_local_t = parse_f64(time_arg.trim(), line_no, consts)?;
        if !at_local_t.is_finite() || at_local_t <= 0.0 {
            return Err(DslError::Parse {
                line: line_no,
                message: "on time(t) requires finite t > 0".to_owned(),
            });
        }
        return parse_timed_action(at_local_t, value, line_no, consts);
    }
    Err(DslError::Parse {
        line: line_no,
        message: format!("unknown trigger event '{event}' (expected 'wall_hit' or 'time(t)')"),
    })
}

fn parse_wall_hit_action(
    value: &str,
    line_no: usize,
    consts: &ConstEnv,
) -> Result<TriggerRule, DslError> {
    if value == "reflect" {
        return Ok(TriggerRule::WallReflect {
            restitution: 1.0,
            max_bounces: 3,
        });
    }
    let Some(args) = strip_call(value, "reflect") else {
        return Err(DslError::Parse {
            line: line_no,
            message: format!("unknown wall_hit action '{value}' (expected 'reflect(...)')"),
        });
    };
    let mut restitution = 1.0_f64;
    let mut max_bounces = 3_u32;
    if !args.trim().is_empty() {
        for (i, part) in args.split(',').map(str::trim).enumerate() {
            if let Some((k, v)) = part.split_once(':') {
                match k.trim() {
                    "restitution" => restitution = parse_f64(v.trim(), line_no, consts)?,
                    "max_bounces" => max_bounces = parse_u32(v.trim(), line_no, consts)?,
                    other => {
                        return Err(DslError::Parse {
                            line: line_no,
                            message: format!("unknown reflect parameter '{other}'"),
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
                    message: "reflect expects at most 2 arguments (restitution, max_bounces)"
                        .to_owned(),
                });
            }
        }
    }
    if !restitution.is_finite() || restitution < 0.0 || max_bounces == 0 {
        return Err(DslError::Parse {
            line: line_no,
            message: "reflect requires restitution >= 0 and max_bounces >= 1".to_owned(),
        });
    }
    Ok(TriggerRule::WallReflect {
        restitution,
        max_bounces,
    })
}

fn parse_timed_action(
    at_local_t: f64,
    value: &str,
    line_no: usize,
    consts: &ConstEnv,
) -> Result<TriggerRule, DslError> {
    let Some(args) = strip_call(value, "homing") else {
        return Err(DslError::Parse {
            line: line_no,
            message: format!(
                "unknown timed trigger action '{value}' (expected 'homing(tag, speed)')"
            ),
        });
    };
    let parts: Vec<&str> = args.split(',').map(str::trim).collect();
    if parts.len() != 2 {
        return Err(DslError::Parse {
            line: line_no,
            message: "homing expects 'homing(<target_tag>, <speed>)'".to_owned(),
        });
    }
    let target_tag = parts[0]
        .strip_prefix("target:")
        .unwrap_or(parts[0])
        .trim()
        .to_owned();
    let speed_raw = parts[1].strip_prefix("speed:").unwrap_or(parts[1]).trim();
    let speed = parse_f64(speed_raw, line_no, consts)?;
    if target_tag.is_empty() || !speed.is_finite() || speed <= 0.0 {
        return Err(DslError::Parse {
            line: line_no,
            message: "homing requires non-empty target tag and speed > 0".to_owned(),
        });
    }
    Ok(TriggerRule::Homing {
        at_local_t,
        target_tag,
        speed,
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
            message: format!("turn(...) expects 'turn(yaw_deg[, pitch_deg])' or 'turn(yaw: d, pitch: d)', found '{args}'"),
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
