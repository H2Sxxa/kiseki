//! Top-level `.dmk` v0.2 parser entry point, `EvalEnv`, and `extern { ... }` contract block.

pub(crate) mod behavior;
mod color;
mod const_expr;
mod control;
mod expr;
mod lexer;
mod shapes;
mod shot;
mod timeline;
mod types;
mod values;

use std::collections::HashMap;

use kiseki_ir::{BindingKind, PoseMode};

use crate::ast::{BindingDecl, DmkModule, EmitterDecl, ShotDecl};
use crate::error::DslError;
use crate::parser::behavior::{BehaviorTemplate, parse_behavior_template};
use crate::parser::const_expr::ConstEnv;
use crate::parser::shot::{ShotTemplate, parse_shot_block, try_parse_shot_template};
use crate::parser::timeline::{
    EmitterTemplate, parse_emitter_block, parse_main_block, try_parse_emitter_template,
};
use crate::resolver::ModuleResolver;

pub(crate) use color::{parse_color_or_cycle, parse_f32, parse_f64, parse_u32, parse_vec3};
pub(crate) use lexer::{
    collect_logical_lines, parse_named_block_header, split_top_level, split_top_level_once,
    strip_call,
};
pub(crate) use types::TypeSpec;
pub(crate) use values::{
    ParamDef, bind_template_args, parse_fn_decl, parse_local_let_decl, parse_param_list,
    parse_top_let_decl, resolve_emit_target, resolve_emitter_ref, resolve_shot_expr,
};

/// Mutable compile-time evaluation environment shared across `shot`, `behavior`, `emitter`, and `main`.
pub(crate) struct EvalEnv<'a> {
    pub(crate) shots: &'a mut Vec<ShotDecl>,
    pub(crate) emitters: &'a mut Vec<EmitterDecl>,
    pub(crate) shot_templates: &'a HashMap<String, ShotTemplate>,
    pub(crate) behavior_templates: &'a HashMap<String, BehaviorTemplate>,
    pub(crate) emitter_templates: &'a HashMap<String, EmitterTemplate>,
    pub(crate) bindings: &'a [BindingDecl],
    pub(crate) required_tags: &'a [String],
}

/// Exported compile-time declarations produced by parsing an imported library `.dmk` module.
#[derive(Clone, Debug)]
struct ExportedModule {
    consts: ConstEnv,
    bindings: Vec<BindingDecl>,
    required_tags: Vec<String>,
    shots: Vec<ShotDecl>,
    emitters: Vec<EmitterDecl>,
    shot_templates: HashMap<String, ShotTemplate>,
    behavior_templates: HashMap<String, BehaviorTemplate>,
    emitter_templates: HashMap<String, EmitterTemplate>,
}

struct ModuleLoader<'a> {
    resolver: &'a dyn ModuleResolver,
    cache: HashMap<String, ExportedModule>,
    stack: Vec<String>,
}

impl<'a> ModuleLoader<'a> {
    fn load(
        &mut self,
        from_path: &str,
        import_spec: &str,
        line_no: usize,
    ) -> Result<ExportedModule, DslError> {
        let (resolved_path, source) = self
            .resolver
            .resolve(from_path, import_spec)
            .map_err(|msg| DslError::Parse {
                line: line_no,
                message: format!("failed to resolve import '{import_spec}': {msg}"),
            })?;
        if self.stack.iter().any(|p| p == &resolved_path) {
            let mut chain = self.stack.clone();
            chain.push(resolved_path);
            return Err(DslError::Parse {
                line: line_no,
                message: format!("circular module import detected: {}", chain.join(" -> ")),
            });
        }
        if let Some(cached) = self.cache.get(&resolved_path) {
            return Ok(cached.clone());
        }
        self.stack.push(resolved_path.clone());
        let parsed = parse_dmk_inner(&source, &resolved_path, &HashMap::new(), Some(self), true);
        self.stack.pop();
        let (_, exported) = parsed?;
        self.cache.insert(resolved_path, exported.clone());
        Ok(exported)
    }
}

enum UseTarget {
    Wildcard,
    Symbols(Vec<String>),
}

fn parse_use_stmt(text: &str, line: usize) -> Result<(UseTarget, String), DslError> {
    let rest = text
        .strip_prefix("use ")
        .map(str::trim)
        .ok_or_else(|| DslError::Parse {
            line,
            message: format!("expected 'use <sym | {{ a, b }} | *> from \"./path\"', found '{text}'"),
        })?;
    let (lhs, rhs) = rest.rsplit_once(" from ").ok_or_else(|| DslError::Parse {
        line,
        message: format!("expected 'from \"./path\"' in use statement '{text}'"),
    })?;
    let path_str = rhs
        .trim()
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .ok_or_else(|| DslError::Parse {
            line,
            message: format!("module path in 'use' must be a double-quoted string, found '{}'", rhs.trim()),
        })?;
    if path_str.is_empty() {
        return Err(DslError::Parse {
            line,
            message: "module path in 'use' cannot be empty".to_owned(),
        });
    }
    let lhs = lhs.trim();
    let target = if lhs == "*" {
        UseTarget::Wildcard
    } else if let Some(inner) = lhs.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
        let mut syms = Vec::new();
        for raw in split_top_level(inner, ',') {
            let s = raw.trim();
            if s.is_empty() {
                continue;
            }
            if !is_valid_ident(s) {
                return Err(DslError::Parse {
                    line,
                    message: format!("invalid imported symbol '{s}' in use statement"),
                });
            }
            syms.push(s.to_owned());
        }
        if syms.is_empty() {
            return Err(DslError::Parse {
                line,
                message: "empty symbol list in 'use { ... }'".to_owned(),
            });
        }
        UseTarget::Symbols(syms)
    } else if is_valid_ident(lhs) {
        UseTarget::Symbols(vec![lhs.to_owned()])
    } else {
        return Err(DslError::Parse {
            line,
            message: format!(
                "invalid use target '{lhs}' (expected identifier, '{{ a, b }}', or '*')"
            ),
        });
    };
    Ok((target, path_str.to_owned()))
}

fn is_valid_ident(s: &str) -> bool {
    !s.is_empty()
        && s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Parses a `.dmk` source string into a [`DmkModule`] AST.
pub fn parse_dmk(source: &str) -> Result<DmkModule, DslError> {
    parse_dmk_with_params(source, &HashMap::new())
}

/// Parses a `.dmk` source string into a [`DmkModule`] AST with optional runtime overrides
/// for `main(...)` parameters.
pub fn parse_dmk_with_params(
    source: &str,
    param_overrides: &HashMap<String, f64>,
) -> Result<DmkModule, DslError> {
    let (module, _) = parse_dmk_inner(source, "<memory>.dmk", param_overrides, None, false)?;
    Ok(module)
}

/// Parses a `.dmk` source string with relative `use ... from "./..."` module resolution.
pub fn parse_dmk_with_resolver(
    source: &str,
    current_path: &str,
    param_overrides: &HashMap<String, f64>,
    resolver: &dyn ModuleResolver,
) -> Result<DmkModule, DslError> {
    let mut loader = ModuleLoader {
        resolver,
        cache: HashMap::new(),
        stack: vec![current_path.replace('\\', "/")],
    };
    let (module, _) =
        parse_dmk_inner(source, current_path, param_overrides, Some(&mut loader), false)?;
    Ok(module)
}

fn parse_dmk_inner(
    source: &str,
    current_path: &str,
    param_overrides: &HashMap<String, f64>,
    mut loader: Option<&mut ModuleLoader<'_>>,
    is_library: bool,
) -> Result<(DmkModule, ExportedModule), DslError> {
    let logical = collect_logical_lines(source);
    let lines: Vec<(usize, &str)> = logical.iter().map(|(ln, s)| (*ln, s.as_str())).collect();

    let mut idx = 0;
    let mut consts = ConstEnv::new();
    let mut bindings = Vec::new();
    let mut required_tags = Vec::new();
    let mut shots = Vec::new();
    let mut emitters = Vec::new();
    let mut shot_templates: HashMap<String, ShotTemplate> = HashMap::new();
    let mut behavior_templates: HashMap<String, BehaviorTemplate> = HashMap::new();
    let mut emitter_templates: HashMap<String, EmitterTemplate> = HashMap::new();
    let mut main_decl = None;
    let mut pending_pose: Option<(usize, PoseMode)> = None;

    while idx < lines.len() {
        let (line_no, text) = lines[idx];
        if text.is_empty() {
            idx += 1;
            continue;
        }

        if let Some(pose_args) = strip_call(text, "@pose") {
            if pending_pose.is_some() {
                return Err(DslError::Parse {
                    line: line_no,
                    message: "duplicate '@pose(...)' annotation before 'main'".to_owned(),
                });
            }
            let pose = match pose_args.trim() {
                "look" => PoseMode::Look,
                "horizontal" => PoseMode::Horizontal,
                "world" => PoseMode::World,
                other => {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: format!(
                            "unknown pose mode '{other}' in @pose(...) (expected 'look', 'horizontal', or 'world')"
                        ),
                    });
                }
            };
            pending_pose = Some((line_no, pose));
            idx += 1;
            continue;
        }

        if let Some((ann_line, _)) = pending_pose
            && !(text == "main {" || text.starts_with("main(") || text.starts_with("main "))
        {
            return Err(DslError::Parse {
                line: ann_line,
                message: "'@pose(...)' annotation must immediately precede 'main'".to_owned(),
            });
        }

        if text.starts_with("use ") {
            let (target, import_spec) = parse_use_stmt(text, line_no)?;
            let mod_loader = loader.as_deref_mut().ok_or_else(|| DslError::Parse {
                line: line_no,
                message: format!(
                    "cannot resolve 'use ... from \"{import_spec}\"' without a module resolver (compile via file or workspace)"
                ),
            })?;
            let exported = mod_loader.load(current_path, &import_spec, line_no)?;
            // Merge extern bindings & required tags from imported modules without duplicates.
            for b in exported.bindings {
                if !bindings
                    .iter()
                    .any(|e: &BindingDecl| e.kind == b.kind && e.symbol == b.symbol)
                {
                    bindings.push(b);
                }
            }
            for tag in exported.required_tags {
                if !required_tags.iter().any(|t| t == &tag) {
                    required_tags.push(tag);
                }
            }
            match target {
                UseTarget::Wildcard => {
                    for (k, v) in exported.consts {
                        consts.entry(k).or_insert(v);
                    }
                    for s in exported.shots {
                        if !shots.iter().any(|e: &ShotDecl| e.name == s.name) {
                            shots.push(s);
                        }
                    }
                    for e in exported.emitters {
                        if !emitters.iter().any(|x: &EmitterDecl| x.name == e.name) {
                            emitters.push(e);
                        }
                    }
                    for (k, v) in exported.shot_templates {
                        shot_templates.entry(k).or_insert(v);
                    }
                    for (k, v) in exported.behavior_templates {
                        behavior_templates.entry(k).or_insert(v);
                    }
                    for (k, v) in exported.emitter_templates {
                        emitter_templates.entry(k).or_insert(v);
                    }
                }
                UseTarget::Symbols(syms) => {
                    // Bring along anonymous synthesized helper shots/emitters so imported
                    // composite shots/emitters remain self-contained.
                    for s in &exported.shots {
                        if s.name.starts_with("__")
                            && !shots.iter().any(|e: &ShotDecl| e.name == s.name)
                        {
                            shots.push(s.clone());
                        }
                    }
                    for e in &exported.emitters {
                        if e.name.starts_with("__")
                            && !emitters.iter().any(|x: &EmitterDecl| x.name == e.name)
                        {
                            emitters.push(e.clone());
                        }
                    }
                    for sym in syms {
                        let mut found = false;
                        if let Some(val) = exported.consts.get(&sym) {
                            consts.insert(sym.clone(), val.clone());
                            found = true;
                        }
                        if let Some(s) = exported.shots.iter().find(|s| s.name == sym) {
                            if !shots.iter().any(|e: &ShotDecl| e.name == s.name) {
                                shots.push(s.clone());
                            }
                            found = true;
                        }
                        if let Some(e) = exported.emitters.iter().find(|e| e.name == sym) {
                            if !emitters.iter().any(|x: &EmitterDecl| x.name == e.name) {
                                emitters.push(e.clone());
                            }
                            // Also import any shots referenced by this emitter's emissions.
                            for em in &e.emissions {
                                for branch_shot in &em.branches {
                                    if let Some(ref_shot) =
                                        exported.shots.iter().find(|s| &s.name == branch_shot)
                                        && !shots.iter().any(|x: &ShotDecl| x.name == ref_shot.name)
                                    {
                                        shots.push(ref_shot.clone());
                                    }
                                }
                            }
                            found = true;
                        }
                        if let Some(t) = exported.shot_templates.get(&sym) {
                            shot_templates.insert(sym.clone(), t.clone());
                            found = true;
                        }
                        if let Some(t) = exported.behavior_templates.get(&sym) {
                            behavior_templates.insert(sym.clone(), t.clone());
                            found = true;
                        }
                        if let Some(t) = exported.emitter_templates.get(&sym) {
                            emitter_templates.insert(sym.clone(), t.clone());
                            found = true;
                        }
                        if !found {
                            return Err(DslError::Parse {
                                line: line_no,
                                message: format!(
                                    "symbol '{sym}' not found in imported module '{import_spec}'"
                                ),
                            });
                        }
                    }
                }
            }
            idx += 1;
        } else if text == "extern {" || text.starts_with("extern ") {
            let (parsed_bindings, parsed_tags, next_idx) = parse_extern_block(&lines, idx)?;
            bindings.extend(parsed_bindings);
            required_tags.extend(parsed_tags);
            idx = next_idx;
        } else if text.starts_with("import ") {
            return Err(DslError::Parse {
                line: line_no,
                message: "'import <asset|anchor|tag|param>' was removed in v0.2; use 'extern { asset { ... } anchor { ... } tag { ... } }' and 'main(param = default)'"
                    .to_owned(),
            });
        } else if let Some(rest) = text.strip_prefix("fn ") {
            parse_fn_decl(rest.trim(), line_no, &mut consts)?;
            idx += 1;
        } else if let Some(rest) = text.strip_prefix("let ") {
            let mut env = EvalEnv {
                shots: &mut shots,
                emitters: &mut emitters,
                shot_templates: &shot_templates,
                behavior_templates: &behavior_templates,
                emitter_templates: &emitter_templates,
                bindings: &bindings,
                required_tags: &required_tags,
            };
            parse_top_let_decl(rest.trim(), line_no, &mut consts, &mut env)?;
            idx += 1;
        } else if text.starts_with("shot ") {
            if let Some((tmpl, next_idx)) = try_parse_shot_template(&lines, idx)? {
                if shot_templates.contains_key(&tmpl.name) {
                    return Err(DslError::DuplicateShot {
                        name: tmpl.name,
                        line: line_no,
                    });
                }
                shot_templates.insert(tmpl.name.clone(), tmpl);
                idx = next_idx;
            } else {
                let mut env = EvalEnv {
                    shots: &mut shots,
                    emitters: &mut emitters,
                    shot_templates: &shot_templates,
                    behavior_templates: &behavior_templates,
                    emitter_templates: &emitter_templates,
                    bindings: &bindings,
                    required_tags: &required_tags,
                };
                let (parsed, next_idx) =
                    parse_shot_block(&lines, idx, None, &consts, &mut env)?;
                shots.push(parsed);
                idx = next_idx;
            }
        } else if text.starts_with("behavior ") {
            let (tmpl, next_idx) = parse_behavior_template(&lines, idx)?;
            if behavior_templates.contains_key(&tmpl.name) {
                return Err(DslError::DuplicateBehavior {
                    name: tmpl.name,
                    line: line_no,
                });
            }
            behavior_templates.insert(tmpl.name.clone(), tmpl);
            idx = next_idx;
        } else if text.starts_with("emitter ") {
            if let Some((tmpl, next_idx)) = try_parse_emitter_template(&lines, idx)? {
                if emitter_templates.contains_key(&tmpl.name) {
                    return Err(DslError::DuplicateEmitter {
                        name: tmpl.name,
                        line: line_no,
                    });
                }
                emitter_templates.insert(tmpl.name.clone(), tmpl);
                idx = next_idx;
            } else {
                let mut env = EvalEnv {
                    shots: &mut shots,
                    emitters: &mut emitters,
                    shot_templates: &shot_templates,
                    behavior_templates: &behavior_templates,
                    emitter_templates: &emitter_templates,
                    bindings: &bindings,
                    required_tags: &required_tags,
                };
                let (parsed, next_idx) =
                    parse_emitter_block(&lines, idx, None, &consts, &mut env)?;
                emitters.push(parsed);
                idx = next_idx;
            }
        } else if text == "main {" || text.starts_with("main(") || text.starts_with("main ") {
            if is_library {
                // Skip `main` when importing a file as a library module.
                let close_idx = crate::parser::control::find_matching_brace(&lines, idx)?;
                pending_pose = None;
                idx = close_idx + 1;
                continue;
            }
            if main_decl.is_some() {
                return Err(DslError::DuplicateMain { line: line_no });
            }
            let pose = pending_pose.take().map_or(PoseMode::Look, |(_, p)| p);
            let mut env = EvalEnv {
                shots: &mut shots,
                emitters: &mut emitters,
                shot_templates: &shot_templates,
                behavior_templates: &behavior_templates,
                emitter_templates: &emitter_templates,
                bindings: &bindings,
                required_tags: &required_tags,
            };
            let (parsed_main, param_bindings, next_idx) =
                parse_main_block(&lines, idx, pose, &consts, param_overrides, &mut env)?;
            bindings.extend(param_bindings);
            main_decl = Some(parsed_main);
            idx = next_idx;
        } else if text.starts_with("pattern ") {
            return Err(DslError::Parse {
                line: line_no,
                message: "'pattern <name> { ... }' was removed in v0.2; use '@pose(...) main(...) { ... }'"
                    .to_owned(),
            });
        } else {
            return Err(DslError::Parse {
                line: line_no,
                message: format!("unexpected top-level declaration: '{text}'"),
            });
        }
    }

    if let Some((ann_line, _)) = pending_pose {
        return Err(DslError::Parse {
            line: ann_line,
            message: "dangling '@pose(...)' annotation without a following 'main' block".to_owned(),
        });
    }

    let exported = ExportedModule {
        consts,
        bindings: bindings.clone(),
        required_tags: required_tags.clone(),
        shots: shots.clone(),
        emitters: emitters.clone(),
        shot_templates,
        behavior_templates,
        emitter_templates,
    };
    let module = DmkModule {
        bindings,
        required_tags,
        shots,
        emitters,
        main: main_decl,
    };
    Ok((module, exported))
}

/// Parses `extern { asset { ... } anchor { ... } material { ... } tag { ... } }`.
fn parse_extern_block(
    lines: &[(usize, &str)],
    start_idx: usize,
) -> Result<(Vec<BindingDecl>, Vec<String>, usize), DslError> {
    let (header_line, header) = lines[start_idx];
    if header.trim() != "extern {" {
        return Err(DslError::Parse {
            line: header_line,
            message: format!("expected 'extern {{' block, found '{header}'"),
        });
    }

    let mut bindings = Vec::new();
    let mut tags = Vec::new();
    let mut idx = start_idx + 1;
    let mut closed = false;

    while idx < lines.len() {
        let (line_no, text) = lines[idx];
        if text.is_empty() {
            idx += 1;
            continue;
        }
        if text == "}" {
            closed = true;
            idx += 1;
            break;
        }
        let (kind_str, _) = text
            .split_once(|c: char| c.is_whitespace() || c == '{')
            .ok_or_else(|| DslError::Parse {
                line: line_no,
                message: format!(
                    "expected 'asset {{ ... }}', 'anchor {{ ... }}', 'material {{ ... }}', or 'tag {{ ... }}' inside extern block, found '{text}'"
                ),
            })?;
        let after_brace_head = text[kind_str.len()..].trim();
        let (entries, next_idx) =
            collect_brace_csv_entries(lines, idx, line_no, kind_str, after_brace_head)?;

        if entries.is_empty() {
            return Err(DslError::Parse {
                line: line_no,
                message: format!("empty '{kind_str}' section inside extern block"),
            });
        }

        if kind_str == "tag" {
            for (ln, entry) in entries {
                if entry.contains('=') || entry.split_whitespace().count() != 1 {
                    return Err(DslError::Parse {
                        line: ln,
                        message: format!("invalid tag name '{entry}' inside extern tag"),
                    });
                }
                tags.push(entry);
            }
        } else {
            let kind = match kind_str {
                "asset" => BindingKind::Asset,
                "anchor" => BindingKind::Anchor,
                "material" => BindingKind::Material,
                "param" | "parameter" => {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: "runtime parameters belong in 'main(name = default)', not in 'extern'"
                            .to_owned(),
                    });
                }
                other => {
                    return Err(DslError::Parse {
                        line: line_no,
                        message: format!(
                            "unknown extern section '{other}' (expected 'asset', 'anchor', 'material', or 'tag')"
                        ),
                    });
                }
            };
            for (ln, entry) in entries {
                if entry.contains('=') || entry.split_whitespace().count() != 1 {
                    return Err(DslError::Parse {
                        line: ln,
                        message: format!("invalid extern {kind_str} symbol '{entry}'"),
                    });
                }
                bindings.push(BindingDecl {
                    line: ln,
                    kind,
                    symbol: entry,
                    required: true,
                    default_value: None,
                });
            }
        }
        idx = next_idx;
    }

    if !closed {
        return Err(DslError::Parse {
            line: header_line,
            message: "unclosed 'extern {' block".to_owned(),
        });
    }

    Ok((bindings, tags, idx))
}

fn collect_brace_csv_entries(
    lines: &[(usize, &str)],
    start_idx: usize,
    header_line: usize,
    kind_str: &str,
    after_kind: &str,
) -> Result<(Vec<(usize, String)>, usize), DslError> {
    let mut entries = Vec::new();
    let mut next_idx = start_idx + 1;

    let Some(after_brace) = after_kind.strip_prefix('{') else {
        return Err(DslError::Parse {
            line: header_line,
            message: format!("expected '{kind_str} {{ ... }}' inside extern block"),
        });
    };

    if let Some(inner) = after_brace.strip_suffix('}') {
        push_csv_items(inner, header_line, &mut entries);
        return Ok((entries, next_idx));
    }

    push_csv_items(after_brace.trim(), header_line, &mut entries);
    let mut closed = false;
    while next_idx < lines.len() {
        let (ln, text) = lines[next_idx];
        next_idx += 1;
        if text.is_empty() {
            continue;
        }
        if let Some(before) = text.strip_suffix('}') {
            push_csv_items(before, ln, &mut entries);
            closed = true;
            break;
        }
        push_csv_items(text, ln, &mut entries);
    }
    if !closed {
        return Err(DslError::Parse {
            line: header_line,
            message: format!("unclosed '{kind_str} {{ ... }}' section inside extern block"),
        });
    }
    Ok((entries, next_idx))
}

fn push_csv_items(slice: &str, line_no: usize, out: &mut Vec<(usize, String)>) {
    for item in slice.split(',') {
        let t = item.trim();
        if !t.is_empty() {
            out.push((line_no, t.to_string()));
        }
    }
}

/// Binds positional and named (`key: value`) arguments according to a primitive's canonical
/// parameter order (Python / Kotlin style: positional arguments first, then optional named
/// arguments in any order).
pub(crate) fn bind_call_args<'a>(
    args: &[&'a str],
    param_order: &[&'static str],
    callee: &str,
    line: usize,
) -> Result<Vec<(&'a str, &'a str)>, DslError> {
    let mut out: Vec<(&'a str, &'a str)> = Vec::with_capacity(args.len());
    let mut seen_named = false;
    for (idx, raw) in args.iter().enumerate() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((k, v)) = split_top_level_once(trimmed, ':') {
            seen_named = true;
            let key = k.trim();
            if key.is_empty() {
                return Err(DslError::Parse {
                    line,
                    message: format!("empty parameter name in {callee}(...)"),
                });
            }
            out.push((key, v.trim()));
        } else {
            if seen_named {
                return Err(DslError::Parse {
                    line,
                    message: format!(
                        "positional argument '{trimmed}' cannot follow a named argument in {callee}(...)"
                    ),
                });
            }
            let Some(&param_name) = param_order.get(idx) else {
                return Err(DslError::Parse {
                    line,
                    message: format!(
                        "too many positional arguments in {callee}(...) (expected at most {})",
                        param_order.len()
                    ),
                });
            };
            out.push((param_name, trimmed));
        }
    }
    Ok(out)
}
