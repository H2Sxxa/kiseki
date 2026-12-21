# Kiseki `.world` Scenario & Entity Guide

A `.world` file describes the arena, moving entities, tag assignments, terrain barriers, and replay events independently from `.dmk` spell cards.

## 1. Basic Structure

```world
world my_arena {
    spawn_origin: boss_0

    entity boss_0 {
        pos: (0.0, 0.9, 0.0)
        tag: living, caster
    }

    entity player_0 {
        arc: (center: (0.0, 0.9, 0.0), radius: 5.0, angle: 0.0, omega: 34.0)
        tag: living, player
    }
}
```

## 2. Entities, Trajectories & Anchors
- Every `entity <name>` is **automatically registered as a named anchor** (`BindingKind::Anchor`) for `.dmk` files that declare `import anchor { <name> }`.
- `spawn_origin: <entity_name>` sets the default origin for all shots using `attach: spawn` (default) or `attach: follow`.
- Entity motion primitives:
  - `pos: (x, y, z)` — stationary entity
  - `arc: (center: (cx, cy, cz), radius: r, angle: deg, omega: deg)` — orbiting entity

## 3. Tags & Friend/Foe Identification
- Assign comma-separated tags on entities: `tag: living, caster` or `tag: living, player`.
- `.dmk` spells query tags via `import tag { ... }` and boolean expressions:
  - `living & !caster` — matches all living entities except the caster (works cleanly in crowded arenas with many mobs!).
  - `player` — targets player-tagged entities for `aim: player, <speed>`.

## 4. Terrain Barriers (Voxels & Analytic Solids)
`.world` scenarios can define SDF terrain barriers that clamp projectile lifetimes (`t_wall`) deterministically:

```world
    voxel (3, 1, 0)
    solid pillar_0 {
        solid wall_0 = box((2.5, 0.0, -0.5), (3.5, 3.0, 0.5))
    }
```

## 5. Pairing `.dmk` and `.world`
- Put `// @world <world_name>` near the top of your `.dmk` file so Kiseki Studio automatically binds the matching `assets/worlds/<world_name>.world`.
- Or override the active world in Studio via the UI or the `studio_open_scene` MCP tool.
