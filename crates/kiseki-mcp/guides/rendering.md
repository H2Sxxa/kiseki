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
   - Covers 8 procedural 3D meshes (`Sphere`, `Star5`, `Diamond`, `Rice`, `Amulet`, `Butterfly`, `Heart`, `Crescent`); capsules & rings seamlessly fall through to the volumetric billboard/beam pipeline.
2. **`2d` (`billboard`)**: Classic STG camera-facing procedural SDF billboards with optional 3D sphere impostor shading.

## 3. Authoring Custom `.wgsl` Shaders
- Place custom shaders in `assets/shaders/<name>.wgsl`.
- Expose custom `atlas_id` symbols to `.dmk` files using top-level comment directives:

```wgsl
// @atlas 14 = sakura_petal
// @atlas 15 = hex_rune
```

- Then import them in `.dmk`: `import asset { sakura_petal }`.
- Keep vertex input locations `0..=4` and `@group(0) @binding(0)` `CameraUniform` intact so Studio can hot-reload the shader cleanly.
