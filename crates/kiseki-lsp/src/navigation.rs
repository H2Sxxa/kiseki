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

/// Resolved Go-to-Definition target for workspace-embedded editors (such as Kiseki Studio).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefinitionTarget {
    /// Normalized path of the target `.dmk` file (matches `current_path` for same-file hits).
    pub file_path: String,
    /// 0-based target line number.
    pub line: u32,
    /// 0-based target column number.
    pub col: u32,
}

/// Resolves Go-to-Definition for a `.dmk` symbol or quoted `use ... from "..."` path using a
/// [`kiseki_dsl::ModuleResolver`] (works identically on desktop disk and WASM in-memory workspaces).
pub fn resolve_definition_dmk(
    source: &str,
    current_path: &str,
    position: Position,
    resolver: &dyn kiseki_dsl::ModuleResolver,
) -> Option<DefinitionTarget> {
    if let Some(import_spec) = use_path_at_position(source, position)
        && let Ok((resolved_path, _)) = resolver.resolve(current_path, &import_spec)
    {
        return Some(DefinitionTarget {
            file_path: resolved_path,
            line: 0,
            col: 0,
        });
    }

    let word = word_at_position(source, position)?;
    let local_line = if let Ok(module) = parse_dmk(source)
        && let Some(line) = find_shot(&module, &word)
            .map(|s| s.line)
            .or_else(|| find_emitter(&module, &word).map(|e| e.line))
    {
        Some(line)
    } else {
        find_dmk_decl_line(source, &word)
    };
    if let Some(decl_line) = local_line {
        let line_0 = decl_line.saturating_sub(1) as u32;
        let line_text = source.lines().nth(line_0 as usize).unwrap_or("");
        let col = line_text.find(&word).unwrap_or(0) as u32;
        return Some(DefinitionTarget {
            file_path: current_path.replace('\\', "/"),
            line: line_0,
            col,
        });
    }

    for (syms, import_spec) in extract_use_imports(source) {
        let matches_sym = match &syms {
            None => true,
            Some(list) => list.iter().any(|s| s == &word),
        };
        if !matches_sym {
            continue;
        }
        let Ok((resolved_path, mod_src)) = resolver.resolve(current_path, &import_spec) else {
            continue;
        };
        if let Some(decl_line) = find_dmk_decl_line(&mod_src, &word) {
            let line_0 = decl_line.saturating_sub(1) as u32;
            let line_text = mod_src.lines().nth(line_0 as usize).unwrap_or("");
            let col = line_text.find(&word).unwrap_or(0) as u32;
            return Some(DefinitionTarget {
                file_path: resolved_path,
                line: line_0,
                col,
            });
        }
    }
    None
}

/// Resolves Go-to-Definition for a `shot`, `behavior`, `emitter`, `fn`, or `let` identifier at
/// `position`, including symbols imported via `use ... from "./..."` and clicking on the quoted
/// import path itself.
pub fn goto_definition_dmk(source: &str, uri: &Url, position: Position) -> Option<Location> {
    // 1. Clicking directly on a quoted import path in `use ... from "./path"` jumps to that file.
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(import_spec) = use_path_at_position(source, position)
        && let Ok(current_path) = uri.to_file_path()
        && let Ok(resolved) = kiseki_dsl::normalize_import_path(
            &current_path.to_string_lossy().replace('\\', "/"),
            &import_spec,
        )
        && std::path::Path::new(&resolved).exists()
        && let Ok(target_uri) = Url::from_file_path(&resolved)
    {
        return Some(Location {
            uri: target_uri,
            range: Range::new(Position::new(0, 0), Position::new(0, 0)),
        });
    }

    let word = word_at_position(source, position)?;
    let local_line = if let Ok(module) = parse_dmk(source)
        && let Some(line) = find_shot(&module, &word)
            .map(|s| s.line)
            .or_else(|| find_emitter(&module, &word).map(|e| e.line))
    {
        Some(line)
    } else {
        find_dmk_decl_line(source, &word)
    };

    if let Some(decl_line) = local_line {
        let line_0 = decl_line.saturating_sub(1) as u32;
        let line_text = source.lines().nth(line_0 as usize).unwrap_or("");
        let col_start = line_text.find(&word).unwrap_or(0) as u32;
        let col_end = col_start + word.len() as u32;
        return Some(Location {
            uri: uri.clone(),
            range: Range::new(Position::new(line_0, col_start), Position::new(line_0, col_end)),
        });
    }

    // 2. Cross-file resolution for symbols imported via `use ... from "./..."`.
    #[cfg(not(target_arch = "wasm32"))]
    {
        let current_path = uri.to_file_path().ok()?;
        let current_path_str = current_path.to_string_lossy().replace('\\', "/");
        for (syms, import_spec) in extract_use_imports(source) {
            let matches_sym = match &syms {
                None => true,
                Some(list) => list.iter().any(|s| s == &word),
            };
            if !matches_sym {
                continue;
            }
            let Ok(resolved) = kiseki_dsl::normalize_import_path(&current_path_str, &import_spec)
            else {
                continue;
            };
            let Ok(mod_src) = std::fs::read_to_string(&resolved) else {
                continue;
            };
            if let Some(decl_line) = find_dmk_decl_line(&mod_src, &word)
                && let Ok(target_uri) = Url::from_file_path(&resolved)
            {
                let line_0 = decl_line.saturating_sub(1) as u32;
                let line_text = mod_src.lines().nth(line_0 as usize).unwrap_or("");
                let col_start = line_text.find(&word).unwrap_or(0) as u32;
                let col_end = col_start + word.len() as u32;
                return Some(Location {
                    uri: target_uri,
                    range: Range::new(
                        Position::new(line_0, col_start),
                        Position::new(line_0, col_end),
                    ),
                });
            }
        }
    }
    None
}

/// Extracts `(None /* wildcard */ | Some(symbols), import_path)` pairs from all `use ... from "..."`
/// statements in `source` (including multi-line `use { ... } from "..."`).
pub(crate) fn extract_use_imports(source: &str) -> Vec<(Option<Vec<String>>, String)> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut in_use = false;
    for raw in source.lines() {
        let trimmed = raw.split("//").next().unwrap_or(raw).trim();
        if trimmed.is_empty() {
            continue;
        }
        if !in_use {
            if trimmed.starts_with("use ") {
                buf.clear();
                buf.push_str(trimmed);
                if trimmed.contains(" from ") {
                    if let Some(parsed) = parse_use_import_line(&buf) {
                        out.push(parsed);
                    }
                    buf.clear();
                } else {
                    in_use = true;
                }
            }
        } else {
            buf.push(' ');
            buf.push_str(trimmed);
            if trimmed.contains(" from ") {
                if let Some(parsed) = parse_use_import_line(&buf) {
                    out.push(parsed);
                }
                buf.clear();
                in_use = false;
            }
        }
    }
    out
}

fn parse_use_import_line(stmt: &str) -> Option<(Option<Vec<String>>, String)> {
    let rest = stmt.strip_prefix("use ")?.trim();
    let (lhs, rhs) = rest.rsplit_once(" from ")?;
    let path = rhs.trim().strip_prefix('"')?.strip_suffix('"')?.trim();
    if path.is_empty() {
        return None;
    }
    let lhs = lhs.trim();
    if lhs == "*" {
        return Some((None, path.to_owned()));
    }
    if let Some(inner) = lhs.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
        let syms: Vec<String> = inner
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        return Some((Some(syms), path.to_owned()));
    }
    Some((Some(vec![lhs.to_owned()]), path.to_owned()))
}

fn use_path_at_position(source: &str, position: Position) -> Option<String> {
    let line = source.lines().nth(position.line as usize)?;
    let col = (position.character as usize).min(line.len());
    let from_idx = line.find(" from ")?;
    let after_from = &line[from_idx + 6..];
    let q_start_rel = after_from.find('"')?;
    let q_start = from_idx + 6 + q_start_rel;
    let q_end_rel = line[q_start + 1..].find('"')?;
    let q_end = q_start + 1 + q_end_rel;
    if col >= q_start && col <= q_end {
        Some(line[q_start + 1..q_end].to_owned())
    } else {
        None
    }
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
