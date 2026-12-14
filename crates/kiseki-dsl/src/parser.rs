//! Line-structured parser for `.dmk` spells, emitters, shots, multi-pattern emissions,
//! analytical curves, splines, and SDF expressions.

use kiseki_ir::{
    AppearancePatch, AttachMode, BindingKind, ColorCycle, ColorCycleMode, LifecycleAction,
    ProximityKind, TagFilter, TriggerPatch, TriggerRule, Vec3,
};

use crate::ast::{
    BindingDecl, DmkModule, EmissionDecl, EmitterDecl, PhaseDecl, PhaseEmitDecl, SdfExpr,
    ShotDecl, SpawnPattern, SpellDecl, TrajectoryExpr,
};
use crate::error::DslError;

/// Parses a `.dmk` source string into a [`DmkModule`] AST.
pub fn parse_dmk(source: &str) -> Result<DmkModule, DslError> {
    let lines: Vec<(usize, &str)> = source
        .lines()
        .enumerate()
        .map(|(i, raw)| (i + 1, strip_comment(raw).trim()))
        .collect();

    let mut idx = 0;
    let mut bindings = Vec::new();
    let mut required_tags = Vec::new();
    let mut shots = Vec::new();
    let mut emitters = Vec::new();
    let mut spells = Vec::new();
    let mut emissions = Vec::new();

    while idx < lines.len() {
        let (line_no, text) = lines[idx];
        if text.is_empty() {
            idx += 1;
            continue;
        }
        if text == "bindings {" || text.starts_with("bindings{") {
            let (parsed, next_idx) = parse_bindings_block(&lines, idx)?;
            bindings.extend(parsed);
            idx = next_idx;
        } else if text.starts_with("import ") {
            let (parsed_bindings, parsed_tags, next_idx) = parse_import_decl(&lines, idx)?;
            bindings.extend(parsed_bindings);
            required_tags.extend(parsed_tags);
            idx = next_idx;
        } else if text == "requires {" || text.starts_with("requires{") {
            let (parsed, next_idx) = parse_requires_block(&lines, idx)?;
            required_tags.extend(parsed);
            idx = next_idx;
        } else if text.starts_with("shot ") {
            let (shot, next_idx) = parse_shot_block(&lines, idx)?;
            shots.push(shot);
            idx = next_idx;
        } else if text.starts_with("emitter ") {
            let (emitter, next_idx) = parse_emitter_block(&lines, idx)?;
            emitters.push(emitter);
            idx = next_idx;
        } else if text.starts_with("spell ") {
            let (spell, next_idx) = parse_spell_block(&lines, idx)?;
            spells.push(spell);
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

    Ok(DmkModule {
        bindings,
        required_tags,
        shots,
        emitters,
        spells,
        emissions,
    })
}

fn parse_bindings_block(
    lines: &[(usize, &str)],
    start_idx: usize,
) -> Result<(Vec<BindingDecl>, usize), DslError> {
    let (header_line, _) = lines[start_idx];
    let mut out = Vec::new();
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
        let (lhs, rhs_default) = match text.split_once('=') {
            Some((l, r)) => (l.trim(), Some(parse_f64(r.trim(), line_no)?)),
            None => (text, None),
        };
        let parts: Vec<&str> = lhs.split_whitespace().collect();
        if parts.len() != 3 {
            return Err(DslError::Parse {
                line: line_no,
                message: format!(
                    "expected '<required|optional> <anchor|asset|material|parameter> <symbol> [= default]', found '{text}'"
                ),
            });
        }
        let required = match parts[0] {
            "required" => true,
            "optional" => false,
            other => {
                return Err(DslError::Parse {
                    line: line_no,
                    message: format!("expected 'required' or 'optional', found '{other}'"),
                });
            }
        };
        let kind = match parts[1] {
            "anchor" => BindingKind::Anchor,
            "asset" => BindingKind::Asset,
            "material" => BindingKind::Material,
            "parameter" => BindingKind::Parameter,
            other => {
                return Err(DslError::Parse {
                    line: line_no,
                    message: format!("unknown binding kind '{other}'"),
                });
            }
        };
        if !required && rhs_default.is_none() {
            return Err(DslError::Parse {
                line: line_no,
                message: format!(
                    "optional binding '{}' must declare an explicit deterministic default ('= <value>')",
                    parts[2]
                ),
            });
        }
        if required && rhs_default.is_some() {
            return Err(DslError::Parse {
                line: line_no,
                message: format!(
                    "required binding '{}' must not declare an implicit default value",
                    parts[2]
                ),
            });
        }
        out.push(BindingDecl {
            line: line_no,
            kind,
            symbol: parts[2].to_string(),
            required,
            default_value: rhs_default,
        });
    }

    if !closed {
        return Err(DslError::Parse {
            line: header_line,
            message: "unclosed bindings block".to_string(),
        });
    }
    Ok((out, idx))
}

fn parse_import_decl(
    lines: &[(usize, &str)],
    start_idx: usize,
) -> Result<(Vec<BindingDecl>, Vec<String>, usize), DslError> {
    let (header_line, raw) = lines[start_idx];
    let rest = raw
        .strip_prefix("import ")
        .ok_or_else(|| DslError::Parse {
            line: header_line,
            message: format!("expected 'import <kind> ...', found '{raw}'"),
        })?
        .trim();

    let (kind_str, tail) = rest
        .split_once(|c: char| c.is_whitespace() || c == '{')
        .ok_or_else(|| DslError::Parse {
            line: header_line,
            message: format!(
                "expected 'import <asset|material|parameter|anchor|tag> <name | {{ ... }}>', found '{raw}'"
            ),
        })?;
    let after_kind = rest[kind_str.len()..].trim();

    let mut entries: Vec<(usize, String)> = Vec::new();
    let mut next_idx = start_idx + 1;

    if let Some(after_brace) = after_kind.strip_prefix('{') {
        if let Some(inner) = after_brace.strip_suffix('}') {
            for item in inner.split(',') {
                let t = item.trim();
                if !t.is_empty() {
                    entries.push((header_line, t.to_string()));
                }
            }
        } else {
            let first_part = after_brace.trim();
            if !first_part.is_empty() {
                for item in first_part.split(',') {
                    let t = item.trim();
                    if !t.is_empty() {
                        entries.push((header_line, t.to_string()));
                    }
                }
            }
            let mut closed = false;
            while next_idx < lines.len() {
                let (ln, text) = lines[next_idx];
                next_idx += 1;
                if text.is_empty() {
                    continue;
                }
                if let Some(before) = text.strip_suffix('}') {
                    for item in before.split(',') {
                        let t = item.trim();
                        if !t.is_empty() {
                            entries.push((ln, t.to_string()));
                        }
                    }
                    closed = true;
                    break;
                }
                for item in text.split(',') {
                    let t = item.trim();
                    if !t.is_empty() {
                        entries.push((ln, t.to_string()));
                    }
                }
            }
            if !closed {
                return Err(DslError::Parse {
                    line: header_line,
                    message: "unclosed 'import { ... }' block".to_string(),
                });
            }
        }
    } else {
        let single = tail.trim();
        if single.is_empty() {
            return Err(DslError::Parse {
                line: header_line,
                message: format!("missing symbol after 'import {kind_str}'"),
            });
        }
        entries.push((header_line, single.to_string()));
    }

    if entries.is_empty() {
        return Err(DslError::Parse {
            line: header_line,
            message: format!("empty 'import {kind_str}' declaration"),
        });
    }

    if kind_str == "tag" {
        let mut tags = Vec::with_capacity(entries.len());
        for (ln, entry) in entries {
            if entry.contains('=') || entry.split_whitespace().count() != 1 {
                return Err(DslError::Parse {
                    line: ln,
                    message: format!("invalid tag name '{entry}' in import tag"),
                });
            }
            tags.push(entry);
        }
        return Ok((Vec::new(), tags, next_idx));
    }

    let kind = match kind_str {
        "anchor" => BindingKind::Anchor,
        "asset" => BindingKind::Asset,
        "material" => BindingKind::Material,
        "parameter" => BindingKind::Parameter,
        other => {
            return Err(DslError::Parse {
                line: header_line,
                message: format!(
                    "unknown import kind '{other}' (expected asset, material, parameter, anchor, or tag)"
                ),
            });
        }
    };

    let mut bindings = Vec::with_capacity(entries.len());
    for (ln, entry) in entries {
        let (lhs, rhs_default) = match entry.split_once('=') {
            Some((l, r)) => (l.trim(), Some(parse_f64(r.trim(), ln)?)),
            None => (entry.as_str(), None),
        };
        if lhs.is_empty() || lhs.split_whitespace().count() != 1 {
            return Err(DslError::Parse {
                line: ln,
                message: format!("invalid import symbol '{lhs}'"),
            });
        }
        bindings.push(BindingDecl {
            line: ln,
            kind,
            symbol: lhs.to_string(),
            required: rhs_default.is_none(),
            default_value: rhs_default,
        });
    }

    Ok((bindings, Vec::new(), next_idx))
}

fn parse_requires_block(
    lines: &[(usize, &str)],
    start_idx: usize,
) -> Result<(Vec<String>, usize), DslError> {
    let (header_line, _) = lines[start_idx];
    let mut tags = Vec::new();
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
        let inner = text
            .strip_prefix("tag(")
            .and_then(|s| s.strip_suffix(')'))
            .map(str::trim)
            .ok_or_else(|| DslError::Parse {
                line: line_no,
                message: format!("expected 'tag(<name>)' inside requires block, found '{text}'"),
            })?;
        let tag = inner.trim_matches('"');
        if tag.is_empty() || tag.contains(char::is_whitespace) {
            return Err(DslError::Parse {
                line: line_no,
                message: format!("invalid required entity tag '{tag}'"),
            });
        }
        tags.push(tag.to_string());
    }

    if !closed {
        return Err(DslError::Parse {
            line: header_line,
            message: "unclosed requires block".to_string(),
        });
    }
    Ok((tags, idx))
}

fn strip_comment(line: &str) -> &str {
    match line.find("//") {
        Some(pos) => &line[..pos],
        None => line,
    }
}

fn parse_named_block_header<'a>(
    header: &'a str,
    keyword: &str,
    line: usize,
) -> Result<&'a str, DslError> {
    let prefix = format!("{keyword} ");
    let rest = header
        .strip_prefix(&prefix)
        .and_then(|s| s.strip_suffix('{'))
        .map(str::trim)
        .ok_or_else(|| DslError::Parse {
            line,
            message: format!("expected '{keyword} <name> {{'"),
        })?;
    if rest.is_empty() || rest.contains(char::is_whitespace) {
        return Err(DslError::Parse {
            line,
            message: format!("invalid {keyword} identifier '{rest}'"),
        });
    }
    Ok(rest)
}

fn parse_shot_block(
    lines: &[(usize, &str)],
    start_idx: usize,
) -> Result<(ShotDecl, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let name = parse_named_block_header(header, "shot", header_line)?.to_string();

    let mut trajectory: Option<TrajectoryExpr> = None;
    let mut sdf: Option<SdfExpr> = None;
    let mut bounding_radius: Option<f64> = None;
    let mut lifetime: f64 = 5.0;
    let mut color_rgba: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
    let mut emissive: f32 = 1.0;
    let mut atlas_id: u32 = 0;
    let mut asset_symbol: Option<String> = None;
    let mut attach_mode = AttachMode::Default;
    let mut explicit_attach = false;
    let mut anchor_symbol: Option<String> = None;
    let mut triggers: Vec<TriggerRule> = Vec::new();
    let mut color_cycle: Option<ColorCycle> = None;
    let mut bursts: Vec<(f64, String)> = Vec::new();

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
            let (rule, next_idx) = parse_trigger_block(lines, idx - 1)?;
            triggers.push(rule);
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
            "trajectory" => trajectory = Some(parse_trajectory_expr(value, line_no)?),
            "sdf" => sdf = Some(parse_sdf_expr(value, line_no)?),
            "radius" => bounding_radius = Some(parse_f64(value, line_no)?),
            "lifetime" => lifetime = parse_f64(value, line_no)?,
            "color" => color_rgba = parse_rgba(value, line_no)?,
            "color_cycle" => color_cycle = Some(parse_color_cycle(value, line_no)?),
            "emissive" => emissive = parse_f32(value, line_no)?,
            "aim" => {
                let parts: Vec<&str> = value.split(',').map(str::trim).collect();
                if parts.len() != 2 {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: "aim expects 'aim: <target_tag>, <speed>'".to_owned(),
                    });
                }
                let target_tag = parts[0].to_owned();
                let speed = parse_f64(parts[1], line_no)?;
                if target_tag.is_empty() || !speed.is_finite() || speed <= 0.0 {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: "aim requires non-empty target tag and speed > 0".to_owned(),
                    });
                }
                triggers.push(TriggerRule::Homing {
                    at_local_t: 0.0,
                    target_tag,
                    speed,
                });
            }
            "atlas" => atlas_id = parse_u32(value, line_no)?,
            "asset" => {
                if value.is_empty()
                    || !value
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: format!("invalid asset symbol '{value}'"),
                    });
                }
                asset_symbol = Some(value.to_string());
            }
            "attach" => {
                let parsed = match value {
                    "spawn" | "spawn_origin" => AttachMode::Spawn,
                    "follow" | "anchor" => AttachMode::Follow,
                    "world" => AttachMode::World,
                    _ => {
                        return Err(DslError::Parse {
                            line: line_no,
                            message: format!(
                                "unknown attach mode '{value}' (expected 'spawn', 'follow', or 'world')"
                            ),
                        });
                    }
                };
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
                if value.is_empty()
                    || !value
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: format!("invalid {key} symbol '{value}'"),
                    });
                }
                if anchor_symbol.is_some() {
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
                anchor_symbol = Some(value.to_string());
            }
            _ if key.starts_with("on ") => {
                if let Some((t_burst, emitter_name)) = parse_shot_burst_trigger(key, value, line_no)?
                {
                    bursts.push((t_burst, emitter_name));
                } else {
                    triggers.push(parse_shot_trigger(key, value, line_no)?);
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
            atlas_id,
            asset_symbol,
            attach_mode,
            anchor_symbol,
            triggers,
            color_cycle,
            bursts,
        },
        idx,
    ))
}

fn parse_color_cycle(value: &str, line_no: usize) -> Result<ColorCycle, DslError> {
    let (palette_part, freq_part) = value.split_once(';').ok_or_else(|| DslError::Parse {
        line: line_no,
        message: "color_cycle expects '(r,g,b), (r,g,b)[, ...]; <freq> [smooth|step]'".to_owned(),
    })?;

    let mut colors = [[1.0_f32; 4]; 4];
    let mut count = 0usize;
    let mut rest = palette_part.trim();
    while !rest.is_empty() {
        let Some(open) = rest.find('(') else {
            return Err(DslError::Parse {
                line: line_no,
                message: "expected '(r, g, b)' tuple in color_cycle".to_owned(),
            });
        };
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find(')') else {
            return Err(DslError::Parse {
                line: line_no,
                message: "unclosed '(' in color_cycle".to_owned(),
            });
        };
        if count >= 4 {
            return Err(DslError::Parse {
                line: line_no,
                message: "color_cycle supports at most 4 color stops".to_owned(),
            });
        }
        let tuple = &after_open[..close];
        let nums: Vec<f32> = tuple
            .split(',')
            .map(|p| parse_f32(p.trim(), line_no))
            .collect::<Result<_, _>>()?;
        colors[count] = match nums.as_slice() {
            [r, g, b] => [*r, *g, *b, 1.0],
            [r, g, b, a] => [*r, *g, *b, *a],
            _ => {
                return Err(DslError::Parse {
                    line: line_no,
                    message: "each color_cycle stop requires 3 (r,g,b) or 4 (r,g,b,a) floats"
                        .to_owned(),
                });
            }
        };
        count += 1;
        rest = after_open[close + 1..].trim_start_matches([',', ' ', '\t']);
    }
    if count < 2 {
        return Err(DslError::Parse {
            line: line_no,
            message: "color_cycle requires at least 2 color stops".to_owned(),
        });
    }

    let freq_tokens: Vec<&str> = freq_part.split_whitespace().collect();
    if freq_tokens.is_empty() || freq_tokens.len() > 2 {
        return Err(DslError::Parse {
            line: line_no,
            message: "color_cycle frequency expects '<freq_hz> [smooth|step]'".to_owned(),
        });
    }
    let freq_hz = parse_f32(freq_tokens[0], line_no)?;
    if !freq_hz.is_finite() || freq_hz <= 0.0 {
        return Err(DslError::Parse {
            line: line_no,
            message: "color_cycle frequency must be > 0".to_owned(),
        });
    }
    let mode = match freq_tokens.get(1).copied() {
        None | Some("smooth") => ColorCycleMode::Smooth,
        Some("step") => ColorCycleMode::Step,
        Some(other) => {
            return Err(DslError::Parse {
                line: line_no,
                message: format!("unknown color_cycle mode '{other}' (expected 'smooth' or 'step')"),
            });
        }
    };

    Ok(ColorCycle {
        colors,
        count: count as u8,
        freq_hz,
        mode,
    })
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

fn parse_trigger_block(
    lines: &[(usize, &str)],
    start_idx: usize,
) -> Result<(TriggerRule, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let body_head = header
        .strip_prefix("on ")
        .and_then(|s| s.strip_suffix('{'))
        .map(str::trim)
        .ok_or_else(|| DslError::Parse {
            line: header_line,
            message: "expected 'on enter(...) {', 'on exit(...) {', or 'on time(t) {'".to_owned(),
        })?;

    enum BlockHeader {
        Proximity(ProximityKind, TagFilter, f64),
        Timed(f64),
    }

    let parsed_head = if let Some(a) = strip_call(body_head, "enter") {
        let (filter_raw, radius_raw) = a.rsplit_once(',').ok_or_else(|| DslError::Parse {
            line: header_line,
            message: "proximity sensor expects '(<tag_filter>, <radius>)'".to_owned(),
        })?;
        let filter = parse_tag_filter(filter_raw.trim(), header_line)?;
        let radius = parse_f64(radius_raw.trim(), header_line)?;
        if !radius.is_finite() || radius <= 0.0 {
            return Err(DslError::Parse {
                line: header_line,
                message: "proximity sensor radius must be finite and > 0".to_owned(),
            });
        }
        BlockHeader::Proximity(ProximityKind::Enter, filter, radius)
    } else if let Some(a) = strip_call(body_head, "exit") {
        let (filter_raw, radius_raw) = a.rsplit_once(',').ok_or_else(|| DslError::Parse {
            line: header_line,
            message: "proximity sensor expects '(<tag_filter>, <radius>)'".to_owned(),
        })?;
        let filter = parse_tag_filter(filter_raw.trim(), header_line)?;
        let radius = parse_f64(radius_raw.trim(), header_line)?;
        if !radius.is_finite() || radius <= 0.0 {
            return Err(DslError::Parse {
                line: header_line,
                message: "proximity sensor radius must be finite and > 0".to_owned(),
            });
        }
        BlockHeader::Proximity(ProximityKind::Exit, filter, radius)
    } else if let Some(t_arg) = strip_call(body_head, "time") {
        let at_local_t = parse_f64(t_arg.trim(), header_line)?;
        if !at_local_t.is_finite() || at_local_t <= 0.0 {
            return Err(DslError::Parse {
                line: header_line,
                message: "on time(t) requires finite t > 0".to_owned(),
            });
        }
        BlockHeader::Timed(at_local_t)
    } else {
        return Err(DslError::Parse {
            line: header_line,
            message: format!(
                "unknown trigger block '{body_head}' (expected 'enter(...)', 'exit(...)', or 'time(t)')"
            ),
        });
    };

    let mut patch = TriggerPatch::default();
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
        if text == "restore_appearance" {
            patch.appearance = AppearancePatch::RestoreBase;
            continue;
        }
        if text == "kill" {
            patch.lifecycle = LifecycleAction::Kill;
            continue;
        }
        let (k, v) = text.split_once(':').ok_or_else(|| DslError::Parse {
            line: line_no,
            message: format!("expected 'key: value', 'restore_appearance', or 'kill' inside trigger block, got '{text}'"),
        })?;
        match k.trim() {
            "speed_scale" => {
                let scale = parse_f64(v.trim(), line_no)?;
                if !scale.is_finite() || scale < 0.0 {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: "speed_scale must be finite and >= 0".to_owned(),
                    });
                }
                patch.speed_scale = Some(scale);
            }
            "angular_scale" => {
                let scale = parse_f64(v.trim(), line_no)?;
                if !scale.is_finite() {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: "angular_scale must be finite".to_owned(),
                    });
                }
                patch.angular_scale = Some(scale);
            }
            "angular_velocity" => {
                let deg_per_sec = parse_f64(v.trim(), line_no)?;
                if !deg_per_sec.is_finite() {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: "angular_velocity must be finite".to_owned(),
                    });
                }
                patch.angular_velocity_rad = Some(deg_per_sec.to_radians());
            }
            "acceleration" => {
                let trimmed_v = v.trim().trim_start_matches('(').trim_end_matches(')');
                patch.acceleration = Some(parse_vec3(trimmed_v, line_no)?);
            }
            "color" => patch.appearance = AppearancePatch::SetColor(parse_rgba(v.trim(), line_no)?),
            "color_cycle" => {
                patch.appearance = AppearancePatch::SetCycle(parse_color_cycle(v.trim(), line_no)?)
            }
            "emissive" => patch.emissive = Some(parse_f32(v.trim(), line_no)?),
            other => {
                return Err(DslError::Parse {
                    line: line_no,
                    message: format!("unknown trigger patch field '{other}'"),
                });
            }
        }
    }

    if !closed {
        return Err(DslError::Parse {
            line: header_line,
            message: "unclosed trigger block".to_owned(),
        });
    }

    let rule = match parsed_head {
        BlockHeader::Proximity(kind, filter, radius) => TriggerRule::Proximity {
            kind,
            filter,
            radius,
            patch,
        },
        BlockHeader::Timed(at_local_t) => TriggerRule::TimedPatch { at_local_t, patch },
    };
    Ok((rule, idx))
}

fn parse_shot_burst_trigger(
    key: &str,
    value: &str,
    line_no: usize,
) -> Result<Option<(f64, String)>, DslError> {
    let event = key.trim_start_matches("on ").trim();
    let Some(time_arg) = strip_call(event, "time") else {
        return Ok(None);
    };
    let Some(emitter_arg) = strip_call(value, "burst") else {
        return Ok(None);
    };
    let t_burst = parse_f64(time_arg.trim(), line_no)?;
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

fn strip_call<'a>(expr: &'a str, name: &str) -> Option<&'a str> {
    let rest = expr.strip_prefix(name)?.trim_start();
    rest.strip_prefix('(')?.strip_suffix(')')
}

fn parse_shot_trigger(key: &str, value: &str, line_no: usize) -> Result<TriggerRule, DslError> {
    let event = key.trim_start_matches("on ").trim();
    if event == "wall_hit" {
        if value == "reflect" {
            return Ok(TriggerRule::WallReflect {
                restitution: 1.0,
                max_bounces: 3,
            });
        }
        if let Some(args) = strip_call(value, "reflect") {
            let mut restitution = 1.0_f64;
            let mut max_bounces = 3_u32;
            if !args.trim().is_empty() {
                let parts: Vec<&str> = args.split(',').map(str::trim).collect();
                for (i, part) in parts.iter().enumerate() {
                    if let Some((k, v)) = part.split_once(':') {
                        match k.trim() {
                            "restitution" => restitution = parse_f64(v.trim(), line_no)?,
                            "max_bounces" => max_bounces = parse_u32(v.trim(), line_no)?,
                            other => {
                                return Err(DslError::Parse {
                                    line: line_no,
                                    message: format!("unknown reflect parameter '{other}'"),
                                });
                            }
                        }
                    } else if i == 0 {
                        restitution = parse_f64(part, line_no)?;
                    } else if i == 1 {
                        max_bounces = parse_u32(part, line_no)?;
                    } else {
                        return Err(DslError::Parse {
                            line: line_no,
                            message: "reflect expects at most 2 arguments (restitution, max_bounces)".to_owned(),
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
            return Ok(TriggerRule::WallReflect {
                restitution,
                max_bounces,
            });
        }
        return Err(DslError::Parse {
            line: line_no,
            message: format!("unknown wall_hit action '{value}' (expected 'reflect(...)')"),
        });
    }

    if let Some(time_arg) = strip_call(event, "time") {
        let at_local_t = parse_f64(time_arg.trim(), line_no)?;
        if !at_local_t.is_finite() || at_local_t <= 0.0 {
            return Err(DslError::Parse {
                line: line_no,
                message: "on time(t) requires finite t > 0".to_owned(),
            });
        }
        if let Some(args) = strip_call(value, "homing") {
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
            let speed = parse_f64(speed_raw, line_no)?;
            if target_tag.is_empty() || !speed.is_finite() || speed <= 0.0 {
                return Err(DslError::Parse {
                    line: line_no,
                    message: "homing requires non-empty target tag and speed > 0".to_owned(),
                });
            }
            return Ok(TriggerRule::Homing {
                at_local_t,
                target_tag,
                speed,
            });
        }
        return Err(DslError::Parse {
            line: line_no,
            message: format!("unknown timed trigger action '{value}' (expected 'homing(tag, speed)')"),
        });
    }

    Err(DslError::Parse {
        line: line_no,
        message: format!("unknown trigger event '{event}' (expected 'wall_hit' or 'time(t)')"),
    })
}

fn parse_emitter_block(
    lines: &[(usize, &str)],
    start_idx: usize,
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
            let (emission, next_idx) = parse_repeat_block(lines, idx)?;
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

fn parse_spell_block(
    lines: &[(usize, &str)],
    start_idx: usize,
) -> Result<(SpellDecl, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let name = parse_named_block_header(header, "spell", header_line)?.to_string();

    let mut duration = 10.0;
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
            let (phase, next_idx) = parse_phase_block(lines, idx)?;
            phases.push(phase);
            idx = next_idx;
        } else if let Some((k, v)) = text.split_once(':') {
            match k.trim() {
                "duration" => {
                    duration = parse_f64(v.trim(), line_no)?;
                    idx += 1;
                }
                other => {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: format!("unknown spell field '{other}'"),
                    });
                }
            }
        } else {
            return Err(DslError::Parse {
                line: line_no,
                message: format!("unexpected statement inside spell '{name}': '{text}'"),
            });
        }
    }

    if !closed {
        return Err(DslError::Parse {
            line: header_line,
            message: format!("unclosed spell block '{name}'"),
        });
    }

    Ok((
        SpellDecl {
            name,
            line: header_line,
            duration,
            phases,
        },
        idx,
    ))
}

fn parse_phase_block(
    lines: &[(usize, &str)],
    start_idx: usize,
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
            emits.push(parse_phase_emit(rest.trim(), line_no)?);
        } else {
            return Err(DslError::Parse {
                line: line_no,
                message: format!("expected 'emit <emitter>(...)' inside phase '{name}', found '{text}'"),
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

fn parse_phase_emit(text: &str, line: usize) -> Result<PhaseEmitDecl, DslError> {
    let mut t_start = 0.0;
    let mut repeat_count = 1u32;
    let mut every = 0.0;
    let mut phase_step_deg = 0.0;

    let emitter = if let Some((name, rest)) = text.split_once('(') {
        let args = rest.strip_suffix(')').ok_or_else(|| DslError::Parse {
            line,
            message: format!("missing closing ')' in phase emit '{text}'"),
        })?;
        if !args.trim().is_empty() {
            for arg in split_top_level(args, ',') {
                let (k, v) = arg.split_once(':').ok_or_else(|| DslError::Parse {
                    line,
                    message: format!("expected 'key: value' in emit args, found '{arg}'"),
                })?;
                match k.trim() {
                    "at" => t_start = parse_f64(v.trim(), line)?,
                    "repeat" => repeat_count = parse_u32(v.trim(), line)?,
                    "every" => every = parse_f64(v.trim(), line)?,
                    "phase_step" => phase_step_deg = parse_f64(v.trim(), line)?,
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
        phase_step_deg,
    })
}

fn parse_repeat_block(
    lines: &[(usize, &str)],
    start_idx: usize,
) -> Result<(EmissionDecl, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let rest = header
        .strip_prefix("repeat ")
        .and_then(|s| s.strip_suffix('{'))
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
    let count = parse_u32(count_str.trim(), header_line)?;
    let (pattern, t_birth, collision_group, collision_mask) =
        parse_pattern_call(pattern_part.trim(), header_line)?;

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
                message: format!(
                    "expected 'alt(...)' or 'emit(...)' inside repeat block, found '{text}'"
                ),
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

fn parse_pattern_call(
    text: &str,
    line: usize,
) -> Result<(SpawnPattern, f64, u32, u32), DslError> {
    let (kind, rest) = text.split_once('(').ok_or_else(|| DslError::Parse {
        line,
        message: format!("expected pattern call '<point|ring|fan|spiral>(...)', found '{text}'"),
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
                "t_birth" => t_birth = parse_f64(val, line)?,
                "group" => collision_group = parse_u32(val, line)?,
                "mask" => collision_mask = parse_u32(val, line)?,
                _ => pairs.push((key, val)),
            }
        }
    }

    let pattern = match kind.trim() {
        "point" => {
            let mut x = 0.0;
            let mut y = 0.0;
            let mut z = 0.0;
            let mut yaw_deg = 0.0;
            let mut pitch_deg = 0.0;
            for (k, v) in pairs {
                match k {
                    "x" => x = parse_f64(v, line)?,
                    "y" => y = parse_f64(v, line)?,
                    "z" => z = parse_f64(v, line)?,
                    "yaw" => yaw_deg = parse_f64(v, line)?,
                    "pitch" => pitch_deg = parse_f64(v, line)?,
                    other => {
                        return Err(DslError::Parse {
                            line,
                            message: format!("unknown point argument '{other}'"),
                        });
                    }
                }
            }
            SpawnPattern::Point {
                origin: Vec3::new(x, y, z),
                yaw_deg,
                pitch_deg,
            }
        }
        "ring" => {
            let mut radius = 0.0;
            let mut phase_deg = 0.0;
            let mut tilt_deg = 0.0;
            for (k, v) in pairs {
                match k {
                    "radius" => radius = parse_f64(v, line)?,
                    "phase" => phase_deg = parse_f64(v, line)?,
                    "tilt" => tilt_deg = parse_f64(v, line)?,
                    other => {
                        return Err(DslError::Parse {
                            line,
                            message: format!("unknown ring argument '{other}'"),
                        });
                    }
                }
            }
            SpawnPattern::Ring {
                radius,
                phase_deg,
                tilt_deg,
            }
        }
        "fan" => {
            let mut spread_deg = 90.0;
            let mut radius = 0.0;
            let mut phase_deg = 0.0;
            let mut pitch_deg = 0.0;
            for (k, v) in pairs {
                match k {
                    "spread" => spread_deg = parse_f64(v, line)?,
                    "radius" => radius = parse_f64(v, line)?,
                    "phase" => phase_deg = parse_f64(v, line)?,
                    "pitch" => pitch_deg = parse_f64(v, line)?,
                    other => {
                        return Err(DslError::Parse {
                            line,
                            message: format!("unknown fan argument '{other}'"),
                        });
                    }
                }
            }
            SpawnPattern::Fan {
                spread_deg,
                radius,
                phase_deg,
                pitch_deg,
            }
        }
        "sphere" => {
            let mut radius = 0.0;
            let mut phase_deg = 0.0;
            for (k, v) in pairs {
                match k {
                    "radius" => radius = parse_f64(v, line)?,
                    "phase" => phase_deg = parse_f64(v, line)?,
                    other => {
                        return Err(DslError::Parse {
                            line,
                            message: format!("unknown sphere argument '{other}'"),
                        });
                    }
                }
            }
            SpawnPattern::Sphere { radius, phase_deg }
        }
        "spiral" => {
            let mut turns = 1.0;
            let mut radius_start = 0.0;
            let mut radius_end = 1.0;
            let mut dt = 0.05;
            let mut phase_deg = 0.0;
            for (k, v) in pairs {
                match k {
                    "turns" => turns = parse_f64(v, line)?,
                    "radius_start" => radius_start = parse_f64(v, line)?,
                    "radius_end" => radius_end = parse_f64(v, line)?,
                    "dt" => dt = parse_f64(v, line)?,
                    "phase" => phase_deg = parse_f64(v, line)?,
                    other => {
                        return Err(DslError::Parse {
                            line,
                            message: format!("unknown spiral argument '{other}'"),
                        });
                    }
                }
            }
            SpawnPattern::Spiral {
                turns,
                radius_start,
                radius_end,
                dt,
                phase_deg,
            }
        }
        other => {
            return Err(DslError::Parse {
                line,
                message: format!(
                    "unknown spawn pattern '{other}' (expected point, ring, fan, spiral, or sphere)"
                ),
            });
        }
    };

    Ok((pattern, t_birth, collision_group, collision_mask))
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
            parse_f64(parts[4].trim(), line)?
        } else {
            0.0
        };
        return Ok(TrajectoryExpr::CircularArc {
            center: parse_vec3(parts[0], line)?,
            radius: parse_f64(parts[1].trim(), line)?,
            initial_angle_deg: parse_f64(parts[2].trim(), line)?,
            angular_velocity_deg: parse_f64(parts[3].trim(), line)?,
            axial_velocity,
        });
    }
    if let Some(inner) = text.strip_prefix("spline(").and_then(|s| s.strip_suffix(')')) {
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
                    message: format!("expected parenthesized spline waypoint '(x, y, z)', found '{trimmed}'"),
                })?;
            waypoints.push(parse_vec3(coords, line)?);
        }
        let duration = parse_f64(parts[1].trim(), line)?;
        return Ok(TrajectoryExpr::Spline {
            waypoints,
            duration,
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
