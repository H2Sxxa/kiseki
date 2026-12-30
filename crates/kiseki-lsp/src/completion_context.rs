//! Lexical cursor-context classifier and scoped symbol table for `.dmk` completion & signature help.
//!
//! Performs a single error-resilient pass from the start of the document to the cursor position
//! (ignoring comments and string literals) so incomplete code while typing still yields accurate
//! enclosing blocks, lexical scopes, and active call frames.

use lsp_types::Position;

/// Kind of `extern { <kind> { ... } }` section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExternKind {
    Asset,
    Anchor,
    Material,
    Tag,
}

/// Enclosing `.dmk` block kind at the cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BlockKind {
    TopLevel,
    Extern,
    ExternSection(ExternKind),
    Shot,
    Behavior,
    OnBlock { is_wall_hit: bool },
    Emitter,
    Main,
    Phase,
}

/// Kind of in-scope variable binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VarKind {
    LoopVar,
    LocalLet,
    Param,
    GlobalLet,
}

/// A variable visible at the cursor's lexical scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ScopedVar {
    pub name: String,
    pub kind: VarKind,
    pub detail: String,
}

/// A file-level declaration signature (`shot`, `behavior`, `emitter`, or `fn`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeclSig {
    pub name: String,
    /// Raw parameter list without outer parentheses, if parameterized (e.g. `"stop_t, spd = 8.0"`).
    pub params: Option<String>,
    /// Full header line for hover/signature display.
    pub header: String,
}

/// All symbols visible at the cursor position.
#[derive(Clone, Debug, Default)]
pub(crate) struct ScopeTable {
    /// Variables visible in the current lexical scope (innermost first, deduplicated).
    pub vars: Vec<ScopedVar>,
    pub fns: Vec<DeclSig>,
    pub shots: Vec<DeclSig>,
    pub behaviors: Vec<DeclSig>,
    pub emitters: Vec<DeclSig>,
    pub extern_assets: Vec<String>,
    pub extern_anchors: Vec<String>,
    pub extern_materials: Vec<String>,
    pub extern_tags: Vec<String>,
}

/// Active innermost unclosed call frame around the cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActiveCall {
    pub callee: String,
    /// 0-based comma-separated argument index at the cursor.
    pub arg_index: usize,
    /// `true` when the current argument segment already contains `key:` (cursor is in value position).
    pub in_value: bool,
    /// Parameter key before `:` when `in_value` is `true`.
    pub current_key: Option<String>,
    /// Named parameter keys already written in earlier arguments of this call.
    pub named_used: Vec<String>,
    /// Whether this call appears inside a `color:` field (for `cycle([...])` awareness).
    pub in_color_field: bool,
}

/// Scope of a type annotation slot (`param: <cursor>`, `let x: <cursor>`, `fn ... -> <cursor>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TypeSlotScope {
    /// Any `.dmk` type (`shot`, `behavior`, `emitter`, `let`, or inside `list<...>`).
    General,
    /// Pure formula `fn` parameter or return type (`num`, `vec3`, `any`).
    FnOnly,
    /// `main(...)` load-time scalar parameter (`num`, `any`).
    MainOnly,
}

/// Precise syntactic slot at the cursor position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CursorContext {
    /// Inside a `// @...` Studio directive comment.
    CommentDirective,
    /// Inside a regular `// ...` comment (suppress completions).
    Comment,
    /// Inside `@pose(<cursor>)`.
    PoseAnnotation,
    /// Inside a type annotation slot (`name: <cursor>`, `-> <cursor>`, or `list<<cursor>>`).
    TypeAnnotation(TypeSlotScope),
    /// Member access `<expr>.<cursor>` (e.g. `v.x`, `list.rev`).
    MemberAccess {
        /// Identifier immediately before `.`, if any (e.g. `"list"`).
        receiver: String,
    },
    /// Inside `extern { asset|anchor|material|tag { <cursor> } }` (single- or multi-line).
    ExternSymbol(ExternKind),
    /// After `shot name[(...)] : <cursor>` (single inheritance parent shot).
    ShotInherit,
    /// After `... with <cursor>` or `... with a + <cursor>` (behavior composition).
    BehaviorCompose,
    /// After `repeat <count> <cursor>` before `(` (pattern shape keyword).
    RepeatShape,
    /// After `repeat <count> shape(...): <cursor>` (shot target expression).
    RepeatTarget,
    /// Inside an active function/primitive call `callee(...)`.
    CallArg(ActiveCall),
    /// Right-hand side of a `field: <cursor>` property assignment (not inside an unclosed call).
    FieldValue { field: String },
    /// General expression value position (after `=`, operators, `if`, `for ... in`, `[`, `(`).
    Expression { in_color_field: bool },
    /// Start of a statement/field inside `block`.
    BlockItem(BlockKind),
}

/// Complete cursor analysis result used by completion and signature help.
#[derive(Clone, Debug)]
pub(crate) struct CursorAnalysis {
    pub context: CursorContext,
    pub scope: ScopeTable,
    /// Whether inserting a value directly after `:`, `=`, or `,` needs a leading space.
    pub pad: &'static str,
}

/// Converts an LSP `(line, character)` position to a safe UTF-8 byte offset into `source`.
pub(crate) fn position_to_byte_offset(source: &str, position: Position) -> usize {
    let mut offset = 0usize;
    for (idx, segment) in source.split_inclusive('\n').enumerate() {
        if idx == position.line as usize {
            let line = segment.trim_end_matches(&['\r', '\n'][..]);
            let col_byte = utf16_col_to_byte(line, position.character as usize);
            return offset + col_byte;
        }
        offset += segment.len();
    }
    source.len()
}

fn utf16_col_to_byte(line: &str, target_utf16: usize) -> usize {
    let mut utf16 = 0usize;
    for (byte_idx, ch) in line.char_indices() {
        if utf16 >= target_utf16 {
            return byte_idx;
        }
        utf16 += ch.len_utf16();
    }
    line.len()
}

/// Analyzes the `.dmk` cursor position, returning its syntactic context, enclosing block, and
/// visible lexical scope.
pub(crate) fn analyze_dmk_cursor(source: &str, position: Position) -> CursorAnalysis {
    let cursor_byte = position_to_byte_offset(source, position);
    let before_cursor = &source[..cursor_byte];
    let line_start = before_cursor.rfind('\n').map_or(0, |i| i + 1);
    let line_before = &before_cursor[line_start..];
    let line_trimmed = line_before.trim_start();

    let pad = if line_before.ends_with(':') || line_before.ends_with('=') || line_before.ends_with(',') {
        " "
    } else {
        ""
    };

    // 1. Scan blocks & lexical scopes from document start to cursor.
    let (block, scope_frames, in_line_comment) = scan_blocks_and_scopes(before_cursor);

    // 2. Build the full ScopeTable (file-wide decls + lexically visible vars).
    let mut scope = collect_file_decls(source);
    scope.vars = flatten_scope_frames(scope_frames);

    // 3. Check comments first.
    if in_line_comment {
        if let Some(comment) = line_trimmed.strip_prefix("//")
            && comment.trim_start().starts_with('@')
        {
            return CursorAnalysis {
                context: CursorContext::CommentDirective,
                scope,
                pad,
            };
        }
        return CursorAnalysis {
            context: CursorContext::Comment,
            scope,
            pad,
        };
    }

    // 4. Extern section symbols (single-line or multi-line).
    if let BlockKind::ExternSection(kind) = block {
        return CursorAnalysis {
            context: CursorContext::ExternSymbol(kind),
            scope,
            pad,
        };
    }

    // 5. `@pose(...)` annotation.
    if let Some(rest) = line_trimmed.strip_prefix("@pose(")
        && !rest.contains(')')
    {
        return CursorAnalysis {
            context: CursorContext::PoseAnnotation,
            scope,
            pad,
        };
    }

    // 6. Member access `<ident_or_paren>.<prefix>` (excluding floats and `..` ranges).
    if let Some(receiver) = member_access_receiver(line_before) {
        return CursorAnalysis {
            context: CursorContext::MemberAccess { receiver },
            scope,
            pad: "",
        };
    }

    // 7. Type annotation slot: `shot/behavior/emitter/fn/main(... name: <cursor>)`,
    //    `fn ... -> <cursor>`, or `let name: <cursor>` (before `=`).
    if let Some(slot_scope) = detect_type_annotation_slot(line_trimmed) {
        return CursorAnalysis {
            context: CursorContext::TypeAnnotation(slot_scope),
            scope,
            pad,
        };
    }

    // 8. Shot inheritance header: `shot name[(...)] : <cursor>` (before `{`).
    if block == BlockKind::TopLevel
        && line_trimmed.starts_with("shot ")
        && !line_trimmed.contains('{')
        && has_top_level_colon(line_trimmed)
    {
        return CursorAnalysis {
            context: CursorContext::ShotInherit,
            scope,
            pad,
        };
    }

    // 8. Active unclosed call frame (supports nested parens and multi-line calls).
    let in_color_field = line_trimmed.starts_with("color:");
    if let Some(frame) = find_active_frame(before_cursor, in_color_field) {
        match frame {
            ActiveFrame::Call(call) => {
                // Inside `emit(shot with <cursor>, ...)` or `alt(shot with <cursor>)`
                if !call.in_value && is_behavior_compose_tail(line_before) {
                    return CursorAnalysis {
                        context: CursorContext::BehaviorCompose,
                        scope,
                        pad,
                    };
                }
                return CursorAnalysis {
                    context: CursorContext::CallArg(call),
                    scope,
                    pad,
                };
            }
            ActiveFrame::Bracket { in_color } => {
                return CursorAnalysis {
                    context: CursorContext::Expression {
                        in_color_field: in_color,
                    },
                    scope,
                    pad,
                };
            }
            ActiveFrame::Group => {
                return CursorAnalysis {
                    context: CursorContext::Expression { in_color_field },
                    scope,
                    pad,
                };
            }
        }
    }

    // 9. `with <behavior>` or `with b1 + <behavior>` composition (outside `{`).
    if is_behavior_compose_tail(line_before) {
        return CursorAnalysis {
            context: CursorContext::BehaviorCompose,
            scope,
            pad,
        };
    }

    // 10. `repeat <count> ...` inside `emitter` (shape name vs `: <shot>` target).
    if let Some(after_repeat) = line_trimmed.strip_prefix("repeat ") {
        if let Some(colon_idx) = find_top_level_colon_after_parens(after_repeat) {
            let _ = colon_idx;
            return CursorAnalysis {
                context: CursorContext::RepeatTarget,
                scope,
                pad,
            };
        }
        // `repeat <count> <shape_prefix>` (before `(`)
        if !after_repeat.contains('(') {
            let mut parts = after_repeat.split_whitespace();
            let first = parts.next().unwrap_or("");
            let has_space_after_count = after_repeat.len() > first.len()
                && after_repeat[first.len()..].starts_with(char::is_whitespace);
            if !first.is_empty() && has_space_after_count {
                return CursorAnalysis {
                    context: CursorContext::RepeatShape,
                    scope,
                    pad: "",
                };
            }
        }
    }

    // 11. `field: <value>` inside a shot (or other block with colon fields).
    if let Some((lhs, _rhs)) = line_trimmed.split_once(':') {
        let field = lhs.trim();
        if !field.is_empty()
            && field.bytes().all(is_ident_byte)
            && !field.starts_with(char::is_numeric)
        {
            return CursorAnalysis {
                context: CursorContext::FieldValue {
                    field: field.to_owned(),
                },
                scope,
                pad,
            };
        }
    }

    // 12. Expression value context: `let x = ...`, `fn f(x) = ...`, `if ...`, `else if ...`, `for x in ...`
    if is_expression_context(line_trimmed) {
        return CursorAnalysis {
            context: CursorContext::Expression { in_color_field },
            scope,
            pad,
        };
    }

    // 13. Default: start of a statement or field in the enclosing block.
    CursorAnalysis {
        context: CursorContext::BlockItem(block),
        scope,
        pad: "",
    }
}

/// Finds the active unclosed call at `position`, used by `signature_help_dmk`.
pub(crate) fn find_active_call(source: &str, position: Position) -> Option<(ActiveCall, ScopeTable)> {
    let cursor_byte = position_to_byte_offset(source, position);
    let before_cursor = &source[..cursor_byte];
    let (_, _, in_comment) = scan_blocks_and_scopes(before_cursor);
    if in_comment {
        return None;
    }
    let line_start = before_cursor.rfind('\n').map_or(0, |i| i + 1);
    let in_color_field = before_cursor[line_start..].trim_start().starts_with("color:");
    match find_active_frame(before_cursor, in_color_field)? {
        ActiveFrame::Call(call) => Some((call, collect_file_decls(source))),
        ActiveFrame::Group | ActiveFrame::Bracket { .. } => None,
    }
}

// ── Block & lexical scope scanner ────────────────────────────────────────────

#[derive(Clone, Copy)]
struct BlockFrame {
    /// Semantic block kind; `None` means control-flow (`for`/`if`/`else`) inheriting parent kind.
    kind: Option<BlockKind>,
}

fn scan_blocks_and_scopes(before_cursor: &str) -> (BlockKind, Vec<Vec<ScopedVar>>, bool) {
    let mut blocks: Vec<BlockFrame> = Vec::new();
    let mut scopes: Vec<Vec<ScopedVar>> = vec![Vec::new()];

    let bytes = before_cursor.as_bytes();
    let mut i = 0usize;
    let mut in_string = false;
    let mut in_comment = false;
    let mut stmt_buf = String::new();

    while i < bytes.len() {
        let b = bytes[i];
        if in_comment {
            if b == b'\n' {
                in_comment = false;
            }
            i += 1;
            continue;
        }
        if in_string {
            if b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            in_comment = true;
            i += 2;
            continue;
        }
        if b == b'"' {
            in_string = true;
            stmt_buf.push('"');
            i += 1;
            continue;
        }

        match b {
            b'\n' => {
                // Capture completed `let name = ...` and `use ... from "..."` statements on finished lines.
                let trimmed = stmt_buf.trim();
                if let Some(var) = parse_let_binding(trimmed, scopes.len() == 1)
                    && let Some(top) = scopes.last_mut()
                {
                    top.push(var);
                } else if scopes.len() == 1
                    && trimmed.starts_with("use ")
                    && let Some(top) = scopes.last_mut()
                {
                    collect_use_scoped_vars(trimmed, top);
                }
                stmt_buf.clear();
            }
            b'{' => {
                let header = stmt_buf.trim();
                let parent_kind = current_block_kind(&blocks);
                let (frame_kind, header_vars) = classify_block_header(header, parent_kind);
                blocks.push(BlockFrame { kind: frame_kind });
                scopes.push(header_vars);
                stmt_buf.clear();
            }
            b'}' => {
                // Flush any single-line `let` before `}`.
                let trimmed = stmt_buf.trim();
                if let Some(var) = parse_let_binding(trimmed, scopes.len() == 1)
                    && let Some(top) = scopes.last_mut()
                {
                    top.push(var);
                }
                stmt_buf.clear();
                blocks.pop();
                if scopes.len() > 1 {
                    scopes.pop();
                }
            }
            _ => {
                if let Some(ch) = before_cursor[i..].chars().next() {
                    stmt_buf.push(ch);
                    i += ch.len_utf8();
                    continue;
                }
            }
        }
        i += 1;
    }

    (current_block_kind(&blocks), scopes, in_comment)
}

fn current_block_kind(blocks: &[BlockFrame]) -> BlockKind {
    blocks
        .iter()
        .rev()
        .find_map(|f| f.kind)
        .unwrap_or(BlockKind::TopLevel)
}

fn classify_block_header(header: &str, parent: BlockKind) -> (Option<BlockKind>, Vec<ScopedVar>) {
    let mut vars = Vec::new();
    // Strip leading `}` if this is `} else {`
    let h = header.trim_start_matches('}').trim();

    if h == "extern" {
        return (Some(BlockKind::Extern), vars);
    }
    if parent == BlockKind::Extern {
        if h == "asset" {
            return (Some(BlockKind::ExternSection(ExternKind::Asset)), vars);
        }
        if h == "anchor" {
            return (Some(BlockKind::ExternSection(ExternKind::Anchor)), vars);
        }
        if h == "material" {
            return (Some(BlockKind::ExternSection(ExternKind::Material)), vars);
        }
        if h == "tag" {
            return (Some(BlockKind::ExternSection(ExternKind::Tag)), vars);
        }
    }
    if let Some(rest) = h.strip_prefix("shot ") {
        extract_header_params(rest, &mut vars);
        return (Some(BlockKind::Shot), vars);
    }
    if let Some(rest) = h.strip_prefix("behavior ") {
        extract_header_params(rest, &mut vars);
        return (Some(BlockKind::Behavior), vars);
    }
    if let Some(rest) = h.strip_prefix("emitter ") {
        extract_header_params(rest, &mut vars);
        return (Some(BlockKind::Emitter), vars);
    }
    if h == "main" || h.starts_with("main(") {
        if let Some(rest) = h.strip_prefix("main") {
            extract_header_params(rest, &mut vars);
        }
        return (Some(BlockKind::Main), vars);
    }
    if h.starts_with("phase ") {
        return (Some(BlockKind::Phase), vars);
    }
    if let Some(rest) = h.strip_prefix("on ") {
        let is_wall_hit = rest.trim() == "wall_hit";
        return (Some(BlockKind::OnBlock { is_wall_hit }), vars);
    }
    if let Some(rest) = h.strip_prefix("for ") {
        if let Some(loop_var) = rest.split_whitespace().next()
            && is_valid_ident(loop_var)
        {
            vars.push(ScopedVar {
                name: loop_var.to_owned(),
                kind: VarKind::LoopVar,
                detail: "loop var".to_owned(),
            });
        }
        return (None, vars);
    }
    if h.starts_with("if ") || h.starts_with("else") {
        return (None, vars);
    }
    // Anonymous inline behavior: `shot with { ... }` or `with a + { ... }`
    if h.ends_with("with") || h.contains(" with ") {
        return (Some(BlockKind::Behavior), vars);
    }

    (None, vars)
}

fn extract_header_params(rest: &str, out: &mut Vec<ScopedVar>) {
    let Some(open) = rest.find('(') else {
        return;
    };
    let mut depth = 0usize;
    let mut close_rel = None;
    for (rel, ch) in rest[open..].char_indices() {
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
    let Some(rel_close) = close_rel else {
        return;
    };
    let params_str = &rest[open + 1..open + rel_close];
    for item in split_top_level_csv(params_str) {
        let before_eq = item.split('=').next().unwrap_or(item);
        let name = before_eq.split(':').next().unwrap_or(before_eq).trim();
        if is_valid_ident(name) {
            out.push(ScopedVar {
                name: name.to_owned(),
                kind: VarKind::Param,
                detail: format!("param ({item})"),
            });
        }
    }
}

pub(crate) fn split_top_level_csv(input: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in input.char_indices() {
        match ch {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                let part = input[start..idx].trim();
                if !part.is_empty() {
                    out.push(part);
                }
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = input[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

fn detect_type_annotation_slot(line_trimmed: &str) -> Option<TypeSlotScope> {
    // 1. `let name: <cursor>` (before `=`)
    if let Some(rest) = line_trimmed.strip_prefix("let ")
        && !rest.contains('=')
        && let Some((lhs, _rhs)) = rest.split_once(':')
        && is_valid_ident(lhs.trim())
    {
        return Some(TypeSlotScope::General);
    }

    // 2. `fn name(...) -> <cursor>` (before `=`)
    if let Some(rest) = line_trimmed.strip_prefix("fn ")
        && !rest.contains('=')
        && let Some((_, after_arrow)) = rest.rsplit_once("->")
        && !after_arrow.contains('(')
    {
        return Some(TypeSlotScope::FnOnly);
    }

    // 3. Inside declaration parameter list `shot/behavior/emitter/fn/main(... name: <cursor>`
    let scope_kind = if line_trimmed.starts_with("fn ") {
        Some(TypeSlotScope::FnOnly)
    } else if line_trimmed.starts_with("main(") {
        Some(TypeSlotScope::MainOnly)
    } else if line_trimmed.starts_with("shot ")
        || line_trimmed.starts_with("behavior ")
        || line_trimmed.starts_with("emitter ")
    {
        Some(TypeSlotScope::General)
    } else {
        None
    }?;

    let open = line_trimmed.find('(')?;
    let inside = &line_trimmed[open + 1..];
    // Ensure we are still inside the declaration's parameter list (depth == 1).
    let mut depth = 1usize;
    let mut last_comma = 0usize;
    for (idx, ch) in inside.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return None;
                }
            }
            ',' if depth == 1 => {
                last_comma = idx + 1;
            }
            _ => {}
        }
    }
    if depth != 1 {
        return None;
    }
    let current_param = &inside[last_comma..];
    if current_param.contains('=') {
        return None;
    }
    let (lhs, _rhs) = current_param.split_once(':')?;
    if is_valid_ident(lhs.trim()) {
        Some(scope_kind)
    } else {
        None
    }
}

fn collect_use_scoped_vars(stmt: &str, out: &mut Vec<ScopedVar>) {
    for (syms, path) in crate::navigation::extract_use_imports(stmt) {
        if let Some(list) = syms {
            for sym in list {
                if is_valid_ident(&sym) {
                    out.push(ScopedVar {
                        name: sym,
                        kind: VarKind::GlobalLet,
                        detail: format!("from \"{path}\""),
                    });
                }
            }
        }
    }
}

fn parse_let_binding(stmt: &str, is_global: bool) -> Option<ScopedVar> {
    let rest = stmt.strip_prefix("let ")?;
    let (lhs, rhs) = rest.split_once('=')?;
    let name = lhs.split(':').next().unwrap_or(lhs).trim();
    if !is_valid_ident(name) {
        return None;
    }
    let rhs_preview = rhs.trim();
    let short_rhs = if rhs_preview.len() > 28 {
        format!("{}...", &rhs_preview[..25])
    } else {
        rhs_preview.to_owned()
    };
    Some(ScopedVar {
        name: name.to_owned(),
        kind: if is_global {
            VarKind::GlobalLet
        } else {
            VarKind::LocalLet
        },
        detail: format!("let = {short_rhs}"),
    })
}

fn flatten_scope_frames(frames: Vec<Vec<ScopedVar>>) -> Vec<ScopedVar> {
    let mut out: Vec<ScopedVar> = Vec::new();
    for frame in frames.into_iter().rev() {
        for var in frame.into_iter().rev() {
            if !out.iter().any(|existing| existing.name == var.name) {
                out.push(var);
            }
        }
    }
    out
}

// ── File-wide declaration collector ──────────────────────────────────────────

fn collect_file_decls(source: &str) -> ScopeTable {
    let mut table = ScopeTable::default();
    let mut in_extern = false;
    let mut extern_sec: Option<ExternKind> = None;

    for raw in source.lines() {
        let trimmed = raw.split("//").next().unwrap_or(raw).trim();
        if trimmed.is_empty() {
            continue;
        }

        if trimmed == "extern {" {
            in_extern = true;
            continue;
        }
        if in_extern {
            if let Some(sec) = extern_sec {
                let body = if let Some(before) = trimmed.strip_suffix('}') {
                    extern_sec = None;
                    before
                } else {
                    trimmed
                };
                push_extern_csv(&mut table, sec, body);
                continue;
            }
            if trimmed == "}" {
                in_extern = false;
                continue;
            }
            for (kw, kind) in [
                ("asset", ExternKind::Asset),
                ("anchor", ExternKind::Anchor),
                ("material", ExternKind::Material),
                ("tag", ExternKind::Tag),
            ] {
                if let Some(after) = trimmed.strip_prefix(kw)
                    && (after.starts_with(char::is_whitespace) || after.starts_with('{'))
                    && let Some(after_brace) = after.trim().strip_prefix('{')
                {
                    if let Some(inner) = after_brace.strip_suffix('}') {
                        push_extern_csv(&mut table, kind, inner);
                    } else {
                        push_extern_csv(&mut table, kind, after_brace);
                        extern_sec = Some(kind);
                    }
                    break;
                }
            }
            continue;
        }

        if let Some(sig) = parse_decl_sig(trimmed, "shot ") {
            push_unique_decl(&mut table.shots, sig);
        } else if let Some(sig) = parse_decl_sig(trimmed, "behavior ") {
            push_unique_decl(&mut table.behaviors, sig);
        } else if let Some(sig) = parse_decl_sig(trimmed, "emitter ") {
            push_unique_decl(&mut table.emitters, sig);
        } else if let Some(sig) = parse_fn_sig(trimmed) {
            push_unique_decl(&mut table.fns, sig);
        }
    }

    table
}

fn push_extern_csv(table: &mut ScopeTable, kind: ExternKind, csv: &str) {
    let target = match kind {
        ExternKind::Asset => &mut table.extern_assets,
        ExternKind::Anchor => &mut table.extern_anchors,
        ExternKind::Material => &mut table.extern_materials,
        ExternKind::Tag => &mut table.extern_tags,
    };
    for item in csv.split(',') {
        let sym = item.split('=').next().unwrap_or(item).trim();
        if is_valid_ident(sym) && !target.iter().any(|s| s == sym) {
            target.push(sym.to_owned());
        }
    }
}

fn parse_decl_sig(line: &str, keyword_prefix: &str) -> Option<DeclSig> {
    let rest = line.strip_prefix(keyword_prefix)?;
    let header_body = rest.trim_end_matches('{').trim();
    let before_colon = split_top_level_colon(header_body)
        .map_or(header_body, |(lhs, _)| lhs)
        .trim();
    let (name, params) = if let Some(open) = before_colon.find('(') {
        let name = before_colon[..open].trim();
        let params = find_matching_paren(before_colon, open)
            .map(|close| before_colon[open + 1..close].trim().to_owned());
        (name, params)
    } else {
        (before_colon, None)
    };
    if !is_valid_ident(name) {
        return None;
    }
    Some(DeclSig {
        name: name.to_owned(),
        params,
        header: line.trim_end_matches('{').trim().to_owned(),
    })
}

fn split_top_level_colon(input: &str) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    for (idx, ch) in input.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ':' if depth == 0 => return Some((&input[..idx], &input[idx + 1..])),
            _ => {}
        }
    }
    None
}

fn find_matching_paren(input: &str, open_idx: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (rel, ch) in input[open_idx..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(open_idx + rel);
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_fn_sig(line: &str) -> Option<DeclSig> {
    let rest = line.strip_prefix("fn ")?;
    let open = rest.find('(')?;
    let name = rest[..open].trim();
    if !is_valid_ident(name) {
        return None;
    }
    let close = rest[open + 1..].find(')')?;
    let params = rest[open + 1..open + 1 + close].trim().to_owned();
    Some(DeclSig {
        name: name.to_owned(),
        params: Some(params),
        header: line.to_owned(),
    })
}

fn push_unique_decl(out: &mut Vec<DeclSig>, sig: DeclSig) {
    if !out.iter().any(|d| d.name == sig.name) {
        out.push(sig);
    }
}

// ── Active call / paren frame parser ─────────────────────────────────────────

enum ActiveFrame {
    Call(ActiveCall),
    Group,
    Bracket { in_color: bool },
}

enum RawFrame {
    Call {
        callee: String,
        arg_index: usize,
        named_used: Vec<String>,
        seg_start: usize,
        in_value: bool,
        current_key: Option<String>,
    },
    Group,
    Bracket,
}

fn find_active_frame(before_cursor: &str, in_color_field: bool) -> Option<ActiveFrame> {
    // Only scan from the last `{` or `}` to keep parsing local to the current block.
    let scan_start = find_last_brace_outside_strings(before_cursor);
    let slice = &before_cursor[scan_start..];
    let bytes = slice.as_bytes();
    let mut stack: Vec<RawFrame> = Vec::new();
    let mut i = 0usize;
    let mut in_string = false;
    let mut in_comment = false;

    while i < bytes.len() {
        let b = bytes[i];
        if in_comment {
            if b == b'\n' {
                in_comment = false;
            }
            i += 1;
            continue;
        }
        if in_string {
            if b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            in_comment = true;
            i += 2;
            continue;
        }
        if b == b'"' {
            in_string = true;
            i += 1;
            continue;
        }

        match b {
            b'(' => {
                if let Some(callee) = ident_immediately_before(slice, i) {
                    stack.push(RawFrame::Call {
                        callee,
                        arg_index: 0,
                        named_used: Vec::new(),
                        seg_start: i + 1,
                        in_value: false,
                        current_key: None,
                    });
                } else {
                    stack.push(RawFrame::Group);
                }
            }
            b'[' => {
                stack.push(RawFrame::Bracket);
            }
            b')' | b']' => {
                stack.pop();
            }
            b':' => {
                if let Some(RawFrame::Call {
                    seg_start,
                    in_value,
                    current_key,
                    ..
                }) = stack.last_mut()
                    && !*in_value
                {
                    let key = slice[*seg_start..i].trim();
                    if is_valid_ident(key) {
                        *in_value = true;
                        *current_key = Some(key.to_owned());
                    }
                }
            }
            b',' => {
                if let Some(RawFrame::Call {
                    arg_index,
                    named_used,
                    seg_start,
                    in_value,
                    current_key,
                    ..
                }) = stack.last_mut()
                {
                    if let Some(k) = current_key.take() {
                        named_used.push(k);
                    }
                    *arg_index += 1;
                    *seg_start = i + 1;
                    *in_value = false;
                }
            }
            _ => {}
        }
        i += 1;
    }

    let in_cycle_color = in_color_field
        || stack.iter().any(|f| {
            matches!(f, RawFrame::Call { callee, .. } if callee == "cycle" || callee == "color")
        });

    match stack.pop()? {
        RawFrame::Call {
            callee,
            arg_index,
            named_used,
            in_value,
            current_key,
            ..
        } => Some(ActiveFrame::Call(ActiveCall {
            callee,
            arg_index,
            in_value,
            current_key,
            named_used,
            in_color_field: in_cycle_color,
        })),
        RawFrame::Group => Some(ActiveFrame::Group),
        RawFrame::Bracket => Some(ActiveFrame::Bracket {
            in_color: in_cycle_color,
        }),
    }
}

fn find_last_brace_outside_strings(src: &str) -> usize {
    let bytes = src.as_bytes();
    let mut i = 0usize;
    let mut in_string = false;
    let mut in_comment = false;
    let mut last_brace = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if in_comment {
            if b == b'\n' {
                in_comment = false;
            }
            i += 1;
            continue;
        }
        if in_string {
            if b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            in_comment = true;
            i += 2;
            continue;
        }
        if b == b'"' {
            in_string = true;
            i += 1;
            continue;
        }
        if b == b'{' || b == b'}' {
            last_brace = i + 1;
        }
        i += 1;
    }
    last_brace
}

fn ident_immediately_before(src: &str, paren_idx: usize) -> Option<String> {
    let bytes = src.as_bytes();
    let mut end = paren_idx;
    while end > 0 && bytes[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    if end == 0 || !is_ident_byte(bytes[end - 1]) {
        return None;
    }
    let mut start = end;
    while start > 0 && is_ident_byte(bytes[start - 1]) {
        start -= 1;
    }
    let ident = &src[start..end];
    if !is_valid_ident(ident) {
        return None;
    }
    // Exclude control keywords like `if (cond)` or `for` (though `for` doesn't use parens).
    if matches!(ident, "if" | "else" | "in" | "with" | "return") {
        return None;
    }
    Some(ident.to_owned())
}

// ── Syntactic helpers ────────────────────────────────────────────────────────

fn member_access_receiver(line_before: &str) -> Option<String> {
    let bytes = line_before.as_bytes();
    let mut pos = bytes.len();
    // Skip any partially typed member identifier after `.`
    while pos > 0 && is_ident_byte(bytes[pos - 1]) {
        pos -= 1;
    }
    if pos == 0 || bytes[pos - 1] != b'.' {
        return None;
    }
    let dot_idx = pos - 1;
    // Reject `..` or `..=` range operators.
    if dot_idx > 0 && bytes[dot_idx - 1] == b'.' {
        return None;
    }
    if dot_idx == 0 {
        return None;
    }
    let prev = bytes[dot_idx - 1];
    if prev == b')' || prev == b']' {
        return Some(String::new());
    }
    if is_ident_byte(prev) {
        // Walk back to start of token; reject numeric literals like `1.` or `3.5`.
        let mut start = dot_idx;
        while start > 0 && is_ident_byte(bytes[start - 1]) {
            start -= 1;
        }
        if bytes[start].is_ascii_digit() {
            return None;
        }
        return Some(line_before[start..dot_idx].to_owned());
    }
    None
}

fn is_behavior_compose_tail(line_before: &str) -> bool {
    let trimmed = line_before.trim_end();
    if let Some((_, rhs)) = line_before.rsplit_once(" with ")
        && !rhs.contains('{')
        && !rhs.contains(',')
        && !rhs.contains(')')
    {
        return true;
    }
    trimmed.ends_with(" with")
}

fn has_top_level_colon(s: &str) -> bool {
    let mut depth = 0usize;
    for b in s.bytes() {
        match b {
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            b':' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

fn find_top_level_colon_after_parens(s: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut seen_close = false;
    for (idx, b) in s.bytes().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    seen_close = true;
                }
            }
            b':' if depth == 0 && seen_close => return Some(idx),
            _ => {}
        }
    }
    None
}

fn is_expression_context(line_trimmed: &str) -> bool {
    if line_trimmed.starts_with("let ") && line_trimmed.contains('=') {
        return true;
    }
    if line_trimmed.starts_with("fn ") && line_trimmed.contains('=') {
        return true;
    }
    if line_trimmed.starts_with("if ") || line_trimmed.starts_with("else if ") {
        return !line_trimmed.contains('{');
    }
    if line_trimmed.starts_with("for ") && line_trimmed.contains(" in ") {
        return !line_trimmed.contains('{');
    }
    false
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_valid_ident(s: &str) -> bool {
    let mut bytes = s.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == b'_') && bytes.all(is_ident_byte)
}
