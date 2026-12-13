# Goal 04: Host Adapters & Tooling

> **Living Document**: Update this file freely as scope evolves—break down complex tasks into nested sub-items (`  - [ ]`), and refine or reorder details within the active phase whenever needed.
>
> **Scope Note**: Generic C-FFI (`extern "C"`) is intentionally deferred until a concrete external host (such as Minecraft / JVM) is targeted, avoiding speculative ABI wrappers.

Work through one phase at a time in order unless directed otherwise. Check off an item (`- [x]`) only after verifying it.

## Phase 1: Deterministic `HostEvent` & `ReplayLog` (`kiseki-core`)
- [x] Add `crates/kiseki-core/src/replay.rs` defining timestamped `HostEvent` (`KillUnit`, `SplitUnit`, `VoxelBatch`) and append-only chronological `ReplayLog`.
- [x] Implement deterministic replay (`ReplayLog::replay_into` / `replay_up_to`) into `(SimulationWorld, VoxelEnvironmentSnapshot)` with monotonic timestamp validation.
- [x] Add `crates/kiseki-core/tests/replay_log_smoke.rs` verifying bit-exact replay parity (positions, `world_epoch`, `RegionVersion`, and liveness) from the same `.kir` program + `ReplayLog`.
- [x] **Exit Gate**:
  - [x] `cargo test -p kiseki-core --test replay_log_smoke` passes.
  - [x] `cargo clippy --workspace --all-targets -- -D warnings` passes with 0 warnings.

## Phase 2: Terrain-Coupled Extraction & `kiseki-wgpu` Preview Studio Upgrade (`kiseki-render` + `kiseki-wgpu`)
- [ ] Add terrain-coupled extraction in `kiseki-render` (`KisekiEngine::extract_export_batch_with_terrain`) enforcing Corollary 1.4 (`t_birth <= t < min(t_raw_death, t_kill, t_wall)`) via `WallBarrier` + `EnvironmentField`.
- [ ] Upgrade `kiseki-wgpu`:
  - [ ] Support loading both `.dmk` and precompiled `.kir` files from CLI.
  - [ ] Add automatic file-modification hot-reload with atomic fallback (invalid edits preserve the live world without crashing).
  - [ ] Use reusable `ParallelExtractScratch` / `LodExportBatches` extraction and show live telemetry (`t`, visible count, `H/M/L` LOD counts, extraction µs) in the window title.
- [ ] **Exit Gate**:
  - [ ] `cargo test -p kiseki-render --test render_extraction_smoke` (including terrain-coupled `t_wall` culling) passes.
  - [ ] `cargo test -p kiseki-wgpu --test e2e_showcase_smoke` (including `.kir` loading and atomic hot-reload fallback) passes.
  - [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes with 0 warnings.

## Phase 3: Offline `kiseki-cli` Compiler & `.kir` Inspector (`crates/kiseki-cli`)
- [ ] Add `crates/kiseki-cli` workspace binary with `compile`, `check`, and `inspect` subcommands (zero extra CLI framework deps; actionable `DslError::hint()` output).
- [ ] Add integration smoke test verifying `compile` -> `inspect` round-trip on `assets/spell_demo.dmk` and clean error exit codes on invalid `.dmk` / incompatible `.kir`.
- [ ] **Exit Gate**:
  - [ ] `cargo check --workspace --all-targets` and `cargo clippy --workspace --all-targets -- -D warnings` pass with 0 warnings.
  - [ ] `cargo test -p kiseki-cli --test cli_smoke` passes.
