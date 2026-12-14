//! Context-aware LSP completion items for `.dmk` spell cards and `.world` scenario scripts.

use tower_lsp::lsp_types::{
    CompletionItem, CompletionItemKind, Documentation, InsertTextFormat, Position,
};

use crate::navigation::{
    BlockKind, WorldBlockKind, enclosing_block_kind, enclosing_world_block_kind,
    extract_block_names, extract_imported_assets, extract_shot_names, extract_solid_names,
};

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
];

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
        return vec![
            snippet_item(
                "box",
                "box(min; max)",
                &format!("{pad}box(${{1:3.0}}, ${{2:0.0}}, ${{3:-1.2}}; ${{4:3.8}}, ${{5:2.4}}, ${{6:1.2}})"),
                "Axis-aligned 3D box SDF collider (L = 1.0).\n\nSyntax:\n  box(x0, y0, z0; x1, y1, z1)",
            ),
            snippet_item(
                "sphere",
                "sphere(c; r)",
                &format!("{pad}sphere(${{1:-2.5}}, ${{2:1.2}}, ${{3:0.0}}; ${{4:1.0}})"),
                "Exact 3D sphere SDF collider (L = 1.0).\n\nSyntax:\n  sphere(cx, cy, cz; radius)",
            ),
            snippet_item(
                "capsule",
                "capsule(a; b; r)",
                &format!("{pad}capsule(${{1:-1.5}}, ${{2:1.4}}, ${{3:-3.0}}; ${{4:1.5}}, ${{5:1.4}}, ${{6:-3.0}}; ${{7:0.45}})"),
                "Exact 3D capsule segment SDF collider (L = 1.0).\n\nSyntax:\n  capsule(ax, ay, az; bx, by, bz; radius)",
            ),
            snippet_item(
                "plane",
                "plane(n; offset)",
                &format!("{pad}plane(${{1:0.0}}, ${{2:1.0}}, ${{3:0.0}}; ${{4:0.0}})"),
                "Infinite half-space floor or wall SDF (L = 1.0).\n\nSyntax:\n  plane(nx, ny, nz; offset)",
            ),
        ];
    }

    if prefix.starts_with("remove ") {
        return solids
            .into_iter()
            .map(|name| symbol_item(name, CompletionItemKind::FIELD, "solid", "Solid collider declared in this .world file."))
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
                "Vec3",
                &format!("{pad}(${{1:0.0}}, ${{2:1.5}}, ${{3:0.0}})"),
                "Fixed world-space emission origin offset (f64).",
            ));
        }
        return items;
    }

    if (prefix.starts_with("split ") || prefix.starts_with("kill ")) && prefix.contains('(') {
        return entities
            .into_iter()
            .map(|name| symbol_item(name, CompletionItemKind::VARIABLE, "entity", "Entity target declared in this .world file."))
            .collect();
    }

    match enclosing_world_block_kind(source, position.line as usize) {
        WorldBlockKind::TopLevel => vec![snippet_item(
            "world",
            "world <name> { }",
            "world ${1:arena_demo} {\n    spawn_origin: (0.0, 1.5, 0.0)\n    entity player_0 {\n        arc: (0.0, 0.9, 0.0; 3.6; 0.0; 38.0)\n    }\n}",
            "Declare a programmable .world scenario container.",
        )],
        WorldBlockKind::Entity => vec![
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
        ],
        WorldBlockKind::At => vec![
            snippet_item(
                "solid",
                "solid <name> = ...",
                "solid ${1:wall_0} = box(${2:3.0}, ${3:0.0}, ${4:-1.2}; ${5:3.8}, ${6:2.4}, ${7:1.2})",
                "Upsert a named analytical 3D SDF collider at this timestamp.",
            ),
            snippet_item(
                "remove",
                "remove <solid>",
                "remove ${1:wall_0}",
                "Remove a named solid collider at this timestamp.",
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
        ],
        WorldBlockKind::World => vec![
            snippet_item(
                "spawn_origin",
                "(x,y,z) | entity",
                "spawn_origin: ${1:player_0}",
                "Set the paired .dmk spell's emission origin (fixed coords or birth-sampled entity).",
            ),
            snippet_item(
                "anchor",
                "<entity>",
                "anchor: ${1:player_0}",
                "Attach the entire spell to a live moving entity anchor.",
            ),
            snippet_item(
                "solid",
                "solid <name> = ...",
                "solid ${1:wall_0} = box(${2:3.0}, ${3:0.0}, ${4:-1.2}; ${5:3.8}, ${6:2.4}, ${7:1.2})",
                "Declare a universal analytical 3D SDF collider.",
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
        ],
    }
}

/// Computes context-aware completion items at `position` inside `.dmk` `source`.
pub fn complete_dmk(source: &str, position: Position) -> Vec<CompletionItem> {
    let line_text = source.lines().nth(position.line as usize).unwrap_or("");
    let col = (position.character as usize).min(line_text.len());
    let before = &line_text[..col];
    let prefix = before.trim_start();

    // 1. Studio comment directives (`// @world`, `// @shader`)
    if let Some(comment) = prefix.strip_prefix("//") {
        let body = comment.trim_start();
        if body.starts_with('@') {
            return vec![
                snippet_item(
                    "@world",
                    "directive",
                    "@world ${1:arena_demo}",
                    "Bind this .dmk spell card to a specific .world scenario in Kiseki Studio.",
                ),
                snippet_item(
                    "@shader",
                    "directive",
                    "@shader ${1:shader_custom_01.wgsl}",
                    "Bind this .dmk spell card to a custom .wgsl billboard shader in Kiseki Studio.",
                ),
            ];
        }
        return Vec::new();
    }

    let pad = if before.ends_with(':') || before.ends_with('=') || before.ends_with(',') {
        " "
    } else {
        ""
    };

    let declared_shots = extract_shot_names(source);
    let declared_emitters = extract_block_names(source, "emitter");
    let imported_assets = extract_imported_assets(source);

    // 2. `import ...` context
    if let Some(rest) = prefix.strip_prefix("import ") {
        let rest_trimmed = rest.trim_start();
        if rest_trimmed.starts_with("asset")
            && (rest_trimmed.len() == 5
                || rest_trimmed.as_bytes().get(5).is_some_and(|&b| b.is_ascii_whitespace() || b == b'{'))
            && (rest_trimmed.contains('{') || rest_trimmed.len() > 5)
        {
            return BUILTIN_STUDIO_ASSETS
                .iter()
                .filter(|(name, _)| !imported_assets.iter().any(|existing| existing == name))
                .map(|&(name, doc)| {
                    let mut item = symbol_item(name.to_string(), CompletionItemKind::VALUE, "asset", doc);
                    if !pad.is_empty() {
                        item.insert_text = Some(format!("{pad}{name}"));
                    }
                    item
                })
                .collect();
        }
        if !rest_trimmed.contains(' ') && !rest_trimmed.contains('{') {
            return vec![
                snippet_item("asset", "import asset { ... }", "asset { ${1:orb_glow}, ${2:star_5} }", "Import symbolic visual assets resolved by the host renderer."),
                snippet_item("parameter", "import parameter { ... }", "parameter { ${1:difficulty} = 1.0 }", "Import static load-time scalar parameters."),
                snippet_item("material", "import material { ... }", "material { ${1:plasma} }", "Import symbolic material contracts."),
                snippet_item("anchor", "import anchor { ... }", "anchor { ${1:boss_origin} }", "Import named world-space anchor bindings."),
                snippet_item("tag", "import tag { ... }", "tag { ${1:player} }", "Declare required host snapshot entity tags."),
            ];
        }
    }

    // 3. `asset:` field inside `shot`
    if prefix.starts_with("asset:") {
        let mut items = Vec::new();
        for name in &imported_assets {
            let mut item = symbol_item(
                name.clone(),
                CompletionItemKind::VALUE,
                "imported asset",
                "Asset symbol imported in this .dmk file.",
            );
            item.sort_text = Some(format!("0_{name}"));
            if !pad.is_empty() {
                item.insert_text = Some(format!("{pad}{name}"));
            }
            items.push(item);
        }
        for &(name, doc) in BUILTIN_STUDIO_ASSETS {
            if imported_assets.iter().any(|existing| existing == name) {
                continue;
            }
            let mut item = symbol_item(
                name.to_string(),
                CompletionItemKind::VALUE,
                "studio asset (needs import)",
                doc,
            );
            item.sort_text = Some(format!("1_{name}"));
            if !pad.is_empty() {
                item.insert_text = Some(format!("{pad}{name}"));
            }
            items.push(item);
        }
        return items;
    }

    // 3b. `attach:` field inside `shot`
    if prefix.starts_with("attach:") {
        return vec![
            snippet_item(
                "follow",
                "AttachMode::Follow",
                &format!("{pad}follow"),
                "Continuously follow the active spell/world anchor after birth (e.g. cannon beams, shields, aura rings).",
            ),
            snippet_item(
                "spawn",
                "AttachMode::Spawn",
                &format!("{pad}spawn"),
                "Sample the active anchor once at emission time, then fly independently in world space.",
            ),
            snippet_item(
                "world",
                "AttachMode::World",
                &format!("{pad}world"),
                "Spawn directly in fixed world coordinates, ignoring any moving anchor.",
            ),
        ];
    }

    // 4. `trajectory:` field inside `shot`
    if prefix.starts_with("trajectory:") {
        return vec![
            snippet_item(
                "linear",
                "linear(o; v)",
                &format!("{pad}linear(${{1:0.0}}, ${{2:0.0}}, ${{3:0.0}}; ${{4:6.0}}, ${{5:0.0}}, ${{6:0.0}})"),
                "Constant-velocity linear trajectory.\n\nSyntax:\n  linear(ox, oy, oz; vx, vy, vz)",
            ),
            snippet_item(
                "accel",
                "accel(o; v; a)",
                &format!("{pad}accel(${{1:0.0}}, ${{2:0.0}}, ${{3:0.0}}; ${{4:4.0}}, ${{5:2.0}}, ${{6:0.0}}; ${{7:0.0}}, ${{8:-2.0}}, ${{9:0.0}})"),
                "Constant-acceleration parabolic trajectory.\n\nSyntax:\n  accel(ox, oy, oz; vx, vy, vz; ax, ay, az)",
            ),
            snippet_item(
                "static",
                "static(x, y, z)",
                &format!("{pad}static(${{1:0.0}}, ${{2:0.0}}, ${{3:0.0}})"),
                "Stationary point trajectory at fixed local coordinates.",
            ),
            snippet_item(
                "arc",
                "arc(c; r; deg; ω; vy)",
                &format!("{pad}arc(${{1:0.0}}, ${{2:0.0}}, ${{3:0.0}}; ${{4:3.0}}; ${{5:0.0}}; ${{6:90.0}}; ${{7:0.0}})"),
                "Closed-form circular / helical orbital arc trajectory.\n\nSyntax:\n  arc(cx, cy, cz; radius; start_deg; deg_per_sec; vy)",
            ),
            snippet_item(
                "spline",
                "spline(pts; dur)",
                &format!("{pad}spline((${{1:0.0}}, ${{2:0.0}}, ${{3:0.0}}), (${{4:2.0}}, ${{5:1.5}}, ${{6:0.0}}), (${{7:4.0}}, ${{8:0.0}}, ${{9:0.0}}); ${{10:2.0}})"),
                "Controlled short-horizon C1 cubic Hermite spline chain.",
            ),
        ];
    }

    // 5. `sdf:` field inside `shot`
    if prefix.starts_with("sdf:") {
        return vec![
            snippet_item("sphere", "sphere(r)", &format!("{pad}sphere(${{1:0.25}})"), "Exact sphere SDF (L = 1.0)."),
            snippet_item(
                "capsule",
                "capsule(a; b; r)",
                &format!("{pad}capsule(${{1:0.0}}, ${{2:0.0}}, ${{3:0.0}}; ${{4:12.0}}, ${{5:0.0}}, ${{6:0.0}}; ${{7:0.20}})"),
                "Exact 3D capsule segment SDF (L = 1.0) — also renders as a continuous 3D beam or loose laser.",
            ),
            snippet_item(
                "union",
                "union(a, b)",
                &format!("{pad}union(${{1:sphere(0.2)}}, ${{2:sphere(0.2)}})"),
                "CSG union min(a, b) with L = max(L_a, L_b).",
            ),
            snippet_item(
                "smooth_union",
                "smooth_union(a, b, k)",
                &format!("{pad}smooth_union(${{1:sphere(0.2)}}, ${{2:capsule(0, 0, 0; 0, 0.6, 0; 0.15)}}, ${{3:0.1}})"),
                "Polynomial smooth-min CSG blend with L = max(L_a, L_b).",
            ),
            snippet_item(
                "domain_scale",
                "domain_scale(sdf, s)",
                &format!("{pad}domain_scale(${{1:sphere(0.25)}}, ${{2:0.5}})"),
                "Uncompensated domain scale with L = L_child / factor.",
            ),
            snippet_item(
                "output_scale",
                "output_scale(sdf, s)",
                &format!("{pad}output_scale(${{1:sphere(0.25)}}, ${{2:1.5}})"),
                "Output scale with L = L_child * factor.",
            ),
            snippet_item(
                "warp",
                "warp(sdf, bound: L)",
                &format!("{pad}warp(${{1:sphere(0.25)}}, bound: ${{2:2.0}})"),
                "Opaque warp requiring an explicit conservative Lipschitz bound.",
            ),
        ];
    }

    // 6. `alt(...)` / `emit(...)` inside `repeat`
    if prefix.starts_with("alt(") || prefix.starts_with("emit(") {
        return declared_shots
            .into_iter()
            .map(|name| {
                let mut item = symbol_item(name.clone(), CompletionItemKind::REFERENCE, "shot", "Shot template declared in this .dmk file.");
                if !pad.is_empty() {
                    item.insert_text = Some(format!("{pad}{name}"));
                }
                item
            })
            .collect();
    }

    // 7. `emit <emitter>(...)` inside `phase`
    if prefix.starts_with("emit ") {
        if let Some(open_paren) = prefix.find('(') {
            let args_so_far = &prefix[open_paren + 1..];
            return named_arg_completions(
                args_so_far,
                pad,
                &[
                    ("at", "f64 (s)", "at: ${1:0.0}", "Start timestamp in seconds."),
                    ("repeat", "u32", "repeat: ${1:4}", "Number of emission waves."),
                    ("every", "f64 (s)", "every: ${1:0.5}", "Interval between waves in seconds."),
                    ("phase_step", "deg", "phase_step: ${1:0.0}", "Additional yaw rotation in degrees per wave."),
                ],
            );
        }
        return declared_emitters
            .into_iter()
            .map(|name| {
                snippet_item(
                    &name,
                    "emitter",
                    &format!("{name}(at: ${{1:0.0}}, repeat: ${{2:1}}, every: ${{3:0.5}}, phase_step: ${{4:0.0}})"),
                    "Emit this declared emitter inside the current spell phase.",
                )
            })
            .collect();
    }

    // 8. `repeat N ring|fan|spiral|point(...)` named argument completions
    if prefix.starts_with("repeat ") && prefix.contains('(') {
        let open_paren = prefix.find('(').unwrap_or(0);
        let head = &prefix[..open_paren];
        let args_so_far = &prefix[open_paren + 1..];
        if head.ends_with("ring") {
            return named_arg_completions(
                args_so_far,
                pad,
                &[
                    ("radius", "f64", "radius: ${1:1.2}", "Ring spawn radius in world units."),
                    ("phase", "deg", "phase: ${1:0.0}", "Starting yaw angle in degrees."),
                    ("tilt", "deg", "tilt: ${1:45.0}", "3D ring plane tilt in degrees around the X axis."),
                    ("t_birth", "f64 (s)", "t_birth: ${1:0.0}", "Base birth timestamp offset."),
                    ("group", "u32", "group: ${1:1}", "Collision group bitmask."),
                    ("mask", "u32", "mask: ${1:2}", "Collision filter bitmask."),
                ],
            );
        }
        if head.ends_with("fan") {
            return named_arg_completions(
                args_so_far,
                pad,
                &[
                    ("spread", "deg", "spread: ${1:60.0}", "Total angular spread in degrees."),
                    ("radius", "f64", "radius: ${1:1.0}", "Spawn arc radius."),
                    ("phase", "deg", "phase: ${1:-30.0}", "Starting yaw angle in degrees."),
                    ("pitch", "deg", "pitch: ${1:20.0}", "3D elevation pitch angle in degrees."),
                    ("t_birth", "f64 (s)", "t_birth: ${1:0.0}", "Base birth timestamp offset."),
                    ("group", "u32", "group: ${1:1}", "Collision group bitmask."),
                    ("mask", "u32", "mask: ${1:2}", "Collision filter bitmask."),
                ],
            );
        }
        if head.ends_with("spiral") {
            return named_arg_completions(
                args_so_far,
                pad,
                &[
                    ("turns", "f64", "turns: ${1:1.5}", "Total number of full rotations."),
                    ("radius_start", "f64", "radius_start: ${1:0.5}", "Starting spiral radius."),
                    ("radius_end", "f64", "radius_end: ${1:2.5}", "Ending spiral radius."),
                    ("dt", "f64 (s)", "dt: ${1:0.05}", "Time step between consecutive spiral shots."),
                    ("phase", "deg", "phase: ${1:0.0}", "Starting yaw angle in degrees."),
                    ("t_birth", "f64 (s)", "t_birth: ${1:0.0}", "Base birth timestamp offset."),
                ],
            );
        }
        if head.ends_with("point") {
            return named_arg_completions(
                args_so_far,
                pad,
                &[
                    ("x", "f64", "x: ${1:0.0}", "Local X spawn offset."),
                    ("y", "f64", "y: ${1:0.0}", "Local Y spawn offset."),
                    ("z", "f64", "z: ${1:0.0}", "Local Z spawn offset."),
                    ("yaw", "deg", "yaw: ${1:0.0}", "Yaw rotation in degrees around +Y."),
                    ("t_birth", "f64 (s)", "t_birth: ${1:0.0}", "Base birth timestamp offset."),
                ],
            );
        }
    }

    // 9. Block-scoped keyword / field completions
    match enclosing_block_kind(source, position.line as usize) {
        BlockKind::Shot => vec![
            snippet_item(
                "trajectory",
                "Trajectory",
                "trajectory: linear(${1:0.0}, ${2:0.0}, ${3:0.0}; ${4:6.0}, ${5:0.0}, ${6:0.0})",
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
            snippet_item(
                "color_cycle",
                "(r,g,b), ...; freq [smooth|step]",
                "color_cycle: (${1:0.2}, ${2:0.8}, ${3:1.0}), (${4:1.0}, ${5:0.3}, ${6:0.8}); ${7:2.0} smooth",
                "Closed-form periodic multi-color / flash palette evaluated in O(1) time.",
            ),
            snippet_item("emissive", "f64", "emissive: ${1:1.8}", "Base HDR emissive intensity."),
            snippet_item(
                "asset",
                "symbol",
                "asset: ${1:star_5}",
                "Symbolic visual asset declared via 'import asset { <name> }' (resolved by host renderer).",
            ),
            snippet_item(
                "attach",
                "follow | spawn | world",
                "attach: ${1:follow}",
                "Per-shot anchor policy: 'follow' tracks moving emitter, 'spawn' detaches at birth, 'world' uses fixed world space.",
            ),
            snippet_item(
                "anchor",
                "symbol",
                "anchor: ${1:boss}",
                "Continuously follow a named 'import anchor { <symbol> }' entity.",
            ),
            snippet_item(
                "spawn_origin",
                "symbol",
                "spawn_origin: ${1:boss}",
                "Sample a named 'import anchor { <symbol> }' entity at birth, then fly independently.",
            ),
            snippet_item(
                "on wall_hit",
                "reflect(restitution, max_bounces)",
                "on wall_hit: reflect(restitution: ${1:0.9}, max_bounces: ${2:3})",
                "Reflect velocity off SDF terrain walls via deterministic Copy-on-Time-Split.",
            ),
            snippet_item(
                "aim",
                "target_tag, speed",
                "aim: ${1:player}, ${2:8.0}",
                "Birth-time aimed shot toward a host entity tag (preserves fan spread for odd/even aimed fans).",
            ),
            snippet_item(
                "on time (patch)",
                "on time(t) { ... }",
                "on time(${1:0.8}) {\n        speed_scale: ${2:0.0}\n        color: 0.4, 0.8, 1.0, 1.0\n    }",
                "Apply kinematic/visual patch at local elapsed time after birth (supports time-stop speed_scale: 0.0).",
            ),
            snippet_item(
                "on time (burst)",
                "burst(emitter)",
                "on time(${1:1.0}): burst(${2:sub_ring})",
                "Compile-time 1->N burst split spawning a child emitter at the parent's position at t.",
            ),
            snippet_item(
                "on time",
                "homing(tag, speed)",
                "on time(${1:1.0}): homing(${2:player}, ${3:8.0})",
                "Re-aim toward a snapshot-tracked host entity tag at local elapsed time after birth.",
            ),
            snippet_item(
                "on enter",
                "enter(tag_expr, radius) { ... }",
                "on enter(${1:living & !caster}, ${2:2.8}) {\n        speed_scale: ${3:0.25}\n        color_cycle: (1.0, 0.15, 0.15), (1.0, 0.95, 0.2); 12.0 step\n        emissive: 2.8\n    }",
                "Trigger dynamic kinematic/visual attribute patches on entering matching entity radius.",
            ),
            snippet_item(
                "on exit",
                "exit(tag_expr, radius) { ... }",
                "on exit(${1:living & !caster}, ${2:2.8}) {\n        speed_scale: 1.0\n        restore_appearance\n    }",
                "Restore or patch attributes when exiting matching entity radius.",
            ),
            snippet_item(
                "atlas",
                "u32 (legacy)",
                "atlas: ${1:0}",
                "Legacy numeric texture atlas ID (prefer symbolic 'import asset { ... }' + 'asset:').",
            ),
        ],
        BlockKind::Emitter => repeat_pattern_snippets(),
        BlockKind::Repeat => {
            let mut items = vec![
                snippet_item(
                    "emit",
                    "emit(shot)",
                    "emit(${1:shot_a})",
                    "Emit a single shot template across this pattern.",
                ),
                snippet_item(
                    "alt",
                    "alt(a, b)",
                    "alt(${1:shot_a}, ${2:shot_b})",
                    "Alternate between shot templates folded onto shared curves.",
                ),
            ];
            for name in declared_shots {
                items.push(symbol_item(
                    name,
                    CompletionItemKind::REFERENCE,
                    "shot",
                    "Shot template declared in this .dmk file.",
                ));
            }
            items
        }
        BlockKind::Spell => vec![
            snippet_item("duration", "f64 (s)", "duration: ${1:12.0}", "Total spell card loop duration in seconds."),
            snippet_item(
                "phase",
                "phase <name> { }",
                "phase ${1:opening} {\n    \n}",
                "Named timeline phase scheduling deterministic emitter waves.",
            ),
        ],
        BlockKind::Phase => {
            let mut items = vec![snippet_item(
                "emit",
                "emit <emitter>(...)",
                "emit ${1:ring_burst}(at: ${2:0.0}, repeat: ${3:4}, every: ${4:0.5}, phase_step: ${5:0.0})",
                "Schedule an emitter wave inside this phase.",
            )];
            for name in declared_emitters {
                items.push(snippet_item(
                    &format!("emit {name}"),
                    "emitter wave",
                    &format!("emit {name}(at: ${{1:0.0}}, repeat: ${{2:1}}, every: ${{3:0.5}}, phase_step: ${{4:0.0}})"),
                    "Emit this declared emitter inside the current spell phase.",
                ));
            }
            items
        }
        BlockKind::Bindings => vec![
            snippet_item("required asset", "required asset <sym>", "required asset ${1:star_5}", "Declare a required symbolic asset binding."),
            snippet_item("optional parameter", "optional parameter <sym> = <val>", "optional parameter ${1:difficulty} = 1.0", "Declare an optional parameter with deterministic default."),
            snippet_item("required material", "required material <sym>", "required material ${1:plasma}", "Declare a required symbolic material binding."),
            snippet_item("required anchor", "required anchor <sym>", "required anchor ${1:boss_origin}", "Declare a required world-space anchor binding."),
        ],
        BlockKind::Requires => vec![snippet_item(
            "tag",
            "tag(<name>)",
            "tag(${1:player})",
            "Require a host entity snapshot tag.",
        )],
        BlockKind::TopLevel => {
            let mut items = vec![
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
                    "shot",
                    "shot <name> { }",
                    "shot ${1:star_shot} {\n    trajectory: linear(0.0, 0.0, 0.0; 6.0, 0.0, 0.0)\n    sdf: sphere(0.25)\n    lifetime: 5.0\n    color: 1.0, 0.85, 0.25, 1.0\n    emissive: 2.0\n    asset: star_5\n}",
                    "Declare a reusable shot template.",
                ),
                snippet_item(
                    "emitter",
                    "emitter <name> { }",
                    "emitter ${1:ring_burst} {\n    repeat ${2:24} ring(radius: ${3:1.2}, phase: 0.0) {\n        emit(${4:star_shot})\n    }\n}",
                    "Declare a reusable timed emission unit.",
                ),
                snippet_item(
                    "spell",
                    "spell <name> { }",
                    "spell ${1:boss_card} {\n    duration: ${2:12.0}\n    phase ${3:opening} {\n        emit ${4:ring_burst}(at: 0.0, repeat: 4, every: 0.5, phase_step: 7.5)\n    }\n}",
                    "Declare a top-level spell timeline.",
                ),
            ];
            items.extend(repeat_pattern_snippets());
            items
        }
    }
}

fn repeat_pattern_snippets() -> Vec<CompletionItem> {
    vec![
        snippet_item(
            "repeat ring",
            "repeat N ring(...)",
            "repeat ${1:24} ring(radius: ${2:1.2}, phase: 0.0) {\n    emit(${3:orb})\n}",
            "Emit a folded circular ring pattern.",
        ),
        snippet_item(
            "repeat fan",
            "repeat N fan(...)",
            "repeat ${1:9} fan(spread: ${2:60.0}, radius: ${3:1.0}, phase: ${4:-30.0}) {\n    emit(${5:orb})\n}",
            "Emit an angular fan pattern.",
        ),
        snippet_item(
            "repeat spiral",
            "repeat N spiral(...)",
            "repeat ${1:24} spiral(turns: ${2:1.5}, radius_start: 0.5, radius_end: 2.5, dt: 0.04) {\n    emit(${3:orb})\n}",
            "Emit a time-staggered spiral pattern.",
        ),
        snippet_item(
            "repeat point",
            "repeat 1 point(...)",
            "repeat 1 point(x: 0.0, y: 0.0, z: 0.0, yaw: 0.0) {\n    emit(${1:orb})\n}",
            "Emit a single point shot.",
        ),
    ]
}

fn named_arg_completions(
    args_so_far: &str,
    pad: &str,
    specs: &[(&str, &str, &str, &str)],
) -> Vec<CompletionItem> {
    specs
        .iter()
        .filter(|(name, _, _, _)| !args_so_far.contains(&format!("{name}:")))
        .map(|&(name, detail, insert, doc)| {
            snippet_item(name, detail, &format!("{pad}{insert}"), doc)
        })
        .collect()
}

/// Converts an LSP snippet template (e.g. `${1:foo}`) into plain insertable text for editors
/// that do not expand VS Code tabstop placeholders.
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

fn symbol_item(label: String, kind: CompletionItemKind, detail: &str, doc: &str) -> CompletionItem {
    CompletionItem {
        label,
        kind: Some(kind),
        detail: Some(detail.to_string()),
        documentation: Some(Documentation::String(doc.to_string())),
        ..CompletionItem::default()
    }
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
