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
    @location(6) atlas_id: f32,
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

fn instance_basis(material_meta: vec4<f32>, shape_extent: vec4<f32>) -> mat3x3<f32> {
    let sim_time = u_camera.cam_right.w;
    let atlas = u32(max(material_meta.z + 0.5, 0.0));
    let spin_mesh = (atlas == 2u || atlas == 3u || atlas == 5u);
    // Derive deterministic per-instance spin phase from camera-invariant world flight tangent
    // (never from camera-relative `pos_radius.xyz`, which shifts as the camera orbits).
    let phase = shape_extent.x * 1.7 + shape_extent.z * 2.3 + shape_extent.y * 1.3;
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
        basis = instance_basis(material_meta, shape_extent);
    }

    let atlas = u32(max(material_meta.z + 0.5, 0.0));
    var world_offset: vec3<f32>;
    if (atlas == 4u) {
        // 3D Torus ring: keep major ring radius fixed (`pos_radius.w`) and inflate only the tube
        // along `local_normal` on the outer shell pass (`scale_mult > 1.0`) so core and shell share
        // the exact same 3D ring centerline.
        let ring_r = max(pos_radius.w, 0.14);
        let tube_inflate = max(scale_mult - 1.0, 0.0) * 0.065;
        let shaped = local_pos + local_normal * tube_inflate;
        world_offset = basis * (shaped * ring_r);
    } else {
        let radius = max(pos_radius.w, 0.14) * 1.18 * scale_mult;
        world_offset = basis * (local_pos * radius);
    }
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
    out.atlas_id = material_meta.z;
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
    let atlas = u32(max(material_meta.z + 0.5, 0.0));
    var scale = 0.72;
    if (atlas == 1u) {
        scale = 0.62;
    } else if (atlas == 4u) {
        scale = 1.0;
    } else if (atlas == 10u) {
        scale = 0.86;
    }
    return vs_common(local_pos, local_normal, pos_radius, color_rgba, material_meta, params, shape_extent, scale);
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
    let atlas = u32(max(material_meta.z + 0.5, 0.0));
    var scale = 1.10;
    if (atlas == 0u) {
        scale = 1.06;
    } else if (atlas == 1u) {
        scale = 1.26;
    } else if (atlas == 4u) {
        scale = 2.0;
    } else if (atlas == 10u) {
        scale = 1.05;
    }
    return vs_common(local_pos, local_normal, pos_radius, color_rgba, material_meta, params, shape_extent, scale);
}

@fragment
fn fs_core(in: VsOut) -> @location(0) vec4<f32> {
    let fade = clamp(1.0 - in.dissolve, 0.0, 1.0);
    let atlas = u32(max(in.atlas_id + 0.5, 0.0));
    let n = normalize(in.world_normal);
    let v = normalize(in.view_dir);
    let ndotv = abs(dot(n, v));

    // Touhou self-luminous inner core: pure snow-white center (no grey Phong shadows),
    // gently tinted by the bullet's color only at the extreme grazing silhouette.
    let subtle_form = 0.94 + 0.06 * abs(n.y);
    let rim_tint = pow(1.0 - ndotv, 2.8);
    var core_rgb = mix(vec3<f32>(1.0, 1.0, 1.0), in.color.rgb, rim_tint * 0.42) * subtle_form;

    if (atlas == 10u) {
        // Ofuda / Amulet talisman card: crisp colored outer border framing a white paper seal.
        let edge_x = abs(in.local_pos.x) / 0.56;
        let edge_z = abs(in.local_pos.z) / 0.96;
        let border = smoothstep(0.68, 0.78, max(edge_x, edge_z));
        let inner_seal = smoothstep(0.06, 0.0, abs(max(edge_x, edge_z) - 0.54));
        let vivid = in.color.rgb * clamp(in.emissive, 1.0, 1.45);
        core_rgb = mix(core_rgb, vivid, max(border, inner_seal * 0.45));
    } else if (atlas == 1u) {
        // Luminous light orb (`orb_glow`): softer pastel transition toward the outer aura.
        core_rgb = mix(vec3<f32>(1.0, 1.0, 1.0), in.color.rgb, pow(1.0 - ndotv, 1.6) * 0.62);
    }

    let alpha = clamp(in.color.a * fade, 0.0, 1.0);
    return vec4<f32>(core_rgb * alpha, alpha);
}

@fragment
fn fs_shell(in: VsOut) -> @location(0) vec4<f32> {
    let fade = clamp(1.0 - in.dissolve, 0.0, 1.0);
    let atlas = u32(max(in.atlas_id + 0.5, 0.0));
    let n = normalize(in.world_normal);
    let v = normalize(in.view_dir);
    let ndotv = abs(dot(n, v));
    let vivid = in.color.rgb * clamp(in.emissive, 1.05, 1.55);

    if (atlas == 1u) {
        // Luminous light orb (`orb_glow` / 光玉・大玉): wide, airy colored aura wrapping the soft core.
        let aura = pow(1.0 - ndotv, 1.15) * 0.85 + 0.22;
        let vis = in.color.a * fade;
        let rgb = vivid * aura * 0.85 * vis;
        let alpha = clamp(aura * 0.38 * vis, 0.0, 0.65);
        return vec4<f32>(rgb, alpha);
    }

    // Classic Touhou 3D cel-glowing silhouette rim:
    // transparent over the front center (keeps the snow-white core razor-sharp)
    // and vivid, semi-opaque saturated color around the 3D silhouette edge.
    let rim = smoothstep(0.76, 0.24, ndotv);
    let glow = pow(1.0 - ndotv, 1.8) * 0.45;
    let vis = in.color.a * fade;
    let rgb = vivid * (rim * 0.92 + glow) * vis;
    let alpha = clamp(rim * 0.82 * vis, 0.0, 0.92);
    return vec4<f32>(rgb, alpha);
}
