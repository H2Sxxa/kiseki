// Kiseki Studio — Default Procedural Danmaku Billboard Shader (WGSL)
//
// Contract (fixed by `kiseki-render::ExportInstanceAbi`, 80 bytes per instance):
//   @location(0) pos_radius    : vec4<f32>  // camera-relative xyz + bounding_radius
//   @location(1) color_rgba    : vec4<f32>  // linear RGBA color
//   @location(2) material_meta : vec4<f32>  // [emissive, dissolve, atlas_id, lod_tier]
//   @location(3) params        : vec4<f32>  // custom per-instance parameters
//   @location(4) shape_extent  : vec4<f32>  // [half_axis_x, half_axis_y, half_axis_z, tube_radius]
//
// Uniforms:
//   u_camera.view_proj         : mat4x4<f32>
//   u_camera.cam_right.xyz     : camera right vector;  cam_right.w = sim_time (seconds)
//   u_camera.cam_up.xyz        : camera up vector;     cam_up.w    = 0.0
//
// Built-in symbolic asset bindings (resolved automatically by Kiseki Studio):
// @atlas 0 = orb
// @atlas 1 = orb_glow
// @atlas 2 = star_5
// @atlas 3 = diamond
// @atlas 4 = energy_ring
// @atlas 5 = sparkle_4
// @atlas 6 = beam_rainbow
// @atlas 7 = beam_laser

struct CameraUniform {
    view_proj: mat4x4<f32>,
    cam_right: vec4<f32>,
    cam_up: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u_camera: CameraUniform;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) emissive: f32,
    @location(3) atlas_id: f32,
    @location(4) dissolve: f32,
    @location(5) capsule_meta: vec2<f32>,
};

@vertex
fn vs_main(
    @builtin(vertex_index) vid: u32,
    @location(0) pos_radius: vec4<f32>,
    @location(1) color_rgba: vec4<f32>,
    @location(2) material_meta: vec4<f32>,
    @location(3) _params: vec4<f32>,
    @location(4) shape_extent: vec4<f32>,
) -> VsOut {
    var quad = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let uv = quad[vid];
    let half_axis = shape_extent.xyz;
    let tube_r = shape_extent.w;
    let half_len = length(half_axis);

    var world_rel: vec3<f32>;
    var out_uv: vec2<f32>;
    var capsule_meta = vec2<f32>(0.0, 0.0);

    if (tube_r > 0.0 && half_len > 1e-4) {
        // Oriented 3D capsule billboard: aligns quad X with the capsule spine and quad Y perpendicular to camera view.
        let axis_dir = half_axis / half_len;
        let to_cam = -pos_radius.xyz;
        let view_dir = select(vec3<f32>(0.0, 0.0, 1.0), normalize(to_cam), length(to_cam) > 1e-4);
        let raw_side = cross(axis_dir, view_dir);
        let side = select(u_camera.cam_up.xyz, normalize(raw_side), length(raw_side) > 1e-4);
        let pad_r = max(tube_r, 0.08) * 1.95;
        let span_x = half_len + pad_r;
        world_rel = pos_radius.xyz
            + axis_dir * (uv.x * span_x)
            + side * (uv.y * pad_r);
        out_uv = vec2<f32>(uv.x * span_x, uv.y * pad_r);
        capsule_meta = vec2<f32>(half_len, max(tube_r, 0.08));
    } else {
        let radius = max(pos_radius.w, 0.14) * 1.85;
        world_rel = pos_radius.xyz
            + u_camera.cam_right.xyz * (uv.x * radius)
            + u_camera.cam_up.xyz * (uv.y * radius);
        out_uv = uv;
    }

    var out: VsOut;
    out.clip_pos = u_camera.view_proj * vec4<f32>(world_rel, 1.0);
    out.local_uv = out_uv;
    out.color = color_rgba;
    out.emissive = material_meta.x;
    out.dissolve = material_meta.y;
    out.atlas_id = material_meta.z;
    out.capsule_meta = capsule_meta;
    return out;
}

fn rotate2d(p: vec2<f32>, angle: f32) -> vec2<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return vec2<f32>(p.x * c - p.y * s, p.x * s + p.y * c);
}

// Exact 2D signed distance to a regular 5-point star (Inigo Quilez formulation).
fn sd_star5(p_in: vec2<f32>, r: f32, rf: f32) -> f32 {
    let k1 = vec2<f32>(0.809016994375, -0.587785252292);
    let k2 = vec2<f32>(-k1.x, k1.y);
    var p = vec2<f32>(abs(p_in.x), p_in.y);
    p -= 2.0 * max(dot(k1, p), 0.0) * k1;
    p -= 2.0 * max(dot(k2, p), 0.0) * k2;
    p.x = abs(p.x);
    p.y -= r;
    let ba = rf * vec2<f32>(-k1.y, k1.x) - vec2<f32>(0.0, 1.0);
    let h = clamp(dot(p, ba) / dot(ba, ba), 0.0, r);
    return length(p - ba * h) * sign(p.y * ba.x - p.x * ba.y);
}

fn sd_diamond(p_in: vec2<f32>, r: f32) -> f32 {
    let p = abs(p_in);
    return (p.x * 1.35 + p.y * 0.85) - r;
}

fn sd_sparkle4(p_in: vec2<f32>, r: f32) -> f32 {
    let p = abs(p_in);
    let d_diag = (p.x + p.y) * 0.70710678;
    let arm = min(max(p.x * 2.8, p.y), max(p.y * 2.8, p.x));
    return min(arm, d_diag * 1.65) - r;
}

fn rainbow_palette(t: f32) -> vec3<f32> {
    let phase = vec3<f32>(0.0, 2.0943951, 4.1887902);
    return 0.55 + 0.45 * cos(6.2831853 * t + phase);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let sim_time = u_camera.cam_right.w;
    let atlas = u32(max(in.atlas_id + 0.5, 0.0));
    let fade = clamp(1.0 - in.dissolve, 0.0, 1.0);
    let glow_boost = max(in.emissive, 1.2);

    // 3D Oriented Capsule Primitive (continuous volumetric beam / traditional laser)
    if (in.capsule_meta.y > 0.0) {
        let half_len = in.capsule_meta.x;
        let tube_r = in.capsule_meta.y;
        // `along = 0.0` at capsule `start` (muzzle / tail), `1.0` at capsule `end` (beam tip / head).
        let along = clamp((in.local_uv.x + half_len) / max(2.0 * half_len, 1e-4), 0.0, 1.0);
        let cx = clamp(in.local_uv.x, -half_len, half_len);
        let dist = length(in.local_uv - vec2<f32>(cx, 0.0));

        if (atlas == 6u) {
            // Master Spark volumetric cannon:
            //   - Focused muzzle flare + trumpet expansion near `along = 0.0`
            //   - Unidirectional forward plasma surge waves
            //   - Smooth far-end fade so the beam extends cleanly into the horizon
            let trumpet = mix(0.42, 1.0, smoothstep(0.0, 0.09, along)) * (1.0 + 0.18 * along);
            let eff_r = tube_r * trumpet;
            let norm_d = dist / eff_r;
            if (norm_d > 1.95) {
                discard;
            }
            let wave = 0.84 + 0.24 * sin(in.local_uv.x * 1.05 - sim_time * 26.0);
            let streak = 0.90 + 0.14 * sin(in.local_uv.y * 4.5 / max(eff_r, 0.08) + in.local_uv.x * 0.55 - sim_time * 18.0);
            let end_fade = 1.0 - smoothstep(0.84, 1.0, along);

            let muzzle_d = length(in.local_uv - vec2<f32>(-half_len, 0.0)) / (tube_r * 1.15);
            let muzzle_flare = exp(-muzzle_d * muzzle_d * 2.2) * 1.55;

            let core = exp(-norm_d * norm_d * 6.2) * end_fade;
            let body = exp(-norm_d * norm_d * 1.85) * wave * streak * end_fade;
            let halo = exp(-norm_d * norm_d * 0.72) * 0.58 * end_fade;

            let band = in.local_uv.y / (eff_r * 1.55) + in.local_uv.x * 0.035 - sim_time * 1.15;
            let sheath_rgb = mix(in.color.rgb, rainbow_palette(band), 0.92);
            let rgb = sheath_rgb * (halo + body * glow_boost)
                + vec3<f32>((core * 1.45 + muzzle_flare));
            let alpha = clamp((core + body * 0.88 + halo * 0.65 + muzzle_flare * 0.75) * in.color.a * fade, 0.0, 1.0);
            if (alpha <= 0.002) {
                discard;
            }
            return vec4<f32>(rgb * alpha, alpha);
        } else if (atlas == 7u) {
            // Traditional STG Loose Laser / Needle Beam:
            //   - Tapered fading tail at `along = 0.0`
            //   - Crisp full-width core through the body
            //   - Sharp spearhead tip + leading spark at `along = 1.0`
            let tail_taper = mix(0.18, 1.0, smoothstep(0.0, 0.32, along));
            let head_taper = mix(1.0, 0.25, smoothstep(0.86, 1.0, along));
            let eff_r = tube_r * tail_taper * head_taper;
            let norm_d = dist / max(eff_r, 0.02);
            if (norm_d > 1.95) {
                discard;
            }
            let tail_alpha = smoothstep(0.0, 0.28, along);
            let head_d = length(in.local_uv - vec2<f32>(half_len * 0.90, 0.0)) / (tube_r * 1.35);
            let head_spark = exp(-head_d * head_d * 3.0) * 1.35;

            let core = exp(-norm_d * norm_d * 7.0) * tail_alpha;
            let body = exp(-norm_d * norm_d * 2.1) * tail_alpha;
            let halo = exp(-norm_d * norm_d * 0.8) * 0.50 * tail_alpha;
            let rgb = in.color.rgb * (halo + body * glow_boost)
                + vec3<f32>(core * 1.35 + head_spark);
            let alpha = clamp((core + body * 0.85 + halo * 0.6 + head_spark * 0.7) * in.color.a * fade, 0.0, 1.0);
            if (alpha <= 0.002) {
                discard;
            }
            return vec4<f32>(rgb * alpha, alpha);
        } else {
            // Sightline / generic continuous beam with muzzle highlight and directional pulse
            let norm_d = dist / tube_r;
            if (norm_d > 1.95) {
                discard;
            }
            let pulse = 0.76 + 0.24 * sin(in.local_uv.x * 2.4 - sim_time * 24.0);
            let end_fade = 1.0 - smoothstep(0.86, 1.0, along);
            let muzzle_d = length(in.local_uv - vec2<f32>(-half_len, 0.0)) / (tube_r * 2.2);
            let muzzle_dot = exp(-muzzle_d * muzzle_d * 2.5) * 1.1;

            let core = exp(-norm_d * norm_d * 5.6) * pulse * end_fade;
            let body = exp(-norm_d * norm_d * 1.9) * pulse * end_fade;
            let halo = exp(-norm_d * norm_d * 0.75) * 0.52 * end_fade;
            let rgb = in.color.rgb * (halo + body * glow_boost) + vec3<f32>(core * 1.2 + muzzle_dot);
            let alpha = clamp((core + body * 0.82 + halo * 0.58 + muzzle_dot * 0.65) * in.color.a * fade, 0.0, 1.0);
            if (alpha <= 0.002) {
                discard;
            }
            return vec4<f32>(rgb * alpha, alpha);
        }
    }

    let r2 = dot(in.local_uv, in.local_uv);
    if (r2 > 1.0) {
        discard;
    }

    var core = 0.0;
    var halo = 0.0;
    var white_hot = 0.0;

    if (atlas == 2u) {
        // Spinning 5-point star bullet
        let p = rotate2d(in.local_uv, sim_time * 2.4);
        let d = sd_star5(p, 0.76, 0.44);
        core = smoothstep(0.06, -0.04, d);
        white_hot = smoothstep(-0.08, -0.26, d);
        halo = exp(-max(d, 0.0) * 6.0) * 0.52;
    } else if (atlas == 3u) {
        // Diamond / Ofuda crystal
        let p = rotate2d(in.local_uv, sim_time * 1.1);
        let d = sd_diamond(p, 0.68);
        core = smoothstep(0.05, -0.04, d);
        white_hot = smoothstep(-0.12, -0.32, d);
        halo = exp(-max(d, 0.0) * 6.5) * 0.46;
    } else if (atlas == 4u) {
        // Energy ring / hollow halo
        let d = abs(sqrt(r2) - 0.54) - 0.11;
        core = smoothstep(0.05, -0.03, d);
        white_hot = smoothstep(-0.01, -0.07, d) * 0.8;
        halo = exp(-max(d, 0.0) * 7.0) * 0.45;
    } else if (atlas == 5u) {
        // 4-point sparkle / cross star
        let p = rotate2d(in.local_uv, sim_time * 1.8);
        let d = sd_sparkle4(p, 0.72);
        core = smoothstep(0.06, -0.04, d);
        white_hot = smoothstep(-0.10, -0.28, d);
        halo = exp(-max(d, 0.0) * 6.0) * 0.50;
    } else {
        // Default glowing orb (atlas 0 / 1 / fallback)
        core = exp(-r2 * 6.5);
        white_hot = core * 0.72;
        halo = exp(-r2 * 2.2) * 0.42;
    }

    let rgb = in.color.rgb * (halo + core * glow_boost) + vec3<f32>(white_hot * 0.85);
    let alpha = clamp((core + halo) * in.color.a * fade, 0.0, 1.0);
    if (alpha <= 0.002) {
        discard;
    }
    // Premultiplied alpha sRGB output as required by nsh-gpu.
    return vec4<f32>(rgb * alpha, alpha);
}
