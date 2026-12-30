<p align="center">
  <img src="docs/art/kiseki.png" alt="Kiseki" width="420" />
</p>

<p align="center">
  <strong>English</strong> | <a href="README.zh-CN.md">简体中文</a>
</p>

<p align="center">
  A pure-Rust analytical 3D danmaku and spatial-field simulation kernel.
</p>

Kiseki evaluates projectiles, beams, and anchors directly from immutable closed-form `f64` trajectories at any continuous timestamp `t`, rather than integrating `pos += vel * dt` per tick. The simulation core has no graphics or game-engine dependencies.

---

## Example (`.dmk`)

```dmk
extern {
    asset { beam_rainbow, star_5 }
}

shot spark_beam {
    attach: follow
    trajectory: static()
    sdf: beam(length: 14.0, radius: 0.65)
    lifetime: envelope(4.0, telegraph: 0.85, expand: 0.16, collapse: 0.25)
    color: rgb(255, 255, 255)
    emissive: 2.6
    asset: beam_rainbow
    hit: pierce
}

shot spark_star(hue = 52.0) {
    attach: spawn
    trajectory: linear(origin: (0.0, 0.0, 0.5), vel: (0.0, 0.0, 12.0))
    sdf: sphere(0.24)
    lifetime: 4.5
    color: hsv(hue, 0.85, 1.0)
    emissive: 2.0
    asset: star_5
}

behavior wall_bounce(restitution = 0.9, bounces = 2) {
    on wall_hit {
        reflect(restitution, bounces)
    }
}

emitter star_spray(b) {
    repeat 16 fan(spread: 42.0, radius: 0.4, phase: -21.0): spark_star() with b
}

@pose(look)
main {
    phase ignition {
        emit(spark_beam, at: 0.5)
        emit(star_spray(wall_bounce()), at: 1.4, repeat: 8, every: 0.35, phase_step: 6.0)
    }
}
```

---

## Workspace

```text
.dmk ──▶ kiseki-dsl ──▶ kiseki-ir (.kir) ──▶ kiseki-core ──▶ kiseki-render ──▶ Host / Studio
```

| Path | Responsibility |
| :--- | :--- |
| `crates/kiseki-ir` | `.kir` binary format, trajectory/SDF primitives, `BindingManifest`, `TriggerRule`. |
| `crates/kiseki-dsl` | `.dmk` parser, compile-time evaluator (lists, modules, inline overrides), spline baker, and `.kir` compiler. |
| `crates/kiseki-core` | Analytical simulation world, columnar SoA storage, 3D SDF collision, and `ReplayLog`. |
| `crates/kiseki-render` | Camera-relative `f32` extraction, culling, LOD, and `#[repr(C)]` export batches. |
| `crates/kiseki-world` | `.world` scenario runner for offline testing and Studio previews. |
| `crates/kiseki-lsp` | Diagnostics, semantic tokens, completion, signature help, hover, and cross-file go-to-definition for `.dmk`/`.world`. |
| `crates/kiseki-mcp` | MCP server for headless `.dmk`/`.world` validation and simulation inspection. |
| `crates/kiseki-cli` | CLI to `compile`, `check`, and `inspect` `.dmk` and `.kir` files. |
| `studio/` | Desktop workbench (NSH + `wgpu`) for live editing, 3D preview, and timeline scrubbing. |
| `extensions/vscode/` | VS Code syntax highlighting, snippets, and LSP integration for `.dmk` and `.world`. |

---

## Benchmarks

`--release` throughput from `crates/kiseki-core/tests/kernel_perf_bench.rs` (desktop x86_64, `black_box`-guarded):

| Workload | Throughput | Latency |
| :--- | :--- | :--- |
| Columnar `f64` evaluation (1M total, 100k alive, 1T, L3-resident) | `~450–580 M alive units/s` | `~0.17–0.22 ms` / frame |
| Columnar `f64` evaluation (1M alive, `rayon` parallel, RAM-bound) | `~560 M alive units/s` | `~1.78 ms` / frame |
| Sliding spatial hash local AABB query (10k units, ~25 hits) | `~6.4 M queries/s` | `~0.16 µs` / query (`~2.1–2.6 ms` cold 10k build) |
| Full-spell triggers + SDF wall reflection (800 units, 1,600 events) | `~1.5 M events/s` | `~1.03 ms` / 1,600 events |

Reproduce locally:

```bash
cargo test -p kiseki-core --test kernel_perf_bench --release -- --nocapture
```

---

## Quick Start

Requires **Rust 1.85+** (Edition 2024).

```bash
# Build workspace
cargo check --workspace

# Run targeted tests
cargo test -p kiseki-dsl -p kiseki-lsp -p kiseki-world

# Compile and inspect a spell
cargo run -p kiseki-cli -- compile assets/spells/master_spark.dmk -o out.kir
cargo run -p kiseki-cli -- inspect out.kir

# Launch Kiseki Studio (optional, requires NSH CLI)
cd studio && nsh dev
```

---

## Documentation

| Document | Scope |
| :--- | :--- |
| [`ARCHITECTURE.md`](ARCHITECTURE.md) | Core axioms, precision/ABI boundaries, and verification invariants. |
| [`docs/dsl/02-dsl-v02.md`](docs/dsl/02-dsl-v02.md) | `.dmk` v0.2 language specification. |
| [`crates/kiseki-mcp/guides/spells.md`](crates/kiseki-mcp/guides/spells.md) | `.dmk` authoring reference (primitives, lists, modules, triggers, shapes). |
| [`GOAL.md`](GOAL.md) | Milestone index (`goals/` active, `docs/archived/` completed). |

---

## License

MIT — see [`LICENSE`](LICENSE).
