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

fn rainbow_palette3d(t: f32) -> vec3<f32> {
    let phase = vec3<f32>(0.0, 2.0943951, 4.1887902);
    return 0.55 + 0.45 * cos(6.2831853 * t + phase);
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
    } else if (atlas == 10u || atlas == 11u || atlas == 14u) {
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
    } else if (atlas == 11u) {
        // Touhou butterfly (`butterfly`): snow-white center orb + vivid colored inner ring + luminous wings.
        let r = length(in.local_pos.xz);
        if (r < 0.28) {
            core_rgb = vec3<f32>(1.0);
        } else if (r < 0.48) {
            let ring_t = smoothstep(0.28, 0.36, r);
            core_rgb = mix(vec3<f32>(1.0), in.color.rgb * 1.15, ring_t);
        } else {
            let wing_edge = smoothstep(0.48, 0.92, r);
            core_rgb = mix(in.color.rgb * 0.78, vec3<f32>(0.92, 0.94, 1.0), wing_edge * 0.55 + 0.18 * ndotv);
        }
    } else if (atlas == 14u) {
        // Touhou Sakuya throwing knife (`knife`): vivid colored crossguard & ring handle + gleaming silver blade.
        if (in.local_pos.z < -0.22) {
            let ridge = 0.72 + 0.35 * ndotv;
            core_rgb = mix(in.color.rgb * 1.15, vec3<f32>(1.0), 0.14 * ndotv) * ridge;
        } else {
            core_rgb = mix(vec3<f32>(1.0), in.color.rgb, rim_tint * 0.16) * subtle_form;
        }
    } else if (atlas == 1u) {
        scale = 1.26;
    } else if (atlas == 4u) {
        scale = 2.0;
    } else if (atlas == 10u) {
        scale = 1.05;
    } else if (atlas == 14u) {
        scale = 1.02;
    }
    return vs_common(local_pos, local_normal, pos_radius, color_rgba, material_meta, params, shape_extent, scale);
}

/// Dedicated vertex shader for all 3D volumetric capsule lasers (`BulletMeshKind::Capsule`),
/// independent of `atlas_id` so capsules with `orb_glow`, `beam_solid`, `beam_rainbow`, or `beam_laser`
/// always deform cleanly along their true 3D spine.
@vertex
fn vs_capsule(
    @location(5) local_pos: vec3<f32>,
    @location(6) local_normal: vec3<f32>,
    @location(0) pos_radius: vec4<f32>,
    @location(1) color_rgba: vec4<f32>,
    @location(2) material_meta: vec4<f32>,
    @location(3) params: vec4<f32>,
    @location(4) shape_extent: vec4<f32>,
) -> VsOut {
    let atlas = u32(max(material_meta.z + 0.5, 0.0));
    let half_axis = shape_extent.xyz;
    let half_len = max(length(half_axis), 1e-4);
    let tube_r = max(shape_extent.w, 0.04);
    let basis = build_flight_basis(half_axis, 0.0, false);

    let reach = select(1.0, clamp(params.z, 0.0, 1.0), params.z > 0.0);
    let tele_mix = select(0.0, clamp(-params.w, 0.0, 1.0), params.w < 0.0);
    let width_env = select(
        select(1.0, clamp(params.w, 0.0, 1.0), params.w > 0.0),
        0.0,
        params.w < 0.0,
    );

    let spine_z = clamp(local_pos.z, -1.0, 1.0);
    let cap_z = local_pos.z - spine_z;
    let along = clamp(0.5 * spine_z + 0.5, 0.0, 1.0);
    let eff_spine_z = mix(-1.0, -1.0 + 2.0 * reach, along);

    let beam_w = max(width_env, 0.09);
    var profile = beam_w;
    if (tele_mix > 0.98) {
        profile = max(0.14, 0.028 / tube_r);
    } else if (atlas == 6u) {
        profile = mix(0.45, 1.0, smoothstep(0.0, 0.08, along))
            * (1.0 + 0.16 * along)
            * mix(1.0, 0.72, smoothstep(0.92, 1.0, along))
            * beam_w;
    } else if (atlas == 7u) {
        profile = mix(0.18, 1.0, smoothstep(0.0, 0.32, along))
            * mix(1.0, 0.25, smoothstep(0.86, 1.0, along))
            * beam_w;
    }

    let eff_r = tube_r * profile * 1.28;
    let local_3d = vec3<f32>(
        local_pos.x * eff_r,
        local_pos.y * eff_r,
        eff_spine_z * half_len + cap_z * eff_r,
    );
    let world_rel = pos_radius.xyz + basis * local_3d;
    let world_n = normalize(basis * local_normal);
    let view_dir = select(vec3<f32>(0.0, 0.0, 1.0), normalize(-world_rel), length(world_rel) > 1e-4);

    var out: VsOut;
    out.clip_pos = u_camera.view_proj * vec4<f32>(world_rel, 1.0);
    out.world_normal = world_n;
    out.view_dir = view_dir;
    out.color = color_rgba;
    out.emissive = material_meta.x;
    out.dissolve = material_meta.y;
    out.local_pos = vec3<f32>(along, tele_mix, half_len);
    out.atlas_id = material_meta.z;
    return out;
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
    } else if (atlas == 11u) {
        // Touhou butterfly (`butterfly`): snow-white center orb + vivid colored inner ring + luminous wings.
        let r = length(in.local_pos.xz);
        if (r < 0.28) {
            core_rgb = vec3<f32>(1.0);
        } else if (r < 0.48) {
            let ring_t = smoothstep(0.28, 0.36, r);
            core_rgb = mix(vec3<f32>(1.0), in.color.rgb * 1.15, ring_t);
        } else {
            let wing_edge = smoothstep(0.48, 0.92, r);
            core_rgb = mix(in.color.rgb * 0.78, vec3<f32>(0.92, 0.94, 1.0), wing_edge * 0.55 + 0.18 * ndotv);
        }
    } else if (atlas == 14u) {
        // Touhou Sakuya throwing knife (`knife`): vivid colored crossguard & ring handle + gleaming silver blade.
        if (in.local_pos.z < -0.22) {
            let ridge = 0.72 + 0.35 * ndotv;
            core_rgb = mix(in.color.rgb * 1.15, vec3<f32>(1.0), 0.14 * ndotv) * ridge;
        } else {
            core_rgb = mix(vec3<f32>(1.0), in.color.rgb, rim_tint * 0.16) * subtle_form;
        }
    } else if (atlas == 1u) {
        // Luminous light orb (`orb_glow`): softer pastel transition toward the outer aura.
        core_rgb = mix(vec3<f32>(1.0, 1.0, 1.0), in.color.rgb, pow(1.0 - ndotv, 1.6) * 0.62);
    }

    let alpha = clamp(in.color.a * fade, 0.0, 1.0);
    return vec4<f32>(core_rgb * alpha, alpha);
}

fn boost_vivid3d(c: vec3<f32>, gain: f32) -> vec3<f32> {
    let luma = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    let sat = mix(vec3<f32>(luma), c, 1.22);
    return clamp(sat, vec3<f32>(0.0), vec3<f32>(1.0)) * gain;
}

@fragment
fn fs_shell(in: VsOut) -> @location(0) vec4<f32> {
    let fade = clamp(1.0 - in.dissolve, 0.0, 1.0);
    let atlas = u32(max(in.atlas_id + 0.5, 0.0));
    let n = normalize(in.world_normal);
    let v = normalize(in.view_dir);
    let ndotv = abs(dot(n, v));
    let vivid = boost_vivid3d(in.color.rgb, clamp(in.emissive, 1.08, 1.55));

    if (atlas == 1u) {
        // Luminous light orb (`orb_glow` / 光玉・大玉): wide, airy colored aura wrapping the soft core.
        let aura = pow(1.0 - ndotv, 1.20) * 0.88 + 0.18;
        let vis = in.color.a * fade;
        let rgb = vivid * aura * 0.88 * vis;
        let alpha = clamp(aura * 0.42 * vis, 0.0, 0.70);
        return vec4<f32>(rgb, alpha);
    }

    // THKaguyaMod x DanmakuCore 3D jewel-rim shell:
    // crystal-clear center keeps the snow-white core razor-sharp while the grazing rim blooms.
    let rim = smoothstep(0.82, 0.18, ndotv);
    let fresnel = pow(1.0 - ndotv, 2.0) * 0.52;
    let glass_tint = 0.06 * (1.0 - rim);
    let vis = in.color.a * fade;
    let rgb = vivid * (rim * 1.02 + fresnel + glass_tint) * vis;
    let alpha = clamp((rim * 0.82 + glass_tint) * vis, 0.0, 0.90);
    return vec4<f32>(rgb, alpha);
}

@fragment
fn fs_capsule(in: VsOut) -> @location(0) vec4<f32> {
    let fade = clamp(1.0 - in.dissolve, 0.0, 1.0);
    let atlas = u32(max(in.atlas_id + 0.5, 0.0));
    let n = normalize(in.world_normal);
    let v = normalize(in.view_dir);
    let facing = dot(n, v);
    // Single-sided culling: discard inside back-wall so volumetric beams never look hollow.
    if (facing <= 0.0) {
        discard;
    }

    let sim_time = u_camera.cam_right.w;
    let along = in.local_pos.x;
    let tele_mix = in.local_pos.y;
    let half_len = in.local_pos.z;
    let vis = in.color.a * fade;

    let edge_feather = smoothstep(0.0, 0.22, facing);
    if (tele_mix > 0.98) {
        let pulse = 0.78 + 0.22 * sin(sim_time * 24.0);
        let core = pow(facing, 2.0) * edge_feather;
        let aura = pow(facing, 0.9) * edge_feather;
        let rgb = (boost_vivid3d(in.color.rgb, 1.15) * aura * pulse + vec3<f32>(core * 1.15)) * vis;
        return vec4<f32>(rgb, clamp(core * 0.50 * vis, 0.0, 0.65));
    }

    // Solid-light plasma radial profile:
    // opaque blazing white spine (`core_solid`) + vivid saturated beam body (`body_solid`)
    // + soft feathered radiant outer rim (`edge_feather` -> 0.0, zero hard plastic silhouette).
    let core_solid = smoothstep(0.50, 0.86, facing);
    let body_solid = smoothstep(0.14, 0.62, facing);
    let outer_bloom = pow(facing, 1.35) * edge_feather;

    // Keep both rounded 3D hemisphere caps intact (`along == 0` / `1` must not zero out caps).
    var cap_mod = 1.0;
    var sheath_rgb = boost_vivid3d(in.color.rgb, clamp(in.emissive, 0.95, 1.35));
    var flare = exp(-along * along * 60.0) * 0.35 * edge_feather;

    if (atlas == 6u) {
        let band = along * half_len * 0.08 - sim_time * 1.35 + facing * 0.30;
        sheath_rgb = boost_vivid3d(in.color.rgb * rainbow_palette3d(band), 1.42);
        cap_mod = 0.90 + 0.14 * sin(along * half_len * 1.5 - sim_time * 30.0);
        flare = exp(-along * along * 40.0) * 0.45 * edge_feather;
    } else if (atlas == 7u) {
        flare = exp(-pow(1.0 - along, 2.0) * 32.0) * 0.55 * edge_feather;
    } else {
        cap_mod = 0.94 + 0.08 * sin(along * half_len * 1.6 - sim_time * 24.0);
    }

    let beam_rgb = mix(
        sheath_rgb * (outer_bloom * 0.75 + body_solid * 0.65),
        vec3<f32>(1.15),
        core_solid,
    );
    let out_rgb = (beam_rgb + vec3<f32>(flare)) * cap_mod * vis;
    let out_alpha = clamp((core_solid * 0.92 + body_solid * 0.58) * edge_feather * vis, 0.0, 0.94);
    return vec4<f32>(out_rgb, out_alpha);
}
