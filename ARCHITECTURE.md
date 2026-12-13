# Kiseki Core Architecture: Fundamental Axioms & Verification Constraints (v2.2)

**Kiseki** is a pure-Rust, deterministic, analytical 3D danmaku and spatial field simulation kernel. It replaces per-tick kinematic integration with closed-form piecewise trajectories, Lipschitz-bounded continuous 3D Signed Distance Fields (SDF), epoch-versioned environment snapshots, and window-indexed mutable spatial acceleration. The kernel remains independent of specific game engines, hosts, and graphics APIs.

This document defines both the architectural invariants and the numerical/engineering contracts required to implement them without contradiction.

---

## 0. Canonical Terms

- **Kinematic state**: a value advanced by elapsed time, such as `position += velocity * dt`. It is prohibited in the kernel.
- **Closed-form trajectory**: an immutable analytical segment evaluated from local time `tau`.
- **Control metadata**: event-written bookkeeping such as `t_kill`, `seg_offset`, `seg_count`, and `Anchor` parent handles. It changes only at discrete event timestamps, never through per-tick integration.
- **Derived cache**: recomputable data such as `t_wall`. It carries a `world_epoch`, affected `RegionVersion` data, and dirty-region dependencies. It is never treated as immutable trajectory history.
- **RegionVersion**: a per-chunk or per-section version updated only when that region changes. It supports localized cache invalidation.
- **Dirty-region index**: a spatial index of changed regions retained until no live cache depends on an older epoch. It prevents a global epoch bump from invalidating every trajectory.
- **External input event**: a timestamped host input such as a homing target position or a world edit notification, replayed deterministically.
- **Environment snapshot**: Rust-owned read-only terrain data used by kernel queries. Static and quasi-static hosts provide it through epochs and batched deltas, never per-query FFI callbacks.
- **`.kir`**: versioned, self-contained compiled simulation bytecode emitted by `kiseki-dsl` and consumed by `kiseki-core`.
- **Semantic Render IR**: backend-agnostic, `repr(Rust)` render descriptors consumable by CPU renderers, debuggers, and tests.
- **Export ABI**: fixed-layout `#[repr(C)] + bytemuck::Pod` data used only for zero-copy GPU upload or coarse FFI boundaries.

---

## 1. Workspace, Data Flow, and Dependency Graph

The workspace has four crates with a strictly acyclic dependency graph:

- **`kiseki-core`**: analytical simulation kernel, SDF collision, spatial indexing, deterministic event handling. It owns pure-data appearance evaluation. It has no graphics or game-engine dependency.
- **`kiseki-ir`**: versioned `.kir` bytecode, program headers, and closed-form primitive definitions. It has no workspace dependencies.
- **`kiseki-dsl`**: `.dmk` parser, static folding compiler, and `.kir` emitter.
- **`kiseki-render`**: semantic Render IR, camera-relative expansion, culling/LOD extraction, and the export ABI.

Data flow is unidirectional:

```text
.dmk -> kiseki-dsl -> kiseki-ir (.kir) -> kiseki-core -> kiseki-render -> Host
```

Crate dependencies are also unidirectional and are not the same as data flow:

```text
kiseki-ir       (no workspace dependencies)
kiseki-dsl      -> kiseki-ir
kiseki-core     -> kiseki-ir
kiseki-render   -> kiseki-core
```

No crate may depend on `kiseki-render` except a host backend. `kiseki-core` must never depend on a renderer, graphics API, or host engine.

---

## Axiom I: Kinematic Statelessness & Immutable Trajectory History

> **Simulation units hold no per-tick integrated kinematic state (`pos += vel * dt` is prohibited). Kinematics and appearance are defined by immutable, closed-form functions $S(\Delta t)$ anchored at a local spatiotemporal origin, with explicit event-written control metadata and epoch-versioned derived caches.**

### Corollary 1.1 (Kinematics vs. Control Metadata)

Trajectory geometry is immutable and may be queried at any continuous timestamp. Event-written metadata may change lifecycle decisions, segment slices, and Anchor handles, but never changes an already-emitted curve payload in place.

`t_kill` is written at an event timestamp. `seg_offset` and `seg_count` may be updated when a new segment is appended. These are control metadata, not time-integrated kinematic state.

### Corollary 1.2 (Copy-on-Time-Split)

External interventions or conditional triggers truncate the active interval at $t_{\mathrm{split}}$ and append a new immutable segment to the append-only segment pool. Existing segment payloads are never overwritten.

### Corollary 1.3 (Complexity Contract)

- Single-segment evaluation is $O(1)$ after the segment is located.
- Random-time segment location is $O(\log n)$ unless a deterministic time index provides a tighter bound.
- Sequential forward simulation may use a monotonic tail cursor, giving amortized $O(1)$ location on the hot path.
- Anchor-chain evaluation is $O(\mathrm{depth})$. The compiler enforces `MAX_ANCHOR_DEPTH`, or the runtime precomputes the world transform. Unbounded Anchor trees are forbidden.
- Anchors are immutable transform programs or event-written handles, not a mutable scene graph.

### Corollary 1.4 (Region-Versioned Derived Caches and the `t_wall` Barrier)

`t_wall` is a derived terrain-impact cache, not immutable trajectory history. Its validity is governed by three coordinated mechanisms:

- `world_epoch: u64`: a global monotonic snapshot and event-order identifier. It increments once per environment delta batch, never once per changed block.
- `RegionVersion`: per-chunk or per-section versions updated only for regions affected by the batch.
- `DirtyRegionIndex`: a spatial index of changed regions retained until no live cache depends on an older epoch.

Liveness is defined as:

```text
alive(T) = t_birth <= T < min(t_raw_death, t_kill, wall_hit(T, world_epoch, dirty_regions))
```

A `t_wall` entry records the epoch and region versions from which it was computed. When `world_epoch` advances, the entry is stale only if the projectile's future swept AABB intersects a dirty region that changed since the entry's checked epoch.

- No intersection: the entry may be stamped forward to the current epoch without recomputation.
- Intersection: recompute the wall hit over the affected future interval `[max(T_sim, first_dirty_time), +infinity)` before returning a liveness result.
- Dirty rate above the region budget: temporarily disable prebaking for that region and use the current `EnvironmentSnapshot` with on-demand DDA or Conservative Advancement. This fallback is correctness-preserving; prebaking may resume after the region stabilizes.

A global epoch bump alone must never invalidate every active projectile. **A stale `t_wall` must never participate in liveness evaluation.**

---

## Axiom II: Conservative Continuous Field & Environment Collision

> **Collision detection is conservative spatiotemporal sweeping over continuous 3D Signed Distance Fields and read-only environment snapshots within explicit numerical tolerances.**

### Corollary 2.1 (Unified Geometry & Environment Query Contract)

Dynamic projectiles and beams are represented as 3D SDF fields $\Phi(\mathbf{p}, t)$ with analytical transforms. Terrain is exposed through a read-only `EnvironmentField` backed by an immutable `EnvironmentSnapshot` for the current `world_epoch`, including its affected `RegionVersion` map. Supported terrain representations include voxel fields, mesh BVHs, and analytical arenas.

### Corollary 2.2 (Tolerance-Bounded Conservative Advancement)

Given a valid upper Lipschitz bound $L$, maximum iteration count $N_{\max}$, and convergence tolerance $\epsilon$, Conservative Advancement, fused with 3D DDA or BVH traversal where appropriate, computes a conservative non-tunneling first-contact estimate $t_{\mathrm{hit}} \in [t_1, t_2]$ and a numerically estimated surface normal.

The kernel does not promise exact analytical roots for arbitrary non-normalized SDFs or smooth CSG. It promises conservative non-tunneling under a valid Lipschitz contract and bounded numerical tolerance.

### Corollary 2.3 (Static Lipschitz Validation)

Every SDF primitive must declare or derive a valid upper Lipschitz bound. `min`, `max`, `smooth-min`, rigid transforms, and scaling combinators must validate bound propagation at compile time.

If a bound cannot be proven:

- the compiler rejects the expression, or
- the author supplies an explicit conservative bound.

The runtime may never silently assume $L = 1.0$.

---

## Axiom III: Window-Indexed Mutable Spatial Acceleration

> **Analytical curve segments remain immutable; the sliding-window spatial hash is the kernel's sole mutable acceleration structure. Broad-phase queries scale with local spatial density rather than global entity count.**

### Corollary 3.1 (Sliding Time-Window Registration)

Multi-second trajectories are never registered globally. The mutable spatial hash indexes active swept AABBs only within a bounded lookahead window $[t_{\mathrm{now}}, t_{\mathrm{now}} + \Delta W]$.

### Corollary 3.2 (Window-Preserving Deterministic Re-indexing)

Each spatial index entry preserves its original `(indexed_t_start, indexed_t_end)` window or compact `CellRange`. Re-evaluating the analytical AABB over that preserved window reproduces the cell coordinates needed for eviction without per-projectile back-pointers.

Cell lists use compact `Vec<SegmentId>` plus `swap_remove`. Removal is therefore $O(k)$ where $k$ is local cell density. The $O(1)$ claim applies only to recomputing cell coordinates, not to locating the segment inside a cell. Multi-scale bucketing keeps $k$ small.

### Corollary 3.3 (Platform-Scoped Numerical Reproducibility)

Re-evaluating the same analytical data yields bit-identical results only within the same compiled binary, target architecture, and deterministic floating-point configuration. Cross-platform consistency is guaranteed only within declared numerical tolerances and is anchored through synchronized event streams, not through assumptions of cross-architecture float parity.

### Corollary 3.4 (Hierarchical Multi-Scale Bucketing)

Spatial hashes are stratified by geometric scale so dense micro-projectiles do not pollute cells used by macro beams or spatial fields. Large objects must not be inserted into fine-grid cells as enormous AABBs.

---

## Axiom IV: Asymmetric Interaction & Controlled Spline Fallback

> **Multi-body interactions are reduced to bitmask-filtered asymmetric queries. Non-analytical force fields are isolated behind a controlled numerical baking pipeline.**

### Corollary 4.1 (Bitmask Stratification & Causal Resolution)

Indiscriminate $N \times N$ self-collision is prohibited. Units carry `collision_group` and `collision_mask` bitmasks. Only explicitly interactive groups construct relative trajectories $\Delta \mathbf{p}(t) = \mathbf{p}_A(t) - \mathbf{p}_B(t)$ inside shared cells.

Multi-body contacts within the same evaluation interval are resolved in chronological $t_{\mathrm{hit}}$ causal order. "Same evaluation interval" replaces tick-oriented language; the kernel itself has no tick.

### Corollary 4.2 (Controlled Short-Horizon Spline Fallback)

Per-frame numerical integration in the hot evaluation loop is forbidden.

For force fields without closed-form solutions, numerical integration is permitted only:

- offline, or
- at discrete event boundaries,

over a bounded horizon $\Delta T_{\mathrm{bake}}$, with a deterministic fixed step $\Delta \tau$ and an explicit error bound. The output is appended as immutable `CubicSpline` segments and then evaluated through the normal closed-form segment path.

---

## Axiom V: Snapshot-Backed Material & Appearance Contract

> **The kernel performs zero pixel rasterization, yet evaluates deterministic material semantics into graphics-API-agnostic appearance data in $O(1)$ time after locating the active segment.**

### Corollary 5.1 (Core-Owned Appearance Evaluation)

`kiseki-core` owns the pure function:

```text
eval_appearance(segment, dt) -> AppearanceState
```

`AppearanceState` is plain data. It may contain chromaticity, emissive intensity, dissolve state, texture atlas identifiers, and generic material parameters. It never contains GPU handles, backend pipeline objects, or host engine types.

### Corollary 5.2 (Event-Baked State Counters)

Material expressions may bind to local segment time and discrete lifecycle counters such as `bounce_count` or `trigger_generation`. Counters are baked into immutable `SegmentHeader` fields when a segment is created or split. The renderer never walks event history to reconstruct a counter.

### Corollary 5.3 (Geometric-Visual Isomorphism)

Visual transforms and material timelines share the same segment lifecycle as physical trajectories. Hitbox and appearance remain aligned at arbitrary asynchronous render frame rates.

---

## Axiom VI: Two-Tier Render Extraction & Zero-Copy Export ABI

> **The simulation kernel has zero awareness of graphics backends. Semantic render extraction is separated from the fixed-layout export ABI.**

### Corollary 6.1 (Semantic Render IR vs. Export ABI)

`kiseki-render` has two explicit layers:

1. **Semantic Render IR (`repr(Rust)`)**: backend-agnostic visible geometry and instance descriptors, consumable by CPU renderers, debuggers, and tests.
2. **Export ABI (`#[repr(C)] + bytemuck::Pod`)**: flat, fixed-layout buffers written only at the GPU upload or coarse FFI boundary.

Only the export layer may use `#[repr(C)]`. Semantic IR types must remain `repr(Rust)`.

### Corollary 6.2 (Extraction Pipeline)

Given a view frustum, camera snapshot, and timestamp, `kiseki-render` performs frustum culling, distance/LOD classification, and camera-relative expansion. It may call `eval_appearance` only after culling and LOD selection. It writes semantic descriptors, then optionally projects them into the export ABI.

`RenderFrame` and other render data never cross the network protocol. Clients regenerate them from synchronized programs, time anchors, and events.

### Corollary 6.3 (Zero-Overhead Headless Execution)

In authoritative server, verification, and replay modes, `kiseki-render` is not invoked. Culling, geometry expansion, and appearance evaluation are therefore skipped entirely. The kernel still remains fully functional for simulation and collision.

---

## Axiom VII: Declarative Core & Deterministic External Inputs

> **Core kinematics, geometry, local triggers, and material parameters are compiled from `.dmk` into self-contained versioned `.kir` bytecode. Dynamic host inputs enter through a timestamped deterministic event log.**

### Corollary 7.1 (Orthogonal Primitives & Isomorphic Folding)

`kiseki-ir` contains orthogonal closed-form primitives with statically derived Lipschitz bounds and spatiotemporal AABBs, plus control combinators such as `Sequence`, `Compose`, `Repeat`, and `Trigger`.

For `Repeat` topologies, the compiler performs isomorphic branch folding: repeated instances share curve templates and carry lightweight per-instance offsets and parameters.

### Corollary 7.2 (Domain Boundary)

`.dmk` governs deterministic core kinematics, geometry, local triggers, and material parameters.

Host gameplay logic such as health, damage rules, AI decisions, and player progression remains outside the kernel. Any host state required by deterministic simulation, such as a homing target position, a terrain edit, or an externally toggled gate, must enter as a timestamped `ExternalInputEvent`.

Deterministic replay requires identical `.kir` bytecode, identical external input history, and a synchronized world clock.

### Corollary 7.3 (Versioned Program Contract)

Every `.kir` payload begins with a program header containing the schema version and payload length. A loader must reject incompatible major versions at the boundary. It must not attempt best-effort interpretation of unknown bytecode.

---

## Axiom VIII: Hot-Cold Memory Isolation & Dual-Mode Extensibility

> **Simulation throughput is governed by cache locality. The kernel supports both Rust compile-time monomorphization and fixed-slot dynamic host schemas without vtable or dictionary access in hot loops.**

### Corollary 8.1 (Physical Hot-Cold Segregation)

Active intervals, preserved spatial windows, collision bitmasks, segment ranges, and SDF references are packed into cache-conscious SoA/hybrid arrays. Host gameplay payloads are isolated in batch-shared cold side-tables that the hot simulation loop never touches.

### Corollary 8.2 (Static Generic vs. Fixed-Slot FFI Schema)

- **Rust-native hosts** inject custom `EnvironmentField` and `MaterialSchema` types through generic monomorphization for zero-overhead static layout and LLVM inlining.
- **External, JVM, or FFI hosts** register dynamic schemas mapped onto preallocated fixed-width slots, such as `[f32; 8]` render slots and `[u64; 4]` cold event slots. The Rust hot loop performs no dynamic dictionary lookup and no per-query FFI callback.

### Corollary 8.3 (Environment Snapshot Ownership)

FFI and Java hosts must batch terrain or voxel deltas into a Rust-owned `EnvironmentSnapshot`, increment `world_epoch` once per batch, and update only the affected `RegionVersion` entries and `DirtyRegionIndex`. The kernel hot loop queries only local snapshot memory.

Per-query cross-ABI callbacks into Minecraft or another host are forbidden. Host code may observe results only at coarse boundaries.

---

## Axiom IX: Multi-Host Static Adaptation & Data-Driven Tooling

> **The kernel is a zero-engine-dependency static library for Rust-native hosts and a coarse-grained FFI facade for external hosts, with all live tooling confined to versioned deterministic data boundaries.**

### Corollary 9.1 (Zero-Vtable Hot Loops)

Hot simulation loops must never cross a dynamic library ABI or dispatch through dynamic trait objects. Rust-native hosts use generic injection and monomorphization. External hosts use coarse-grained batch entry points and fixed-slot schemas.

Dynamic dispatch, if present, is confined to the outer host adapter and never appears inside per-projectile or per-segment evaluation.

### Corollary 9.2 (Versioned Hot Reload)

Live iteration and cross-process synchronization are achieved by hot-swapping versioned `.kir` bytecode and scene payloads. The loader validates the schema and program header before activation. Incompatible versions are rejected at the boundary; they are never partially loaded.

### Corollary 9.3 (Offline Tooling)

Editors, importers, procedural generators, and level converters operate offline or out-of-band. They emit `.dmk`, `.kir`, or versioned scene assets. They do not inject dynamic code into the simulation hot path.

---

## Verification Constraints

The following constraints are implementation gates, not suggestions:

1. The crate dependency graph is acyclic and matches Section 1.
2. `kiseki-core` contains no graphics, host-engine, or render dependency.
3. `#[repr(C)]` and `bytemuck::Pod` appear only in the `kiseki-render` export layer.
4. `world_epoch` increments once per environment delta batch; per-block epoch churn is prohibited.
5. A terrain edit invalidates only projectiles whose future swept AABBs intersect a dirty region changed since their cached epoch.
6. A stale `t_wall` is never used for liveness; the dirty-region barrier or the on-demand fallback is enforced before every affected query.
7. Random-time segment lookup and Anchor depth are measured against their declared complexity contracts.
8. Every SDF expression has a validated or explicitly declared Lipschitz bound; no implicit $L = 1.0$.
9. Spatial index eviction is documented as $O(k)$ per touched cell unless a stronger cell-slot design is introduced.
10. No per-query FFI callback occurs inside the simulation hot loop; environment updates are batched snapshots/deltas.
11. Headless execution never invokes `kiseki-render`.
12. `.kir` loading rejects incompatible schema versions atomically.
