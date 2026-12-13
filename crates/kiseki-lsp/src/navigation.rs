//! Go-to-definition and shared source symbol/block inspection helpers for `kiseki-lsp`.

use kiseki_dsl::ast::{DmkModule, EmitterDecl, ShotDecl};
use kiseki_dsl::parse_dmk;
use tower_lsp::lsp_types::{Location, Position, Range, Url};

/// Enclosing `.dmk` block kind at a given line.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlockKind {
    TopLevel,
    Shot,
    Repeat,
}

/// Resolves Go-to-Definition for a `shot` or `emitter` identifier at `position`.
pub fn goto_definition_dmk(source: &str, uri: &Url, position: Position) -> Option<Location> {
    let word = word_at_position(source, position)?;
    let module = parse_dmk(source).ok()?;
    let (decl_line, decl_name) = if let Some(shot) = find_shot(&module, &word) {
        (shot.line, shot.name.as_str())
    } else {
        let emitter = find_emitter(&module, &word)?;
        (emitter.line, emitter.name.as_str())
    };
    let line_0 = decl_line.saturating_sub(1) as u32;
    let line_text = source.lines().nth(line_0 as usize).unwrap_or("");
    let col_start = line_text.find(decl_name).unwrap_or(0) as u32;
    let col_end = col_start + decl_name.len() as u32;
    Some(Location {
        uri: uri.clone(),
        range: Range::new(Position::new(line_0, col_start), Position::new(line_0, col_end)),
    })
}

pub(crate) fn enclosing_block_kind(source: &str, target_line: usize) -> BlockKind {
    let mut current = BlockKind::TopLevel;
    for (idx, raw) in source.lines().enumerate() {
        if idx > target_line {
            break;
        }
        let trimmed = raw.trim();
        if trimmed.starts_with("shot ") && trimmed.ends_with('{') {
            current = BlockKind::Shot;
        } else if trimmed.starts_with("repeat ") && trimmed.ends_with('{') {
            current = BlockKind::Repeat;
        } else if trimmed == "}" {
            current = BlockKind::TopLevel;
        }
    }
    current
}

pub(crate) fn extract_shot_names(source: &str) -> Vec<String> {
    extract_block_names(source, "shot")
}

pub(crate) fn extract_block_names(source: &str, keyword: &str) -> Vec<String> {
    let prefix = format!("{keyword} ");
    let mut names = Vec::new();
    for raw in source.lines() {
        let trimmed = raw.trim();
        if let Some(rest) = trimmed.strip_prefix(&prefix).and_then(|s| s.strip_suffix('{')) {
            let name = rest.trim();
            if !name.is_empty() && !name.contains(char::is_whitespace) {
                names.push(name.to_string());
            }
        }
    }
    names
}

pub(crate) fn extract_solid_names(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in source.lines() {
        let trimmed = raw.split("//").next().unwrap_or(raw).trim();
        if let Some(rest) = trimmed.strip_prefix("solid ")
            && let Some((name, _)) = rest.split_once('=')
        {
            let name = name.trim();
            if !name.is_empty() && !out.iter().any(|existing| existing == name) {
                out.push(name.to_owned());
            }
        }
    }
    out
}

pub(crate) fn find_shot<'a>(module: &'a DmkModule, name: &str) -> Option<&'a ShotDecl> {
    module.shots.iter().find(|s| s.name == name)
}

pub(crate) fn find_emitter<'a>(module: &'a DmkModule, name: &str) -> Option<&'a EmitterDecl> {
    module.emitters.iter().find(|e| e.name == name)
}

pub(crate) fn find_shot_line(source: &str, shot_name: &str) -> Option<u32> {
    let needle = format!("shot {shot_name}");
    source
        .lines()
        .enumerate()
        .find(|(_, l)| l.trim_start().starts_with(&needle))
        .map(|(idx, _)| idx as u32)
}

pub(crate) fn word_at_position(source: &str, position: Position) -> Option<String> {
    let line = source.lines().nth(position.line as usize)?;
    let bytes = line.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let idx = (position.character as usize).min(bytes.len().saturating_sub(1));
    if !is_ident_byte(bytes[idx]) {
        return None;
    }
    let mut start = idx;
    while start > 0 && is_ident_byte(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = idx;
    while end + 1 < bytes.len() && is_ident_byte(bytes[end + 1]) {
        end += 1;
    }
    Some(line[start..=end].to_string())
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}
