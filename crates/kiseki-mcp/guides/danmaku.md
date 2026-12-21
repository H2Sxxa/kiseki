# Kiseki Danmaku Shapes, Colors & Classic Patterns

## 1. Built-in `@atlas` Asset Catalog (0..=13)

Declare any of these in `import asset { ... }` in your `.dmk` file. Studio resolves them automatically:

| Atlas ID | Symbol | 3D Mesh (`mesh3d`) | 2D SDF (`billboard`) | Best Used For |
| :--- | :--- | :--- | :--- | :--- |
| `0` | `orb` | UV Sphere | Crisp orb | Classic small/medium round bullets |
| `1` | `orb_glow` | UV Sphere | Soft glowing orb | Energy spheres, multi-color waves |
| `2` | `star_5` | 3D 5-point Star | 5-point SDF star | Marisa-style star barrages |
| `3` | `diamond` | 3D Faceted Diamond | Diamond crystal | Ice shards, crystal needles |
| `4` | `energy_ring` | 3D Ring billboard | Glowing halo ring | Charge telegraph / magic circles |
| `5` | `sparkle_4` | 3D Faceted Diamond | 4-point sparkle | Secondary dust / glitter |
| `6` | `beam_rainbow` | 3D Capsule Beam | Rainbow spectral beam | Master Spark / prismatic beams |
| `7` | `beam_laser` | 3D Capsule Beam | Bright core laser | Standard straight/sweeping lasers |
| `8` | `beam_solid` | 3D Capsule Beam | Monochrome solid beam | Clean single-color geometric beams |
| `9` | `rice` | 3D Teardrop Rice | Directional rice pellet | Fast dense streams, fireworks |
| `10` | `amulet` | 3D Beveled Ofuda | Rectangular talisman | Reimu/Sakuya cards, time-stop knives |
| `11` | `butterfly` | 3D Swept-wing Butterfly | Twin-wing butterfly | Yuyuko-style graceful aimed fans |
| `12` | `heart` | 3D Sculpted Heart | Heart silhouette | Parent burst shells, slow heavy orbs |
| `13` | `crescent` | 3D Curved Crescent | Crescent moon blade | Sweeping arcs, secondary burst rings |

### Directional Alignment
Shapes `9..=13` (`rice`, `amulet`, `butterfly`, `heart`, `crescent`) automatically orient nose-first along each bullet's instantaneous 3D velocity tangent exported by `kiseki-render`.

## 2. Closed-Form Color Cycling (`color_cycle`)

Evaluated in `O(1)` at any timestamp `t` (fully scrubbable):

```dmk
// Smooth rainbow / gradient blend at 1.2 Hz
color_cycle: [rgb(46, 224, 255), rgb(250, 82, 209), rgb(255, 219, 64)], freq: 1.2, mode: smooth

// High-frequency warning strobe at 12 Hz
color_cycle: [hex("#FF1F1F"), hex("#FFF52E")], freq: 12.0, mode: step
```

## 3. Classic Touhou Pattern Recipes
- **Odd/Even Aimed Fan**: `repeat 5 fan(spread: 40.0, ...)` (odd: forces dodging sideways) or `repeat 4 fan(...)` (even: safe center gap) combined with `aim: player, <speed>`.
- **Time-Stop Freeze & Dash (Sakuya)**: `on time(0.75) { speed_scale: 0.0; color: ... }` followed by `on time(1.75) { speed_scale: 1.65 }`.
- **1-to-N Spherical Firework**: Launch slow `heart` shells via `sphere(...)`, then `on time(0.95): burst(child_sphere_emitter)`.
- **Proximity Slowdown & Warning (Sentinel)**: `on enter(living & !caster, 2.8) { speed_scale: 0.24; color_cycle: [hex("#FF1F1F"), hex("#FFF52E")], freq: 12.0, mode: step; emissive: 3.0 }` + `on exit(...) { reset }`.
- **Master Spark Beam**: `sdf: capsule((0.0, 0.0, 0.0), (18.0, 0.0, 0.0), radius: 1.1)` with `asset: beam_rainbow` (or `beam_laser` / `beam_solid`).
