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
- [ ] Add `crates/kiseki-core/src/columns.rs` with 32,768-element chunked append-only columnar buckets per trajectory archetype (`Static`, `Linear`, `ConstantAcceleration`, `CircularArc`, `CubicHermite`), storing only `AppearanceId` (4 B) instead of inline `AppearanceProgram` (80 B).
- [ ] Keep `UnitTable::t_kill`, `split_unit`, and anchored units 100% exact and time-reversible (never overwrite historical trajectory parameters).
- [ ] Add `SimulationWorld::for_each_alive_columnar` and `ColumnarChunkRef` batch evaluation APIs enabling LLVM auto-vectorization over contiguous `&[f64]` columns.
- [ ] **Exit Gate**:
  - [ ] Parity test verifies bit-identical positions and `AppearanceState`s between columnar evaluation and `for_each_alive_position` across static/linear/accel/arc/hermite, splits, kills, and anchors.
  - [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes with 0 warnings.

## Phase 3: 32k-Chunk Parallel Execution (`rayon`) & 1M-Unit Benchmarks (`kiseki-core` + `kiseki-render`)
- [ ] Add `rayon` dependency for lock-free read-only parallel evaluation across 32k columnar chunks.
- [ ] Add `KisekiEngine::extract_export_batch_parallel` in `kiseki-render` preserving deterministic chunk-ordered output and post-cull `AppearanceTable` lookup only.
- [ ] Add 1,000,000-unit smoke test (`crates/kiseki-core/tests/scale_1m_smoke.rs`) and 1M release benchmarks in `kernel_bench.rs` and `extract_bench.rs`.
- [ ] **Exit Gate**:
  - [ ] 1M-unit smoke test verifies exact parity and sub-frame release performance.
  - [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes with 0 warnings.

## Phase 4: Multi-Tier LOD `ExportBatch` & Workspace Verification (`kiseki-render` + `kiseki-wgpu`)
- [ ] Add `LodExportBatches` (`high`, `medium`, `low`) in `crates/kiseki-render/src/export.rs` (keeping `#[repr(C)]`/`Pod` strictly isolated in `export.rs`).
- [ ] Add `KisekiEngine::extract_lod_export_batches` and `extract_lod_export_batches_parallel` for single-pass LOD-bucketed GPU instancing.
- [ ] **Exit Gate**:
  - [ ] `cargo check --workspace --all-targets` and `cargo clippy --workspace --all-targets -- -D warnings` pass with 0 warnings.
  - [ ] `render_extraction_smoke`, `scale_1m_smoke`, and `e2e_showcase_smoke` all pass; `#[repr(C)]`/`Pod` isolation audit passes.
