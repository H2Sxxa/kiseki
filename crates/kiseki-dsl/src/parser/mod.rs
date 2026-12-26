//! Line-structured parser for `.dmk` patterns, emitters, shots, multi-pattern emissions,
//! analytical curves, splines, and SDF expressions.

mod const_expr;
mod expr;
mod pattern;
mod shot;

use std::collections::HashMap;

use kiseki_ir::{BindingKind, Vec3};

use crate::ast::{BindingDecl, DmkModule, ShotDecl};
use crate::error::DslError;
use crate::parser::const_expr::{ConstEnv, ConstVal, eval_f64_expr};
use crate::parser::pattern::{parse_emitter_block, parse_pattern_block, parse_repeat_block};
use crate::parser::shot::{
    ShotTemplate, instantiate_shot_call, parse_shot_block, try_parse_shot_template,
};

/// Mutable environment passed to repeat/shot parsers for compile-time parameterized shot instantiation.
pub(crate) struct ShotEnv<'a> {
    pub(crate) lines: &'a [(usize, &'a str)],
    pub(crate) shots: &'a mut Vec<ShotDecl>,
    pub(crate) templates: &'a HashMap<String, ShotTemplate>,
}

/// Parses a `.dmk` source string into a [`DmkModule`] AST.
pub fn parse_dmk(source: &str) -> Result<DmkModule, DslError> {
    parse_dmk_with_params(source, &HashMap::new())
}

/// Parses a `.dmk` source string into a [`DmkModule`] AST with optional runtime overrides
/// for `import param` / `import parameter` symbols.
pub fn parse_dmk_with_params(
    source: &str,
    param_overrides: &HashMap<String, f64>,
) -> Result<DmkModule, DslError> {
    let logical = collect_logical_lines(source);
    let lines: Vec<(usize, &str)> = logical.iter().map(|(ln, s)| (*ln, s.as_str())).collect();

    let mut idx = 0;
    let mut consts = ConstEnv::new();
    let mut bindings = Vec::new();
    let mut required_tags = Vec::new();
    let mut shots = Vec::new();
    let mut shot_templates: HashMap<String, ShotTemplate> = HashMap::new();
    let mut emitters = Vec::new();
    let mut patterns = Vec::new();
    let mut emissions = Vec::new();

    while idx < lines.len() {
        let (line_no, text) = lines[idx];
        if text.is_empty() {
            idx += 1;
            continue;
        }
        if let Some(rest) = text.strip_prefix("let ") {
            parse_let_decl(rest.trim(), line_no, &mut consts)?;
            idx += 1;
        } else if text.starts_with("import ") {
            let (parsed_bindings, parsed_tags, next_idx) = parse_import_decl(&lines, idx, &consts)?;
            for b in &parsed_bindings {
                if b.kind == BindingKind::Parameter {
                    let resolved = param_overrides
                        .get(&b.symbol)
                        .copied()
                        .or(b.default_value);
                    if let Some(val) = resolved {
                        consts.insert(b.symbol.clone(), ConstVal::Scalar(val));
                    }
                }
            }
            bindings.extend(parsed_bindings);
            required_tags.extend(parsed_tags);
            idx = next_idx;
        } else if text.starts_with("shot ") {
            if let Some((tmpl, next_idx)) = try_parse_shot_template(&lines, idx)? {
                if shot_templates.contains_key(&tmpl.name) {
                    return Err(DslError::DuplicateShot {
                        name: tmpl.name,
                        line: line_no,
                    });
                }
                shot_templates.insert(tmpl.name.clone(), tmpl);
                idx = next_idx;
            } else {
                let mut shot_env = ShotEnv {
                    lines: &lines,
                    shots: &mut shots,
                    templates: &shot_templates,
                };
                let (parsed, next_idx) =
                    parse_shot_block(&lines, idx, None, &consts, &mut shot_env)?;
                shots.push(parsed);
                idx = next_idx;
            }
        } else if text.starts_with("emitter ") {
            let mut shot_env = ShotEnv {
                lines: &lines,
                shots: &mut shots,
                templates: &shot_templates,
            };
            let (parsed, next_idx) = parse_emitter_block(&lines, idx, &consts, &mut shot_env)?;
            emitters.push(parsed);
            idx = next_idx;
        } else if text.starts_with("pattern ") {
            let mut shot_env = ShotEnv {
                lines: &lines,
                shots: &mut shots,
                templates: &shot_templates,
            };
            let (parsed, next_idx) = parse_pattern_block(&lines, idx, &consts, &mut shot_env)?;
            patterns.push(parsed);
            idx = next_idx;
        } else if text.starts_with("repeat ") {
            let mut shot_env = ShotEnv {
                lines: &lines,
                shots: &mut shots,
                templates: &shot_templates,
            };
            let (parsed, next_idx) = parse_repeat_block(&lines, idx, &consts, &mut shot_env)?;
            emissions.push(parsed);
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
        patterns,
        emissions,
    })
}

pub(crate) fn resolve_shot_ref(
    expr: &str,
    line_no: usize,
    consts: &ConstEnv,
    shot_env: &mut ShotEnv<'_>,
) -> Result<String, DslError> {
    let trimmed = expr.trim();
    if trimmed.contains('(') && trimmed.ends_with(')') {
        instantiate_shot_call(trimmed, line_no, consts, shot_env)
    } else {
        Ok(trimmed.to_owned())
    }
}

pub(crate) fn parse_local_let_decl(
    rest: &str,
    line_no: usize,
    consts: &mut ConstEnv,
) -> Result<(), DslError> {
    let (name_raw, expr_raw) = rest.split_once('=').ok_or_else(|| DslError::Parse {
        line: line_no,
        message: format!("expected 'let <name> = <expr>', found 'let {rest}'"),
    })?;
    let name = name_raw.trim();
    if name.is_empty()
        || !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(DslError::Parse {
            line: line_no,
            message: format!("invalid local constant identifier '{name}'"),
        });
    }
    let val = eval_const_val(expr_raw.trim(), consts, line_no)?;
    consts.insert(name.to_owned(), val);
    Ok(())
}

fn parse_let_decl(rest: &str, line_no: usize, consts: &mut ConstEnv) -> Result<(), DslError> {
    let (name_raw, expr_raw) = rest.split_once('=').ok_or_else(|| DslError::Parse {
        line: line_no,
        message: format!("expected 'let <name> = <expr>', found 'let {rest}'"),
    })?;
    let name = name_raw.trim();
    if name.is_empty()
        || !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(DslError::Parse {
            line: line_no,
            message: format!("invalid constant identifier '{name}'"),
        });
    }
    if consts.contains_key(name) {
        return Err(DslError::Parse {
            line: line_no,
            message: format!("duplicate constant '{name}'"),
        });
    }
    let val = eval_const_val(expr_raw.trim(), consts, line_no)?;
    consts.insert(name.to_owned(), val);
    Ok(())
}

pub(crate) fn eval_const_val(
    expr: &str,
    consts: &ConstEnv,
    line_no: usize,
) -> Result<ConstVal, DslError> {
    let trimmed = expr.trim();
    if let Some(&existing) = consts.get(trimmed) {
        return Ok(existing);
    }
    if trimmed.starts_with("rgb(")
        || trimmed.starts_with("rgba(")
        || trimmed.starts_with("hsv(")
        || trimmed.starts_with("hsva(")
        || trimmed.starts_with("hex(")
    {
        return Ok(ConstVal::Color(parse_color(trimmed, line_no, consts)?));
    }
    if let Some(inner) = trimmed.strip_prefix('(').and_then(|s| s.strip_suffix(')'))
        && split_top_level(inner, ',').len() == 3
    {
        return Ok(ConstVal::Vec3(parse_vec3(trimmed, line_no, consts)?));
    }
    Ok(ConstVal::Scalar(eval_f64_expr(trimmed, consts, line_no)?))
}

fn parse_binding_kind(kind_str: &str, line_no: usize) -> Result<BindingKind, DslError> {
    match kind_str {
        "anchor" => Ok(BindingKind::Anchor),
        "asset" => Ok(BindingKind::Asset),
        "material" => Ok(BindingKind::Material),
        "param" | "parameter" => Ok(BindingKind::Parameter),
        other => Err(DslError::Parse {
            line: line_no,
            message: format!("unknown binding kind '{other}'"),
        }),
    }
}

fn parse_import_decl(
    lines: &[(usize, &str)],
    start_idx: usize,
    consts: &ConstEnv,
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
    let (entries, next_idx) = collect_import_entries(lines, start_idx, header_line, kind_str, tail, after_kind)?;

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

    let kind = parse_binding_kind(kind_str, header_line).map_err(|_| DslError::Parse {
        line: header_line,
        message: format!(
            "unknown import kind '{kind_str}' (expected asset, material, parameter, anchor, or tag)"
        ),
    })?;
    let mut bindings = Vec::with_capacity(entries.len());
    for (ln, entry) in entries {
        let (lhs, rhs_default) = match entry.split_once('=') {
            Some((l, r)) => (l.trim(), Some(parse_f64(r.trim(), ln, consts)?)),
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

fn collect_import_entries(
    lines: &[(usize, &str)],
    start_idx: usize,
    header_line: usize,
    kind_str: &str,
    tail: &str,
    after_kind: &str,
) -> Result<(Vec<(usize, String)>, usize), DslError> {
    let mut entries = Vec::new();
    let mut next_idx = start_idx + 1;

    let Some(after_brace) = after_kind.strip_prefix('{') else {
        let single = tail.trim();
        if single.is_empty() {
            return Err(DslError::Parse {
                line: header_line,
                message: format!("missing symbol after 'import {kind_str}'"),
            });
        }
        entries.push((header_line, single.to_string()));
        return Ok((entries, next_idx));
    };

    if let Some(inner) = after_brace.strip_suffix('}') {
        push_csv_items(inner, header_line, &mut entries);
        return Ok((entries, next_idx));
    }

    push_csv_items(after_brace.trim(), header_line, &mut entries);
    let mut closed = false;
    while next_idx < lines.len() {
        let (ln, text) = lines[next_idx];
        next_idx += 1;
        if text.is_empty() {
            continue;
        }
        if let Some(before) = text.strip_suffix('}') {
            push_csv_items(before, ln, &mut entries);
            closed = true;
            break;
        }
        push_csv_items(text, ln, &mut entries);
    }
    if !closed {
        return Err(DslError::Parse {
            line: header_line,
            message: "unclosed 'import { ... }' block".to_string(),
        });
    }
    Ok((entries, next_idx))
}

fn push_csv_items(slice: &str, line_no: usize, out: &mut Vec<(usize, String)>) {
    for item in slice.split(',') {
        let t = item.trim();
        if !t.is_empty() {
            out.push((line_no, t.to_string()));
        }
    }
}

pub(crate) fn strip_comment(line: &str) -> &str {
    match line.find("//") {
        Some(pos) => &line[..pos],
        None => line,
    }
}

/// Merges physical lines into logical statements whenever `(...)` or `[...]` spans multiple lines.
fn collect_logical_lines(source: &str) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = Vec::new();
    let mut buf = String::new();
    let mut start_line = 0usize;
    let mut paren_depth: usize = 0;
    let mut bracket_depth: usize = 0;

    for (idx, raw) in source.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = strip_comment(raw).trim();
        if trimmed.is_empty() {
            if paren_depth == 0 && bracket_depth == 0 && !buf.is_empty() {
                push_logical_statement(&mut out, start_line, std::mem::take(&mut buf));
            }
            continue;
        }
        if buf.is_empty() {
            start_line = line_no;
            buf.push_str(trimmed);
        } else {
            buf.push(' ');
            buf.push_str(trimmed);
        }
        for ch in trimmed.chars() {
            match ch {
                '(' => paren_depth += 1,
                ')' => paren_depth = paren_depth.saturating_sub(1),
                '[' => bracket_depth += 1,
                ']' => bracket_depth = bracket_depth.saturating_sub(1),
                _ => {}
            }
        }
        if paren_depth == 0 && bracket_depth == 0 {
            push_logical_statement(&mut out, start_line, std::mem::take(&mut buf));
        }
    }
    if !buf.is_empty() {
        push_logical_statement(&mut out, start_line, buf);
    }
    out
}

/// Splits single-line `{ ... }` blocks (e.g. `shot a : b { color: rgb(...) }` or
/// `on enter(player, 2.5) { speed_scale: 0.2 }`) into standard multi-line logical statements,
/// leaving single-line `import <kind> { ... }` intact.
fn push_logical_statement(out: &mut Vec<(usize, String)>, line_no: usize, stmt: String) {
    if !stmt.starts_with("import ") && stmt.ends_with('}') {
        let mut in_quotes = false;
        let mut open_idx = None;
        for (i, ch) in stmt.char_indices() {
            match ch {
                '"' => in_quotes = !in_quotes,
                '{' if !in_quotes => {
                    open_idx = Some(i);
                    break;
                }
                _ => {}
            }
        }
        if let Some(open) = open_idx {
            let head = stmt[..=open].trim();
            let inner = stmt[open + 1..stmt.len() - 1].trim();
            if !head.is_empty() {
                out.push((line_no, head.to_owned()));
                if !inner.is_empty() {
                    out.push((line_no, inner.to_owned()));
                }
                out.push((line_no, "}".to_owned()));
                return;
            }
        }
    }
    out.push((line_no, stmt));
}

pub(crate) fn parse_named_block_header<'a>(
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

pub(crate) fn strip_call<'a>(expr: &'a str, name: &str) -> Option<&'a str> {
    let rest = expr.strip_prefix(name)?.trim_start();
    rest.strip_prefix('(')?.strip_suffix(')')
}

/// Splits `input` by `delim` only at parenthesis/bracket depth 0.
pub(crate) fn split_top_level(input: &str, delim: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in input.char_indices() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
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

/// Parses a 3D vector `(x, y, z)` (outer parentheses optional) or a `let` vector constant.
pub(crate) fn parse_vec3(
    text: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<Vec3, DslError> {
    let trimmed = text.trim();
    if let Some(&val) = consts.get(trimmed) {
        return match val {
            ConstVal::Vec3(v) => Ok(v),
            _ => Err(DslError::Parse {
                line,
                message: format!("constant '{trimmed}' is not a 3D vector"),
            }),
        };
    }
    let inner = trimmed
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .unwrap_or(trimmed);
    let coords = split_top_level(inner, ',');
    if coords.len() != 3 {
        return Err(DslError::Parse {
            line,
            message: format!("expected 3 vector components '(x, y, z)', found '{text}'"),
        });
    }
    Ok(Vec3::new(
        parse_f64(coords[0].trim(), line, consts)?,
        parse_f64(coords[1].trim(), line, consts)?,
        parse_f64(coords[2].trim(), line, consts)?,
    ))
}

/// Parses an explicit color constructor:
/// - `rgb(r, g, b)` with `u8` channels in `0..=255` (alpha = 1.0)
/// - `rgba(r, g, b, a)` with `u8` RGB channels in `0..=255` and alpha `a` in `0.0..=1.0`
/// - `hex("#RRGGBB")` or `hex("#RRGGBBAA")`
pub(crate) fn parse_color(
    text: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<[f32; 4], DslError> {
    let trimmed = text.trim();
    if let Some(&val) = consts.get(trimmed) {
        return match val {
            ConstVal::Color(rgba) => Ok(rgba),
            _ => Err(DslError::Parse {
                line,
                message: format!("constant '{trimmed}' is not a color"),
            }),
        };
    }
    if let Some(inner) = strip_call(trimmed, "rgb") {
        let comps = split_top_level(inner, ',');
        if comps.len() != 3 {
            return Err(DslError::Parse {
                line,
                message: format!("rgb(...) requires 3 u8 channels (r, g, b), found '{trimmed}'"),
            });
        }
        return Ok([
            parse_u8_channel(comps[0].trim(), line, consts)?,
            parse_u8_channel(comps[1].trim(), line, consts)?,
            parse_u8_channel(comps[2].trim(), line, consts)?,
            1.0,
        ]);
    }
    if let Some(inner) = strip_call(trimmed, "rgba") {
        let comps = split_top_level(inner, ',');
        if comps.len() != 4 {
            return Err(DslError::Parse {
                line,
                message: format!(
                    "rgba(...) requires 3 u8 RGB channels + alpha (r, g, b, a), found '{trimmed}'"
                ),
            });
        }
        let a = parse_f32(comps[3].trim(), line, consts)?;
        if !(0.0..=1.0).contains(&a) {
            return Err(DslError::Parse {
                line,
                message: format!("rgba(...) alpha must be in 0.0..=1.0, found '{a}'"),
            });
        }
        return Ok([
            parse_u8_channel(comps[0].trim(), line, consts)?,
            parse_u8_channel(comps[1].trim(), line, consts)?,
            parse_u8_channel(comps[2].trim(), line, consts)?,
            a,
        ]);
    }
    if let Some(inner) = strip_call(trimmed, "hsv") {
        let comps = split_top_level(inner, ',');
        if comps.len() != 3 {
            return Err(DslError::Parse {
                line,
                message: format!(
                    "hsv(...) requires 3 arguments (h_deg, s, v), found '{trimmed}'"
                ),
            });
        }
        let h = parse_f64(comps[0].trim(), line, consts)?;
        let s = parse_unit_f32(comps[1].trim(), "hsv saturation", line, consts)?;
        let v = parse_unit_f32(comps[2].trim(), "hsv value", line, consts)?;
        let [r, g, b] = hsv_to_rgb(h, s, v);
        return Ok([r, g, b, 1.0]);
    }
    if let Some(inner) = strip_call(trimmed, "hsva") {
        let comps = split_top_level(inner, ',');
        if comps.len() != 4 {
            return Err(DslError::Parse {
                line,
                message: format!(
                    "hsva(...) requires 4 arguments (h_deg, s, v, a), found '{trimmed}'"
                ),
            });
        }
        let h = parse_f64(comps[0].trim(), line, consts)?;
        let s = parse_unit_f32(comps[1].trim(), "hsva saturation", line, consts)?;
        let v = parse_unit_f32(comps[2].trim(), "hsva value", line, consts)?;
        let a = parse_unit_f32(comps[3].trim(), "hsva alpha", line, consts)?;
        let [r, g, b] = hsv_to_rgb(h, s, v);
        return Ok([r, g, b, a]);
    }
    if let Some(inner) = strip_call(trimmed, "hex") {
        let raw = inner.trim().trim_matches('"');
        let Some(hex_digits) = raw.strip_prefix('#') else {
            return Err(DslError::Parse {
                line,
                message: format!(
                    "hex(...) expects '\"#RRGGBB\"' or '\"#RRGGBBAA\"', found '{trimmed}'"
                ),
            });
        };
        let bytes = hex_digits.as_bytes();
        let parse_pair = |hi: u8, lo: u8| -> Result<f32, DslError> {
            let buf = [hi, lo];
            let pair = std::str::from_utf8(&buf).unwrap_or("");
            let v = u8::from_str_radix(pair, 16).map_err(|_| DslError::Parse {
                line,
                message: format!("invalid hex color literal '{trimmed}'"),
            })?;
            Ok(f32::from(v) / 255.0)
        };
        return match bytes.len() {
            6 => Ok([
                parse_pair(bytes[0], bytes[1])?,
                parse_pair(bytes[2], bytes[3])?,
                parse_pair(bytes[4], bytes[5])?,
                1.0,
            ]),
            8 => Ok([
                parse_pair(bytes[0], bytes[1])?,
                parse_pair(bytes[2], bytes[3])?,
                parse_pair(bytes[4], bytes[5])?,
                parse_pair(bytes[6], bytes[7])?,
            ]),
            _ => Err(DslError::Parse {
                line,
                message: format!(
                    "hex(...) expects 6 or 8 hex digits ('\"#RRGGBB\"' or '\"#RRGGBBAA\"'), found '{trimmed}'"
                ),
            }),
        };
    }

    Err(DslError::Parse {
        line,
        message: format!(
            "expected explicit color constructor 'rgb(r, g, b)', 'rgba(r, g, b, a)', 'hsv(h, s, v)', 'hsva(h, s, v, a)', or 'hex(\"#RRGGBB[AA]\")', found '{trimmed}'"
        ),
    })
}

fn parse_unit_f32(
    text: &str,
    label: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<f32, DslError> {
    let v = parse_f32(text, line, consts)?;
    if !(0.0..=1.0).contains(&v) {
        return Err(DslError::Parse {
            line,
            message: format!("{label} must be in 0.0..=1.0, found '{v}'"),
        });
    }
    Ok(v)
}

fn hsv_to_rgb(h_deg: f64, s: f32, v: f32) -> [f32; 3] {
    let h = h_deg.rem_euclid(360.0) as f32;
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    [r1 + m, g1 + m, b1 + m]
}

fn parse_u8_channel(text: &str, line: usize, consts: &ConstEnv) -> Result<f32, DslError> {
    let raw = parse_u32(text, line, consts)?;
    if raw > 255 {
        return Err(DslError::Parse {
            line,
            message: format!("RGB color channel must be in 0..=255, found '{raw}'"),
        });
    }
    Ok((raw as f32) / 255.0)
}

pub(crate) fn parse_f64(text: &str, line: usize, consts: &ConstEnv) -> Result<f64, DslError> {
    eval_f64_expr(text, consts, line)
}

pub(crate) fn parse_f32(text: &str, line: usize, consts: &ConstEnv) -> Result<f32, DslError> {
    let val = eval_f64_expr(text, consts, line)? as f32;
    if !val.is_finite() {
        return Err(DslError::Parse {
            line,
            message: format!("non-finite f32 expression '{text}'"),
        });
    }
    Ok(val)
}

pub(crate) fn parse_u32(text: &str, line: usize, consts: &ConstEnv) -> Result<u32, DslError> {
    if let Ok(v) = text.trim().parse::<u32>() {
        return Ok(v);
    }
    let val = eval_f64_expr(text, consts, line)?;
    if !val.is_finite() || val < 0.0 || val > f64::from(u32::MAX) || (val - val.round()).abs() > 1e-9
    {
        return Err(DslError::Parse {
            line,
            message: format!("expected non-negative integer u32 expression, got '{text}'"),
        });
    }
    Ok(val.round() as u32)
}
