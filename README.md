<p align="center">
  <img src="docs/art/kiseki.png" alt="Kiseki" width="420" />
</p>

<p align="center">
  <strong>English</strong> | <a href="README.zh-CN.md">简体中文</a>
</p>

<p align="center">
  <strong>A pure-Rust, deterministic, analytical 3D danmaku &amp; spatial-field simulation kernel.</strong>
</p>

Kiseki replaces traditional per-tick kinematic integration (`pos += vel * dt`) with immutable, closed-form piecewise trajectories evaluated directly at any continuous `f64` timestamp $t$. Built for massive-scale 3D bullet-hell patterns, laser beams, and spatial fields, the kernel stays strictly decoupled from game engines, host runtimes, and graphics APIs.

---

## Core Design Principles

- **Zero Per-Tick Integration (Time-Reversible)**: Every projectile, beam, and anchor follows immutable closed-form segments (`static`, `linear`, `accel`, `arc`, short-horizon baked `spline`). Scrub forward or backward to any continuous timestamp `t` with identical bit-for-bit results.
- **1M-Scale Archetype SoA Kernel**: Unanchored single-segment units live exclusively in 32,768-lane archetype columnar chunks with chunk-level time culling, deduplicated `AppearanceId` tables, and `rayon` parallel evaluation — zero duplicate `SegmentPool` allocation.
- **Lipschitz-Bounded Continuous 3D SDF Collision**: Conservative Advancement sweeps against voxel grids and analytical 3D solids (`box`, `sphere`, `capsule`, `plane`) with statically verified Lipschitz bounds (`L`) and localized `RegionVersion` cache invalidation.
- **Declarative `.dmk` DSL & Versioned `.kir` Bytecode**: Author spell cards with symbolic `import asset` / `import anchor` contracts, per-shot attachment modes (`follow` / `spawn` / `world`), compile-time pattern folding (`ring`, `fan`, `spiral`, `point`), and deterministic triggers (`on wall_hit: reflect`, `on time(t): homing`).
- **Two-Tier Render-Agnostic Extraction**: World-space `f64` simulation converts to camera-relative `f32` only at the render boundary — yielding either Tier-1 `repr(Rust)` `SemanticRenderFrame` or Tier-2 `#[repr(C)] + bytemuck::Pod` `ExportBatch` for zero-copy GPU upload.
- **Deterministic Replay**: Chronological `HostEvent`s are cleanly organized into three orthogonal domains — `Unit` (lifecycle kills & Copy-on-Time-Split), `Environment` (batched terrain/collider patches), and `Entity` (host pose snapshots) — and replayed bit-identically through `ReplayLog`.

---

## Verified 1M-Unit Benchmarks

Measured in `--release` on 1,000,000 live units (`crates/kiseki-core` + `crates/kiseki-render`):

| Pipeline Stage (1M Units) | Latency | Throughput |
| :--- | ---: | ---: |
| Parallel columnar position evaluation (100% live) | **584.1 µs** | 1.71 Gelem/s |
| Multi-phase 1M columnar eval (10% live, chunk time-culled) | **72.0 µs** | 1.39 Gelem/s (live) |
| Full extraction + frustum cull + sqrt-free LOD + post-cull appearance (chunked zero-copy) | **8.50 ms** | 117.7 Melem/s |
| Full extraction + parallel 64 MB flat scatter (reused scratch) | **16.71 ms** | 59.9 Melem/s |

---

## Workspace Architecture

Data flows unidirectionally from declarative `.dmk` source to any host renderer:

```text
.dmk ──▶ kiseki-dsl ──▶ kiseki-ir (.kir) ──▶ kiseki-core ──▶ kiseki-render ──▶ Host / Studio
```

| Crate / App | Role |
| :--- | :--- |
| **`crates/kiseki-ir`** | Versioned `.kir` binary format, closed-form trajectory/SDF primitives, `BindingManifest`, `AttachMode`, `TriggerRule`. Zero workspace deps. |
| **`crates/kiseki-dsl`** | Line-structured `.dmk` parser, static pattern folder, Hermite spline baker, and `.kir` compiler with actionable diagnostics. |
| **`crates/kiseki-core`** | Pure-Rust analytical simulation kernel (`SimulationWorld`), columnar SoA store, `WallBarrier`, sliding spatial hash, `ReplayLog`. Zero graphics/engine deps. |
| **`crates/kiseki-render`** | Backend-agnostic Tier-1 `SemanticRenderFrame` and Tier-2 `ExportBatch` (`#[repr(C)] + Pod`) extraction with frustum culling, LOD, and terrain-coupled liveness. |
| **`crates/kiseki-world`** | Declarative `.world` simulation harness for offline/Studio testing (analytical entities, voxel/solid colliders, scripted `ReplayLog` events). |
| **`crates/kiseki-lsp`** | Language server & analysis engine for `.dmk` and `.world` (diagnostics, semantic tokens, context-aware completions, inlay parameter hints, rich hover docs). |
| **`crates/kiseki-cli`** | Offline CLI to `compile`, `check`, and `inspect` `.dmk` and `.kir` artifacts. |
| **`studio/`** | **Kiseki Studio** — native desktop workbench (NSH + `wgpu GpuView`) with live `.dmk`/`.world`/`.wgsl` editing, hot-reload custom WGSL shaders, 3D orbit viewport, and time-scrubbing timeline. |

---

## Example `.dmk` Spell Card

```dmk
import asset {
    beam_rainbow,
    star_5
}

// Attached volumetric laser beam with non-colliding telegraph line & smooth expand/collapse
shot spark_beam {
    attach: follow
    trajectory: static()
    sdf: capsule((0.0, 0.0, 0.6), (0.0, 0.0, 14.0), radius: 0.65)
    lifetime: 4.0
    envelope: (telegraph: 0.85, expand: 0.16, collapse: 0.25)
    color: rgb(255, 255, 255)
    emissive: 2.6
    asset: beam_rainbow
}

// Detached star projectiles that bounce off SDF walls
shot spark_star {
    attach: spawn
    trajectory: linear(origin: (0.0, 0.0, 0.5), vel: (0.0, 0.0, 12.0))
    sdf: sphere(0.24)
    lifetime: 4.5
    color: rgb(255, 235, 90)
    emissive: 2.0
    asset: star_5
    on wall_hit: reflect(restitution: 0.9, max_bounces: 2)
}

emitter star_spray {
    repeat 16 fan(spread: 42.0, radius: 0.4, phase: -21.0): spark_star
}

emitter core_beam {
    repeat 1 point(x: 0.0, y: 0.0, z: 0.0): spark_beam
}

spell master_spark_demo {
    duration: 8.0
    phase ignition {
        emit core_beam(at: 0.5)
        emit star_spray(at: 1.4, repeat: 8, every: 0.35, phase_step: 6.0)
    }
}
```

---

## Quick Start

### Prerequisites
- **Rust** `1.85+` (Edition 2024)
- **NSH CLI** (optional, only for running `Kiseki Studio` in `studio/`)

### Build & Verify Core Crates

```bash
cargo check --workspace
cargo test -p kiseki-dsl --test dsl_full_smoke
cargo test -p kiseki-core --test replay_log_smoke
cargo test -p kiseki-render --test render_extraction_smoke
```

### Compile & Inspect a `.dmk` Spell Card

```bash
cargo run -p kiseki-cli -- compile assets/spells/master_spark.dmk -o out.kir
cargo run -p kiseki-cli -- inspect out.kir
```

### Launch Kiseki Studio

```bash
cd studio
nsh dev
```

---

## Workspace Layout

```text
assets/
├── spells/     # .dmk spell card scripts
├── worlds/     # .world simulation test scenarios
└── shaders/    # optional custom .wgsl billboard shaders
crates/         # core Rust crates (ir, dsl, core, render, world, lsp, cli)
studio/         # Kiseki Studio desktop workbench
extensions/     # VS Code syntax/LSP extension
```

---

## Documentation

- [`ARCHITECTURE.md`](ARCHITECTURE.md) — Canonical v2.2 architecture axioms, invariants, and verification constraints.
- [`GOAL.md`](GOAL.md) & [`docs/archived/`](docs/archived/) — Milestone index and archived engineering checklists.

---

## License

Licensed under the **MIT** License. See [`LICENSE`](LICENSE) for details.
