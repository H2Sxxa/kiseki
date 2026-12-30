//! Line-structured lexical helpers and balanced delimiter splitting for `.dmk` v0.2.

use crate::error::DslError;

pub(crate) fn strip_comment(line: &str) -> &str {
    match line.find("//") {
        Some(pos) => &line[..pos],
        None => line,
    }
}

/// Merges physical lines into logical statements whenever `(...)`, `[...]`, or inline
/// anonymous behavior `{ ... }` blocks span multiple lines.
pub(crate) fn collect_logical_lines(source: &str) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = Vec::new();
    let mut buf = String::new();
    let mut start_line = 0usize;
    let mut paren_depth: usize = 0;
    let mut bracket_depth: usize = 0;
    let mut inline_brace_depth: usize = 0;

    for (idx, raw) in source.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = strip_comment(raw).trim();
        if trimmed.is_empty() {
            if paren_depth == 0
                && bracket_depth == 0
                && inline_brace_depth == 0
                && !buf.is_empty()
            {
                push_logical_statement(&mut out, start_line, std::mem::take(&mut buf));
            }
            continue;
        }
        let starting_inline_brace = inline_brace_depth == 0 && starts_inline_behavior_brace(trimmed);
        if buf.is_empty() {
            start_line = line_no;
            buf.push_str(trimmed);
        } else if inline_brace_depth > 0 {
            buf.push('\n');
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
                '{' if inline_brace_depth > 0 || starting_inline_brace || paren_depth > 0 => {
                    inline_brace_depth += 1;
                }
                '}' if inline_brace_depth > 0 => {
                    inline_brace_depth = inline_brace_depth.saturating_sub(1);
                }
                _ => {}
            }
        }
        if paren_depth == 0 && bracket_depth == 0 && inline_brace_depth == 0 {
            push_logical_statement(&mut out, start_line, std::mem::take(&mut buf));
        }
    }
    if !buf.is_empty() {
        push_logical_statement(&mut out, start_line, buf);
    }
    out
}

fn starts_inline_behavior_brace(line: &str) -> bool {
    if !line.contains('{') {
        return false;
    }
    let is_structural = line.starts_with("shot ")
        || line.starts_with("behavior ")
        || line.starts_with("emitter ")
        || line == "main {"
        || line.starts_with("main(")
        || line.starts_with("phase ")
        || line.starts_with("for ")
        || line.starts_with("if ")
        || line.starts_with("else ")
        || line == "else{"
        || line.starts_with("on ")
        || line == "extern {"
        || line.starts_with("asset ")
        || line.starts_with("asset{")
        || line.starts_with("anchor ")
        || line.starts_with("anchor{")
        || line.starts_with("material ")
        || line.starts_with("material{")
        || line.starts_with("tag ")
        || line.starts_with("tag{");
    !is_structural
        && (line.starts_with("let ")
            || line.starts_with("use ")
            || line.starts_with("repeat ")
            || line.starts_with("emit(")
            || line.contains(" with {")
            || line.contains("= {")
            || line.contains("+ {"))
}

/// Splits single-line `{ ... }` blocks (e.g. `on wall_hit { reflect(0.92, 3) }` or
/// `shot a : b { color: rgb(...) }`) into standard multi-line logical statements,
/// leaving single-line `extern` sections and inline anonymous behaviors intact.
fn push_logical_statement(out: &mut Vec<(usize, String)>, line_no: usize, stmt: String) {
    if let Some(after_close) = stmt.strip_prefix('}') {
        let rest = after_close.trim();
        if rest.starts_with("else ") || rest == "else{" || rest.starts_with("else{") {
            out.push((line_no, "}".to_owned()));
            push_logical_statement(out, line_no, rest.to_owned());
            return;
        }
    }
    let is_extern_section = stmt.starts_with("asset ")
        || stmt.starts_with("asset{")
        || stmt.starts_with("anchor ")
        || stmt.starts_with("anchor{")
        || stmt.starts_with("material ")
        || stmt.starts_with("material{")
        || stmt.starts_with("tag ")
        || stmt.starts_with("tag{");
    let is_inline_beh = starts_inline_behavior_brace(&stmt) || stmt.contains('\n');
    let is_value_expr = stmt.starts_with("let ")
        || stmt.starts_with("fn ")
        || (!stmt.starts_with("if ")
            && !stmt.starts_with("else ")
            && stmt != "else{"
            && (stmt.contains("else {") || stmt.contains("else{")));
    if !is_extern_section && !is_inline_beh && !is_value_expr && stmt.ends_with('}') {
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

/// Splits `input` by `delim` only at parenthesis/bracket/brace depth 0.
pub(crate) fn split_top_level(input: &str, delim: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in input.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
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

/// Splits `input` at the first occurrence of `delim` at parenthesis/bracket/brace depth 0.
pub(crate) fn split_top_level_once(input: &str, delim: char) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    for (idx, ch) in input.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            c if c == delim && depth == 0 => {
                return Some((&input[..idx], &input[idx + ch.len_utf8()..]));
            }
            _ => {}
        }
    }
    None
}

/// Splits `input` by a standalone keyword `word` (surrounded by ASCII whitespace) at depth 0.
pub(crate) fn split_top_level_word<'a>(input: &'a str, word: &str) -> Vec<&'a str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let bytes = input.as_bytes();
    let wlen = word.len();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            _ if depth == 0 && i + wlen <= bytes.len() && &input[i..i + wlen] == word => {
                let prev_ws = i > 0 && bytes[i - 1].is_ascii_whitespace();
                let next_ws = i + wlen < bytes.len() && bytes[i + wlen].is_ascii_whitespace();
                if prev_ws && next_ws {
                    parts.push(&input[start..i]);
                    start = i + wlen;
                    i += wlen;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(&input[start..]);
    parts
}

pub(crate) fn split_call_expr(expr: &str) -> Option<(&str, &str)> {
    let trimmed = expr.trim();
    let open = trimmed.find('(')?;
    if !trimmed.ends_with(')') {
        return None;
    }
    let name = trimmed[..open].trim();
    if name.is_empty()
        || !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    let mut depth = 0usize;
    for (i, ch) in trimmed[open..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    if open + i + 1 == trimmed.len() {
                        return Some((name, &trimmed[open + 1..trimmed.len() - 1]));
                    }
                    return None;
                }
            }
            _ => {}
        }
    }
    None
}
