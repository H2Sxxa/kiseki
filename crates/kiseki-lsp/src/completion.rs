//! Context-aware LSP completion items for `.dmk` spell cards and `.world` scenario scripts.

use lsp_types::{
    CompletionItem, CompletionItemKind, Documentation, InsertTextFormat, Position,
};

use crate::catalog::calls_by_category;
use crate::navigation::{
    BlockKind, WorldBlockKind, enclosing_block_kind, enclosing_world_block_kind,
    extract_block_names, extract_imported_assets, extract_shot_names, extract_solid_names,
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
        return catalog_completion_items(LanguageKind::World, "collider", pad);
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
            "world ${1:arena_demo} {\n    spawn_origin: (0.0, 1.5, 0.0)\n    entity player_0 {\n        arc: (center: (0.0, 0.9, 0.0), radius: 3.6, angle: 0.0, omega: 38.0)\n    }\n}",
            "Declare a programmable .world scenario container.",
        )],
        WorldBlockKind::Entity => catalog_completion_items(LanguageKind::World, "entity_path", ""),
        WorldBlockKind::At => vec![
            snippet_item(
                "solid",
                "solid <name> = ...",
                "solid ${1:wall_0} = box((${2:3.0}, ${3:0.0}, ${4:-1.2}), (${5:3.8}, ${6:2.4}, ${7:1.2}))",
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
                "solid ${1:wall_0} = box((${2:3.0}, ${3:0.0}, ${4:-1.2}), (${5:3.8}, ${6:2.4}, ${7:1.2}))",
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
                "entity ${1:player_0} {\n    arc: (center: (${2:0.0}, ${3:0.9}, ${4:0.0}), radius: ${5:3.6}, angle: ${6:0.0}, omega: ${7:38.0})\n}",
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

    // 1. Studio comment directives (`// @world`, `// @shader`, `// @texture`, `// @param`, `// @tag`, `// @anchor`)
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
                snippet_item(
                    "@texture",
                    "directive",
                    "@texture ${1:custom_asset} ${2:textures/icon.png} ${3|billboard,quad,sphere|}",
                    "Preview a custom imported asset in Kiseki Studio using a PNG texture on a billboard, 3D quad, or UV sphere.",
                ),
                snippet_item(
                    "@param",
                    "directive",
                    "@param ${1:seed} ${2:1.0}",
                    "Override an `import param` scalar value for Kiseki Studio preview.",
                ),
                snippet_item(
                    "@tag",
                    "directive",
                    "@tag ${1:target} ${2:player_0}",
                    "Declare or alias a preview entity tag in Kiseki Studio.",
                ),
                snippet_item(
                    "@anchor",
                    "directive",
                    "@anchor ${1:caster_eye} ${2:0}",
                    "Bind an `import anchor` symbol to a preview anchor slot in Kiseki Studio.",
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
    let declared_behaviors = extract_block_names(source, "behavior");
    let declared_emitters = extract_block_names(source, "emitter");
    let imported_assets = extract_imported_assets(source);

    // 2. `asset { ... }` inside `extern { ... }`
    if prefix.starts_with("asset") && prefix.contains('{') {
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

    // 2b. `... with <behavior>` composition context
    if let Some((_, rhs)) = prefix.rsplit_once(" with ")
        && !rhs.contains('{')
    {
        let mut items: Vec<CompletionItem> = declared_behaviors
            .into_iter()
            .map(|name| {
                symbol_item(
                    name,
                    CompletionItemKind::FUNCTION,
                    "behavior",
                    "Behavior template declared in this .dmk file.",
                )
            })
            .collect();
        items.push(snippet_item(
            "{ on time(...) }",
            "inline behavior",
            "{ on time(${1:0.8}) { ${2:stop()} } }",
            "Anonymous inline behavior block attached directly to this shot.",
        ));
        return items;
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
        return catalog_completion_items(LanguageKind::Dmk, "trajectory", pad);
    }

    // 5. `sdf:` field inside `shot`
    if prefix.starts_with("sdf:") {
        return catalog_completion_items(LanguageKind::Dmk, "sdf", pad);
    }

    // 6. `alt(...)` inside `repeat`
    if prefix.starts_with("alt(") {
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

    // 7. `emit(target, at: ..., ...)` inside `main` / `phase`
    if let Some(args_so_far) = prefix.strip_prefix("emit(") {
        if args_so_far.contains(',') {
            return named_arg_completions(
                args_so_far,
                pad,
                &[
                    ("at", "f64 (s)", "at: ${1:0.0}", "Start timestamp in seconds."),
                    ("repeat", "u32", "repeat: ${1:4}", "Number of emission waves."),
                    ("every", "f64 (s)", "every: ${1:0.5}", "Interval between waves in seconds."),
                    ("phase", "deg", "phase: ${1:0.0}", "Initial yaw phase offset in degrees."),
                    ("phase_step", "deg", "phase_step: ${1:0.0}", "Additional yaw rotation in degrees per wave."),
                    ("origin", "(x, y, z)", "origin: (${1:0.0}, ${2:0.0}, ${3:0.0})", "Local 3D spawn origin offset."),
                    ("yaw", "deg", "yaw: ${1:0.0}", "Additional yaw rotation in degrees."),
                    ("pitch", "deg", "pitch: ${1:0.0}", "Elevation pitch angle in degrees."),
                ],
            );
        }
        let mut items: Vec<CompletionItem> = declared_emitters
            .into_iter()
            .map(|name| {
                symbol_item(
                    name,
                    CompletionItemKind::FUNCTION,
                    "emitter",
                    "Emitter declared in this .dmk file.",
                )
            })
            .collect();
        for name in declared_shots {
            items.push(symbol_item(
                name,
                CompletionItemKind::REFERENCE,
                "shot",
                "Shot template declared in this .dmk file.",
            ));
        }
        return items;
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
                    ("at", "f64 (s)", "at: ${1:0.0}", "Base birth timestamp offset."),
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
                    ("at", "f64 (s)", "at: ${1:0.0}", "Base birth timestamp offset."),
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
                    ("at", "f64 (s)", "at: ${1:0.0}", "Base birth timestamp offset."),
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
                    ("at", "f64 (s)", "at: ${1:0.0}", "Base birth timestamp offset."),
                ],
            );
        }
    }

    // 9. Block-scoped keyword / field completions
    match enclosing_block_kind(source, position.line as usize) {
        BlockKind::Extern => vec![
            snippet_item("asset", "asset { ... }", "asset { ${1:orb_glow}, ${2:star_5} }", "Declare symbolic visual assets resolved by the host renderer."),
            snippet_item("anchor", "anchor { ... }", "anchor { ${1:boss_origin} }", "Declare named world-space anchor bindings."),
            snippet_item("material", "material { ... }", "material { ${1:plasma} }", "Declare symbolic material contracts."),
            snippet_item("tag", "tag { ... }", "tag { ${1:living} }", "Declare required host snapshot entity tags."),
        ],
        BlockKind::Shot => vec![
            snippet_item(
                "trajectory",
                "Trajectory",
                "trajectory: linear(${1:6.0})",
                "Closed-form analytical trajectory primitive.",
            ),
            snippet_item("sdf", "SdfExpr", "sdf: sphere(${1:0.25})", "3D SDF hitbox expression."),
            snippet_item("lifetime", "f64 | envelope(...)", "lifetime: ${1:5.0}", "Natural lifetime in seconds, or `envelope(total, telegraph: ..., expand: ..., collapse: ...)`.") ,
            snippet_item("radius", "f64", "radius: ${1:0.25}", "Optional explicit bounding radius."),
            snippet_item(
                "color",
                "Color | cycle(...)",
                "color: hex(\"${1:#FF334D}\")",
                "Base color (`rgb`, `rgba`, `hsv`, `hsva`, `hex`, or `cycle([...], freq: <hz>, mode: smooth|step)`).",
            ),
            snippet_item("emissive", "f64", "emissive: ${1:1.8}", "Base HDR emissive intensity."),
            snippet_item("scale", "f32", "scale: ${1:1.0}", "Base scale multiplier (> 0)."),
            snippet_item("scale_rate", "f32", "scale_rate: ${1:0.0}", "Linear scale growth/shrink rate per second."),
            snippet_item("spin", "deg/s", "spin: ${1:60.0}", "Visual spin angular velocity in degrees/sec."),
            snippet_item("hit", "despawn | pierce | none", "hit: ${1:despawn}", "Collision & despawn policy."),
            snippet_item(
                "asset",
                "symbol",
                "asset: ${1:star_5}",
                "Symbolic visual asset declared via `extern { asset { <name> } }`.",
            ),
            snippet_item(
                "attach",
                "follow | spawn | world",
                "attach: ${1:follow}",
                "Per-shot anchor policy: 'follow', 'spawn', or 'world'.",
            ),
            snippet_item(
                "anchor",
                "symbol",
                "anchor: ${1:boss}",
                "Continuously follow a named `extern { anchor { <symbol> } }` entity.",
            ),
            snippet_item(
                "spawn_origin",
                "symbol",
                "spawn_origin: ${1:boss}",
                "Sample a named `extern { anchor { <symbol> } }` entity at birth, then fly independently.",
            ),
        ],
        BlockKind::Behavior => vec![
            snippet_item("on spawn", "on spawn { ... }", "on spawn {\n    homing(${1:living}, ${2:10.0})\n}", "Fires at projectile birth (tau = 0)."),
            snippet_item("on time", "on time(dt) { ... }", "on time(${1:0.8}) {\n    stop()\n    emissive(${2:2.8})\n}", "Fires at local projectile elapsed time dt > 0."),
            snippet_item("on spell_time", "on spell_time(t) { ... }", "on spell_time(${1:1.8}) {\n    stop()\n}", "Fires at global spell clock timestamp t."),
            snippet_item("on wall_hit", "on wall_hit { ... }", "on wall_hit {\n    reflect(${1:0.92}, ${2:3})\n}", "Fires on terrain/wall collision."),
            snippet_item("on enter", "on enter(filter, r) { ... }", "on enter(${1:living & !caster}, ${2:2.8}) {\n    speed_scale(${3:0.25})\n}", "Fires when a matching entity enters proximity radius."),
            snippet_item("on exit", "on exit(filter, r) { ... }", "on exit(${1:living & !caster}, ${2:2.8}) {\n    reset()\n}", "Fires when a matching entity exits proximity radius."),
        ],
        BlockKind::OnBlock => vec![
            snippet_item("stop()", "stop()", "stop()", "Freeze projectile (`speed_scale = 0`, `accel = (0, 0, 0)`)."),
            snippet_item("speed(...)", "speed(v)", "speed(${1:8.0})", "Set explicit outgoing speed >= 0."),
            snippet_item("speed_scale(...)", "speed_scale(factor)", "speed_scale(${1:0.25})", "Scale outgoing speed relative to initial base speed."),
            snippet_item("turn(...)", "turn(yaw [, pitch])", "turn(${1:45.0})", "Rotate outgoing velocity vector in degrees."),
            snippet_item("accel(...)", "accel(ax, ay, az)", "accel(${1:0.0}, ${2:-9.8}, ${3:0.0})", "Apply constant acceleration vector."),
            snippet_item("omega(...)", "omega(deg/s)", "omega(${1:180.0})", "Override CircularArc angular velocity."),
            snippet_item("omega_scale(...)", "omega_scale(factor)", "omega_scale(${1:-1.0})", "Scale CircularArc angular velocity relative to initial omega."),
            snippet_item("homing(...)", "homing(tag, speed)", "homing(${1:living}, ${2:10.0})", "Re-aim toward snapshot-tracked entity tag."),
            snippet_item("reflect(...)", "reflect(restitution, max_bounces)", "reflect(${1:0.92}, ${2:3})", "Elastic wall reflection (`on wall_hit` only)."),
            snippet_item("color(...)", "color(c | cycle(...))", "color(${1:hsv(132.0, 0.9, 1.0)})", "Override static or cycling color."),
            snippet_item("emissive(...)", "emissive(v)", "emissive(${1:2.8})", "Override HDR emissive intensity."),
            snippet_item("scale(...)", "scale(v)", "scale(${1:1.2})", "Override scale multiplier (> 0)."),
            snippet_item("scale_rate(...)", "scale_rate(v)", "scale_rate(${1:0.0})", "Override linear scale growth/shrink rate."),
            snippet_item("burst(...)", "burst(emitter)", "burst(${1:sub_emitter})", "Compile-time 1->N burst split."),
            snippet_item("reset()", "reset([all|style|speed])", "reset()", "Restore base appearance and/or speed."),
            snippet_item("kill()", "kill()", "kill()", "Terminate projectile at trigger timestamp."),
        ],
        BlockKind::Emitter => repeat_pattern_snippets(),
        BlockKind::Main => {
            let mut items = vec![
                snippet_item(
                    "emit",
                    "emit(target, at: ...)",
                    "emit(${1:ring_burst}, at: ${2:0.0})",
                    "Schedule an emitter or direct shot inside main.",
                ),
                snippet_item(
                    "phase",
                    "phase <name> { }",
                    "phase ${1:opening} {\n    \n}",
                    "Named timeline phase scheduling deterministic emitter waves.",
                ),
            ];
            for name in declared_emitters {
                items.push(snippet_item(
                    &format!("emit({name})"),
                    "emitter wave",
                    &format!("emit({name}, at: ${{1:0.0}}, repeat: ${{2:1}}, every: ${{3:0.5}}, phase_step: ${{4:0.0}})"),
                    "Emit this declared emitter inside main.",
                ));
            }
            for name in declared_shots {
                items.push(snippet_item(
                    &format!("emit({name})"),
                    "direct shot",
                    &format!("emit({name}, at: ${{1:0.0}})"),
                    "Emit this declared shot directly at the origin inside main.",
                ));
            }
            items
        }
        BlockKind::Phase => {
            let mut items = vec![
                snippet_item(
                    "emit",
                    "emit(target, at: ...)",
                    "emit(${1:ring_burst}, at: ${2:0.0}, repeat: ${3:4}, every: ${4:0.5}, phase_step: ${5:0.0})",
                    "Schedule an emitter or direct shot wave inside this phase.",
                ),
                snippet_item(
                    "for",
                    "for <var> in <start>..<end> { ... }",
                    "for ${1:w} in 0..${2:32} {\n    emit(${3:ring_burst}, at: ${1:w} * 0.05, phase: ${1:w} * 15.0)\n}",
                    "Compile-time bounded loop for parametric curves and nonlinear phase steps.",
                ),
                snippet_item(
                    "let",
                    "let <name> = <expr>",
                    "let ${1:angle} = ${2:0.0}",
                    "Local compile-time constant, shot, behavior, or emitter value.",
                ),
            ];
            for name in declared_emitters {
                items.push(snippet_item(
                    &format!("emit({name})"),
                    "emitter wave",
                    &format!("emit({name}, at: ${{1:0.0}}, repeat: ${{2:1}}, every: ${{3:0.5}}, phase_step: ${{4:0.0}})"),
                    "Emit this declared emitter inside the current phase.",
                ));
            }
            for name in declared_shots {
                items.push(snippet_item(
                    &format!("emit({name})"),
                    "direct shot",
                    &format!("emit({name}, at: ${{1:0.0}})"),
                    "Emit this declared shot directly at the origin inside the current phase.",
                ));
            }
            items
        }
        BlockKind::TopLevel => vec![
            snippet_item(
                "extern",
                "extern { ... }",
                "extern {\n    asset { ${1:orb_glow}, ${2:star_5} }\n}",
                "Declare host-provided visual assets, anchors, materials, and entity tags.",
            ),
            snippet_item(
                "let",
                "let <NAME> = <expr>",
                "let ${1:SPEED} = ${2:6.0}",
                "Declare a compile-time constant, vector, shot, or behavior value.",
            ),
            snippet_item(
                "fn",
                "fn <name>(x) = <expr>",
                "fn ${1:ease_out}(${2:t}) = ${3:1.0 - (1.0 - t) * (1.0 - t)}",
                "Declare a pure compile-time scalar or Vec3 formula function.",
            ),
            snippet_item(
                "shot",
                "shot <name> { }",
                "shot ${1:star_shot} {\n    trajectory: linear(${2:6.0})\n    sdf: sphere(0.25)\n    lifetime: 5.0\n    color: hex(\"#FFD940\")\n    emissive: 2.0\n    asset: star_5\n}",
                "Declare a pure static shot template.",
            ),
            snippet_item(
                "behavior",
                "behavior <name>(...) { }",
                "behavior ${1:time_stop}(${2:stop_at}) {\n    on spell_time(${2:stop_at}) {\n        stop()\n    }\n}",
                "Declare a reusable parameterized behavior template.",
            ),
            snippet_item(
                "emitter",
                "emitter <name> { }",
                "emitter ${1:ring_burst} {\n    repeat ${2:24} ring(radius: ${3:1.2}, phase: 0.0): ${4:star_shot}\n}",
                "Declare a reusable spatial emission template.",
            ),
            snippet_item(
                "@pose",
                "@pose(look|horizontal|world)",
                "@pose(${1|look,horizontal,world|})",
                "Set the program-level host orientation policy on the following `main` block.",
            ),
            snippet_item(
                "main",
                "main(...) { }",
                "main {\n    emit(${1:ring_burst}, at: 0.0, repeat: 4, every: 0.5, phase_step: 7.5)\n}",
                "Declare the single program timeline entry point.",
            ),
        ],
    }
}

fn repeat_pattern_snippets() -> Vec<CompletionItem> {
    vec![
        snippet_item(
            "repeat ring",
            "repeat N ring(...): shot",
            "repeat ${1:24} ring(radius: ${2:1.2}, phase: 0.0): ${3:orb}",
            "Emit a folded circular ring pattern.",
        ),
        snippet_item(
            "repeat fan",
            "repeat N fan(...): shot",
            "repeat ${1:9} fan(spread: ${2:60.0}, radius: ${3:1.0}, phase: ${4:-30.0}): ${5:orb}",
            "Emit an angular fan pattern.",
        ),
        snippet_item(
            "repeat spiral",
            "repeat N spiral(...): shot",
            "repeat ${1:24} spiral(turns: ${2:1.5}, radius_start: 0.5, radius_end: 2.5, dt: 0.04): ${3:orb}",
            "Emit a time-staggered spiral pattern.",
        ),
        snippet_item(
            "repeat point",
            "repeat 1 point(...): shot",
            "repeat 1 point(x: 0.0, y: 0.0, z: 0.0, yaw: 0.0): ${1:orb}",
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

fn catalog_completion_items(
    lang: LanguageKind,
    category: &'static str,
    pad: &str,
) -> Vec<CompletionItem> {
    calls_by_category(lang, category)
        .into_iter()
        .map(|spec| {
            snippet_item(
                spec.name(),
                &spec.display_signature(),
                &spec.completion_snippet(pad),
                &spec.completion_documentation(),
            )
        })
        .collect()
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
