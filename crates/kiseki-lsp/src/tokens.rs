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
    let mut extern_brace_depth = 0usize;
    let mut in_use_stmt = false;
    let mut use_brace_depth = 0usize;
    let mut after_list_dot = false;
    let mut after_dot = false;
    let declared_syms = collect_declared_symbols(source, lang);
    let declared_params = if lang == LanguageKind::Dmk {
        collect_dmk_param_names(source)
    } else {
        std::collections::HashSet::new()
    };

    for (line_idx, line) in source.lines().enumerate() {
        let line0 = line_idx as u32;
        let bytes = line.as_bytes();
        let len = bytes.len();
        let mut i = 0usize;
        let mut expect_decl_title = false;
        let mut expect_import_kind = false;
        let mut after_on = false;
        let mut in_shot_header = false;
        let mut in_pose_parens = false;
        let mut can_open_decl_params = false;
        let mut in_decl_params = false;
        let mut decl_param_in_type = false;
        let mut decl_param_in_default = false;
        let mut decl_param_depth = 0usize;
        let mut in_type_annotation = false;
        let mut in_let_lhs = false;
        let mut expect_enum_value = false;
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

            // Line comment (with structured highlighting for Studio `// @...` directives)
            if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
                let rest = &line[i..];
                let directive = ["@world", "@shader", "@texture", "@param", "@tag", "@anchor"]
                    .into_iter()
                    .find_map(|tag| rest.find(tag).map(|rel| (tag, rel)));
                if let Some((tag, at_rel)) = directive {
                    let at_start = i + at_rel;
                    let at_end = at_start + tag.len();
                    if at_start > i {
                        push_span(&mut out, i, at_start, SemanticTokenKind::Comment);
                    }
                    push_span(&mut out, at_start, at_end, SemanticTokenKind::Keyword);
                    let mut cursor = at_end;
                    let mut arg_idx = 0usize;
                    while cursor < len {
                        while cursor < len && bytes[cursor].is_ascii_whitespace() {
                            cursor += 1;
                        }
                        if cursor >= len {
                            break;
                        }
                        let tok_start = cursor;
                        while cursor < len && !bytes[cursor].is_ascii_whitespace() {
                            cursor += 1;
                        }
                        let tok = &line[tok_start..cursor];
                        let kind = match (tag, arg_idx) {
                            ("@texture", 0) => SemanticTokenKind::Title,
                            ("@texture", 1) => SemanticTokenKind::String,
                            ("@texture", 2)
                                if matches!(tok, "billboard" | "quad" | "sphere") =>
                            {
                                SemanticTokenKind::Built
                            }
                            ("@param", 0) => SemanticTokenKind::Attr,
                            ("@param", 1) => SemanticTokenKind::Number,
                            ("@tag" | "@anchor", 0) => SemanticTokenKind::Title,
                            ("@tag" | "@anchor", 1) => SemanticTokenKind::Attr,
                            ("@world" | "@shader", 0) => SemanticTokenKind::String,
                            _ => SemanticTokenKind::Comment,
                        };
                        push_span(&mut out, tok_start, cursor, kind);
                        arg_idx += 1;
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

            // Numeric literal (stop before `..` / `..=` range operators; leave binary `-` as operator)
            if b.is_ascii_digit() {
                let start = i;
                let mut seen_dot = false;
                while i < len {
                    if bytes[i].is_ascii_digit() {
                        i += 1;
                    } else if bytes[i] == b'.'
                        && !seen_dot
                        && bytes.get(i + 1) != Some(&b'.')
                    {
                        seen_dot = true;
                        i += 1;
                    } else {
                        break;
                    }
                }
                push_span(&mut out, start, i, SemanticTokenKind::Number);
                expect_decl_title = false;
                after_dot = false;
                after_list_dot = false;
                continue;
            }

            // Annotation (`@pose(...)`)
            if b == b'@' && lang == LanguageKind::Dmk {
                let start = i;
                i += 1;
                while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let ann = &line[start..i];
                push_span(&mut out, start, i, SemanticTokenKind::Keyword);
                expect_decl_title = false;
                expect_import_kind = false;
                after_on = false;
                in_pose_parens = ann == "@pose";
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
                let followed_by_open_brace = look < len && bytes[look] == b'{';
                let followed_by_paren = look < len && bytes[look] == b'(';
                let followed_by_dot = i < len && bytes[i] == b'.';

                if expect_decl_title {
                    push_span(&mut out, start, i, SemanticTokenKind::Title);
                    expect_decl_title = false;
                    expect_import_kind = false;
                    after_on = false;
                    expect_enum_value = false;
                    after_list_dot = false;
                    after_dot = false;
                } else if after_list_dot
                    && lang == LanguageKind::Dmk
                    && matches!(word, "rev" | "slice" | "range" | "fill" | "len")
                {
                    push_span(&mut out, start, i, SemanticTokenKind::Built);
                    after_list_dot = false;
                    after_dot = false;
                } else if after_dot
                    && lang == LanguageKind::Dmk
                    && matches!(word, "x" | "y" | "z")
                {
                    push_span(&mut out, start, i, SemanticTokenKind::Attr);
                    after_list_dot = false;
                    after_dot = false;
                } else if in_use_stmt && lang == LanguageKind::Dmk {
                    if word == "from" {
                        push_span(&mut out, start, i, SemanticTokenKind::Keyword);
                        in_use_stmt = false;
                    } else {
                        push_span(&mut out, start, i, SemanticTokenKind::Title);
                    }
                    after_list_dot = false;
                    after_dot = false;
                } else if (in_type_annotation || (in_decl_params && decl_param_in_type))
                    && lang == LanguageKind::Dmk
                    && is_dmk_type_name(word)
                {
                    push_span(&mut out, start, i, SemanticTokenKind::Title);
                    expect_import_kind = false;
                    after_on = false;
                    after_list_dot = false;
                    after_dot = false;
                } else if in_decl_params && !decl_param_in_default && !decl_param_in_type {
                    push_span(&mut out, start, i, SemanticTokenKind::Attr);
                    expect_import_kind = false;
                    after_on = false;
                    after_list_dot = false;
                    after_dot = false;
                } else if in_pose_parens
                    && lang == LanguageKind::Dmk
                    && matches!(word, "look" | "horizontal" | "world")
                {
                    push_span(&mut out, start, i, SemanticTokenKind::Built);
                    after_list_dot = false;
                    after_dot = false;
                } else if (expect_import_kind || (extern_brace_depth > 0 && followed_by_open_brace))
                    && lang == LanguageKind::Dmk
                    && is_dmk_import_kind(word)
                {
                    push_span(&mut out, start, i, SemanticTokenKind::Keyword);
                    expect_import_kind = false;
                    after_on = false;
                    after_list_dot = false;
                    after_dot = false;
                } else if after_on
                    && lang == LanguageKind::Dmk
                    && matches!(word, "wall_hit" | "spawn" | "expire")
                {
                    push_span(&mut out, start, i, SemanticTokenKind::Built);
                    after_on = false;
                    after_list_dot = false;
                    after_dot = false;
                } else if expect_enum_value
                    && lang == LanguageKind::Dmk
                    && matches!(
                        word,
                        "despawn"
                            | "pierce"
                            | "none"
                            | "follow"
                            | "spawn"
                            | "world"
                            | "smooth"
                            | "step"
                            | "y"
                            | "z"
                            | "Y"
                            | "Z"
                    )
                {
                    push_span(&mut out, start, i, SemanticTokenKind::Built);
                    expect_enum_value = false;
                    after_list_dot = false;
                    after_dot = false;
                } else if followed_by_colon {
                    push_span(&mut out, start, i, SemanticTokenKind::Attr);
                    expect_import_kind = false;
                    after_on = false;
                    expect_enum_value = lang == LanguageKind::Dmk
                        && matches!(word, "hit" | "attach" | "mode" | "axis");
                    after_list_dot = false;
                    after_dot = false;
                } else if lang == LanguageKind::Dmk && word == "list" && followed_by_dot {
                    push_span(&mut out, start, i, SemanticTokenKind::Built);
                    expect_import_kind = false;
                    after_on = false;
                    expect_enum_value = false;
                    after_list_dot = false;
                    after_dot = false;
                } else if is_keyword(word, lang) {
                    push_span(&mut out, start, i, SemanticTokenKind::Keyword);
                    expect_decl_title = is_decl_head(word, lang);
                    expect_import_kind = lang == LanguageKind::Dmk && word == "extern";
                    after_on = lang == LanguageKind::Dmk && word == "on";
                    if lang == LanguageKind::Dmk {
                        if word == "use" {
                            in_use_stmt = true;
                        } else if word == "from" {
                            in_use_stmt = false;
                        }
                        if word == "shot" {
                            in_shot_header = true;
                        }
                        if word == "let" {
                            in_let_lhs = true;
                        }
                        can_open_decl_params =
                            matches!(word, "shot" | "behavior" | "emitter" | "main" | "fn");
                    }
                    expect_enum_value = false;
                    after_list_dot = false;
                    after_dot = false;
                } else if is_builtin(word, lang)
                    && (followed_by_paren
                        || (lang == LanguageKind::Dmk
                            && matches!(word, "wall_hit" | "spawn" | "expire")))
                {
                    push_span(&mut out, start, i, SemanticTokenKind::Built);
                    expect_import_kind = false;
                    after_on = false;
                    expect_enum_value = false;
                    after_list_dot = false;
                    after_dot = false;
                } else if lang == LanguageKind::Dmk
                    && matches!(word, "pi" | "PI" | "tau" | "TAU" | "e" | "E")
                    && !declared_syms.contains(word)
                    && !declared_params.contains(word)
                {
                    push_span(&mut out, start, i, SemanticTokenKind::Number);
                    expect_import_kind = false;
                    after_on = false;
                    expect_enum_value = false;
                    after_list_dot = false;
                    after_dot = false;
                } else if declared_syms.contains(word)
                    || (lang == LanguageKind::Dmk && is_all_caps_const(word))
                {
                    push_span(&mut out, start, i, SemanticTokenKind::Title);
                    expect_import_kind = false;
                    after_on = false;
                    expect_enum_value = false;
                    after_list_dot = false;
                    after_dot = false;
                } else if declared_params.contains(word) {
                    push_span(&mut out, start, i, SemanticTokenKind::Attr);
                    expect_import_kind = false;
                    after_on = false;
                    expect_enum_value = false;
                    after_list_dot = false;
                    after_dot = false;
                } else {
                    expect_import_kind = false;
                    after_on = false;
                    expect_enum_value = false;
                    after_list_dot = false;
                    after_dot = false;
                }
                continue;
            }

            if b == b'.' && lang == LanguageKind::Dmk && bytes.get(i + 1) != Some(&b'.') {
                let prev_is_list = i >= 4
                    && &line[i - 4..i] == "list"
                    && (i == 4 || !(bytes[i - 5].is_ascii_alphanumeric() || bytes[i - 5] == b'_'));
                after_list_dot = prev_is_list;
                after_dot = !prev_is_list;
            } else {
                after_list_dot = false;
                after_dot = false;
            }

            if b == b'{' {
                if extern_brace_depth > 0 || expect_import_kind {
                    extern_brace_depth += 1;
                }
                if in_use_stmt {
                    use_brace_depth += 1;
                }
                in_shot_header = false;
                can_open_decl_params = false;
            } else if b == b'}' {
                extern_brace_depth = extern_brace_depth.saturating_sub(1);
                use_brace_depth = use_brace_depth.saturating_sub(1);
            } else if b == b'(' {
                if in_decl_params {
                    decl_param_depth += 1;
                } else if can_open_decl_params {
                    in_decl_params = true;
                    decl_param_in_type = false;
                    decl_param_in_default = false;
                    decl_param_depth = 1;
                    can_open_decl_params = false;
                }
            } else if b == b')' {
                in_pose_parens = false;
                if in_decl_params {
                    decl_param_depth = decl_param_depth.saturating_sub(1);
                    if decl_param_depth == 0 {
                        in_decl_params = false;
                        decl_param_in_type = false;
                        decl_param_in_default = false;
                    }
                }
            } else if b == b'-'
                && lang == LanguageKind::Dmk
                && bytes.get(i + 1) == Some(&b'>')
                && !in_decl_params
            {
                in_type_annotation = true;
                i += 2;
                continue;
            } else if b == b':' && in_decl_params && decl_param_depth == 1 && !decl_param_in_default {
                decl_param_in_type = true;
            } else if b == b':' && in_let_lhs && lang == LanguageKind::Dmk {
                in_type_annotation = true;
                in_let_lhs = false;
            } else if b == b'=' {
                in_type_annotation = false;
                in_let_lhs = false;
                if in_decl_params && decl_param_depth == 1 {
                    decl_param_in_type = false;
                    decl_param_in_default = true;
                }
            } else if b == b',' && in_decl_params && decl_param_depth == 1 {
                decl_param_in_type = false;
                decl_param_in_default = false;
            } else if b == b':' && in_shot_header && !in_decl_params {
                expect_decl_title = true;
                expect_import_kind = false;
                after_on = false;
                i += 1;
                continue;
            }

            expect_decl_title = false;
            expect_import_kind = false;
            after_on = false;
            if b != b':' {
                expect_enum_value = false;
            }
            i += line[i..].chars().next().map_or(1, char::len_utf8);
        }
        if use_brace_depth == 0 {
            in_use_stmt = false;
        }
    }
    out
}

fn collect_declared_symbols(
    source: &str,
    lang: LanguageKind,
) -> std::collections::HashSet<String> {
    let mut set = std::collections::HashSet::new();
    let prefixes: &[&str] = match lang {
        LanguageKind::Dmk => &["let ", "fn ", "shot ", "behavior ", "emitter ", "for "],
        LanguageKind::World => &["solid ", "entity "],
    };
    for raw in source.lines() {
        let trimmed = raw.split("//").next().unwrap_or(raw).trim();
        for kw in prefixes {
            if let Some(rest) = trimmed.strip_prefix(kw) {
                let ident = rest
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .next()
                    .unwrap_or("");
                if !ident.is_empty() {
                    set.insert(ident.to_owned());
                }
                break;
            }
        }
    }
    if lang == LanguageKind::Dmk {
        for (syms, _) in crate::navigation::extract_use_imports(source) {
            if let Some(list) = syms {
                for sym in list {
                    set.insert(sym);
                }
            }
        }
    }
    set
}

fn collect_dmk_param_names(source: &str) -> std::collections::HashSet<String> {
    let mut set = std::collections::HashSet::new();
    for raw in source.lines() {
        let trimmed = raw.split("//").next().unwrap_or(raw).trim();
        let is_param_header = trimmed.starts_with("shot ")
            || trimmed.starts_with("behavior ")
            || trimmed.starts_with("emitter ")
            || trimmed.starts_with("fn ")
            || trimmed.starts_with("main(");
        if !is_param_header {
            continue;
        }
        let Some(open) = trimmed.find('(') else {
            continue;
        };
        // Find matching ')' for the declaration parameter list.
        let mut depth = 0usize;
        let mut close_rel = None;
        for (rel, ch) in trimmed[open..].char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        close_rel = Some(rel);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(rel) = close_rel else {
            continue;
        };
        let params_inner = &trimmed[open + 1..open + rel];
        // Split top-level comma-separated parameters (ignoring commas inside default expressions).
        let mut p_depth = 0usize;
        let mut seg_start = 0usize;
        for (idx, ch) in params_inner.char_indices() {
            match ch {
                '(' | '[' | '{' => p_depth += 1,
                ')' | ']' | '}' => p_depth = p_depth.saturating_sub(1),
                ',' if p_depth == 0 => {
                    insert_param_ident(&params_inner[seg_start..idx], &mut set);
                    seg_start = idx + 1;
                }
                _ => {}
            }
        }
        insert_param_ident(&params_inner[seg_start..], &mut set);
    }
    set
}

fn insert_param_ident(segment: &str, out: &mut std::collections::HashSet<String>) {
    let before_eq = segment.split('=').next().unwrap_or(segment);
    let name = before_eq.split(':').next().unwrap_or(before_eq).trim();
    if !name.is_empty()
        && name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        out.insert(name.to_owned());
    }
}

fn is_dmk_type_name(word: &str) -> bool {
    matches!(
        word,
        "num"
            | "vec3"
            | "color"
            | "shot"
            | "behavior"
            | "emitter"
            | "sdf"
            | "trajectory"
            | "asset"
            | "anchor"
            | "material"
            | "tag"
            | "list"
            | "any"
    )
}

fn is_all_caps_const(word: &str) -> bool {
    word.len() >= 2
        && word.bytes().any(|b| b.is_ascii_uppercase())
        && word
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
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
            "use"
                | "from"
                | "let"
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
            "let" | "fn" | "shot" | "behavior" | "emitter" | "phase" | "for"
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
                | "expire"
                | "every"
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
                | "abs"
                | "floor"
                | "ceil"
                | "round"
                | "min"
                | "max"
                | "exp"
                | "ln"
                | "mod"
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
