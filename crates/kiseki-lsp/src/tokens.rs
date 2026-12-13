//! Shared semantic tokenizer for `.dmk` and `.world` documents.
//!
//! Single source of truth for syntax highlighting across `kiseki-lsp` and `kiseki-studio`.

/// Supported declarative languages handled by `kiseki-lsp`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LanguageKind {
    /// Spell card script (`.dmk`).
    Dmk,
    /// Programmable world scenario script (`.world`).
    World,
}

/// Semantic token category mapped to editor theme highlight palettes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SemanticTokenKind {
    /// Line comment (`// ...`).
    Comment,
    /// Language keyword (`shot`, `emitter`, `spell`, `world`, `solid`, `at`, etc.).
    Keyword,
    /// Quoted string literal or `@world` target path.
    String,
    /// Numeric literal.
    Number,
    /// Declared symbol name (`shot <name>`, `world <name>`, `entity <name>`, etc.).
    Title,
    /// Field or named argument key preceding `:`.
    Attr,
    /// Built-in trajectory, SDF, or world geometry primitive.
    Built,
}

impl SemanticTokenKind {
    /// Lowercase token tag compatible with editor semantic highlight themes.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Comment => "comment",
            Self::Keyword => "keyword",
            Self::String => "string",
            Self::Number => "number",
            Self::Title => "title",
            Self::Attr => "attr",
            Self::Built => "built",
        }
    }
}

/// Zero-based line/column semantic token span.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SemanticTokenSpan {
    /// 0-based line index.
    pub line: u32,
    /// 0-based inclusive start column (UTF-16 / ASCII char index).
    pub start_col: u32,
    /// 0-based exclusive end column.
    pub end_col: u32,
    /// Semantic token classification.
    pub kind: SemanticTokenKind,
}

/// Tokenizes `.dmk` or `.world` source into semantic highlight spans.
pub fn semantic_tokens(source: &str, lang: LanguageKind) -> Vec<SemanticTokenSpan> {
    let mut out = Vec::new();
    for (line_idx, line) in source.lines().enumerate() {
        let line0 = line_idx as u32;
        let bytes = line.as_bytes();
        let len = bytes.len();
        let mut i = 0usize;
        let mut expect_decl_title = false;

        while i < len {
            let b = bytes[i];
            if b == b' ' || b == b'\t' || b == b'\r' {
                i += 1;
                continue;
            }

            // Line comment (with special highlighting for `// @world <target>`)
            if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
                let rest = &line[i..];
                if let Some(at_rel) = rest.find("@world") {
                    let after_at = &rest[at_rel + "@world".len()..];
                    let trimmed_after = after_at.trim_start();
                    let target_len = trimmed_after
                        .split_whitespace()
                        .next()
                        .map_or(0, str::len);
                    let at_start = i + at_rel;
                    let at_end = at_start + "@world".len();
                    if at_start > i {
                        out.push(span(line0, i, at_start, SemanticTokenKind::Comment));
                    }
                    out.push(span(line0, at_start, at_end, SemanticTokenKind::Keyword));
                    if target_len > 0 {
                        let ws = after_at.len() - trimmed_after.len();
                        let t_start = at_end + ws;
                        let t_end = t_start + target_len;
                        out.push(span(line0, t_start, t_end, SemanticTokenKind::String));
                        if t_end < len {
                            out.push(span(line0, t_end, len, SemanticTokenKind::Comment));
                        }
                    } else if at_end < len {
                        out.push(span(line0, at_end, len, SemanticTokenKind::Comment));
                    }
                } else {
                    out.push(span(line0, i, len, SemanticTokenKind::Comment));
                }
                break;
            }

            // String literal
            if b == b'"' {
                let start = i;
                i += 1;
                while i < len && bytes[i] != b'"' {
                    if bytes[i] == b'\\' && i + 1 < len {
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                if i < len {
                    i += 1;
                }
                out.push(span(line0, start, i, SemanticTokenKind::String));
                expect_decl_title = false;
                continue;
            }

            // Numeric literal
            if b.is_ascii_digit() || (b == b'-' && i + 1 < len && bytes[i + 1].is_ascii_digit()) {
                let start = i;
                if b == b'-' {
                    i += 1;
                }
                while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                    i += 1;
                }
                out.push(span(line0, start, i, SemanticTokenKind::Number));
                expect_decl_title = false;
                continue;
            }

            // Identifier / keyword / builtin / attribute / declaration title
            if b.is_ascii_alphabetic() || b == b'_' {
                let start = i;
                i += 1;
                while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let word = &line[start..i];
                let mut look = i;
                while look < len && bytes[look] == b' ' {
                    look += 1;
                }
                let followed_by_colon = look < len && bytes[look] == b':';

                if expect_decl_title {
                    out.push(span(line0, start, i, SemanticTokenKind::Title));
                    expect_decl_title = false;
                } else if is_keyword(word, lang) {
                    out.push(span(line0, start, i, SemanticTokenKind::Keyword));
                    if is_decl_head(word, lang) {
                        expect_decl_title = true;
                    }
                } else if followed_by_colon {
                    out.push(span(line0, start, i, SemanticTokenKind::Attr));
                } else if is_builtin(word, lang) {
                    out.push(span(line0, start, i, SemanticTokenKind::Built));
                }
                continue;
            }

            expect_decl_title = false;
            i += 1;
        }
    }
    out
}

fn span(line: u32, start: usize, end: usize, kind: SemanticTokenKind) -> SemanticTokenSpan {
    SemanticTokenSpan {
        line,
        start_col: start as u32,
        end_col: end as u32,
        kind,
    }
}

fn is_keyword(word: &str, lang: LanguageKind) -> bool {
    match lang {
        LanguageKind::Dmk => matches!(
            word,
            "shot"
                | "emitter"
                | "spell"
                | "phase"
                | "emit"
                | "alt"
                | "repeat"
                | "ring"
                | "fan"
                | "spiral"
                | "point"
                | "import"
                | "bindings"
                | "requires"
                | "required"
                | "optional"
                | "anchor"
                | "asset"
                | "material"
                | "parameter"
                | "tag"
                | "let"
        ),
        LanguageKind::World => matches!(
            word,
            "world"
                | "solid"
                | "remove"
                | "voxel_box"
                | "voxel_clear"
                | "entity"
                | "at"
                | "split"
                | "kill"
                | "spawn_origin"
                | "anchor"
        ),
    }
}

fn is_decl_head(word: &str, lang: LanguageKind) -> bool {
    match lang {
        LanguageKind::Dmk => matches!(word, "shot" | "emitter" | "spell" | "phase"),
        LanguageKind::World => matches!(word, "world" | "entity" | "solid"),
    }
}

fn is_builtin(word: &str, lang: LanguageKind) -> bool {
    match lang {
        LanguageKind::Dmk => matches!(
            word,
            "static"
                | "linear"
                | "arc"
                | "accel"
                | "spline"
                | "sphere"
                | "capsule"
                | "union"
                | "smooth_union"
                | "domain_scale"
                | "output_scale"
                | "warp"
        ),
        LanguageKind::World => matches!(
            word,
            "box" | "sphere" | "capsule" | "plane" | "nearest" | "aim" | "radius"
        ),
    }
}
