//! Compile-time control-flow helpers (`for`, `if`/`else if`/`else`, brace matching)
//! shared across `emitter`, `main`, `phase`, `behavior`, and `on` blocks.

use crate::error::DslError;
use crate::parser::const_expr::{ConstEnv, eval_bool_expr};
use crate::parser::parse_f64;

const MAX_FOR_ITERATIONS: i64 = 4096;

/// Finds the line index of the `}` closing the block opened at `open_idx`.
pub(crate) fn find_matching_brace(
    lines: &[(usize, &str)],
    open_idx: usize,
) -> Result<usize, DslError> {
    let mut depth = 1usize;
    let mut idx = open_idx + 1;
    while idx < lines.len() {
        let text = lines[idx].1;
        if text.ends_with('{') {
            depth += 1;
        } else if text == "}" {
            depth -= 1;
            if depth == 0 {
                return Ok(idx);
            }
        }
        idx += 1;
    }
    Err(DslError::Parse {
        line: lines[open_idx].0,
        message: "unclosed block".to_string(),
    })
}

/// Evaluates an `if <cond> { ... } [else if <cond> { ... }]* [else { ... }]` chain at compile time,
/// returning `(Some((body_start, body_close)), next_idx)` for the first true branch (or `None`).
pub(crate) fn resolve_if_chain(
    lines: &[(usize, &str)],
    start_idx: usize,
    consts: &ConstEnv,
) -> Result<(Option<(usize, usize)>, usize), DslError> {
    let mut idx = start_idx;
    let mut chosen: Option<(usize, usize)> = None;
    let mut first = true;

    loop {
        let (header_line, header) = lines[idx];
        let close_idx = find_matching_brace(lines, idx)?;
        if first {
            let cond_str = header
                .strip_prefix("if ")
                .and_then(|s| s.strip_suffix('{'))
                .map(str::trim)
                .ok_or_else(|| DslError::Parse {
                    line: header_line,
                    message: format!("expected 'if <cond> {{', found '{header}'"),
                })?;
            if eval_bool_expr(cond_str, consts, header_line)? {
                chosen = Some((idx + 1, close_idx));
            }
            first = false;
        } else if let Some(cond_str) = header
            .strip_prefix("else if ")
            .and_then(|s| s.strip_suffix('{'))
            .map(str::trim)
        {
            if chosen.is_none() && eval_bool_expr(cond_str, consts, header_line)? {
                chosen = Some((idx + 1, close_idx));
            }
        } else if header.trim() == "else {" || header.trim() == "else{" {
            if chosen.is_none() {
                chosen = Some((idx + 1, close_idx));
            }
            return Ok((chosen, close_idx + 1));
        } else {
            return Err(DslError::Parse {
                line: header_line,
                message: format!("expected 'else if <cond> {{' or 'else {{', found '{header}'"),
            });
        }

        let mut next = close_idx + 1;
        while next < lines.len() && lines[next].1.is_empty() {
            next += 1;
        }
        if next < lines.len()
            && (lines[next].1.starts_with("else if ")
                || lines[next].1.trim() == "else {"
                || lines[next].1.trim() == "else{")
        {
            idx = next;
        } else {
            return Ok((chosen, close_idx + 1));
        }
    }
}

/// Parses `for <var> in <start>..<end> {`, returning `(var, start_i, end_i, close_idx)`.
pub(crate) fn parse_for_header(
    lines: &[(usize, &str)],
    start_idx: usize,
    consts: &ConstEnv,
) -> Result<(String, i64, i64, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    let rest = header
        .strip_prefix("for ")
        .and_then(|s| s.strip_suffix('{'))
        .ok_or_else(|| DslError::Parse {
            line: header_line,
            message: format!("expected 'for <var> in <start>..<end> {{', found '{header}'"),
        })?
        .trim();
    let (var_raw, range_raw) = rest.split_once(" in ").ok_or_else(|| DslError::Parse {
        line: header_line,
        message: format!("expected 'for <var> in <start>..<end> {{', found '{header}'"),
    })?;
    let var = var_raw.trim();
    if var.is_empty()
        || !var.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        || !var.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(DslError::Parse {
            line: header_line,
            message: format!("invalid loop variable '{var}'"),
        });
    }
    let (start_expr, end_expr, inclusive) = if let Some((s, e)) = range_raw.split_once("..=") {
        (s, e, true)
    } else if let Some((s, e)) = range_raw.split_once("..") {
        (s, e, false)
    } else {
        return Err(DslError::Parse {
            line: header_line,
            message: format!(
                "expected '<start>..<end>' or '<start>..=<end>' range in for loop, found '{range_raw}'"
            ),
        });
    };
    let start_f = parse_f64(start_expr.trim(), header_line, consts)?;
    let end_f = parse_f64(end_expr.trim(), header_line, consts)?;
    let start_i = start_f.round() as i64;
    let raw_end_i = end_f.round() as i64;
    let end_i = if inclusive {
        raw_end_i.checked_add(1).ok_or_else(|| DslError::Parse {
            line: header_line,
            message: format!("for loop inclusive end {raw_end_i} overflows"),
        })?
    } else {
        raw_end_i
    };
    if end_i < start_i {
        return Err(DslError::Parse {
            line: header_line,
            message: format!("for loop range {start_i}..{end_i} has end < start"),
        });
    }
    if end_i - start_i > MAX_FOR_ITERATIONS {
        return Err(DslError::Parse {
            line: header_line,
            message: format!(
                "for loop exceeds compile-time cap ({} > {MAX_FOR_ITERATIONS})",
                end_i - start_i
            ),
        });
    }
    let close_idx = find_matching_brace(lines, start_idx)?;
    Ok((var.to_owned(), start_i, end_i, close_idx))
}
