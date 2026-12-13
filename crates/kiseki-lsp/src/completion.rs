//! Context-aware LSP completion items for `.dmk` spell cards and `.world` scenario scripts.

use tower_lsp::lsp_types::{
    CompletionItem, CompletionItemKind, Documentation, InsertTextFormat, Position,
};

use crate::navigation::{
    BlockKind, enclosing_block_kind, extract_block_names, extract_shot_names, extract_solid_names,
};

/// Computes context-aware LSP completion items for a `.world` scenario document.
pub fn complete_world(source: &str, position: Position) -> Vec<CompletionItem> {
    let line_text = source.lines().nth(position.line as usize).unwrap_or("");
    let col = (position.character as usize).min(line_text.len());
    let prefix = line_text[..col].trim_start();

    let entities = extract_block_names(source, "entity");
    let solids = extract_solid_names(source);

    if prefix.starts_with("solid ") && prefix.contains('=') {
        return vec![
            snippet_item(
                "box",
                "box(min; max)",
                "box(${1:3.0}, ${2:0.0}, ${3:-1.2}; ${4:3.8}, ${5:2.4}, ${6:1.2})",
                "Axis-aligned 3D box SDF collider (L = 1.0).\n\nSyntax:\n  box(x0, y0, z0; x1, y1, z1)",
            ),
            snippet_item(
                "sphere",
                "sphere(c; r)",
                "sphere(${1:-2.5}, ${2:1.2}, ${3:0.0}; ${4:1.0})",
                "Exact 3D sphere SDF collider (L = 1.0).\n\nSyntax:\n  sphere(cx, cy, cz; radius)",
            ),
            snippet_item(
                "capsule",
                "capsule(a; b; r)",
                "capsule(${1:-1.5}, ${2:1.4}, ${3:-3.0}; ${4:1.5}, ${5:1.4}, ${6:-3.0}; ${7:0.45})",
                "Exact 3D capsule segment SDF collider (L = 1.0).\n\nSyntax:\n  capsule(ax, ay, az; bx, by, bz; radius)",
            ),
            snippet_item(
                "plane",
                "plane(n; offset)",
                "plane(${1:0.0}, ${2:1.0}, ${3:0.0}; ${4:0.0})",
                "Infinite half-space floor or wall SDF (L = 1.0).\n\nSyntax:\n  plane(nx, ny, nz; offset)\nExample:\n  solid floor = plane(0.0, 1.0, 0.0; 0.0)",
            ),
        ];
    }

    if prefix.starts_with("remove ") {
        return solids
            .into_iter()
            .map(|name| CompletionItem {
                label: name,
                kind: Some(CompletionItemKind::FIELD),
                detail: Some("solid".to_string()),
                documentation: Some(Documentation::String(
                    "Solid collider declared in this .world file.".to_string(),
                )),
                ..CompletionItem::default()
            })
            .collect();
    }

    if prefix.starts_with("spawn_origin:") || prefix.starts_with("anchor:") {
        let mut items: Vec<CompletionItem> = entities
            .into_iter()
            .map(|name| CompletionItem {
                label: name,
                kind: Some(CompletionItemKind::VARIABLE),
                detail: Some("entity".to_string()),
                documentation: Some(Documentation::String(
                    "Analytical f64 entity declared in this .world file.".to_string(),
                )),
                ..CompletionItem::default()
            })
            .collect();
        if prefix.starts_with("spawn_origin:") {
            items.push(snippet_item(
                "(x, y, z)",
                "Vec3",
                "(${1:0.0}, ${2:1.5}, ${3:0.0})",
                "Fixed world-space emission origin offset (f64).",
            ));
        }
        return items;
    }

    let mut items = Vec::new();
    for name in entities {
        items.push(CompletionItem {
            label: name,
            kind: Some(CompletionItemKind::VARIABLE),
            detail: Some("entity".to_string()),
            documentation: Some(Documentation::String(
                "Analytical f64 entity declared in this .world file.".to_string(),
            )),
            ..CompletionItem::default()
        });
    }
    for name in solids {
        items.push(CompletionItem {
            label: name,
            kind: Some(CompletionItemKind::FIELD),
            detail: Some("solid".to_string()),
            documentation: Some(Documentation::String(
                "Analytical 3D SDF solid declared in this .world file.".to_string(),
            )),
            ..CompletionItem::default()
        });
    }
    items.extend([
        snippet_item(
            "world",
            "world <name> { }",
            "world ${1:arena_demo} {\n    \n}",
            "Declare a programmable .world scenario container.",
        ),
        snippet_item(
            "spawn_origin",
            "(x,y,z) | entity",
            "spawn_origin: (${1:0.0}, ${2:1.5}, ${3:0.0})",
            "Set the paired .dmk spell's emission origin.\n\nAccepts fixed coordinates (x, y, z) or an entity name (sampled at each unit's t_birth).",
        ),
        snippet_item(
            "anchor",
            "<entity>",
            "anchor: ${1:player_0}",
            "Attach the entire spell to a live moving entity anchor.\nUnits translate continuously with the entity after birth.",
        ),
        snippet_item(
            "solid",
            "solid <name> = ...",
            "solid ${1:wall_0} = box(${2:3.0}, ${3:0.0}, ${4:-1.2}; ${5:3.8}, ${6:2.4}, ${7:1.2})",
            "Declare a universal analytical 3D SDF collider.\n\nPrimitives: box(...), sphere(...), capsule(...), plane(...).",
        ),
        snippet_item(
            "remove",
            "remove <solid>",
            "remove ${1:wall_0}",
            "Dynamically remove a named solid collider inside an `at <t>` block.",
        ),
        snippet_item(
            "voxel_box",
            "(p0) .. (p1)",
            "voxel_box (${1:2}, ${2:0}, ${3:-1}) .. (${4:2}, ${5:1}, ${6:1})",
            "Place an axis-aligned block of solid unit voxels.",
        ),
        snippet_item(
            "voxel_clear",
            "(p0) .. (p1)",
            "voxel_clear (${1:2}, ${2:0}, ${3:-1}) .. (${4:2}, ${5:1}, ${6:1})",
            "Carve / clear an axis-aligned block of unit voxels.",
        ),
        snippet_item(
            "entity",
            "entity <name> { }",
            "entity ${1:player_0} {\n    arc: (${2:0.0}, ${3:0.9}, ${4:0.0}; ${5:3.6}; ${6:0.0}; ${7:38.0})\n}",
            "Declare an analytical f64 world entity with `pos:` or `arc:` trajectory.",
        ),
        snippet_item(
            "at",
            "at <t> { }",
            "at ${1:2.00} {\n    \n}",
            "Declare chronological HostEvents compiled into ReplayLog at timestamp `t` (seconds).",
        ),
        snippet_item(
            "pos",
            "(x, y, z)",
            "pos: (${1:0.0}, ${2:0.9}, ${3:0.0})",
            "Static world-space f64 position for an entity.",
        ),
        snippet_item(
            "arc",
            "(c; r; deg; deg/s)",
            "arc: (${1:0.0}, ${2:0.9}, ${3:0.0}; ${4:3.6}; ${5:0.0}; ${6:38.0})",
            "Circular orbiting f64 entity path.\n\nSyntax:\n  arc: (cx, cy, cz; radius; start_deg; deg_per_sec)",
        ),
        snippet_item(
            "split",
            "nearest -> aim",
            "split nearest(${1:player_0}) -> aim(${2:player_0}, ${3:6.5})",
            "Copy-on-Time-Split the nearest live unit and aim it toward a target entity.",
        ),
        snippet_item(
            "kill",
            "radius | nearest",
            "kill radius(${1:player_0}, ${2:2.5})",
            "Kill live units within `radius(entity, r)` or `nearest(entity)`.",
        ),
    ]);
    items
}

/// Computes context-aware completion items at `position` inside `.dmk` `source`.
pub fn complete_dmk(source: &str, position: Position) -> Vec<CompletionItem> {
    let line_text = source.lines().nth(position.line as usize).unwrap_or("");
    let col = (position.character as usize).min(line_text.len());
    let prefix = line_text[..col].trim_start();

    let declared_shots = extract_shot_names(source);

    if prefix.starts_with("trajectory:") {
        return vec![
            snippet_item(
                "linear",
                "linear(o; v)",
                "linear(${1:0}, ${2:0}, ${3:0}; ${4:6.0}, ${5:0.0}, ${6:0.0})",
                "Constant-velocity linear trajectory.\n\nSyntax:\n  linear(ox, oy, oz; vx, vy, vz)",
            ),
            snippet_item(
                "accel",
                "accel(o; v; a)",
                "accel(${1:0}, ${2:0}, ${3:0}; ${4:4.0}, ${5:2.0}, ${6:0.0}; ${7:0.0}, ${8:-2.0}, ${9:0.0})",
                "Constant-acceleration parabolic trajectory.\n\nSyntax:\n  accel(ox, oy, oz; vx, vy, vz; ax, ay, az)",
            ),
            snippet_item(
                "static",
                "static(x, y, z)",
                "static(${1:0}, ${2:0}, ${3:0})",
                "Stationary point trajectory at fixed local coordinates.",
            ),
            snippet_item(
                "arc",
                "arc(c; r; deg; ω; vy)",
                "arc(${1:0}, ${2:0}, ${3:0}; ${4:3.0}; ${5:0.0}; ${6:90.0}; ${7:0.0})",
                "Closed-form circular / helical orbital arc trajectory.\n\nSyntax:\n  arc(cx, cy, cz; radius; start_deg; deg_per_sec; vy)",
            ),
            snippet_item(
                "spline",
                "spline(pts; dur)",
                "spline((${1:0}, ${2:0}, ${3:0}), (${4:2}, ${5:1.5}, ${6:0}), (${7:4}, ${8:0}, ${9:0}); ${10:2.0})",
                "Controlled short-horizon C1 cubic Hermite spline chain.",
            ),
        ];
    }

    if prefix.starts_with("sdf:") {
        return vec![
            snippet_item("sphere", "sphere(r)", "sphere(${1:0.25})", "Exact sphere SDF (L = 1.0)."),
            snippet_item(
                "capsule",
                "capsule(a; b; r)",
                "capsule(${1:0}, ${2:0}, ${3:0}; ${4:0}, ${5:0.8}, ${6:0}; ${7:0.15})",
                "Exact capsule SDF (L = 1.0).\n\nSyntax:\n  capsule(ax, ay, az; bx, by, bz; radius)",
            ),
            snippet_item(
                "union",
                "union(a, b)",
                "union(${1:sphere(0.2)}, ${2:sphere(0.2)})",
                "CSG union min(a, b) with L = max(L_a, L_b).",
            ),
            snippet_item(
                "smooth_union",
                "smooth_union(a, b, k)",
                "smooth_union(${1:sphere(0.2)}, ${2:capsule(0, 0, 0; 0, 0.6, 0; 0.15)}, ${3:0.1})",
                "Polynomial smooth-min CSG blend with L = max(L_a, L_b).",
            ),
            snippet_item(
                "domain_scale",
                "domain_scale(sdf, s)",
                "domain_scale(${1:sphere(0.25)}, ${2:0.5})",
                "Uncompensated domain scale with L = L_child / factor.",
            ),
            snippet_item(
                "output_scale",
                "output_scale(sdf, s)",
                "output_scale(${1:sphere(0.25)}, ${2:1.5})",
                "Output scale with L = L_child * factor.",
            ),
            snippet_item(
                "warp",
                "warp(sdf, bound: L)",
                "warp(${1:sphere(0.25)}, bound: ${2:2.0})",
                "Opaque warp requiring an explicit conservative Lipschitz bound.",
            ),
        ];
    }

    if prefix.starts_with("alt(") || prefix.starts_with("emit(") {
        return declared_shots
            .into_iter()
            .map(|name| CompletionItem {
                label: name,
                kind: Some(CompletionItemKind::REFERENCE),
                detail: Some("shot".to_string()),
                documentation: Some(Documentation::String(
                    "Shot template declared in this .dmk file.".to_string(),
                )),
                ..CompletionItem::default()
            })
            .collect();
    }

    if prefix.starts_with("emit ") {
        return extract_block_names(source, "emitter")
            .into_iter()
            .map(|name| CompletionItem {
                label: name,
                kind: Some(CompletionItemKind::REFERENCE),
                detail: Some("emitter".to_string()),
                documentation: Some(Documentation::String(
                    "Emitter declared in this .dmk file.".to_string(),
                )),
                ..CompletionItem::default()
            })
            .collect();
    }

    match enclosing_block_kind(source, position.line as usize) {
        BlockKind::Shot => vec![
            snippet_item(
                "trajectory",
                "Trajectory",
                "trajectory: linear(${1:0}, ${2:0}, ${3:0}; ${4:6.0}, ${5:0.0}, ${6:0.0})",
                "Closed-form analytical trajectory primitive.",
            ),
            snippet_item("sdf", "SdfExpr", "sdf: sphere(${1:0.25})", "3D SDF hitbox expression."),
            snippet_item("lifetime", "f64 (s)", "lifetime: ${1:5.0}", "Natural lifetime in seconds."),
            snippet_item("radius", "f64", "radius: ${1:0.25}", "Optional explicit bounding radius."),
            snippet_item(
                "color",
                "r, g, b, a",
                "color: ${1:1.0}, ${2:0.2}, ${3:0.3}, ${4:1.0}",
                "Base linear RGBA color (0.0..1.0).",
            ),
            snippet_item("emissive", "f64", "emissive: ${1:1.5}", "Base HDR emissive intensity."),
            snippet_item(
                "asset",
                "symbol",
                "asset: ${1:star_5}",
                "Symbolic visual asset declared via 'import asset { <name> }' (resolved by host renderer).",
            ),
            snippet_item(
                "atlas",
                "u32 (legacy)",
                "atlas: ${1:0}",
                "Legacy numeric texture atlas ID (prefer symbolic 'import asset { ... }' + 'asset:').",
            ),
        ],
        BlockKind::Repeat => {
            let mut items = vec![
                snippet_item(
                    "alt",
                    "alt(a, b)",
                    "alt(${1:shot_a}, ${2:shot_b})",
                    "Alternating branches folded onto shared templates.",
                ),
                snippet_item("emit", "emit(shot)", "emit(${1:shot_a})", "Single-template ring emission."),
            ];
            for name in declared_shots {
                items.push(CompletionItem {
                    label: name,
                    kind: Some(CompletionItemKind::REFERENCE),
                    detail: Some("shot".to_string()),
                    documentation: Some(Documentation::String(
                        "Shot template declared in this .dmk file.".to_string(),
                    )),
                    ..CompletionItem::default()
                });
            }
            items
        }
        BlockKind::TopLevel => vec![
            snippet_item(
                "shot",
                "shot <name> { }",
                "shot ${1:orb} {\n    trajectory: linear(0, 0, 0; 6.0, 0.0, 0.0)\n    sdf: sphere(0.25)\n    lifetime: 5.0\n    color: 1.0, 0.25, 0.35, 1.0\n    emissive: 1.8\n    atlas: 1\n}",
                "Declare a reusable shot template.",
            ),
            snippet_item(
                "emitter",
                "emitter <name> { }",
                "emitter ${1:ring_burst} {\n    repeat ${2:24} ring(radius: ${3:1.2}, phase: 0.0) {\n        emit(${4:orb})\n    }\n}",
                "Declare a reusable timed emission unit.",
            ),
            snippet_item(
                "spell",
                "spell <name> { }",
                "spell ${1:boss_card} {\n    duration: ${2:12.0}\n    phase ${3:opening} {\n        emit ${4:ring_burst}(at: 0.0, repeat: 4, every: 0.5, phase_step: 7.5)\n    }\n}",
                "Declare a top-level spell timeline.",
            ),
            snippet_item(
                "import asset",
                "import asset { ... }",
                "import asset { ${1:orb_glow}, ${2:star_5} }",
                "Import symbolic visual assets resolved by the host renderer.",
            ),
            snippet_item(
                "import tag",
                "import tag { ... }",
                "import tag { ${1:player} }",
                "Declare required host snapshot entity tags.",
            ),
            snippet_item(
                "bindings",
                "bindings { }",
                "bindings {\n    required asset ${1:bullet_mesh}\n    optional parameter ${2:difficulty} = 1.0\n}",
                "Declare static resource and parameter contracts.",
            ),
            snippet_item(
                "requires",
                "requires { }",
                "requires {\n    tag(${1:player})\n}",
                "Declare required host snapshot entity tags.",
            ),
            snippet_item(
                "repeat ring",
                "repeat N ring(...)",
                "repeat ${1:32} ring(radius: ${2:1.2}, phase: 0.0, t_birth: ${3:0.0}, group: 1, mask: 2) {\n    alt(${4:orb})\n}",
                "Emit a folded circular ring pattern.",
            ),
            snippet_item(
                "repeat fan",
                "repeat N fan(...)",
                "repeat ${1:9} fan(spread: ${2:90.0}, radius: ${3:1.0}, phase: ${4:-45.0}, t_birth: 0.0) {\n    emit(${5:orb})\n}",
                "Emit an angular fan pattern.",
            ),
            snippet_item(
                "repeat spiral",
                "repeat N spiral(...)",
                "repeat ${1:32} spiral(turns: ${2:2.0}, radius_start: 0.5, radius_end: 3.0, dt: 0.04, t_birth: 0.0) {\n    emit(${3:orb})\n}",
                "Emit a time-staggered spiral pattern.",
            ),
            snippet_item(
                "repeat point",
                "repeat 1 point(...)",
                "repeat 1 point(x: 0.0, y: 0.0, z: 0.0, yaw: 0.0, t_birth: 0.0) {\n    emit(${1:orb})\n}",
                "Emit a single point shot.",
            ),
        ],
    }
}

/// Converts an LSP snippet template (e.g. `${1:foo}`) into plain insertable text for editors
/// that do not expand VS Code tabstop placeholders.
pub fn strip_lsp_snippet(snippet: &str) -> String {
    let mut out = String::with_capacity(snippet.len());
    let bytes = snippet.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'$' && i + 1 < bytes.len() && bytes[i + 1] == b'{'
            && let Some(rel_close) = snippet[i + 2..].find('}')
        {
            let inner = &snippet[i + 2..i + 2 + rel_close];
            if let Some((_, default_val)) = inner.split_once(':') {
                out.push_str(default_val);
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

fn snippet_item(label: &str, detail: &str, insert_text: &str, doc: &str) -> CompletionItem {
    CompletionItem {
        label: label.to_string(),
        kind: Some(CompletionItemKind::SNIPPET),
        detail: Some(detail.to_string()),
        insert_text: Some(insert_text.to_string()),
        insert_text_format: Some(InsertTextFormat::SNIPPET),
        documentation: Some(Documentation::String(doc.to_string())),
        ..CompletionItem::default()
    }
}
