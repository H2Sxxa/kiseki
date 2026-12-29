//! Structured rich hover documentation for `.dmk` spell cards and `.world` scenario scripts.
//!
//! All built-in call, named-parameter, and keyword hover metadata is sourced directly from
//! `kiseki_dsl::spec` and `kiseki_world::spec` (single source of truth).

use kiseki_dsl::ast::TrajectoryExpr;
use kiseki_dsl::{lower_and_validate_sdf, parse_dmk};
use lsp_types::{Hover, HoverContents, MarkupContent, MarkupKind, Position};

use crate::catalog::{find_call, find_keyword};
use crate::navigation::{
    extract_block_names, extract_solid_names, find_dmk_decl_header, find_emitter,
    find_extern_symbol_kind, find_main_param_decl, find_shot, word_at_position,
};
use crate::tokens::LanguageKind;

/// Structured rich hover documentation card shared between VS Code Markdown and Kiseki Studio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichHoverDoc {
    /// Category badge (e.g. `"Trajectory"`, `"SDF"`, `"Shot"`, `"Collider"`).
    pub badge: String,
    /// Monospace signature header (e.g. `"accel(origin: (ox, oy, oz), vel: (vx, vy, vz), acc: (ax, ay, az))"`).
    pub signature: String,
    /// Concise human-readable description.
    pub summary: String,
    /// Parameter or metadata rows `(name, description)`.
    pub params: Vec<(String, String)>,
    /// Optional code example.
    pub example: Option<String>,
}

impl RichHoverDoc {
    /// Formats this structured doc as clean Markdown for external LSP clients (VS Code).
    pub fn to_markdown(&self) -> String {
        let mut out = format!("```kiseki\n{}\n```\n\n{}", self.signature, self.summary);
        if !self.params.is_empty() {
            out.push_str("\n\n");
            for (k, v) in &self.params {
                out.push_str(&format!("- `{k}` — {v}\n"));
            }
        }
        if let Some(ex) = &self.example {
            out.push_str(&format!("\n```kiseki\n{ex}\n```"));
        }
        out
    }
}

/// Computes structured rich hover documentation for `.dmk` at `position`.
pub fn rich_hover_dmk(source: &str, position: Position) -> Option<RichHoverDoc> {
    rich_hover_dmk_with_path(source, position, None)
}

/// Computes structured rich hover documentation for `.dmk` at `position`, resolving imported
/// `use ... from "./..."` symbols against `file_path` on disk when provided.
pub fn rich_hover_dmk_with_path(
    source: &str,
    position: Position,
    file_path: Option<&str>,
) -> Option<RichHoverDoc> {
    match file_path {
        Some(path) => {
            rich_hover_dmk_with_resolver(source, path, position, &kiseki_dsl::FsModuleResolver)
        }
        None => rich_hover_dmk_inner(source, None, position, None),
    }
}

/// Computes structured rich hover documentation for `.dmk` at `position`, resolving imported
/// `use ... from "./..."` symbols via `resolver` (works on both desktop and WASM).
pub fn rich_hover_dmk_with_resolver(
    source: &str,
    current_path: &str,
    position: Position,
    resolver: &dyn kiseki_dsl::ModuleResolver,
) -> Option<RichHoverDoc> {
    rich_hover_dmk_inner(source, Some(current_path), position, Some(resolver))
}

fn rich_hover_dmk_inner(
    source: &str,
    file_path: Option<&str>,
    position: Position,
    resolver: Option<&dyn kiseki_dsl::ModuleResolver>,
) -> Option<RichHoverDoc> {
    if let Some((call_name, param_name)) = enclosing_call_param(source, position)
        && let Some(spec) = find_call(LanguageKind::Dmk, &call_name)
        && let Some(param) = spec.find_param(&param_name)
    {
        return Some(spec.param_rich_hover(param));
    }

    let word = word_at_position(source, position)?;

    if let Ok(module) = parse_dmk(source) {
        if let Some(shot) = find_shot(&module, &word) {
            let lipschitz_str = match lower_and_validate_sdf(&shot.sdf) {
                Ok(validated) => format!(
                    "L <= {:.4} (statically proven)",
                    validated.lipschitz_bound().value()
                ),
                Err(err) => format!("invalid ({err})"),
            };
            let traj_kind = match shot.trajectory {
                TrajectoryExpr::Static { .. } => "Static",
                TrajectoryExpr::Linear { .. } => "Linear",
                TrajectoryExpr::ConstantAcceleration { .. } => "ConstantAcceleration",
                TrajectoryExpr::CircularArc { .. } => "CircularArc",
                TrajectoryExpr::Spline { .. } => "CubicHermite Spline",
            };
            return Some(RichHoverDoc {
                badge: "Shot".to_owned(),
                signature: format!("shot `{}`", shot.name),
                summary: "Reusable projectile template compiled into immutable .kir records."
                    .to_owned(),
                params: vec![
                    ("trajectory".to_owned(), traj_kind.to_owned()),
                    ("lipschitz".to_owned(), lipschitz_str),
                    ("lifetime".to_owned(), format!("{:.2}s", shot.lifetime)),
                    (
                        "emissive".to_owned(),
                        match &shot.asset_symbol {
                            Some(sym) => format!("{:.2} (asset `{sym}`)", shot.emissive),
                            None => format!("{:.2}", shot.emissive),
                        },
                    ),
                ],
                example: None,
            });
        }

        if let Some(emitter) = find_emitter(&module, &word) {
            let total_per_wave: u32 = emitter.emissions.iter().map(|e| e.count).sum();
            return Some(RichHoverDoc {
                badge: "Emitter".to_owned(),
                signature: format!("emitter `{}`", emitter.name),
                summary: "Reusable emission pattern scheduled inside spell phases.".to_owned(),
                params: vec![
                    ("patterns".to_owned(), format!("{}", emitter.emissions.len())),
                    ("units / wave".to_owned(), format!("{total_per_wave}")),
                ],
                example: Some(format!(
                    "emit({}, at: 0.0, repeat: 3, every: 1.0)",
                    emitter.name
                )),
            });
        }
    }

    if let Some(sig) = find_dmk_decl_header(source, "shot", &word) {
        return Some(RichHoverDoc {
            badge: "Shot Template".to_owned(),
            signature: sig,
            summary: "Parameterized static projectile blueprint instantiated at compile time."
                .to_owned(),
            params: Vec::new(),
            example: None,
        });
    }
    if let Some(sig) = find_dmk_decl_header(source, "emitter", &word) {
        return Some(RichHoverDoc {
            badge: "Emitter Template".to_owned(),
            signature: sig,
            summary: "Parameterized spatial emission formation scheduled inside `main` or `phase`."
                .to_owned(),
            params: Vec::new(),
            example: None,
        });
    }
    if let Some(sig) = find_dmk_decl_header(source, "behavior", &word) {
        return Some(RichHoverDoc {
            badge: "Behavior".to_owned(),
            signature: sig,
            summary: "Reusable event-driven trigger template composable via `b1 + b2` and `shot with behavior`."
                .to_owned(),
            params: Vec::new(),
            example: Some(format!("my_shot with {word}")),
        });
    }
    if let Some(sig) = find_dmk_decl_header(source, "fn", &word) {
        return Some(RichHoverDoc {
            badge: "Formula".to_owned(),
            signature: sig,
            summary: "Pure compile-time scalar or 3D vector formula function.".to_owned(),
            params: Vec::new(),
            example: None,
        });
    }
    if let Some(sig) = find_dmk_decl_header(source, "let", &word) {
        return Some(RichHoverDoc {
            badge: "Constant".to_owned(),
            signature: sig,
            summary: "Compile-time value binding declared in this `.dmk` file.".to_owned(),
            params: Vec::new(),
            example: None,
        });
    }
    if let Some(param_decl) = find_main_param_decl(source, &word) {
        return Some(RichHoverDoc {
            badge: "Main Parameter".to_owned(),
            signature: format!("main({param_decl})"),
            summary: "Load-time scalar parameter exposed in the `.kir` BindingManifest. Overridable via host API or `// @param`."
                .to_owned(),
            params: Vec::new(),
            example: Some(format!("// @param {word} 1.0")),
        });
    }
    if let Some(kind) = find_extern_symbol_kind(source, &word) {
        let badge = match kind {
            "asset" => "Extern Asset",
            "anchor" => "Extern Anchor",
            "material" => "Extern Material",
            "tag" => "Extern Tag",
            _ => "Extern",
        };
        return Some(RichHoverDoc {
            badge: badge.to_owned(),
            signature: format!("extern {{ {kind} {{ {word} }} }}"),
            summary: format!(
                "Host-resolved `{kind}` contract declared in `extern {{ ... }}` and recorded in the `.kir` BindingManifest."
            ),
            params: Vec::new(),
            example: None,
        });
    }

    if let Some(spec) = find_call(LanguageKind::Dmk, &word) {
        return Some(spec.to_rich_hover());
    }
    if let Some(kw) = find_keyword(LanguageKind::Dmk, &word) {
        return Some(kw.to_rich_hover());
    }
    // Cross-file hover lookup for symbols imported via `use ... from "./..."`.
    if let (Some(cur_path), Some(mod_resolver)) = (file_path, resolver) {
        for (syms, import_spec) in crate::navigation::extract_use_imports(source) {
            let matches = match &syms {
                None => true,
                Some(list) => list.iter().any(|s| s == &word),
            };
            if !matches {
                continue;
            }
            let Ok((_, mod_src)) = mod_resolver.resolve(cur_path, &import_spec) else {
                continue;
            };
            for (kw, badge) in [
                ("let", "Imported Binding"),
                ("fn", "Imported Function"),
                ("shot", "Imported Shot"),
                ("behavior", "Imported Behavior"),
                ("emitter", "Imported Emitter"),
            ] {
                if let Some(header) = find_dmk_decl_header(&mod_src, kw, &word) {
                    return Some(RichHoverDoc {
                        badge: badge.to_owned(),
                        signature: header,
                        summary: format!("Imported from `\"{import_spec}\"`."),
                        params: Vec::new(),
                        example: None,
                    });
                }
            }
        }
    }
    None
}

/// Computes LSP Markdown hover for `.dmk` with optional file path for cross-file imports.
pub fn hover_dmk_with_path(
    source: &str,
    position: Position,
    file_path: Option<&str>,
) -> Option<Hover> {
    rich_hover_dmk_with_path(source, position, file_path).map(|doc| Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value: doc.to_markdown(),
        }),
        range: None,
    })
}

/// Computes structured rich hover documentation for `.world` at `position`.
pub fn rich_hover_world(source: &str, position: Position) -> Option<RichHoverDoc> {
    if let Some((call_name, param_name)) = enclosing_call_param(source, position)
        && let Some(spec) = find_call(LanguageKind::World, &call_name)
        && let Some(param) = spec.find_param(&param_name)
    {
        return Some(spec.param_rich_hover(param));
    }

    let word = word_at_position(source, position)?;

    if extract_block_names(source, "entity").iter().any(|n| n == &word) {
        return Some(RichHoverDoc {
            badge: "Entity".to_owned(),
            signature: format!("entity {word}"),
            summary:
                "Analytical f64 world entity usable as spawn_origin, anchor, split, or kill target."
                    .to_owned(),
            params: Vec::new(),
            example: Some(format!("spawn_origin: {word}")),
        });
    }

    if extract_solid_names(source).iter().any(|n| n == &word) {
        return Some(RichHoverDoc {
            badge: "Solid".to_owned(),
            signature: format!("solid {word}"),
            summary: "Named analytical 3D SDF collider active in the composite environment."
                .to_owned(),
            params: Vec::new(),
            example: Some(format!("at 5.00 {{ remove {word} }}")),
        });
    }

    if let Some(spec) = find_call(LanguageKind::World, &word) {
        return Some(spec.to_rich_hover());
    }
    find_keyword(LanguageKind::World, &word).map(|kw| kw.to_rich_hover())
}

/// Computes hover markdown for `.dmk` at `position`.
pub fn hover_dmk(source: &str, position: Position) -> Option<Hover> {
    let doc = rich_hover_dmk(source, position)?;
    Some(Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value: doc.to_markdown(),
        }),
        range: None,
    })
}

/// Computes hover markdown for `.world` at `position`.
pub fn hover_world(source: &str, position: Position) -> Option<Hover> {
    let doc = rich_hover_world(source, position)?;
    Some(Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value: doc.to_markdown(),
        }),
        range: None,
    })
}

/// If `position` lies on a named-argument label (`name:`) inside a call `callee(...)`,
/// returns `(callee, name)`. Supports multi-line calls and `.world` colon-call syntax (`arc: (...)`).
fn enclosing_call_param(source: &str, position: Position) -> Option<(String, String)> {
    let line_idx = position.line as usize;
    let col_utf16 = position.character as usize;

    let mut line_start = 0usize;
    let mut cur_line = 0usize;
    for (idx, b) in source.bytes().enumerate() {
        if cur_line == line_idx {
            break;
        }
        if b == b'\n' {
            cur_line += 1;
            line_start = idx + 1;
        }
    }
    if cur_line != line_idx {
        return None;
    }
    let line_end = source[line_start..]
        .find('\n')
        .map(|o| line_start + o)
        .unwrap_or(source.len());
    let line_str = &source[line_start..line_end];

    let mut utf16 = 0usize;
    let mut cursor = line_start;
    for (off, ch) in line_str.char_indices() {
        if utf16 >= col_utf16 {
            cursor = line_start + off;
            break;
        }
        utf16 += ch.len_utf16();
        cursor = line_start + off + ch.len_utf8();
    }

    let bytes = source.as_bytes();
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

    let mut start = cursor.min(bytes.len());
    if start == bytes.len() || !is_ident(bytes[start]) {
        if start > line_start && is_ident(bytes[start - 1]) {
            start -= 1;
        } else {
            return None;
        }
    }
    while start > line_start && is_ident(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = start;
    while end < line_end && is_ident(bytes[end]) {
        end += 1;
    }
    if start == end {
        return None;
    }
    let param_name = &source[start..end];

    // Confirm this identifier is a named argument label (`param_name:`).
    let mut after = end;
    while after < line_end && (bytes[after] == b' ' || bytes[after] == b'\t') {
        after += 1;
    }
    if after >= line_end || bytes[after] != b':' {
        return None;
    }

    // Walk backward to find the enclosing unmatched `(`.
    let mut depth_paren = 0i32;
    let mut depth_bracket = 0i32;
    let mut open_paren = None;
    let mut i = start;
    while i > 0 {
        i -= 1;
        match bytes[i] {
            b')' => depth_paren += 1,
            b'(' => {
                if depth_paren == 0 {
                    open_paren = Some(i);
                    break;
                }
                depth_paren -= 1;
            }
            b']' => depth_bracket += 1,
            b'[' => depth_bracket -= 1,
            b'{' | b'}' if depth_paren == 0 && depth_bracket == 0 => return None,
            _ => {}
        }
    }
    let open = open_paren?;

    // Extract the callee identifier immediately before `(`.
    let mut c_end = open;
    while c_end > 0 && matches!(bytes[c_end - 1], b' ' | b'\t' | b'\r' | b'\n' | b':') {
        c_end -= 1;
    }
    let mut c_start = c_end;
    while c_start > 0 && is_ident(bytes[c_start - 1]) {
        c_start -= 1;
    }
    if c_start == c_end {
        return None;
    }
    let callee = &source[c_start..c_end];

    // Check whether this call is a phase `emit <target>(...)` wave schedule.
    let mut p_end = c_start;
    while p_end > 0 && matches!(bytes[p_end - 1], b' ' | b'\t') {
        p_end -= 1;
    }
    let mut p_start = p_end;
    while p_start > 0 && is_ident(bytes[p_start - 1]) {
        p_start -= 1;
    }
    let effective_callee = if p_start < p_end && &source[p_start..p_end] == "emit" {
        "emit"
    } else {
        callee
    };

    Some((effective_callee.to_owned(), param_name.to_owned()))
}
