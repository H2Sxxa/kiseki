//! Offline Language Server Protocol (LSP) backend for `.dmk` spell card and `.world` scenario files.
//!
//! Operates strictly out-of-band (Corollary 9.3) by reusing `kiseki-dsl` and `kiseki-world`
//! to power editor diagnostics, completions, semantic tokens, parameter hints, hover docs,
//! and go-to-definition across both external IDEs (VS Code stdio LSP) and Kiseki Studio.

pub mod catalog;
pub mod completion;
mod completion_context;
pub mod diagnostics;
pub mod hints;
pub mod hover;
pub mod navigation;
pub mod signature;
pub mod tokens;

pub use catalog::render_reference_markdown;
pub use completion::{complete_dmk, complete_world, strip_lsp_snippet};
pub use diagnostics::{diagnose_dmk, diagnose_dmk_with_path, diagnose_world};
pub use hints::{ParamHintSpan, param_hints};
pub use hover::{
    RichHoverDoc, hover_dmk, hover_dmk_with_path, hover_world, rich_hover_dmk,
    rich_hover_dmk_with_path, rich_hover_dmk_with_resolver, rich_hover_world,
};
pub use navigation::{DefinitionTarget, goto_definition_dmk, resolve_definition_dmk};
pub use signature::signature_help_dmk;
pub use tokens::{LanguageKind, SemanticTokenKind, SemanticTokenSpan, semantic_tokens};
