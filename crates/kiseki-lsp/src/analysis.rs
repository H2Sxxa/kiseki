//! Stateless `.dmk` analysis helpers powering `kiseki-lsp` diagnostics, completions,
//! hover info, and go-to-definition.

use kiseki_dsl::ast::{DmkModule, EmitterDecl, ShotDecl, TrajectoryExpr};
use kiseki_dsl::{DslError, compile_dmk_to_program, lower_and_validate_sdf, parse_dmk};
use tower_lsp::lsp_types::{
    CompletionItem, CompletionItemKind, Diagnostic, DiagnosticSeverity, Documentation, Hover,
    HoverContents, InsertTextFormat, Location, MarkupContent, MarkupKind, Position, Range, Url,
};

/// Computes LSP diagnostics for a `.dmk` document by running full static compilation
/// (including compile-time Lipschitz bound validation).
pub fn diagnose_dmk(source: &str) -> Vec<Diagnostic> {
    match compile_dmk_to_program(source) {
        Ok(_) => Vec::new(),
        Err(err) => {
            let line_0 = error_line_zero_based(&err, source);
            let line_len = source
                .lines()
                .nth(line_0 as usize)
                .map_or(1, |l| l.len() as u32)
                .max(1);
            let message = match err.hint() {
                Some(hint) => format!("{err}\n{hint}"),
                None => err.to_string(),
            };
            vec![Diagnostic {
                range: Range::new(Position::new(line_0, 0), Position::new(line_0, line_len)),
                severity: Some(DiagnosticSeverity::ERROR),
                source: Some("kiseki-dsl".to_string()),
                message,
                ..Diagnostic::default()
            }]
        }
    }
}

/// Computes context-aware completion items at `position` inside `source`.
pub fn complete_dmk(source: &str, position: Position) -> Vec<CompletionItem> {
    let line_text = source.lines().nth(position.line as usize).unwrap_or("");
    let col = (position.character as usize).min(line_text.len());
    let prefix = line_text[..col].trim_start();

    let declared_shots = extract_shot_names(source);

    // Inside `trajectory:` value position
    if prefix.starts_with("trajectory:") {
        return vec![
            snippet_item(
                "linear",
                "linear(${1:0}, ${2:0}, ${3:0}; ${4:6.0}, ${5:0.0}, ${6:0.0})",
                "Constant-velocity linear trajectory",
            ),
            snippet_item(
                "accel",
                "accel(${1:0}, ${2:0}, ${3:0}; ${4:4.0}, ${5:2.0}, ${6:0.0}; ${7:0.0}, ${8:-2.0}, ${9:0.0})",
                "Constant-acceleration parabolic trajectory",
            ),
            snippet_item(
                "static",
                "static(${1:0}, ${2:0}, ${3:0})",
                "Stationary point trajectory",
            ),
            snippet_item(
                "arc",
                "arc(${1:0}, ${2:0}, ${3:0}; ${4:3.0}; ${5:0.0}; ${6:90.0}; ${7:0.0})",
                "Closed-form circular/helical orbital arc trajectory",
            ),
            snippet_item(
                "spline",
                "spline((${1:0}, ${2:0}, ${3:0}), (${4:2}, ${5:1.5}, ${6:0}), (${7:4}, ${8:0}, ${9:0}); ${10:2.0})",
                "Controlled short-horizon C1 cubic Hermite spline chain",
            ),
        ];
    }

    // Inside `sdf:` value position
    if prefix.starts_with("sdf:") {
        return vec![
            snippet_item("sphere", "sphere(${1:0.25})", "Exact sphere SDF (L = 1.0)"),
            snippet_item(
                "capsule",
                "capsule(${1:0}, ${2:0}, ${3:0}; ${4:0}, ${5:0.8}, ${6:0}; ${7:0.15})",
                "Exact capsule SDF (L = 1.0)",
            ),
            snippet_item(
                "union",
                "union(${1:sphere(0.2)}, ${2:sphere(0.2)})",
                "CSG union min(a, b) — L = max(L_a, L_b)",
            ),
            snippet_item(
                "smooth_union",
                "smooth_union(${1:sphere(0.2)}, ${2:capsule(0, 0, 0; 0, 0.6, 0; 0.15)}, ${3:0.1})",
                "Polynomial smooth-min — L = max(L_a, L_b)",
            ),
            snippet_item(
                "domain_scale",
                "domain_scale(${1:sphere(0.25)}, ${2:0.5})",
                "Uncompensated domain scale — L = L_child / factor",
            ),
            snippet_item(
                "output_scale",
                "output_scale(${1:sphere(0.25)}, ${2:1.5})",
                "Output scale — L = L_child * factor",
            ),
            snippet_item(
                "warp",
                "warp(${1:sphere(0.25)}, bound: ${2:2.0})",
                "Opaque warp requiring explicit conservative Lipschitz bound",
            ),
        ];
    }

    // Inside `alt(...)` or `emit(...)` -> offer declared shot names
    if prefix.starts_with("alt(") || prefix.starts_with("emit(") {
        return declared_shots
            .into_iter()
            .map(|name| CompletionItem {
                label: name,
                kind: Some(CompletionItemKind::REFERENCE),
                detail: Some("Declared shot template".to_string()),
                ..CompletionItem::default()
            })
            .collect();
    }

    // Inside `emit <emitter>` inside a spell phase -> offer declared emitter names
    if prefix.starts_with("emit ") {
        return extract_block_names(source, "emitter")
            .into_iter()
            .map(|name| CompletionItem {
                label: name,
                kind: Some(CompletionItemKind::REFERENCE),
                detail: Some("Declared emitter".to_string()),
                ..CompletionItem::default()
            })
            .collect();
    }

    match enclosing_block_kind(source, position.line as usize) {
        BlockKind::Shot => vec![
            snippet_item(
                "trajectory",
                "trajectory: linear(${1:0}, ${2:0}, ${3:0}; ${4:6.0}, ${5:0.0}, ${6:0.0})",
                "Closed-form trajectory primitive",
            ),
            snippet_item("sdf", "sdf: sphere(${1:0.25})", "3D SDF hitbox expression"),
            snippet_item("lifetime", "lifetime: ${1:5.0}", "Natural lifetime in seconds"),
            snippet_item("radius", "radius: ${1:0.25}", "Optional explicit bounding radius"),
            snippet_item(
                "color",
                "color: ${1:1.0}, ${2:0.2}, ${3:0.3}, ${4:1.0}",
                "Base linear RGBA color",
            ),
            snippet_item("emissive", "emissive: ${1:1.5}", "Base emissive intensity"),
            snippet_item("atlas", "atlas: ${1:0}", "Texture atlas identifier"),
        ],
        BlockKind::Repeat => {
            let mut items = vec![
                snippet_item(
                    "alt",
                    "alt(${1:shot_a}, ${2:shot_b})",
                    "Alternating branches folded onto shared templates",
                ),
                snippet_item("emit", "emit(${1:shot_a})", "Single-template ring emission"),
            ];
            for name in declared_shots {
                items.push(CompletionItem {
                    label: name,
                    kind: Some(CompletionItemKind::REFERENCE),
                    detail: Some("Declared shot template".to_string()),
                    ..CompletionItem::default()
                });
            }
            items
        }
        BlockKind::TopLevel => vec![
            snippet_item(
                "shot",
                "shot ${1:orb} {\n    trajectory: linear(0, 0, 0; 6.0, 0.0, 0.0)\n    sdf: sphere(0.25)\n    lifetime: 5.0\n    color: 1.0, 0.25, 0.35, 1.0\n    emissive: 1.8\n    atlas: 1\n}",
                "Declare a reusable shot template",
            ),
            snippet_item(
                "emitter",
                "emitter ${1:ring_burst} {\n    repeat ${2:24} ring(radius: ${3:1.2}, phase: 0.0) {\n        emit(${4:orb})\n    }\n}",
                "Declare a reusable timed emission unit",
            ),
            snippet_item(
                "spell",
                "spell ${1:boss_card} {\n    duration: ${2:12.0}\n    phase ${3:opening} {\n        emit ${4:ring_burst}(at: 0.0, repeat: 4, every: 0.5, phase_step: 7.5)\n    }\n}",
                "Declare a top-level spell timeline",
            ),
            snippet_item(
                "bindings",
                "bindings {\n    required asset ${1:bullet_mesh}\n    optional parameter ${2:difficulty} = 1.0\n}",
                "Declare static resource and parameter contracts",
            ),
            snippet_item(
                "requires",
                "requires {\n    tag(${1:player})\n}",
                "Declare required host snapshot entity tags",
            ),
            snippet_item(
                "repeat ring",
                "repeat ${1:32} ring(radius: ${2:1.2}, phase: 0.0, t_birth: ${3:0.0}, group: 1, mask: 2) {\n    alt(${4:orb})\n}",
                "Emit a folded circular ring pattern",
            ),
            snippet_item(
                "repeat fan",
                "repeat ${1:9} fan(spread: ${2:90.0}, radius: ${3:1.0}, phase: ${4:-45.0}, t_birth: 0.0) {\n    emit(${5:orb})\n}",
                "Emit an angular fan pattern",
            ),
            snippet_item(
                "repeat spiral",
                "repeat ${1:32} spiral(turns: ${2:2.0}, radius_start: 0.5, radius_end: 3.0, dt: 0.04, t_birth: 0.0) {\n    emit(${3:orb})\n}",
                "Emit a time-staggered spiral pattern",
            ),
            snippet_item(
                "repeat point",
                "repeat 1 point(x: 0.0, y: 0.0, z: 0.0, yaw: 0.0, t_birth: 0.0) {\n    emit(${1:orb})\n}",
                "Emit a single point shot",
            ),
        ],
    }
}

/// Computes hover markdown for the identifier under `position` (showing derived Lipschitz bound).
pub fn hover_dmk(source: &str, position: Position) -> Option<Hover> {
    let word = word_at_position(source, position)?;
    let module = parse_dmk(source).ok()?;

    if let Some(shot) = find_shot(&module, &word) {
        let lipschitz_str = match lower_and_validate_sdf(&shot.sdf) {
            Ok(validated) => {
                format!(
                    "`L <= {:.4}` (statically proven)",
                    validated.lipschitz_bound().value()
                )
            }
            Err(err) => format!("**invalid** ({err})"),
        };
        let traj_kind = match shot.trajectory {
            TrajectoryExpr::Static { .. } => "Static",
            TrajectoryExpr::Linear { .. } => "Linear",
            TrajectoryExpr::ConstantAcceleration { .. } => "ConstantAcceleration",
            TrajectoryExpr::CircularArc { .. } => "CircularArc",
            TrajectoryExpr::Spline { .. } => "CubicHermite Spline",
        };

        let markdown = format!(
            "### shot `{}`\n\n- **Trajectory**: `{}`\n- **Lipschitz Bound**: {}\n- **Lifetime**: `{:.2}s`\n- **Emissive**: `{:.2}` (atlas `{}`)",
            shot.name, traj_kind, lipschitz_str, shot.lifetime, shot.emissive, shot.atlas_id
        );

        return Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value: markdown,
            }),
            range: None,
        });
    }

    if let Some(emitter) = find_emitter(&module, &word) {
        let total_per_wave: u32 = emitter.emissions.iter().map(|e| e.count).sum();
        let markdown = format!(
            "### emitter `{}`\n\n- **Patterns**: `{}`\n- **Instances per wave**: `{}`",
            emitter.name,
            emitter.emissions.len(),
            total_per_wave
        );
        return Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value: markdown,
            }),
            range: None,
        });
    }

    None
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

#[derive(Clone, Copy, PartialEq)]
enum BlockKind {
    TopLevel,
    Shot,
    Repeat,
}

fn enclosing_block_kind(source: &str, target_line: usize) -> BlockKind {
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

fn extract_shot_names(source: &str) -> Vec<String> {
    extract_block_names(source, "shot")
}

fn extract_block_names(source: &str, keyword: &str) -> Vec<String> {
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

fn find_shot<'a>(module: &'a DmkModule, name: &str) -> Option<&'a ShotDecl> {
    module.shots.iter().find(|s| s.name == name)
}

fn find_emitter<'a>(module: &'a DmkModule, name: &str) -> Option<&'a EmitterDecl> {
    module.emitters.iter().find(|e| e.name == name)
}

fn word_at_position(source: &str, position: Position) -> Option<String> {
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

fn error_line_zero_based(err: &DslError, source: &str) -> u32 {
    match err {
        DslError::Parse { line, .. }
        | DslError::UnknownShot { line, .. }
        | DslError::DuplicateShot { line, .. }
        | DslError::UnknownEmitter { line, .. }
        | DslError::DuplicateEmitter { line, .. }
        | DslError::DuplicateSpell { line, .. }
        | DslError::BudgetExceeded { line, .. } => line.saturating_sub(1) as u32,
        DslError::MissingField { shot, .. } => find_shot_line(source, shot).unwrap_or(0),
        DslError::Ir(_) => {
            // Anchor IR/Lipschitz failures on the first `sdf:` line when possible.
            source
                .lines()
                .enumerate()
                .find(|(_, l)| l.trim_start().starts_with("sdf:"))
                .map_or(0, |(idx, _)| idx as u32)
        }
    }
}

fn find_shot_line(source: &str, shot_name: &str) -> Option<u32> {
    let needle = format!("shot {shot_name}");
    source
        .lines()
        .enumerate()
        .find(|(_, l)| l.trim_start().starts_with(&needle))
        .map(|(idx, _)| idx as u32)
}

fn snippet_item(label: &str, insert_text: &str, doc: &str) -> CompletionItem {
    CompletionItem {
        label: label.to_string(),
        kind: Some(CompletionItemKind::SNIPPET),
        insert_text: Some(insert_text.to_string()),
        insert_text_format: Some(InsertTextFormat::SNIPPET),
        documentation: Some(Documentation::String(doc.to_string())),
        ..CompletionItem::default()
    }
}
