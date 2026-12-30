//! Parser for `.dmk` v0.2 pure static `shot` declarations, `cycle(...)`, and `envelope(...)`.

use kiseki_ir::{
    AttachMode, ColorCycle, ColorCycleMode, HitPolicy, LifecycleEnvelope, ScaleSpec, WallPolicy,
};

use crate::ast::{SdfExpr, ShotDecl, TrajectoryExpr};
use crate::error::DslError;
use crate::parser::const_expr::{ConstEnv, ConstVal};
use crate::parser::expr::{parse_sdf_expr, parse_trajectory_expr};
use crate::parser::{
    EvalEnv, ParamDef, bind_template_args, parse_color_or_cycle, parse_f32, parse_f64,
    parse_local_let_decl, parse_param_list, resolve_shot_expr, split_top_level, strip_call,
};

/// Parameterized `shot name(p1, p2 = default) [: base] { ... }` template stored for compile-time expansion.
#[derive(Clone, Debug)]
pub(crate) struct ShotTemplate {
    pub(crate) name: String,
    pub(crate) params: Vec<ParamDef>,
    pub(crate) body_lines: Vec<(usize, String)>,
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
                let body_lines = lines[start_idx..idx]
                    .iter()
                    .map(|(ln, s)| (*ln, (*s).to_owned()))
                    .collect();
                return Ok(Some((
                    ShotTemplate {
                        name,
                        params,
                        body_lines,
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
    let line_refs: Vec<(usize, &str)> = tmpl
        .body_lines
        .iter()
        .map(|(ln, s)| (*ln, s.as_str()))
        .collect();
    let (decl, _) = parse_shot_block(
        &line_refs,
        0,
        Some(synthetic_name.clone()),
        &local_consts,
        env,
    )?;
    env.shots.push(decl);
    Ok(synthetic_name)
}

struct ShotFieldState {
    trajectory: Option<TrajectoryExpr>,
    sdf: Option<SdfExpr>,
    bounding_radius: Option<f64>,
    lifetime: f64,
    color_rgba: [f32; 4],
    emissive: f32,
    asset_symbol: Option<String>,
    attach_mode: AttachMode,
    explicit_attach: bool,
    anchor_symbol: Option<String>,
    color_cycle: Option<ColorCycle>,
    envelope: Option<LifecycleEnvelope>,
    hit_policy: HitPolicy,
    wall_policy: WallPolicy,
    scale: ScaleSpec,
    spin_rad: f32,
    allow_anchor_override: bool,
}

impl ShotFieldState {
    fn from_inherited(inherited: Option<&ShotDecl>) -> Self {
        Self {
            trajectory: inherited.map(|b| b.trajectory.clone()),
            sdf: inherited.map(|b| b.sdf.clone()),
            bounding_radius: inherited.and_then(|b| b.bounding_radius),
            lifetime: inherited.map_or(5.0, |b| b.lifetime),
            color_rgba: inherited.map_or([1.0, 1.0, 1.0, 1.0], |b| b.color_rgba),
            emissive: inherited.map_or(1.0, |b| b.emissive),
            asset_symbol: inherited.and_then(|b| b.asset_symbol.clone()),
            attach_mode: inherited.map_or(AttachMode::Default, |b| b.attach_mode),
            explicit_attach: false,
            anchor_symbol: inherited.and_then(|b| b.anchor_symbol.clone()),
            color_cycle: inherited.and_then(|b| b.color_cycle),
            envelope: inherited.and_then(|b| b.envelope),
            hit_policy: inherited.map_or(HitPolicy::Despawn, |b| b.hit_policy),
            wall_policy: inherited.map_or(WallPolicy::Pass, |b| b.wall_policy),
            scale: inherited.map_or(ScaleSpec::IDENTITY, |b| b.scale),
            spin_rad: inherited.map_or(0.0, |b| b.spin_rad),
            allow_anchor_override: inherited.is_some(),
        }
    }

    fn apply_field(
        &mut self,
        shot_name: &str,
        key: &str,
        value: &str,
        line_no: usize,
        consts: &ConstEnv,
    ) -> Result<(), DslError> {
        match key {
            "trajectory" => self.trajectory = Some(parse_trajectory_expr(value, line_no, consts)?),
            "sdf" => self.sdf = Some(parse_sdf_expr(value, line_no, consts)?),
            "radius" => self.bounding_radius = Some(parse_f64(value, line_no, consts)?),
            "lifetime" => {
                let (lt, env_opt) = parse_lifetime_or_envelope(value, line_no, consts)?;
                self.lifetime = lt;
                self.envelope = env_opt;
            }
            "color" => {
                let (rgba, cycle_opt) = parse_color_or_cycle(value, line_no, consts)?;
                self.color_rgba = rgba;
                self.color_cycle = cycle_opt;
            }
            "hit" => self.hit_policy = parse_hit_policy(value, line_no)?,
            "wall" => self.wall_policy = parse_wall_policy(value, line_no)?,
            "scale" => {
                let s = parse_f32(value, line_no, consts)?;
                if !s.is_finite() || s <= 0.0 {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: "shot 'scale' must be finite and > 0".to_owned(),
                    });
                }
                self.scale.base = s;
            }
            "scale_rate" => {
                let r = parse_f32(value, line_no, consts)?;
                if !r.is_finite() {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: "shot 'scale_rate' must be finite".to_owned(),
                    });
                }
                self.scale.rate = r;
            }
            "spin" => {
                let deg = parse_f32(value, line_no, consts)?;
                if !deg.is_finite() {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: "shot 'spin' must be finite (degrees/sec)".to_owned(),
                    });
                }
                self.spin_rad = deg.to_radians();
            }
            "emissive" => self.emissive = parse_f32(value, line_no, consts)?,
            "asset" => self.asset_symbol = Some(parse_symbol(value, "asset", line_no, consts)?),
            "attach" => {
                let parsed = parse_attach_mode(value, line_no)?;
                if parsed == AttachMode::World && self.anchor_symbol.is_some() {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: "cannot combine 'attach: world' with an explicit anchor/spawn_origin symbol".to_owned(),
                    });
                }
                self.attach_mode = parsed;
                self.explicit_attach = true;
            }
            "anchor" | "spawn_origin" => {
                let sym = parse_symbol(value, key, line_no, consts)?;
                if self.anchor_symbol.is_some() && !self.allow_anchor_override {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: format!(
                            "shot '{shot_name}' already specifies an anchor or spawn_origin"
                        ),
                    });
                }
                let implied = if key == "anchor" {
                    AttachMode::Follow
                } else {
                    AttachMode::Spawn
                };
                if self.explicit_attach && self.attach_mode != implied {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: format!(
                            "'{key}: {value}' conflicts with explicit 'attach:' mode"
                        ),
                    });
                }
                self.attach_mode = implied;
                self.anchor_symbol = Some(sym);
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
        Ok(())
    }

    fn into_shot_decl(
        self,
        name: String,
        line: usize,
        triggers: Vec<kiseki_ir::TriggerRule>,
        spell_triggers: Vec<crate::ast::SpellTrigger>,
        bursts: Vec<(f64, String)>,
    ) -> Result<ShotDecl, DslError> {
        let trajectory = self.trajectory.ok_or_else(|| DslError::MissingField {
            shot: name.clone(),
            field: "trajectory",
        })?;
        let sdf = self.sdf.ok_or_else(|| DslError::MissingField {
            shot: name.clone(),
            field: "sdf",
        })?;
        Ok(ShotDecl {
            name,
            line,
            trajectory,
            sdf,
            bounding_radius: self.bounding_radius,
            lifetime: self.lifetime,
            color_rgba: self.color_rgba,
            emissive: self.emissive,
            asset_symbol: self.asset_symbol,
            attach_mode: self.attach_mode,
            anchor_symbol: self.anchor_symbol,
            triggers,
            spell_triggers,
            color_cycle: self.color_cycle,
            envelope: self.envelope,
            hit_policy: self.hit_policy,
            wall_policy: self.wall_policy,
            scale: self.scale,
            spin_rad: self.spin_rad,
            bursts,
        })
    }
}

/// Applies inline field overrides (`base_shot { color: ..., scale: ... }`) to a resolved shot,
/// returning a deduplicated synthetic shot identifier.
pub(crate) fn apply_inline_shot_override(
    base_expr: &str,
    fields_inner: &str,
    line_no: usize,
    consts: &ConstEnv,
    env: &mut EvalEnv<'_>,
) -> Result<String, DslError> {
    let base_name = resolve_shot_expr(base_expr, line_no, consts, env)?;
    let base_shot = env
        .shots
        .iter()
        .find(|s| s.name == base_name)
        .cloned()
        .ok_or_else(|| DslError::UnknownShot {
            name: base_name.clone(),
            line: line_no,
        })?;

    let mut state = ShotFieldState::from_inherited(Some(&base_shot));
    let mut applied_any = false;
    for raw_entry in split_top_level(fields_inner, ',') {
        for sub_entry in raw_entry.split('\n') {
            let trimmed = sub_entry.trim();
            if trimmed.is_empty() {
                continue;
            }
            let (key, value) = trimmed.split_once(':').ok_or_else(|| DslError::Parse {
                line: line_no,
                message: format!(
                    "expected 'field: value' inside inline shot override, found '{trimmed}'"
                ),
            })?;
            state.apply_field(&base_shot.name, key.trim(), value.trim(), line_no, consts)?;
            applied_any = true;
        }
    }
    if !applied_any {
        return Ok(base_shot.name);
    }

    let logical_base = base_shot
        .name
        .strip_prefix("__inst_")
        .and_then(|s| s.rsplit_once('_').map(|(p, _)| p))
        .unwrap_or(&base_shot.name);
    let synthetic_name = format!("__inst_{logical_base}_{}", env.shots.len());
    let candidate = state.into_shot_decl(
        synthetic_name.clone(),
        line_no,
        base_shot.triggers,
        base_shot.spell_triggers,
        base_shot.bursts,
    )?;

    // Deduplicate against existing shots with identical physical/visual properties.
    if let Some(existing) = env.shots.iter().find(|s| {
        s.trajectory == candidate.trajectory
            && s.sdf == candidate.sdf
            && s.bounding_radius == candidate.bounding_radius
            && s.lifetime == candidate.lifetime
            && s.color_rgba == candidate.color_rgba
            && s.emissive == candidate.emissive
            && s.asset_symbol == candidate.asset_symbol
            && s.attach_mode == candidate.attach_mode
            && s.anchor_symbol == candidate.anchor_symbol
            && s.triggers == candidate.triggers
            && s.spell_triggers == candidate.spell_triggers
            && s.color_cycle == candidate.color_cycle
            && s.envelope == candidate.envelope
            && s.hit_policy == candidate.hit_policy
            && s.wall_policy == candidate.wall_policy
            && s.scale == candidate.scale
            && s.spin_rad == candidate.spin_rad
            && s.bursts == candidate.bursts
    }) {
        return Ok(existing.name.clone());
    }

    env.shots.push(candidate);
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
    let mut state = ShotFieldState::from_inherited(inherited_owned.as_ref());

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
        state.apply_field(&name, key.trim(), value.trim(), line_no, &local_consts)?;
    }

    if !closed {
        return Err(DslError::Parse {
            line: header_line,
            message: format!("unclosed shot block '{name}'"),
        });
    }

    let decl = state.into_shot_decl(name, header_line, Vec::new(), Vec::new(), Vec::new())?;
    Ok((decl, idx))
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

fn parse_symbol(
    value: &str,
    field: &str,
    line_no: usize,
    consts: &ConstEnv,
) -> Result<String, DslError> {
    let resolved = match consts.get(value) {
        Some(ConstVal::Symbol(sym)) => sym.as_str(),
        _ => value,
    };
    if resolved.is_empty()
        || !resolved
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(DslError::Parse {
            line: line_no,
            message: format!("invalid {field} symbol '{resolved}'"),
        });
    }
    Ok(resolved.to_owned())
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

fn parse_wall_policy(value: &str, line_no: usize) -> Result<WallPolicy, DslError> {
    match value {
        "pass" => Ok(WallPolicy::Pass),
        "despawn" => Ok(WallPolicy::Despawn),
        _ => Err(DslError::Parse {
            line: line_no,
            message: format!("unknown wall policy '{value}' (expected 'pass' or 'despawn')"),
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
    let palette_items = crate::parser::const_expr::eval_const_list_expr(args[0], consts, line_no)?;
    let mut colors = [[1.0_f32; 4]; 4];
    let mut count = 0usize;
    for item in palette_items {
        let rgba = match item {
            ConstVal::Color(c) => c,
            _ => {
                return Err(DslError::Parse {
                    line: line_no,
                    message: "cycle(...) palette list must contain only colors".to_owned(),
                });
            }
        };
        if count >= 4 {
            return Err(DslError::Parse {
                line: line_no,
                message: "cycle(...) supports at most 4 color stops".to_owned(),
            });
        }
        colors[count] = rgba;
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
    for (k, v) in crate::parser::bind_call_args(&args[1..], &["freq", "mode"], "cycle", line_no)? {
        match k {
            "freq" => freq_hz = Some(parse_f32(v, line_no, consts)?),
            "mode" => {
                mode = match v {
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
    for (k, v) in crate::parser::bind_call_args(
        &parts,
        &["duration", "telegraph", "expand", "collapse"],
        "envelope",
        line_no,
    )? {
        let secs = parse_f64(v, line_no, consts)?;
        if !secs.is_finite() || secs < 0.0 {
            return Err(DslError::Parse {
                line: line_no,
                message: format!("envelope '{k}' duration must be finite and >= 0"),
            });
        }
        match k {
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
