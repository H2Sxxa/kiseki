// Kiseki Studio — DanmakuCore-Inspired 3D Instanced Dual-Shell Bullet Shader (WGSL)
//
// Renders true 3D procedural meshes oriented in 3D world space along each unit's
// analytical flight tangent (`shape_extent.xyz`), with two passes:
//   - `fs_core`  : bright white-hot 3D crystal inner core (writes Depth32Float)
//   - `fs_shell` : luminous colored Fresnel outer energy shell (additive glow, depth-tested)

struct CameraUniform {
    view_proj: mat4x4<f32>,
    /// `[right.x, right.y, right.z, sim_time]`
    cam_right: vec4<f32>,
    /// Camera up vector and the number of mesh instances prepared by compute.
    cam_up: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u_camera: CameraUniform;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_normal: vec3<f32>,
    @location(1) view_dir: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) emissive: f32,
    @location(4) dissolve: f32,
    @location(5) local_pos: vec3<f32>,
};

fn build_flight_basis(tangent: vec3<f32>, spin: f32, do_spin: bool) -> mat3x3<f32> {
    let t_len = length(tangent);
    let fwd = select(vec3<f32>(0.0, 0.0, 1.0), tangent / t_len, t_len > 1e-4);
    let ref_up = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(fwd.y) < 0.94);
    var right = normalize(cross(ref_up, fwd));
    var up = cross(fwd, right);

    if (do_spin) {
        let c = cos(spin);
        let s = sin(spin);
        let r2 = right * c + up * s;
        let u2 = -right * s + up * c;
        right = r2;
        up = u2;
    }
    // Columns: +X = right, +Y = up, +Z = forward (nose of directional meshes points along +Z)
    return mat3x3<f32>(right, up, fwd);
}

fn instance_basis(pos_radius: vec4<f32>, material_meta: vec4<f32>, shape_extent: vec4<f32>) -> mat3x3<f32> {
    let sim_time = u_camera.cam_right.w;
    let atlas = u32(max(material_meta.z + 0.5, 0.0));
    let spin_mesh = (atlas == 2u || atlas == 3u || atlas == 5u);
    // Slight deterministic per-instance phase from world position so stars spin organically
    let phase = (pos_radius.x * 0.7 + pos_radius.z * 0.9) * 0.6;
    return build_flight_basis(shape_extent.xyz, sim_time * 2.8 + phase, spin_mesh);
}

fn vs_common(
    local_pos: vec3<f32>,
    local_normal: vec3<f32>,
    pos_radius: vec4<f32>,
    color_rgba: vec4<f32>,
    material_meta: vec4<f32>,
    params: vec4<f32>,
    shape_extent: vec4<f32>,
    scale_mult: f32,
) -> VsOut {
    var basis: mat3x3<f32>;
    if (u_camera.cam_up.w > 0.0) {
        let forward = vec3<f32>(params.w, shape_extent.w, material_meta.w);
        basis = mat3x3<f32>(params.xyz, shape_extent.xyz, forward);
    } else {
        basis = instance_basis(pos_radius, material_meta, shape_extent);
    }

    let radius = max(pos_radius.w, 0.14) * 1.18 * scale_mult;
    let world_offset = basis * (local_pos * radius);
    let world_rel = pos_radius.xyz + world_offset;
    let world_n = normalize(basis * local_normal);
    let view_dir = normalize(-world_rel);

    var out: VsOut;
    out.clip_pos = u_camera.view_proj * vec4<f32>(world_rel, 1.0);
    out.world_normal = world_n;
    out.view_dir = view_dir;
    out.color = color_rgba;
    out.emissive = material_meta.x;
    out.dissolve = material_meta.y;
    out.local_pos = local_pos;
    return out;
}

@vertex
fn vs_core(
    @location(5) local_pos: vec3<f32>,
    @location(6) local_normal: vec3<f32>,
    @location(0) pos_radius: vec4<f32>,
    @location(1) color_rgba: vec4<f32>,
    @location(2) material_meta: vec4<f32>,
    @location(3) params: vec4<f32>,
    @location(4) shape_extent: vec4<f32>,
) -> VsOut {
    return vs_common(local_pos, local_normal, pos_radius, color_rgba, material_meta, params, shape_extent, 0.78);
}

@vertex
fn vs_shell(
    @location(5) local_pos: vec3<f32>,
    @location(6) local_normal: vec3<f32>,
    @location(0) pos_radius: vec4<f32>,
    @location(1) color_rgba: vec4<f32>,
    @location(2) material_meta: vec4<f32>,
    @location(3) params: vec4<f32>,
    @location(4) shape_extent: vec4<f32>,
) -> VsOut {
    return vs_common(local_pos, local_normal, pos_radius, color_rgba, material_meta, params, shape_extent, 1.24);
}

@fragment
fn fs_core(in: VsOut) -> @location(0) vec4<f32> {
    let fade = clamp(1.0 - in.dissolve, 0.0, 1.0);
    let n = normalize(in.world_normal);
    let v = normalize(in.view_dir);
    let light_dir = normalize(vec3<f32>(0.45, 0.75, 0.48));
    let half_v = normalize(light_dir + v);

    let ndotl = abs(dot(n, light_dir)) * 0.55 + 0.45;
    let ndotv = abs(dot(n, v));
    let fresnel = pow(1.0 - ndotv, 2.0);
    let spec = pow(max(abs(dot(n, half_v)), 0.0), 22.0);

    // DanmakuCore signature: bright white-hot inner crystal core tinted toward the bullet's color at grazing angles
    let core_white = mix(vec3<f32>(1.0, 1.0, 1.0), in.color.rgb, fresnel * 0.65);
    let glow = max(in.emissive, 1.15);
    let rgb = core_white * (ndotl * 0.92 + spec * 0.65) + in.color.rgb * (fresnel * glow * 0.55);
    let alpha = clamp(in.color.a * fade, 0.0, 1.0);
    return vec4<f32>(rgb * alpha, alpha);
}

@fragment
fn fs_shell(in: VsOut) -> @location(0) vec4<f32> {
    let fade = clamp(1.0 - in.dissolve, 0.0, 1.0);
    let n = normalize(in.world_normal);
    let v = normalize(in.view_dir);
    let ndotv = abs(dot(n, v));
    // Translucent luminous outer energy shell: strongest on 3D silhouette rim, crisp glow around core
    let rim = pow(1.0 - ndotv, 1.45) * 0.85 + 0.22;
    let glow = max(in.emissive, 1.25);
    let rgb = in.color.rgb * rim * glow * 0.62 * in.color.a * fade;
    // Pure additive premultiplied glow (`alpha = 0`) so outer shells illuminate cleanly without muddying depth
    return vec4<f32>(rgb, 0.0);
}
