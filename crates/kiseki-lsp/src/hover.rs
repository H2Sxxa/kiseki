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
        _ => None,
    }
}
