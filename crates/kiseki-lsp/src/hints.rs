//! Inline parameter inlay hint labels for `.dmk` and `.world` positional primitives.
//!
//! Driven automatically from [`crate::catalog`].
//! Emits zero-width (`start_col == end_col`) virtual inlay hints placed directly before each
//! positional argument value so opening parentheses, commas, and spaces keep their native
//! syntax highlighting and editing behavior.

use crate::catalog::{CallSpec, DMK_FIELD_HINTS, FieldHintSpec, find_call};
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
/// primitive calls and colon-separated field lists from the canonical DSL/World specs.
pub fn param_hints(source: &str, lang: LanguageKind) -> Vec<ParamHintSpan> {
    let mut out = Vec::new();

    for (line_idx, line) in source.lines().enumerate() {
        let line0 = line_idx as u32;
        let code = line.split("//").next().unwrap_or(line);
        let bytes = code.as_bytes();
        let len = bytes.len();

        if lang == LanguageKind::Dmk && try_field_hints(line0, code, DMK_FIELD_HINTS, &mut out) {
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
                    if spec.allow_colon() {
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
    fields: &[FieldHintSpec],
    out: &mut Vec<ParamHintSpan>,
) -> bool {
    let trimmed = code.trim_start();
    let offset = code.len() - trimmed.len();
    for field in fields {
        let Some(rest) = trimmed.strip_prefix(field.name) else {
            continue;
        };
        if !rest.starts_with(':') {
            continue;
        }
        let after = offset + field.name.len() + 1;
        push_comma_field_hints(line0, code, after, field.hints, out);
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
    if pos >= bytes.len() || matches!(bytes[pos], b')' | b',' | b']') {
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
    labels: &[&str],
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
    spec: &CallSpec,
    out: &mut Vec<ParamHintSpan>,
) {
    let bytes = code.as_bytes();
    let len = bytes.len();
    // Collect top-level argument start positions inside `(...)`.
    let mut arg_starts = vec![open_pos + 1];
    let mut depth = 1usize;
    let mut j = open_pos + 1;
    while j < len && depth > 0 {
        match bytes[j] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b',' if depth == 1 => {
                arg_starts.push(j + 1);
            }
            _ => {}
        }
        j += 1;
    }
    // Skip redundant inlay hints for single-argument calls (e.g. `sphere(0.15)`, `linear(30.0)`,
    // `on time(0.25)`) so positional single-arg calls are visually distinct from named `key: val`.
    if arg_starts.len() < 2 {
        return;
    }
    for (comp_idx, start) in arg_starts.into_iter().enumerate() {
        if let Some(hint) = spec.positional_hint(comp_idx) {
            push_inlay_after(line0, code, start, hint, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_derived_from_primitives_json_cover_combinators_and_triggers() {
        let src = "\
shot s {
    trajectory: linear(30.0)
    sdf: smooth_union(sphere(0.20), capsule((0, 0, 0), (0, 0.42, 0), 0.12), 0.10)
    color: hsv(215.0, 0.85, 1.0)
    on time(0.25) { stop() }
    on enter(living & !caster, 2.8) { speed_scale(0.25) }
}
";
        let hints = param_hints(src, LanguageKind::Dmk);
        assert!(hints.iter().all(|h| h.start_col == h.end_col));
        let labels: Vec<&str> = hints.iter().map(|h| h.label.as_str()).collect();
        // Multi-arg positional calls get inlay hints:
        for expected in [
            "start: ", "end: ", "r: ", "k: ", "h: ", "s: ", "v: ", "filter: ", "radius: ",
        ] {
            assert!(labels.contains(&expected), "missing {expected} in {labels:?}");
        }
        // Single-arg calls (`linear(30.0)`, `sphere(0.20)`, `time(0.25)`) stay clean without hints:
        assert!(!labels.contains(&"vel: "), "unexpected single-arg hint in {labels:?}");
        assert!(!labels.contains(&"t: "), "unexpected single-arg hint in {labels:?}");
        // Only capsule's 3rd arg gets `r: `, not single-arg `sphere(0.20)`.
        assert_eq!(labels.iter().filter(|&&l| l == "r: ").count(), 1);
    }
}
