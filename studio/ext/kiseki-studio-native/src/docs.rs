//! Embedded Kiseki reference guides shared with `kiseki-mcp`, enriched with live auto-generated
//! `.dmk` and `.world` API reference tables directly from `kiseki-lsp::catalog`.

use kiseki_lsp::{LanguageKind, render_reference_markdown};
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GuideDocDto {
    pub id: &'static str,
    pub markdown: String,
}

const GUIDE_SPELLS: &str = include_str!("../../../../crates/kiseki-mcp/guides/spells.md");
const GUIDE_DANMAKU: &str = include_str!("../../../../crates/kiseki-mcp/guides/danmaku.md");
const GUIDE_WORLDS: &str = include_str!("../../../../crates/kiseki-mcp/guides/worlds.md");
const GUIDE_RENDERING: &str = include_str!("../../../../crates/kiseki-mcp/guides/rendering.md");
const GUIDE_WORKFLOW: &str = include_str!("../../../../crates/kiseki-mcp/guides/workflow.md");

/// Returns all built-in Kiseki reference guides in display order, with live LSP catalog
/// reference tables appended to `spells` and `worlds`.
pub(crate) fn builtin_guides() -> [GuideDocDto; 5] {
    [
        GuideDocDto {
            id: "spells",
            markdown: format!("{GUIDE_SPELLS}{}", render_reference_markdown(LanguageKind::Dmk)),
        },
        GuideDocDto {
            id: "danmaku",
            markdown: GUIDE_DANMAKU.to_owned(),
        },
        GuideDocDto {
            id: "worlds",
            markdown: format!("{GUIDE_WORLDS}{}", render_reference_markdown(LanguageKind::World)),
        },
        GuideDocDto {
            id: "rendering",
            markdown: GUIDE_RENDERING.to_owned(),
        },
        GuideDocDto {
            id: "workflow",
            markdown: GUIDE_WORKFLOW.to_owned(),
        },
    ]
}
