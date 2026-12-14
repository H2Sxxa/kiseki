# kiseki Agent Instructions

## 1. Authority & Scope
- `ARCHITECTURE.md` (v2.2) is the canonical architecture spec; read it before designing or coding.
- `GOAL.md` is the living milestone index. Completed checklists are archived under `docs/archived/`; active checklists live in `goals/*.md`. Work on the active goal file, refine items or add nested sub-items (`  - [ ]`) as needed, and check off `- [ ]` -> `- [x]` only after its gate passes.
- Direct user instructions override both files. Do not implement logic outside the active phase or an explicit task.

## 2. Workspace Boundaries
- Acyclic deps only: `kiseki-ir` (no workspace deps) <- `kiseki-dsl`, `kiseki-core`; `kiseki-core` <- `kiseki-render`.
- `kiseki-core` must never depend on `kiseki-render`, graphics APIs, or host engines.
- No gameplay-specific public modules (`laser`, `bullet`, `billboard`) in `kiseki-render`.

## 3. Hard Red Lines
- **No per-tick integration** (`pos += vel * dt`); trajectory segments are immutable and append-only.
- **Precision**: world coords/time are `f64`; camera-relative `f32` conversion only in `kiseki-render`.
- **ABI**: `#[repr(C)]` and `bytemuck::Pod` only in `kiseki-render` Export ABI—never in IR, core, or Semantic Render IR.
- **Safety**: never assume SDF `L = 1.0`; never use stale `t_wall` for liveness; reject incompatible `.kir` versions atomically.
- **Hot loops**: no `dyn Trait`, dynamic dictionary lookups, or per-query FFI callbacks.

## 4. Rust & Verification Rules
- No `.unwrap()` / `.expect()` in production code; use `thiserror` with contextual errors. Never swallow `Result`.
- Follow DRY, YAGNI, and KISS: reuse existing logic, avoid speculative abstractions, and prefer explicit enums/params over boolean flags in core logic.
- No `#[allow(...)]` to silence new warnings; leave zero new warnings. Write all comments and docs in English.
- Run targeted `cargo check` / `cargo test` for changed crates (`cargo check --workspace` for cross-crate changes). Do not run the full test suite unless explicitly requested or at a release gate.
- Prefer minimal integration/smoke tests on real data paths over fragile mocks.
