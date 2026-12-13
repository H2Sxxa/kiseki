//! Inline parameter hint labels for `.dmk` and `.world` positional primitives.

use crate::tokens::LanguageKind;

/// Inline parameter label attached to an opening `(`, `,`, or `;` delimiter inside a primitive call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamHintSpan {
    /// 0-based line index.
    pub line: u32,
    /// 0-based inclusive start column of the delimiter or following space.
    pub start_col: u32,
    /// 0-based exclusive end column.
    pub end_col: u32,
    /// Visual replacement label (e.g. `"(x: "` or `" r: "`).
    pub label: String,
}

/// Computes inline parameter hint labels for `.dmk` and `.world` positional primitive calls,
/// including per-component `(x, y, z)` / `(vx, vy, vz)` / `(r, g, b, a)` labels.
pub fn param_hints(source: &str, lang: LanguageKind) -> Vec<ParamHintSpan> {
    let mut out = Vec::new();
    for (line_idx, line) in source.lines().enumerate() {
        let line0 = line_idx as u32;
        let code = line.split("//").next().unwrap_or(line);
        let bytes = code.as_bytes();
        let len = bytes.len();
        let mut i = 0usize;

        if lang == LanguageKind::Dmk
            && let Some(colon) = code.find("color:")
        {
            push_color_hints(line0, bytes, colon + "color:".len(), &mut out);
            continue;
        }

        while i < len {
            if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
                let start = i;
                i += 1;
                while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let word = &code[start..i];
                let mut look = i;
                if lang == LanguageKind::World && matches!(word, "arc" | "pos") {
                    while look < len && (bytes[look] == b' ' || bytes[look] == b':') {
                        look += 1;
                    }
                }
                if look < len
                    && bytes[look] == b'('
                    && let Some(segments) = segment_labels_for(word, lang)
                {
                    push_call_hints(line0, bytes, look, segments, &mut out);
                    i = look + 1;
                    continue;
                }
            } else {
                i += 1;
            }
        }
    }
    out
}

fn push_color_hints(line0: u32, bytes: &[u8], after: usize, out: &mut Vec<ParamHintSpan>) {
    let len = bytes.len();
    let labels = ["r", "g", "b", "a"];
    if after < len && bytes[after] == b' ' {
        out.push(ParamHintSpan {
            line: line0,
            start_col: after as u32,
            end_col: (after + 1) as u32,
            label: " r: ".to_owned(),
        });
    }
    let mut comp_idx = 1usize;
    for (j, &b) in bytes.iter().enumerate().skip(after) {
        if b == b',' {
            if let Some(lbl) = labels.get(comp_idx) {
                push_sep_hint(line0, bytes, j, lbl, out);
            }
            comp_idx += 1;
        }
    }
}

fn push_call_hints(
    line0: u32,
    bytes: &[u8],
    open_pos: usize,
    segments: &[&[&str]],
    out: &mut Vec<ParamHintSpan>,
) {
    let len = bytes.len();
    if let Some(first_lbl) = segments.first().and_then(|seg| seg.first()) {
        if open_pos + 1 < len && bytes[open_pos + 1] == b' ' {
            out.push(ParamHintSpan {
                line: line0,
                start_col: (open_pos + 1) as u32,
                end_col: (open_pos + 2) as u32,
                label: format!("{first_lbl}: "),
            });
        } else {
            out.push(ParamHintSpan {
                line: line0,
                start_col: open_pos as u32,
                end_col: (open_pos + 1) as u32,
                label: format!("({first_lbl}: "),
            });
        }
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
                if let Some(lbl) = segments.get(seg_idx).and_then(|seg| seg.get(comp_idx)) {
                    push_sep_hint(line0, bytes, j, lbl, out);
                }
                comp_idx += 1;
            }
            b';' if depth == 1 => {
                seg_idx += 1;
                comp_idx = 1;
                if let Some(lbl) = segments.get(seg_idx).and_then(|seg| seg.first()) {
                    push_sep_hint(line0, bytes, j, lbl, out);
                }
            }
            _ => {}
        }
        j += 1;
    }
}

fn push_sep_hint(
    line0: u32,
    bytes: &[u8],
    sep_idx: usize,
    lbl: &str,
    out: &mut Vec<ParamHintSpan>,
) {
    // Only replace the whitespace immediately after `,` or `;`, never the delimiter itself.
    if sep_idx + 1 < bytes.len() && bytes[sep_idx + 1] == b' ' {
        out.push(ParamHintSpan {
            line: line0,
            start_col: (sep_idx + 1) as u32,
            end_col: (sep_idx + 2) as u32,
            label: format!(" {lbl}: "),
        });
    }
}

fn segment_labels_for(
    name: &str,
    lang: LanguageKind,
) -> Option<&'static [&'static [&'static str]]> {
    match (lang, name) {
        (LanguageKind::Dmk, "linear") => Some(&[&["x", "y", "z"], &["vx", "vy", "vz"]]),
        (LanguageKind::Dmk, "accel") => {
            Some(&[&["x", "y", "z"], &["vx", "vy", "vz"], &["ax", "ay", "az"]])
        }
        (LanguageKind::Dmk, "static") => Some(&[&["x", "y", "z"]]),
        (LanguageKind::Dmk, "arc") => {
            Some(&[&["x", "y", "z"], &["r"], &["deg"], &["ω"], &["vy"]])
        }
        (LanguageKind::Dmk, "spline") => Some(&[&[], &["dur"]]),
        (LanguageKind::Dmk, "sphere") => Some(&[&["r"]]),
        (LanguageKind::Dmk, "capsule") => {
            Some(&[&["ax", "ay", "az"], &["bx", "by", "bz"], &["r"]])
        }
        (LanguageKind::World, "box") => Some(&[&["x0", "y0", "z0"], &["x1", "y1", "z1"]]),
        (LanguageKind::World, "sphere") => Some(&[&["x", "y", "z"], &["r"]]),
        (LanguageKind::World, "capsule") => {
            Some(&[&["ax", "ay", "az"], &["bx", "by", "bz"], &["r"]])
        }
        (LanguageKind::World, "plane") => Some(&[&["nx", "ny", "nz"], &["offset"]]),
        (LanguageKind::World, "arc") => Some(&[&["x", "y", "z"], &["r"], &["deg"], &["ω"]]),
        (LanguageKind::World, "pos") => Some(&[&["x", "y", "z"]]),
        _ => None,
    }
}
