# Kiseki Danmaku Shapes, Visual Craft & Pattern Recipes

Great 3D danmaku is **readable, volumetric, rhythmic, and layered** — not just a flat horizontal ring of identical white spheres.

---

## 1. Built-in 3D Asset Catalog (0..=18)

Declare any of these in `extern { asset { ... } }` (Studio and `kiseki-mc` resolve them automatically):

| Atlas ID | Symbol | 3D Geometry | Best Used For |
| :--- | :--- | :--- | :--- |
| `0` | `orb` | UV Sphere | Classic small/medium round bullets |
| `1` | `orb_glow` | Glowing UV Sphere | Energy spheres, multi-color waves |
| `2` | `star_5` | 3D 5-point Star | Marisa-style star barrages |
| `3` | `diamond` | 3D Faceted Diamond | Ice shards, crystal needles |
| `4` | `energy_ring` | Luminous Halo Ring | Charge telegraph / magic circles |
| `5` | `sparkle_4` | 3D 4-point Sparkle | Secondary dust / glitter |
| `6` | `beam_rainbow` | 3D Volumetric Beam | Master Spark / prismatic beams |
| `7` | `beam_laser` | 3D Core Laser | Straight / sweeping lasers |
| `8` | `beam_solid` | 3D Solid Beam | Clean single-color geometric beams |
| `9` | `rice` | 3D Teardrop Rice | Fast dense streams, fireworks |
| `10` | `amulet` | 3D Beveled Ofuda | Reimu/Sakuya cards, time-stop knives |
| `11` | `butterfly` | 3D Sphere Core + Twin Wings | Yuyuko-style graceful aimed fans |
| `12` | `heart` | 3D Sculpted Heart | Parent burst shells, slow heavy orbs |
| `13` | `crescent` | 3D Curved Crescent | Sweeping arcs, secondary burst rings |
| `14` | `knife` | 3D Throwing Knife | Sakuya-style time-stop knife barrages |
| `15` | `arrow` | 3D Arrow with Fletching | Fast directional volleys, aimed lines |
| `16` | `scale` | 3D Fish-Scale / Peach | Dense overlapping Touhou curtains |
| `17` | `kunai` | 3D Kunai with Tail Ring | Sharp directional fans & spirals |
| `18` | `oval` | 3D Plump Oval / Big Rice | Heavy bright streams & blooms |

**Directional Alignment**: `rice`, `amulet`, `butterfly`, `heart`, `crescent`, `knife`, `arrow`, `scale`, `kunai`, and `oval` automatically orient nose-first along each bullet's instantaneous 3D velocity tangent.

---

## 2. Design Principles for Memorable 3D Spell Cards

1. **Use True 3D Volume, Not Flat Planes**:
   - Pair counter-tilted rings (`tilt: 55.0` and `tilt: -55.0`) to form an intersecting 3D gyro cage.
   - Use `arc(radius: ..., omega: ..., vy: ...)` for ascending/descending double helices.
   - Use `sphere(radius: ...)` for true 3D Fibonacci shells and spherical `burst(...)` fireworks.
   - Use 3D `spline(waypoints, duration: ...)` with shared waypoint lists (`[...go, ...list.rev(go)]`) for blooming lotus petals or boomerang waves.
2. **Layer Visual Hierarchy (3 Roles)**:
   - **Primary threat / centerpiece** (high `emissive: 2.6..3.6`, large `sdf` or `beam(...)`, `beam_rainbow` / `heart` / `star_5`).
   - **Rhythmic backdrop / weaving curtain** (medium `emissive: 1.8..2.2`, `alt(...)` contrasting 2 colors, `phase_step: 11.25..18.0` so waves weave cleanly).
   - **Telegraph / accent dust** (`energy_ring` charge-up, `lifetime: envelope(...)` beam telegraph, `sparkle_4` trailing debris).
3. **Share Hitboxes & Palettes Cleanly**:
   - Put shared `let sdf_orb = sphere(0.22)` and color lists in `../lib/common.dmk` and import them with `use { sdf_orb, palette } from "../lib/common"`.
   - Use inline `shot` overrides (`base_orb { color: c, scale: 1.4 }`) inside `for c in palette` loops instead of duplicating `shot` blocks.
4. **Multi-Act Pacing (`main` -> `phase`)**:
   - Structure a 10–15s loop into **3–4 overlapping acts**: Telegraph/Charge -> Opening -> Escalation -> Climax/Finale.
   - Parametric `EmitOp` supports up to **1,000,000** instances; for smooth 60 FPS live preview in Studio, aim for **500–15,000** simultaneously active units.

---

## 3. Ready-to-Use Pattern Recipes

### Recipe A: Palette Sweep, Spread & Inline `shot` Overrides
```dmk
extern {
    asset { orb_glow, star_5 }
}

let warm = [hex("#FF4B6E"), hex("#FFB84D")]
let cool = [hex("#4DA6FF"), hex("#B870FF")]
let palette = [...warm, ...cool]
let angles = list.range(-60, 61, 30)
let orb_sdf = sphere(0.22)

shot base_jewel {
    trajectory: linear(8.0)
    sdf: orb_sdf
    lifetime: 4.0
    color: palette[0]
    emissive: 2.2
    asset: orb_glow
}

main {
    for i in 0..list.len(angles) {
        let c = palette[i % list.len(palette)]
        emit(base_jewel { color: c, scale: 1.15 }, at: i * 0.08, yaw: angles[i])
    }
    for c in list.rev(palette) {
        emit(base_jewel { color: c, asset: star_5 }, at: 0.6)
    }
}
```

### Recipe B: 3D Spherical Fireworks with `on expire` & `on every`
```dmk
extern {
    asset { heart, rice, crescent }
}

let rice_sdf = sphere(0.18)

shot bloom_rice {
    trajectory: linear(6.2)
    sdf: rice_sdf
    lifetime: 3.2
    color: hex("#59F2FF")
    emissive: 2.0
    asset: rice
}

emitter sphere_bloom {
    let bloom_crescent = bloom_rice {
        trajectory: linear(4.8),
        sdf: sphere(0.24),
        color: hex("#FFD147"),
        emissive: 2.3,
        asset: crescent
    }
    repeat 24 sphere(radius: 0.18): alt(bloom_rice, bloom_crescent)
}

shot burst_heart {
    trajectory: linear(4.8)
    sdf: sphere(0.32)
    lifetime: 1.2
    color: hex("#FF478C")
    emissive: 2.5
    asset: heart
}

behavior pulse_and_bloom {
    on every(0.35) {
        turn(18.0)
    }
    on expire {
        burst(sphere_bloom)
    }
}

main {
    emit(burst_heart with pulse_and_bloom, at: 0.0)
    // Inline lifetime override automatically shifts `on expire` to 1.8s:
    emit(burst_heart { lifetime: 1.8 } with pulse_and_bloom, at: 0.6, yaw: 45.0)
}
```

### Recipe C: Sakuya Time-Stop & Counter-Tilted 3D Gyro Cage
```dmk
extern {
    asset { amulet }
}

shot sakuya_amulet {
    trajectory: linear(6.0)
    sdf: sphere(0.22)
    lifetime: 5.5
    color: hex("#FF4059")
    emissive: 1.9
    asset: amulet
}

behavior gyro_stop_relaunch {
    on time(0.75) {
        stop()
        color(hex("#6BDBFF"))
        emissive(2.7)
    }
    on time(1.75) {
        speed_scale(1.65)
        color(hex("#FFEB73"))
        emissive(2.2)
    }
}

emitter gyro_cage {
    let timed = sakuya_amulet with gyro_stop_relaunch
    repeat 20 ring(radius: 0.7, phase: 0.0, tilt: 55.0): timed
    repeat 20 ring(radius: 0.7, phase: 9.0, tilt: -55.0): timed
}

main {
    emit(gyro_cage, at: 0.0)
}
```

### Recipe D: Proximity Slowdown + Warning Strobe + `reset`
```dmk
extern {
    asset { orb_glow }
    tag { living, caster }
}

let prism_cycle = [rgb(46, 224, 255), rgb(250, 82, 209), rgb(255, 219, 64)]
let warn_cycle = [hex("#FF1F1F"), hex("#FFF52E")]

shot sentinel_orb {
    trajectory: linear(7.5)
    sdf: sphere(0.22)
    lifetime: 6.0
    color: cycle(prism_cycle, freq: 1.2, mode: smooth)
    emissive: 1.9
    asset: orb_glow
}

behavior proximity_slow(radius = 2.8) {
    on enter(living & !caster, radius) {
        speed_scale(0.24)
        color(cycle(warn_cycle, freq: 12.0, mode: step))
        emissive(3.0)
    }
    on exit(living & !caster, radius) {
        reset()
    }
}

main {
    emit(sentinel_orb with proximity_slow(), at: 0.0)
}
```

### Recipe E: Volumetric Beam with Telegraph Envelope (`beam` + `envelope`)
```dmk
extern {
    asset { beam_rainbow, energy_ring }
}

shot main_cannon {
    trajectory: static()
    sdf: beam(length: 42.0, radius: 1.65)
    lifetime: envelope(6.0, telegraph: 1.2, expand: 0.18, collapse: 0.35)
    color: rgb(255, 250, 240)
    emissive: 3.6
    asset: beam_rainbow
    hit: pierce
}

shot shock_ring {
    trajectory: linear(18.0)
    sdf: ring(2.2)
    lifetime: 1.6
    color: hsva(192.0, 0.75, 1.0, 0.85)
    emissive: 2.3
    asset: energy_ring
    hit: none
}

main {
    phase blast {
        emit(main_cannon, at: 0.0)
        emit(shock_ring, at: 1.25, repeat: 10, every: 0.38)
    }
}
```

### Recipe F: Cross-File Shared Hitboxes & Palettes (`use ... from`)
```dmk
// ../lib/common.dmk
let sdf_rice = sphere(0.18)
let rainbow = [hex("#FF4B6E"), hex("#FFB84D"), hex("#4DE0A8"), hex("#4DA6FF")]
```

```dmk
// ./my_spell.dmk
use { sdf_rice, rainbow } from "../lib/common"

extern {
    asset { rice }
}

shot petal {
    trajectory: wave(speed: 9.0, amp: 1.1, freq: 1.5, duration: 3.0, axis: z)
    sdf: sdf_rice
    lifetime: 3.0
    color: cycle(rainbow, freq: 1.5, mode: smooth)
    emissive: 2.1
    asset: rice
}

main {
    emit(petal, at: 0.0, repeat: 16, every: 0.12, phase_step: 22.5)
}
```
