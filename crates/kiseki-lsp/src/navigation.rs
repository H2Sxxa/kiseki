//! Go-to-definition and shared source symbol/block inspection helpers for `kiseki-lsp`.

use kiseki_dsl::ast::{DmkModule, EmitterDecl, ShotDecl};
use kiseki_dsl::parse_dmk;
use tower_lsp::lsp_types::{Location, Position, Range, Url};

/// Enclosing `.dmk` block kind at a given line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BlockKind {
    TopLevel,
    Shot,
    Emitter,
    Repeat,
    Spell,
    Phase,
    Bindings,
    Requires,
}

/// Enclosing `.world` block kind at a given line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorldBlockKind {
    TopLevel,
    World,
    Entity,
    At,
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
    let mut stack: Vec<BlockKind> = Vec::new();
    for (idx, raw) in source.lines().enumerate() {
        if idx > target_line {
            break;
        }
        let trimmed = raw.split("//").next().unwrap_or(raw).trim();
        if idx == target_line {
            break;
        }
        if trimmed.ends_with('{') {
            let kind = if trimmed.starts_with("shot ") {
                BlockKind::Shot
            } else if trimmed.starts_with("emitter ") {
                BlockKind::Emitter
            } else if trimmed.starts_with("repeat ") {
                BlockKind::Repeat
            } else if trimmed.starts_with("spell ") {
                BlockKind::Spell
            } else if trimmed.starts_with("phase ") {
                BlockKind::Phase
            } else if trimmed.starts_with("bindings") {
                BlockKind::Bindings
            } else if trimmed.starts_with("requires") {
                BlockKind::Requires
            } else {
                stack.last().copied().unwrap_or(BlockKind::TopLevel)
            };
            stack.push(kind);
        } else if trimmed == "}" {
            stack.pop();
        }
    }
    stack.last().copied().unwrap_or(BlockKind::TopLevel)
}

pub(crate) fn enclosing_world_block_kind(source: &str, target_line: usize) -> WorldBlockKind {
    let mut stack: Vec<WorldBlockKind> = Vec::new();
    for (idx, raw) in source.lines().enumerate() {
        if idx >= target_line {
            break;
        }
        let trimmed = raw.split("//").next().unwrap_or(raw).trim();
        if trimmed.ends_with('{') {
            let kind = if trimmed.starts_with("world ") {
                WorldBlockKind::World
            } else if trimmed.starts_with("entity ") {
                WorldBlockKind::Entity
            } else if trimmed.starts_with("at ") {
                WorldBlockKind::At
            } else {
                stack.last().copied().unwrap_or(WorldBlockKind::TopLevel)
            };
            stack.push(kind);
        } else if trimmed == "}" {
            stack.pop();
        }
    }
    stack.last().copied().unwrap_or(WorldBlockKind::TopLevel)
}

pub(crate) fn extract_imported_assets(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_import_asset_brace = false;
    let mut in_bindings = false;

    for raw in source.lines() {
        let trimmed = raw.split("//").next().unwrap_or(raw).trim();
        if trimmed.is_empty() {
            continue;
        }
        if in_import_asset_brace {
            let body = if let Some(before) = trimmed.strip_suffix('}') {
                in_import_asset_brace = false;
                before
            } else {
                trimmed
            };
            push_asset_csv(body, &mut out);
            continue;
        }
        if in_bindings {
            if trimmed == "}" {
                in_bindings = false;
                continue;
            }
            let lhs = trimmed.split('=').next().unwrap_or(trimmed);
            let parts: Vec<&str> = lhs.split_whitespace().collect();
            if parts.len() == 3 && parts[1] == "asset" {
                push_unique(&mut out, parts[2]);
            }
            continue;
        }
        if trimmed == "bindings {" || trimmed.starts_with("bindings{") {
            in_bindings = true;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("import ") {
            let rest = rest.trim();
            if let Some(after_asset) = rest.strip_prefix("asset")
                && (after_asset.starts_with(char::is_whitespace) || after_asset.starts_with('{'))
            {
                let after = after_asset.trim();
                if let Some(after_brace) = after.strip_prefix('{') {
                    if let Some(inner) = after_brace.strip_suffix('}') {
                        push_asset_csv(inner, &mut out);
                    } else {
                        push_asset_csv(after_brace, &mut out);
                        in_import_asset_brace = true;
                    }
                } else if let Some(sym) = after.split('=').next().map(str::trim)
                    && !sym.is_empty()
                {
                    push_unique(&mut out, sym);
                }
            }
        }
    }
    out
}

fn push_asset_csv(csv: &str, out: &mut Vec<String>) {
    for item in csv.split(',') {
        let sym = item.split('=').next().unwrap_or(item).trim();
        if !sym.is_empty() && !sym.contains(char::is_whitespace) {
            push_unique(out, sym);
        }
    }
}

fn push_unique(out: &mut Vec<String>, value: &str) {
    if !out.iter().any(|existing| existing == value) {
        out.push(value.to_owned());
    }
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
