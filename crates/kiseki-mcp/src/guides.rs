//! Authoritative authoring guides loaded from `guides/*.md` via `include_str!`.

/// Topic identifier for Kiseki authoring guides.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GuideTopic {
    /// `.dmk` spell card authoring: syntax, imports, trajectories, 3D patterns, triggers, and lasers.
    Spells,
    /// Built-in danmaku shapes (`@atlas` 0..=13), 3D mesh vs 2D SDF, colors, and Touhou idioms.
    Danmaku,
    /// `.world` scenario authoring: entities, tag filters, anchors, barriers, and replay events.
    Worlds,
    /// Rendering architecture, 80B Export ABI, `mesh3d` vs `billboard`, and custom WGSL shaders.
    Rendering,
    /// End-to-end AI authoring, validation, headless simulation, and Studio preview workflow.
    Workflow,
}

/// Metadata and markdown content for one MCP guide resource.
#[derive(Clone, Copy, Debug)]
pub struct GuideDoc {
    /// Short topic key accepted by `get_guide`.
    pub topic: GuideTopic,
    /// Stable slug (`"spells"`, `"danmaku"`, `"worlds"`, `"rendering"`, `"workflow"`).
    pub slug: &'static str,
    /// Canonical MCP resource URI (`kiseki://guides/<slug>`).
    pub uri: &'static str,
    /// Human-readable title.
    pub title: &'static str,
    /// One-line description for MCP resource listings.
    pub description: &'static str,
    /// Markdown body embedded at compile time from `guides/<slug>.md`.
    pub content: &'static str,
}

/// Returns all built-in authoring guides in canonical order.
pub const fn all_guides() -> &'static [GuideDoc] {
    GUIDES
}

/// Looks up a guide by topic slug or MCP resource URI.
pub fn find_guide(key: &str) -> Option<&'static GuideDoc> {
    let normalized = key
        .trim()
        .strip_prefix("kiseki://guides/")
        .unwrap_or(key.trim());
    GUIDES
        .iter()
        .find(|g| g.slug.eq_ignore_ascii_case(normalized))
}

/// Returns the full Markdown body for `guide`, appending the live auto-generated LSP API
/// reference tables for `spells` and `worlds` so MCP agents always see up-to-date primitives.
pub fn render_guide_content(guide: &GuideDoc) -> String {
    match guide.topic {
        GuideTopic::Spells => format!(
            "{}{}",
            guide.content,
            kiseki_lsp::render_reference_markdown(kiseki_lsp::LanguageKind::Dmk)
        ),
        GuideTopic::Worlds => format!(
            "{}{}",
            guide.content,
            kiseki_lsp::render_reference_markdown(kiseki_lsp::LanguageKind::World)
        ),
        _ => guide.content.to_owned(),
    }
}

const GUIDES: &[GuideDoc] = &[
    GuideDoc {
        topic: GuideTopic::Spells,
        slug: "spells",
        uri: "kiseki://guides/spells",
        title: "Kiseki .dmk Spell Card Authoring Guide",
        description: "Complete guide to .dmk syntax, lists & spread, relative module imports, extern contracts, pure formulas/fn, control flow, 3D spawn patterns, behavior composition, triggers, and lasers.",
        content: include_str!("../guides/spells.md"),
    },
    GuideDoc {
        topic: GuideTopic::Danmaku,
        slug: "danmaku",
        uri: "kiseki://guides/danmaku",
        title: "Kiseki Danmaku Shapes, Colors & Classic Patterns",
        description: "Catalog of all 19 built-in 3D @atlas shapes (0..=18), visual craft principles, and modern Touhou pattern recipes.",
        content: include_str!("../guides/danmaku.md"),
    },
    GuideDoc {
        topic: GuideTopic::Worlds,
        slug: "worlds",
        uri: "kiseki://guides/worlds",
        title: "Kiseki .world Scenario & Entity Guide",
        description: "Guide to .world files: entities, trajectories, tag-based friend/foe identification, anchor binding, voxel/solid barriers, and replay events.",
        content: include_str!("../guides/worlds.md"),
    },
    GuideDoc {
        topic: GuideTopic::Rendering,
        slug: "rendering",
        uri: "kiseki://guides/rendering",
        title: "Kiseki Rendering Pipeline & Custom WGSL Shader Guide",
        description: "Guide to the 80-byte ExportInstanceAbi contract, 3D dual-shell instanced rendering, // @texture PNG proxies, and custom WGSL shaders.",
        content: include_str!("../guides/rendering.md"),
    },
    GuideDoc {
        topic: GuideTopic::Workflow,
        slug: "workflow",
        uri: "kiseki://guides/workflow",
        title: "Kiseki Authoring & Verification Workflow",
        description: "Recommended step-by-step loop for authoring spells, worlds, and shaders with validate_dmk, inspect_spell, and Studio live preview.",
        content: include_str!("../guides/workflow.md"),
    },
];
