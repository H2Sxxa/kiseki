//! WGSL shader validation, directive/binding parsing, and editor completions/highlighting.

use kiseki_core::{BindingKind, HostBindings};

use crate::session::CompileDiagnostic;
use crate::{LspCompletionItemDto, SemanticTokenDto};

/// Parses `// @atlas <id> = <symbol>` directives from a `.wgsl` shader into [`HostBindings`].
pub(crate) fn parse_wgsl_asset_bindings(source: &str) -> HostBindings {
    let mut bindings = HostBindings::new();
    for line in source.lines() {
        let trimmed = line.trim();
        let Some(comment) = trimmed.strip_prefix("//") else {
            continue;
        };
        let Some(rest) = comment.trim().strip_prefix("@atlas") else {
            continue;
        };
        let Some((lhs, rhs)) = rest.split_once('=') else {
            continue;
        };
        if let Ok(id) = lhs.trim().parse::<u32>() {
            let symbol = rhs.trim();
            if !symbol.is_empty() {
                bindings = bindings.bind(BindingKind::Asset, symbol, f64::from(id));
            }
        }
    }
    bindings
}

/// Extracts an optional `// @shader <filename>` directive from a `.dmk` source file.
pub(crate) fn parse_shader_directive(source: &str) -> Option<String> {
    for line in source.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("//") {
            let body = rest.trim();
            if let Some(target) = body.strip_prefix("@shader") {
                let name = target.trim();
                if !name.is_empty() {
                    return Some(name.to_owned());
                }
            }
        }
    }
    None
}

#[derive(Default)]
struct WgslScanState {
    brace_depth: i32,
    paren_depth: i32,
    bracket_depth: i32,
    has_vertex: bool,
    has_fragment: bool,
    has_vs_main: bool,
    has_fs_main: bool,
    in_block_comment: bool,
}

impl WgslScanState {
    fn update_delimiter(
        depth: &mut i32,
        closing: char,
        line: u32,
        col: u32,
        diags: &mut Vec<CompileDiagnostic>,
    ) {
        *depth -= 1;
        if *depth < 0 {
            diags.push(CompileDiagnostic {
                line,
                column: col,
                message: format!("unexpected closing '{closing}' in WGSL shader"),
            });
            *depth = 0;
        }
    }

    fn scan_line(&mut self, line_idx: u32, raw: &str, diags: &mut Vec<CompileDiagnostic>) {
        let bytes = raw.as_bytes();
        let mut i = 0;
        let mut code_line = String::with_capacity(raw.len());
        while i < bytes.len() {
            if self.in_block_comment {
                if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    self.in_block_comment = false;
                    i += 2;
                } else {
                    i += 1;
                }
                continue;
            }
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                break;
            }
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                self.in_block_comment = true;
                i += 2;
                continue;
            }
            let ch = bytes[i] as char;
            code_line.push(ch);
            match ch {
                '{' => self.brace_depth += 1,
                '}' => Self::update_delimiter(&mut self.brace_depth, '}', line_idx, i as u32, diags),
                '(' => self.paren_depth += 1,
                ')' => Self::update_delimiter(&mut self.paren_depth, ')', line_idx, i as u32, diags),
                '[' => self.bracket_depth += 1,
                ']' => {
                    Self::update_delimiter(&mut self.bracket_depth, ']', line_idx, i as u32, diags);
                }
                _ => {}
            }
            i += 1;
        }
        self.has_vertex |= code_line.contains("@vertex");
        self.has_fragment |= code_line.contains("@fragment");
        self.has_vs_main |= code_line.contains("fn vs_main");
        self.has_fs_main |= code_line.contains("fn fs_main");
    }

    fn finalize(&self, last_line: u32, diags: &mut Vec<CompileDiagnostic>) {
        if self.in_block_comment {
            diags.push(CompileDiagnostic {
                line: last_line,
                column: 0,
                message: "unclosed block comment '/* ... */' in WGSL shader".to_owned(),
            });
        }
        for (depth, open, close) in [
            (self.brace_depth, '{', '}'),
            (self.paren_depth, '(', ')'),
            (self.bracket_depth, '[', ']'),
        ] {
            if depth > 0 {
                diags.push(CompileDiagnostic {
                    line: last_line,
                    column: 0,
                    message: format!("unclosed '{open}' ({depth} missing '{close}') in WGSL shader"),
                });
            }
        }
        if !self.has_vertex || !self.has_vs_main {
            diags.push(CompileDiagnostic {
                line: 0,
                column: 0,
                message: "WGSL shader must define '@vertex fn vs_main(...)'".to_owned(),
            });
        }
        if !self.has_fragment || !self.has_fs_main {
            diags.push(CompileDiagnostic {
                line: 0,
                column: 0,
                message: "WGSL shader must define '@fragment fn fs_main(...)'".to_owned(),
            });
        }
    }
}

/// Runs fast structural pre-flight validation on a WGSL billboard shader.
pub(crate) fn validate_wgsl_source(source: &str) -> Vec<CompileDiagnostic> {
    let mut diags = Vec::new();
    let mut state = WgslScanState::default();
    for (line_idx, raw) in source.lines().enumerate() {
        state.scan_line(line_idx as u32, raw, &mut diags);
    }
    let last_line = source.lines().count().saturating_sub(1) as u32;
    state.finalize(last_line, &mut diags);
    diags
}

/// Returns lightweight WGSL editor completions at `(line, column)`.
pub(crate) fn wgsl_completions(source: &str, line: u32, column: u32) -> Vec<LspCompletionItemDto> {
    let line_text = source.lines().nth(line as usize).unwrap_or("");
    let col = (column as usize).min(line_text.len());
    let prefix = line_text[..col].trim_start();
    if prefix.starts_with("//") {
        if prefix.contains('@') {
            return vec![LspCompletionItemDto {
                label: "@atlas".to_owned(),
                kind: "property",
                detail: Some("// @atlas <id> = <symbol>".to_owned()),
                documentation: Some(
                    "Expose a numeric atlas branch to `.dmk` files via `extern { asset { <symbol> } }`."
                        .to_owned(),
                ),
                insert_text: Some("@atlas 8 = custom_shape".to_owned()),
            }];
        }
        return Vec::new();
    }
    let entries: &[(&str, &str, &str, &str)] = &[
        ("u_camera.cam_right.w", "variable", "f32 (sim_time)", "Current simulation time in seconds."),
        ("in.local_uv", "field", "vec2<f32>", "Local quad/capsule UV coordinates."),
        ("in.color", "field", "vec4<f32>", "Linear RGBA color from ExportInstanceAbi."),
        ("in.emissive", "field", "f32", "HDR emissive multiplier."),
        ("in.atlas_id", "field", "f32", "Resolved host atlas/asset ID."),
        ("in.dissolve", "field", "f32", "Dissolve progress in 0.0..1.0."),
        ("in.capsule_meta", "field", "vec2<f32>", "[half_len, tube_r] for capsules (tube_r < 0 for 3D rings)."),
        ("smoothstep", "function", "smoothstep(e0, e1, x)", "Hermite interpolation between e0 and e1."),
        ("clamp", "function", "clamp(x, min, max)", "Clamp value to [min, max]."),
        ("mix", "function", "mix(a, b, t)", "Linear interpolation between a and b."),
        ("length", "function", "length(v)", "Euclidean vector length."),
        ("dot", "function", "dot(a, b)", "Vector dot product."),
        ("normalize", "function", "normalize(v)", "Unit-length vector."),
        ("exp", "function", "exp(x)", "Natural exponential e^x."),
        ("vec2<f32>", "keyword", "type", "2D f32 vector."),
        ("vec3<f32>", "keyword", "type", "3D f32 vector."),
        ("vec4<f32>", "keyword", "type", "4D f32 vector."),
    ];
    entries
        .iter()
        .map(|&(label, kind, detail, doc)| LspCompletionItemDto {
            label: label.to_owned(),
            kind,
            detail: Some(detail.to_owned()),
            documentation: Some(doc.to_owned()),
            insert_text: Some(label.to_owned()),
        })
        .collect()
}

fn classify_wgsl_word(word: &str, followed_by_paren: bool) -> Option<&'static str> {
    match word {
        "fn" | "struct" | "let" | "var" | "const" | "return" | "if" | "else" | "for"
        | "while" | "loop" | "break" | "continue" | "discard" | "switch" | "case"
        | "default" => Some("keyword"),
        "f32" | "u32" | "i32" | "bool" | "vec2" | "vec3" | "vec4" | "mat4x4" | "mat3x3"
        | "array" | "uniform" => Some("built"),
        _ if followed_by_paren => Some("title"),
        _ => None,
    }
}

fn tokenize_wgsl_line(line: u32, raw: &str, out: &mut Vec<SemanticTokenDto>) {
    let bytes = raw.as_bytes();
    let to_u16 = |b: usize| raw[..b.min(raw.len())].encode_utf16().count() as u32;
    let mut i = 0;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            out.push(SemanticTokenDto {
                line,
                start_col: to_u16(i),
                end_col: to_u16(bytes.len()),
                token: "comment",
            });
            break;
        }
        if bytes[i] == b'@' {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            out.push(SemanticTokenDto {
                line,
                start_col: to_u16(start),
                end_col: to_u16(i),
                token: "attr",
            });
            continue;
        }
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.') {
                i += 1;
            }
            out.push(SemanticTokenDto {
                line,
                start_col: to_u16(start),
                end_col: to_u16(i),
                token: "number",
            });
            continue;
        }
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            if let Some(token) =
                classify_wgsl_word(&raw[start..i], i < bytes.len() && bytes[i] == b'(')
            {
                out.push(SemanticTokenDto {
                    line,
                    start_col: to_u16(start),
                    end_col: to_u16(i),
                    token,
                });
            }
            continue;
        }
        i += raw[i..].chars().next().map_or(1, char::len_utf8);
    }
}

/// Tokenizes a WGSL shader into editor semantic highlight spans.
pub(crate) fn wgsl_semantic_tokens(source: &str) -> Vec<SemanticTokenDto> {
    let mut out = Vec::new();
    for (line_idx, raw) in source.lines().enumerate() {
        tokenize_wgsl_line(line_idx as u32, raw, &mut out);
    }
    out
}
