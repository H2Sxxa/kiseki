//! Context-aware LSP completion items for `.dmk` spell cards and `.world` scenario scripts.
//!
//! Powered by `completion_context::analyze_dmk_cursor` (error-resilient block/scope/call
//! classifier) and `catalog` (single source of truth for primitive signatures & named parameters).

use lsp_types::{
    CompletionItem, CompletionItemKind, CompletionTextEdit, Documentation, InsertTextFormat,
    Position, Range, TextEdit,
};

use crate::catalog::{calls_by_category, find_call};
use crate::completion_context::{
    ActiveCall, BlockKind, CursorContext, DeclSig, ExternKind, ScopeTable, TypeSlotScope, VarKind,
    analyze_dmk_cursor, split_top_level_csv,
};
use crate::navigation::{
    WorldBlockKind, enclosing_world_block_kind, extract_block_names, extract_solid_names,
};
use crate::tokens::LanguageKind;

const BUILTIN_STUDIO_ASSETS: &[(&str, &str)] = &[
    ("orb", "Classic glowing round bullet (atlas 0)"),
    ("orb_glow", "Soft HDR glowing orb / sightline beam (atlas 1)"),
    ("star_5", "Spinning 5-point star bullet (atlas 2)"),
    ("diamond", "Spinning diamond / ofuda crystal (atlas 3)"),
    ("energy_ring", "Energy halo / 3D perspective shockwave ring (atlas 4)"),
    ("sparkle_4", "Spinning 4-point concave star sparkle (atlas 5)"),
    ("beam_rainbow", "Master Spark volumetric rainbow plasma cannon (atlas 6)"),
    ("beam_laser", "Traditional STG loose laser with spearhead tip and tail fade (atlas 7)"),
    ("beam_solid", "Monochrome volumetric long cannon beam using the shot's own color (atlas 8)"),
    ("rice", "Directional Touhou rice/pellet bullet auto-aligned to velocity (atlas 9)"),
    ("amulet", "Directional Touhou ofuda/amulet card with inner seal (atlas 10)"),
    ("butterfly", "Directional Touhou twin-wing butterfly bullet (atlas 11)"),
    ("heart", "Directional Touhou heart bullet (atlas 12)"),
    ("crescent", "Directional Touhou crescent moon-blade bullet (atlas 13)"),
    ("knife", "Directional Touhou throwing knife bullet (atlas 14)"),
    ("arrow", "Directional Touhou arrow bullet with fletching (atlas 15)"),
    ("scale", "Directional Touhou fish-scale / pointed-peach bullet (atlas 16)"),
    ("kunai", "Directional Touhou kunai bullet with tail ring (atlas 17)"),
    ("oval", "Directional Touhou plump oval / big-rice bullet (atlas 18)"),
];

const MATH_BUILTINS: &[(&str, &str, &str, &str)] = &[
    ("sin", "sin(rad)", "sin(${1:x})", "Sine of angle in radians."),
    ("cos", "cos(rad)", "cos(${1:x})", "Cosine of angle in radians."),
    ("sin_deg", "sin_deg(deg)", "sin_deg(${1:deg})", "Sine of angle in degrees."),
    ("cos_deg", "cos_deg(deg)", "cos_deg(${1:deg})", "Cosine of angle in degrees."),
    ("atan2", "atan2(y, x)", "atan2(${1:y}, ${2:x})", "Four-quadrant arctangent in radians."),
    ("sqrt", "sqrt(x)", "sqrt(${1:x})", "Square root."),
    ("abs", "abs(x)", "abs(${1:x})", "Absolute value."),
    ("min", "min(a, b)", "min(${1:a}, ${2:b})", "Minimum of two scalars."),
    ("max", "max(a, b)", "max(${1:a}, ${2:b})", "Maximum of two scalars."),
    ("clamp", "clamp(x, lo, hi)", "clamp(${1:x}, ${2:0.0}, ${3:1.0})", "Clamp scalar into [lo, hi]."),
    ("lerp", "lerp(a, b, t)", "lerp(${1:a}, ${2:b}, ${3:t})", "Linear interpolation a + (b - a) * t."),
    ("smoothstep", "smoothstep(a, b, x)", "smoothstep(${1:0.0}, ${2:1.0}, ${3:x})", "Smooth Hermite interpolation in [0, 1]."),
    ("sign", "sign(x)", "sign(${1:x})", "Sign of x (-1.0, 0.0, or 1.0)."),
    ("fract", "fract(x)", "fract(${1:x})", "Fractional part x - floor(x)."),
    ("hash", "hash(a, b)", "hash(${1:w}, ${2:0})", "Deterministic SplitMix64 hash in [-1.0, 1.0]."),
    ("hash01", "hash01(a, b)", "hash01(${1:w}, ${2:0})", "Deterministic SplitMix64 hash in [0.0, 1.0)."),
    ("len", "len(v)", "len(${1:v})", "Euclidean length of a Vec3."),
    ("norm", "norm(v)", "norm(${1:v})", "Unit-length normalized Vec3."),
    ("dot", "dot(a, b)", "dot(${1:a}, ${2:b})", "Dot product of two Vec3 values."),
    ("cross", "cross(a, b)", "cross(${1:a}, ${2:b})", "Cross product of two Vec3 values."),
];

const CONST_BUILTINS: &[(&str, &str, &str)] = &[
    ("pi", "f64", "Mathematical constant π ≈ 3.141592653589793."),
    ("tau", "f64", "Mathematical constant τ = 2π ≈ 6.283185307179586."),
    ("true", "bool", "Boolean literal true."),
    ("false", "bool", "Boolean literal false."),
];

// ── `.world` completion ──────────────────────────────────────────────────────

/// Computes context-aware LSP completion items for a `.world` scenario document.
pub fn complete_world(source: &str, position: Position) -> Vec<CompletionItem> {
    let line_text = source.lines().nth(position.line as usize).unwrap_or("");
    let col = (position.character as usize).min(line_text.len());
    let before = &line_text[..col];
    let prefix = before.trim_start();
    let pad = if before.ends_with(':') || before.ends_with('=') {
        " "
    } else {
        ""
    };

    let entities = extract_block_names(source, "entity");
    let solids = extract_solid_names(source);

    if prefix.starts_with("solid ") && prefix.contains('=') {
        return catalog_completion_items(LanguageKind::World, "collider", pad, "0");
    }

    if prefix.starts_with("remove ") {
        return solids
            .into_iter()
            .map(|name| {
                symbol_item(
                    name,
                    CompletionItemKind::FIELD,
                    "solid",
                    "Solid collider declared in this .world file.",
                    "0",
                )
            })
            .collect();
    }

    if prefix.starts_with("spawn_origin:") || prefix.starts_with("anchor:") {
        let mut items: Vec<CompletionItem> = entities
            .into_iter()
            .map(|name| {
                let mut item = symbol_item(
                    name.clone(),
                    CompletionItemKind::VARIABLE,
                    "entity",
                    "Analytical f64 entity declared in this .world file.",
                    "0",
                );
                if !pad.is_empty() {
                    item.insert_text = Some(format!("{pad}{name}"));
                }
                item
            })
            .collect();
        if prefix.starts_with("spawn_origin:") {
            items.push(snippet_item(
                "(x, y, z)",
                CompletionItemKind::VALUE,
                "Vec3",
                &format!("{pad}(${{1:0.0}}, ${{2:1.5}}, ${{3:0.0}})"),
                "Fixed world-space emission origin offset (f64).",
                "1",
            ));
        }
        return items;
    }

    if (prefix.starts_with("split ") || prefix.starts_with("kill ")) && prefix.contains('(') {
        return entities
            .into_iter()
            .map(|name| {
                symbol_item(
                    name,
                    CompletionItemKind::VARIABLE,
                    "entity",
                    "Entity target declared in this .world file.",
                    "0",
                )
            })
            .collect();
    }

    match enclosing_world_block_kind(source, position.line as usize) {
        WorldBlockKind::TopLevel => vec![snippet_item(
            "world",
            CompletionItemKind::KEYWORD,
            "world <name> { }",
            "world ${1:arena_demo} {\n    spawn_origin: (0.0, 1.5, 0.0)\n    entity player_0 {\n        arc: (center: (0.0, 0.9, 0.0), radius: 3.6, angle: 0.0, omega: 38.0)\n    }\n}",
            "Declare a programmable .world scenario container.",
            "0",
        )],
        WorldBlockKind::Entity => {
            catalog_completion_items(LanguageKind::World, "entity_path", "", "0")
        }
        WorldBlockKind::At => vec![
            snippet_item(
                "solid",
                CompletionItemKind::KEYWORD,
                "solid <name> = ...",
                "solid ${1:wall_0} = box((${2:3.0}, ${3:0.0}, ${4:-1.2}), (${5:3.8}, ${6:2.4}, ${7:1.2}))",
                "Upsert a named analytical 3D SDF collider at this timestamp.",
                "0",
            ),
            snippet_item(
                "remove",
                CompletionItemKind::KEYWORD,
                "remove <solid>",
                "remove ${1:wall_0}",
                "Remove a named solid collider at this timestamp.",
                "0",
            ),
            snippet_item(
                "voxel_box",
                CompletionItemKind::KEYWORD,
                "(p0) .. (p1)",
                "voxel_box (${1:2}, ${2:0}, ${3:-1}) .. (${4:2}, ${5:1}, ${6:1})",
                "Place an axis-aligned block of solid unit voxels.",
                "0",
            ),
            snippet_item(
                "voxel_clear",
                CompletionItemKind::KEYWORD,
                "(p0) .. (p1)",
                "voxel_clear (${1:2}, ${2:0}, ${3:-1}) .. (${4:2}, ${5:1}, ${6:1})",
                "Carve / clear an axis-aligned block of unit voxels.",
                "0",
            ),
            snippet_item(
                "split",
                CompletionItemKind::KEYWORD,
                "nearest -> aim",
                "split nearest(${1:player_0}) -> aim(${2:player_0}, ${3:6.5})",
                "Copy-on-Time-Split the nearest live unit and aim it toward a target entity.",
                "0",
            ),
            snippet_item(
                "kill",
                CompletionItemKind::KEYWORD,
                "radius | nearest",
                "kill radius(${1:player_0}, ${2:2.5})",
                "Kill live units within `radius(entity, r)` or `nearest(entity)`.",
                "0",
            ),
        ],
        WorldBlockKind::World => vec![
            snippet_item(
                "spawn_origin",
                CompletionItemKind::FIELD,
                "(x,y,z) | entity",
                "spawn_origin: ${1:player_0}",
                "Set the paired .dmk spell's emission origin (fixed coords or birth-sampled entity).",
                "0",
            ),
            snippet_item(
                "anchor",
                CompletionItemKind::FIELD,
                "<entity>",
                "anchor: ${1:player_0}",
                "Attach the entire spell to a live moving entity anchor.",
                "0",
            ),
            snippet_item(
                "solid",
                CompletionItemKind::KEYWORD,
                "solid <name> = ...",
                "solid ${1:wall_0} = box((${2:3.0}, ${3:0.0}, ${4:-1.2}), (${5:3.8}, ${6:2.4}, ${7:1.2}))",
                "Declare a universal analytical 3D SDF collider.",
                "0",
            ),
            snippet_item(
                "voxel_box",
                CompletionItemKind::KEYWORD,
                "(p0) .. (p1)",
                "voxel_box (${1:2}, ${2:0}, ${3:-1}) .. (${4:2}, ${5:1}, ${6:1})",
                "Place an axis-aligned block of solid unit voxels.",
                "0",
            ),
            snippet_item(
                "voxel_clear",
                CompletionItemKind::KEYWORD,
                "(p0) .. (p1)",
                "voxel_clear (${1:2}, ${2:0}, ${3:-1}) .. (${4:2}, ${5:1}, ${6:1})",
                "Carve / clear an axis-aligned block of unit voxels.",
                "0",
            ),
            snippet_item(
                "entity",
                CompletionItemKind::KEYWORD,
                "entity <name> { }",
                "entity ${1:player_0} {\n    arc: (center: (${2:0.0}, ${3:0.9}, ${4:0.0}), radius: ${5:3.6}, angle: ${6:0.0}, omega: ${7:38.0})\n}",
                "Declare an analytical f64 world entity with `pos:` or `arc:` trajectory.",
                "0",
            ),
            snippet_item(
                "at",
                CompletionItemKind::KEYWORD,
                "at <t> { }",
                "at ${1:2.00} {\n    \n}",
                "Declare chronological HostEvents compiled into ReplayLog at timestamp `t` (seconds).",
                "0",
            ),
        ],
    }
}

// ── `.dmk` completion ────────────────────────────────────────────────────────

/// Computes context-aware completion items at `position` inside `.dmk` `source`.
pub fn complete_dmk(source: &str, position: Position) -> Vec<CompletionItem> {
    let analysis = analyze_dmk_cursor(source, position);
    let pad = analysis.pad;
    let scope = &analysis.scope;

    let mut items = match analysis.context {
        CursorContext::Comment => Vec::new(),
        CursorContext::CommentDirective => comment_directive_items(),
        CursorContext::PoseAnnotation => vec![
            enum_item("look", "PoseMode::Look", "", "Align spell forward (+X) to full 3D caster look vector (yaw + pitch).", "0"),
            enum_item("horizontal", "PoseMode::Horizontal", "", "Align spell forward (+X) to caster horizontal yaw only (level XZ plane).", "0"),
            enum_item("world", "PoseMode::World", "", "Ignore caster orientation and use fixed world coordinates.", "0"),
        ],
        CursorContext::TypeAnnotation(slot_scope) => type_annotation_items(slot_scope, pad),
        CursorContext::MemberAccess { receiver } if receiver == "list" => vec![
            snippet_item("rev", CompletionItemKind::FUNCTION, "list.rev(xs)", "rev(${1:xs})", "Reverse a list at compile time.", "0"),
            snippet_item("slice", CompletionItemKind::FUNCTION, "list.slice(xs, start [, end])", "slice(${1:xs}, ${2:0}, ${3:4})", "Slice elements `[start..end]` from a list.", "0"),
            snippet_item("range", CompletionItemKind::FUNCTION, "list.range(start, end [, step])", "range(${1:0}, ${2:360}, ${3:30})", "Generate an arithmetic scalar list from `start` toward `end`.", "0"),
            snippet_item("fill", CompletionItemKind::FUNCTION, "list.fill(val, n)", "fill(${1:val}, ${2:4})", "Repeat a value `n` times into a list.", "0"),
            snippet_item("len", CompletionItemKind::FUNCTION, "list.len(xs)", "len(${1:xs})", "Return the number of elements in a list.", "1"),
        ],
        CursorContext::MemberAccess { .. } => vec![
            symbol_item("x".to_owned(), CompletionItemKind::FIELD, "f64", "X component of a Vec3.", "0"),
            symbol_item("y".to_owned(), CompletionItemKind::FIELD, "f64", "Y component of a Vec3.", "0"),
            symbol_item("z".to_owned(), CompletionItemKind::FIELD, "f64", "Z component of a Vec3.", "0"),
        ],
        CursorContext::ExternSymbol(kind) => extern_symbol_items(kind, scope, pad),
        CursorContext::ShotInherit => shot_decl_items(&scope.shots, pad, "0"),
        CursorContext::BehaviorCompose => behavior_compose_items(&scope.behaviors, pad),
        CursorContext::RepeatShape => repeat_shape_items(),
        CursorContext::RepeatTarget => repeat_target_items(scope, pad),
        CursorContext::CallArg(call) => complete_call_arg(&call, scope, pad),
        CursorContext::FieldValue { field } => complete_field_value(&field, scope, pad),
        CursorContext::Expression { in_color_field } => {
            let mut expr_items = Vec::new();
            if in_color_field {
                expr_items.extend(color_constructor_items(pad, "0"));
            }
            expr_items.extend(expression_items(scope, pad));
            expr_items
        }
        CursorContext::BlockItem(block) => complete_block_item(block),
    };
    attach_at_prefix_text_edits(source, position, &mut items);
    items
}

fn at_prefix_replace_range(source: &str, position: Position) -> Option<Range> {
    let line = source.lines().nth(position.line as usize)?;
    let mut byte_end = line.len();
    let mut utf16_seen = 0u32;
    for (byte_idx, ch) in line.char_indices() {
        if utf16_seen >= position.character {
            byte_end = byte_idx;
            break;
        }
        utf16_seen += ch.len_utf16() as u32;
    }
    let prefix = &line[..byte_end];
    let trimmed = prefix.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_');
    let at_byte = trimmed.strip_suffix('@')?.len();
    let at_utf16 = line[..at_byte].encode_utf16().count() as u32;
    Some(Range::new(Position::new(position.line, at_utf16), position))
}

fn attach_at_prefix_text_edits(source: &str, position: Position, items: &mut [CompletionItem]) {
    let Some(range) = at_prefix_replace_range(source, position) else {
        return;
    };
    for item in items {
        let new_text = item.insert_text.as_deref().unwrap_or(&item.label);
        if new_text.starts_with('@') {
            item.text_edit = Some(CompletionTextEdit::Edit(TextEdit {
                range,
                new_text: new_text.to_owned(),
            }));
        }
    }
}

fn comment_directive_items() -> Vec<CompletionItem> {
    vec![
        snippet_item(
            "@world",
            CompletionItemKind::KEYWORD,
            "directive",
            "@world ${1:arena_demo}",
            "Bind this .dmk spell card to a specific .world scenario in Kiseki Studio.",
            "0",
        ),
        snippet_item(
            "@shader",
            CompletionItemKind::KEYWORD,
            "directive",
            "@shader ${1:shader_custom_01.wgsl}",
            "Bind this .dmk spell card to a custom .wgsl billboard shader in Kiseki Studio.",
            "0",
        ),
        snippet_item(
            "@texture",
            CompletionItemKind::KEYWORD,
            "directive",
            "@texture ${1:custom_asset} ${2:textures/icon.png} ${3|billboard,quad,sphere|}",
            "Preview a custom `extern { asset { ... } }` in Kiseki Studio using a PNG texture on a billboard, 3D quad, or UV sphere.",
            "0",
        ),
        snippet_item(
            "@param",
            CompletionItemKind::KEYWORD,
            "directive",
            "@param ${1:seed} ${2:1.0}",
            "Override a `main(param = default)` scalar value for Kiseki Studio preview.",
            "0",
        ),
        snippet_item(
            "@tag",
            CompletionItemKind::KEYWORD,
            "directive",
            "@tag ${1:target} ${2:player_0}",
            "Declare or alias a preview entity tag in Kiseki Studio.",
            "0",
        ),
        snippet_item(
            "@anchor",
            CompletionItemKind::KEYWORD,
            "directive",
            "@anchor ${1:caster_eye} ${2:0}",
            "Bind an `extern { anchor { ... } }` symbol to a preview anchor slot in Kiseki Studio.",
            "0",
        ),
    ]
}

fn extern_symbol_items(kind: ExternKind, scope: &ScopeTable, pad: &str) -> Vec<CompletionItem> {
    match kind {
        ExternKind::Asset => BUILTIN_STUDIO_ASSETS
            .iter()
            .filter(|(name, _)| !scope.extern_assets.iter().any(|e| e == name))
            .map(|&(name, doc)| {
                let mut item =
                    symbol_item(name.to_owned(), CompletionItemKind::VALUE, "studio asset", doc, "0");
                if !pad.is_empty() {
                    item.insert_text = Some(format!("{pad}{name}"));
                }
                item
            })
            .collect(),
        ExternKind::Tag => ["living", "caster", "player", "boss"]
            .into_iter()
            .filter(|name| !scope.extern_tags.iter().any(|e| e == name))
            .map(|name| {
                let mut item = symbol_item(
                    name.to_owned(),
                    CompletionItemKind::VALUE,
                    "entity tag",
                    "Common host snapshot entity tag.",
                    "0",
                );
                if !pad.is_empty() {
                    item.insert_text = Some(format!("{pad}{name}"));
                }
                item
            })
            .collect(),
        ExternKind::Anchor | ExternKind::Material => Vec::new(),
    }
}

fn behavior_compose_items(behaviors: &[DeclSig], pad: &str) -> Vec<CompletionItem> {
    let mut items: Vec<CompletionItem> = behaviors
        .iter()
        .map(|b| decl_call_item(b, CompletionItemKind::FUNCTION, "behavior", pad, "0"))
        .collect();
    items.push(snippet_item(
        "{ on time(...) { ... } }",
        CompletionItemKind::SNIPPET,
        "inline behavior",
        &format!("{pad}{{ on time(${{1:0.8}}) {{ ${{2:stop()}} }} }}"),
        "Anonymous inline behavior block attached directly to this shot.",
        "1",
    ));
    items
}

fn repeat_shape_items() -> Vec<CompletionItem> {
    let mut items = catalog_completion_items(LanguageKind::Dmk, "pattern", "", "0");
    // `sphere` is categorized under "sdf" in catalog, but also serves as a 3D Fibonacci sphere pattern.
    items.push(snippet_item(
        "sphere",
        CompletionItemKind::FUNCTION,
        "sphere(radius: r, phase: deg)",
        "sphere(radius: ${1:1.5}, phase: ${2:0.0})",
        "Distributes N projectiles evenly on a 3D Fibonacci sphere.",
        "0",
    ));
    items
}

fn repeat_target_items(scope: &ScopeTable, pad: &str) -> Vec<CompletionItem> {
    let mut items = shot_decl_items(&scope.shots, pad, "0");
    for v in &scope.vars {
        if matches!(v.kind, VarKind::LocalLet | VarKind::GlobalLet) {
            let mut item = symbol_item(
                v.name.clone(),
                CompletionItemKind::VARIABLE,
                &v.detail,
                "In-scope `let` binding.",
                "1",
            );
            if !pad.is_empty() {
                item.insert_text = Some(format!("{pad}{}", v.name));
            }
            items.push(item);
        }
    }
    items.push(snippet_item(
        "alt",
        CompletionItemKind::FUNCTION,
        "alt(shot_a, shot_b, ...)",
        &format!("{pad}alt(${{1:shot_a}}, ${{2:shot_b}})"),
        "Cycle through multiple shots across repeat indices.",
        "2",
    ));
    items
}

fn complete_call_arg(call: &ActiveCall, scope: &ScopeTable, pad: &str) -> Vec<CompletionItem> {
    let callee = call.callee.as_str();

    // 1. Named argument value enum overrides (`mode:`, `axis:`).
    if call.in_value {
        if callee == "cycle" && call.current_key.as_deref() == Some("mode") {
            return vec![
                enum_item("smooth", "ColorCycleMode::Smooth", pad, "Smoothly interpolate between palette stops.", "0"),
                enum_item("step", "ColorCycleMode::Step", pad, "Snap instantaneously between palette stops.", "0"),
            ];
        }
        if callee == "wave" && call.current_key.as_deref() == Some("axis") {
            return vec![
                enum_item("z", "horizontal axis", pad, "Oscillate horizontally along local Z.", "0"),
                enum_item("y", "vertical axis", pad, "Oscillate vertically along local Y.", "0"),
            ];
        }
        // User-defined template named argument value (`callee(param: <cursor>)`).
        if let Some(expected_ty) = lookup_user_param_type(call, scope) {
            return complete_for_expected_type(expected_ty, scope, pad);
        }
        // Any other `key: <cursor>` value position -> expression completions.
        let mut items = Vec::new();
        if call.in_color_field {
            items.extend(color_constructor_items(pad, "0"));
        }
        items.extend(expression_items(scope, pad));
        return items;
    }

    // 2. Specialized positional call contexts.
    match callee {
        "emit" => {
            if call.arg_index == 0 {
                let mut items: Vec<CompletionItem> = scope
                    .emitters
                    .iter()
                    .map(|e| decl_call_item(e, CompletionItemKind::FUNCTION, "emitter", pad, "0"))
                    .collect();
                items.extend(shot_decl_items(&scope.shots, pad, "1"));
                for v in &scope.vars {
                    if matches!(v.kind, VarKind::LocalLet | VarKind::GlobalLet) {
                        items.push(symbol_item(
                            v.name.clone(),
                            CompletionItemKind::VARIABLE,
                            &v.detail,
                            "In-scope `let` binding (e.g. shot with behavior).",
                            "0",
                        ));
                    }
                }
                return items;
            }
            return catalog_named_arg_items("emit", &call.named_used, pad);
        }
        "burst" => {
            let mut items: Vec<CompletionItem> = scope
                .emitters
                .iter()
                .map(|e| decl_call_item(e, CompletionItemKind::FUNCTION, "emitter", pad, "0"))
                .collect();
            for v in &scope.vars {
                if matches!(v.kind, VarKind::LocalLet | VarKind::GlobalLet) {
                    items.push(symbol_item(
                        v.name.clone(),
                        CompletionItemKind::VARIABLE,
                        &v.detail,
                        "In-scope `let` emitter binding.",
                        "1",
                    ));
                }
            }
            return items;
        }
        "alt" => {
            let mut items = shot_decl_items(&scope.shots, pad, "0");
            for v in &scope.vars {
                if matches!(v.kind, VarKind::LocalLet | VarKind::GlobalLet) {
                    items.push(symbol_item(
                        v.name.clone(),
                        CompletionItemKind::VARIABLE,
                        &v.detail,
                        "In-scope `let` shot binding.",
                        "1",
                    ));
                }
            }
            return items;
        }
        "homing" | "enter" | "exit" if call.arg_index == 0 => {
            let mut items: Vec<CompletionItem> = scope
                .extern_tags
                .iter()
                .map(|t| {
                    let mut item = symbol_item(
                        t.clone(),
                        CompletionItemKind::VALUE,
                        "extern tag",
                        "Entity tag declared in `extern { tag { ... } }`.",
                        "0",
                    );
                    if !pad.is_empty() {
                        item.insert_text = Some(format!("{pad}{t}"));
                    }
                    item
                })
                .collect();
            items.extend(expression_items(scope, pad));
            return items;
        }
        "reset" if call.arg_index == 0 => {
            return vec![
                enum_item("all", "reset(all)", "", "Restore both appearance and velocity to base values.", "0"),
                enum_item("style", "reset(style)", "", "Restore color, emissive, and scale to base values.", "0"),
                enum_item("speed", "reset(speed)", "", "Restore velocity/speed to base values.", "0"),
            ];
        }
        "cycle" => {
            if call.arg_index >= 1 {
                let mut items = Vec::new();
                if !call.named_used.iter().any(|k| k == "freq") {
                    items.push(named_prop_item(
                        "freq",
                        "f64 (Hz)",
                        &format!("{pad}freq: ${{1:1.5}}"),
                        "Color cycle frequency in Hz.",
                    ));
                }
                if !call.named_used.iter().any(|k| k == "mode") {
                    items.push(named_prop_item(
                        "mode",
                        "smooth | step",
                        &format!("{pad}mode: ${{1|smooth,step|}}"),
                        "Interpolation mode: `smooth` or `step`.",
                    ));
                }
                return items;
            }
            return color_constructor_items(pad, "0");
        }
        "color" if call.arg_index == 0 => {
            let mut items = color_constructor_items(pad, "0");
            items.extend(expression_items(scope, pad));
            return items;
        }
        _ => {}
    }

    // 3. Generic catalog-driven named parameter + positional expression completion.
    if let Some(spec) = find_call(LanguageKind::Dmk, callee) {
        let mut items = catalog_named_arg_items(callee, &call.named_used, pad);
        let accepts_positional = !spec.positional.is_empty() || callee == "envelope";
        if accepts_positional || items.is_empty() {
            items.extend(expression_items(scope, pad));
        }
        return items;
    }

    // 4. User-defined `shot` / `behavior` / `emitter` / `fn` call arguments.
    let mut items = Vec::new();
    if let Some(decl) = scope
        .shots
        .iter()
        .chain(scope.behaviors.iter())
        .chain(scope.emitters.iter())
        .find(|d| d.name == callee)
        && let Some(ref params_str) = decl.params
    {
        for raw_param in split_top_level_csv(params_str) {
            let lhs = raw_param.split('=').next().unwrap_or(raw_param);
            let pname = lhs.split(':').next().unwrap_or(lhs).trim();
            if !pname.is_empty() && !call.named_used.iter().any(|k| k == pname) {
                items.push(named_prop_item(
                    pname,
                    raw_param,
                    &format!("{pad}{pname}: ${{1:0.0}}"),
                    &format!("Named parameter of `{}`.", decl.name),
                ));
            }
        }
    }
    if let Some(expected_ty) = lookup_user_param_type(call, scope) {
        items.extend(complete_for_expected_type(expected_ty, scope, pad));
    } else {
        items.extend(expression_items(scope, pad));
    }
    items
}

fn type_annotation_items(slot_scope: TypeSlotScope, pad: &str) -> Vec<CompletionItem> {
    let all: &[(&str, &str, &str)] = match slot_scope {
        TypeSlotScope::MainOnly => &[
            ("num", "f64 scalar", "Load-time scalar parameter exposed in `.kir` BindingManifest."),
            ("any", "any value", "Unconstrained scalar parameter."),
        ],
        TypeSlotScope::FnOnly => &[
            ("num", "f64 scalar", "Compile-time floating-point scalar."),
            ("vec3", "(x, y, z)", "Compile-time 3D vector."),
            ("any", "any value", "Accepts either `num` or `vec3`."),
        ],
        TypeSlotScope::General => &[
            ("num", "f64 scalar", "Compile-time floating-point scalar."),
            ("vec3", "(x, y, z)", "Compile-time 3D vector."),
            ("color", "RGBA color", "Color value (`rgb`, `rgba`, `hsv`, `hsva`, `hex`)."),
            ("shot", "shot blueprint", "Static projectile blueprint, template call, or `shot with behavior`."),
            ("behavior", "trigger behavior", "Event-driven behavior template, `b1 + b2`, or `{ on ... }`."),
            ("emitter", "spawn emitter", "Spatial emission formation template or instance."),
            ("sdf", "3D SDF hitbox", "Signed distance field expression (`sphere`, `capsule`, `union`, ...)."),
            ("trajectory", "closed-form curve", "Analytical trajectory expression (`linear`, `accel`, `arc`, `wave`, `spline`)."),
            ("asset", "extern asset", "Host-resolved asset symbol declared in `extern { asset { ... } }`."),
            ("anchor", "extern anchor", "Host-resolved anchor symbol declared in `extern { anchor { ... } }`."),
            ("material", "extern material", "Host-resolved material symbol declared in `extern { material { ... } }`."),
            ("tag", "extern tag", "Entity tag declared in `extern { tag { ... } }`."),
            ("list", "list<T>", "Compile-time list (use `list<T>` for element type checking)."),
            ("any", "any value", "Accepts any compile-time value."),
        ],
    };
    let mut items = Vec::with_capacity(all.len() + 1);
    for &(name, detail, doc) in all {
        let mut item = symbol_item(name.to_owned(), CompletionItemKind::TYPE_PARAMETER, detail, doc, "0");
        if !pad.is_empty() {
            item.insert_text = Some(format!("{pad}{name}"));
        }
        items.push(item);
    }
    if slot_scope == TypeSlotScope::General {
        items.push(snippet_item(
            "list<T>",
            CompletionItemKind::TYPE_PARAMETER,
            "typed list",
            &format!("{pad}list<${{1:num}}>"),
            "Typed compile-time list validating every element against `T`.",
            "0",
        ));
    }
    items
}

fn lookup_user_param_type<'a>(call: &ActiveCall, scope: &'a ScopeTable) -> Option<&'a str> {
    let decl = scope
        .fns
        .iter()
        .chain(scope.shots.iter())
        .chain(scope.behaviors.iter())
        .chain(scope.emitters.iter())
        .find(|d| d.name == call.callee)?;
    let params_str = decl.params.as_deref()?;
    let params = split_top_level_csv(params_str);
    let raw_param = if let Some(ref key) = call.current_key {
        params.into_iter().find(|p| {
            let lhs = p.split('=').next().unwrap_or(p);
            lhs.split(':').next().unwrap_or(lhs).trim() == key
        })?
    } else {
        *params.get(call.arg_index)?
    };
    let lhs = raw_param.split('=').next().unwrap_or(raw_param);
    let (_, ty_raw) = lhs.split_once(':')?;
    Some(ty_raw.trim())
}

fn complete_for_expected_type(expected_ty: &str, scope: &ScopeTable, pad: &str) -> Vec<CompletionItem> {
    match expected_ty {
        "shot" => {
            let mut items = shot_decl_items(&scope.shots, pad, "0");
            items.extend(expression_items(scope, pad));
            items
        }
        "behavior" => {
            let mut items = behavior_compose_items(&scope.behaviors, pad);
            items.extend(expression_items(scope, pad));
            items
        }
        "emitter" => {
            let mut items: Vec<CompletionItem> = scope
                .emitters
                .iter()
                .map(|e| decl_call_item(e, CompletionItemKind::FUNCTION, "emitter", pad, "0"))
                .collect();
            items.extend(expression_items(scope, pad));
            items
        }
        "asset" => scope
            .extern_assets
            .iter()
            .map(|a| {
                let mut item = symbol_item(
                    a.clone(),
                    CompletionItemKind::VALUE,
                    "extern asset",
                    "Asset symbol declared in `extern { asset { ... } }`.",
                    "0",
                );
                if !pad.is_empty() {
                    item.insert_text = Some(format!("{pad}{a}"));
                }
                item
            })
            .collect(),
        "anchor" => scope
            .extern_anchors
            .iter()
            .map(|a| {
                let mut item = symbol_item(
                    a.clone(),
                    CompletionItemKind::VALUE,
                    "extern anchor",
                    "Anchor symbol declared in `extern { anchor { ... } }`.",
                    "0",
                );
                if !pad.is_empty() {
                    item.insert_text = Some(format!("{pad}{a}"));
                }
                item
            })
            .collect(),
        "material" => scope
            .extern_materials
            .iter()
            .map(|m| {
                let mut item = symbol_item(
                    m.clone(),
                    CompletionItemKind::VALUE,
                    "extern material",
                    "Material symbol declared in `extern { material { ... } }`.",
                    "0",
                );
                if !pad.is_empty() {
                    item.insert_text = Some(format!("{pad}{m}"));
                }
                item
            })
            .collect(),
        "tag" => scope
            .extern_tags
            .iter()
            .map(|t| {
                let mut item = symbol_item(
                    t.clone(),
                    CompletionItemKind::VALUE,
                    "extern tag",
                    "Entity tag declared in `extern { tag { ... } }`.",
                    "0",
                );
                if !pad.is_empty() {
                    item.insert_text = Some(format!("{pad}{t}"));
                }
                item
            })
            .collect(),
        "color" => {
            let mut items = color_constructor_items(pad, "0");
            items.extend(expression_items(scope, pad));
            items
        }
        "sdf" => {
            let mut items = catalog_completion_items(LanguageKind::Dmk, "sdf", pad, "0");
            items.extend(expression_items(scope, pad));
            items
        }
        "trajectory" => {
            let mut items = catalog_completion_items(LanguageKind::Dmk, "trajectory", pad, "0");
            items.extend(expression_items(scope, pad));
            items
        }
        _ => expression_items(scope, pad),
    }
}

fn complete_field_value(field: &str, scope: &ScopeTable, pad: &str) -> Vec<CompletionItem> {
    match field {
        "trajectory" => catalog_completion_items(LanguageKind::Dmk, "trajectory", pad, "0"),
        "sdf" => catalog_completion_items(LanguageKind::Dmk, "sdf", pad, "0"),
        "color" => {
            let mut items = color_constructor_items(pad, "0");
            items.extend(expression_items(scope, pad));
            items
        }
        "lifetime" => {
            let mut items = vec![snippet_item(
                "envelope",
                CompletionItemKind::FUNCTION,
                "envelope(total, telegraph:, expand:, collapse:)",
                &format!(
                    "{pad}envelope(${{1:4.0}}, telegraph: ${{2:0.8}}, expand: ${{3:0.15}}, collapse: ${{4:0.22}})"
                ),
                "4-stage lifecycle envelope: non-colliding telegraph -> expand -> hold -> collapse.",
                "0",
            )];
            items.extend(expression_items(scope, pad));
            items
        }
        "asset" => {
            let mut items = Vec::new();
            for name in &scope.extern_assets {
                let mut item = symbol_item(
                    name.clone(),
                    CompletionItemKind::VALUE,
                    "extern asset",
                    "Asset symbol declared in `extern { asset { ... } }`.",
                    "0",
                );
                if !pad.is_empty() {
                    item.insert_text = Some(format!("{pad}{name}"));
                }
                items.push(item);
            }
            for &(name, doc) in BUILTIN_STUDIO_ASSETS {
                if scope.extern_assets.iter().any(|e| e == name) {
                    continue;
                }
                let mut item = symbol_item(
                    name.to_owned(),
                    CompletionItemKind::VALUE,
                    "studio asset (declare in extern)",
                    doc,
                    "2",
                );
                if !pad.is_empty() {
                    item.insert_text = Some(format!("{pad}{name}"));
                }
                items.push(item);
            }
            items
        }
        "attach" => vec![
            enum_item("follow", "AttachMode::Follow", pad, "Continuously follow the active anchor after birth.", "0"),
            enum_item("spawn", "AttachMode::Spawn", pad, "Sample the active anchor once at birth, then fly independently.", "0"),
            enum_item("world", "AttachMode::World", pad, "Spawn directly in fixed world coordinates, ignoring anchors.", "0"),
        ],
        "hit" => vec![
            enum_item("despawn", "HitPolicy::Despawn", pad, "Despawn projectile on first entity hit (default).", "0"),
            enum_item("pierce", "HitPolicy::Pierce", pad, "Pass through entities without despawning.", "0"),
            enum_item("none", "HitPolicy::None", pad, "Pure visual projectile with collision disabled.", "0"),
        ],
        "anchor" | "spawn_origin" => scope
            .extern_anchors
            .iter()
            .map(|a| {
                let mut item = symbol_item(
                    a.clone(),
                    CompletionItemKind::VALUE,
                    "extern anchor",
                    "Anchor declared in `extern { anchor { ... } }`.",
                    "0",
                );
                if !pad.is_empty() {
                    item.insert_text = Some(format!("{pad}{a}"));
                }
                item
            })
            .collect(),
        _ => expression_items(scope, pad),
    }
}

fn complete_block_item(block: BlockKind) -> Vec<CompletionItem> {
    match block {
        BlockKind::Extern | BlockKind::ExternSection(_) => vec![
            snippet_item("asset", CompletionItemKind::KEYWORD, "asset { ... }", "asset { ${1:orb_glow}, ${2:star_5} }", "Declare symbolic visual assets resolved by the host renderer.", "0"),
            snippet_item("anchor", CompletionItemKind::KEYWORD, "anchor { ... }", "anchor { ${1:boss_origin} }", "Declare named world-space anchor bindings.", "0"),
            snippet_item("material", CompletionItemKind::KEYWORD, "material { ... }", "material { ${1:plasma} }", "Declare symbolic material contracts.", "0"),
            snippet_item("tag", CompletionItemKind::KEYWORD, "tag { ... }", "tag { ${1:living} }", "Declare required host snapshot entity tags.", "0"),
        ],
        BlockKind::Shot => vec![
            snippet_item("trajectory", CompletionItemKind::FIELD, "Trajectory", "trajectory: linear(${1:6.0})", "Closed-form analytical trajectory primitive.", "0"),
            snippet_item("sdf", CompletionItemKind::FIELD, "SdfExpr", "sdf: sphere(${1:0.25})", "3D SDF hitbox expression.", "0"),
            snippet_item("lifetime", CompletionItemKind::FIELD, "f64 | envelope(...)", "lifetime: ${1:5.0}", "Natural lifetime in seconds, or `envelope(...)`.", "0"),
            snippet_item("color", CompletionItemKind::FIELD, "Color | cycle(...)", "color: hex(\"${1:#FF334D}\")", "Base color (`rgb`, `rgba`, `hsv`, `hsva`, `hex`, or `cycle(...)`).", "0"),
            snippet_item("emissive", CompletionItemKind::FIELD, "f64", "emissive: ${1:1.8}", "Base HDR emissive intensity.", "0"),
            snippet_item("asset", CompletionItemKind::FIELD, "symbol", "asset: ${1:star_5}", "Symbolic visual asset declared in `extern { asset { ... } }`.", "0"),
            snippet_item("scale", CompletionItemKind::FIELD, "f32", "scale: ${1:1.0}", "Base scale multiplier (> 0).", "1"),
            snippet_item("scale_rate", CompletionItemKind::FIELD, "f32", "scale_rate: ${1:0.0}", "Linear scale growth/shrink rate per second.", "1"),
            snippet_item("spin", CompletionItemKind::FIELD, "deg/s", "spin: ${1:60.0}", "Visual spin angular velocity in degrees/sec.", "1"),
            snippet_item("radius", CompletionItemKind::FIELD, "f64", "radius: ${1:0.25}", "Optional explicit bounding radius override.", "1"),
            snippet_item("hit", CompletionItemKind::FIELD, "despawn | pierce | none", "hit: ${1|despawn,pierce,none|}", "Collision & despawn policy.", "1"),
            snippet_item("attach", CompletionItemKind::FIELD, "follow | spawn | world", "attach: ${1|follow,spawn,world|}", "Per-shot anchor attachment policy.", "1"),
            snippet_item("anchor", CompletionItemKind::FIELD, "symbol", "anchor: ${1:boss}", "Continuously follow a named `extern` anchor.", "1"),
            snippet_item("spawn_origin", CompletionItemKind::FIELD, "symbol", "spawn_origin: ${1:boss}", "Sample a named `extern` anchor once at birth.", "1"),
            snippet_item("let", CompletionItemKind::KEYWORD, "let <name> = <expr>", "let ${1:val} = ${2:0.0}", "Local compile-time binding inside this shot.", "2"),
        ],
        BlockKind::Behavior => vec![
            snippet_item("on spawn", CompletionItemKind::KEYWORD, "on spawn { ... }", "on spawn {\n    homing(${1:living}, ${2:10.0})\n}", "Fires at projectile birth (tau = 0).", "0"),
            snippet_item("on time", CompletionItemKind::KEYWORD, "on time(dt) { ... }", "on time(${1:0.8}) {\n    stop()\n}", "Fires at local projectile elapsed time dt > 0.", "0"),
            snippet_item("on spell_time", CompletionItemKind::KEYWORD, "on spell_time(t) { ... }", "on spell_time(${1:1.8}) {\n    stop()\n}", "Fires at global spell clock timestamp t.", "0"),
            snippet_item("on expire", CompletionItemKind::KEYWORD, "on expire { ... }", "on expire {\n    burst(${1:bloom_ring})\n}", "Fires at the projectile's exact lifetime expiration.", "0"),
            snippet_item("on every", CompletionItemKind::KEYWORD, "on every(dt [, start, count]) { ... }", "on every(${1:0.4}) {\n    turn(${2:25.0})\n}", "Compile-time periodic trigger every dt seconds.", "0"),
            snippet_item("on wall_hit", CompletionItemKind::KEYWORD, "on wall_hit { ... }", "on wall_hit {\n    reflect(${1:0.92}, ${2:3})\n}", "Fires on terrain/wall collision.", "0"),
            snippet_item("on enter", CompletionItemKind::KEYWORD, "on enter(filter, r) { ... }", "on enter(${1:living & !caster}, ${2:2.8}) {\n    speed_scale(${3:0.25})\n}", "Fires when a matching entity enters proximity radius.", "0"),
            snippet_item("on exit", CompletionItemKind::KEYWORD, "on exit(filter, r) { ... }", "on exit(${1:living & !caster}, ${2:2.8}) {\n    reset()\n}", "Fires when a matching entity exits proximity radius.", "0"),
            snippet_item("let", CompletionItemKind::KEYWORD, "let <name> = <expr>", "let ${1:val} = ${2:0.0}", "Local compile-time binding.", "2"),
            snippet_item("for", CompletionItemKind::KEYWORD, "for <var> in a..b { ... }", "for ${1:i} in 0..${2:4} {\n    \n}", "Compile-time loop generating timed triggers.", "2"),
            snippet_item("if", CompletionItemKind::KEYWORD, "if <cond> { ... }", "if ${1:cond} {\n    \n}", "Compile-time conditional block.", "2"),
        ],
        BlockKind::OnBlock { is_wall_hit } => {
            let mut items = vec![
                snippet_item("stop", CompletionItemKind::FUNCTION, "stop()", "stop()", "Freeze projectile (`speed_scale = 0`, `accel = (0, 0, 0)`).", "0"),
                snippet_item("speed", CompletionItemKind::FUNCTION, "speed(v)", "speed(${1:8.0})", "Set explicit outgoing speed >= 0.", "0"),
                snippet_item("speed_scale", CompletionItemKind::FUNCTION, "speed_scale(factor)", "speed_scale(${1:0.25})", "Scale outgoing speed relative to initial base speed.", "0"),
                snippet_item("turn", CompletionItemKind::FUNCTION, "turn(yaw [, pitch])", "turn(${1:45.0})", "Rotate outgoing velocity vector in degrees.", "0"),
                snippet_item("accel", CompletionItemKind::FUNCTION, "accel(ax, ay, az)", "accel(${1:0.0}, ${2:-9.8}, ${3:0.0})", "Apply constant acceleration vector.", "0"),
                snippet_item("omega", CompletionItemKind::FUNCTION, "omega(deg/s)", "omega(${1:180.0})", "Override CircularArc angular velocity.", "0"),
                snippet_item("omega_scale", CompletionItemKind::FUNCTION, "omega_scale(factor)", "omega_scale(${1:-1.0})", "Scale CircularArc angular velocity relative to initial omega.", "0"),
                snippet_item("homing", CompletionItemKind::FUNCTION, "homing(tag, speed)", "homing(${1:living}, ${2:10.0})", "Re-aim toward snapshot-tracked entity tag.", "0"),
                snippet_item("color", CompletionItemKind::FUNCTION, "color(c | cycle(...))", "color(${1:hsv(132.0, 0.9, 1.0)})", "Override static or cycling color.", "0"),
                snippet_item("emissive", CompletionItemKind::FUNCTION, "emissive(v)", "emissive(${1:2.8})", "Override HDR emissive intensity.", "0"),
                snippet_item("scale", CompletionItemKind::FUNCTION, "scale(v)", "scale(${1:1.2})", "Override scale multiplier (> 0).", "0"),
                snippet_item("scale_rate", CompletionItemKind::FUNCTION, "scale_rate(v)", "scale_rate(${1:0.0})", "Override linear scale growth/shrink rate.", "0"),
                snippet_item("burst", CompletionItemKind::FUNCTION, "burst(emitter)", "burst(${1:sub_emitter})", "Compile-time 1->N burst split.", "0"),
                snippet_item("reset", CompletionItemKind::FUNCTION, "reset([all|style|speed])", "reset()", "Restore base appearance and/or speed.", "0"),
                snippet_item("kill", CompletionItemKind::FUNCTION, "kill()", "kill()", "Terminate projectile at trigger timestamp.", "0"),
                snippet_item("let", CompletionItemKind::KEYWORD, "let <name> = <expr>", "let ${1:val} = ${2:0.0}", "Local compile-time binding.", "2"),
                snippet_item("if", CompletionItemKind::KEYWORD, "if <cond> { ... }", "if ${1:cond} {\n    \n}", "Compile-time conditional block.", "2"),
            ];
            let reflect_rank = if is_wall_hit { "0" } else { "1" };
            items.push(snippet_item(
                "reflect",
                CompletionItemKind::FUNCTION,
                "reflect(restitution, max_bounces)",
                "reflect(${1:0.92}, ${2:3})",
                "Elastic wall reflection (`on wall_hit` only).",
                reflect_rank,
            ));
            items
        }
        BlockKind::Emitter => vec![
            snippet_item("repeat ring", CompletionItemKind::KEYWORD, "repeat N ring(...): shot", "repeat ${1:24} ring(radius: ${2:1.2}, phase: 0.0): ${3:orb}", "Emit a circular ring pattern.", "0"),
            snippet_item("repeat fan", CompletionItemKind::KEYWORD, "repeat N fan(...): shot", "repeat ${1:9} fan(spread: ${2:60.0}, radius: ${3:1.0}, phase: ${4:-30.0}): ${5:orb}", "Emit an angular fan pattern.", "0"),
            snippet_item("repeat spiral", CompletionItemKind::KEYWORD, "repeat N spiral(...): shot", "repeat ${1:24} spiral(turns: ${2:1.5}, radius_start: 0.5, radius_end: 2.5, dt: 0.04): ${3:orb}", "Emit a time-staggered spiral pattern.", "0"),
            snippet_item("repeat point", CompletionItemKind::KEYWORD, "repeat 1 point(...): shot", "repeat 1 point(x: 0.0, y: 0.0, z: 0.0, yaw: 0.0): ${1:orb}", "Emit a single point shot.", "0"),
            snippet_item("repeat sphere", CompletionItemKind::KEYWORD, "repeat N sphere(...): shot", "repeat ${1:32} sphere(radius: ${2:1.5}, phase: 0.0): ${3:orb}", "Emit a 3D Fibonacci sphere pattern.", "1"),
            snippet_item("repeat line", CompletionItemKind::KEYWORD, "repeat N line(...): shot", "repeat ${1:9} line(start: (0.0, 0.0, -3.0), end: (0.0, 0.0, 3.0)): ${2:orb}", "Emit shots along a 3D line segment.", "1"),
            snippet_item("repeat polygon", CompletionItemKind::KEYWORD, "repeat N polygon(...): shot", "repeat ${1:30} polygon(sides: ${2:5}, radius: ${3:2.0}): ${4:orb}", "Emit shots along a regular polygon perimeter.", "1"),
            snippet_item("repeat star", CompletionItemKind::KEYWORD, "repeat N star(...): shot", "repeat ${1:40} star(points: ${2:5}, outer: ${3:2.5}, inner: ${4:1.0}): ${5:orb}", "Emit shots along an N-pointed star perimeter.", "1"),
            snippet_item("repeat helix", CompletionItemKind::KEYWORD, "repeat N helix(...): shot", "repeat ${1:24} helix(radius: ${2:1.5}, height: ${3:4.0}, turns: ${4:2.0}): ${5:orb}", "Emit shots along a 3D helical column.", "1"),
            snippet_item("repeat grid", CompletionItemKind::KEYWORD, "repeat N grid(...): shot", "repeat ${1:12} grid(cols: ${2:4}, rows: ${3:3}, spacing: ${4:0.8}): ${5:orb}", "Emit shots in a 2D rectangular grid.", "1"),
            snippet_item("let", CompletionItemKind::KEYWORD, "let <name> = <expr>", "let ${1:val} = ${2:0.0}", "Local compile-time binding.", "2"),
            snippet_item("for", CompletionItemKind::KEYWORD, "for <var> in a..b { ... }", "for ${1:i} in 0..${2:8} {\n    \n}", "Compile-time loop inside emitter.", "2"),
            snippet_item("if", CompletionItemKind::KEYWORD, "if <cond> { ... }", "if ${1:cond} {\n    \n}", "Compile-time conditional block.", "2"),
        ],
        BlockKind::Main => vec![
            snippet_item("emit", CompletionItemKind::KEYWORD, "emit(target, at: ...)", "emit(${1:ring_burst}, at: ${2:0.0})", "Schedule an emitter or direct shot inside main.", "0"),
            snippet_item("phase", CompletionItemKind::KEYWORD, "phase <name> { }", "phase ${1:opening} {\n    \n}", "Named timeline phase scheduling deterministic emitter waves.", "0"),
            snippet_item("for", CompletionItemKind::KEYWORD, "for <var> in a..b { ... }", "for ${1:w} in 0..${2:16} {\n    emit(${3:ring_burst}, at: ${1:w} * 0.1)\n}", "Compile-time bounded loop (`..` or `..=`).", "1"),
            snippet_item("let", CompletionItemKind::KEYWORD, "let <name> = <expr>", "let ${1:val} = ${2:0.0}", "Local compile-time constant, shot, behavior, or emitter binding.", "1"),
            snippet_item("if", CompletionItemKind::KEYWORD, "if <cond> { ... }", "if ${1:cond} {\n    \n}", "Compile-time conditional block.", "1"),
        ],
        BlockKind::Phase => vec![
            snippet_item("emit", CompletionItemKind::KEYWORD, "emit(target, at: ...)", "emit(${1:ring_burst}, at: ${2:0.0})", "Schedule an emitter or direct shot wave inside this phase.", "0"),
            snippet_item("for", CompletionItemKind::KEYWORD, "for <var> in a..b { ... }", "for ${1:w} in 0..${2:16} {\n    emit(${3:ring_burst}, at: ${1:w} * 0.1, phase: ${1:w} * 15.0)\n}", "Compile-time bounded loop (`..` or `..=`).", "0"),
            snippet_item("let", CompletionItemKind::KEYWORD, "let <name> = <expr>", "let ${1:val} = ${2:0.0}", "Local compile-time constant, shot, behavior, or emitter binding.", "0"),
            snippet_item("if", CompletionItemKind::KEYWORD, "if <cond> { ... }", "if ${1:cond} {\n    \n}", "Compile-time conditional block.", "1"),
        ],
        BlockKind::TopLevel => vec![
            snippet_item("use", CompletionItemKind::KEYWORD, "use { a, b } from \"./path\"", "use { ${1:base_orb} } from \"./${2:common}\"", "Import symbols from a file-relative `.dmk` module.", "0"),
            snippet_item("extern", CompletionItemKind::KEYWORD, "extern { ... }", "extern {\n    asset { ${1:orb_glow}, ${2:star_5} }\n}", "Declare host-provided visual assets, anchors, materials, and entity tags.", "0"),
            snippet_item("let", CompletionItemKind::KEYWORD, "let <NAME> = <expr>", "let ${1:SPEED} = ${2:6.0}", "Declare a compile-time constant, vector, shot, or behavior value.", "0"),
            snippet_item("fn", CompletionItemKind::KEYWORD, "fn <name>(x) = <expr>", "fn ${1:ease_out}(${2:t}) = ${3:1.0 - (1.0 - t) * (1.0 - t)}", "Declare a pure compile-time scalar or Vec3 formula function.", "0"),
            snippet_item("shot", CompletionItemKind::KEYWORD, "shot <name> { }", "shot ${1:star_shot} {\n    trajectory: linear(${2:6.0})\n    sdf: sphere(0.25)\n    lifetime: 5.0\n    color: hex(\"#FFD940\")\n    emissive: 2.0\n    asset: star_5\n}", "Declare a pure static shot template.", "0"),
            snippet_item("behavior", CompletionItemKind::KEYWORD, "behavior <name>(...) { }", "behavior ${1:time_stop}(${2:stop_at}) {\n    on spell_time(${2:stop_at}) {\n        stop()\n    }\n}", "Declare a reusable parameterized behavior template.", "0"),
            snippet_item("emitter", CompletionItemKind::KEYWORD, "emitter <name> { }", "emitter ${1:ring_burst} {\n    repeat ${2:24} ring(radius: ${3:1.2}, phase: 0.0): ${4:star_shot}\n}", "Declare a reusable spatial emission template.", "0"),
            snippet_item("@pose", CompletionItemKind::KEYWORD, "@pose(look|horizontal|world)", "@pose(${1|look,horizontal,world|})", "Set the program-level host orientation policy on the following `main` block.", "1"),
            snippet_item("main", CompletionItemKind::KEYWORD, "main(...) { }", "main {\n    emit(${1:ring_burst}, at: 0.0, repeat: 4, every: 0.5, phase_step: 7.5)\n}", "Declare the single program timeline entry point.", "0"),
        ],
    }
}

// ── Shared builders ──────────────────────────────────────────────────────────

fn expression_items(scope: &ScopeTable, pad: &str) -> Vec<CompletionItem> {
    let mut items = Vec::new();

    // 1. Lexically visible variables (innermost first: loop vars / local lets / params -> `0`, global lets -> `1`).
    for var in &scope.vars {
        let (kind, rank) = match var.kind {
            VarKind::LoopVar | VarKind::LocalLet | VarKind::Param => {
                (CompletionItemKind::VARIABLE, "0")
            }
            VarKind::GlobalLet => (CompletionItemKind::CONSTANT, "1"),
        };
        let mut item = symbol_item(
            var.name.clone(),
            kind,
            &var.detail,
            "Compile-time variable in current lexical scope.",
            rank,
        );
        if !pad.is_empty() {
            item.insert_text = Some(format!("{pad}{}", var.name));
        }
        items.push(item);
    }

    // 2. User-defined `fn` formulas (`1`).
    for f in &scope.fns {
        items.push(decl_call_item(f, CompletionItemKind::FUNCTION, "fn", pad, "1"));
    }

    // 3. Built-in math & vector functions (`3`).
    for &(name, sig, snip, doc) in MATH_BUILTINS {
        items.push(snippet_item(
            name,
            CompletionItemKind::FUNCTION,
            sig,
            &format!("{pad}{snip}"),
            doc,
            "3",
        ));
    }

    // 4. Constants & expression-level `if/else` (`3`).
    for &(name, detail, doc) in CONST_BUILTINS {
        let mut item = symbol_item(name.to_owned(), CompletionItemKind::CONSTANT, detail, doc, "3");
        if !pad.is_empty() {
            item.insert_text = Some(format!("{pad}{name}"));
        }
        items.push(item);
    }
    items.push(snippet_item(
        "if ... { } else { }",
        CompletionItemKind::KEYWORD,
        "conditional expression",
        &format!("{pad}if ${{1:cond}} {{ ${{2:1.0}} }} else {{ ${{3:0.0}} }}"),
        "Compile-time conditional value expression.",
        "3",
    ));

    items
}

fn color_constructor_items(pad: &str, rank: &str) -> Vec<CompletionItem> {
    let mut items = catalog_completion_items(LanguageKind::Dmk, "color", pad, rank);
    items.push(snippet_item(
        "cycle",
        CompletionItemKind::FUNCTION,
        "cycle([c0, c1, ...], freq: hz, mode: smooth|step)",
        &format!(
            "{pad}cycle([${{1:hex(\"#FF334D\")}}, ${{2:hex(\"#33CCFF\")}}], freq: ${{3:1.5}}, mode: ${{4|smooth,step|}})"
        ),
        "Animated color palette cycling between stops at `freq` Hz.",
        rank,
    ));
    items
}

fn catalog_named_arg_items(
    callee: &str,
    named_used: &[String],
    pad: &str,
) -> Vec<CompletionItem> {
    let Some(spec) = find_call(LanguageKind::Dmk, callee) else {
        return Vec::new();
    };
    spec.named
        .iter()
        .filter(|p| !named_used.iter().any(|used| used == p.name))
        .map(|p| {
            let placeholder = if p.default.is_empty() { p.name } else { p.default };
            named_prop_item(
                p.name,
                p.default,
                &format!("{pad}{}: ${{1:{placeholder}}}", p.name),
                p.desc,
            )
        })
        .collect()
}

fn shot_decl_items(shots: &[DeclSig], pad: &str, rank: &str) -> Vec<CompletionItem> {
    shots
        .iter()
        .map(|s| decl_call_item(s, CompletionItemKind::CLASS, "shot", pad, rank))
        .collect()
}

fn decl_call_item(
    decl: &DeclSig,
    kind: CompletionItemKind,
    label_kind: &str,
    pad: &str,
    rank: &str,
) -> CompletionItem {
    if let Some(ref params) = decl.params
        && !params.is_empty()
    {
        let mut idx = 1usize;
        let args = params
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|p| {
                let placeholder = p
                    .split_once('=')
                    .map(|(_, def)| def.trim())
                    .unwrap_or(p);
                let tok = format!("${{{idx}:{placeholder}}}");
                idx += 1;
                tok
            })
            .collect::<Vec<_>>()
            .join(", ");
        snippet_item(
            &decl.name,
            kind,
            &decl.header,
            &format!("{pad}{}({args})", decl.name),
            &format!("{label_kind} declared in this .dmk file."),
            rank,
        )
    } else {
        let mut item = symbol_item(
            decl.name.clone(),
            kind,
            label_kind,
            &format!("{label_kind} declared in this .dmk file."),
            rank,
        );
        if !pad.is_empty() {
            item.insert_text = Some(format!("{pad}{}", decl.name));
        }
        item
    }
}

/// Converts an LSP snippet template (e.g. `${1:foo}`, `${3|a,b,c|}`) into plain insertable text
/// for editors that do not expand VS Code tabstop placeholders.
pub fn strip_lsp_snippet(snippet: &str) -> String {
    let mut out = String::with_capacity(snippet.len());
    let bytes = snippet.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'$'
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'{'
            && let Some(rel_close) = snippet[i + 2..].find('}')
        {
            let inner = &snippet[i + 2..i + 2 + rel_close];
            if let Some((_, default_val)) = inner.split_once(':') {
                out.push_str(default_val);
            } else if let Some((_, choices)) = inner.split_once('|') {
                let first = choices
                    .trim_end_matches('|')
                    .split(',')
                    .next()
                    .unwrap_or("");
                out.push_str(first);
            }
            i = i + 2 + rel_close + 1;
            continue;
        }
        if let Some(ch) = snippet[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

fn symbol_item(
    label: String,
    kind: CompletionItemKind,
    detail: &str,
    doc: &str,
    rank: &str,
) -> CompletionItem {
    CompletionItem {
        sort_text: Some(format!("{rank}_{label}")),
        label,
        kind: Some(kind),
        detail: Some(detail.to_owned()),
        documentation: Some(Documentation::String(doc.to_owned())),
        ..CompletionItem::default()
    }
}

fn enum_item(label: &str, detail: &str, pad: &str, doc: &str, rank: &str) -> CompletionItem {
    CompletionItem {
        sort_text: Some(format!("{rank}_{label}")),
        label: label.to_owned(),
        kind: Some(CompletionItemKind::ENUM_MEMBER),
        detail: Some(detail.to_owned()),
        insert_text: Some(format!("{pad}{label}")),
        documentation: Some(Documentation::String(doc.to_owned())),
        ..CompletionItem::default()
    }
}

fn named_prop_item(name: &str, detail: &str, insert_text: &str, doc: &str) -> CompletionItem {
    CompletionItem {
        sort_text: Some(format!("0_{name}")),
        label: name.to_owned(),
        kind: Some(CompletionItemKind::PROPERTY),
        detail: if detail.is_empty() {
            None
        } else {
            Some(detail.to_owned())
        },
        insert_text: Some(insert_text.to_owned()),
        insert_text_format: Some(InsertTextFormat::SNIPPET),
        documentation: if doc.is_empty() {
            None
        } else {
            Some(Documentation::String(doc.to_owned()))
        },
        ..CompletionItem::default()
    }
}

fn catalog_completion_items(
    lang: LanguageKind,
    category: &'static str,
    pad: &str,
    rank: &str,
) -> Vec<CompletionItem> {
    calls_by_category(lang, category)
        .map(|spec| {
            snippet_item(
                spec.name(),
                CompletionItemKind::FUNCTION,
                &spec.display_signature(),
                &spec.completion_snippet(pad),
                &spec.completion_documentation(),
                rank,
            )
        })
        .collect()
}

fn snippet_item(
    label: &str,
    kind: CompletionItemKind,
    detail: &str,
    insert_text: &str,
    doc: &str,
    rank: &str,
) -> CompletionItem {
    CompletionItem {
        sort_text: Some(format!("{rank}_{label}")),
        label: label.to_owned(),
        kind: Some(kind),
        detail: Some(detail.to_owned()),
        insert_text: Some(insert_text.to_owned()),
        insert_text_format: Some(InsertTextFormat::SNIPPET),
        documentation: Some(Documentation::String(doc.to_owned())),
        ..CompletionItem::default()
    }
}
