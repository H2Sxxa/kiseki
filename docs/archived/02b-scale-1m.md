# Goal 02B: 1M-Scale Columnar Archetype & Parallel Evaluation

> **Living Document**: Update this file freely as scope evolves—break down complex tasks into nested sub-items (`  - [ ]`), and refine or reorder details within the active phase whenever needed.

Work through one phase at a time in order unless directed otherwise. Check off an item (`- [x]`) only after verifying it.

## Phase 1: Deduplicated `AppearanceTable` & `AppearanceId` Separation (`kiseki-core`)
- [x] Add `AppearanceId(pub u32)` and append-only deduplicated `AppearanceTable` in `crates/kiseki-core/src/storage.rs`.
- [x] Add `eval_appearance_program(&AppearanceProgram, bounce_count, trigger_generation, dt)` in `crates/kiseki-core/src/appearance.rs` (reused by `eval_appearance`).
- [x] Intern `SegmentHeader::appearance` into `SimulationWorld::appearances` on `spawn_unit` / `split_unit` without breaking existing public APIs.
- [x] **Exit Gate**:
  - [x] `cargo test -p kiseki-core --test time_reversibility_smoke` and `complexity_contract` pass.
  - [x] `cargo clippy --workspace --all-targets -- -D warnings` passes with 0 warnings.

## Phase 2: Immutable Archetype Columnar Buckets & SIMD-Friendly Evaluation (`kiseki-core`)
- [x] Add `crates/kiseki-core/src/columns.rs` with 32,768-element chunked append-only columnar buckets per trajectory archetype (`Static`, `Linear`, `ConstantAcceleration`, `CircularArc`, `CubicHermite`), storing only `AppearanceId` (4 B) instead of inline `AppearanceProgram` (80 B).
- [x] Keep `UnitTable::t_kill`, `split_unit`, and anchored units 100% exact and time-reversible (never overwrite historical trajectory parameters).
- [x] Add `SimulationWorld::for_each_alive_columnar` and `ColumnarChunkRef` batch evaluation APIs enabling LLVM auto-vectorization over contiguous `&[f64]` columns.
- [x] **Exit Gate**:
  - [x] Parity test verifies bit-identical positions and `AppearanceState`s between columnar evaluation and `for_each_alive_position` across static/linear/accel/arc/hermite, splits, kills, and anchors.
  - [x] `cargo clippy --workspace --all-targets -- -D warnings` passes with 0 warnings.

## Phase 3: 32k-Chunk Parallel Execution (`rayon`) & 1M-Unit Benchmarks (`kiseki-core` + `kiseki-render`)
- [x] Add `rayon` dependency for lock-free read-only parallel evaluation across 32k columnar chunks.
- [x] Add `KisekiEngine::extract_export_batch_parallel` in `kiseki-render` preserving deterministic chunk-ordered output and post-cull `AppearanceTable` lookup only.
- [x] Add 1,000,000-unit smoke test (`crates/kiseki-core/tests/scale_1m_smoke.rs`) and 1M release benchmarks in `kernel_bench.rs` and `extract_bench.rs`.
- [x] **Exit Gate**:
  - [x] 1M-unit smoke test verifies exact parity and sub-frame release performance.
  - [x] `cargo clippy --workspace --all-targets -- -D warnings` passes with 0 warnings.

## Phase 4: Multi-Tier LOD `ExportBatch` & Workspace Verification (`kiseki-render` + `kiseki-wgpu`)
- [x] Add `LodExportBatches` (`high`, `medium`, `low`) in `crates/kiseki-render/src/export.rs` (keeping `#[repr(C)]`/`Pod` strictly isolated in `export.rs`).
- [x] Add `KisekiEngine::extract_lod_export_batches` and `extract_lod_export_batches_parallel` for single-pass LOD-bucketed GPU instancing.
- [x] **Exit Gate**:
  - [x] `cargo check --workspace --all-targets` and `cargo clippy --workspace --all-targets -- -D warnings` pass with 0 warnings.
  - [x] `render_extraction_smoke`, `scale_1m_smoke`, and `e2e_showcase_smoke` all pass; `#[repr(C)]`/`Pod` isolation audit passes.

## Verified 1M Release Benchmarks (`eb9223a`)
- Pure parallel columnar position eval (`core_par_eval_1m_positions_only`, 1M units): **786.8 µs** (1.27 Gelem/s)
- Full 1M visible extraction + frustum cull + sqrt-free LOD + post-cull appearance + zero-copy chunked buffers (`extract_chunked_parallel_1m_zero_copy`): **8.02 ms** (124.8 Melem/s)
- Full 1M visible extraction + parallel 64 MB flat scatter (`extract_flat_parallel_1m_reused_scratch`): **14.78 ms** (67.7 Melem/s)

## Recorded Architecture Audit Notes (`ARCHITECTURE.md` v2.2)
All 12 hard Verification Constraints pass. All three recorded engineering follow-ups are now resolved:
1. [x] **Dual storage memory overhead**: Unanchored single-segment units are stored exclusively in `ColumnarStore` via tagged columnar `SegmentId` handles (`SegmentId::COLUMNAR_BIT`), eliminating duplicate `SegmentPool` records (~224 MB saved at 1M units) while materializing into `SegmentPool` lazily on `split_unit`.
2. [x] **Terrain-coupled render extraction (Corollary 1.4)**: Both Tier-1 (`KisekiEngine::extract_semantic_frame_with_terrain`) and Tier-2 (`KisekiEngine::extract_export_batch_with_terrain`) enforce full `t_birth <= t < min(t_raw_death, t_kill, t_wall)` liveness via `TerrainBarrierContext`.
3. [x] **`ExternalInputEvent` replay log & `Trigger` IR combinators (Corollary 7.2)**: Added first-class `TriggerRule` (`WallReflect`, `Homing`) in `kiseki-ir` / `kiseki-dsl` (`on wall_hit: reflect(...)`, `on time(t): homing(...)`), `EntitySnapshot` / `ExternalInputEvent` in `ReplayLog`, and deterministic `SimulationWorld::evaluate_triggers_up_to`.

