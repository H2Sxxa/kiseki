# kiseki Goals

> **Living Index**: High-level milestones only. Completed checklists are archived under `docs/archived/`. New active checklists live in `goals/*.md` and may be freely refined, reordered, or broken into nested sub-items (`  - [ ]`) as scope evolves.

## Active Goal
- **Goal 07 — DSL v0.3**: [`goals/07-dsl-v03.md`](goals/07-dsl-v03.md) — First-class `List` (`[...spread]`, indexing, `for in list`), first-class `Sdf`/`Trajectory`, inline `shot` overrides, and relative `use ... from "./..."` modules.

## Milestones

| ID   | Goal                                | Checklist                                             | Status  | Summary                                                                                       |
| :--- | :---------------------------------- | :---------------------------------------------------- | :------ | :-------------------------------------------------------------------------------------------- |
| 01   | Bootstrap & Core Vertical Slice     | [`docs/archived/01-init.md`](docs/archived/01-init.md) | Done | Workspace setup, minimal `ir`/`core`/`dsl`/`render` vertical slice, architectural gates       |
| 02   | Performance & Scale                 | [`docs/archived/02-perf.md`](docs/archived/02-perf.md) | Done | Multi-scale spatial hash tuning, SIMD/cache-line benchmarks, complexity contract verification |
| 03   | Full `.dmk` DSL & Spline Pipeline   | [`docs/archived/03-dsl-full.md`](docs/archived/03-dsl-full.md) | Done | Complete `.dmk` language features, controlled short-horizon spline baking, diagnostics        |
| 02B  | 1M-Scale Columnar & Parallel Kernel | [`docs/archived/02b-scale-1m.md`](docs/archived/02b-scale-1m.md) | Done | Archetype SoA columnar buckets, `AppearanceId` dedup, 32k-chunk `rayon` parallelism, LOD batch |
| 04   | Host Adapters & Tooling             | [`docs/archived/04-hosts.md`](docs/archived/04-hosts.md) | Done | `HostEvent`/`ReplayLog`, terrain-coupled extraction, offline `kiseki-cli` (FFI & `nsh` UI deferred) |
| 05   | Stabilization & Release             | —                                                     | Planned | Cross-platform tolerance verification, API freeze, documentation & examples                   |
| 06   | DSL v0.2 & Behavior Composition     | [`goals/06-dsl-v02.md`](goals/06-dsl-v02.md)          | Done    | Separate `shot` and `behavior`, `b1 + b2` / `s with b`, unified `on { ... }`, `fn`/`if`/`for`/`Vec3`, remove v0.1 syntax |
| 07   | DSL v0.3 Ergonomics & Modules       | [`goals/07-dsl-v03.md`](goals/07-dsl-v03.md)          | Done    | First-class `List` (`...` spread, indexing, `for in`), `Sdf`/`Trajectory` values, inline `shot` overrides, relative `use ... from` modules |

## Deferred / Out of Scope (Current Stage)
- Built-in game logic (HP, damage rules, scoring, AI) — remains host-owned.
- Network replication protocol — hosts synchronize `.kir` programs, clocks, and `ExternalInputEvent` logs.
- GUI visual editors and procedural level generators — offline tooling only.
