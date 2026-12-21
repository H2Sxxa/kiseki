//! Embedded Kiseki reference guides shared with `kiseki-mcp` (single source of truth).
//!
//! Uses compile-time `include_str!` so both native desktop and `wasm32-unknown-unknown`
//! builds serve the exact same up-to-date Markdown guides without runtime filesystem I/O.

use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GuideDocDto {
    pub id: &'static str,
    pub markdown: &'static str,
}

const GUIDE_SPELLS: &str = include_str!("../../../../crates/kiseki-mcp/guides/spells.md");
const GUIDE_DANMAKU: &str = include_str!("../../../../crates/kiseki-mcp/guides/danmaku.md");
const GUIDE_WORLDS: &str = include_str!("../../../../crates/kiseki-mcp/guides/worlds.md");
const GUIDE_RENDERING: &str = include_str!("../../../../crates/kiseki-mcp/guides/rendering.md");
const GUIDE_WORKFLOW: &str = include_str!("../../../../crates/kiseki-mcp/guides/workflow.md");

/// Returns all built-in Kiseki reference guides in display order.
pub(crate) fn builtin_guides() -> [GuideDocDto; 5] {
    [
        GuideDocDto {
            id: "spells",
            markdown: GUIDE_SPELLS,
        },
        GuideDocDto {
            id: "danmaku",
            markdown: GUIDE_DANMAKU,
        },
        GuideDocDto {
            id: "worlds",
            markdown: GUIDE_WORLDS,
        },
        GuideDocDto {
            id: "rendering",
            markdown: GUIDE_RENDERING,
        },
        GuideDocDto {
            id: "workflow",
            markdown: GUIDE_WORKFLOW,
        },
    ]
}
