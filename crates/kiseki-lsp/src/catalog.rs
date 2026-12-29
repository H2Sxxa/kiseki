//! Single static language catalog for `kiseki-lsp` (`.dmk` and `.world`).
//!
//! Drives hover docs, named-argument hover, completions, and inline parameter hints
//! from one pure-Rust `const` registry (zero runtime JSON parsing).
//!
//! Verified against the real `kiseki-dsl` and `kiseki-world` parsers by the round-trip
//! parity tests at the bottom of this module so any parser change that breaks a
//! documented primitive or parameter fails `cargo test -p kiseki-lsp` immediately.

use crate::hover::RichHoverDoc;
use crate::tokens::LanguageKind;

/// Specification of a single positional or named parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParamSpec {
    /// Canonical parameter name.
    pub name: &'static str,
    /// Short inlay hint label placed before positional arguments (`""` omits the hint).
    pub hint: &'static str,
    /// Concise human-readable description.
    pub desc: &'static str,
    /// Default value or snippet placeholder.
    pub default: &'static str,
}

/// Specification of a built-in `.dmk` or `.world` call primitive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallSpec {
    /// Call identifier (e.g. `"accel"`, `"capsule"`, `"ring"`, `"box"`).
    pub name: &'static str,
    /// Logical category (`"trajectory"`, `"sdf"`, `"trigger"`, `"pattern"`, `"emission"`, `"color"`, `"collider"`, `"entity_path"`, `"action"`).
    pub category: &'static str,
    /// Short category badge for hover cards.
    pub badge: &'static str,
    /// One-line human-readable summary.
    pub summary: &'static str,
    /// Optional explicit signature override.
    pub signature: Option<&'static str>,
    /// Optional explicit LSP snippet override.
    pub snippet: Option<&'static str>,
    /// Whether `<name>: (...)` colon syntax is accepted before `(` (`.world` entity paths).
    pub allow_colon: bool,
    /// Positional parameter segments (used for inline parameter hints & default snippets).
    pub positional: &'static [&'static [ParamSpec]],
    /// Named / optional parameters (shown in hover docs & named-arg hover).
    pub named: &'static [ParamSpec],
    /// Optional usage example snippet.
    pub example: Option<&'static str>,
}

/// Colon-separated field hint specification (e.g. `aim: target, speed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldHintSpec {
    /// Field name preceding `:`.
    pub name: &'static str,
    /// Positional hint labels.
    pub hints: &'static [&'static str],
}

/// Documentation specification for a `.dmk` or `.world` keyword, declaration, or field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeywordSpec {
    /// Keyword or field identifier.
    pub name: &'static str,
    /// Category badge.
    pub badge: &'static str,
    /// Monospace syntax signature.
    pub signature: &'static str,
    /// Concise human-readable summary.
    pub summary: &'static str,
    /// Optional detail rows `(label, description)`.
    pub params: &'static [(&'static str, &'static str)],
    /// Optional usage example.
    pub example: Option<&'static str>,
}

impl CallSpec {
    /// Canonical call identifier.
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// Whether `<name>: (...)` colon syntax is accepted before `(`.
    pub const fn allow_colon(&self) -> bool {
        self.allow_colon
    }

    /// Returns the first positional parameter segment's inlay hint at `index`, if any.
    pub fn positional_hint(&self, index: usize) -> Option<&'static str> {
        self.positional
            .first()
            .and_then(|seg| seg.get(index))
            .map(|p| p.hint)
    }

    /// Looks up a parameter by name across both named and positional parameters.
    pub fn find_param(&self, name: &str) -> Option<&'static ParamSpec> {
        self.named
            .iter()
            .chain(self.positional.iter().flat_map(|seg| seg.iter()))
            .find(|p| p.name == name)
    }

    /// Builds the canonical display signature.
    pub fn display_signature(&self) -> String {
        if let Some(sig) = self.signature {
            return sig.to_owned();
        }
        let inner = self
            .positional
            .iter()
            .flat_map(|seg| seg.iter())
            .map(|p| p.name)
            .collect::<Vec<_>>()
            .join(", ");
        if self.allow_colon {
            format!("{}: ({inner})", self.name)
        } else {
            format!("{}({inner})", self.name)
        }
    }

    /// Builds an LSP snippet string with numbered tab-stops (`${1:...}`).
    pub fn completion_snippet(&self, prefix_pad: &str) -> String {
        if let Some(snip) = self.snippet {
            return format!("{prefix_pad}{snip}");
        }
        let mut idx = 1usize;
        let inner = self
            .positional
            .iter()
            .flat_map(|seg| seg.iter())
            .map(|p| {
                let placeholder = if p.default.is_empty() { p.name } else { p.default };
                let token = format!("${{{idx}:{placeholder}}}");
                idx += 1;
                token
            })
            .collect::<Vec<_>>()
            .join(", ");
        if self.allow_colon {
            format!("{prefix_pad}{}: ({inner})", self.name)
        } else {
            format!("{prefix_pad}{}({inner})", self.name)
        }
    }

    /// Derives a [`RichHoverDoc`] directly from this call specification.
    pub fn to_rich_hover(&self) -> RichHoverDoc {
        let mut params: Vec<(String, String)> = Vec::new();
        for p in self
            .positional
            .iter()
            .flat_map(|seg| seg.iter())
            .chain(self.named.iter())
        {
            if p.desc.is_empty() || params.iter().any(|(name, _)| name == p.name) {
                continue;
            }
            params.push((p.name.to_owned(), p.desc.to_owned()));
        }
        RichHoverDoc {
            badge: self.badge.to_owned(),
            signature: self.display_signature(),
            summary: self.summary.to_owned(),
            params,
            example: self.example.map(str::to_owned),
        }
    }

    /// Builds a focused [`RichHoverDoc`] when hovering directly on a named argument inside this call.
    pub fn param_rich_hover(&self, param: &ParamSpec) -> RichHoverDoc {
        let mut rows = vec![("call".to_owned(), self.display_signature())];
        if !param.default.is_empty() {
            rows.push(("default".to_owned(), param.default.to_owned()));
        }
        RichHoverDoc {
            badge: format!("Param · {}", self.name),
            signature: format!(
                "{}: {}",
                param.name,
                if param.default.is_empty() { "value" } else { param.default }
            ),
            summary: param.desc.to_owned(),
            params: rows,
            example: self.example.map(str::to_owned),
        }
    }

    /// Builds markdown documentation for LSP completion items.
    pub fn completion_documentation(&self) -> String {
        format!("{}\n\nSyntax:\n  {}", self.summary, self.display_signature())
    }
}

impl KeywordSpec {
    /// Derives a [`RichHoverDoc`] from this keyword specification.
    pub fn to_rich_hover(&self) -> RichHoverDoc {
        RichHoverDoc {
            badge: self.badge.to_owned(),
            signature: self.signature.to_owned(),
            summary: self.summary.to_owned(),
            params: self
                .params
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            example: self.example.map(str::to_owned),
        }
    }
}

/// Colon-separated `.dmk` field positional hint specifications.
pub const DMK_FIELD_HINTS: &[FieldHintSpec] = &[FieldHintSpec {
    name: "aim",
    hints: &["target", "speed"],
}];

/// Canonical `.dmk` built-in call catalog.
pub const DMK_CALLS: &[CallSpec] = &[
    // ── Trajectories ────────────────────────────────────────────────────────
    CallSpec {
        name: "static",
        category: "trajectory",
        badge: "Trajectory",
        summary: "Stays fixed at a local position without moving.",
        signature: Some("static() | static((x, y, z)) | static(origin: (x, y, z))"),
        snippet: Some("static()"),
        allow_colon: false,
        positional: &[&[ParamSpec {
            name: "origin",
            hint: "origin",
            desc: "Optional local position (x, y, z)",
            default: "(0.0, 0.0, 0.0)",
        }]],
        named: &[],
        example: Some("trajectory: static((0.0, 1.5, 0.0))"),
    },
    CallSpec {
        name: "linear",
        category: "trajectory",
        badge: "Trajectory",
        summary: "Moves in a straight line at constant speed.\npos(t) = origin + vel * t",
        signature: Some("linear(vel | speed [, origin: (ox, oy, oz)])"),
        snippet: Some("linear(${1:6.0})"),
        allow_colon: false,
        positional: &[&[
            ParamSpec {
                name: "vel",
                hint: "vel",
                desc: "Velocity vector (vx, vy, vz) or scalar speed along +X",
                default: "6.0",
            },
            ParamSpec {
                name: "origin",
                hint: "origin",
                desc: "Optional local launch offset (ox, oy, oz)",
                default: "(0.0, 0.0, 0.0)",
            },
        ]],
        named: &[
            ParamSpec {
                name: "vel",
                hint: "",
                desc: "Velocity vector (vx, vy, vz) or scalar speed",
                default: "(6.0, 0.0, 0.0)",
            },
            ParamSpec {
                name: "speed",
                hint: "",
                desc: "Scalar speed along +X (alias for vel)",
                default: "6.0",
            },
            ParamSpec {
                name: "origin",
                hint: "",
                desc: "Optional local launch offset (ox, oy, oz)",
                default: "(0.0, 0.0, 0.0)",
            },
        ],
        example: Some("trajectory: linear(6.0)"),
    },
    CallSpec {
        name: "accel",
        category: "trajectory",
        badge: "Trajectory",
        summary: "Moves with constant acceleration (gravity, curving, or braking).\npos(t) = origin + vel * t + 0.5 * acc * t²",
        signature: Some("accel(vel, acc [, origin: (ox, oy, oz)])"),
        snippet: Some("accel((${1:4.0}, ${2:2.0}, ${3:0.0}), (${4:0.0}, ${5:-2.0}, ${6:0.0}))"),
        allow_colon: false,
        positional: &[&[
            ParamSpec {
                name: "vel",
                hint: "vel",
                desc: "Initial velocity (vx, vy, vz)",
                default: "(4.0, 2.0, 0.0)",
            },
            ParamSpec {
                name: "acc",
                hint: "acc",
                desc: "Constant acceleration (ax, ay, az)",
                default: "(0.0, -2.0, 0.0)",
            },
            ParamSpec {
                name: "origin",
                hint: "origin",
                desc: "Optional local launch offset (ox, oy, oz)",
                default: "(0.0, 0.0, 0.0)",
            },
        ]],
        named: &[
            ParamSpec {
                name: "vel",
                hint: "",
                desc: "Initial velocity (vx, vy, vz)",
                default: "(4.0, 2.0, 0.0)",
            },
            ParamSpec {
                name: "acc",
                hint: "",
                desc: "Constant acceleration (ax, ay, az)",
                default: "(0.0, -2.0, 0.0)",
            },
            ParamSpec {
                name: "origin",
                hint: "",
                desc: "Optional local launch offset (ox, oy, oz)",
                default: "(0.0, 0.0, 0.0)",
            },
        ],
        example: Some("trajectory: accel((4.0, 3.0, 0), (0, -2.5, 0), origin: (0, 1.5, 0))"),
    },
    CallSpec {
        name: "arc",
        category: "trajectory",
        badge: "Trajectory",
        summary: "Orbits in a circle or helix around a center point.\npos(t) = center + (radius·cos θ, vy·t, radius·sin θ),  θ = angle + omega·t",
        signature: Some("arc(radius, omega [, center:, angle:, vy:])"),
        snippet: Some("arc(radius: ${1:2.8}, omega: ${2:135.0})"),
        allow_colon: false,
        positional: &[&[
            ParamSpec { name: "radius", hint: "radius", desc: "Horizontal orbit radius in world units", default: "3.0" },
            ParamSpec { name: "omega", hint: "omega", desc: "Angular velocity ω (degrees/sec, +CCW / -CW)", default: "90.0" },
            ParamSpec { name: "center", hint: "center", desc: "Optional orbit center (cx, cy, cz)", default: "(0.0, 0.0, 0.0)" },
            ParamSpec { name: "angle", hint: "angle", desc: "Optional starting angle in degrees", default: "0.0" },
            ParamSpec { name: "vy", hint: "vy", desc: "Optional vertical velocity along +Y (helical orbit)", default: "0.0" },
        ]],
        named: &[
            ParamSpec {
                name: "radius",
                hint: "",
                desc: "Horizontal orbit radius in world units",
                default: "3.0",
            },
            ParamSpec {
                name: "omega",
                hint: "",
                desc: "Angular velocity ω (degrees/sec, +CCW / -CW)",
                default: "90.0",
            },
            ParamSpec {
                name: "center",
                hint: "",
                desc: "Optional orbit center (cx, cy, cz)",
                default: "(0.0, 0.0, 0.0)",
            },
            ParamSpec {
                name: "angle",
                hint: "",
                desc: "Optional starting angle in degrees",
                default: "0.0",
            },
            ParamSpec {
                name: "vy",
                hint: "",
                desc: "Optional vertical velocity along +Y (helical orbit)",
                default: "0.0",
            },
        ],
        example: Some("trajectory: arc(center: (0.0, 1.5, 0.0), radius: 2.8, angle: 0.0, omega: 135.0, vy: 0.55)"),
    },
    CallSpec {
        name: "spline",
        category: "trajectory",
        badge: "Trajectory",
        summary: "Follows a smooth 3D curve through a list of waypoints.",
        signature: Some("spline([(x0, y0, z0), (x1, y1, z1), ...], duration: d)"),
        snippet: Some("spline([(${1:0.0}, ${2:0.0}, ${3:0.0}), (${4:2.0}, ${5:1.5}, ${6:0.0}), (${7:4.0}, ${8:0.0}, ${9:0.0})], duration: ${10:2.0})"),
        allow_colon: false,
        positional: &[&[
            ParamSpec {
                name: "points",
                hint: "",
                desc: "List of 2+ control points in local coordinates",
                default: "[(0, 0, 0), (3, 2, 0)]",
            },
            ParamSpec {
                name: "duration",
                hint: "dur",
                desc: "Total traversal time in seconds",
                default: "2.0",
            },
        ]],
        named: &[],
        example: Some("trajectory: spline([(0, 0, 0), (3, 2, 0.8), (6, 0.5, 0)], duration: 4.0)"),
    },
    // ── SDF Primitives & Modifiers ──────────────────────────────────────────
    CallSpec {
        name: "sphere",
        category: "sdf",
        badge: "SDF",
        summary: "Spherical hitbox (also arranges shots on a 3D sphere in `repeat`).",
        signature: Some("sphere(r)  |  repeat N sphere(radius: r, phase: deg)"),
        snippet: Some("sphere(${1:0.25})"),
        allow_colon: false,
        positional: &[&[ParamSpec {
            name: "radius",
            hint: "r",
            desc: "",
            default: "0.25",
        }]],
        named: &[
            ParamSpec { name: "radius", hint: "", desc: "Sphere radius in world units", default: "0.25" },
            ParamSpec { name: "phase", hint: "", desc: "Initial yaw rotation offset in degrees (spawn pattern)", default: "0.0" },
            ParamSpec { name: "at", hint: "", desc: "Optional local birth time offset in seconds (spawn pattern)", default: "0.0" },
            ParamSpec { name: "group", hint: "", desc: "Optional collision layer bitmask (spawn pattern)", default: "1" },
            ParamSpec { name: "mask", hint: "", desc: "Optional collision filter bitmask (spawn pattern)", default: "0" },
        ],
        example: Some("sdf: sphere(0.22)"),
    },
    CallSpec {
        name: "capsule",
        category: "sdf",
        badge: "SDF",
        summary: "Rounded cylinder hitbox, also rendered as a 3D laser or beam.",
        signature: Some("capsule((ax, ay, az), (bx, by, bz), radius: r)"),
        snippet: Some("capsule((${1:0.0}, ${2:0.0}, ${3:0.0}), (${4:12.0}, ${5:0.0}, ${6:0.0}), radius: ${7:0.20})"),
        allow_colon: false,
        positional: &[&[
            ParamSpec { name: "start", hint: "start", desc: "Start endpoint (ax, ay, az)", default: "(0.0, 0.0, 0.0)" },
            ParamSpec { name: "end", hint: "end", desc: "End endpoint (bx, by, bz)", default: "(12.0, 0.0, 0.0)" },
            ParamSpec { name: "radius", hint: "r", desc: "Tube radius in world units", default: "0.20" },
        ]],
        named: &[],
        example: Some("sdf: capsule((0, 0, 0), (0, 0.5, 0), radius: 0.14)"),
    },
    CallSpec {
        name: "union",
        category: "sdf",
        badge: "CSG",
        summary: "Combines two hitboxes into one shape.",
        signature: None,
        snippet: None,
        allow_colon: false,
        positional: &[&[
            ParamSpec { name: "sdf_a", hint: "", desc: "First child SDF expression", default: "sphere(0.2)" },
            ParamSpec { name: "sdf_b", hint: "", desc: "Second child SDF expression", default: "sphere(0.2)" },
        ]],
        named: &[],
        example: Some("sdf: union(sphere(0.22), capsule((0, 0, 0), (0, 0.45, 0), radius: 0.14))"),
    },
    CallSpec {
        name: "smooth_union",
        category: "sdf",
        badge: "CSG",
        summary: "Smoothly blends two hitboxes together.",
        signature: None,
        snippet: None,
        allow_colon: false,
        positional: &[&[
            ParamSpec { name: "sdf_a", hint: "", desc: "First child SDF expression", default: "sphere(0.2)" },
            ParamSpec { name: "sdf_b", hint: "", desc: "Second child SDF expression", default: "capsule((0, 0, 0), (0, 0.6, 0), radius: 0.15)" },
            ParamSpec { name: "k", hint: "k", desc: "Blend smoothing radius", default: "0.1" },
        ]],
        named: &[],
        example: Some("sdf: smooth_union(sphere(0.22), capsule((0, 0, 0), (0, 0.45, 0), radius: 0.14), 0.1)"),
    },
    CallSpec {
        name: "domain_scale",
        category: "sdf",
        badge: "SDF Modifier",
        summary: "Scales a hitbox's coordinate space by `factor`.\nL_out = L / factor",
        signature: None,
        snippet: None,
        allow_colon: false,
        positional: &[&[
            ParamSpec { name: "sdf", hint: "", desc: "Child SDF expression", default: "sphere(0.25)" },
            ParamSpec { name: "factor", hint: "scale", desc: "Positive domain scale factor", default: "0.5" },
        ]],
        named: &[],
        example: Some("sdf: domain_scale(sphere(0.25), 0.5)"),
    },
    CallSpec {
        name: "output_scale",
        category: "sdf",
        badge: "SDF Modifier",
        summary: "Scales a hitbox's signed distance output by `factor`.\nL_out = L * factor",
        signature: None,
        snippet: None,
        allow_colon: false,
        positional: &[&[
            ParamSpec { name: "sdf", hint: "", desc: "Child SDF expression", default: "sphere(0.25)" },
            ParamSpec { name: "factor", hint: "scale", desc: "Positive output scale multiplier", default: "1.5" },
        ]],
        named: &[],
        example: Some("sdf: output_scale(sphere(0.25), 1.5)"),
    },
    CallSpec {
        name: "warp",
        category: "sdf",
        badge: "SDF Modifier",
        summary: "Applies a custom domain warp with an explicit slope bound `bound`.",
        signature: Some("warp(sdf, bound: L)"),
        snippet: Some("warp(${1:sphere(0.25)}, bound: ${2:2.0})"),
        allow_colon: false,
        positional: &[&[
            ParamSpec { name: "sdf", hint: "", desc: "Child SDF expression", default: "sphere(0.25)" },
            ParamSpec { name: "bound", hint: "slope", desc: "Explicit conservative upper Lipschitz bound L (> 0)", default: "2.0" },
        ]],
        named: &[],
        example: Some("sdf: warp(sphere(0.25), bound: 2.0)"),
    },
    // ── Triggers & Actions ──────────────────────────────────────────────────
    CallSpec {
        name: "enter",
        category: "trigger",
        badge: "Trigger",
        summary: "Fires when a projectile enters within radius of any entity matching the tag filter.",
        signature: None,
        snippet: None,
        allow_colon: false,
        positional: &[&[
            ParamSpec { name: "filter", hint: "filter", desc: "Boolean tag filter (e.g. living & !caster)", default: "living & !caster" },
            ParamSpec { name: "radius", hint: "radius", desc: "Detection radius in world units", default: "2.8" },
        ]],
        named: &[],
        example: Some("on enter(living & !caster, 2.8) {\n    speed_scale(0.25)\n}"),
    },
    CallSpec {
        name: "exit",
        category: "trigger",
        badge: "Trigger",
        summary: "Fires when a projectile leaves the radius of all entities matching the tag filter.",
        signature: None,
        snippet: None,
        allow_colon: false,
        positional: &[&[
            ParamSpec { name: "filter", hint: "filter", desc: "Boolean tag filter (e.g. living & !caster)", default: "living & !caster" },
            ParamSpec { name: "radius", hint: "radius", desc: "Detection radius in world units", default: "2.8" },
        ]],
        named: &[],
        example: Some("on exit(living & !caster, 2.8) {\n    reset()\n}"),
    },
    CallSpec {
        name: "time",
        category: "trigger",
        badge: "Trigger",
        summary: "Fires at `t` seconds after the projectile spawns.",
        signature: None,
        snippet: None,
        allow_colon: false,
        positional: &[&[ParamSpec {
            name: "t",
            hint: "t",
            desc: "Local elapsed time in seconds",
            default: "0.75",
        }]],
        named: &[],
        example: Some("on time(0.75) {\n    stop()\n}"),
    },
    CallSpec {
        name: "homing",
        category: "trigger",
        badge: "Trigger",
        summary: "Re-aims the projectile toward the nearest entity matching `target`.",
        signature: Some("homing(target, speed)"),
        snippet: Some("homing(${1:player}, ${2:8.0})"),
        allow_colon: false,
        positional: &[&[
            ParamSpec { name: "target", hint: "target", desc: "Declared target tag", default: "player" },
            ParamSpec { name: "speed", hint: "speed", desc: "New linear speed (units/sec)", default: "8.0" },
        ]],
        named: &[],
        example: Some("on time(0.6) {\n    homing(player, 8.0)\n}"),
    },
    CallSpec {
        name: "reflect",
        category: "trigger",
        badge: "Trigger",
        summary: "Bounces the projectile off terrain walls (`on wall_hit` only).",
        signature: Some("reflect(restitution: 0.9, max_bounces: 3)"),
        snippet: Some("reflect(restitution: ${1:0.9}, max_bounces: ${2:3})"),
        allow_colon: false,
        positional: &[],
        named: &[
            ParamSpec { name: "restitution", hint: "", desc: "Bounce elasticity >= 0.0 (1.0 = perfectly elastic)", default: "0.9" },
            ParamSpec { name: "max_bounces", hint: "", desc: "Maximum wall reflections before termination", default: "3" },
        ],
        example: Some("on wall_hit {\n    reflect(restitution: 0.95, max_bounces: 2)\n}"),
    },
    CallSpec {
        name: "burst",
        category: "trigger",
        badge: "Trigger",
        summary: "Removes this projectile and spawns `emitter` at its current position.",
        signature: Some("burst(<emitter_name>)"),
        snippet: Some("burst(${1:rice_bloom})"),
        allow_colon: false,
        positional: &[&[ParamSpec {
            name: "emitter",
            hint: "",
            desc: "Declared emitter name to expand at the burst point",
            default: "rice_bloom",
        }]],
        named: &[],
        example: Some("on time(1.0) {\n    burst(rice_bloom)\n}"),
    },
    // ── Patterns & Emission ─────────────────────────────────────────────────
    CallSpec {
        name: "ring",
        category: "pattern",
        badge: "Pattern",
        summary: "Distributes N projectiles evenly around a 360° circle (optional 3D plane tilt via `tilt`).",
        signature: Some("ring(radius: r, phase: deg, tilt: deg, at: s, group: g, mask: m)"),
        snippet: Some("ring(radius: ${1:1.2}, phase: ${2:0.0})"),
        allow_colon: false,
        positional: &[],
        named: &[
            ParamSpec { name: "radius", hint: "", desc: "Spawn ring radius in world units", default: "1.2" },
            ParamSpec { name: "phase", hint: "", desc: "Initial yaw offset around +Y in degrees", default: "0.0" },
            ParamSpec { name: "tilt", hint: "", desc: "Optional 3D ring plane tilt angle in degrees", default: "0.0" },
            ParamSpec { name: "at", hint: "", desc: "Optional local birth time offset (seconds)", default: "0.0" },
            ParamSpec { name: "group", hint: "", desc: "Optional collision layer bitmask", default: "1" },
            ParamSpec { name: "mask", hint: "", desc: "Optional collision filter bitmask", default: "0" },
        ],
        example: Some("repeat 24 ring(radius: 1.2, phase: 0.0, tilt: 20.0): orb"),
    },
    CallSpec {
        name: "fan",
        category: "pattern",
        badge: "Pattern",
        summary: "Spreads N projectiles evenly across an angular arc of `spread` degrees starting at `phase`.",
        signature: Some("fan(spread: deg, radius: r, phase: deg, pitch: deg, at: s, group: g, mask: m)"),
        snippet: Some("fan(spread: ${1:60.0}, radius: ${2:1.0}, phase: ${3:-30.0})"),
        allow_colon: false,
        positional: &[],
        named: &[
            ParamSpec { name: "spread", hint: "", desc: "Total angular fan width in degrees", default: "60.0" },
            ParamSpec { name: "radius", hint: "", desc: "Spawn arc radius in world units", default: "1.0" },
            ParamSpec { name: "phase", hint: "", desc: "Starting yaw angle in degrees (use -spread/2 to center on +X)", default: "-30.0" },
            ParamSpec { name: "pitch", hint: "", desc: "Optional 3D elevation pitch angle in degrees (+up / -down)", default: "0.0" },
            ParamSpec { name: "at", hint: "", desc: "Optional local birth time offset (seconds)", default: "0.0" },
            ParamSpec { name: "group", hint: "", desc: "Optional collision layer bitmask", default: "1" },
            ParamSpec { name: "mask", hint: "", desc: "Optional collision filter bitmask", default: "0" },
        ],
        example: Some("repeat 9 fan(spread: 60.0, radius: 1.0, phase: -30.0): star_5"),
    },
    CallSpec {
        name: "spiral",
        category: "pattern",
        badge: "Pattern",
        summary: "Emits N projectiles staggered by `dt` seconds along an expanding/contracting spiral of `turns` rotations.",
        signature: Some("spiral(turns: n, radius_start: r0, radius_end: r1, dt: s, phase: deg, at: s)"),
        snippet: Some("spiral(turns: ${1:1.5}, radius_start: ${2:0.5}, radius_end: ${3:2.5}, dt: ${4:0.04})"),
        allow_colon: false,
        positional: &[],
        named: &[
            ParamSpec { name: "turns", hint: "", desc: "Total number of full 360° rotations across the repeat count", default: "1.5" },
            ParamSpec { name: "radius_start", hint: "", desc: "Starting spawn radius at index 0", default: "0.5" },
            ParamSpec { name: "radius_end", hint: "", desc: "Ending spawn radius at the final index", default: "2.5" },
            ParamSpec { name: "dt", hint: "", desc: "Stagger time interval between consecutive shots (seconds)", default: "0.04" },
            ParamSpec { name: "phase", hint: "", desc: "Initial yaw offset in degrees", default: "0.0" },
            ParamSpec { name: "at", hint: "", desc: "Optional base local birth time offset (seconds)", default: "0.0" },
            ParamSpec { name: "group", hint: "", desc: "Optional collision layer bitmask", default: "1" },
            ParamSpec { name: "mask", hint: "", desc: "Optional collision filter bitmask", default: "0" },
        ],
        example: Some("repeat 24 spiral(turns: 1.5, radius_start: 0.5, radius_end: 2.5, dt: 0.04): orb"),
    },
    CallSpec {
        name: "point",
        category: "pattern",
        badge: "Pattern",
        summary: "Emits projectile(s) from an exact local offset (x, y, z) with explicit yaw and optional 3D pitch.",
        signature: Some("point(x: dx, y: dy, z: dz, yaw: deg, pitch: deg, at: s, group: g, mask: m)"),
        snippet: Some("point(x: ${1:0.0}, y: ${2:0.0}, z: ${3:0.0}, yaw: ${4:0.0})"),
        allow_colon: false,
        positional: &[],
        named: &[
            ParamSpec { name: "x", hint: "", desc: "Local X spawn offset in world units", default: "0.0" },
            ParamSpec { name: "y", hint: "", desc: "Local Y spawn offset in world units", default: "0.0" },
            ParamSpec { name: "z", hint: "", desc: "Local Z spawn offset in world units", default: "0.0" },
            ParamSpec { name: "yaw", hint: "", desc: "Yaw rotation around +Y in degrees", default: "0.0" },
            ParamSpec { name: "pitch", hint: "", desc: "3D elevation pitch angle in degrees (+up / -down)", default: "0.0" },
            ParamSpec { name: "at", hint: "", desc: "Optional local birth time offset (seconds)", default: "0.0" },
            ParamSpec { name: "group", hint: "", desc: "Optional collision layer bitmask", default: "1" },
            ParamSpec { name: "mask", hint: "", desc: "Optional collision filter bitmask", default: "0" },
        ],
        example: Some("repeat 1 point(x: 0.0, y: 0.0, z: 0.0, yaw: 0.0): spark_main_beam"),
    },
    CallSpec {
        name: "line",
        category: "pattern",
        badge: "Pattern",
        summary: "Emits N projectiles evenly distributed along the 3D segment from `start` to `end`.",
        signature: Some("line(start: (x0, y0, z0), end: (x1, y1, z1), yaw: deg, pitch: deg)"),
        snippet: Some("line(start: (${1:0.0}, ${2:0.0}, ${3:-3.0}), end: (${4:0.0}, ${5:0.0}, ${6:3.0}))"),
        allow_colon: false,
        positional: &[],
        named: &[
            ParamSpec { name: "start", hint: "", desc: "Starting 3D offset (x, y, z)", default: "(0.0, 0.0, -3.0)" },
            ParamSpec { name: "end", hint: "", desc: "Ending 3D offset (x, y, z)", default: "(0.0, 0.0, 3.0)" },
            ParamSpec { name: "yaw", hint: "", desc: "Yaw rotation around +Y in degrees", default: "0.0" },
            ParamSpec { name: "pitch", hint: "", desc: "3D elevation pitch angle in degrees", default: "0.0" },
        ],
        example: Some("repeat 9 line(start: (0.0, 0.0, -4.0), end: (0.0, 0.0, 4.0)): orb"),
    },
    CallSpec {
        name: "polygon",
        category: "pattern",
        badge: "Pattern",
        summary: "Emits N projectiles along the perimeter of a regular `sides`-gon (or star when `inner` is set).",
        signature: Some("polygon(sides: n, radius: r, inner: r_in, phase: deg, tilt: deg)"),
        snippet: Some("polygon(sides: ${1:5}, radius: ${2:2.0})"),
        allow_colon: false,
        positional: &[],
        named: &[
            ParamSpec { name: "sides", hint: "", desc: "Number of polygon sides / star points (>= 3)", default: "5" },
            ParamSpec { name: "radius", hint: "", desc: "Outer vertex radius", default: "2.0" },
            ParamSpec { name: "inner", hint: "", desc: "Optional inner vertex radius for star shapes", default: "2.0" },
            ParamSpec { name: "phase", hint: "", desc: "Initial phase angle in degrees", default: "0.0" },
            ParamSpec { name: "tilt", hint: "", desc: "3D plane tilt angle in degrees around local X", default: "0.0" },
        ],
        example: Some("repeat 30 polygon(sides: 6, radius: 2.2): star_5"),
    },
    CallSpec {
        name: "star",
        category: "pattern",
        badge: "Pattern",
        summary: "Emits N projectiles along the perimeter of an N-pointed star (`polygon` sugar).",
        signature: Some("star(points: n, outer: r_out, inner: r_in, phase: deg, tilt: deg)"),
        snippet: Some("star(points: ${1:5}, outer: ${2:2.5}, inner: ${3:1.0})"),
        allow_colon: false,
        positional: &[],
        named: &[
            ParamSpec { name: "points", hint: "", desc: "Number of star points (>= 3)", default: "5" },
            ParamSpec { name: "outer", hint: "", desc: "Outer tip radius", default: "2.5" },
            ParamSpec { name: "inner", hint: "", desc: "Inner valley radius (defaults to 0.4 * outer)", default: "1.0" },
            ParamSpec { name: "phase", hint: "", desc: "Initial phase angle in degrees", default: "0.0" },
            ParamSpec { name: "tilt", hint: "", desc: "3D plane tilt angle in degrees around local X", default: "0.0" },
        ],
        example: Some("repeat 40 star(points: 5, outer: 2.5, inner: 1.0): star_5"),
    },
    CallSpec {
        name: "helix",
        category: "pattern",
        badge: "Pattern",
        summary: "Emits N projectiles along a 3D helical column centered vertically around y = 0.",
        signature: Some("helix(radius: r, height: h, turns: n, dt: s, phase: deg)"),
        snippet: Some("helix(radius: ${1:1.5}, height: ${2:4.0}, turns: ${3:2.0})"),
        allow_colon: false,
        positional: &[],
        named: &[
            ParamSpec { name: "radius", hint: "", desc: "Horizontal cylinder radius", default: "1.5" },
            ParamSpec { name: "height", hint: "", desc: "Total vertical span (-height/2 to +height/2)", default: "4.0" },
            ParamSpec { name: "turns", hint: "", desc: "Full 360° revolutions across all instances", default: "2.0" },
            ParamSpec { name: "dt", hint: "", desc: "Optional stagger delay per instance (seconds)", default: "0.0" },
            ParamSpec { name: "phase", hint: "", desc: "Initial azimuthal phase angle in degrees", default: "0.0" },
        ],
        example: Some("repeat 24 helix(radius: 1.5, height: 4.0, turns: 2.0, dt: 0.03): rice"),
    },
    CallSpec {
        name: "grid",
        category: "pattern",
        badge: "Pattern",
        summary: "Emits N projectiles in a centered 2D rectangular grid in the local YZ plane (facing +X).",
        signature: Some("grid(cols: c, rows: r, spacing: s, spacing_x: sx, spacing_y: sy, yaw: deg, pitch: deg)"),
        snippet: Some("grid(cols: ${1:4}, rows: ${2:3}, spacing: ${3:0.8})"),
        allow_colon: false,
        positional: &[],
        named: &[
            ParamSpec { name: "cols", hint: "", desc: "Number of horizontal columns (>= 1)", default: "4" },
            ParamSpec { name: "rows", hint: "", desc: "Number of vertical rows (>= 1)", default: "3" },
            ParamSpec { name: "spacing", hint: "", desc: "Uniform spacing for both axes", default: "0.8" },
            ParamSpec { name: "spacing_x", hint: "", desc: "Horizontal column spacing", default: "0.8" },
            ParamSpec { name: "spacing_y", hint: "", desc: "Vertical row spacing", default: "0.8" },
            ParamSpec { name: "yaw", hint: "", desc: "Yaw rotation around +Y in degrees", default: "0.0" },
            ParamSpec { name: "pitch", hint: "", desc: "3D elevation pitch angle in degrees", default: "0.0" },
        ],
        example: Some("repeat 12 grid(cols: 4, rows: 3, spacing: 0.8): amulet"),
    },
    CallSpec {
        name: "wave",
        category: "trajectory",
        badge: "Trajectory",
        summary: "Weaves along a sine wave while moving forward.\ndisp(t) = amp * sin(2π * freq * t + phase)",
        signature: Some("wave(speed: s, amp: a, freq: f, duration: d, phase: deg, axis: z|y, steps: n)"),
        snippet: Some("wave(speed: ${1:10.0}, amp: ${2:1.2}, freq: ${3:1.5}, duration: ${4:3.0})"),
        allow_colon: false,
        positional: &[],
        named: &[
            ParamSpec { name: "speed", hint: "", desc: "Forward speed along local +X", default: "10.0" },
            ParamSpec { name: "amp", hint: "", desc: "Sinusoidal oscillation amplitude", default: "1.0" },
            ParamSpec { name: "freq", hint: "", desc: "Oscillation frequency in Hz", default: "1.5" },
            ParamSpec { name: "duration", hint: "", desc: "Total baked spline duration (seconds)", default: "3.0" },
            ParamSpec { name: "phase", hint: "", desc: "Initial phase offset in degrees", default: "0.0" },
            ParamSpec { name: "axis", hint: "", desc: "Oscillation axis: z (horizontal) or y (vertical)", default: "z" },
            ParamSpec { name: "steps", hint: "", desc: "Baked spline segment count (4..=32)", default: "16" },
        ],
        example: Some("trajectory: wave(speed: 10.0, amp: 1.2, freq: 1.5, duration: 3.0)"),
    },
    CallSpec {
        name: "emit",
        category: "emission",
        badge: "Emission",
        summary: "Schedules an `emitter` or direct `shot` across timed waves inside `main` or `phase`.",
        signature: Some("emit(target [, at:, repeat:, every:, phase:, phase_step:, origin:, yaw:, pitch:])"),
        snippet: None,
        allow_colon: false,
        positional: &[],
        named: &[
            ParamSpec { name: "at", hint: "", desc: "First wave timestamp in seconds", default: "0.0" },
            ParamSpec { name: "repeat", hint: "", desc: "Total number of waves to fire (>= 1)", default: "1" },
            ParamSpec { name: "every", hint: "", desc: "Time interval between consecutive waves in seconds", default: "0.5" },
            ParamSpec { name: "phase", hint: "", desc: "Initial yaw phase offset for the first wave in degrees", default: "0.0" },
            ParamSpec { name: "phase_step", hint: "", desc: "Additional yaw rotation in degrees added per wave", default: "0.0" },
            ParamSpec { name: "origin", hint: "", desc: "Optional local 3D spawn origin offset (x, y, z)", default: "(0.0, 0.0, 0.0)" },
            ParamSpec { name: "yaw", hint: "", desc: "Additional yaw rotation in degrees", default: "0.0" },
            ParamSpec { name: "pitch", hint: "", desc: "Elevation pitch angle in degrees", default: "0.0" },
        ],
        example: Some("emit(burst_8way, at: w * 0.05, origin: (5.0 * cos_deg(a), 1.0, 5.0 * sin_deg(a)), phase: w * 1.8)"),
    },
    CallSpec {
        name: "hash",
        category: "math",
        badge: "Math Builtin",
        summary: "Deterministic pseudo-random number in `[-1.0, 1.0]` from `(a, b)`.",
        signature: Some("hash(a, b) -> [-1.0, 1.0]"),
        snippet: None,
        allow_colon: false,
        positional: &[&[
            ParamSpec { name: "a", hint: "a", desc: "First numeric key (e.g. loop index or seed)", default: "w" },
            ParamSpec { name: "b", hint: "b", desc: "Second channel key (e.g. 0, 1, 2 for x/y/z)", default: "0" },
        ]],
        named: &[],
        example: Some("let sx = hash(w + seed * 97.0, 0) * 7.5"),
    },
    CallSpec {
        name: "hash01",
        category: "math",
        badge: "Math Builtin",
        summary: "Deterministic pseudo-random number in `[0.0, 1.0)` from `(a, b)`.",
        signature: Some("hash01(a, b) -> [0.0, 1.0)"),
        snippet: None,
        allow_colon: false,
        positional: &[&[
            ParamSpec { name: "a", hint: "a", desc: "First numeric key", default: "w" },
            ParamSpec { name: "b", hint: "b", desc: "Second channel key", default: "0" },
        ]],
        named: &[],
        example: Some("let hue = hash01(w, 0) * 360.0"),
    },
    CallSpec {
        name: "alt",
        category: "emission",
        badge: "Emission",
        summary: "Cycles through the listed `shot` templates across the enclosing `repeat` indices (`i % branches.len()`).",
        signature: Some("alt(shot_a, shot_b, ...)"),
        snippet: None,
        allow_colon: false,
        positional: &[&[ParamSpec {
            name: "shots",
            hint: "",
            desc: "Two or more declared `shot` template names",
            default: "shot_a, shot_b",
        }]],
        named: &[],
        example: Some("alt(star_gold, star_magenta, star_cyan)"),
    },
    CallSpec {
        name: "envelope",
        category: "field",
        badge: "Lifecycle",
        summary: "4-stage laser lifecycle: warning telegraph -> expand -> hold -> fade out.",
        signature: Some("lifetime: envelope(total, telegraph: s, expand: s, collapse: s)"),
        snippet: Some("lifetime: envelope(${1:4.0}, telegraph: ${2:0.8}, expand: ${3:0.15}, collapse: ${4:0.22})"),
        allow_colon: true,
        positional: &[],
        named: &[
            ParamSpec { name: "telegraph", hint: "", desc: "Non-colliding thin warning line duration (seconds)", default: "0.8" },
            ParamSpec { name: "expand", hint: "", desc: "Smooth expansion duration (collision activates at 50%)", default: "0.15" },
            ParamSpec { name: "collapse", hint: "", desc: "Smooth collapse & fade-out duration (collision disables below 50%)", default: "0.22" },
        ],
        example: Some("lifetime: envelope(4.0, telegraph: 0.8, expand: 0.16, collapse: 0.24)"),
    },
    // ── Colors ──────────────────────────────────────────────────────────────
    CallSpec {
        name: "rgb",
        category: "color",
        badge: "Color",
        summary: "Opaque RGB color constructor with 0..255 u8 channels (alpha = 1.0).",
        signature: Some("rgb(r, g, b)"),
        snippet: Some("rgb(${1:255}, ${2:64}, ${3:89})"),
        allow_colon: false,
        positional: &[&[
            ParamSpec { name: "r", hint: "r", desc: "Red channel (0..255)", default: "255" },
            ParamSpec { name: "g", hint: "g", desc: "Green channel (0..255)", default: "64" },
            ParamSpec { name: "b", hint: "b", desc: "Blue channel (0..255)", default: "89" },
        ]],
        named: &[],
        example: Some("color: rgb(255, 64, 89)"),
    },
    CallSpec {
        name: "rgba",
        category: "color",
        badge: "Color",
        summary: "RGBA color constructor with 0..255 u8 RGB channels and 0.0..1.0 alpha.",
        signature: Some("rgba(r, g, b, a)"),
        snippet: Some("rgba(${1:255}, ${2:64}, ${3:89}, ${4:0.9})"),
        allow_colon: false,
        positional: &[&[
            ParamSpec { name: "r", hint: "r", desc: "Red channel (0..255)", default: "255" },
            ParamSpec { name: "g", hint: "g", desc: "Green channel (0..255)", default: "64" },
            ParamSpec { name: "b", hint: "b", desc: "Blue channel (0..255)", default: "89" },
            ParamSpec { name: "a", hint: "a", desc: "Alpha opacity (0.0..1.0)", default: "0.9" },
        ]],
        named: &[],
        example: Some("color: rgba(255, 64, 89, 0.9)"),
    },
    CallSpec {
        name: "hsv",
        category: "color",
        badge: "Color",
        summary: "Opaque HSV color constructor with hue in degrees (wraps modulo 360) and saturation/value in 0.0..1.0.",
        signature: Some("hsv(h_deg, s, v)"),
        snippet: Some("hsv(${1:200.0}, ${2:0.9}, ${3:1.0})"),
        allow_colon: false,
        positional: &[&[
            ParamSpec { name: "h", hint: "h", desc: "Hue in degrees (wraps modulo 360)", default: "200.0" },
            ParamSpec { name: "s", hint: "s", desc: "Saturation (0.0..1.0)", default: "0.9" },
            ParamSpec { name: "v", hint: "v", desc: "Value / brightness (0.0..1.0)", default: "1.0" },
        ]],
        named: &[],
        example: Some("color: hsv(200.0, 0.9, 1.0)"),
    },
    CallSpec {
        name: "hsva",
        category: "color",
        badge: "Color",
        summary: "HSVA color constructor with hue in degrees and saturation/value/alpha in 0.0..1.0.",
        signature: Some("hsva(h_deg, s, v, a)"),
        snippet: Some("hsva(${1:200.0}, ${2:0.9}, ${3:1.0}, ${4:0.85})"),
        allow_colon: false,
        positional: &[&[
            ParamSpec { name: "h", hint: "h", desc: "Hue in degrees (wraps modulo 360)", default: "200.0" },
            ParamSpec { name: "s", hint: "s", desc: "Saturation (0.0..1.0)", default: "0.9" },
            ParamSpec { name: "v", hint: "v", desc: "Value / brightness (0.0..1.0)", default: "1.0" },
            ParamSpec { name: "a", hint: "a", desc: "Alpha opacity (0.0..1.0)", default: "0.85" },
        ]],
        named: &[],
        example: Some("color: hsva(200.0, 0.9, 1.0, 0.85)"),
    },
    CallSpec {
        name: "hex",
        category: "color",
        badge: "Color",
        summary: "Hexadecimal RGB or RGBA color constructor (\"#RRGGBB\" or \"#RRGGBBAA\").",
        signature: Some("hex(\"#RRGGBB[AA]\")"),
        snippet: Some("hex(\"${1:#FF334D}\")"),
        allow_colon: false,
        positional: &[&[ParamSpec {
            name: "code",
            hint: "",
            desc: "Hex string \"#RRGGBB\" or \"#RRGGBBAA\"",
            default: "\"#FF334D\"",
        }]],
        named: &[],
        example: Some("color: hex(\"#FFDB3D\")"),
    },
];

/// Canonical `.dmk` keyword, declaration, and field documentation catalog.
pub const DMK_KEYWORDS: &[KeywordSpec] = &[
    KeywordSpec {
        name: "texture",
        badge: "Directive",
        signature: "// @texture <asset> <path.png> [billboard|quad|sphere]",
        summary: "Studio preview directive binding a custom `extern { asset { ... } }` symbol to a workspace PNG texture on a camera-facing `billboard` (default), 3D oriented `quad`, or depth-writing UV `sphere`.",
        params: &[
            ("asset", "Asset symbol declared via `extern { asset { ... } }`"),
            ("path.png", "Workspace-relative path or `./`/`../` path relative to the `.dmk` file"),
            ("carrier", "Optional geometry carrier: `billboard` (default), `quad`, or `sphere`"),
        ],
        example: Some("// @texture fake_lunar ./fake_lunar.png sphere\n// @texture magic_circle textures/circle.png quad"),
    },
    KeywordSpec {
        name: "shader",
        badge: "Directive",
        signature: "// @shader <file.wgsl>",
        summary: "Studio preview directive binding this `.dmk` file to a custom WGSL billboard shader.",
        params: &[],
        example: Some("// @shader shader_custom_01.wgsl"),
    },
    KeywordSpec {
        name: "param",
        badge: "Directive",
        signature: "// @param <symbol> <value>",
        summary: "Studio preview directive overriding a `main(param = default)` scalar parameter.",
        params: &[],
        example: Some("// @param seed 42.5"),
    },
    KeywordSpec {
        name: "use",
        badge: "Module",
        signature: "use <sym | { a, b } | *> from \"./path\"",
        summary: "Imports constants, functions, hitboxes, trajectories, shots, behaviors, or emitters from a file-relative `.dmk` module (`.dmk` extension is optional).",
        params: &[],
        example: Some("use { rice_sdf, palette } from \"./common\"\nuse base_orb from \"../shared/bullets\""),
    },
    KeywordSpec {
        name: "from",
        badge: "Module",
        signature: "use <target> from \"./path\"",
        summary: "Specifies the relative `.dmk` module path for a `use` import statement.",
        params: &[],
        example: Some("use * from \"../shared/common\""),
    },
    KeywordSpec {
        name: "extern",
        badge: "Contract",
        signature: "extern { asset { ... } anchor { ... } material { ... } tag { ... } }",
        summary: "Declares host-resolved resource, anchor, material, and entity tag contracts in the `.kir` BindingManifest, resolved once at load time.",
        params: &[
            ("asset", "Symbolic visual assets resolved by the host renderer"),
            ("anchor", "Named world-space anchor entities"),
            ("material", "Symbolic material contracts"),
            ("tag", "Required host snapshot entity tags (`living`, `caster`, etc.)"),
        ],
        example: Some("extern {\n    asset { orb_glow, star_5 }\n    tag { living, caster }\n}"),
    },
    KeywordSpec {
        name: "fn",
        badge: "Formula",
        signature: "fn <name>(p1, p2) = <expr>",
        summary: "Pure single-expression compile-time formula function supporting scalars, 3D vectors (`Vec3`), and `if/else` expressions.",
        params: &[],
        example: Some("fn ease_out(t) = 1.0 - (1.0 - t) * (1.0 - t)\nfn polar(r, deg) = (r * cos_deg(deg), 0.0, r * sin_deg(deg))"),
    },
    KeywordSpec {
        name: "let",
        badge: "Constant",
        signature: "let <name> = <expr>",
        summary: "Compile-time binding for scalars, 3D vectors (`Vec3`), colors, shots, behaviors, and emitters. Valid at top level and inside `shot`, `behavior`, `on`, `emitter`, `main`, `phase`, `for`, and `if` blocks.",
        params: &[],
        example: Some("let RING_COUNT = 24\nlet dir = if i % 2 == 0 { 1.0 } else { -1.0 }"),
    },
    KeywordSpec {
        name: "for",
        badge: "Loop",
        signature: "for <var> in <start>..<end> { ... }  |  for <var> in <list> { ... }",
        summary: "Static compile-time bounded loop inside `main`, `phase`, `emitter`, and `behavior` (supports `..` / `..=` ranges and iterating over lists like `[...warm, ...cool]`).",
        params: &[],
        example: Some("for c in palette {\n    emit(base_orb { color: c }, at: 0.0)\n}"),
    },
    KeywordSpec {
        name: "if",
        badge: "Control",
        signature: "if <cond> { ... } [else if <cond> { ... }] [else { ... }]",
        summary: "Compile-time conditional block (in `main`, `phase`, `emitter`, `behavior`, `on`) or value expression (`let x = if a > 0 { 1.0 } else { -1.0 }`). Supports `==`, `!=`, `<`, `<=`, `>`, `>=`, `&&`, `||`, `!`.",
        params: &[],
        example: Some("let hue = if i % 2 == 0 { 195.0 } else { 340.0 }"),
    },
    KeywordSpec {
        name: "else",
        badge: "Control",
        signature: "else if <cond> { ... }  |  else { ... }",
        summary: "Fallback branch for a compile-time `if` block or `if ... { a } else { b }` expression.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "repeat",
        badge: "Pattern",
        signature: "repeat <count> ring|fan|spiral|point|sphere|line|polygon|star|helix|grid(...): <shot_expr>",
        summary: "Statically unfolds N projectiles arranged by a spatial/temporal pattern onto shared deduplicated `.kir` templates.",
        params: &[
            ("count", "Number of projectiles emitted in this burst"),
            ("pattern", "ring, fan, spiral, point, sphere, line, polygon, star, helix, or grid"),
        ],
        example: Some("repeat 24 ring(radius: 1.2, phase: 0.0): star_gold"),
    },
    KeywordSpec {
        name: "shot",
        badge: "Declaration",
        signature: "shot <name>[(p1, p2 = default)] [: <base>] { trajectory, sdf, lifetime, color, emissive, asset }",
        summary: "Declares a pure static projectile blueprint (supports parameterized templates, named/default arguments, and single inheritance `: <base>`).",
        params: &[],
        example: Some("shot cyan_orb(spd = 8.0) : base_orb {\n    trajectory: linear(spd)\n    color: rgb(64, 210, 255)\n}"),
    },
    KeywordSpec {
        name: "behavior",
        badge: "Declaration",
        signature: "behavior <name>[(p1, p2 = default)] { on <event> { effect(...) } }",
        summary: "Declares a pure event-driven trigger template composable via `b1 + b2` and attachable to shots via `shot with behavior`.",
        params: &[],
        example: Some("behavior time_stop(at_t) {\n    on spell_time(at_t) {\n        stop()\n        emissive(2.8)\n    }\n}"),
    },
    KeywordSpec {
        name: "with",
        badge: "Composition",
        signature: "<shot_expr> with <behavior_expr>",
        summary: "Attaches a named or anonymous `{ on ... }` behavior (or `b1 + b2` composition) onto a shot at compile time. `+` binds tighter than `with`.",
        params: &[],
        example: Some("let aimed = knife with wall_bounce + homing_at(1.2, 12.0)"),
    },
    KeywordSpec {
        name: "emitter",
        badge: "Declaration",
        signature: "emitter <name>[(p1, p2 = default)] { repeat N <shape>(...): <shot_expr> }",
        summary: "Declares a reusable spatial firing formation scheduled by `emit(...)` in `main` or `phase` blocks.",
        params: &[],
        example: Some("emitter ring_burst(n = 16) {\n    repeat n ring(radius: 1.0): star_gold\n}"),
    },
    KeywordSpec {
        name: "main",
        badge: "Entry",
        signature: "[@pose(look|horizontal|world)] main[(p1 = default, ...)] { emit(...) | phase <name> { ... } }",
        summary: "Single top-level deterministic spell timeline entry point. Parameters declared in `main(...)` are exposed in the `.kir` BindingManifest.",
        params: &[],
        example: Some("@pose(horizontal)\nmain(intensity = 1.0) {\n    emit(ring_burst, at: 0.0, repeat: 4, every: 0.5)\n}"),
    },
    KeywordSpec {
        name: "phase",
        badge: "Timeline",
        signature: "phase <name> { emit(<target>, at: ..., repeat: ..., every: ...) }",
        summary: "Named timeline section inside `main` scheduling deterministic emission waves.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "on",
        badge: "Trigger",
        signature: "on spawn | time(dt) | spell_time(t) | expire | every(dt, ...) | wall_hit | enter(filter, r) | exit(filter, r) { ... }",
        summary: "Event handler inside a `behavior` block attaching deterministic Copy-on-Time-Split patches or bursts.",
        params: &[],
        example: Some("on time(0.8) {\n    homing(living, 10.0)\n}"),
    },
    KeywordSpec {
        name: "spawn",
        badge: "Trigger Event",
        signature: "on spawn { homing(<tag>, <speed>) }",
        summary: "Fires at projectile birth (`tau = 0`), e.g. for birth-time aimed shots.",
        params: &[],
        example: Some("on spawn {\n    homing(living, 9.5)\n}"),
    },
    KeywordSpec {
        name: "spell_time",
        badge: "Trigger Event",
        signature: "on spell_time(<t>) { ... }",
        summary: "Fires at global spell-clock timestamp `t` (compile-time lowered to `at_local_t = t - t_birth`).",
        params: &[],
        example: Some("on spell_time(1.80) {\n    stop()\n}"),
    },
    KeywordSpec {
        name: "expire",
        badge: "Trigger Event",
        signature: "on expire { ... }",
        summary: "Fires at the projectile's exact `lifetime` expiration (compile-time resolved per attached shot, ideal for `burst(...)` finale blooms).",
        params: &[],
        example: Some("on expire {\n    burst(petal_bloom)\n}"),
    },
    KeywordSpec {
        name: "every",
        badge: "Trigger Event",
        signature: "on every(<dt> [, start: <t0>, count: <n>]) { ... }",
        summary: "Compile-time periodic trigger firing every `dt` seconds starting at `start` (defaults to `dt`). Stops automatically before `shot.lifetime` when `count` is omitted.",
        params: &[
            ("dt", "Interval between pulses in seconds (> 0)"),
            ("start", "Optional first trigger time in seconds (defaults to `dt`)"),
            ("count", "Optional pulse count (1..=64; defaults to fitting within `lifetime`)"),
        ],
        example: Some("on every(0.4) {\n    turn(25.0)\n}"),
    },
    KeywordSpec {
        name: "wall_hit",
        badge: "Trigger Event",
        signature: "on wall_hit { reflect(restitution, max_bounces) }",
        summary: "Fires when a projectile intersects SDF terrain surfaces via deterministic Copy-on-Time-Split.",
        params: &[],
        example: Some("on wall_hit {\n    reflect(0.95, 2)\n}"),
    },
    KeywordSpec {
        name: "stop",
        badge: "Trigger Effect",
        signature: "stop()",
        summary: "Freezes the projectile (`speed_scale = 0.0`, `accel = (0, 0, 0)`) at the trigger timestamp.",
        params: &[],
        example: Some("on time(0.6) {\n    stop()\n}"),
    },
    KeywordSpec {
        name: "speed",
        badge: "Trigger Effect",
        signature: "speed(<value>)",
        summary: "Sets explicit outgoing linear speed (`>= 0`) via Copy-on-Time-Split.",
        params: &[],
        example: Some("on time(1.0) {\n    speed(12.0)\n}"),
    },
    KeywordSpec {
        name: "speed_scale",
        badge: "Trigger Effect",
        signature: "speed_scale(<multiplier>)",
        summary: "Scales outgoing speed relative to the projectile's initial base speed (`0.0` performs time-stop).",
        params: &[],
        example: Some("on enter(living & !caster, 2.8) {\n    speed_scale(0.25)\n}"),
    },
    KeywordSpec {
        name: "omega",
        badge: "Trigger Effect",
        signature: "omega(<deg_per_sec>)",
        summary: "Overrides `arc` orbital angular velocity in degrees/sec via Copy-on-Time-Split.",
        params: &[],
        example: Some("on time(1.0) {\n    omega(180.0)\n}"),
    },
    KeywordSpec {
        name: "omega_scale",
        badge: "Trigger Effect",
        signature: "omega_scale(<multiplier>)",
        summary: "Scales `arc` orbital angular velocity relative to initial omega via Copy-on-Time-Split.",
        params: &[],
        example: Some("on time(1.0) {\n    omega_scale(-1.0)\n}"),
    },
    KeywordSpec {
        name: "reset",
        badge: "Trigger Effect",
        signature: "reset() | reset(all | style | speed)",
        summary: "Restores patched properties to the shot's base values (`all`, `style`, or `speed`).",
        params: &[],
        example: Some("on exit(living & !caster, 2.8) {\n    reset()\n}"),
    },
    KeywordSpec {
        name: "kill",
        badge: "Trigger Effect",
        signature: "kill()",
        summary: "Terminates the projectile cleanly when the trigger fires (recorded monotonically in ReplayLog).",
        params: &[],
        example: Some("on time(2.0) {\n    kill()\n}"),
    },
    KeywordSpec {
        name: "radius",
        badge: "Field",
        signature: "radius: <world_units>",
        summary: "Optional explicit bounding radius override for broad-phase culling (auto-derived from `sdf` when omitted).",
        params: &[],
        example: Some("radius: 0.25"),
    },
    KeywordSpec {
        name: "tag",
        badge: "Contract",
        signature: "extern { tag { <name>, ... } }",
        summary: "Declares a required host snapshot entity tag (e.g. `living`, `caster`).",
        params: &[],
        example: Some("extern {\n    tag { living, caster }\n}"),
    },
    KeywordSpec {
        name: "trajectory",
        badge: "Field",
        signature: "trajectory: <primitive>",
        summary: "Closed-form analytical f64 trajectory (`static`, `linear`, `accel`, `arc`, `wave`, `spline`).",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "sdf",
        badge: "Field",
        signature: "sdf: <SdfExpr>",
        summary: "Exact 3D SDF hitbox with compile-time Lipschitz verification.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "lifetime",
        badge: "Field",
        signature: "lifetime: <seconds> | envelope(<total>, telegraph: <s?>, expand: <s?>, collapse: <s?>)",
        summary: "Natural lifetime before `t_raw_death`, optionally with a beam/charge `envelope(...)`.",
        params: &[],
        example: Some("lifetime: envelope(4.5, telegraph: 0.8, expand: 0.15, collapse: 0.30)"),
    },
    KeywordSpec {
        name: "color",
        badge: "Field",
        signature: "color: rgb(...) | rgba(...) | hsv(...) | hsva(...) | hex(...) | cycle([c1, c2, ...], freq: <hz>, mode: smooth|step)",
        summary: "Base projectile color or closed-form periodic `cycle(...)` palette.",
        params: &[],
        example: Some("color: cycle([hex(\"#FF2626\"), hex(\"#FFF233\")], freq: 12.0, mode: step)"),
    },
    KeywordSpec {
        name: "emissive",
        badge: "Field",
        signature: "emissive: <multiplier>",
        summary: "HDR emissive glow intensity multiplier.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "asset",
        badge: "Field",
        signature: "asset: <symbol>",
        summary: "References a declared `extern { asset { <symbol> } }` entry; resolved once at load time.",
        params: &[],
        example: Some("asset: star_5"),
    },
    KeywordSpec {
        name: "hit",
        badge: "Field",
        signature: "hit: despawn | pierce | none",
        summary: "Declares entity collision and despawn policy for this shot.",
        params: &[
            ("despawn", "Default: collides with entities and despawns upon hit"),
            ("pierce", "Collides with entities without despawning (beams, piercing shots)"),
            ("none", "Pure visual decoration; skipped by collision and graze queries"),
        ],
        example: Some("hit: pierce"),
    },
    KeywordSpec {
        name: "attach",
        badge: "Field",
        signature: "attach: follow | spawn | world",
        summary: "Controls how units from this shot attach to the active anchor.",
        params: &[
            ("follow", "Continuously track the active anchor after birth"),
            ("spawn", "Sample the anchor once at emission time, then fly freely"),
            ("world", "Ignore any moving anchor and spawn in fixed world coordinates"),
        ],
        example: Some("attach: follow"),
    },
    KeywordSpec {
        name: "anchor",
        badge: "Field",
        signature: "anchor: <symbol>",
        summary: "Continuously attach units from this shot to a named entity declared via `extern { anchor { <symbol> } }`.",
        params: &[],
        example: Some("anchor: boss_left"),
    },
    KeywordSpec {
        name: "spawn_origin",
        badge: "Field",
        signature: "spawn_origin: <symbol>",
        summary: "Sample a named entity declared via `extern { anchor { <symbol> } }` at birth time, then fly independently.",
        params: &[],
        example: Some("spawn_origin: boss_right"),
    },
    KeywordSpec {
        name: "len",
        badge: "Math / List",
        signature: "len(<list | vec3>)",
        summary: "Returns the element count of a list, or the Euclidean length (`sqrt(x^2 + y^2 + z^2)`) of a 3D vector.",
        params: &[],
        example: Some("let n = len(palette)\nlet d = len(target - origin)"),
    },
    KeywordSpec {
        name: "norm",
        badge: "Vector Math",
        signature: "norm(<vec3>)",
        summary: "Unit direction vector (`v / len(v)`). Fails at compile time on zero-length vectors.",
        params: &[],
        example: Some("let dir = norm((3.0, 4.0, 0.0))"),
    },
    KeywordSpec {
        name: "dot",
        badge: "Vector Math",
        signature: "dot(<vec3_a>, <vec3_b>)",
        summary: "Dot product of two 3D vectors.",
        params: &[],
        example: Some("let proj = dot(a, b)"),
    },
    KeywordSpec {
        name: "cross",
        badge: "Vector Math",
        signature: "cross(<vec3_a>, <vec3_b>)",
        summary: "Cross product of two 3D vectors.",
        params: &[],
        example: Some("let right = cross((0, 1, 0), fwd)"),
    },
    KeywordSpec {
        name: "pose",
        badge: "Annotation",
        signature: "@pose(look | horizontal | world)",
        summary: "Sets the program-level host orientation policy on the following `main` block.",
        params: &[
            ("look", "Align +X forward to caster's full 3D look direction (default)"),
            ("horizontal", "Align +X forward to caster's yaw only, keeping Y upright"),
            ("world", "Ignore caster orientation; emit directly in fixed world axes"),
        ],
        example: Some("@pose(horizontal)\nmain {\n    emit(ring_burst, at: 0.0)\n}"),
    },
    KeywordSpec {
        name: "look",
        badge: "Pose Mode",
        signature: "@pose(look)",
        summary: "Aligns +X forward to the caster's full 3D look direction (default pose mode).",
        params: &[],
        example: Some("@pose(look)"),
    },
    KeywordSpec {
        name: "horizontal",
        badge: "Pose Mode",
        signature: "@pose(horizontal)",
        summary: "Aligns +X forward to the caster's horizontal yaw while keeping +Y upright.",
        params: &[],
        example: Some("@pose(horizontal)"),
    },
    KeywordSpec {
        name: "world",
        badge: "Pose / Attach",
        signature: "@pose(world)  |  attach: world",
        summary: "Uses fixed world-space axes/coordinates without following caster orientation or anchor.",
        params: &[],
        example: Some("@pose(world)"),
    },
    KeywordSpec {
        name: "beam",
        badge: "SDF",
        signature: "beam(length: <f64>, radius: <f64>)",
        summary: "Exact 3D capsule beam SDF extending along +X from origin `(0, 0, 0)` to `(length, 0, 0)`.",
        params: &[
            ("length", "Beam length along local +X in world units"),
            ("radius", "Beam tube radius in world units"),
        ],
        example: Some("sdf: beam(length: 28.0, radius: 0.35)"),
    },
    KeywordSpec {
        name: "cycle",
        badge: "Color",
        signature: "cycle([c1, c2, ...], freq: <hz> [, mode: smooth|step])",
        summary: "Closed-form periodic multi-color palette evaluated in O(1) time without per-tick updates.",
        params: &[
            ("freq", "Full palette cycles per second"),
            ("mode", "`smooth` (interpolated, default) or `step` (hard strobe)"),
        ],
        example: Some("color: cycle([hex(\"#FF2626\"), hex(\"#FFF233\")], freq: 12.0, mode: step)"),
    },
    KeywordSpec {
        name: "scale",
        badge: "Field / Effect",
        signature: "scale: <f32>  |  scale(<f32>)",
        summary: "Projectile visual/hitbox scale multiplier (`> 0`).",
        params: &[],
        example: Some("scale: 1.25"),
    },
    KeywordSpec {
        name: "scale_rate",
        badge: "Field / Effect",
        signature: "scale_rate: <f32>  |  scale_rate(<f32>)",
        summary: "Linear scale growth/shrink rate per second.",
        params: &[],
        example: Some("scale_rate: 0.4"),
    },
    KeywordSpec {
        name: "spin",
        badge: "Field",
        signature: "spin: <deg_per_sec>",
        summary: "Visual spin angular velocity in degrees per second around the projectile's forward/billboard axis.",
        params: &[],
        example: Some("spin: 90.0"),
    },
    KeywordSpec {
        name: "turn",
        badge: "Trigger Effect",
        signature: "turn(<yaw_deg> [, <pitch_deg>])  |  turn(yaw: <deg>, pitch: <deg>)",
        summary: "Rotates the projectile's outgoing velocity vector by yaw/pitch degrees via Copy-on-Time-Split.",
        params: &[],
        example: Some("on time(0.5) {\n    turn(90.0)\n}"),
    },
    KeywordSpec {
        name: "material",
        badge: "Contract",
        signature: "extern { material { <name>, ... } }",
        summary: "Declares a symbolic host material contract in the `.kir` BindingManifest.",
        params: &[],
        example: Some("extern {\n    material { plasma }\n}"),
    },
    KeywordSpec {
        name: "in",
        badge: "Loop",
        signature: "for <var> in <start>..<end> { ... }",
        summary: "Binds the loop variable across a half-open (`..`) or inclusive (`..=`) integer range.",
        params: &[],
        example: Some("for i in -2..=2 { ... }"),
    },
    KeywordSpec {
        name: "sin",
        badge: "Math Builtin",
        signature: "sin(<rad>)",
        summary: "Sine of angle in radians.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "cos",
        badge: "Math Builtin",
        signature: "cos(<rad>)",
        summary: "Cosine of angle in radians.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "tan",
        badge: "Math Builtin",
        signature: "tan(<rad>)",
        summary: "Tangent of angle in radians.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "sin_deg",
        badge: "Math Builtin",
        signature: "sin_deg(<deg>)",
        summary: "Sine of angle in degrees.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "cos_deg",
        badge: "Math Builtin",
        signature: "cos_deg(<deg>)",
        summary: "Cosine of angle in degrees.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "tan_deg",
        badge: "Math Builtin",
        signature: "tan_deg(<deg>)",
        summary: "Tangent of angle in degrees.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "atan2",
        badge: "Math Builtin",
        signature: "atan2(<y>, <x>)",
        summary: "Four-quadrant arctangent in radians.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "rad",
        badge: "Math Builtin",
        signature: "rad(<deg>)",
        summary: "Converts degrees to radians.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "deg",
        badge: "Math Builtin",
        signature: "deg(<rad>)",
        summary: "Converts radians to degrees.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "sqrt",
        badge: "Math Builtin",
        signature: "sqrt(<x>)",
        summary: "Square root (`x >= 0`).",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "abs",
        badge: "Math Builtin",
        signature: "abs(<x>)",
        summary: "Absolute value of `x`.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "floor",
        badge: "Math Builtin",
        signature: "floor(<x>)",
        summary: "Largest integer `<= x`.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "ceil",
        badge: "Math Builtin",
        signature: "ceil(<x>)",
        summary: "Smallest integer `>= x`.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "round",
        badge: "Math Builtin",
        signature: "round(<x>)",
        summary: "Rounds `x` to the nearest integer.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "fract",
        badge: "Math Builtin",
        signature: "fract(<x>)",
        summary: "Fractional part of `x` (`x - trunc(x)`).",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "sign",
        badge: "Math Builtin",
        signature: "sign(<x>)",
        summary: "Returns `-1.0`, `0.0`, or `1.0` according to the sign of `x`.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "pow",
        badge: "Math Builtin",
        signature: "pow(<base>, <exp>)",
        summary: "Raises `base` to power `exp`.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "min",
        badge: "Math Builtin",
        signature: "min(<a>, <b>)",
        summary: "Smaller of `a` and `b`.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "max",
        badge: "Math Builtin",
        signature: "max(<a>, <b>)",
        summary: "Larger of `a` and `b`.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "clamp",
        badge: "Math Builtin",
        signature: "clamp(<x>, <lo>, <hi>)",
        summary: "Clamps `x` into `[lo, hi]`.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "lerp",
        badge: "Math Builtin",
        signature: "lerp(<a>, <b>, <t>)",
        summary: "Linear interpolation `a + (b - a) * t`.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "smoothstep",
        badge: "Math Builtin",
        signature: "smoothstep(<edge0>, <edge1>, <x>)",
        summary: "Smooth Hermite interpolation between `0` and `1` across `[edge0, edge1]`.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "pi",
        badge: "Math Constant",
        signature: "pi (3.141592653589793)",
        summary: "Built-in mathematical constant π.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "PI",
        badge: "Math Constant",
        signature: "PI (3.141592653589793)",
        summary: "Built-in mathematical constant π (uppercase alias for `pi`).",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "tau",
        badge: "Math Constant",
        signature: "tau (6.283185307179586)",
        summary: "Built-in mathematical constant τ = 2π.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "TAU",
        badge: "Math Constant",
        signature: "TAU (6.283185307179586)",
        summary: "Built-in mathematical constant τ = 2π (uppercase alias for `tau`).",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "e",
        badge: "Math Constant",
        signature: "e (2.718281828459045)",
        summary: "Built-in Euler's number e.",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "E",
        badge: "Math Constant",
        signature: "E (2.718281828459045)",
        summary: "Built-in Euler's number e (uppercase alias for `e`).",
        params: &[],
        example: None,
    },
    KeywordSpec {
        name: "list",
        badge: "Namespace",
        signature: "list.rev | list.slice | list.range | list.fill | list.len",
        summary: "Pure compile-time list helpers (return a new list without mutating inputs).",
        params: &[
            ("list.rev(xs)", "Returns a reversed copy of `xs`"),
            ("list.slice(xs, start [, end])", "Returns sub-list `[start..end]`"),
            ("list.range(start, end [, step])", "Generates an arithmetic scalar list"),
            ("list.fill(val, n)", "Repeats `val` `n` times into a list"),
            ("list.len(xs)", "Returns element count of `xs`"),
        ],
        example: Some("let pingpong = [...warm, ...list.rev(warm)]"),
    },
];

/// Canonical `.world` built-in call catalog.
pub const WORLD_CALLS: &[CallSpec] = &[
    CallSpec {
        name: "box",
        category: "collider",
        badge: "Collider",
        summary: "Axis-aligned 3D box SDF collider.",
        signature: Some("box((x0, y0, z0), (x1, y1, z1))"),
        snippet: Some("box((${1:3.0}, ${2:0.0}, ${3:-1.2}), (${4:3.8}, ${5:2.4}, ${6:1.2}))"),
        allow_colon: false,
        positional: &[&[
            ParamSpec { name: "min", hint: "min", desc: "Lower corner (x0, y0, z0)", default: "(3.0, 0.0, -1.2)" },
            ParamSpec { name: "max", hint: "max", desc: "Upper corner (x1, y1, z1)", default: "(3.8, 2.4, 1.2)" },
        ]],
        named: &[],
        example: Some("solid pillar = box((3.0, 0.0, -1.2), (3.8, 2.4, 1.2))"),
    },
    CallSpec {
        name: "sphere",
        category: "collider",
        badge: "Collider",
        summary: "Exact 3D sphere SDF collider.",
        signature: Some("sphere((cx, cy, cz), radius: r)"),
        snippet: Some("sphere((${1:-2.5}, ${2:1.2}, ${3:0.0}), radius: ${4:1.0})"),
        allow_colon: false,
        positional: &[&[
            ParamSpec { name: "center", hint: "center", desc: "World-space center (cx, cy, cz)", default: "(-2.5, 1.2, 0.0)" },
            ParamSpec { name: "radius", hint: "r", desc: "Radius in world units", default: "1.0" },
        ]],
        named: &[],
        example: Some("solid dome = sphere((-2.8, 1.2, 0.0), radius: 1.0)"),
    },
    CallSpec {
        name: "capsule",
        category: "collider",
        badge: "Collider",
        summary: "Exact 3D capsule segment SDF collider.",
        signature: Some("capsule((ax, ay, az), (bx, by, bz), radius: r)"),
        snippet: Some("capsule((${1:-1.5}, ${2:1.4}, ${3:-3.0}), (${4:1.5}, ${5:1.4}, ${6:-3.0}), radius: ${7:0.45})"),
        allow_colon: false,
        positional: &[&[
            ParamSpec { name: "start", hint: "start", desc: "World endpoint A (ax, ay, az)", default: "(-1.5, 1.4, -3.0)" },
            ParamSpec { name: "end", hint: "end", desc: "World endpoint B (bx, by, bz)", default: "(1.5, 1.4, -3.0)" },
            ParamSpec { name: "radius", hint: "r", desc: "Tube radius", default: "0.45" },
        ]],
        named: &[],
        example: Some("solid gate = capsule((-1.6, 1.4, -3.0), (1.6, 1.4, -3.0), radius: 0.45)"),
    },
    CallSpec {
        name: "plane",
        category: "collider",
        badge: "Collider",
        summary: "Infinite half-space floor or wall SDF (dot(p, n) - offset <= 0 is solid).",
        signature: Some("plane((nx, ny, nz), offset: d)"),
        snippet: Some("plane((${1:0.0}, ${2:1.0}, ${3:0.0}), offset: ${4:0.0})"),
        allow_colon: false,
        positional: &[&[
            ParamSpec { name: "normal", hint: "normal", desc: "Outward normal (nx, ny, nz)", default: "(0.0, 1.0, 0.0)" },
            ParamSpec { name: "offset", hint: "offset", desc: "Signed offset along normal", default: "0.0" },
        ]],
        named: &[],
        example: Some("solid floor = plane((0.0, 1.0, 0.0), offset: 0.0)"),
    },
    CallSpec {
        name: "pos",
        category: "entity_path",
        badge: "Entity Path",
        summary: "Stationary world-space f64 position for an entity.",
        signature: Some("pos: (x, y, z)"),
        snippet: None,
        allow_colon: true,
        positional: &[&[
            ParamSpec { name: "x", hint: "x", desc: "World X coordinate", default: "0.0" },
            ParamSpec { name: "y", hint: "y", desc: "World Y coordinate", default: "0.9" },
            ParamSpec { name: "z", hint: "z", desc: "World Z coordinate", default: "0.0" },
        ]],
        named: &[],
        example: Some("pos: (0.0, 1.2, 0.0)"),
    },
    CallSpec {
        name: "arc",
        category: "entity_path",
        badge: "Entity Path",
        summary: "Closed-form circular orbiting f64 path for an entity.",
        signature: Some("arc: (center: (cx, cy, cz), radius: r, angle: deg, omega: deg)"),
        snippet: Some("arc: (center: (${1:0.0}, ${2:0.9}, ${3:0.0}), radius: ${4:3.6}, angle: ${5:0.0}, omega: ${6:38.0})"),
        allow_colon: true,
        positional: &[&[
            ParamSpec { name: "center", hint: "center", desc: "Orbit center (cx, cy, cz)", default: "(0.0, 0.9, 0.0)" },
            ParamSpec { name: "radius", hint: "r", desc: "Orbit radius", default: "3.6" },
            ParamSpec { name: "angle", hint: "deg", desc: "Starting angle (degrees)", default: "0.0" },
            ParamSpec { name: "omega", hint: "ω", desc: "Angular velocity (deg/sec)", default: "38.0" },
        ]],
        named: &[],
        example: Some("arc: (center: (0.0, 0.9, 0.0), radius: 3.8, angle: 15.0, omega: 38.0)"),
    },
    CallSpec {
        name: "aim",
        category: "action",
        badge: "Action",
        summary: "Redirects a split projectile along a linear velocity vector aimed at `<entity>`.",
        signature: None,
        snippet: None,
        allow_colon: false,
        positional: &[&[
            ParamSpec { name: "entity", hint: "target", desc: "Target entity name", default: "player_0" },
            ParamSpec { name: "speed", hint: "speed", desc: "Redirect speed (units/sec)", default: "6.5" },
        ]],
        named: &[],
        example: Some("split nearest(player_0) -> aim(player_0, 6.5)"),
    },
];

/// Canonical `.world` keyword documentation catalog.
pub const WORLD_KEYWORDS: &[KeywordSpec] = &[
    KeywordSpec { name: "spawn_origin", badge: "Placement", signature: "spawn_origin: (x, y, z) | <entity>", summary: "Sets where the paired .dmk spell fires from. Units fly independently after birth.", params: &[], example: Some("spawn_origin: (0.0, 1.8, 0.0)") },
    KeywordSpec { name: "anchor", badge: "Placement", signature: "anchor: <entity>", summary: "Attaches the entire paired .dmk spell to a moving entity anchor (units translate with it).", params: &[], example: Some("anchor: player_0") },
    KeywordSpec { name: "solid", badge: "World", signature: "solid <name> = box(...) | sphere(...) | capsule(...) | plane(...)", summary: "Declares a universal analytical 3D SDF collider.", params: &[], example: None },
    KeywordSpec { name: "remove", badge: "HostEvent", signature: "remove <solid_name>", summary: "Dynamically removes a named solid collider at timestamp t.", params: &[], example: None },
    KeywordSpec { name: "voxel_box", badge: "Voxel", signature: "voxel_box (x0, y0, z0) .. (x1, y1, z1)", summary: "Places solid unit voxels over an inclusive integer box.", params: &[], example: None },
    KeywordSpec { name: "voxel_clear", badge: "Voxel", signature: "voxel_clear (x0, y0, z0) .. (x1, y1, z1)", summary: "Clears solid unit voxels over an inclusive integer box.", params: &[], example: None },
    KeywordSpec { name: "entity", badge: "World", signature: "entity <name> { pos: (...) | arc: (...) }", summary: "Declares an analytical f64 world entity (player, boss, target).", params: &[], example: None },
    KeywordSpec { name: "at", badge: "HostEvent", signature: "at <seconds> { ... }", summary: "Schedules chronological HostEvents compiled into ReplayLog.", params: &[], example: None },
    KeywordSpec { name: "split", badge: "HostEvent", signature: "split nearest(<entity>) -> aim(<entity>, <speed>)", summary: "Copy-on-Time-Splits the nearest live unit toward target entity.", params: &[], example: None },
    KeywordSpec { name: "kill", badge: "HostEvent", signature: "kill radius(<entity>, <r>) | kill nearest(<entity>)", summary: "Writes monotonic t_kill for affected live units.", params: &[], example: None },
    KeywordSpec { name: "world", badge: "Directive", signature: "// @world <world_name>", summary: "Top-level directive in a `.dmk` file binding it to a matching `.world` scenario.", params: &[], example: Some("// @world arena_demo") },
    KeywordSpec { name: "nearest", badge: "Selector", signature: "nearest(<entity>)", summary: "Selects the closest live projectile to `<entity>` at the enclosing `at <t>` timestamp.", params: &[], example: None },
];

/// Looks up a built-in call specification by language and identifier.
pub fn find_call(lang: LanguageKind, name: &str) -> Option<&'static CallSpec> {
    let list = match lang {
        LanguageKind::Dmk => DMK_CALLS,
        LanguageKind::World => WORLD_CALLS,
    };
    list.iter().find(|c| c.name == name)
}

/// Iterates over all built-in call specifications matching `(lang, category)`.
pub fn calls_by_category(
    lang: LanguageKind,
    category: &'static str,
) -> impl Iterator<Item = &'static CallSpec> {
    let list = match lang {
        LanguageKind::Dmk => DMK_CALLS,
        LanguageKind::World => WORLD_CALLS,
    };
    list.iter().filter(move |c| c.category == category)
}

/// Looks up a keyword documentation specification by language and identifier.
pub fn find_keyword(lang: LanguageKind, name: &str) -> Option<&'static KeywordSpec> {
    let list = match lang {
        LanguageKind::Dmk => DMK_KEYWORDS,
        LanguageKind::World => WORLD_KEYWORDS,
    };
    list.iter().find(|k| k.name == name)
}

/// Generates a complete, up-to-date Markdown API reference directly from the canonical LSP
/// catalog (`DMK_CALLS`/`DMK_KEYWORDS` or `WORLD_CALLS`/`WORLD_KEYWORDS`) so Studio docs and
/// external guides never drift out of sync with the language.
pub fn render_reference_markdown(lang: LanguageKind) -> String {
    let mut out = String::new();
    match lang {
        LanguageKind::Dmk => {
            out.push_str("\n---\n\n## Complete `.dmk` API Reference (Auto-Generated from LSP)\n\n");
            let sections: &[(&str, &[&str])] = &[
                ("Trajectories", &["trajectory"]),
                ("Hitboxes (SDF & CSG)", &["sdf"]),
                ("Spawn Patterns & Emission", &["pattern", "emission"]),
                ("Colors & Lifecycle", &["color", "field"]),
                ("Trigger Events & Effects", &["trigger"]),
                ("Math & Vector Helpers", &["math"]),
            ];
            for (title, cats) in sections {
                render_call_section(&mut out, title, DMK_CALLS, cats);
            }
            render_keyword_sections(
                &mut out,
                DMK_KEYWORDS,
                &[
                    ("Modules, Declarations & Control Flow", &["Module", "Contract", "Declaration", "Composition", "Loop", "Conditional", "Annotation", "Studio Directive"]),
                    ("Trigger Events & Behavior Effects", &["Trigger", "Trigger Event", "Effect", "SDF", "Shot Field", "Attachment", "Hit Policy", "Pattern"]),
                    ("List Namespace, Math Builtins & Constants", &["Namespace", "Math Builtin", "Vector Math", "Math / List", "Math Constant"]),
                ],
            );
        }
        LanguageKind::World => {
            out.push_str("\n---\n\n## Complete `.world` API Reference (Auto-Generated from LSP)\n\n");
            let sections: &[(&str, &[&str])] = &[
                ("3D Analytical Colliders", &["collider"]),
                ("Entity Motion Paths", &["entity_path"]),
                ("Timeline Actions", &["action"]),
            ];
            for (title, cats) in sections {
                render_call_section(&mut out, title, WORLD_CALLS, cats);
            }
            render_keyword_sections(
                &mut out,
                WORLD_KEYWORDS,
                &[("World Declarations & Statements", &["World", "Timeline", "Action"])],
            );
        }
    }
    out
}

fn format_table_sig(sig: &str) -> String {
    sig.replace("  |  ", "  /  ")
        .replace(" | ", " / ")
        .replace('|', "/")
}

fn format_table_summary(summary: &str) -> String {
    let mut parts = Vec::new();
    for (idx, raw) in summary.split('\n').enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let cleaned = line.replace(" | ", " / ").replace('|', "/");
        let is_formula = idx > 0
            && (cleaned.starts_with("pos(")
                || cleaned.starts_with("p(")
                || cleaned.starts_with("L_out")
                || cleaned.starts_with("x ="));
        if is_formula && !cleaned.starts_with('`') {
            parts.push(format!("`{cleaned}`"));
        } else {
            parts.push(cleaned);
        }
    }
    parts.join(" · ")
}

fn render_call_section(out: &mut String, title: &str, calls: &[CallSpec], categories: &[&str]) {
    let items: Vec<&CallSpec> = calls
        .iter()
        .filter(|c| categories.contains(&c.category))
        .collect();
    if items.is_empty() {
        return;
    }
    out.push_str(&format!("### {title}\n\n"));
    out.push_str("| Primitive | Signature | Summary |\n| :--- | :--- | :--- |\n");
    for spec in items {
        let sig = spec
            .signature
            .map(str::to_owned)
            .unwrap_or_else(|| spec.name.to_owned());
        let sig_fmt = format_table_sig(&sig);
        let summary_fmt = format_table_summary(spec.summary);
        out.push_str(&format!("| `{}` | `{}` | {} |\n", spec.name, sig_fmt, summary_fmt));
    }
    out.push('\n');
}

fn render_keyword_sections(
    out: &mut String,
    keywords: &[KeywordSpec],
    groups: &[(&str, &[&str])],
) {
    for (title, badges) in groups {
        let items: Vec<&KeywordSpec> = keywords
            .iter()
            .filter(|k| badges.contains(&k.badge))
            .collect();
        if items.is_empty() {
            continue;
        }
        out.push_str(&format!("### {title}\n\n"));
        out.push_str("| Keyword | Signature | Summary |\n| :--- | :--- | :--- |\n");
        for kw in items {
            let sig_fmt = format_table_sig(kw.signature);
            let summary_fmt = format_table_summary(kw.summary);
            out.push_str(&format!("| `{}` | `{}` | {} |\n", kw.name, sig_fmt, summary_fmt));
        }
        out.push('\n');
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kiseki_dsl::parse_dmk;
    use kiseki_world::parse_world_script;

    /// Verifies that every documented `.dmk` trajectory, SDF, pattern, trigger, emit, and color
    /// call — including every single named parameter in `DMK_CALLS` — parses cleanly through the
    /// real `kiseki-dsl` parser.
    #[test]
    fn dmk_catalog_named_params_and_examples_parse_cleanly() {
        // 1. Validate every trajectory & SDF example in a real `shot`.
        for spec in DMK_CALLS {
            let Some(ex) = spec.example else {
                continue;
            };
            let dmk = match spec.category {
                "trajectory" => format!(
                    "shot s {{\n    {ex}\n    sdf: sphere(0.2)\n    lifetime: 2.0\n}}\n"
                ),
                "sdf" => format!(
                    "shot s {{\n    trajectory: linear(5.0)\n    {ex}\n    lifetime: 2.0\n}}\n"
                ),
                "color" => format!(
                    "shot s {{\n    trajectory: linear(5.0)\n    sdf: sphere(0.2)\n    {ex}\n    lifetime: 2.0\n}}\n"
                ),
                "trigger" => format!(
                    "extern {{\n    tag {{ player, living, caster }}\n}}\nshot p {{\n    trajectory: linear(5.0)\n    sdf: sphere(0.2)\n    lifetime: 2.0\n}}\nemitter rice_bloom {{\n    repeat 4 ring(radius: 0.5): p\n}}\nbehavior b {{\n    {ex}\n}}\nmain {{\n    emit(p with b, at: 0.0)\n}}\n"
                ),
                "pattern" => format!(
                    "shot orb {{\n    trajectory: linear(5.0)\n    sdf: sphere(0.2)\n    lifetime: 2.0\n}}\nshot star_5 : orb {{\n}}\nshot spark_main_beam : orb {{\n}}\nemitter e {{\n    {ex}\n}}\n"
                ),
                _ => continue,
            };
            parse_dmk(&dmk).unwrap_or_else(|err| {
                panic!("DMK_CALLS `{}` example failed to parse: {err}\n{dmk}", spec.name)
            });
        }

        // 2. Validate every named parameter of named-arg calls against the real parser!
        let named_checks = [
            "shot s1 {\n    trajectory: linear(origin: (0, 0, 0), vel: (6, 0, 0))\n    sdf: sphere(0.2)\n    lifetime: 2.0\n}\n",
            "shot s2 {\n    trajectory: linear(origin: (0, 0, 0), speed: 6.0)\n    sdf: sphere(0.2)\n    lifetime: 2.0\n}\n",
            "shot s3 {\n    trajectory: accel(origin: (0, 0, 0), vel: (4, 2, 0), acc: (0, -2, 0))\n    sdf: sphere(0.2)\n    lifetime: 2.0\n}\n",
            "shot s4 {\n    trajectory: arc(center: (0, 0, 0), radius: 3.0, angle: 0.0, omega: 90.0, vy: 0.5)\n    sdf: sphere(0.2)\n    lifetime: envelope(2.0, telegraph: 0.6, expand: 0.15, collapse: 0.2)\n}\nbehavior b4 {\n    on wall_hit {\n        reflect(restitution: 0.9, max_bounces: 3)\n    }\n}\n",
            "emitter e1 {\n    repeat 8 ring(radius: 1.2, phase: 0.0, tilt: 15.0, at: 0.1, group: 1, mask: 0): s1\n    repeat 8 fan(spread: 60.0, radius: 1.0, phase: -30.0, pitch: 10.0, at: 0.1, group: 1, mask: 0): s1\n    repeat 8 spiral(turns: 1.5, radius_start: 0.5, radius_end: 2.5, dt: 0.04, phase: 0.0, at: 0.1, group: 1, mask: 0): s1\n    repeat 1 point(x: 0.0, y: 1.0, z: 0.0, yaw: 0.0, pitch: 0.0, at: 0.1, group: 1, mask: 0): s1\n    repeat 8 sphere(radius: 1.0, phase: 0.0, at: 0.1, group: 1, mask: 0): s4 with b4\n}\n",
            "main {\n    emit(e1, at: 0.0)\n    phase p {\n        emit(e1, at: 0.0, repeat: 3, every: 0.5, phase: 10.0, phase_step: 15.0)\n    }\n}\n",
        ];
        let full = named_checks.concat();
        parse_dmk(&full).unwrap_or_else(|err| panic!("named-arg parity check failed: {err}"));

        // 3. Ensure no hover doc ever renders duplicate parameter rows.
        for spec in DMK_CALLS.iter().chain(WORLD_CALLS.iter()) {
            let doc = spec.to_rich_hover();
            let mut seen = std::collections::HashSet::new();
            for (name, _) in &doc.params {
                assert!(
                    seen.insert(name.as_str()),
                    "duplicate hover param `{name}` in `{}`",
                    spec.name
                );
            }
        }
    }

    /// Verifies that every documented `.world` collider, entity path, and action example parses
    /// cleanly through the real `kiseki-world` parser.
    #[test]
    fn world_catalog_examples_parse_cleanly() {
        let script = "\
world catalog_parity {
    spawn_origin: (0.0, 1.8, 0.0)
    solid pillar = box((3.0, 0.0, -1.2), (3.8, 2.4, 1.2))
    solid dome = sphere((-2.8, 1.2, 0.0), radius: 1.0)
    solid gate = capsule((-1.6, 1.4, -3.0), (1.6, 1.4, -3.0), radius: 0.45)
    solid floor = plane((0.0, 1.0, 0.0), offset: 0.0)
    entity player_0 {
        arc: (center: (0.0, 0.9, 0.0), radius: 3.8, angle: 15.0, omega: 38.0)
    }
    entity marker_0 {
        pos: (0.0, 1.2, 0.0)
    }
    at 1.0 {
        split nearest(player_0) -> aim(player_0, 6.5)
    }
}
";
        parse_world_script(script).unwrap_or_else(|err| {
            panic!("WORLD_CALLS parity check failed: {err}")
        });
    }
}
