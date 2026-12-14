//! Inline parameter inlay hint labels for `.dmk` and `.world` positional primitives.
//!
//! Driven automatically from [`crate::catalog`] (`schemas/primitives.json`).
//! Emits zero-width (`start_col == end_col`) virtual inlay hints placed directly before each
//! positional argument value so opening parentheses, commas, and spaces keep their native
//! syntax highlighting and editing behavior.

use crate::catalog::{PrimitiveSpec, catalog, find_call};
use crate::tokens::LanguageKind;

/// Zero-width inline parameter inlay hint placed immediately before a positional argument.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamHintSpan {
    /// 0-based line index.
    pub line: u32,
    /// 0-based UTF-16 insertion column (`start_col == end_col`).
    pub start_col: u32,
    /// 0-based UTF-16 insertion column (`start_col == end_col`).
    pub end_col: u32,
    /// Virtual inlay hint text (e.g. `"x: "` or `"k: "`).
    pub label: String,
}

/// Computes zero-width inline parameter inlay hints for `.dmk` and `.world` positional
/// primitive calls and colon-separated field lists from `schemas/primitives.json`.
pub fn param_hints(source: &str, lang: LanguageKind) -> Vec<ParamHintSpan> {
    let cat = catalog();
    let mut out = Vec::new();

    for (line_idx, line) in source.lines().enumerate() {
        let line0 = line_idx as u32;
        let code = line.split("//").next().unwrap_or(line);
        let bytes = code.as_bytes();
        let len = bytes.len();

        if lang == LanguageKind::Dmk && try_field_hints(line0, code, &cat.dmk_fields, &mut out) {
            continue;
        }

        let mut i = 0usize;
        while i < len {
            if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
                let start = i;
                i += 1;
                while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let word = &code[start..i];
                if let Some(spec) = find_call(lang, word) {
                    let mut look = i;
                    if spec.allow_colon {
                        while look < len && (bytes[look] == b' ' || bytes[look] == b':') {
                            look += 1;
                        }
                    }
                    if look < len && bytes[look] == b'(' {
                        push_call_hints(line0, code, look, spec, &mut out);
                        i = look + 1;
                        continue;
                    }
                }
            } else {
                i += 1;
            }
        }
    }
    out
}

fn try_field_hints(
    line0: u32,
    code: &str,
    fields: &[crate::catalog::FieldHintSpec],
    out: &mut Vec<ParamHintSpan>,
) -> bool {
    let trimmed = code.trim_start();
    let offset = code.len() - trimmed.len();
    for field in fields {
        let Some(rest) = trimmed.strip_prefix(field.name.as_str()) else {
            continue;
        };
        if !rest.starts_with(':') {
            continue;
        }
        let after = offset + field.name.len() + 1;
        match field.mode.as_str() {
            "comma" => push_comma_field_hints(line0, code, after, &field.hints, out),
            "after_semicolon" => {
                if let Some(semi_rel) = code[after..].find(';')
                    && let Some(first) = field.hints.first()
                {
                    push_inlay_after(line0, code, after + semi_rel + 1, first, out);
                }
            }
            _ => {}
        }
        return true;
    }
    false
}

fn push_inlay_after(
    line0: u32,
    code: &str,
    after_delim: usize,
    lbl: &str,
    out: &mut Vec<ParamHintSpan>,
) {
    if lbl.is_empty() {
        return;
    }
    let bytes = code.as_bytes();
    let mut pos = after_delim;
    while pos < bytes.len() && matches!(bytes[pos], b' ' | b'\t') {
        pos += 1;
    }
    if pos >= bytes.len() || matches!(bytes[pos], b')' | b',' | b';') {
        return;
    }
    // Skip already-named arguments (`name: value`).
    if bytes[pos].is_ascii_alphabetic() || bytes[pos] == b'_' {
        let mut k = pos + 1;
        while k < bytes.len() && (bytes[k].is_ascii_alphanumeric() || bytes[k] == b'_') {
            k += 1;
        }
        if k < bytes.len() && bytes[k] == b':' {
            return;
        }
    }
    let col = code[..pos].encode_utf16().count() as u32;
    out.push(ParamHintSpan {
        line: line0,
        start_col: col,
        end_col: col,
        label: format!("{lbl}: "),
    });
}

fn push_comma_field_hints(
    line0: u32,
    code: &str,
    after: usize,
    labels: &[String],
    out: &mut Vec<ParamHintSpan>,
) {
    if let Some(first) = labels.first() {
        push_inlay_after(line0, code, after, first, out);
    }
    let mut comp_idx = 1usize;
    for (j, &b) in code.as_bytes().iter().enumerate().skip(after) {
        if b == b',' {
            if let Some(lbl) = labels.get(comp_idx) {
                push_inlay_after(line0, code, j + 1, lbl, out);
            }
            comp_idx += 1;
        }
    }
}

fn push_call_hints(
    line0: u32,
    code: &str,
    open_pos: usize,
    spec: &PrimitiveSpec,
    out: &mut Vec<ParamHintSpan>,
) {
    let bytes = code.as_bytes();
    let len = bytes.len();
    if let Some(first_param) = spec.segments.first().and_then(|seg| seg.first()) {
        push_inlay_after(line0, code, open_pos + 1, &first_param.hint, out);
    }
    let mut depth = 1usize;
    let mut seg_idx = 0usize;
    let mut comp_idx = 1usize;
    let mut j = open_pos + 1;
    while j < len && depth > 0 {
        match bytes[j] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b',' if depth == 1 => {
                if let Some(param) = spec
                    .segments
                    .get(seg_idx)
                    .and_then(|seg| seg.get(comp_idx))
                {
                    push_inlay_after(line0, code, j + 1, &param.hint, out);
                }
                comp_idx += 1;
            }
            b';' if depth == 1 => {
                seg_idx += 1;
                comp_idx = 1;
                if let Some(param) = spec.segments.get(seg_idx).and_then(|seg| seg.first()) {
                    push_inlay_after(line0, code, j + 1, &param.hint, out);
                }
            }
            _ => {}
        }
        j += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_derived_from_primitives_json_cover_combinators_and_triggers() {
        let src = "\
shot s {
    sdf: smooth_union(sphere(0.20), capsule(0, 0, 0; 0, 0.42, 0; 0.12), 0.10)
    color_cycle: (1.0, 0.2, 0.2), (1.0, 0.9, 0.2); 12.0 step
    aim: player, 8.5
    on enter(living & !caster, 2.8) { speed_scale: 0.25 }
}
";
        let hints = param_hints(src, LanguageKind::Dmk);
        assert!(hints.iter().all(|h| h.start_col == h.end_col));
        let labels: Vec<&str> = hints.iter().map(|h| h.label.as_str()).collect();
        for expected in [
            "r: ", "ax: ", "bx: ", "k: ", "hz: ", "target: ", "speed: ", "filter: ", "radius: ",
        ] {
            assert!(labels.contains(&expected), "missing {expected} in {labels:?}");
        }
    }
}
