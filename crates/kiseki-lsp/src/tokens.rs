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
        let mut expect_import_kind = false;
        let mut after_on = false;
        let push_span = |out: &mut Vec<SemanticTokenSpan>,
                         start_b: usize,
                         end_b: usize,
                         kind: SemanticTokenKind| {
            out.push(span(
                line0,
                byte_to_utf16_col(line, start_b),
                byte_to_utf16_col(line, end_b),
                kind,
            ));
        };

        while i < len {
            let b = bytes[i];
            if b == b' ' || b == b'\t' || b == b'\r' {
                i += 1;
                continue;
            }

            // Line comment (with special highlighting for Studio `// @...` directives)
            if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
                let rest = &line[i..];
                let directive = ["@world", "@shader", "@texture", "@param", "@tag", "@anchor"]
                    .into_iter()
                    .find_map(|tag| rest.find(tag).map(|rel| (tag, rel)));
                if let Some((tag, at_rel)) = directive {
                    let after_at = &rest[at_rel + tag.len()..];
                    let trimmed_after = after_at.trim_start();
                    let target_len = trimmed_after
                        .split_whitespace()
                        .next()
                        .map_or(0, str::len);
                    let at_start = i + at_rel;
                    let at_end = at_start + tag.len();
                    if at_start > i {
                        push_span(&mut out, i, at_start, SemanticTokenKind::Comment);
                    }
                    push_span(&mut out, at_start, at_end, SemanticTokenKind::Keyword);
                    if target_len > 0 {
                        let ws = after_at.len() - trimmed_after.len();
                        let t_start = at_end + ws;
                        let t_end = t_start + target_len;
                        push_span(&mut out, t_start, t_end, SemanticTokenKind::String);
                        if t_end < len {
                            push_span(&mut out, t_end, len, SemanticTokenKind::Comment);
                        }
                    } else if at_end < len {
                        push_span(&mut out, at_end, len, SemanticTokenKind::Comment);
                    }
                } else {
                    push_span(&mut out, i, len, SemanticTokenKind::Comment);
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
                push_span(&mut out, start, i, SemanticTokenKind::String);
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
                push_span(&mut out, start, i, SemanticTokenKind::Number);
                expect_decl_title = false;
                continue;
            }

            // Annotation (`@pose(...)`)
            if b == b'@' && lang == LanguageKind::Dmk {
                let start = i;
                i += 1;
                while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                push_span(&mut out, start, i, SemanticTokenKind::Keyword);
                expect_decl_title = false;
                expect_import_kind = false;
                after_on = false;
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
                    push_span(&mut out, start, i, SemanticTokenKind::Title);
                    expect_decl_title = false;
                    expect_import_kind = false;
                    after_on = false;
                } else if expect_import_kind
                    && lang == LanguageKind::Dmk
                    && is_dmk_import_kind(word)
                {
                    push_span(&mut out, start, i, SemanticTokenKind::Keyword);
                    expect_import_kind = false;
                    after_on = false;
                } else if after_on
                    && lang == LanguageKind::Dmk
                    && matches!(word, "wall_hit" | "spawn")
                {
                    push_span(&mut out, start, i, SemanticTokenKind::Built);
                    after_on = false;
                } else if followed_by_colon {
                    push_span(&mut out, start, i, SemanticTokenKind::Attr);
                    expect_import_kind = false;
                    after_on = false;
                } else if is_keyword(word, lang) {
                    push_span(&mut out, start, i, SemanticTokenKind::Keyword);
                    expect_decl_title = is_decl_head(word, lang);
                    expect_import_kind = lang == LanguageKind::Dmk && word == "extern";
                    after_on = lang == LanguageKind::Dmk && word == "on";
                } else if is_builtin(word, lang) {
                    push_span(&mut out, start, i, SemanticTokenKind::Built);
                    expect_import_kind = false;
                    after_on = false;
                } else {
                    expect_import_kind = false;
                    after_on = false;
                }
                continue;
            }

            expect_decl_title = false;
            expect_import_kind = false;
            after_on = false;
            i += line[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    out
}

fn byte_to_utf16_col(line: &str, byte_idx: usize) -> usize {
    let clamped = byte_idx.min(line.len());
    line[..clamped].encode_utf16().count()
}

fn span(line: u32, start: usize, end: usize, kind: SemanticTokenKind) -> SemanticTokenSpan {
    SemanticTokenSpan {
        line,
        start_col: start as u32,
        end_col: end as u32,
        kind,
    }
}

fn is_dmk_import_kind(word: &str) -> bool {
    matches!(
        word,
        "asset" | "material" | "param" | "parameter" | "anchor" | "tag"
    )
}

fn is_keyword(word: &str, lang: LanguageKind) -> bool {
    match lang {
        LanguageKind::Dmk => matches!(
            word,
            "let"
                | "fn"
                | "extern"
                | "shot"
                | "behavior"
                | "emitter"
                | "main"
                | "phase"
                | "for"
                | "in"
                | "if"
                | "else"
                | "true"
                | "false"
                | "repeat"
                | "emit"
                | "alt"
                | "with"
                | "on"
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
        LanguageKind::Dmk => matches!(
            word,
            "let" | "fn" | "shot" | "behavior" | "emitter" | "phase"
        ),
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
                | "wave"
                | "sphere"
                | "capsule"
                | "beam"
                | "union"
                | "smooth_union"
                | "domain_scale"
                | "output_scale"
                | "warp"
                | "ring"
                | "fan"
                | "spiral"
                | "point"
                | "line"
                | "polygon"
                | "star"
                | "helix"
                | "grid"
                | "enter"
                | "exit"
                | "time"
                | "spell_time"
                | "spawn"
                | "wall_hit"
                | "stop"
                | "speed"
                | "speed_scale"
                | "omega"
                | "omega_scale"
                | "reflect"
                | "homing"
                | "burst"
                | "turn"
                | "color"
                | "emissive"
                | "scale"
                | "scale_rate"
                | "kill"
                | "reset"
                | "cycle"
                | "envelope"
                | "rgb"
                | "rgba"
                | "hsv"
                | "hsva"
                | "hex"
                | "sin"
                | "cos"
                | "tan"
                | "sin_deg"
                | "cos_deg"
                | "tan_deg"
                | "atan2"
                | "pow"
                | "sqrt"
                | "lerp"
                | "clamp"
                | "smoothstep"
                | "fract"
                | "sign"
                | "len"
                | "norm"
                | "dot"
                | "cross"
                | "rad"
                | "deg"
                | "hash"
                | "hash01"
        ),
        LanguageKind::World => matches!(
            word,
            "box" | "sphere" | "capsule" | "plane" | "nearest" | "aim" | "radius"
        ),
    }
}
