//! Line-structured parser for `.dmk` spells, emitters, shots, multi-pattern emissions,
//! analytical curves, splines, and SDF expressions.

mod const_expr;
mod expr;
mod pattern;
mod shot;

use kiseki_ir::{BindingKind, Vec3};

use crate::ast::{BindingDecl, DmkModule};
use crate::error::DslError;
use crate::parser::const_expr::{ConstEnv, eval_f64_expr};
use crate::parser::pattern::{parse_emitter_block, parse_repeat_block, parse_spell_block};
use crate::parser::shot::parse_shot_block;

/// Parses a `.dmk` source string into a [`DmkModule`] AST.
pub fn parse_dmk(source: &str) -> Result<DmkModule, DslError> {
    let lines: Vec<(usize, &str)> = source
        .lines()
        .enumerate()
        .map(|(i, raw)| (i + 1, strip_comment(raw).trim()))
        .collect();

    let mut idx = 0;
    let mut consts = ConstEnv::new();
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
        if let Some(rest) = text.strip_prefix("let ") {
            parse_let_decl(rest.trim(), line_no, &mut consts)?;
            idx += 1;
        } else if text.starts_with("import ") {
            let (parsed_bindings, parsed_tags, next_idx) = parse_import_decl(&lines, idx, &consts)?;
            bindings.extend(parsed_bindings);
            required_tags.extend(parsed_tags);
            idx = next_idx;
        } else if text.starts_with("shot ") {
            let (parsed, next_idx) = parse_shot_block(&lines, idx, &shots, &consts)?;
            shots.push(parsed);
            idx = next_idx;
        } else if text.starts_with("emitter ") {
            let (parsed, next_idx) = parse_emitter_block(&lines, idx, &consts)?;
            emitters.push(parsed);
            idx = next_idx;
        } else if text.starts_with("spell ") {
            let (parsed, next_idx) = parse_spell_block(&lines, idx, &consts)?;
            spells.push(parsed);
            idx = next_idx;
        } else if text.starts_with("repeat ") {
            let (parsed, next_idx) = parse_repeat_block(&lines, idx, &consts)?;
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
        spells,
        emissions,
    })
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
    let val = eval_f64_expr(expr_raw.trim(), consts, line_no)?;
    consts.insert(name.to_owned(), val);
    Ok(())
}

fn parse_binding_kind(kind_str: &str, line_no: usize) -> Result<BindingKind, DslError> {
    match kind_str {
        "anchor" => Ok(BindingKind::Anchor),
        "asset" => Ok(BindingKind::Asset),
        "material" => Ok(BindingKind::Material),
        "parameter" => Ok(BindingKind::Parameter),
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

/// Splits `input` by `delim` only at parenthesis depth 0.
pub(crate) fn split_top_level(input: &str, delim: char) -> Vec<&str> {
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

pub(crate) fn parse_vec3(
    text: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<Vec3, DslError> {
    let coords = split_top_level(text, ',');
    if coords.len() != 3 {
        return Err(DslError::Parse {
            line,
            message: format!("expected 3 vector components, found '{text}'"),
        });
    }
    Ok(Vec3::new(
        parse_f64(coords[0].trim(), line, consts)?,
        parse_f64(coords[1].trim(), line, consts)?,
        parse_f64(coords[2].trim(), line, consts)?,
    ))
}

pub(crate) fn parse_rgba(
    text: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<[f32; 4], DslError> {
    let comps = split_top_level(text, ',');
    if comps.len() != 4 {
        return Err(DslError::Parse {
            line,
            message: format!("expected 4 RGBA components, found '{text}'"),
        });
    }
    Ok([
        parse_f32(comps[0].trim(), line, consts)?,
        parse_f32(comps[1].trim(), line, consts)?,
        parse_f32(comps[2].trim(), line, consts)?,
        parse_f32(comps[3].trim(), line, consts)?,
    ])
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
