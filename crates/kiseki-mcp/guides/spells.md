# Kiseki `.dmk` v0.2 Spell Card Authoring Guide

Kiseki is a deterministic, continuous-time 3D danmaku kernel. Every projectile trajectory is an immutable closed-form curve (`f64` world coordinates and time) — no per-tick integration. Parametric `repeat` / `main` waves compile to compact `EmitOp` bytecode (< 1 KB even at **1,000,000** instances).

> **Strict v0.2 Syntax Rules**:
> - **Zero paradigm mixing**: `extern { ... }` declares host contracts; `shot(...) { key: value }` is 100% static; `behavior(...) { on <event> { effect(...) } }` is 100% event-driven effect calls; `emitter(...) { repeat ...: ... }` defines spatial formations; `@pose(...) main(...) { ... }` is the single timeline entry point.
> - **Argument & punctuation convention (Python/Kotlin-style)**:
>   - `=` is strictly for bindings & parameter defaults (`let SPEED = 8.0`, `fn f(x) = ...`, `shot orb(spd = 8.0)`, `main(seed = 0.0)`).
>   - `:` is strictly for property fields & named call arguments (`trajectory: ...`, `emit(orb, at: 0.0)`, `arc(radius: 2.0, omega: 90.0)`).
>   - **Unified positional + named binding**: every primitive and user template accepts positional arguments first (in canonical required-before-optional order) followed by optional `key: value` named arguments — e.g. `accel((12, 0, 0), (-4, 0, 0))`, `arc(2.5, 120.0, vy: 0.2)`, `ring(1.2, 15.0)`, `emit(orb, 0.0, yaw: 30.0)`, `envelope(4.0, 0.8, 0.15, 0.22)`, `cycle([c1, c2], 1.5, step)`.
> - **No semicolons (`;`)** anywhere in `.dmk`. Arguments are comma-separated; vectors are `(x, y, z)`; lists are `[...]`.
> - **Explicit color constructors only**: `rgb(0..255, 0..255, 0..255)`, `rgba(0..255, 0..255, 0..255, 0.0..1.0)`, `hsv(h_deg, 0.0..1.0, 0.0..1.0)`, `hsva(h_deg, 0.0..1.0, 0.0..1.0, 0.0..1.0)`, `hex("#RRGGBB[AA]")`, or `cycle([c1, c2, ...], freq: <hz> [, mode: smooth|step])`.
> - **No raw `atlas:` IDs**: Always declare symbols in `extern { asset { ... } }` and reference them via `asset: <symbol>`.
> - Multi-line expressions inside `(...)` or `[...]` are supported automatically.

---

## 1. Host Contracts (`extern`), Constants (`let`), & Studio Directives

A `.dmk` spell card **never hardcodes concrete `.world` entity names** (`player_0`, `boss_0`). Declare abstract host contracts and compile-time constants at the top:

```dmk
// Optional sibling world hint for Kiseki Studio:
// @world sentinel_prism

extern {
    asset { orb_glow, star_5, amulet }
    anchor { boss_origin }
    tag {
        /// Any living target entity.
        living,
        /// Excluded caster entity.
        caster,
    }
}

// Compile-time constants: scalars, colors, 3D vectors, shots, behaviors, or emitters.
// Built-in math constants: pi, tau, e
// Built-in scalar functions:
//   sin, cos, tan, sin_deg, cos_deg, tan_deg, asin, acos, atan, atan2,
//   rad, deg, sqrt, abs, floor, ceil, round, fract, sign, exp, ln,
//   pow, min, max, mod, clamp, lerp, smoothstep, hash, hash01
// Built-in Vec3 arithmetic & primitives:
//   v1 + v2, v1 - v2, -v, v * s, s * v, v / s, v.x / v.y / v.z,
//   len(v), norm(v), dot(a, b), cross(a, b)
// Pure single-expression compile-time formula functions (`fn`):
fn ease_out(t) = 1.0 - (1.0 - t) * (1.0 - t)
fn polar(r, deg) = (r * cos_deg(deg), 0.0, r * sin_deg(deg))

let BASE_SPEED = lerp(6.0, 10.0, 0.5)
let CYAN = hsv(190.0, 0.85, 1.0)
let MUZZLE = polar(1.5, 0.0)
```

- `extern { asset { ... } }`: symbolic visual assets resolved by the host (`// @atlas <id> = <name>`).
- `extern { anchor { ... } }`: named spawn/follow anchors bound by `.world` entities at load time.
- `extern { tag { ... } }`: entity tags used in `homing(...)`, `on enter(...)`, and `on exit(...)`. Prefer semantic **`caster`**, **`target`**, **`living`**, and **`ally`** so the same `.dmk` works symmetrically across hosts and Studio previews.
- **Runtime parameters** belong in `main(seed = 0.0, intensity)` — not in `extern`.
- **Studio preview comment directives** (ignored by host game engines):
  - `// @world <name>` — pair with a sibling `.world` scenario.
  - `// @shader <name.wgsl>` — bind a custom WGSL billboard shader.
  - `// @param <symbol> <value>` — override a `main(...)` parameter value for preview.
  - `// @tag <tag> [entity_name]` — declare a supported preview entity tag.
  - `// @anchor <symbol> <entity_or_slot>` — bind a preview anchor slot.
  - `// @texture <asset> <path.png> [billboard|quad|sphere]` — preview a custom `extern` asset with a workspace PNG texture.

---

## 2. Pure Static `shot` Templates, Default Args & Inheritance

`shot` defines **only** static birth-time properties (no `on` triggers, no `aim:`). Supports named/default parameters and static inheritance (`shot child : base`):

```dmk
shot base_orb(hue = 192.0, spd = BASE_SPEED) {
    trajectory: linear(spd)
    sdf: sphere(0.22)
    lifetime: 5.5
    color: cycle([hsv(hue, 0.85, 1.0), hex("#FA52D1")], freq: 1.5, mode: smooth)
    emissive: 2.0
    asset: orb_glow
    hit: despawn                // despawn (default) | pierce (beams) | none (pure visual)
    attach: spawn               // spawn | follow | world (optional)
    // anchor: boss_origin      // follow named anchor from `extern { anchor { ... } }`
    // spawn_origin: boss_origin // sample named anchor once at birth
}

shot variant_star : base_orb(320.0, 9.5) {
    sdf: sphere(0.24)
    color: hex("#FF59C7")
    asset: star_5
}

shot charge_beam {
    trajectory: static()
    sdf: beam(length: 28.0, radius: 0.45)
    lifetime: envelope(4.5, telegraph: 0.8, expand: 0.15, collapse: 0.25)
    color: rgb(255, 250, 240)
    emissive: 3.4
    asset: orb_glow
    hit: pierce
}
```

### Supported `trajectory` Primitives
- `static()` or `static((x, y, z))` or `static(origin: (x, y, z))`
- `linear(speed)` — launches along local `+X` at `speed` from `(0, 0, 0)`.
- `linear((vx, vy, vz))` or `linear(origin: (ox, oy, oz), vel: (vx, vy, vz))`
- `accel(vel: (vx, vy, vz), acc: (ax, ay, az))` — optional `origin: (ox, oy, oz)`.
- `arc(radius: r, omega: deg)` — optional `center: (cx, cy, cz)`, `angle: deg`, `vy: f64`.
- `spline([(x0, y0, z0), (x1, y1, z1), ...], duration: d)` — C1 cubic Hermite spline (max 64 segments).
- `wave(speed: s, amp: a, freq: f, duration: d)` — sinusoidal serpentine sugar (optional `phase: deg`, `axis: z|y`, `steps: 4..=32`).

### Supported `sdf` Primitives & Combinators (Compile-Time Lipschitz Validated)
- `sphere(radius)` or `sphere(radius: r)` — `L = 1.0`.
- `beam(length: len, radius: r)` (optional `centered: true`) — volumetric beam/laser sugar lowering to a `capsule` along `+X`.
- `ring(radius)` or `ring(radius: r)` — shockwave ring sugar (pairs with `asset: energy_ring`).
- `capsule((ax, ay, az), (bx, by, bz), radius: r)` — `L = 1.0`.
- `union(a, b)`, `smooth_union(a, b, k)`, `domain_scale(child, factor)`, `output_scale(child, factor)`.
- `warp(child, bound: L)` — opaque warp; **requires** explicit conservative `bound: L`.

---

## 3. Reusable `behavior` Templates & Algebraic Composition (`+`, `with`)

All event-driven triggers live in `behavior` templates. Every statement inside an `on <event> { ... }` block is a pure sibling effect call (no `key: value`):

```dmk
behavior wall_bounce(restitution = 0.90, bounces = 3) {
    on wall_hit {
        reflect(restitution, bounces)
    }
}

behavior proximity_slow(radius = 2.8, factor = 0.24) {
    on enter(living & !caster, radius) {
        speed_scale(factor)
        color(cycle([hex("#FF1F1F"), hex("#FFF52E")], freq: 12.0, mode: step))
        emissive(3.0)
    }
    on exit(living & !caster, radius) {
        reset()
    }
}

behavior time_stop_homing(stop_at, relaunch_at, spd) {
    on spell_time(stop_at) {
        stop()
        emissive(2.9)
    }
    on spell_time(relaunch_at) {
        color(hsv(132.0, 0.90, 1.0))
        emissive(2.8)
        homing(living, spd)
    }
}

// Merge behaviors with `+`, attach to shots with `with` (`+` binds tighter than `with`),
// or attach an anonymous inline behavior `{ on ... }`:
// let sentinel = wall_bounce() + proximity_slow()
// let active_orb = base_orb() with sentinel + time_stop_homing(1.80, 2.60, 12.0)
// let quick_stop = base_orb() with { on time(0.8) { stop() } }
```

### Supported Events
- `on spawn { homing(tag, spd) }` — fires at birth (`tau = 0`).
- `on time(dt) { ... }` — fires at local elapsed time `dt > 0`.
- `on spell_time(t) { ... }` — fires at global spell clock timestamp `t` (lowered per wave to `t - t_birth`).
- `on wall_hit { reflect(restitution, max_bounces) }` — fires on SDF wall impact.
- `on enter(<tag_filter>, <radius>) { ... }` / `on exit(<tag_filter>, <radius>) { ... }` — proximity sensors (`&` and `!` / `not(...)`).

### Available Effect Functions
- **Motion**: `stop()`, `speed(v)`, `speed_scale(factor)`, `turn(yaw [, pitch])`, `accel(ax, ay, az)`, `omega(deg_per_sec)`, `omega_scale(factor)`, `homing(tag, speed)`, `reflect([restitution [, max_bounces]])`
- **Visual**: `color(c | cycle(...))`, `emissive(v)`, `scale(v)`, `scale_rate(v)`
- **Lifecycle**: `burst(emitter_expr)` (`on time` / `on spell_time` only), `reset([all|style|speed])`, `kill()`

---

## 4. Parameterized `emitter` Formations (2D & True 3D)

`emitter` supports named/default parameters (including `shot`, `behavior`, and scalar values), `let`, `for`, and canonical `repeat <count> <shape>(...): <shot_expr>`:

```dmk
emitter knife_sphere(s, b, count = 24) {
    repeat count sphere(radius: 1.0, group: 1, mask: 2): s with b
}

emitter dual_ring(a, b) {
    repeat 20 ring(radius: 0.7, phase: 0.0, tilt: 55.0): alt(a, b)
}
```

All 10 shapes accept optional `at: <f64>`, `group: <u32>`, `mask: <u32>`:
- `point(x:, y:, z:, yaw:, pitch:)`, `ring(radius:, phase:, tilt:)`, `fan(spread:, radius:, phase:, pitch:)`, `sphere(radius:, phase:)`, `spiral(turns:, radius_start:, radius_end:, dt:, phase:)`, `line(start:, end:, yaw:, pitch:)`, `polygon(sides:, radius:, phase:, tilt:)`, `star(points:, outer:, inner:, phase:, tilt:)`, `helix(radius:, height:, turns:, dt:, phase:)`, `grid(cols:, rows:, spacing:, spacing_x:, spacing_y:, yaw:, pitch:)`.

---

## 5. `@pose(...) main(...)` Entry Point & `emit(...)`

Every executable `.dmk` file has a single `main` block with an optional `@pose(look | horizontal | world)` annotation (defaults to `look`) and optional external runtime parameters (`name = default` for optional, bare `name` for required):

```dmk
@pose(horizontal)
main(
    /// Deterministic RNG seed (optional).
    seed = 0.0,
) {
    phase waves {
        for w in 0..=19 {
            let dir = if w % 2 == 0 { 1.0 } else { -1.0 }
            let b = time_stop_homing(1.80, 2.50, 12.0)
            emit(knife_sphere(base_orb(), b), at: w * 0.05, phase: w * 15.0 * dir)
        }
    }
}
```

- **Compile-time control flow**: `let` works in top-level, `shot`, `behavior`, `on`, `emitter`, `main`, `phase`, `for`, and `if` blocks; `for i in start..end` (half-open), `for i in start..=end` (inclusive), and `for item in list` work in `main`, `phase`, `emitter`, and `behavior`; block `if <cond> { ... } [else if ...] [else ...]` and value expression `if <cond> { a } else { b }` support `==`, `!=`, `<`, `<=`, `>`, `>=`, `&&`, `||`, `!`.
- **Lists & spread (`v0.3`)**: First-class compile-time lists `[a, b, ...other]` support spread composition (`[...warm, ...cool, item]`), indexing (`palette[i % len(palette)]`), `len(list)`, `for item in list`, namespaced helpers (`list.rev(xs)`, `list.slice(xs, start [, end])`, `list.range(start, end [, step])`, `list.fill(val, n)`, `list.len(xs)`), and passing list variables directly into `cycle(palette, ...)` and `spline(waypoints, ...)`.
- **First-class `sdf` / `trajectory` & inline `shot` overrides (`v0.3`)**: `let rice_sdf = sphere(0.14)` and `let slow_drop = accel(...)` can be stored, passed as parameters, and reused across shots; `base_shot { color: c, scale: 1.4 }` overrides fields inline at any shot expression site with compile-time deduplication.
- **Relative module imports (`v0.3`)**: Share constants, hitboxes, trajectories, shots, behaviors, and emitters across files with `use sym from "./common"`, `use { a, b } from "./common"`, or `use * from "../shared/bullets"` (`.dmk` extension optional, zero runtime overhead).
- **Compile-time lifecycle events (`v0.3`)**: `on expire { burst(...) }` fires at the attached shot's exact `lifetime`; `on every(dt [, start: t0, count: n]) { ... }` expands periodic timed triggers automatically before `lifetime`.
- `emit(target, [at: t, repeat: n, every: dt, phase: deg, phase_step: deg, origin: (x, y, z), yaw: deg, pitch: deg])` schedules either an `emitter` or a direct `shot` (including `s with b` and `s { field: val }`).

---

## 6. Common Pitfalls
- **Doubled Y coordinate**: When `.world` sets `spawn_origin: boss_0` at `y = 0.9`, omit `origin:` on `linear`/`accel` unless you want an extra offset on top of `boss_0`.
- **Missing `extern`**: Every `asset:`, `anchor:`, and proximity `tag` must be declared in `extern { ... }`.
- **Same-timestamp conflicts**: Composing two behaviors that write the same field (e.g. `emissive`) at the same timestamp fails at compile time with `TriggerConflict`.
- **Always validate & simulate**: Run `validate_dmk` then `inspect_spell` to verify 0 errors, non-zero active units, and trigger firings.
