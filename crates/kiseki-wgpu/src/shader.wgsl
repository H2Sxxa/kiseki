// Instanced camera-relative 3D billboard shader consuming kiseki-render's
// 64-byte ExportInstanceAbi directly via zero-copy vertex instancing.

struct CameraUniform {
    view_proj: mat4x4<f32>,
    right_vec: vec4<f32>,
    up_vec: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u_camera: CameraUniform;

struct InstanceInput {
    @location(0) pos_radius: vec4<f32>,
    @location(1) color_rgba: vec4<f32>,
    @location(2) material_meta: vec4<f32>,
    @location(3) params: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) quad_uv: vec2<f32>,
    @location(1) color_rgba: vec4<f32>,
    @location(2) emissive: f32,
    @location(3) dissolve: f32,
};

@vertex
fn vs_main(
    @builtin(vertex_index) vertex_index: u32,
    inst: InstanceInput,
) -> VertexOutput {
    // Two-triangle fullscreen-facing quad in [-1, 1]^2
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let corner = corners[vertex_index];
    let radius = max(inst.pos_radius.w, 0.05);

    // Camera-relative position expanded along camera right/up basis
    let rel_pos = inst.pos_radius.xyz
        + u_camera.right_vec.xyz * (corner.x * radius)
        + u_camera.up_vec.xyz * (corner.y * radius);

    var out: VertexOutput;
    out.clip_position = u_camera.view_proj * vec4<f32>(rel_pos, 1.0);
    out.quad_uv = corner;
    out.color_rgba = inst.color_rgba;
    out.emissive = inst.material_meta.x;
    out.dissolve = inst.material_meta.y;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let dist = length(in.quad_uv);
    if dist > 1.0 {
        discard;
    }

    // Soft analytical danmaku orb: bright core + colored halo
    let core = smoothstep(0.55, 0.0, dist);
    let halo = smoothstep(1.0, 0.2, dist);
    let alpha = halo * in.color_rgba.a * (1.0 - clamp(in.dissolve, 0.0, 1.0));
    if alpha <= 0.01 {
        discard;
    }

    let base_rgb = mix(in.color_rgba.rgb, vec3<f32>(1.0, 1.0, 1.0), core * 0.75);
    let lit_rgb = base_rgb * (0.65 + in.emissive * 0.55);
    return vec4<f32>(lit_rgb, alpha);
}
