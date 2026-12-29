//! Multi-error LSP diagnostics for `.dmk` spell cards and `.world` scenario scripts.

use std::collections::HashSet;

use kiseki_dsl::{
    CompileBudget, DslError, FsModuleResolver, compile_dmk_to_program,
    compile_dmk_to_program_with_resolver, lint_dmk, lint_module, parse_dmk_with_resolver,
};
use kiseki_world::parse_world_script_diagnostics;
use lsp_types::{Diagnostic, DiagnosticSeverity, Position, Range};

use crate::navigation::find_shot_line;

/// Computes multi-error LSP diagnostics for a `.dmk` document by running full static compilation
/// (including compile-time Lipschitz bound validation) with fault-tolerant line recovery so
/// subsequent errors in the same file are also reported accurately.
pub fn diagnose_dmk(source: &str) -> Vec<Diagnostic> {
    diagnose_dmk_with_path(source, None)
}

/// Computes multi-error LSP diagnostics for a `.dmk` document, resolving relative `use ... from`
/// imports against `file_path` on disk when provided.
pub fn diagnose_dmk_with_path(source: &str, file_path: Option<&str>) -> Vec<Diagnostic> {
    let result = match file_path {
        Some(path) => {
            let empty = std::collections::HashMap::new();
            parse_dmk_with_resolver(source, path, &empty, &FsModuleResolver)
                .and_then(|module| {
                    kiseki_dsl::lower_module(&module)?;
                    Ok(lint_module(&module))
                })
        }
        None => compile_dmk_to_program(source).map(|_| lint_dmk(source).unwrap_or_default()),
    };
    match result {
        Ok(warnings) => warnings
            .into_iter()
            .map(|w| {
                let line = w.line.saturating_sub(1) as u32;
                let width = source
                    .lines()
                    .nth(line as usize)
                    .map_or(1, |s| s.len() as u32)
                    .max(1);
                Diagnostic {
                    range: Range::new(Position::new(line, 0), Position::new(line, width)),
                    severity: Some(DiagnosticSeverity::WARNING),
                    source: Some("kiseki-dsl".to_string()),
                    message: w.message,
                    ..Diagnostic::default()
                }
            })
            .collect(),
        Err(err) => recover_dmk_diagnostics_with_path(source, err, file_path),
    }
}

/// Maps an existing compiler error without recompiling the editor buffer.
pub fn dmk_diagnostic(source: &str, err: &DslError) -> Diagnostic {
    let line = error_line_zero_based(err, source);
    let width = source
        .lines()
        .nth(line as usize)
        .map_or(1, |s| s.len() as u32)
        .max(1);
    let message = match err.hint() {
        Some(hint) => format!("{err} ({hint})"),
        None => err.to_string(),
    };
    Diagnostic {
        range: Range::new(Position::new(line, 0), Position::new(line, width)),
        severity: Some(DiagnosticSeverity::ERROR),
        source: Some("kiseki-dsl".to_string()),
        message,
        ..Diagnostic::default()
    }
}

/// Continues recovery from the first failure after interactive typing has stopped.
pub fn recover_dmk_diagnostics(source: &str, error: DslError) -> Vec<Diagnostic> {
    recover_dmk_diagnostics_with_path(source, error, None)
}

fn recover_dmk_diagnostics_with_path(
    source: &str,
    mut error: DslError,
    file_path: Option<&str>,
) -> Vec<Diagnostic> {
    const MAX_ERRORS: usize = 16;
    let mut lines: Vec<_> = source.lines().collect();
    let mut seen_lines = HashSet::new();
    let mut diagnostics = Vec::new();
    let mut candidate = source.to_owned();
    let empty = std::collections::HashMap::new();
    loop {
        let diagnostic = dmk_diagnostic(&candidate, &error);
        let line = diagnostic.range.start.line;
        if !seen_lines.insert(line) {
            break;
        }
        diagnostics.push(diagnostic);
        if diagnostics.len() == MAX_ERRORS {
            break;
        }
        let Some(slot) = lines.get_mut(line as usize) else {
            break;
        };
        let Some(replacement) = recovery_placeholder_for_line(slot) else {
            break;
        };
        *slot = replacement;
        candidate = lines.join("\n");
        let next_res = match file_path {
            Some(path) => compile_dmk_to_program_with_resolver(
                &candidate,
                path,
                CompileBudget::default(),
                &empty,
                &FsModuleResolver,
            ),
            None => compile_dmk_to_program(&candidate),
        };
        match next_res {
            Ok(_) => break,
            Err(next) => error = next,
        }
    }
    diagnostics.sort_by_key(|d| d.range.start.line);
    diagnostics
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
        | DslError::UnknownBehavior { line, .. }
        | DslError::DuplicateBehavior { line, .. }
        | DslError::TriggerConflict { line, .. }
        | DslError::UnknownAsset { line, .. }
        | DslError::UnknownAnchor { line, .. }
        | DslError::UnknownTag { line, .. }
        | DslError::UnknownEmitter { line, .. }
        | DslError::DuplicateEmitter { line, .. }
        | DslError::DuplicateMain { line, .. }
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
        Some("    color: rgb(255, 255, 255)")
    } else if trimmed.starts_with("emissive:") {
        Some("    emissive: 1.0")
    } else {
        Some("// recovered")
    }
}
