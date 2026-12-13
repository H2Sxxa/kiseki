# Goal 03: Full `.dmk` DSL & Spline Pipeline

> **Living Document**: Update this file freely as scope evolves—break down complex tasks into nested sub-items (`  - [ ]`), and refine or reorder details within the active phase whenever needed.

Work through one phase at a time in order unless directed otherwise. Check off an item (`- [x]`) only after verifying it.

## Phase 1: Analytical Curves & Short-Horizon Cubic Hermite Spline IR (`kiseki-ir` + `kiseki-core`)
- [x] Extend `TrajectoryPrimitive` in `crates/kiseki-ir/src/trajectory.rs` with:
  - [x] `CircularArc` (closed-form XZ orbital/spiral arc + Y climb, exact `eval`, conservative `spatiotemporal_aabb`).
  - [x] `CubicHermite` (controlled short-horizon cubic Hermite spline over `[0, duration]` with exact quadratic-derivative-extremum `spatiotemporal_aabb`).
- [x] Add controlled short-horizon spline baker (`bake_hermite_chain`) in `kiseki-ir` with explicit max-segment budget validation.
- [x] Extend `.kir` binary codec (`encode_trajectory` / `decode_trajectory`), `kiseki-core` `transform_trajectory` (yaw + offset), and `max_speed_bound` for `CircularArc` and `CubicHermite`.
- [x] **Exit Gate**:
  - [x] `cargo test -p kiseki-ir --test contract_smoke` and `cargo test -p kiseki-core --test kir_codec_smoke` pass.
  - [x] New `spline_curve_smoke` test verifies analytical `eval`, `spatiotemporal_aabb` containment, `.kir` round-trip, and `sweep_environment` collision on `CircularArc` and `CubicHermite`.
  - [x] `cargo clippy --workspace --all-targets -- -D warnings` passes with 0 warnings.

## Phase 2: Full `.dmk` Authoring Hierarchy & Multi-Pattern Lowering (`kiseki-dsl`)
- [x] Extend `kiseki-dsl` AST, parser, and compiler (preserving 100% compatibility with existing `shot` + `repeat N ring` syntax):
  - [x] Add `arc(...)` and `spline(...)` trajectory expressions in `shot` blocks.
  - [x] Add `point(...)`, `fan(...)`, and `spiral(...)` spawn distribution patterns alongside `ring(...)` (with optional `phase` in degrees).
  - [x] Add `emitter <name> { ... }` and `spell <name> { duration: ...; phase <name> { emit ... } }` authoring hierarchy blocks.
  - [x] Enforce compile-time resource budgets (max instance count and max spline segment count) to prevent pattern explosion.
- [x] **Exit Gate**:
  - [x] `cargo test -p kiseki-dsl --test compiler_smoke` and new `dsl_full_smoke` test pass.
  - [x] `cargo clippy -p kiseki-dsl --all-targets -- -D warnings` passes with 0 warnings.

## Phase 3: Static `BindingManifest` & Load-Time Capability Validation (`kiseki-ir` + `kiseki-dsl` + `kiseki-core`)
- [ ] Add `BindingManifest` (`BindingEntry`, `BindingKind`, required/optional status, explicit deterministic defaults, required entity tags) to `kiseki-ir` and encode/decode it in `.kir`.
- [ ] Parse `bindings { ... }` and `requires { tag(...) }` declarations in `kiseki-dsl` and emit `KirProgram::manifest`.
- [ ] Add `HostBindings` and `SimulationWorld::load_kir_program_with_bindings` in `kiseki-core`, atomically rejecting missing required bindings without mutating world state.
- [ ] **Exit Gate**:
  - [ ] Binding manifest `.kir` round-trip and atomic rejection smoke tests pass.
  - [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes with 0 warnings.

## Phase 4: Actionable Diagnostics, LSP Upgrade & Showcase Update (`kiseki-dsl` + `kiseki-lsp` + `kiseki-wgpu`)
- [ ] Upgrade `DslError` diagnostics with actionable fix suggestions (e.g., explicit `bound: L` for `warp(...)`, budget guidance).
- [ ] Update `kiseki-lsp` completions, hover (trajectory kind + Lipschitz bound), and go-to-definition for `spell`, `emitter`, `bindings`, `fan`, `spiral`, `arc`, and `spline`.
- [ ] Add a rich `.dmk` spell demo and verify `kiseki-wgpu` end-to-end showcase compilation and extraction.
- [ ] **Exit Gate**:
  - [ ] `cargo check --workspace --all-targets` and `cargo clippy --workspace --all-targets -- -D warnings` pass with 0 warnings.
  - [ ] `compiler_smoke`, `dsl_full_smoke`, `lsp_smoke`, and `e2e_showcase_smoke` all pass.
