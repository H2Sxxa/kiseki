# Goal 02: Performance & Scale

> **Living Document**: Update this file freely as scope evolves—break down complex tasks into nested sub-items (`  - [ ]`), and refine or reorder details within the active phase whenever needed.

Work through one phase at a time in order unless directed otherwise. Check off an item (`- [x]`) only after verifying it.

## Phase 1: Benchmark Harness & Complexity Contract Verification
- [x] Add `criterion` as a dev-dependency in `crates/kiseki-core/Cargo.toml` (keeping production dependencies untouched).
- [x] Add microbenchmarks (`crates/kiseki-core/benches/kernel_bench.rs`) covering:
  - [x] `locate_segment_random` (`O(log n)`) vs `locate_segment_sequential` (amortized `O(1)`) across 1, 16, and 256 split segments.
  - [x] `AnchorTable::eval_world_offset` across depths `0..=MAX_ANCHOR_DEPTH`.
  - [x] 10,000-unit hot evaluation (`eval_position_at` + `eval_appearance`).
- [x] Add an automated complexity-contract verification test (`crates/kiseki-core/tests/complexity_contract.rs`) confirming sequential lookup, random lookup, and anchor depth stay within declared asymptotic bounds.
- [x] **Exit Gate**:
  - [x] `cargo bench -p kiseki-core --no-run` compiles with 0 warnings.
  - [x] `cargo test -p kiseki-core --test complexity_contract` passes.

## Phase 2: Chunk-Indexed Voxel Environment SDF (`O(1)` Local Queries)
- [x] Replace the $O(V)$ full-set scan in `VoxelEnvironmentSnapshot::signed_distance` with chunk-bucketed (`RegionCoord`) local neighborhood search while preserving exact Euclidean distance and proven `L = 1.0`.
- [x] Preserve single-increment batch `world_epoch` semantics and localized `RegionVersion` / `DirtyRegionIndex` invalidation.
- [x] Add a large-arena (10,000+ solid voxels) collision benchmark and correctness smoke test comparing chunk-indexed SDF against exact brute-force distance on sampled points.
- [x] **Exit Gate**:
  - [x] `cargo clippy -p kiseki-core --all-targets -- -D warnings` passes with 0 warnings.
  - [x] Large-arena `sweep_environment` and `WallBarrier` tests pass with exact distance parity and sub-millisecond query latency.

## Phase 3: Multi-Scale Spatial Hash Tuning & Zero-Allocation Broad-Phase
- [x] Add reusable scratch-buffer broad-phase API (`query_aabb_into`) using generation-stamped deduplication instead of per-query `HashSet` heap allocations.
- [x] Optimize `resolve_pair_interactions` to reuse scratch buffers and avoid redundant per-unit allocations in hot loops.
- [x] Verify local-density scaling: querying a local cell in a 10,000-unit spatially distributed world scales with local cell density `k` rather than global unit count `N`.
- [x] **Exit Gate**:
  - [x] Broad-phase benchmark shows measurable speedup and flat local-density query time from 1,000 to 10,000 units.
  - [x] All existing `collision_barrier_smoke` tests continue to pass with 0 warnings.

## Phase 4: Cache-Line / Batch Evaluation & 10k-Unit Render Extraction
- [ ] Add cache-friendly batch evaluation helpers in `kiseki-core` operating directly on hot SoA slices without touching `ColdSideTable`.
- [ ] Optimize `KisekiEngine::extract_semantic_frame` and `extract_export_batch` to exploit contiguous SoA iteration and minimize per-unit lookup overhead.
- [ ] Add a 10,000-unit render extraction benchmark in `crates/kiseki-render/benches/extract_bench.rs` verifying sub-frame (`< 2ms` release) extraction + zero-copy `ExportBatch` projection.
- [ ] **Exit Gate**:
  - [ ] `cargo check --workspace --all-targets` and `cargo clippy --workspace --all-targets -- -D warnings` pass with 0 warnings.
  - [ ] 10,000-unit simulation + extraction benchmark meets target budget; `#[repr(C)]`/`Pod` remains strictly isolated in `kiseki-render/src/export.rs`.
