//! Single source of truth for `.dmk` and `.world` built-in primitive metadata,
//! loaded once at compile time from `schemas/primitives.json`.
//!
//! Drives inline parameter hints (`hints.rs`), hover docs (`hover.rs`), and snippet
//! completions (`completion.rs`) from a single declarative definition.

use std::sync::OnceLock;

use serde::Deserialize;

use crate::hover::RichHoverDoc;
use crate::tokens::LanguageKind;

const PRIMITIVES_JSON: &str = include_str!("../schemas/primitives.json");

static CATALOG: OnceLock<PrimitiveCatalog> = OnceLock::new();

/// Single parameter specification inside a semicolon-separated segment of a primitive call.
#[derive(Clone, Debug, Deserialize)]
pub struct ParamSpec {
    /// Canonical parameter name shown in hover signatures and docs.
    pub name: String,
    /// Short inlay hint label (empty string omits the inlay hint for self-describing child calls).
    #[serde(default)]
    pub hint: String,
    /// Human-readable description for hover docs.
    #[serde(default)]
    pub desc: String,
    /// Default placeholder value used when generating LSP completion snippets.
    #[serde(default)]
    pub default: String,
}

/// Declarative specification of one built-in `.dmk` or `.world` positional call primitive.
#[derive(Clone, Debug, Deserialize)]
pub struct PrimitiveSpec {
    /// Function/primitive identifier (e.g. `"arc"`, `"smooth_union"`, `"capsule"`).
    pub name: String,
    /// Logical category (`"trajectory"`, `"sdf"`, `"trigger"`, `"collider"`, `"entity_path"`, `"action"`).
    pub category: String,
    /// Short badge displayed in rich hover cards (e.g. `"SDF · L = 1.0"`).
    pub badge: String,
    /// One-line description for hover and completion documentation.
    pub summary: String,
    /// Optional explicit signature override (otherwise derived from `name` + `segments`).
    #[serde(default)]
    pub signature: Option<String>,
    /// Optional explicit LSP snippet override (otherwise derived from `name` + `segments`).
    #[serde(default)]
    pub snippet: Option<String>,
    /// Whether `<name>: (...)` colon syntax is accepted before `(` (`.world` entity paths).
    #[serde(default)]
    pub allow_colon: bool,
    /// Semicolon-separated argument segments, each containing comma-separated positional parameters.
    #[serde(default)]
    pub segments: Vec<Vec<ParamSpec>>,
    /// Additional named-only / optional parameters shown in hover docs and parameter hovers
    /// (excluded from positional inlay hints).
    #[serde(default)]
    pub extra_params: Vec<ParamSpec>,
    /// Optional usage example displayed in hover cards.
    #[serde(default)]
    pub example: Option<String>,
}

/// Colon-separated field hint specification (e.g. `color: r, g, b, a`, `aim: target, speed`).
#[derive(Clone, Debug, Deserialize)]
pub struct FieldHintSpec {
    /// Field name preceding `:`.
    pub name: String,
    /// Parsing mode: `"comma"` or `"after_semicolon"`.
    pub mode: String,
    /// Positional hint labels.
    pub hints: Vec<String>,
}

/// Root catalog deserialized from `schemas/primitives.json`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct PrimitiveCatalog {
    /// Built-in `.dmk` positional call primitives.
    #[serde(default)]
    pub dmk_calls: Vec<PrimitiveSpec>,
    /// Built-in `.dmk` colon-separated positional fields.
    #[serde(default)]
    pub dmk_fields: Vec<FieldHintSpec>,
    /// Built-in `.world` positional call primitives.
    #[serde(default)]
    pub world_calls: Vec<PrimitiveSpec>,
}

/// Returns the globally cached [`PrimitiveCatalog`] parsed from `schemas/primitives.json`.
pub fn catalog() -> &'static PrimitiveCatalog {
    CATALOG.get_or_init(|| serde_json::from_str(PRIMITIVES_JSON).unwrap_or_default())
}

/// Looks up a built-in call primitive by language and identifier.
pub fn find_call(lang: LanguageKind, name: &str) -> Option<&'static PrimitiveSpec> {
    let list = match lang {
        LanguageKind::Dmk => &catalog().dmk_calls,
        LanguageKind::World => &catalog().world_calls,
    };
    list.iter().find(|p| p.name == name)
}

/// Iterates over all built-in primitives matching `(lang, category)`.
pub fn calls_by_category(
    lang: LanguageKind,
    category: &'static str,
) -> impl Iterator<Item = &'static PrimitiveSpec> {
    let list = match lang {
        LanguageKind::Dmk => &catalog().dmk_calls,
        LanguageKind::World => &catalog().world_calls,
    };
    list.iter().filter(move |p| p.category == category)
}

impl PrimitiveSpec {
    /// Builds the canonical display signature (e.g. `capsule(ax, ay, az; bx, by, bz; radius)`).
    pub fn display_signature(&self) -> String {
        if let Some(sig) = &self.signature {
            return sig.clone();
        }
        let inner = self
            .segments
            .iter()
            .map(|seg| {
                seg.iter()
                    .map(|p| p.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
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
        if let Some(snip) = &self.snippet {
            return format!("{prefix_pad}{snip}");
        }
        let mut idx = 1usize;
        let inner = self
            .segments
            .iter()
            .map(|seg| {
                seg.iter()
                    .map(|p| {
                        let placeholder = if p.default.is_empty() {
                            p.name.as_str()
                        } else {
                            p.default.as_str()
                        };
                        let token = format!("${{{idx}:{placeholder}}}");
                        idx += 1;
                        token
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .collect::<Vec<_>>()
            .join(", ");
        if self.allow_colon {
            format!("{prefix_pad}{}: ({inner})", self.name)
        } else {
            format!("{prefix_pad}{}({inner})", self.name)
        }
    }

    /// Derives a [`RichHoverDoc`] directly from this primitive specification.
    pub fn to_rich_hover(&self) -> RichHoverDoc {
        let params = self
            .extra_params
            .iter()
            .chain(self.segments.iter().flat_map(|seg| seg.iter()))
            .filter(|p| !p.desc.is_empty())
            .map(|p| (p.name.clone(), p.desc.clone()))
            .collect();
        RichHoverDoc {
            badge: self.badge.clone(),
            signature: self.display_signature(),
            summary: self.summary.clone(),
            params,
            example: self.example.clone(),
        }
    }

    /// Finds a parameter specification by name across both positional and named-only parameters.
    pub fn find_param(&self, name: &str) -> Option<&ParamSpec> {
        self.segments
            .iter()
            .flat_map(|seg| seg.iter())
            .chain(self.extra_params.iter())
            .find(|p| p.name == name)
    }

    /// Builds a focused [`RichHoverDoc`] when hovering directly on a named argument inside this call.
    pub fn param_rich_hover(&self, param: &ParamSpec) -> RichHoverDoc {
        let mut rows = vec![("call".to_owned(), self.display_signature())];
        if !param.default.is_empty() {
            rows.push(("default".to_owned(), param.default.clone()));
        }
        RichHoverDoc {
            badge: format!("Param · {}", self.name),
            signature: format!("{}: {}", param.name, if param.default.is_empty() { "value" } else { &param.default }),
            summary: param.desc.clone(),
            params: rows,
            example: self.example.clone(),
        }
    }

    /// Builds markdown documentation for LSP completion items.
    pub fn completion_documentation(&self) -> String {
        format!("{}\n\nSyntax:\n  {}", self.summary, self.display_signature())
    }
}
