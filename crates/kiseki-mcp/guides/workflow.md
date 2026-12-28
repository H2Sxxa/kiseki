# Kiseki AI Authoring & Verification Workflow

Follow this loop whenever creating or editing Kiseki spells, worlds, or shaders:

1. **Read the relevant guide** via `get_guide` (`spells`, `danmaku`, `worlds`, or `rendering`) and inspect existing workspace files with `list_workspace_assets`.
2. **Author cleanly**:
   - Keep `.dmk` strictly decoupled from concrete `.world` entity names (use `extern { asset { ... } anchor { ... } tag { ... } }`).
   - Add `// @world <world_name>` at the top of `.dmk` when pairing with a scenario.
   - Save files under `assets/spells/*.dmk`, `assets/worlds/*.world`, `assets/shaders/*.wgsl`.
3. **Validate syntax & contracts**:
   - Call `validate_dmk` on `.dmk` source and `validate_world` on `.world` source until both return 0 diagnostics.
4. **Simulate & verify headlessly**:
   - Call `inspect_spell` with your `dmk_source` (and optional `world_source`) and check:
     - `total_spawns > 0`
     - `samples` show active units at expected timestamps
     - `replay_events` / `transitioned_units` confirm triggers (`on enter`, `on exit`, `on time`) actually fired.
5. **Live preview in Kiseki Studio** (if Studio is running):
   - Call `studio_open_scene(dmk: "...", world: "...", refresh: true)` to load your edits immediately.
   - Call `studio_control(simTime: ..., renderStyle: "3d" | "2d", cameraPreset: "persp" | "top" | "side")` to inspect specific moments.
   - Call `studio_status` to confirm live telemetry and zero Studio diagnostics.
