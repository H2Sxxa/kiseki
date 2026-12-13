# kiseki Goals

> **Living Index**: High-level milestones only. Granular checklists live in `goals/*.md` and may be freely refined, reordered, or broken into nested sub-items (`  - [ ]`) as scope evolves.

## Active Goal
- **03 — Full `.dmk` DSL & Spline Pipeline**: [`goals/03-dsl-full.md`](goals/03-dsl-full.md)

## Milestones

| ID   | Goal                              | Checklist              | Status     | Summary                                                                                       |
| :--- | :-------------------------------- | :--------------------- | :--------- | :-------------------------------------------------------------------------------------------- |
| 01   | Bootstrap & Core Vertical Slice   | `goals/01-init.md`     | Done       | Workspace setup, minimal `ir`/`core`/`dsl`/`render` vertical slice, architectural gates       |
| 02   | Performance & Scale               | `goals/02-perf.md`     | Done       | Multi-scale spatial hash tuning, SIMD/cache-line benchmarks, complexity contract verification |
| 03   | Full `.dmk` DSL & Spline Pipeline | `goals/03-dsl-full.md` | **Active** | Complete `.dmk` language features, controlled short-horizon spline baking, diagnostics        |
| 04   | Host Adapters & Tooling           | `goals/04-hosts.md`    | Planned    | Standalone preview studio, coarse FFI / JVM adapter (e.g. Minecraft), live `.kir` hot-reload  |
| 05   | Stabilization & Release           | `goals/05-release.md`  | Planned    | Cross-platform tolerance verification, API freeze, documentation & examples                   |

## Deferred / Out of Scope (Current Stage)
- Built-in game logic (HP, damage rules, scoring, AI) — remains host-owned.
- Network replication protocol — hosts synchronize `.kir` programs, clocks, and `ExternalInputEvent` logs.
- GUI visual editors and procedural level generators — offline tooling only.