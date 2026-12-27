# Kiseki `.dmk` v1 Spell Card Authoring Guide

Kiseki is a deterministic, continuous-time 3D danmaku kernel. Every projectile trajectory is an immutable closed-form curve (`f64` world coordinates and time) — no per-tick integration. Parametric `repeat` / `spell` waves compile to compact `EmitOp` bytecode (< 1 KB even at **1,000,000** instances).

> **Strict v1 Syntax Rules**:
> - **No semicolons (`;`)** anywhere in `.dmk`. Arguments are comma-separated; vectors are `(x, y, z)`; lists are `[...]`.
> - **Explicit color constructors only**: `rgb(0..255, 0..255, 0..255)`, `rgba(0..255, 0..255, 0..255, 0.0..1.0)`, `hsv(h_deg, 0.0..1.0, 0.0..1.0)`, `hsva(h_deg, 0.0..1.0, 0.0..1.0, 0.0..1.0)`, or `hex("#RRGGBB[AA]")`.
> - **No raw `atlas:` IDs**: Always use `import asset { ... }` + `asset: <symbol>`.
> - **Trigger blocks are newline-separated** (one statement per line inside `{ ... }`).
> - Multi-line expressions inside `(...)` or `[...]` are supported automatically.

---

## 1. Constants (`let`) & Decoupling Contracts (`import`, `@world`)

A `.dmk` spell card **never hardcodes concrete `.world` entity names** (`player_0`, `boss_0`). Declare abstract contracts and compile-time constants at the top:

```dmk
// Optional sibling world hint for Kiseki Studio:
// @world sentinel_prism

import asset { orb_glow, star_5, amulet }
import anchor { boss_origin }
import tag { living, caster, player }

// Compile-time scalar constants, arithmetic (+, -, *, /, %, unary -, parentheses),
// built-in constants (pi, tau, e), and built-in math functions:
//   sin, cos, tan, sin_deg, cos_deg, tan_deg, asin, acos, atan, atan2,
//   rad, deg, sqrt, abs, floor, ceil, round, fract, sign, exp, ln,
//   pow, min, max, mod, clamp, lerp, smoothstep
let BASE_SPEED = lerp(6.0, 10.0, 0.5)
let VX = BASE_SPEED * cos_deg(30.0)
let RING_COUNT = 24
```

- `import asset { ... }`: symbolic visual assets resolved by the host (`// @atlas <id> = <name>`). Optional fallback defaults (`orb_glow = 1`) are allowed only when needed, normally omit `= id`.
- `import anchor { ... }`: named spawn/follow anchors bound by `.world` entities at load time.
- `import tag { ... }`: entity tags used in `aim:` and `on enter(...)` / `on exit(...)` sensor filters. Prefer semantic **`caster`**, **`target`**, and **`ally`** over host-specific tags like `player` so the same `.dmk` works symmetrically for bosses, players, teams, and Studio previews.
- **Studio preview comment directives** (ignored by host game engines, used only by Kiseki Studio):
  - `// @world <name>` — pair with a sibling `.world` scenario.
  - `// @shader <name.wgsl>` — bind a custom WGSL billboard shader.
  - `// @param <symbol> <value>` — override a compile-time `import param` value for preview.
  - `// @tag <tag> [entity_name]` — declare a supported preview entity tag.
  - `// @anchor <symbol> <entity_or_slot>` — bind a preview anchor slot.
  - `// @texture <asset> <path.png> [billboard|quad|sphere]` — preview a custom `import asset` symbol with a workspace PNG texture (see the **Rendering** guide for carriers and path rules).

---

## 2. Defining `shot` Templates & Inheritance (`shot child : base`)

```dmk
shot base_orb {
    trajectory: linear(BASE_SPEED)
    sdf: sphere(0.22)
    lifetime: 5.5
    color: rgb(64, 217, 255)
    color_cycle: [rgb(51, 224, 255), hex("#FA52D1")], freq: 1.5, mode: smooth
    // envelope: (telegraph: 0.8, expand: 0.15, collapse: 0.22) // non-colliding telegraph + smooth expand/collapse
    emissive: 2.0
    asset: orb_glow
    hit: despawn                // despawn (default) | pierce (beams) | none (pure visual, zero collision cost)
    attach: spawn               // spawn | follow | world (optional)
    // anchor: boss_origin      // follow named anchor from `import anchor`
    // spawn_origin: boss_origin // sample named anchor once at birth
    // aim: player, 8.5         // birth-time aim toward closest tagged entity
}

// Inherit all fields, triggers, and bursts from `base_orb`, overriding only what differs:
shot variant_star : base_orb {
    sdf: sphere(0.24)
    color: hex("#FF59C7")
    asset: star_5
}

// Parameterized compile-time shot template (accepts scalar, color, or vec3 args):
shot colored_star(hue, spd) {
    trajectory: linear(spd)
    sdf: sphere(0.24)
    lifetime: 4.0
    color: hsv(hue, 0.85, 1.0)
    asset: star_5
}
// Instantiate inline inside `repeat ... : alt(colored_star(48.0, 10.0), colored_star(hue: 190.0, spd: 11.0))`
// or inherit via `shot rose : colored_star(320.0, 9.5) { emissive: 2.8 }`.
```

`let` constants support scalars (`let SPEED = 8.0`), colors (`let CYAN = hsv(190.0, 0.85, 1.0)`), and 3D vectors (`let MUZZLE = (1.5, 0.0, 0.0)`).

### Supported `trajectory` Primitives
- `static()` or `static((x, y, z))` or `static(origin: (x, y, z))`
- `linear(speed)` — launches along local `+X` at `speed` from `(0, 0, 0)` (rotated by `ring`/`fan`/`sphere`/`spiral`).
- `linear((vx, vy, vz))` or `linear(origin: (ox, oy, oz), vel: (vx, vy, vz))`
- `accel(vel: (vx, vy, vz), acc: (ax, ay, az))` — optional `origin: (ox, oy, oz)` (defaults to `(0, 0, 0)`).
- `arc(radius: r, omega: deg)` — optional `center: (cx, cy, cz)`, `angle: deg`, `vy: f64` (all default to `0.0`).
- `spline([(x0, y0, z0), (x1, y1, z1), ...], duration: d)` — C1 cubic Hermite spline (max 64 segments).
- `wave(speed: s, amp: a, freq: f, duration: d)` — sinusoidal serpentine trajectory sugar (optional `phase: deg`, `axis: z|y`, `steps: 4..=32`), automatically baked into a smooth C1 Hermite spline at compile time with zero runtime overhead.

### Supported `sdf` Primitives & Combinators (Compile-Time Lipschitz Validated)
- `sphere(radius)` or `sphere(radius: r)` — `L = 1.0`.
- `beam(length: len, radius: r)` (or `beam(len, r)` / `beam(length: len, radius: r, centered: true)`) — concise volumetric beam/laser sugar lowering to a `capsule` along `+X`.
- `ring(radius)` or `ring(radius: r)` — concise shockwave ring sugar (pairs with `asset: energy_ring`).
- `capsule((ax, ay, az), (bx, by, bz), radius: r)` (or `capsule(start: (...), end: (...), radius: r)`) — `L = 1.0`; arbitrary 3D volumetric beam / loose laser.
- `union(a, b)` — exact CSG union.
- `smooth_union(a, b, k)` — smooth minimum blend with radius `k`.
- `domain_scale(child, factor)` — scales domain (`L / factor`).
- `output_scale(child, factor)` — scales distance (`L * factor`).
- `warp(child, bound: L)` — opaque warp; **requires** explicit conservative `bound: L`.

*(Note: `box` and `torus` are `.world` / shader concepts, NOT `.dmk` `sdf:` primitives.)*

---

## 3. Triggers & Dynamic Property Patches

Triggers split a bullet into a new immutable segment at the exact event timestamp (deterministic & scrubbable):

```dmk
// Proximity sensor (`&` and `!` / `not(...)` supported; no `|` operator)
on enter(living & !caster, 2.8) {
    speed_scale: 0.24
    color_cycle: [hex("#FF1F1F"), hex("#FFF52E")], freq: 12.0, mode: step
    emissive: 3.0
}
on exit(living & !caster, 2.8) {
    reset
}

// Timed state change (speed_scale: 0.0 performs time-stop; non-zero resumes along heading)
on time(0.75) {
    speed_scale: 0.0
    color: hex("#6BDBFF")
    emissive: 2.7
}
on time(1.75) {
    speed_scale: 1.65
    color: hex("#FFEB73")
}

// Wall bounce reflection (optional args: restitution, max_bounces)
on wall_hit: reflect(restitution: 0.9, max_bounces: 3)

// Compile-time 1-to-N burst (also valid inside `on time(t) { ... }` blocks; max depth 4)
on time(0.95): burst(sphere_bloom)

// Delayed homing re-aim (also valid inside `on time(t) { ... }` blocks)
on time(0.6): homing(player, 9.0)
```

Available statements inside `on enter(...)` / `on exit(...)` / `on time(t)` blocks (one per line):
- `speed_scale: <f64>` (`0.0` freezes in place; subsequent `> 0` resumes along original heading)
- `set_speed: <f64>` (explicit outgoing speed in world units/s, overrides `speed_scale`)
- `turn(yaw: <deg>, pitch: <deg>)` or `turn(<yaw_deg>[, <pitch_deg>])` (analytical heading rotation at the split timestamp)
- `angular_scale: <f64>` / `angular_velocity: <deg/s>` (for `arc` trajectories)
- `accel: (ax, ay, az)` (apply constant acceleration from split timestamp)
- `color: rgb(...) | rgba(...) | hsv(...) | hsva(...) | hex(...)`
- `color_cycle: [c1, c2, ...], freq: <hz>, mode: smooth|step` (2..4 stops)
- `emissive: <f32>`
- `reset` / `reset(all)` (restores base speed + style), `reset(style)` (visual only), `reset(speed)` (speed only)
- `kill`
- Inside `on time(t) { ... }` only: `burst(<emitter>)`, `homing(<tag>, <speed>)`

---

## 4. Patterns & `emitter` Definitions (2D & True 3D)

`repeat` supports both concise **single-line** (`: shot` / `: alt(...)`) and **block** (`{ emit(...) }`) forms:

```dmk
emitter gyro_ring {
    repeat 20 ring(radius: 0.7, phase: 0.0, tilt: 55.0, group: 1, mask: 2): alt(shot_a, shot_b)
}

emitter aimed_fan {
    repeat 5 fan(spread: 40.0, radius: 0.4, pitch: 12.0, group: 1, mask: 2): aimed_shot
}

emitter firework_shell {
    repeat 24 sphere(radius: 0.2, phase: 0.0, group: 1, mask: 2): child_shot
}

emitter double_helix {
    repeat 96 spiral(turns: 3.5, radius_start: 0.2, radius_end: 0.8, dt: 0.02, phase: 0.0): alt(gold, violet)
}
```

All 10 patterns accept optional `at: <f64>` (local birth delay), `group: <u32>`, `mask: <u32>`:
- `point(x: dx, y: dy, z: dz, yaw: deg, pitch: deg)` — single or stacked point emission.
- `ring(radius: r, phase: deg, tilt: deg)` — horizontal or 3D tilted ring (`tilt` around X).
- `fan(spread: deg, radius: r, phase: deg, pitch: deg)` — angular arc auto-centered on `+X` (`[-spread/2, +spread/2]` plus optional `phase` offset; pairs with `aim:` for odd/even aimed fans).
- `sphere(radius: r, phase: deg)` — uniform 3D Fibonacci spherical shell.
- `spiral(turns: n, radius_start: r0, radius_end: r1, dt: s, phase: deg)` — time-staggered spiral stream.
- `line(start: (x0, y0, z0), end: (x1, y1, z1), yaw: deg, pitch: deg)` — evenly spaced linear curtain / volley wall.
- `polygon(sides: n, radius: r, inner: r_in, phase: deg, tilt: deg)` — perimeter of a regular `n`-gon (when `inner` is omitted) or `n`-pointed star (when `inner != radius`), optionally tilted in 3D.
- `star(points: n, outer: r_out, inner: r_in, phase: deg, tilt: deg)` — concise sugar for an `n`-pointed star `polygon` (`inner` defaults to `0.4 * outer`).
- `helix(radius: r, height: h, turns: n, dt: s, phase: deg)` — 3D helical column centered vertically around `y = 0` with optional stagger `dt`.
- `grid(cols: c, rows: r, spacing: s, spacing_x: sx, spacing_y: sy, yaw: deg, pitch: deg)` — centered 2D rectangular bullet wall in the local YZ plane (facing `+X`).

---

## 5. Scheduling in `pattern` & `phase`

A `.dmk` program's top-level timeline block is `pattern <name> { ... }`. Its total duration is automatically inferred from the emitted shots' birth times and lifetimes (no manual `duration:` field).

An optional `pose:` property controls how host-supplied cast orientation (`yaw`, `pitch`) is applied:
- `pose: look` *(default)* — follows full caster look direction (`yaw` + `pitch`), suitable for lasers and aimed shots.
- `pose: horizontal` — follows horizontal `yaw` only (`pitch = 0`), suitable for horizontal fans and ground waves.
- `pose: world` — ignores caster orientation (`yaw = 0`, `pitch = 0`), suitable for world-aligned arena rings and fireworks.

Inside `pattern` (or inside named `phase` blocks for multi-stage choreography), you can use **static bounded `for <var> in <start>..<end> { ... }` loops** (nestable, with scoped `let` and math builtins including `sin_deg`, `cos_deg`, `atan2`, `pow`, `hash(a, b)` ∈ `[-1, 1]`, `hash01(a, b)` ∈ `[0, 1)`), and `emit` accepts **either an `emitter` name OR a `shot` name (including parameterized shots)** with optional `origin: (x, y, z)`, `yaw:`, and `pitch:` overrides:

```dmk
import param { seed = 0.0 }

// Minimal single-shot or simple burst (no `phase` required)
pattern option_needle {
    emit needle(at: 0.0)
}

// Parametric `for` loop (quadratic wave acceleration, orbiting emitter, or 3D curves)
pattern wave_and_particle {
    pose: horizontal
    for w in 0..200 {
        emit tri_ring(at: w * 0.05, phase: w * w * 0.2)
    }
}

// Named shot proximity sensor (e.g. orbiting moon eating nearby bullets without host entities)
// Inside `shot eclipse_shot`: `on enter(fake_lunar, 1.45) { kill }`
```

---

## 6. Common Pitfalls
- **Doubled Y coordinate**: When `.world` sets `spawn_origin: boss_0` at `y = 0.9`, omit `origin:` on `linear`/`accel` (defaults to `(0, 0, 0)`) unless you want an extra offset on top of `boss_0`.
- **Missing `import`**: Every `asset:`, `anchor:`, and `tag` used in `aim:` / `on enter` / `on exit` / `homing` must be declared in `import`.
- **Always validate & simulate**: Run `validate_dmk` then `inspect_spell` to verify 0 errors, non-zero active units, and trigger firings.
