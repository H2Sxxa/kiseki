//! Structured rich hover documentation for `.dmk` spell cards and `.world` scenario scripts.

use kiseki_dsl::ast::TrajectoryExpr;
use kiseki_dsl::{lower_and_validate_sdf, parse_dmk};
use lsp_types::{Hover, HoverContents, MarkupContent, MarkupKind, Position};

use crate::catalog::find_call;
use crate::navigation::{
    extract_block_names, extract_solid_names, find_emitter, find_shot, word_at_position,
};
use crate::tokens::LanguageKind;

/// Structured rich hover documentation card shared between VS Code Markdown and Kiseki Studio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichHoverDoc {
    /// Category badge (e.g. `"Trajectory"`, `"SDF · L = 1.0"`, `"Shot"`, `"World Collider"`).
    pub badge: String,
    /// Monospace signature header (e.g. `"arc(cx, cy, cz; r; start_deg; deg_per_sec; vy)"`).
    pub signature: String,
    /// Concise human-readable description.
    pub summary: String,
    /// Parameter or metadata rows `(name, description)`.
    pub params: Vec<(String, String)>,
    /// Optional single-line code example.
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
    if let Some((call_name, param_name)) = enclosing_call_param(source, position) {
        if let Some(doc) = param_hover(LanguageKind::Dmk, &call_name, &param_name) {
            return Some(doc);
        }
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
                    "emit {}(at: 0.0, repeat: 3, every: 1.0)",
                    emitter.name
                )),
            });
        }
    }

    builtin_dmk_rich_hover(&word)
}

/// Computes structured rich hover documentation for `.world` at `position`.
pub fn rich_hover_world(source: &str, position: Position) -> Option<RichHoverDoc> {
    if let Some((call_name, param_name)) = enclosing_call_param(source, position) {
        if let Some(doc) = param_hover(LanguageKind::World, &call_name, &param_name) {
            return Some(doc);
        }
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
            badge: "Solid · L = 1.0".to_owned(),
            signature: format!("solid {word}"),
            summary: "Named analytical 3D SDF collider active in the composite environment."
                .to_owned(),
            params: Vec::new(),
            example: Some(format!("at 5.00 {{ remove {word} }}")),
        });
    }

    builtin_world_rich_hover(&word)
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

fn rich(
    badge: &str,
    signature: &str,
    summary: &str,
    params: &[(&str, &str)],
    example: Option<&str>,
) -> RichHoverDoc {
    RichHoverDoc {
        badge: badge.to_owned(),
        signature: signature.to_owned(),
        summary: summary.to_owned(),
        params: params
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        example: example.map(str::to_owned),
    }
}

fn builtin_dmk_rich_hover(word: &str) -> Option<RichHoverDoc> {
    if let Some(spec) = find_call(LanguageKind::Dmk, word) {
        return Some(spec.to_rich_hover());
    }
    match word {
        "repeat" => Some(rich(
            "Pattern",
            "repeat <count> ring|fan|spiral|point(...) { ... } | : <shot>",
            "Statically unfolds N projectiles arranged by a spatial/temporal pattern onto shared deduplicated .kir templates (supports single-line `: shot` or block `{ ... }`).",
            &[
                ("count", "Number of projectiles emitted in this burst"),
                ("pattern", "ring(...), fan(...), spiral(...), or point(...)"),
            ],
            Some("repeat 24 ring(radius: 1.2, phase: 0.0): star_gold"),
        )),
        "ring" => Some(rich(
            "Pattern",
            "ring(radius: r, phase: deg, pitch: deg, at: s, group: g, mask: m)",
            "Distributes N projectiles evenly around a 360° circle, rotating each shot's yaw radially outward (optional 3D elevation via `pitch`).",
            &[
                ("radius", "Spawn ring radius in world units"),
                ("phase", "Initial yaw offset in degrees"),
                ("pitch", "Optional 3D elevation angle in degrees"),
                ("at", "Optional local birth time offset (seconds)"),
            ],
            Some("repeat 24 ring(radius: 1.2, phase: 0.0, pitch: 15.0): orb"),
        )),
        "fan" => Some(rich(
            "Pattern",
            "fan(spread: deg, radius: r, phase: deg, pitch: deg, at: s)",
            "Spreads N projectiles evenly across an angular arc of `spread` degrees starting at `phase`.",
            &[
                ("spread", "Total fan angle in degrees"),
                ("radius", "Spawn arc radius in world units"),
                ("phase", "Starting yaw angle in degrees (use -spread/2 to center on +X)"),
                ("pitch", "Optional 3D elevation angle in degrees"),
            ],
            Some("repeat 9 fan(spread: 60.0, radius: 1.0, phase: -30.0): star_5"),
        )),
        "spiral" => Some(rich(
            "Pattern",
            "spiral(turns: n, radius_start: r0, radius_end: r1, dt: s, phase: deg, pitch: deg)",
            "Emits N projectiles staggered by `dt` seconds along an expanding/contracting spiral of `turns` rotations.",
            &[
                ("turns", "Total number of full 360° turns"),
                ("radius_start / radius_end", "Start and end spawn radius"),
                ("dt", "Time interval between consecutive shots (seconds)"),
                ("phase / pitch", "Initial yaw and optional 3D elevation in degrees"),
            ],
            Some("repeat 24 spiral(turns: 1.5, radius_start: 0.5, radius_end: 2.5, dt: 0.04): orb"),
        )),
        "point" => Some(rich(
            "Pattern",
            "point(x: dx, y: dy, z: dz, yaw: deg, pitch: deg, at: s)",
            "Emits projectile(s) from an exact local offset (x, y, z) with explicit yaw and optional 3D pitch rotation.",
            &[
                ("x, y, z", "Local spawn offset in world units"),
                ("yaw / pitch", "Yaw around +Y and elevation pitch in degrees"),
                ("at", "Optional local birth time offset (seconds)"),
            ],
            Some("repeat 1 point(x: 0.0, y: 0.0, z: 0.0, yaw: 0.0): spark_main_beam"),
        )),
        "emit" => Some(rich(
            "Emission",
            "emit(<shot>)  |  emit <emitter>(at:, repeat:, every:, phase_step:)",
            "Inside `repeat { ... }`, emits a single `shot` template. Inside `phase { ... }`, schedules an `emitter` across one or more timed waves.",
            &[
                ("at", "First wave timestamp in seconds (phase emit)"),
                ("repeat", "Number of waves to fire (default 1)"),
                ("every", "Seconds between consecutive waves"),
                ("phase_step", "Additional yaw rotation in degrees added per wave"),
            ],
            Some("emit star_cone_fast(at: 1.65, repeat: 22, every: 0.24, phase_step: 0.0)"),
        )),
        "alt" => Some(rich(
            "Emission",
            "alt(shot_a, shot_b, ...)",
            "Cycles through the listed `shot` templates across the enclosing `repeat` indices (`i % branches.len()`), folding isomorphic curves onto shared .kir templates.",
            &[("shots", "Two or more declared `shot` template names")],
            Some("alt(star_gold, star_magenta, star_cyan)"),
        )),
        "duration" => Some(rich(
            "Field",
            "duration: <seconds>",
            "Total loop duration of the enclosing `spell` timeline in seconds.",
            &[],
            Some("duration: 12.0"),
        )),
        "radius" => Some(rich(
            "Field",
            "radius: <world_units>",
            "Optional explicit bounding radius override for broad-phase culling (auto-derived from `sdf` when omitted).",
            &[],
            Some("radius: 0.25"),
        )),
        "tag" => Some(rich(
            "Contract",
            "import tag { <name> }",
            "Declares a required host snapshot entity tag (e.g. `player`, `boss`).",
            &[],
            Some("import tag { player }"),
        )),
        "let" => Some(rich(
            "Constant",
            "let <NAME> = <expr>",
            "Compile-time f64 constant supporting `+`, `-`, `*`, `/`, parentheses, and referencing previously declared constants.",
            &[],
            Some("let RING_COUNT = 24\nlet HALF_SPREAD = 60.0 / 2.0"),
        )),
        "on" => Some(rich(
            "Trigger",
            "on time(t) | enter(filter, r) | exit(filter, r) | wall_hit",
            "Attaches a deterministic Copy-on-Time-Split trigger or compile-time burst to a `shot`.",
            &[],
            Some("on time(0.8): homing(player, 10.0)"),
        )),
        "kill" => Some(rich(
            "Trigger Action",
            "on time(t): kill  |  on enter(filter, r): kill  |  on wall_hit: kill",
            "Terminates the projectile cleanly when the trigger fires (recorded monotonically in ReplayLog).",
            &[],
            Some("on wall_hit: kill"),
        )),
        "shot" => Some(rich(
            "Declaration",
            "shot <name> [: <base>] { trajectory, sdf, lifetime, color, emissive, asset }",
            "Declares a reusable projectile template compiled into immutable .kir records. Supports single inheritance (`: <base>`).",
            &[],
            Some("shot cyan_orb : base_orb {\n    color: rgb(64, 210, 255)\n}"),
        )),
        "emitter" => Some(rich("Declaration", "emitter <name> { repeat N ring|fan|spiral(...): shot }", "Declares a reusable firing pattern referenced by spell phases.", &[], None)),
        "spell" => Some(rich("Declaration", "spell <name> { duration: <sec>  phase ... }", "Top-level deterministic spell card timeline.", &[], None)),
        "phase" => Some(rich("Timeline", "phase <name> { emit <emitter|shot>(at:, repeat:, every:, phase_step:) }", "Named timeline section scheduling deterministic emission waves.", &[], None)),
        "trajectory" => Some(rich("Field", "trajectory: <primitive>", "Closed-form analytical f64 trajectory (linear, arc, accel, spline, static).", &[], None)),
        "sdf" => Some(rich("Field", "sdf: <SdfExpr>", "Exact 3D SDF hitbox with compile-time Lipschitz verification.", &[], None)),
        "lifetime" => Some(rich("Field", "lifetime: <seconds>", "Natural lifetime before t_raw_death.", &[], None)),
        "color" => Some(rich(
            "Field",
            "color: rgb(r, g, b) | rgba(r, g, b, a) | hex(\"#RRGGBB[AA]\")",
            "Base projectile color using explicit 0..255 u8 RGB(A) or hex constructors.",
            &[],
            Some("color: rgb(255, 64, 96)"),
        )),
        "emissive" => Some(rich("Field", "emissive: <multiplier>", "HDR emissive glow intensity multiplier.", &[], None)),
        "import" => Some(rich(
            "Import",
            "import <asset|material|parameter|anchor|tag> { symbol [= default], ... }",
            "Declares host-resolved resource contracts in the .kir BindingManifest, resolved once at load time (zero hot-path cost).",
            &[
                ("kind", "Contract kind: asset, material, parameter, anchor, or tag"),
                ("symbol", "Host-resolved name (e.g. orb_glow, star_5, diamond, energy_ring, beam_rainbow)"),
            ],
            Some("import asset { orb_glow, star_5, beam_rainbow }"),
        )),
        "asset" => Some(rich(
            "Field",
            "asset: <symbol>",
            "References a declared 'import asset { <symbol> }' entry; resolved to a host visual ID once at load time (zero hot-path cost).",
            &[],
            Some("asset: star_5"),
        )),
        "attach" => Some(rich(
            "Field",
            "attach: follow | spawn | world",
            "Controls how units from this shot attach to the active anchor. Lets one spell mix attached beams ('follow'), detached projectiles ('spawn'), and world-locked markers ('world').",
            &[
                ("follow", "Continuously track the active anchor after birth"),
                ("spawn", "Sample the anchor once at emission time, then fly freely"),
                ("world", "Ignore any moving anchor and spawn in fixed world coordinates"),
            ],
            Some("attach: follow"),
        )),
        "anchor" => Some(rich(
            "Field",
            "anchor: <symbol>",
            "Continuously attach units from this shot to a named entity declared via 'import anchor { <symbol> }'.",
            &[],
            Some("anchor: boss_left"),
        )),
        "spawn_origin" => Some(rich(
            "Field",
            "spawn_origin: <symbol>",
            "Sample a named entity declared via 'import anchor { <symbol> }' at birth time, then fly independently.",
            &[],
            Some("spawn_origin: boss_right"),
        )),
        "wall_hit" | "reflect" => Some(rich(
            "Trigger",
            "on wall_hit: reflect(restitution: 0.9, max_bounces: 3)",
            "Reflects projectile velocity off SDF terrain surfaces via deterministic Copy-on-Time-Split recorded in ReplayLog.",
            &[
                ("restitution", "Bounce elasticity >= 0.0 (1.0 = perfectly elastic)"),
                ("max_bounces", "Maximum wall reflections before termination"),
            ],
            Some("on wall_hit: reflect(restitution: 0.95, max_bounces: 2)"),
        )),
        "homing" => Some(rich(
            "Trigger",
            "on time(<tau>): homing(<target_tag>, <speed>)",
            "Re-aims the unit toward a recorded EntitySnapshot target at local elapsed time <tau> after birth.",
            &[
                ("target_tag", "Logical host entity tag recorded via HostEvent::EntitySnapshot"),
                ("speed", "Outgoing linear speed in world units per second"),
            ],
            Some("on time(0.8): homing(player, 10.0)"),
        )),
        "color_cycle" => Some(rich(
            "Field",
            "color_cycle: [c1, c2, ...], freq: <hz>, mode: smooth|step",
            "Closed-form periodic multi-color / high-frequency flash palette evaluated in O(1) time (2..4 stops using rgb(), rgba(), or hex()).",
            &[
                ("freq", "Full palette cycles per second"),
                ("mode", "smooth (interpolated) or step (hard warning strobe)"),
            ],
            Some("color_cycle: [hex(\"#FF2626\"), hex(\"#FFF233\")], freq: 12.0, mode: step"),
        )),
        "enter" | "exit" => Some(rich(
            "Sensor",
            "on enter(<tag_filter>, <radius>) { ... } / on exit(...)",
            "Tag-filtered proximity sensor supporting positive & excluded tags (e.g. living & !caster). Applies kinematic (speed_scale, angular_scale, angular_velocity, accel) and visual patches via Copy-on-Time-Split.",
            &[],
            Some("on enter(living & !caster, 2.8) { speed_scale: 0.25 }"),
        )),
        "speed_scale" | "angular_scale" | "angular_velocity" | "reset" => Some(rich(
            "Trigger Patch",
            "speed_scale | angular_scale | angular_velocity | accel | reset[(all|style|speed)]",
            "Dynamic kinematic or visual property patch applied on trigger firing via deterministic Copy-on-Time-Split (`speed_scale: 0.0` performs time-stop; `reset` restores both speed and style, `reset(style)` restores visual appearance only, `reset(speed)` restores base speed).",
            &[],
            Some("on exit(living & !caster, 2.8) { reset }"),
        )),
        "aim" => Some(rich(
            "Field",
            "aim: <target_tag>, <speed>",
            "Birth-time aimed shot toward a snapshot-tracked host entity tag; preserves fan yaw spread for odd/even aimed fans.",
            &[],
            Some("aim: player, 8.5"),
        )),
        "burst" => Some(rich(
            "Trigger",
            "on time(<tau>): burst(<emitter_name>)",
            "Compile-time 1->N burst split: terminates the parent shell at local time <tau> and expands <emitter_name> from its exact 3D position (zero runtime overhead).",
            &[],
            Some("on time(1.0): burst(rice_bloom)"),
        )),
        _ => None,
    }
}

fn builtin_world_rich_hover(word: &str) -> Option<RichHoverDoc> {
    if let Some(spec) = find_call(LanguageKind::World, word) {
        return Some(spec.to_rich_hover());
    }
    match word {
        "spawn_origin" => Some(rich("Placement", "spawn_origin: (x, y, z) | <entity>", "Sets where the paired .dmk spell fires from. Units fly independently after birth.", &[], Some("spawn_origin: (0.0, 1.8, 0.0)"))),
        "anchor" => Some(rich("Placement", "anchor: <entity>", "Attaches the entire paired .dmk spell to a moving entity anchor (units translate with it).", &[], Some("anchor: player_0"))),
        "solid" => Some(rich("World", "solid <name> = box(...) | sphere(...) | capsule(...) | plane(...)", "Declares a universal analytical 3D SDF collider.", &[], None)),
        "remove" => Some(rich("HostEvent", "remove <solid_name>", "Dynamically removes a named solid collider at timestamp t.", &[], None)),
        "voxel_box" => Some(rich("Voxel", "voxel_box (x0, y0, z0) .. (x1, y1, z1)", "Places solid unit voxels over an inclusive integer box.", &[], None)),
        "voxel_clear" => Some(rich("Voxel", "voxel_clear (x0, y0, z0) .. (x1, y1, z1)", "Clears solid unit voxels over an inclusive integer box.", &[], None)),
        "entity" => Some(rich("World", "entity <name> { pos: (...) | arc: (...) }", "Declares an analytical f64 world entity (player, boss, target).", &[], None)),
        "at" => Some(rich("HostEvent", "at <seconds> { ... }", "Schedules chronological HostEvents compiled into ReplayLog.", &[], None)),
        "split" => Some(rich("HostEvent", "split nearest(<entity>) -> aim(<entity>, <speed>)", "Copy-on-Time-Splits the nearest live unit toward target entity.", &[], None)),
        "kill" => Some(rich("HostEvent", "kill radius(<entity>, <r>) | kill nearest(<entity>)", "Writes monotonic t_kill for affected live units.", &[], None)),
        "world" => Some(rich("Directive", "// @world <world_name>", "Top-level directive in a `.dmk` file binding it to a matching `.world` scenario.", &[], Some("// @world arena_demo"))),
        "nearest" => Some(rich("Selector", "nearest(<entity>)", "Selects the closest live projectile to `<entity>` at the enclosing `at <t>` timestamp.", &[], None)),
        _ => None,
    }
}

/// If `position` lies on a named-argument label (`name:`) inside a call `callee(...)`,
/// returns `(callee, name)`. Supports multi-line calls and `.world` colon-call syntax (`arc: (...)`).
fn enclosing_call_param(source: &str, position: Position) -> Option<(String, String)> {
    let line_idx = position.line as usize;
    let col_utf16 = position.character as usize;

    // Convert (line, utf16 col) to byte offset in `source`.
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

    // Extract the callee identifier immediately before `(` (skipping whitespace and optional `:` for `.world` `arc: (...)`).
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

fn param_hover(lang: LanguageKind, call_name: &str, param_name: &str) -> Option<RichHoverDoc> {
    if let Some(spec) = find_call(lang, call_name) {
        if let Some(param) = spec.find_param(param_name) {
            return Some(spec.param_rich_hover(param));
        }
    }
    if lang != LanguageKind::Dmk {
        return None;
    }
    let (badge, sig, desc, parent_sig) = match (call_name, param_name) {
        ("ring", "radius") => ("Param · ring", "radius: f64", "Spawn ring radius in world units.", "ring(radius:, phase:, pitch:, at:, group:, mask:)"),
        ("ring", "phase") => ("Param · ring", "phase: deg", "Initial yaw offset around +Y in degrees.", "ring(radius:, phase:, pitch:, at:, group:, mask:)"),
        ("ring", "pitch") => ("Param · ring", "pitch: deg", "Optional 3D elevation angle in degrees (+up / -down).", "ring(radius:, phase:, pitch:, at:, group:, mask:)"),
        ("ring", "at") => ("Param · ring", "at: seconds", "Local birth time offset in seconds within this emitter.", "ring(radius:, phase:, pitch:, at:, group:, mask:)"),
        ("ring", "group") => ("Param · ring", "group: u32", "Optional collision layer bitmask for emitted shots.", "ring(radius:, phase:, pitch:, at:, group:, mask:)"),
        ("ring", "mask") => ("Param · ring", "mask: u32", "Optional collision filter bitmask for emitted shots.", "ring(radius:, phase:, pitch:, at:, group:, mask:)"),

        ("fan", "spread") => ("Param · fan", "spread: deg", "Total angular fan width in degrees.", "fan(spread:, radius:, phase:, pitch:, at:)"),
        ("fan", "radius") => ("Param · fan", "radius: f64", "Spawn arc radius in world units.", "fan(spread:, radius:, phase:, pitch:, at:)"),
        ("fan", "phase") => ("Param · fan", "phase: deg", "Starting yaw angle in degrees (use -spread/2 to center on +X).", "fan(spread:, radius:, phase:, pitch:, at:)"),
        ("fan", "pitch") => ("Param · fan", "pitch: deg", "Optional 3D elevation angle in degrees (+up / -down).", "fan(spread:, radius:, phase:, pitch:, at:)"),
        ("fan", "at") => ("Param · fan", "at: seconds", "Local birth time offset in seconds within this emitter.", "fan(spread:, radius:, phase:, pitch:, at:)"),

        ("spiral", "turns") => ("Param · spiral", "turns: f64", "Total number of full 360° rotations across the repeat count.", "spiral(turns:, radius_start:, radius_end:, dt:, phase:, pitch:)"),
        ("spiral", "radius_start") => ("Param · spiral", "radius_start: f64", "Starting spawn radius at index 0.", "spiral(turns:, radius_start:, radius_end:, dt:, phase:, pitch:)"),
        ("spiral", "radius_end") => ("Param · spiral", "radius_end: f64", "Ending spawn radius at the final index.", "spiral(turns:, radius_start:, radius_end:, dt:, phase:, pitch:)"),
        ("spiral", "dt") => ("Param · spiral", "dt: seconds", "Stagger time interval between consecutive shots in seconds.", "spiral(turns:, radius_start:, radius_end:, dt:, phase:, pitch:)"),
        ("spiral", "phase") => ("Param · spiral", "phase: deg", "Initial yaw offset in degrees.", "spiral(turns:, radius_start:, radius_end:, dt:, phase:, pitch:)"),
        ("spiral", "pitch") => ("Param · spiral", "pitch: deg", "Optional 3D elevation angle in degrees.", "spiral(turns:, radius_start:, radius_end:, dt:, phase:, pitch:)"),
        ("spiral", "at") => ("Param · spiral", "at: seconds", "Base local birth time offset in seconds.", "spiral(turns:, radius_start:, radius_end:, dt:, phase:, pitch:)"),

        ("point", "x") => ("Param · point", "x: f64", "Local X spawn offset in world units.", "point(x:, y:, z:, yaw:, pitch:, at:)"),
        ("point", "y") => ("Param · point", "y: f64", "Local Y spawn offset in world units.", "point(x:, y:, z:, yaw:, pitch:, at:)"),
        ("point", "z") => ("Param · point", "z: f64", "Local Z spawn offset in world units.", "point(x:, y:, z:, yaw:, pitch:, at:)"),
        ("point", "yaw") => ("Param · point", "yaw: deg", "Yaw rotation around +Y in degrees.", "point(x:, y:, z:, yaw:, pitch:, at:)"),
        ("point", "pitch") => ("Param · point", "pitch: deg", "3D elevation pitch angle in degrees.", "point(x:, y:, z:, yaw:, pitch:, at:)"),
        ("point", "at") => ("Param · point", "at: seconds", "Local birth time offset in seconds.", "point(x:, y:, z:, yaw:, pitch:, at:)"),

        ("reflect", "restitution") => ("Param · reflect", "restitution: f64", "Bounce elasticity >= 0.0 (1.0 = perfectly elastic).", "reflect(restitution: 0.9, max_bounces: 3)"),
        ("reflect", "max_bounces") => ("Param · reflect", "max_bounces: u32", "Maximum number of wall reflections before termination.", "reflect(restitution: 0.9, max_bounces: 3)"),

        ("emit", "at") => ("Param · emit", "at: seconds", "First wave timestamp in seconds.", "emit <name>(at:, repeat:, every:, phase_step:)"),
        ("emit", "repeat") => ("Param · emit", "repeat: u32", "Total number of waves to fire (default 1).", "emit <name>(at:, repeat:, every:, phase_step:)"),
        ("emit", "every") => ("Param · emit", "every: seconds", "Time interval between consecutive waves in seconds.", "emit <name>(at:, repeat:, every:, phase_step:)"),
        ("emit", "phase_step") => ("Param · emit", "phase_step: deg", "Additional yaw rotation in degrees added per wave.", "emit <name>(at:, repeat:, every:, phase_step:)"),

        _ => return None,
    };
    Some(rich(badge, sig, desc, &[("call", parent_sig)], None))
}
