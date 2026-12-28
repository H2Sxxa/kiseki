# Kiseki Rendering Pipeline & Custom WGSL Shader Guide

`kiseki-core` is strictly render-agnostic. `kiseki-render` converts `f64` world-space state into camera-relative `f32` GPU instances via the fixed **80-byte `ExportInstanceAbi`** (`5 x vec4<f32>`).

## 1. Fixed 80-Byte GPU Instance Contract

```wgsl
@location(0) pos_radius    : vec4<f32>  // camera-relative xyz + bounding_radius
@location(1) color_rgba    : vec4<f32>  // linear RGBA color
@location(2) material_meta : vec4<f32>  // [emissive, dissolve, atlas_id, lod_tier]
@location(3) params        : vec4<f32>  // custom per-instance parameters
@location(4) shape_extent  : vec4<f32>  // capsules: [half_axis_x, y, z, tube_r]
                                        // non-capsules: [vel_tangent_x, y, z, 0.0]
```

Uniform buffer `@group(0) @binding(0)`:
- `u_camera.view_proj : mat4x4<f32>`
- `u_camera.cam_right : vec4<f32>` (`xyz` = camera right, `w` = `sim_time` in seconds)
- `u_camera.cam_up    : vec4<f32>` (`xyz` = camera up)

## 2. Two Built-in Studio Render Styles
Kiseki Studio supports switching live between two styles (`studio_control(renderStyle: "3d" | "2d")`):

1. **`3d` (`mesh3d`, default)**: DanmakuCore-style dual-shell 3D instanced meshes with `Depth32Float` occlusion:
   - Pass 1 (Opaque, depth-writing): crisp white-hot inner core.
   - Pass 2 (Additive, depth-tested): Fresnel-rimmed colored outer aura shell.
   - Covers 15 procedural 3D meshes (`Sphere`, `Star5`, `Diamond`, `Rice`, `Amulet`, `Butterfly`, `Heart`, `Crescent`, `Torus`, `Capsule`, `Knife`, `Arrow`, `Scale`, `Kunai`, `Oval` across built-in atlas IDs `0..=18`).
2. **`2d` (`billboard`)**: Classic STG camera-facing procedural SDF billboards with optional 3D sphere impostor shading.

## 3. Custom PNG Texture Proxies (`// @texture`)
Kiseki Studio lets you preview custom `extern { asset { ... } }` symbols with local PNG textures — zero JSON or 3D model format lock-in, working identically on Desktop and Web/WASM:

```dmk
// @texture fake_lunar ./fake_lunar.png sphere
// @texture magic_circle textures/circle.png quad
// @texture custom_orb textures/orb.png
extern {
    asset { fake_lunar, magic_circle, custom_orb }
}
```

- **Carriers** (optional 3rd argument):
  - `billboard` (default): camera-facing sprite quad (alpha-blended, depth write OFF).
  - `quad`: 3D world-oriented plane aligned perpendicular to the flight tangent (ideal for magic circles, seals, shields).
  - `sphere`: UV-mapped 3D sphere with `Depth32Float` depth write ON (ideal for fake moons or planets that occlude bullets behind them).
- **Path resolution**:
  - `./` or `../` resolves relative to the `.dmk` file's parent directory.
  - Bare paths (e.g. `textures/moon.png` or `assets/ns/kiseki/assets/moon.png`) resolve relative to the workspace root (paths escaping the workspace are blocked).
  - On Desktop or Web Studio, you can also import `.png` files via the workspace Import button (`textures/<name>.png`).
- **Tint & Bloom**: Sampled texture RGB is multiplied by the shot's `color` and `emissive` (so white shots preserve exact PNG colors while colored shots tint grayscale masks).

## 4. Authoring Custom `.wgsl` Shaders
- Place custom shaders in `assets/shaders/<name>.wgsl`.
- Expose custom `atlas_id` symbols to `.dmk` files using top-level comment directives (use IDs `>= 19` to avoid colliding with built-in `0..=18`):

```wgsl
// @atlas 20 = sakura_petal
// @atlas 21 = hex_rune
```

- Then declare them in `.dmk`: `extern { asset { sakura_petal } }`.
- Keep vertex input locations `0..=4` and `@group(0) @binding(0)` `CameraUniform` intact so Studio can hot-reload the shader cleanly.
