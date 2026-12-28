# Kiseki Danmaku Shapes, Visual Craft & Complete Pattern Recipes

Great 3D danmaku is **readable, volumetric, rhythmic, and layered** — not just a flat horizontal ring of identical white spheres.

---

## 1. Built-in `@atlas` Asset Catalog (0..=13)

Declare any of these in `extern { asset { ... } }` (Studio resolves them automatically):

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

**Directional Alignment**: `rice`, `amulet`, `butterfly`, `heart`, `crescent` automatically orient nose-first along each bullet's instantaneous 3D velocity tangent.

---

## 2. Design Principles for Memorable 3D Spell Cards

1. **Use True 3D Volume, Not Flat Planes**:
   - Pair counter-tilted rings (`tilt: 55.0` and `tilt: -55.0`) to form an intersecting 3D gyro cage.
   - Use `arc(radius: ..., omega: ..., vy: ...)` for ascending/descending double helices.
   - Use `sphere(radius: ...)` for true 3D Fibonacci shells and spherical `burst(...)` fireworks.
   - Use 3D `spline([...], duration: ...)` with alternating `+Z` / `-Z` and `+Y` arcs for blooming lotus petals or butterfly wings.
2. **Layer Visual Hierarchy (3 Roles)**:
   - **Primary threat / centerpiece** (high `emissive: 2.6..3.6`, large `sdf` or `capsule` beam, `beam_rainbow` / `heart` / `star_5`).
   - **Rhythmic backdrop / weaving curtain** (medium `emissive: 1.8..2.2`, `alt(...)` contrasting 2 colors, `phase_step: 11.25..18.0` so waves weave cleanly).
   - **Telegraph / accent dust** (`energy_ring` charge-up, thin `warning_beam` before a main cannon, `sparkle_4` trailing debris).
3. **Color & Emissive Harmony**:
   - Pick 2–3 cohesive hues (`hex("#1FE0FF")` cyan + `hex("#FA52D1")` magenta + `hex("#FFDB40")` gold).
   - Reserve `color(cycle([...], freq: 12.0, mode: step))` + `emissive(3.0)` for **danger/warning transitions** (e.g. `on enter` proximity slowdown).
4. **Multi-Act Pacing (`main` -> `phase`)**:
   - Structure a 10–15s loop into **3–4 overlapping acts**: Telegraph/Charge -> Opening -> Escalation -> Climax/Finale.
   - Use `let` constants for shared speeds/counts and `shot variant : base` inheritance to keep `.dmk` concise and tunable.
   - Parametric `EmitOp` supports up to **1,000,000** instances; for smooth 60 FPS live preview in Studio, aim for **500–15,000** simultaneously active units.

---

## 3. Ready-to-Use v0.2 Pattern Recipes

### Recipe A: Sakuya Time-Stop & Color-Shift Gyro Rings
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

### Recipe B: 1-to-N 3D Spherical Fireworks (`burst`)
```dmk
extern {
    asset { heart, rice, crescent }
}

shot bloom_rice {
    trajectory: linear(6.2)
    sdf: sphere(0.18)
    lifetime: 3.4
    color: hex("#59F2FF")
    emissive: 2.0
    asset: rice
}

shot bloom_crescent : bloom_rice {
    trajectory: linear(4.8)
    sdf: sphere(0.24)
    color: hex("#FFD147")
    emissive: 2.3
    asset: crescent
}

emitter sphere_bloom {
    repeat 24 sphere(radius: 0.18): alt(bloom_rice, bloom_crescent)
}

shot burst_heart {
    trajectory: linear(4.8)
    sdf: sphere(0.32)
    lifetime: 3.0
    color: hex("#FF478C")
    emissive: 2.5
    asset: heart
}

behavior burst_at(delay, sub) {
    on time(delay) {
        burst(sub)
    }
}

main {
    emit(burst_heart with burst_at(0.95, sphere_bloom), at: 0.0)
}
```

### Recipe C: Proximity Slowdown + Warning Strobe + `reset`
```dmk
extern {
    asset { orb_glow, star_5 }
    tag { living, caster }
}

shot sentinel_orb {
    trajectory: linear(7.5)
    sdf: sphere(0.22)
    lifetime: 6.0
    color: cycle([rgb(46, 224, 255), rgb(250, 82, 209), rgb(255, 219, 64)], freq: 1.2, mode: smooth)
    emissive: 1.9
    asset: orb_glow
}

behavior proximity_slow(radius = 2.8) {
    on enter(living & !caster, radius) {
        speed_scale(0.24)
        color(cycle([hex("#FF1F1F"), hex("#FFF52E")], freq: 12.0, mode: step))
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

### Recipe D: Volumetric Beam with Telegraph (`capsule` + direct `emit`)
```dmk
extern {
    asset { orb_glow, beam_rainbow }
}

shot warning_line {
    trajectory: static()
    sdf: capsule((0, 0, 0), (40, 0, 0), radius: 0.12)
    lifetime: 1.2
    color: rgba(255, 245, 184, 0.85)
    emissive: 2.8
    asset: orb_glow
    hit: none
}

shot main_cannon {
    trajectory: static()
    sdf: capsule((0, 0, 0), (40, 0, 0), radius: 1.6)
    lifetime: 4.0
    color: rgb(255, 250, 240)
    emissive: 3.6
    asset: beam_rainbow
    hit: pierce
}

main {
    phase blast {
        emit(warning_line, at: 0.0)
        emit(main_cannon, at: 1.2)
    }
}
```

### Recipe E: Star Sigil, Helix Column & Serpentine Wave (`star`, `helix`, `wave`, `hsv`)
```dmk
extern {
    asset { star_5, rice, energy_ring }
}

let BASE_HUE = 200.0
let WAVE_SPEED = lerp(7.0, 11.0, 0.5)

shot star_sigil_orb {
    trajectory: linear(5.5)
    sdf: sphere(0.22)
    lifetime: 4.0
    color: hsv(BASE_HUE, 0.85, 1.0)
    emissive: 2.2
    asset: star_5
}

shot serpentine_rice {
    trajectory: wave(speed: WAVE_SPEED, amp: 1.1, freq: 1.6, duration: 3.2)
    sdf: sphere(0.18)
    lifetime: 3.2
    color: hsv((BASE_HUE + 140.0) % 360.0, 0.9, 1.0)
    emissive: 2.0
    asset: rice
}

shot halo_deco {
    trajectory: linear(3.0)
    sdf: sphere(0.25)
    lifetime: 2.5
    color: hsva(BASE_HUE + 45.0, 0.7, 1.0, 0.8)
    emissive: 2.0
    asset: energy_ring
    hit: none
}

emitter star_and_helix {
    repeat 40 star(points: 5, outer: 2.6, inner: 1.05, tilt: 20.0): star_sigil_orb
    repeat 24 helix(radius: 1.6, height: 4.0, turns: 2.0, dt: 0.03): serpentine_rice
    repeat 12 polygon(sides: 6, radius: 1.8): halo_deco
}

main {
    emit(star_and_helix, at: 0.0)
}
```
