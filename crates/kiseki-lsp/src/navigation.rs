//! Go-to-definition and shared source symbol/block inspection helpers for `kiseki-lsp`.

use kiseki_dsl::ast::{DmkModule, EmitterDecl, ShotDecl};
use kiseki_dsl::parse_dmk;
use lsp_types::{Location, Position, Range, Url};

/// Enclosing `.world` block kind at a given line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorldBlockKind {
    TopLevel,
    World,
    Entity,
    At,
}

/// Resolves Go-to-Definition for a `shot`, `behavior`, `emitter`, `fn`, or `let` identifier at `position`.
pub fn goto_definition_dmk(source: &str, uri: &Url, position: Position) -> Option<Location> {
    let word = word_at_position(source, position)?;
    let decl_line = if let Ok(module) = parse_dmk(source)
        && let Some(line) = find_shot(&module, &word)
            .map(|s| s.line)
            .or_else(|| find_emitter(&module, &word).map(|e| e.line))
    {
        line
    } else {
        find_dmk_decl_line(source, &word)?
    };
    let line_0 = decl_line.saturating_sub(1) as u32;
    let line_text = source.lines().nth(line_0 as usize).unwrap_or("");
    let col_start = line_text.find(&word).unwrap_or(0) as u32;
    let col_end = col_start + word.len() as u32;
    Some(Location {
        uri: uri.clone(),
        range: Range::new(Position::new(line_0, col_start), Position::new(line_0, col_end)),
    })
}

/// Finds the 1-based declaration line for a `shot`, `behavior`, `emitter`, `fn`, or `let` symbol in source text.
pub(crate) fn find_dmk_decl_line(source: &str, symbol: &str) -> Option<usize> {
    for (idx, raw) in source.lines().enumerate() {
        let trimmed = raw.split("//").next().unwrap_or(raw).trim();
        for kw in ["shot ", "behavior ", "emitter ", "fn ", "let "] {
            if let Some(rest) = trimmed.strip_prefix(kw) {
                let ident = rest
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .next()
                    .unwrap_or("");
                if ident == symbol {
                    return Some(idx + 1);
                }
            }
        }
    }
    None
}

/// Finds the signature line of a `fn <name>(...) = <expr>`, `let <name> = <expr>`,
/// `shot <name>(...)`, `behavior <name>(...)`, or `emitter <name>(...)` declaration.
pub(crate) fn find_dmk_decl_header(source: &str, keyword: &str, symbol: &str) -> Option<String> {
    let prefix = format!("{keyword} ");
    for raw in source.lines() {
        let trimmed = raw.split("//").next().unwrap_or(raw).trim();
        if let Some(rest) = trimmed.strip_prefix(&prefix) {
            let ident = rest
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .next()
                .unwrap_or("");
            if ident == symbol {
                return Some(trimmed.trim_end_matches('{').trim().to_owned());
            }
        }
    }
    None
}

/// Finds a parameter declaration (`name` or `name = default`) inside `main(...)`.
pub(crate) fn find_main_param_decl(source: &str, symbol: &str) -> Option<String> {
    for raw in source.lines() {
        let trimmed = raw.split("//").next().unwrap_or(raw).trim();
        if let Some(rest) = trimmed.strip_prefix("main(")
            && let Some(params_str) = rest.split(')').next()
        {
            for item in params_str.split(',') {
                let item = item.trim();
                let name = item.split('=').next().unwrap_or(item).trim();
                if name == symbol {
                    return Some(item.to_owned());
                }
            }
        }
    }
    None
}

/// Finds which `extern` contract kind (`asset`, `anchor`, `material`, `tag`) declares `symbol`.
pub(crate) fn find_extern_symbol_kind(source: &str, symbol: &str) -> Option<&'static str> {
    let mut in_extern = false;
    let mut current_section: Option<&'static str> = None;

    for raw in source.lines() {
        let trimmed = raw.split("//").next().unwrap_or(raw).trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == "extern {" {
            in_extern = true;
            continue;
        }
        if !in_extern {
            continue;
        }
        if let Some(sec) = current_section {
            let body = if let Some(before) = trimmed.strip_suffix('}') {
                current_section = None;
                before
            } else {
                trimmed
            };
            if csv_contains_symbol(body, symbol) {
                return Some(sec);
            }
            continue;
        }
        if trimmed == "}" {
            in_extern = false;
            continue;
        }
        for (kw, label) in [
            ("asset", "asset"),
            ("anchor", "anchor"),
            ("material", "material"),
            ("tag", "tag"),
        ] {
            if let Some(after) = trimmed.strip_prefix(kw)
                && (after.starts_with(char::is_whitespace) || after.starts_with('{'))
                && let Some(after_brace) = after.trim().strip_prefix('{')
            {
                if let Some(inner) = after_brace.strip_suffix('}') {
                    if csv_contains_symbol(inner, symbol) {
                        return Some(label);
                    }
                } else {
                    if csv_contains_symbol(after_brace, symbol) {
                        return Some(label);
                    }
                    current_section = Some(label);
                }
            }
        }
    }
    None
}

fn csv_contains_symbol(csv: &str, symbol: &str) -> bool {
    csv.split(',').any(|item| {
        let sym = item.split('=').next().unwrap_or(item).trim();
        sym == symbol
    })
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

pub(crate) fn extract_block_names(source: &str, keyword: &str) -> Vec<String> {
    let prefix = format!("{keyword} ");
    let mut names = Vec::new();
    for raw in source.lines() {
        let trimmed = raw.trim();
        if let Some(rest) = trimmed.strip_prefix(&prefix).and_then(|s| s.strip_suffix('{')) {
            let lhs = rest.split(':').next().unwrap_or(rest).trim();
            let name = lhs.split('(').next().unwrap_or(lhs).trim();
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
