# Kiseki `.world` Scenario & Entity Guide

A `.world` file describes the arena, moving entities, tag assignments, analytical/voxel terrain barriers, and chronological `ReplayLog` events independently from `.dmk` spell cards.

> **Strict `.world` Syntax Rule**: No semicolons (`;`) anywhere. Vectors are `(x, y, z)` and arguments are comma-separated.

---

## 1. Complete Arena Structure

```world
world arena_demo {
    // Default spell origin: fixed `(x, y, z)` or entity name (`spawn_origin:` or live `anchor:`)
    spawn_origin: boss_0

    // Static analytical 3D SDF colliders (non-voxel, exact f64)
    solid east_pillar = box((3.0, 0.0, -1.2), (3.8, 2.4, 1.2))
    solid west_dome = sphere((-2.8, 1.2, 0.0), radius: 1.0)
    solid floor = plane((0.0, 1.0, 0.0), offset: 0.0)

    // Optional voxel terrain box range `(x0, y0, z0) .. (x1, y1, z1)`
    voxel_box (4, 0, -2) .. (4, 2, 2)

    // Analytical f64 entities (automatically registered as named anchors & tag holders)
    entity boss_0 {
        pos: (0.0, 0.9, 0.0)
        tag: living, caster
    }

    entity player_0 {
        arc: (center: (0.0, 0.9, 0.0), radius: 5.0, angle: 0.0, omega: 34.0)
        tag: living, player
    }

    // Chronological HostEvents compiled into ReplayLog
    at 1.60 {
        solid north_gate = capsule((-1.6, 1.4, -3.0), (1.6, 1.4, -3.0), radius: 0.45)
    }
    at 2.40 {
        split nearest(player_0) -> aim(player_0, 6.5)
    }
    at 3.60 {
        kill radius(player_0, 2.6)
    }
    at 5.20 {
        remove north_gate
    }
}
```

---

## 2. Entities, Trajectories & Anchors
- `spawn_origin: (x, y, z)` or `spawn_origin: <entity>`: sets birth-sampled emission origin for `.dmk` shots using default/`attach: spawn`.
- `anchor: <entity>`: attaches all default shots continuously to `<entity>`'s live transform.
- Every `entity <name>` is **automatically registered as a named anchor** (`BindingKind::Anchor`) for `.dmk` files declaring `extern { anchor { <name> } }`.
- Supported entity motion fields:
  - `pos: (x, y, z)` — stationary entity
  - `arc: (center: (cx, cy, cz), radius: r, angle: deg, omega: deg)` — closed-form orbiting entity (`center`, `angle`, `omega` default to `0.0`)
  - `tag: tag1, tag2` — comma-separated logical tags queried by `.dmk` `extern { tag { ... } }`

---

## 3. Analytical Solids & Voxel Terrain
All `solid` declarations work both at `world` root and inside `at <t> { ... }`:
- `solid <name> = box((x0, y0, z0), (x1, y1, z1))` (or `min:` / `max:`)
- `solid <name> = sphere((cx, cy, cz), radius: r)` (or `center:` / `radius:`)
- `solid <name> = capsule((ax, ay, az), (bx, by, bz), radius: r)` (or `start:` / `end:` / `radius:`)
- `solid <name> = plane((nx, ny, nz), offset: d)` (or `normal:` / `offset:`)
- `voxel_box (x0, y0, z0) .. (x1, y1, z1)` / `voxel_clear (x0, y0, z0) .. (x1, y1, z1)`

---

## 4. Timed `at <t> { ... }` Actions
- `solid <name> = ...` — upsert an analytical solid collider at time `t`
- `remove <name>` — remove a named analytical solid at time `t`
- `voxel_box ...` / `voxel_clear ...` — batch voxel terrain edits at time `t`
- `split nearest(<entity>) -> aim(<entity>, <speed>)` — re-aim nearest bullet
- `kill radius(<entity>, <r>)` / `kill nearest(<entity>)` — terminate bullets

---

## 5. Pairing `.dmk` and `.world`
- Put `// @world <world_name>` near the top of your `.dmk` file so Kiseki Studio automatically pairs `<world_name>.world` from your workspace.
- Validate with `validate_world` and simulate with `inspect_spell(dmk_source, world_source)`.
