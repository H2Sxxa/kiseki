//! Structured rich hover documentation for `.dmk` spell cards and `.world` scenario scripts.

use kiseki_dsl::ast::TrajectoryExpr;
use kiseki_dsl::{lower_and_validate_sdf, parse_dmk};
use tower_lsp::lsp_types::{Hover, HoverContents, MarkupContent, MarkupKind, Position};

use crate::navigation::{
    extract_block_names, extract_solid_names, find_emitter, find_shot, word_at_position,
};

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
                        format!("{:.2} (atlas {})", shot.emissive, shot.atlas_id),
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
    match word {
        "arc" => Some(rich(
            "Trajectory",
            "arc(cx, cy, cz; radius; start_deg; deg_per_sec; vy)",
            "Closed-form circular or helical orbital trajectory (exact f64, zero integration drift).",
            &[
                ("cx, cy, cz", "Orbital center in local coordinates"),
                ("radius", "Horizontal orbit radius in world units"),
                ("start_deg", "Initial azimuth angle at τ = 0 (degrees)"),
                ("deg_per_sec", "Angular velocity ω (degrees/sec, +CCW / -CW)"),
                ("vy", "Vertical axial velocity (units/sec)"),
            ],
            Some("trajectory: arc(0.0, 1.5, 0.0; 2.8; 0.0; 135.0; 0.55)"),
        )),
        "linear" => Some(rich(
            "Trajectory",
            "linear(ox, oy, oz; vx, vy, vz)",
            "Constant-velocity analytical trajectory: p(τ) = o + v·τ.",
            &[
                ("ox, oy, oz", "Local launch origin"),
                ("vx, vy, vz", "Constant velocity vector (units/sec)"),
            ],
            Some("trajectory: linear(0.0, 1.0, 0.0; 5.0, 0.0, 0.0)"),
        )),
        "accel" => Some(rich(
            "Trajectory",
            "accel(ox, oy, oz; vx, vy, vz; ax, ay, az)",
            "Constant-acceleration parabolic trajectory: p(τ) = o + v·τ + ½a·τ².",
            &[
                ("o", "Local launch origin"),
                ("v", "Initial velocity vector"),
                ("a", "Constant acceleration (e.g. gravity)"),
            ],
            Some("trajectory: accel(0, 1.5, 0; 4.0, 3.0, 0; 0, -2.5, 0)"),
        )),
        "spline" => Some(rich(
            "Trajectory",
            "spline((x0, y0, z0), (x1, y1, z1), ...; duration)",
            "Controlled short-horizon C1 cubic Hermite spline path.",
            &[
                ("points", "2+ control points in local coordinates"),
                ("duration", "Total traversal time in seconds"),
            ],
            Some("trajectory: spline((0, 0, 0), (3, 2, 0.8), (6, 0.5, 0); 4.0)"),
        )),
        "static" => Some(rich(
            "Trajectory",
            "static(x, y, z)",
            "Stationary projectile anchored at fixed local coordinates.",
            &[("x, y, z", "Local coordinates")],
            Some("trajectory: static(0.0, 1.5, 0.0)"),
        )),
        "sphere" => Some(rich(
            "SDF · L = 1.0",
            "sphere(radius)",
            "Exact 3D sphere signed distance hitbox.",
            &[("radius", "Collision & visual radius in world units")],
            Some("sdf: sphere(0.22)"),
        )),
        "capsule" => Some(rich(
            "SDF · L = 1.0",
            "capsule(ax, ay, az; bx, by, bz; radius)",
            "Exact 3D capsule segment SDF hitbox (ideal for needles & laser segments).",
            &[("a / b", "Segment endpoints in local space"), ("radius", "Tube radius")],
            Some("sdf: capsule(0, 0, 0; 0, 0.5, 0; 0.14)"),
        )),
        "smooth_union" => Some(rich(
            "CSG · L = max",
            "smooth_union(sdf_a, sdf_b, k)",
            "Polynomial smooth-minimum blend of two SDF shapes.",
            &[("sdf_a, sdf_b", "Child SDF expressions"), ("k", "Blend smoothing radius")],
            Some("sdf: smooth_union(sphere(0.22), capsule(0,0,0; 0,0.45,0; 0.14), 0.1)"),
        )),
        "union" => Some(rich(
            "CSG · L = max",
            "union(sdf_a, sdf_b)",
            "Exact CSG union min(a, b) of two SDF expressions.",
            &[("sdf_a, sdf_b", "Child SDF expressions")],
            None,
        )),
        "domain_scale" => Some(rich(
            "SDF Modifier",
            "domain_scale(sdf, factor)",
            "Uncompensated domain scale; Lipschitz bound automatically becomes L / factor.",
            &[("factor", "Positive domain scale factor")],
            None,
        )),
        "output_scale" => Some(rich(
            "SDF Modifier",
            "output_scale(sdf, factor)",
            "Multiplies signed distance output by factor; Lipschitz bound automatically becomes L * factor.",
            &[("factor", "Positive output scale multiplier")],
            Some("sdf: output_scale(sphere(0.25), 1.5)"),
        )),
        "warp" => Some(rich(
            "SDF Modifier",
            "warp(sdf, bound: L)",
            "Opaque domain warp requiring an explicit conservative Lipschitz upper bound L.",
            &[
                ("sdf", "Child SDF expression"),
                ("bound", "Explicit conservative upper Lipschitz bound L (> 0)"),
            ],
            Some("sdf: warp(sphere(0.25), bound: 2.0)"),
        )),
        "repeat" => Some(rich(
            "Pattern",
            "repeat <count> ring|fan|spiral|point(...) { emit(...) | alt(...) }",
            "Statically unfolds N projectiles arranged by a spatial/temporal pattern onto shared deduplicated .kir templates.",
            &[
                ("count", "Number of projectiles emitted in this burst"),
                ("pattern", "ring(...), fan(...), spiral(...), or point(...)"),
            ],
            Some("repeat 24 ring(radius: 1.2, phase: 0.0) {\n    alt(star_gold, star_cyan)\n}"),
        )),
        "ring" => Some(rich(
            "Pattern",
            "ring(radius: r, phase: deg, t_birth: s, group: g, mask: m)",
            "Distributes N projectiles evenly around a 360° horizontal circle, rotating each shot's yaw radially outward.",
            &[
                ("radius", "Spawn ring radius in world units"),
                ("phase", "Initial yaw offset in degrees"),
                ("t_birth", "Optional local birth time offset (seconds)"),
                ("group / mask", "Optional collision bitmasks"),
            ],
            Some("repeat 24 ring(radius: 1.2, phase: 0.0) { emit(orb) }"),
        )),
        "fan" => Some(rich(
            "Pattern",
            "fan(spread: deg, radius: r, phase: deg, t_birth: s, group: g, mask: m)",
            "Spreads N projectiles evenly across an angular arc of `spread` degrees starting at `phase`.",
            &[
                ("spread", "Total fan angle in degrees"),
                ("radius", "Spawn arc radius in world units"),
                ("phase", "Starting yaw angle in degrees (use -spread/2 to center on +X)"),
            ],
            Some("repeat 9 fan(spread: 60.0, radius: 1.0, phase: -30.0) { emit(star_5) }"),
        )),
        "spiral" => Some(rich(
            "Pattern",
            "spiral(turns: n, radius_start: r0, radius_end: r1, dt: s, phase: deg)",
            "Emits N projectiles staggered by `dt` seconds along an expanding/contracting spiral of `turns` rotations.",
            &[
                ("turns", "Total number of full 360° turns"),
                ("radius_start / radius_end", "Start and end spawn radius"),
                ("dt", "Time interval between consecutive shots (seconds)"),
                ("phase", "Initial yaw angle in degrees"),
            ],
            Some("repeat 24 spiral(turns: 1.5, radius_start: 0.5, radius_end: 2.5, dt: 0.04) { emit(orb) }"),
        )),
        "point" => Some(rich(
            "Pattern",
            "point(x: dx, y: dy, z: dz, yaw: deg, t_birth: s)",
            "Emits projectile(s) from an exact local offset (x, y, z) with explicit yaw rotation.",
            &[
                ("x, y, z", "Local spawn offset in world units"),
                ("yaw", "Yaw rotation around +Y in degrees"),
                ("t_birth", "Optional local birth time offset (seconds)"),
            ],
            Some("repeat 1 point(x: 0.0, y: 0.0, z: 0.0, yaw: 0.0) { emit(spark_main_beam) }"),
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
        "bindings" => Some(rich(
            "Contract",
            "bindings { required|optional <kind> <symbol> [= default] }",
            "Declares static resource and parameter contracts validated atomically at .kir load time (prefer `import` for concise declarations).",
            &[],
            None,
        )),
        "requires" => Some(rich(
            "Contract",
            "requires { tag(<name>) }",
            "Declares required host entity snapshot tags validated at .kir load time (can also use `import tag { <name> }`).",
            &[],
            None,
        )),
        "tag" => Some(rich(
            "Contract",
            "tag(<name>)  |  import tag { <name> }",
            "Declares a required host snapshot entity tag (e.g. `player`, `boss`).",
            &[],
            Some("import tag { player }"),
        )),
        "shot" => Some(rich("Declaration", "shot <name> { trajectory, sdf, lifetime, color, emissive, atlas }", "Declares a reusable projectile template compiled into immutable .kir records.", &[], None)),
        "emitter" => Some(rich("Declaration", "emitter <name> { repeat N ring|fan|spiral(...) { emit(...) } }", "Declares a reusable firing pattern referenced by spell phases.", &[], None)),
        "spell" => Some(rich("Declaration", "spell <name> { duration: <sec>  phase ... }", "Top-level deterministic spell card timeline.", &[], None)),
        "phase" => Some(rich("Timeline", "phase <name> { emit <emitter>(at, repeat, every, phase_step) }", "Named timeline section scheduling deterministic emission waves.", &[], None)),
        "trajectory" => Some(rich("Field", "trajectory: <primitive>", "Closed-form analytical f64 trajectory (linear, arc, accel, spline, static).", &[], None)),
        "sdf" => Some(rich("Field", "sdf: <SdfExpr>", "Exact 3D SDF hitbox with compile-time Lipschitz verification.", &[], None)),
        "lifetime" => Some(rich("Field", "lifetime: <seconds>", "Natural lifetime before t_raw_death.", &[], None)),
        "color" => Some(rich("Field", "color: r, g, b, a", "Base linear RGBA color components in 0.0 .. 1.0.", &[], None)),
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
            "color_cycle: (r,g,b), (r,g,b)[, ...]; <freq> [smooth|step]",
            "Closed-form periodic multi-color / high-frequency flash palette evaluated in O(1) time (2..4 stops).",
            &[
                ("freq", "Full palette cycles per second"),
                ("mode", "smooth (interpolated) or step (hard warning strobe)"),
            ],
            Some("color_cycle: (1.0, 0.15, 0.15), (1.0, 0.95, 0.2); 12.0 step"),
        )),
        "enter" | "exit" => Some(rich(
            "Sensor",
            "on enter(<tag_filter>, <radius>) { ... } / on exit(...)",
            "Tag-filtered proximity sensor supporting positive & excluded tags (e.g. living & !caster). Applies kinematic (speed_scale, angular_scale, angular_velocity, acceleration) and visual patches via Copy-on-Time-Split.",
            &[],
            Some("on enter(living & !caster, 2.8) { speed_scale: 0.25 }"),
        )),
        "speed_scale" | "angular_scale" | "angular_velocity" | "restore_appearance" => Some(rich(
            "Trigger Patch",
            "speed_scale | angular_scale | angular_velocity | acceleration | restore_appearance",
            "Dynamic kinematic or visual property patch applied on trigger firing via deterministic Copy-on-Time-Split (speed_scale: 0.0 performs time-stop).",
            &[],
            None,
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
        "atlas" => Some(rich("Field (Legacy)", "atlas: <id>", "Legacy numeric texture atlas ID. Prefer explicit 'import asset { <name> }' + 'asset: <name>'.", &[], None)),
        _ => None,
    }
}

fn builtin_world_rich_hover(word: &str) -> Option<RichHoverDoc> {
    match word {
        "box" => Some(rich(
            "Collider · L = 1.0",
            "box(x0, y0, z0; x1, y1, z1)",
            "Axis-aligned 3D box SDF collider.",
            &[("min", "Lower corner (x0, y0, z0)"), ("max", "Upper corner (x1, y1, z1)")],
            Some("solid pillar = box(3.0, 0.0, -1.2; 3.8, 2.4, 1.2)"),
        )),
        "sphere" => Some(rich(
            "Collider · L = 1.0",
            "sphere(cx, cy, cz; radius)",
            "Exact 3D sphere SDF collider.",
            &[("center", "World-space center (cx, cy, cz)"), ("radius", "Radius in world units")],
            Some("solid dome = sphere(-2.8, 1.2, 0.0; 1.0)"),
        )),
        "capsule" => Some(rich(
            "Collider · L = 1.0",
            "capsule(ax, ay, az; bx, by, bz; radius)",
            "Exact 3D capsule segment SDF collider.",
            &[("a / b", "World-space segment endpoints"), ("radius", "Tube radius")],
            Some("solid gate = capsule(-1.6, 1.4, -3.0; 1.6, 1.4, -3.0; 0.45)"),
        )),
        "plane" => Some(rich(
            "Collider · L = 1.0",
            "plane(nx, ny, nz; offset)",
            "Infinite half-space floor or wall SDF (dot(p, n) - offset <= 0 is solid).",
            &[("normal", "Outward normal pointing into open air"), ("offset", "Signed offset along normal")],
            Some("solid floor = plane(0.0, 1.0, 0.0; 0.0)"),
        )),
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
        "world" => Some(rich("World", "world <name> { spawn_origin, solid, entity, at }", "Top-level declarative 3D scenario container paired with a .dmk spell card.", &[], None)),
        "pos" => Some(rich("Entity Path", "pos: (x, y, z)", "Stationary world-space f64 position for an entity.", &[], Some("pos: (0.0, 1.2, 0.0)"))),
        "arc" => Some(rich("Entity Path", "arc: (cx, cy, cz; radius; start_deg; deg_per_sec)", "Closed-form circular orbiting f64 path for an entity.", &[], Some("arc: (0.0, 0.9, 0.0; 3.8; 15.0; 38.0)"))),
        "nearest" => Some(rich("Selector", "nearest(<entity>)", "Selects the closest live projectile to `<entity>` at the enclosing `at <t>` timestamp.", &[], None)),
        "aim" => Some(rich("Action", "aim(<entity>, <speed>)", "Redirects a split projectile along a linear velocity vector aimed at `<entity>`.", &[], Some("split nearest(player_0) -> aim(player_0, 6.5)"))),
        _ => None,
    }
}
