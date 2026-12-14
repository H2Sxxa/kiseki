//! Line-structured declarative `.world` scenario parser and multi-error diagnostics.

use kiseki_core::{AnalyticSolid, Vec3};

use crate::replay::expand_box_deltas;
use crate::{
    CompiledWorld, EntityPath, MAX_VOXEL_BOX_VOLUME, WorldAction, WorldEntitySpec, WorldError,
    WorldEventSpec, WorldSpawnBinding,
};

enum BlockState {
    Root,
    World,
    Entity {
        name: String,
        line: u32,
        path: EntityPath,
        tags: Vec<String>,
    },
    At {
        t: f64,
    },
}

/// Parses `.world` declarative source into a [`CompiledWorld`] or returns the first [`WorldError`].
pub fn parse_world_script(source: &str) -> Result<CompiledWorld, WorldError> {
    parse_world_script_diagnostics(source).map_err(|errs| {
        errs.into_iter()
            .next()
            .unwrap_or_else(|| parse_err(1, "invalid .world script"))
    })
}

/// Parses `.world` declarative source into a [`CompiledWorld`], collecting all line-accurate
/// [`WorldError`] diagnostics across the entire file instead of stopping at the first error.
pub fn parse_world_script_diagnostics(source: &str) -> Result<CompiledWorld, Vec<WorldError>> {
    let mut world = CompiledWorld {
        name: "untitled_world".to_owned(),
        ..Default::default()
    };
    let mut errors: Vec<WorldError> = Vec::new();
    let mut state = BlockState::Root;

    for (idx, raw) in source.lines().enumerate() {
        let line1 = idx + 1;
        let trimmed = strip_comment(raw).trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == "}" {
            close_block(&mut state, &mut world, line1, &mut errors);
            continue;
        }
        match &mut state {
            BlockState::Root => parse_root_line(trimmed, line1, &mut world, &mut state, &mut errors),
            BlockState::World => {
                parse_world_line(trimmed, line1, &mut world, &mut state, &mut errors);
            }
            BlockState::Entity { path, tags, .. } => {
                parse_entity_line(trimmed, line1, path, tags, &mut errors);
            }
            BlockState::At { t } => {
                let t_val = *t;
                match parse_at_action(trimmed, line1) {
                    Ok(action) => world.events.push(WorldEventSpec {
                        line: line1 as u32,
                        t: t_val,
                        action,
                    }),
                    Err(e) => errors.push(e),
                }
            }
        }
    }

    if !matches!(state, BlockState::Root) {
        let last_line = source.lines().count().max(1);
        errors.push(parse_err(last_line, "unclosed '{' block before end of file"));
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    world.events.sort_by(|a, b| a.t.total_cmp(&b.t));
    Ok(world)
}

fn close_block(
    state: &mut BlockState,
    world: &mut CompiledWorld,
    line1: usize,
    errors: &mut Vec<WorldError>,
) {
    match std::mem::replace(state, BlockState::World) {
        BlockState::Entity {
            name,
            line,
            path,
            tags,
        } => {
            world.entities.push(WorldEntitySpec {
                name,
                line,
                path,
                tags,
            });
            *state = BlockState::World;
        }
        BlockState::At { .. } => *state = BlockState::World,
        BlockState::World => *state = BlockState::Root,
        BlockState::Root => {
            *state = BlockState::Root;
            errors.push(parse_err(line1, "unexpected closing brace '}'"));
        }
    }
}

fn parse_root_line(
    trimmed: &str,
    line1: usize,
    world: &mut CompiledWorld,
    state: &mut BlockState,
    errors: &mut Vec<WorldError>,
) {
    if let Some(rest) = trimmed.strip_prefix("world ") {
        let name = rest.trim_end_matches('{').trim().to_owned();
        if name.is_empty() {
            errors.push(parse_err(line1, "expected world identifier after 'world'"));
        } else {
            world.name = name;
        }
        *state = BlockState::World;
    } else {
        errors.push(parse_err(
            line1,
            "expected 'world <name> {' declaration at top level",
        ));
    }
}

fn parse_world_line(
    trimmed: &str,
    line1: usize,
    world: &mut CompiledWorld,
    state: &mut BlockState,
    errors: &mut Vec<WorldError>,
) {
    if let Some(rest) = trimmed.strip_prefix("spawn_origin:") {
        let val = rest.trim();
        if val.starts_with('(') {
            match parse_vec3_f64(val, line1) {
                Ok(p) => world.spawn_binding = WorldSpawnBinding::FixedPos(p),
                Err(e) => errors.push(e),
            }
        } else if !val.is_empty() {
            world.spawn_binding = WorldSpawnBinding::EntityBirth(val.to_owned());
        } else {
            errors.push(parse_err(
                line1,
                "expected 'spawn_origin: (x, y, z)' or 'spawn_origin: <entity>'",
            ));
        }
    } else if let Some(rest) = trimmed.strip_prefix("anchor:") {
        let name = rest.trim();
        if name.is_empty() {
            errors.push(parse_err(line1, "expected entity name after 'anchor:'"));
        } else {
            world.spawn_binding = WorldSpawnBinding::EntityAnchor(name.to_owned());
        }
    } else if let Some(rest) = trimmed.strip_prefix("solid ") {
        match parse_solid_decl(rest, line1) {
            Ok((name, solid)) => world.initial_solids.push((name, solid)),
            Err(e) => errors.push(e),
        }
    } else if let Some(rest) = trimmed.strip_prefix("voxel_box") {
        match parse_box_range(rest, line1) {
            Ok((min, max)) => world.initial_voxels.extend(expand_box_deltas(min, max, true)),
            Err(e) => errors.push(e),
        }
    } else if let Some(rest) = trimmed.strip_prefix("voxel_clear") {
        match parse_box_range(rest, line1) {
            Ok((min, max)) => world
                .initial_voxels
                .extend(expand_box_deltas(min, max, false)),
            Err(e) => errors.push(e),
        }
    } else if let Some(rest) = trimmed.strip_prefix("entity ") {
        let name = rest.trim_end_matches('{').trim().to_owned();
        if name.is_empty() {
            errors.push(parse_err(line1, "expected entity name after 'entity'"));
        } else {
            *state = BlockState::Entity {
                name,
                line: line1 as u32,
                path: EntityPath::Fixed([0.0, 0.9, 0.0]),
                tags: Vec::new(),
            };
        }
    } else if let Some(rest) = trimmed.strip_prefix("at ") {
        let num_str = rest.trim_end_matches('{').trim();
        match num_str.parse::<f64>() {
            Ok(t) if t.is_finite() && t >= 0.0 => *state = BlockState::At { t },
            Ok(_) => {
                errors.push(parse_err(
                    line1,
                    "timestamp in 'at' must be finite and >= 0",
                ));
                *state = BlockState::At { t: 0.0 };
            }
            Err(_) => {
                errors.push(parse_err(
                    line1,
                    format!("invalid timestamp '{num_str}' in 'at'"),
                ));
                *state = BlockState::At { t: 0.0 };
            }
        }
    } else {
        errors.push(parse_err(
            line1,
            format!(
                "unknown world statement '{trimmed}' (expected spawn_origin, anchor, solid, voxel_box, voxel_clear, entity, or at)"
            ),
        ));
    }
}

fn parse_entity_line(
    trimmed: &str,
    line1: usize,
    path: &mut EntityPath,
    tags: &mut Vec<String>,
    errors: &mut Vec<WorldError>,
) {
    if let Some(rest) = trimmed.strip_prefix("pos:") {
        match parse_vec3_f64(rest, line1) {
            Ok(p) => *path = EntityPath::Fixed(p),
            Err(e) => errors.push(e),
        }
    } else if let Some(rest) = trimmed.strip_prefix("arc:") {
        match parse_entity_arc(rest, line1) {
            Ok(arc) => *path = arc,
            Err(e) => errors.push(e),
        }
    } else if let Some(rest) = trimmed.strip_prefix("tag:") {
        for part in rest.split(',') {
            let t_name = part.trim();
            if !t_name.is_empty() {
                tags.push(t_name.to_owned());
            }
        }
    } else {
        errors.push(parse_err(
            line1,
            "expected 'pos: (x, y, z)', 'arc: (...)', or 'tag: <name>, ...'",
        ));
    }
}

fn parse_at_action(trimmed: &str, line: usize) -> Result<WorldAction, WorldError> {
    if let Some(rest) = trimmed.strip_prefix("solid ") {
        let (name, solid) = parse_solid_decl(rest, line)?;
        return Ok(WorldAction::SolidUpsert { name, solid });
    }
    if let Some(rest) = trimmed.strip_prefix("remove ") {
        let name = rest.trim().to_owned();
        if name.is_empty() {
            return Err(parse_err(line, "expected solid name after 'remove'"));
        }
        return Ok(WorldAction::SolidRemove { name });
    }
    if let Some(rest) = trimmed.strip_prefix("voxel_box") {
        let (min, max) = parse_box_range(rest, line)?;
        return Ok(WorldAction::VoxelBox {
            min,
            max,
            solid: true,
        });
    }
    if let Some(rest) = trimmed.strip_prefix("voxel_clear") {
        let (min, max) = parse_box_range(rest, line)?;
        return Ok(WorldAction::VoxelBox {
            min,
            max,
            solid: false,
        });
    }
    if let Some(rest) = trimmed.strip_prefix("split ") {
        let Some((lhs, rhs)) = rest.split_once("->") else {
            return Err(parse_err(
                line,
                "expected 'split nearest(<entity>) -> aim(<entity>, <speed>)'",
            ));
        };
        let source_entity = parse_call_1(lhs.trim(), "nearest", line)?;
        let (aim_entity, speed_str) = parse_call_2(rhs.trim(), "aim", line)?;
        let speed: f64 = speed_str
            .parse()
            .map_err(|_| parse_err(line, format!("invalid split speed '{speed_str}'")))?;
        return Ok(WorldAction::SplitNearestAim {
            source_entity,
            aim_entity,
            speed: speed.max(0.1),
        });
    }
    if let Some(rest) = trimmed.strip_prefix("kill ") {
        let rest = rest.trim();
        if rest.starts_with("radius(") {
            let (entity, rad_str) = parse_call_2(rest, "radius", line)?;
            let radius: f64 = rad_str
                .parse()
                .map_err(|_| parse_err(line, format!("invalid kill radius '{rad_str}'")))?;
            return Ok(WorldAction::KillRadius {
                entity,
                radius: radius.max(0.1),
            });
        }
        if rest.starts_with("nearest(") {
            let entity = parse_call_1(rest, "nearest", line)?;
            return Ok(WorldAction::KillNearest { entity });
        }
        return Err(parse_err(
            line,
            "expected 'kill radius(<entity>, <r>)' or 'kill nearest(<entity>)'",
        ));
    }
    Err(parse_err(
        line,
        format!(
            "unknown action '{trimmed}' inside 'at' block (expected solid, remove, voxel_box, voxel_clear, split, or kill)"
        ),
    ))
}

fn parse_solid_decl(rest: &str, line: usize) -> Result<(String, AnalyticSolid), WorldError> {
    let Some((lhs, rhs)) = rest.split_once('=') else {
        return Err(parse_err(
            line,
            "expected 'solid <name> = box(...) | sphere(...) | capsule(...) | plane(...)'",
        ));
    };
    let name = lhs.trim().to_owned();
    if name.is_empty() {
        return Err(parse_err(line, "missing solid identifier before '='"));
    }
    let expr = rhs.trim();
    let solid = if let Some(inner) = strip_call(expr, "box") {
        parse_box_solid(inner, line)?
    } else if let Some(inner) = strip_call(expr, "sphere") {
        parse_sphere_solid(inner, line)?
    } else if let Some(inner) = strip_call(expr, "capsule") {
        parse_capsule_solid(inner, line)?
    } else if let Some(inner) = strip_call(expr, "plane") {
        parse_plane_solid(inner, line)?
    } else {
        return Err(parse_err(
            line,
            format!("unknown solid primitive '{expr}' (expected box, sphere, capsule, or plane)"),
        ));
    };
    Ok((name, solid))
}

fn parse_box_solid(inner: &str, line: usize) -> Result<AnalyticSolid, WorldError> {
    let segs: Vec<&str> = inner.split(';').map(str::trim).collect();
    if segs.len() != 2 {
        return Err(parse_err(
            line,
            "box expects 2 semicolon-separated points: box(x0, y0, z0; x1, y1, z1)",
        ));
    }
    let a = parse_vec3_f64(&format!("({})", segs[0]), line)?;
    let b = parse_vec3_f64(&format!("({})", segs[1]), line)?;
    Ok(AnalyticSolid::Box {
        min: Vec3::new(a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])),
        max: Vec3::new(a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])),
    })
}

fn parse_sphere_solid(inner: &str, line: usize) -> Result<AnalyticSolid, WorldError> {
    let segs: Vec<&str> = inner.split(';').map(str::trim).collect();
    if segs.len() != 2 {
        return Err(parse_err(
            line,
            "sphere expects center and radius: sphere(cx, cy, cz; radius)",
        ));
    }
    let c = parse_vec3_f64(&format!("({})", segs[0]), line)?;
    let r: f64 = segs[1]
        .parse()
        .map_err(|_| parse_err(line, format!("invalid sphere radius '{}'", segs[1])))?;
    if !r.is_finite() || r <= 0.0 {
        return Err(parse_err(line, "sphere radius must be finite and > 0"));
    }
    Ok(AnalyticSolid::Sphere {
        center: Vec3::new(c[0], c[1], c[2]),
        radius: r,
    })
}

fn parse_capsule_solid(inner: &str, line: usize) -> Result<AnalyticSolid, WorldError> {
    let segs: Vec<&str> = inner.split(';').map(str::trim).collect();
    if segs.len() != 3 {
        return Err(parse_err(
            line,
            "capsule expects 2 endpoints and radius: capsule(ax, ay, az; bx, by, bz; radius)",
        ));
    }
    let a = parse_vec3_f64(&format!("({})", segs[0]), line)?;
    let b = parse_vec3_f64(&format!("({})", segs[1]), line)?;
    let r: f64 = segs[2]
        .parse()
        .map_err(|_| parse_err(line, format!("invalid capsule radius '{}'", segs[2])))?;
    if !r.is_finite() || r <= 0.0 {
        return Err(parse_err(line, "capsule radius must be finite and > 0"));
    }
    Ok(AnalyticSolid::Capsule {
        a: Vec3::new(a[0], a[1], a[2]),
        b: Vec3::new(b[0], b[1], b[2]),
        radius: r,
    })
}

fn parse_plane_solid(inner: &str, line: usize) -> Result<AnalyticSolid, WorldError> {
    let segs: Vec<&str> = inner.split(';').map(str::trim).collect();
    if segs.len() != 2 {
        return Err(parse_err(
            line,
            "plane expects normal and offset: plane(nx, ny, nz; offset)",
        ));
    }
    let n = parse_vec3_f64(&format!("({})", segs[0]), line)?;
    let offset: f64 = segs[1]
        .parse()
        .map_err(|_| parse_err(line, format!("invalid plane offset '{}'", segs[1])))?;
    Ok(AnalyticSolid::Plane {
        normal: Vec3::new(n[0], n[1], n[2]),
        offset,
    })
}

fn strip_call<'a>(expr: &'a str, name: &str) -> Option<&'a str> {
    let rest = expr.strip_prefix(name)?.trim_start();
    rest.strip_prefix('(')?.strip_suffix(')')
}

/// Deterministic FNV-1a 32-bit identifier for a named analytical solid.
pub fn solid_id_from_name(name: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for &b in name.as_bytes() {
        hash ^= u32::from(b);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

fn parse_call_1(expr: &str, name: &str, line: usize) -> Result<String, WorldError> {
    let prefix = format!("{name}(");
    let inner = expr
        .strip_prefix(&prefix)
        .and_then(|s| s.strip_suffix(')'))
        .ok_or_else(|| parse_err(line, format!("expected '{name}(<entity>)'")))?;
    let arg = inner.trim();
    if arg.is_empty() {
        return Err(parse_err(line, format!("missing argument in '{name}(...)'")));
    }
    Ok(arg.to_owned())
}

fn parse_call_2(expr: &str, name: &str, line: usize) -> Result<(String, String), WorldError> {
    let prefix = format!("{name}(");
    let inner = expr
        .strip_prefix(&prefix)
        .and_then(|s| s.strip_suffix(')'))
        .ok_or_else(|| parse_err(line, format!("expected '{name}(<entity>, <value>)'")))?;
    let (a, b) = inner
        .split_once(',')
        .ok_or_else(|| parse_err(line, format!("expected 2 arguments in '{name}(a, b)'")))?;
    Ok((a.trim().to_owned(), b.trim().to_owned()))
}

fn parse_box_range(rest: &str, line: usize) -> Result<([i32; 3], [i32; 3]), WorldError> {
    let Some((lhs, rhs)) = rest.split_once("..") else {
        return Err(parse_err(
            line,
            "expected voxel range '(x0, y0, z0) .. (x1, y1, z1)'",
        ));
    };
    let a = parse_vec3_i32(lhs, line)?;
    let b = parse_vec3_i32(rhs, line)?;
    let min = [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])];
    let max = [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])];
    let count = (max[0] - min[0] + 1) as i64
        * (max[1] - min[1] + 1) as i64
        * (max[2] - min[2] + 1) as i64;
    if count > MAX_VOXEL_BOX_VOLUME {
        return Err(parse_err(
            line,
            format!("voxel box volume {count} exceeds limit ({MAX_VOXEL_BOX_VOLUME})"),
        ));
    }
    Ok((min, max))
}

fn parse_vec3_i32(s: &str, line: usize) -> Result<[i32; 3], WorldError> {
    let inner = s
        .trim()
        .strip_prefix('(')
        .and_then(|v| v.strip_suffix(')'))
        .ok_or_else(|| parse_err(line, "expected '(x, y, z)' integer coordinates"))?;
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    if parts.len() != 3 {
        return Err(parse_err(line, "expected exactly 3 integer coordinates"));
    }
    let x = parts[0]
        .parse()
        .map_err(|_| parse_err(line, format!("invalid i32 '{}'", parts[0])))?;
    let y = parts[1]
        .parse()
        .map_err(|_| parse_err(line, format!("invalid i32 '{}'", parts[1])))?;
    let z = parts[2]
        .parse()
        .map_err(|_| parse_err(line, format!("invalid i32 '{}'", parts[2])))?;
    Ok([x, y, z])
}

fn parse_vec3_f64(s: &str, line: usize) -> Result<[f64; 3], WorldError> {
    let inner = s
        .trim()
        .strip_prefix('(')
        .and_then(|v| v.strip_suffix(')'))
        .ok_or_else(|| parse_err(line, "expected '(x, y, z)' coordinates"))?;
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    if parts.len() != 3 {
        return Err(parse_err(line, "expected exactly 3 coordinates"));
    }
    let x = parts[0]
        .parse()
        .map_err(|_| parse_err(line, format!("invalid f64 '{}'", parts[0])))?;
    let y = parts[1]
        .parse()
        .map_err(|_| parse_err(line, format!("invalid f64 '{}'", parts[1])))?;
    let z = parts[2]
        .parse()
        .map_err(|_| parse_err(line, format!("invalid f64 '{}'", parts[2])))?;
    Ok([x, y, z])
}

fn parse_entity_arc(s: &str, line: usize) -> Result<EntityPath, WorldError> {
    let inner = s
        .trim()
        .strip_prefix('(')
        .and_then(|v| v.strip_suffix(')'))
        .ok_or_else(|| {
            parse_err(
                line,
                "expected 'arc: (cx, cy, cz; radius; start_deg; deg_per_sec)'",
            )
        })?;
    let segs: Vec<&str> = inner.split(';').map(str::trim).collect();
    if segs.len() != 4 {
        return Err(parse_err(
            line,
            "arc requires 4 semicolon-separated parts: center; radius; start_deg; deg_per_sec",
        ));
    }
    let center = parse_vec3_f64(&format!("({})", segs[0]), line)?;
    let radius = segs[1]
        .parse()
        .map_err(|_| parse_err(line, format!("invalid arc radius '{}'", segs[1])))?;
    let start_deg = segs[2]
        .parse()
        .map_err(|_| parse_err(line, format!("invalid start_deg '{}'", segs[2])))?;
    let deg_per_sec = segs[3]
        .parse()
        .map_err(|_| parse_err(line, format!("invalid deg_per_sec '{}'", segs[3])))?;
    Ok(EntityPath::Arc {
        center,
        radius,
        start_deg,
        deg_per_sec,
    })
}

fn strip_comment(line: &str) -> &str {
    line.split("//").next().unwrap_or(line)
}

fn parse_err(line: usize, message: impl Into<String>) -> WorldError {
    WorldError::Parse {
        line,
        message: message.into(),
    }
}
