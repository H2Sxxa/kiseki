# Goal 01: Bootstrap & Core Vertical Slice

> **Living Document**: Update this file freely as scope evolves—break down complex tasks into nested sub-items (`  - [ ]`), and refine or reorder details within the active phase whenever needed.

Work through one phase at a time in order unless directed otherwise. Check off an item (`- [x]`) only after verifying it.

## Phase 1: Minimal `kiseki-ir` Semantic Contract
- [x] Initialize 4-crate Cargo workspace (`kiseki-ir`, `kiseki-core`, `kiseki-dsl`, `kiseki-render`).
- [x] Add `thiserror` to `crates/kiseki-ir/Cargo.toml` and define typed, contextual error types for schema, anchor, and Lipschitz validation failures.
- [x] Align versioned `.kir` `ProgramHeader` (`SchemaVersion { major, minor, patch }` + `bytecode_len`) and define the canonical `MAX_ANCHOR_DEPTH` compile-time constant in `kiseki-ir`.
- [x] Define minimal closed-form trajectory primitives (`f64` world coords/time) and deterministic spatiotemporal AABB contracts.
- [x] Define minimal SDF primitives (`Sphere`, `Capsule`) and combinators with mandatory explicit or statically derived upper Lipschitz bounds (never silently assume `L = 1.0`).
- [x] **Exit Gate**:
  - [x] `cargo check -p kiseki-ir` passes with 0 warnings.
  - [x] `cargo metadata --no-deps` confirms `kiseki-ir` has 0 workspace dependencies.
  - [x] `cargo test -p kiseki-ir --test contract_smoke` (`crates/kiseki-ir/tests/contract_smoke.rs`) passes all 3 cases:
    - [x] Valid `Sphere` + `Capsule` combinator propagates upper Lipschitz bound accurately.
    - [x] Invalid or unprovable Lipschitz bound returns a typed error.
    - [x] Deterministic spatiotemporal AABB evaluation matches expected bounds.

## Phase 2: `kiseki-core` Thin Vertical Slice
> **Scope Guard**: Do NOT implement spatial hashing or collision detection in this phase (deferred to Phase 3).
- [ ] Verify `crates/kiseki-core` depends only on `kiseki-ir` (no graphics/render/host deps).
- [ ] Define the pure-data `AppearanceState` contract in `kiseki-core` before implementing appearance evaluation.
- [ ] Implement append-only segment pool (`Copy-on-Time-Split`) with SoA/hybrid hot layout and cold side-tables.
- [ ] Implement event-written control metadata (`t_kill`, `seg_offset`, `seg_count`, `Anchor` handles) with runtime depth checks against `kiseki_ir::MAX_ANCHOR_DEPTH`.
- [ ] Implement `O(1)` post-location segment evaluation, `O(log n)` random lookup, and amortized `O(1)` sequential cursor lookup.
- [ ] Implement pure `eval_appearance(segment, dt) -> AppearanceState` with event-baked counters in `SegmentHeader`.
- [ ] **Exit Gate**: Time-reversibility smoke test (bit-exact within same binary/target) passes; `cargo check -p kiseki-core` passes with 0 warnings; zero graphics/render deps in `kiseki-core`.

## Phase 3: Collision, `t_wall` Barrier & Sliding Spatial Hash
- [ ] Implement read-only `EnvironmentField` / `EnvironmentSnapshot` contract and tolerance-bounded Conservative Advancement + 3D DDA.
- [ ] Implement `world_epoch` (batch-incremented), `RegionVersion`, and `DirtyRegionIndex` for localized `t_wall` invalidation and on-demand fallback.
- [ ] Implement sliding-window (`[t_now, t_now + ΔW]`) hierarchical multi-scale spatial hash with deterministic window-preserving eviction (`O(k)` per cell).
- [ ] Implement bitmask-filtered (`collision_group` / `collision_mask`) asymmetric interaction with chronological `t_hit` resolution.
- [ ] **Exit Gate**: Zero-tunneling voxel bounce test, stale `t_wall` rejection test, and localized dirty-region invalidation test pass.

## Phase 4: `.kir` Binary Codec & Version Rejection
- [ ] Implement deterministic binary `.kir` serialization/deserialization in `kiseki-ir`.
- [ ] Implement atomic schema-version validation at the `kiseki-core` load boundary.
- [ ] **Exit Gate**: `.kir` round-trip test passes; incompatible major schema versions are rejected atomically.

## Phase 5: `kiseki-dsl` Minimal Compiler
- [ ] Verify `crates/kiseki-dsl` depends only on `kiseki-ir`.
- [ ] Implement minimal `.dmk` parser, static Lipschitz validation, isomorphic `Repeat` branch folding, and `.kir` emitter.
- [ ] **Exit Gate**: Compiling an alternating `Repeat` ring folds into `<= 2` shared curve templates; unprovable Lipschitz expressions fail at compile time.

## Phase 6: `kiseki-render` Two-Tier Extraction & Export ABI
> **Scope Guard**: Complete `kiseki-render` before integrating any host (studio or Minecraft) so host adapters never dictate Render IR.
- [ ] Verify `crates/kiseki-render` depends on `kiseki-core`.
- [ ] Implement `repr(Rust)` Semantic Render IR, frustum culling, distance/LOD classification, post-cull `eval_appearance`, and camera-relative `f32` conversion.
- [ ] Implement fixed-layout `#[repr(C)] + bytemuck::Pod` Export ABI layer strictly isolated from semantic IR and core.
- [ ] **Exit Gate**: Audit confirms `#[repr(C)]`/`Pod` appears only in export modules; headless simulation runs without invoking `kiseki-render`.

## Phase 7: External Host Integration
- [ ] Build external host adapter (preview studio or Minecraft FFI adapter) using batched `EnvironmentSnapshot` deltas and fixed-width dynamic slots (zero per-query FFI callbacks).
- [ ] **Exit Gate**: End-to-end showcase runs deterministically through `.dmk` -> `.kir` -> `kiseki-core` -> `kiseki-render`.