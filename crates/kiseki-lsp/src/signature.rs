//! LSP `textDocument/signatureHelp` support for `.dmk` files.
//!
//! Reuses `completion_context::find_active_call` and the `catalog` registry so built-in
//! primitives (`emit`, `linear`, `ring`, `homing`, math builtins, ...) and user-defined
//! `fn` / `shot` / `behavior` / `emitter` templates automatically display active parameter hints.

use lsp_types::{
    Documentation, ParameterInformation, ParameterLabel, Position, SignatureHelp,
    SignatureInformation,
};

use crate::catalog::find_call;
use crate::completion_context::find_active_call;
use crate::tokens::LanguageKind;

/// Computes LSP `SignatureHelp` at `position` inside `.dmk` `source`.
pub fn signature_help_dmk(source: &str, position: Position) -> Option<SignatureHelp> {
    let (active, scope) = find_active_call(source, position)?;

    // 1. Built-in catalog primitive (`linear`, `arc`, `ring`, `emit`, `hsv`, `homing`, ...).
    if let Some(spec) = find_call(LanguageKind::Dmk, &active.callee) {
        let mut params: Vec<ParameterInformation> = Vec::new();
        for seg in spec.positional {
            for p in *seg {
                params.push(ParameterInformation {
                    label: ParameterLabel::Simple(p.name.to_owned()),
                    documentation: (!p.desc.is_empty())
                        .then(|| Documentation::String(p.desc.to_owned())),
                });
            }
        }
        for p in spec.named {
            if !params.iter().any(|existing| match &existing.label {
                ParameterLabel::Simple(s) => s == p.name,
                ParameterLabel::LabelOffsets(_) => false,
            }) {
                params.push(ParameterInformation {
                    label: ParameterLabel::Simple(format!("{}: {}", p.name, p.default)),
                    documentation: (!p.desc.is_empty())
                        .then(|| Documentation::String(p.desc.to_owned())),
                });
            }
        }

        let active_param = if let Some(ref key) = active.current_key {
            params.iter().position(|p| match &p.label {
                ParameterLabel::Simple(s) => {
                    s == key || s.starts_with(&format!("{key}:"))
                }
                ParameterLabel::LabelOffsets(_) => false,
            })
        } else if !params.is_empty() {
            Some(active.arg_index.min(params.len() - 1))
        } else {
            None
        };

        return Some(SignatureHelp {
            signatures: vec![SignatureInformation {
                label: spec.display_signature(),
                documentation: Some(Documentation::String(spec.summary.to_owned())),
                parameters: (!params.is_empty()).then_some(params),
                active_parameter: active_param.map(|i| i as u32),
            }],
            active_signature: Some(0),
            active_parameter: active_param.map(|i| i as u32),
        });
    }

    // 2. User-defined `fn`, `shot`, `behavior`, or `emitter` with parameters.
    let user_decl = scope
        .fns
        .iter()
        .chain(scope.shots.iter())
        .chain(scope.behaviors.iter())
        .chain(scope.emitters.iter())
        .find(|d| d.name == active.callee)?;

    let params: Vec<ParameterInformation> =
        split_top_level_params(user_decl.params.as_deref().unwrap_or(""))
            .into_iter()
            .map(|p| ParameterInformation {
                label: ParameterLabel::Simple(p.to_owned()),
                documentation: None,
            })
            .collect();

    let active_param = if let Some(ref key) = active.current_key {
        params.iter().position(|p| match &p.label {
            ParameterLabel::Simple(s) => {
                let lhs = s.split('=').next().unwrap_or(s);
                lhs.split(':').next().unwrap_or(lhs).trim() == key
            }
            ParameterLabel::LabelOffsets(_) => false,
        })
    } else if !params.is_empty() {
        Some(active.arg_index.min(params.len() - 1))
    } else {
        None
    };

    Some(SignatureHelp {
        signatures: vec![SignatureInformation {
            label: user_decl.header.clone(),
            documentation: None,
            parameters: (!params.is_empty()).then_some(params),
            active_parameter: active_param.map(|i| i as u32),
        }],
        active_signature: Some(0),
        active_parameter: active_param.map(|i| i as u32),
    })
}

fn split_top_level_params(params: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in params.char_indices() {
        match ch {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                let part = params[start..idx].trim();
                if !part.is_empty() {
                    out.push(part);
                }
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = params[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}
