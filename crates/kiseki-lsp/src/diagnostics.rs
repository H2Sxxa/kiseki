//! Multi-error LSP diagnostics for `.dmk` spell cards and `.world` scenario scripts.

use std::collections::HashSet;

use kiseki_dsl::{DslError, compile_dmk_to_program};
use kiseki_world::parse_world_script_diagnostics;
use tower_lsp::lsp_types::{Diagnostic, DiagnosticSeverity, Position, Range};

use crate::navigation::find_shot_line;

/// Computes multi-error LSP diagnostics for a `.dmk` document by running full static compilation
/// (including compile-time Lipschitz bound validation) with fault-tolerant line recovery so
/// subsequent errors in the same file are also reported accurately.
pub fn diagnose_dmk(source: &str) -> Vec<Diagnostic> {
    const MAX_ERRORS: usize = 16;

    let orig_lines: Vec<&str> = source.lines().collect();
    let mut working_lines: Vec<String> = orig_lines.iter().map(|l| (*l).to_owned()).collect();
    let mut seen_lines = HashSet::<u32>::new();
    let mut diags = Vec::new();

    for _ in 0..MAX_ERRORS {
        let candidate = working_lines.join("\n");
        match compile_dmk_to_program(&candidate) {
            Ok(_) => break,
            Err(err) => {
                let line_0 = error_line_zero_based(&err, &candidate);
                if !seen_lines.insert(line_0) {
                    break;
                }
                let line_len = orig_lines
                    .get(line_0 as usize)
                    .map_or(1, |l| l.len() as u32)
                    .max(1);
                let message = match err.hint() {
                    Some(hint) => format!("{err} ({hint})"),
                    None => err.to_string(),
                };
                diags.push(Diagnostic {
                    range: Range::new(Position::new(line_0, 0), Position::new(line_0, line_len)),
                    severity: Some(DiagnosticSeverity::ERROR),
                    source: Some("kiseki-dsl".to_string()),
                    message,
                    ..Diagnostic::default()
                });

                if let Some(slot) = working_lines.get_mut(line_0 as usize) {
                    if let Some(replacement) = recovery_placeholder_for_line(slot) {
                        *slot = replacement.to_owned();
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
    }

    diags.sort_by_key(|d| d.range.start.line);
    diags
}

/// Computes multi-error LSP diagnostics for a `.world` scenario document.
pub fn diagnose_world(source: &str) -> Vec<Diagnostic> {
    match parse_world_script_diagnostics(source) {
        Ok(_) => Vec::new(),
        Err(errs) => errs
            .into_iter()
            .map(|err| {
                let line_0 = err.line().saturating_sub(1) as u32;
                let line_len = source
                    .lines()
                    .nth(line_0 as usize)
                    .map_or(1, |l| l.len() as u32)
                    .max(1);
                Diagnostic {
                    range: Range::new(Position::new(line_0, 0), Position::new(line_0, line_len)),
                    severity: Some(DiagnosticSeverity::ERROR),
                    source: Some("kiseki-world".to_string()),
                    message: err.message().to_owned(),
                    ..Diagnostic::default()
                }
            })
            .collect(),
    }
}

fn error_line_zero_based(err: &DslError, source: &str) -> u32 {
    match err {
        DslError::Parse { line, .. }
        | DslError::UnknownShot { line, .. }
        | DslError::DuplicateShot { line, .. }
        | DslError::UnknownAsset { line, .. }
        | DslError::UnknownAnchor { line, .. }
        | DslError::UnknownTag { line, .. }
        | DslError::UnknownEmitter { line, .. }
        | DslError::DuplicateEmitter { line, .. }
        | DslError::DuplicateSpell { line, .. }
        | DslError::BudgetExceeded { line, .. } => line.saturating_sub(1) as u32,
        DslError::MissingField { shot, .. } => find_shot_line(source, shot).unwrap_or(0),
        DslError::Ir(_) => source
            .lines()
            .enumerate()
            .find(|(_, l)| l.trim_start().starts_with("sdf:"))
            .map_or(0, |(idx, _)| idx as u32),
    }
}

fn recovery_placeholder_for_line(line: &str) -> Option<&'static str> {
    let trimmed = line.split("//").next().unwrap_or(line).trim();
    if trimmed.is_empty() || trimmed.contains('{') || trimmed.contains('}') {
        return None;
    }
    if trimmed.starts_with("trajectory:") {
        Some("    trajectory: static(0.0, 0.0, 0.0)")
    } else if trimmed.starts_with("sdf:") {
        Some("    sdf: sphere(0.1)")
    } else if trimmed.starts_with("lifetime:") {
        Some("    lifetime: 1.0")
    } else if trimmed.starts_with("radius:") {
        Some("    radius: 0.1")
    } else if trimmed.starts_with("color:") {
        Some("    color: 1.0, 1.0, 1.0, 1.0")
    } else if trimmed.starts_with("emissive:") {
        Some("    emissive: 1.0")
    } else if trimmed.starts_with("atlas:") {
        Some("    atlas: 0")
    } else if trimmed.starts_with("duration:") {
        Some("    duration: 1.0")
    } else {
        Some("// recovered")
    }
}
