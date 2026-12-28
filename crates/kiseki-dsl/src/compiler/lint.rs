//! Non-blocking static lints for `.dmk` v0.2 modules (unused `extern` assets, anchors, tags).

use std::collections::HashSet;

use crate::ast::{DmkModule, SpellTrigger};
use crate::error::{DslError, DslWarning};
use crate::parser::parse_dmk;

/// Parses `.dmk` source and returns non-blocking static lint warnings (e.g. unused `extern` bindings).
pub fn lint_dmk(source: &str) -> Result<Vec<DslWarning>, DslError> {
    let module = parse_dmk(source)?;
    let mut warnings = lint_module(&module);
    // Resolve best-effort 1-based line numbers for unused `extern tag` entries (which default to 1).
    for w in &mut warnings {
        if w.line == 0 {
            if let Some(tag_name) = w
                .message
                .strip_prefix("unused extern tag '")
                .and_then(|s| s.strip_suffix('\''))
            {
                w.line = source
                    .lines()
                    .enumerate()
                    .find(|(_, l)| {
                        let code = l.split("//").next().unwrap_or(l);
                        code.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
                            .any(|tok| tok == tag_name)
                    })
                    .map_or(1, |(i, _)| i + 1);
            } else {
                w.line = 1;
            }
        }
    }
    Ok(warnings)
}

/// Inspects a parsed [`DmkModule`] for non-blocking static warnings (unused `extern` assets, anchors, tags).
pub fn lint_module(module: &DmkModule) -> Vec<DslWarning> {
    let mut used_assets: HashSet<&str> = HashSet::new();
    let mut used_anchors: HashSet<&str> = HashSet::new();
    let mut used_tags: HashSet<&str> = HashSet::new();

    for shot in &module.shots {
        if let Some(asset) = &shot.asset_symbol {
            used_assets.insert(asset.as_str());
        }
        if let Some(anchor) = &shot.anchor_symbol {
            used_anchors.insert(anchor.as_str());
        }
        for rule in &shot.triggers {
            match rule {
                kiseki_ir::TriggerRule::Homing { target_tag, .. } => {
                    used_tags.insert(target_tag.as_str());
                }
                kiseki_ir::TriggerRule::Proximity { filter, .. } => {
                    for t in &filter.include {
                        used_tags.insert(t.as_str());
                    }
                    for t in &filter.exclude {
                        used_tags.insert(t.as_str());
                    }
                }
                _ => {}
            }
        }
        for st in &shot.spell_triggers {
            if let SpellTrigger::Homing { target_tag, .. } = st {
                used_tags.insert(target_tag.as_str());
            }
        }
    }

    let mut warnings = Vec::new();
    for b in &module.bindings {
        match b.kind {
            kiseki_ir::BindingKind::Asset if !used_assets.contains(b.symbol.as_str()) => {
                warnings.push(DslWarning {
                    line: b.line,
                    message: format!("unused extern asset '{}'", b.symbol),
                });
            }
            kiseki_ir::BindingKind::Anchor if !used_anchors.contains(b.symbol.as_str()) => {
                warnings.push(DslWarning {
                    line: b.line,
                    message: format!("unused extern anchor '{}'", b.symbol),
                });
            }
            _ => {}
        }
    }
    for tag in &module.required_tags {
        if !used_tags.contains(tag.as_str()) {
            warnings.push(DslWarning {
                line: 0,
                message: format!("unused extern tag '{tag}'"),
            });
        }
    }
    warnings
}
