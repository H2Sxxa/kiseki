//! Pure Studio preview directives parsed from `.dmk` comments (`// @param`, `// @tag`,
//! `// @anchor`, `// @mesh`, `// @texture`).
//!
//! Completely host/runtime-agnostic (no `std::fs` calls) so Desktop (real directory) and
//! Web/WASM (`localStorage` virtual workspace) share identical parsing and path resolution.

use std::collections::BTreeMap;

/// Studio-only preview bindings extracted from leading/inline `// @...` comment directives.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PreviewDirectives {
    /// `// @param <symbol> <value>` compile-time parameter overrides.
    pub params: BTreeMap<String, f64>,
    /// `// @tag <tag> [entity_name]` supported tag declarations for preview.
    pub tags: BTreeMap<String, Option<String>>,
    /// `// @anchor <symbol> <entity_or_slot>` anchor binding targets.
    pub anchors: BTreeMap<String, String>,
    /// `// @mesh <symbol> <path>` custom `.obj` mesh path bindings.
    pub meshes: BTreeMap<String, String>,
    /// `// @texture <symbol> <path>` custom `.png` texture path bindings.
    pub textures: BTreeMap<String, String>,
}

/// Parses all Studio preview directives (`// @param`, `// @tag`, `// @anchor`, `// @mesh`,
/// `// @texture`) from `.dmk` source text.
pub fn parse_preview_directives(source: &str) -> PreviewDirectives {
    let mut out = PreviewDirectives::default();
    for raw_line in source.lines() {
        let trimmed = raw_line.trim();
        let Some(comment) = trimmed.strip_prefix("//") else {
            continue;
        };
        let body = comment.trim();
        let Some(directive) = body.strip_prefix('@') else {
            continue;
        };
        let mut parts = directive.split_whitespace();
        let Some(verb) = parts.next() else {
            continue;
        };
        match verb {
            "param" => {
                if let (Some(sym), Some(val_str)) = (parts.next(), parts.next())
                    && let Ok(val) = val_str.parse::<f64>()
                    && val.is_finite()
                {
                    out.params.insert(sym.to_owned(), val);
                }
            }
            "tag" => {
                if let Some(tag) = parts.next() {
                    out.tags
                        .insert(tag.to_owned(), parts.next().map(str::to_owned));
                }
            }
            "anchor" => {
                if let (Some(sym), Some(target)) = (parts.next(), parts.next()) {
                    out.anchors.insert(sym.to_owned(), target.to_owned());
                }
            }
            "mesh" => {
                if let (Some(sym), Some(path)) = (parts.next(), parts.next()) {
                    out.meshes
                        .insert(sym.to_owned(), strip_quotes(path).to_owned());
                }
            }
            "texture" => {
                if let (Some(sym), Some(path)) = (parts.next(), parts.next()) {
                    out.textures
                        .insert(sym.to_owned(), strip_quotes(path).to_owned());
                }
            }
            _ => {}
        }
    }
    out
}

/// Resolves a directive asset path against the workspace root using the dual-root rule:
/// - Paths starting with `./` or `../` resolve relative to `dmk_rel_path`'s parent directory.
/// - All other paths (e.g. `assets/foo.png` or `/assets/foo.png`) resolve relative to the
///   workspace root.
///
/// Returns `None` if the normalized path would escape above the workspace root.
pub fn resolve_directive_path(dmk_rel_path: &str, raw_path: &str) -> Option<String> {
    let cleaned = raw_path.trim().replace('\\', "/");
    if cleaned.is_empty() {
        return None;
    }

    let mut stack: Vec<&str> = Vec::new();
    let is_dmk_relative = cleaned.starts_with("./") || cleaned.starts_with("../");
    let norm_dmk = dmk_rel_path.replace('\\', "/");
    if is_dmk_relative
        && let Some((parent, _)) = norm_dmk.rsplit_once('/')
    {
        for seg in parent.split('/') {
            if !seg.is_empty() && seg != "." {
                stack.push(seg);
            }
        }
    }

    let trimmed = cleaned.trim_start_matches('/');
    for seg in trimmed.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                stack.pop()?;
            }
            other => stack.push(other),
        }
    }

    if stack.is_empty() {
        None
    } else {
        Some(stack.join("/"))
    }
}

fn strip_quotes(s: &str) -> &str {
    s.trim()
        .trim_matches('"')
        .trim_matches('\'')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_preview_directives() {
        let src = r#"
            // @world arena_demo
            // @param seed 42.5
            // @tag undead boss_0
            // @tag living
            // @anchor caster_eye player_0
            // @mesh knife ./models/knife.obj
            // @texture fake_lunar assets/gensokyo_ontology/kiseki/assets/fake_lunar.png
            import asset { fake_lunar, knife }
        "#;
        let d = parse_preview_directives(src);
        assert_eq!(d.params.get("seed"), Some(&42.5));
        assert_eq!(d.tags.get("undead"), Some(&Some("boss_0".to_owned())));
        assert_eq!(d.tags.get("living"), Some(&None));
        assert_eq!(d.anchors.get("caster_eye").map(String::as_str), Some("player_0"));
        assert_eq!(d.meshes.get("knife").map(String::as_str), Some("./models/knife.obj"));
        assert_eq!(
            d.textures.get("fake_lunar").map(String::as_str),
            Some("assets/gensokyo_ontology/kiseki/assets/fake_lunar.png")
        );
    }

    #[test]
    fn dual_path_resolution_handles_relative_workspace_and_blocks_escape() {
        assert_eq!(
            resolve_directive_path("spells/hell_eclipse.dmk", "./moon.png").as_deref(),
            Some("spells/moon.png")
        );
        assert_eq!(
            resolve_directive_path("spells/hell_eclipse.dmk", "../textures/moon.png").as_deref(),
            Some("textures/moon.png")
        );
        assert_eq!(
            resolve_directive_path(
                "data/gsko/kiseki/patterns/hell_eclipse.dmk",
                "assets/gsko/kiseki/assets/fake_lunar.png"
            )
            .as_deref(),
            Some("assets/gsko/kiseki/assets/fake_lunar.png")
        );
        assert_eq!(
            resolve_directive_path("spells/hell_eclipse.dmk", "../../secret.png"),
            None
        );
    }
}
