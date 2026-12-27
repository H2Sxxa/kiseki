// Kiseki Studio — Custom `@texture` Visual Proxy Shader (WGSL)
//
// Supports three lightweight geometric carriers for user-supplied PNG textures:
//   - `vs_billboard` : camera-facing sprite quad (depth write OFF)
//   - `vs_quad`      : 3D world-oriented plane perpendicular to flight tangent (depth write OFF)
//   - `vs_sphere`    : UV-mapped 3D sphere with depth write ON (occludes bullets behind it)

struct CameraUniform {
    view_proj: mat4x4<f32>,
    /// `[right.x, right.y, right.z, sim_time]`
    cam_right: vec4<f32>,
    /// `[up.x, up.y, up.z, precomputed_basis_flag]`
    cam_up: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u_camera: CameraUniform;

@group(1) @binding(0)
var u_tex: texture_2d<f32>;
@group(1) @binding(1)
var u_sampler: sampler;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) view_dir: vec3<f32>,
    @location(3) color: vec4<f32>,
    @location(4) emissive: f32,
    @location(5) dissolve: f32,
};

fn build_flight_basis(tangent: vec3<f32>, spin: f32) -> mat3x3<f32> {
    let t_len = length(tangent);
    let fwd = select(vec3<f32>(0.0, 0.0, 1.0), tangent / t_len, t_len > 1e-4);
    let ref_up = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(fwd.y) < 0.94);
    var right = normalize(cross(ref_up, fwd));
    var up = cross(fwd, right);
    if (abs(spin) > 1e-4) {
        let c = cos(spin);
        let s = sin(spin);
        let r2 = right * c + up * s;
        let u2 = -right * s + up * c;
        right = r2;
        up = u2;
    }
    return mat3x3<f32>(right, up, fwd);
}

@vertex
fn vs_billboard(
    @location(5) local_pos: vec3<f32>,
    @location(6) _local_normal: vec3<f32>,
    @location(7) local_uv: vec2<f32>,
    @location(0) pos_radius: vec4<f32>,
    @location(1) color_rgba: vec4<f32>,
    @location(2) material_meta: vec4<f32>,
    @location(3) params: vec4<f32>,
    @location(4) _shape_extent: vec4<f32>,
) -> VsOut {
    let radius = max(pos_radius.w, 0.14);
    let spin = params.z * u_camera.cam_right.w;
    var p = local_pos.xy;
    if (abs(spin) > 1e-4) {
        let c = cos(spin);
        let s = sin(spin);
        p = vec2<f32>(p.x * c - p.y * s, p.x * s + p.y * c);
    }
    let world_rel = pos_radius.xyz
        + u_camera.cam_right.xyz * (p.x * radius)
        + u_camera.cam_up.xyz * (p.y * radius);
    let view_dir = select(vec3<f32>(0.0, 0.0, 1.0), normalize(-world_rel), length(world_rel) > 1e-4);

    var out: VsOut;
    out.clip_pos = u_camera.view_proj * vec4<f32>(world_rel, 1.0);
    out.uv = local_uv;
    out.world_normal = view_dir;
    out.view_dir = view_dir;
    out.color = color_rgba;
    out.emissive = material_meta.x;
    out.dissolve = material_meta.y;
    return out;
}

@vertex
fn vs_quad(
    @location(5) local_pos: vec3<f32>,
    @location(6) local_normal: vec3<f32>,
    @location(7) local_uv: vec2<f32>,
    @location(0) pos_radius: vec4<f32>,
    @location(1) color_rgba: vec4<f32>,
    @location(2) material_meta: vec4<f32>,
    @location(3) params: vec4<f32>,
    @location(4) shape_extent: vec4<f32>,
) -> VsOut {
    let radius = max(pos_radius.w, 0.14);
    let basis = build_flight_basis(shape_extent.xyz, params.z * u_camera.cam_right.w);
    let world_rel = pos_radius.xyz + basis * (local_pos * radius);
    let world_n = normalize(basis * local_normal);
    let view_dir = select(vec3<f32>(0.0, 0.0, 1.0), normalize(-world_rel), length(world_rel) > 1e-4);

    var out: VsOut;
    out.clip_pos = u_camera.view_proj * vec4<f32>(world_rel, 1.0);
    out.uv = local_uv;
    out.world_normal = world_n;
    out.view_dir = view_dir;
    out.color = color_rgba;
    out.emissive = material_meta.x;
    out.dissolve = material_meta.y;
    return out;
}

@vertex
fn vs_sphere(
    @location(5) local_pos: vec3<f32>,
    @location(6) local_normal: vec3<f32>,
    @location(7) local_uv: vec2<f32>,
    @location(0) pos_radius: vec4<f32>,
    @location(1) color_rgba: vec4<f32>,
    @location(2) material_meta: vec4<f32>,
    @location(3) params: vec4<f32>,
    @location(4) shape_extent: vec4<f32>,
) -> VsOut {
    let radius = max(pos_radius.w, 0.14);
    let basis = build_flight_basis(shape_extent.xyz, params.z * u_camera.cam_right.w);
    let world_rel = pos_radius.xyz + basis * (local_pos * radius);
    let world_n = normalize(basis * local_normal);
    let view_dir = select(vec3<f32>(0.0, 0.0, 1.0), normalize(-world_rel), length(world_rel) > 1e-4);

    var out: VsOut;
    out.clip_pos = u_camera.view_proj * vec4<f32>(world_rel, 1.0);
    out.uv = local_uv;
    out.world_normal = world_n;
    out.view_dir = view_dir;
    out.color = color_rgba;
    out.emissive = material_meta.x;
    out.dissolve = material_meta.y;
    return out;
}

@fragment
fn fs_textured_alpha(in: VsOut) -> @location(0) vec4<f32> {
    let tex = textureSample(u_tex, u_sampler, in.uv);
    let fade = clamp(1.0 - in.dissolve, 0.0, 1.0);
    let alpha = clamp(tex.a * in.color.a * fade, 0.0, 1.0);
    if (alpha < 0.02) {
        discard;
    }
    let gain = clamp(in.emissive, 0.75, 2.5);
    let rgb = tex.rgb * in.color.rgb * gain;
    return vec4<f32>(rgb * alpha, alpha);
}

@fragment
fn fs_textured_sphere(in: VsOut) -> @location(0) vec4<f32> {
    let tex = textureSample(u_tex, u_sampler, in.uv);
    let fade = clamp(1.0 - in.dissolve, 0.0, 1.0);
    let alpha = clamp(tex.a * in.color.a * fade, 0.0, 1.0);
    if (alpha < 0.05) {
        discard;
    }
    let n = normalize(in.world_normal);
    let v = normalize(in.view_dir);
    let ndotv = abs(dot(n, v));
    // Subtle self-luminous spherical limb shading so textured globes (e.g. fake moon)
    // read as 3D volumes while preserving vibrant PNG colors.
    let form = 0.82 + 0.18 * sqrt(ndotv);
    let gain = clamp(in.emissive, 0.75, 2.2);
    let rgb = tex.rgb * in.color.rgb * gain * form;
    return vec4<f32>(rgb * alpha, alpha);
}
