# Kiseki `.dmk` Spell Card Authoring Guide

Kiseki is a deterministic, continuous-time 3D danmaku kernel. Every projectile trajectory is an immutable analytical curve (`f64` world coordinates and time) rather than per-tick Euler integration.

## 1. Decoupling Contract (`import` & `@world`)

A `.dmk` spell card **must never hardcode concrete `.world` entity names** like `player_0` or `boss_0`. Always declare abstract contracts at the top of the file:

```dmk
// Optional sibling world hint for Kiseki Studio:
// @world sentinel_prism

import asset {
    orb_glow,
    star_5,
    amulet,
}

import anchor {
    boss_origin,
}

import tag {
    living,
    caster,
    player,
}
```

- `import asset { ... }`: binds symbolic appearance names resolved by the host shader (`// @atlas <id> = <name>`).
- `import anchor { ... }`: declares named spawn/follow anchors bound by `.world` entities at load time.
- `import tag { ... }`: declares entity tags used in `aim:` and `on enter(...)` / `on exit(...)` sensor filters.

## 2. Defining `shot` Templates

```dmk
shot my_bullet {
    trajectory: linear(7.5)
    sdf: sphere(0.22)
    lifetime: 5.0
    color: rgb(64, 217, 255)
    color_cycle: [rgb(51, 224, 255), rgb(250, 82, 209)], freq: 1.5, mode: smooth
    emissive: 2.0
    asset: orb_glow
    attach: spawn           // default | spawn | follow | world
    // anchor: boss_origin  // optional named anchor from `import anchor`
    // aim: player, 8.5     // optional birth-time aim toward closest tagged entity
}
```

### Supported `trajectory` Primitives
- `static()` / `static((x, y, z))`
- `linear(speed)` / `linear(origin: (x, y, z), vel: (vx, vy, vz))` — omit `origin` when inheriting `spawn_origin` from `.world`.
- `accel(vel: (vx, vy, vz), acc: (ax, ay, az))` — parabolic fountains, gravity drops, accelerating dashes (optional `origin: (...)`).
- `arc(radius: r, omega: deg, center: (cx, cy, cz), angle: deg, vy: f64)` — circular orbits and sweeping lasers.
- `spline([(x0, y0, z0), (x1, y1, z1), ...], duration: d)` — controlled short-horizon smooth curves.

### Supported `sdf` Primitives
- `sphere(radius)` — standard projectile hitbox.
- `capsule((ax, ay, az), (bx, by, bz), radius: r)` — 3D beam / laser segment (automatically rendered as a 3D beam capsule).
- `torus(major_r, minor_r)` — 3D energy ring.
- `box(hx, hy, hz)` — oriented box hitbox.

## 3. Triggers & Dynamic Property Patches

Triggers split a bullet into an immutable follow-up segment at the exact event timestamp (preserving deterministic scrubbing):

```dmk
// Proximity sensor using boolean tag filter (`&`, `!`, `|`)
on enter(living & !caster, 2.8) {
    speed_scale: 0.24
    color_cycle: [hex("#FF1F1F"), hex("#FFF52E")], freq: 12.0, mode: step
    emissive: 3.0
}
on exit(living & !caster, 2.8) {
    reset
}

// Timed state change (supports speed_scale: 0.0 time-stop & resume!)
on time(0.75) {
    speed_scale: 0.0
    color: 0.42, 0.86, 1.0, 1.0
    emissive: 2.7
}
on time(1.75) {
    speed_scale: 1.65
}

// Compile-time 1-to-N burst into a child emitter (zero runtime overhead, max depth 4)
on time(0.95): burst(sphere_bloom)
```

Available patch fields inside `on enter(...)` / `on exit(...)` / `on time(t)`:
- `speed_scale: <f64>` (0.0 freezes in place; subsequent non-zero `speed_scale` resumes along original heading)
- `angular_scale: <f64>` / `angular_velocity: <deg/s>`
- `accel: <ax, ay, az>`
- `color: rgb(0..255, 0..255, 0..255)` / `rgba(0..255, 0..255, 0..255, 0.0..1.0)` / `hex("#RRGGBB[AA]")`
- `color_cycle: [c1, c2, ...], freq: <hz>, mode: smooth|step`
- `emissive: <f64>`
- `reset` / `reset(all)` (restores base speed + style), `reset(style)`, `reset(speed)`
- `kill`
- Inside `on time(t) { ... }`: also supports `burst(<emitter>)` and `homing(<tag>, <speed>)`

## 4. Defining `emitter` Patterns (2D & True 3D)

```dmk
emitter gyro_ring {
    repeat 20 ring(radius: 0.7, phase: 0.0, tilt: 55.0, group: 1, mask: 2) {
        alt(shot_a, shot_b)
    }
}

emitter aimed_fan {
    repeat 5 fan(spread: 40.0, radius: 0.4, pitch: 12.0, group: 1, mask: 2) {
        emit(aimed_shot)
    }
}

emitter firework_shell {
    repeat 24 sphere(radius: 0.2, phase: 0.0, group: 1, mask: 2) {
        emit(child_shot)
    }
}

emitter single_beam {
    point(pitch: 0.0, group: 1, mask: 2) {
        emit(laser_shot)
    }
}
```

- `ring(radius, phase, [tilt], group, mask)`: planar or 3D tilted ring (`tilt` in degrees).
- `fan(spread, radius, [pitch], group, mask)`: angular fan (works with `aim:` for odd/even aimed fans).
- `sphere(radius, phase, group, mask)`: 3D Fibonacci spherical shell distribution.
- `point([pitch], group, mask)`: single-shot emitter (ideal for lasers or parent burst shells).
- Inside emitter body: `emit(shot_name)` or `alt(shot_a, shot_b, ...)` (cycles by index).

## 5. Scheduling in `spell` & `phase`

```dmk
spell my_spell {
    duration: 10.0
    phase act_one {
        emit gyro_ring(at: 0.0, repeat: 6, every: 1.2, phase_step: 15.0)
        emit aimed_fan(at: 0.5, repeat: 4, every: 1.5)
    }
}
```

## 6. Common Pitfalls
- **Doubled Y coordinate**: When `.world` defines `spawn_origin: boss_0` at `y = 0.9`, set `shot` trajectory origin to `(0.0, 0.0, 0.0)` unless you want an extra offset on top of `boss_0`.
- **Missing `import` declarations**: Every `asset:`, `anchor:`, and `tag` used in `aim:`/`on enter`/`on exit` must be declared in `import`.
- **Verify with `inspect_spell`**: Always run `inspect_spell` after authoring to confirm non-zero active units and trigger hits.
