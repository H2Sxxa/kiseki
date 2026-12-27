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
// @atlas 8 = beam_solid
// @atlas 9 = rice
// @atlas 10 = amulet
// @atlas 11 = butterfly
// @atlas 12 = heart
// @atlas 13 = crescent
// @atlas 14 = knife
// @atlas 15 = arrow
// @atlas 16 = scale
// @atlas 17 = kunai
// @atlas 18 = oval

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
    @location(6) env_params: vec2<f32>,
};

@vertex
fn vs_main(
    @builtin(vertex_index) vid: u32,
    @location(0) pos_radius: vec4<f32>,
    @location(1) color_rgba: vec4<f32>,
    @location(2) material_meta: vec4<f32>,
    @location(3) params: vec4<f32>,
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
    let atlas = u32(max(material_meta.z + 0.5, 0.0));

    if (atlas == 4u && tube_r > 0.0 && half_len > 1e-4) {
        // 3D Oriented Ring: `half_axis` is the ring plane normal; quad lies in the 3D plane perpendicular to it.
        let normal = half_axis / half_len;
        let ref_up = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(normal.y) < 0.9);
        let u_axis = normalize(cross(ref_up, normal));
        let v_axis = cross(normal, u_axis);
        let ring_r = max(tube_r, 0.14) * 1.45;
        world_rel = pos_radius.xyz
            + u_axis * (uv.x * ring_r)
            + v_axis * (uv.y * ring_r);
        out_uv = uv;
        // Negative `capsule_meta.y` tags a 3D oriented ring for `fs_main`.
        capsule_meta = vec2<f32>(ring_r, -1.0);
    } else if (tube_r > 0.0 && half_len > 1e-4) {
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
        // Touhou condensation effect: when `envelope: (expand: ...)` is active (`0 < params.w < 1`),
        // bullets spawn slightly enlarged and softly condense into their crisp final silhouette.
        let env_scale = select(1.0, mix(1.45, 1.0, clamp(params.w, 0.0, 1.0)), params.w > 0.0 && params.w < 0.999);
        let radius = max(pos_radius.w, 0.14) * 1.85 * env_scale;
        // For directional Touhou bullets (`rice`, `amulet`, `butterfly`, `heart`, `crescent`),
        // `shape_extent.xyz` carries the normalized 3D flight tangent (`tube_r == 0.0`).
        var fwd = vec2<f32>(0.0, 1.0);
        if (atlas >= 9u && half_len > 1e-4) {
            let proj = vec2<f32>(
                dot(half_axis, u_camera.cam_right.xyz),
                dot(half_axis, u_camera.cam_up.xyz),
            );
            let plen = length(proj);
            if (plen > 1e-4) {
                fwd = proj / plen;
            }
        }
        let right2 = vec2<f32>(fwd.y, -fwd.x);
        let rot_uv = right2 * uv.x + fwd * uv.y;
        world_rel = pos_radius.xyz
            + u_camera.cam_right.xyz * (rot_uv.x * radius)
            + u_camera.cam_up.xyz * (rot_uv.y * radius);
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
    out.env_params = params.zw;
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
    // Sharp concave 4-point star sparkle
    return (pow(p.x, 0.55) + pow(p.y, 0.55) - pow(r, 0.55)) * 0.55;
}

// Touhou Rice / Pellet bullet (tapered teardrop pointing along +Y)
fn sd_rice(p_in: vec2<f32>) -> f32 {
    let p = vec2<f32>(p_in.x * 1.95, p_in.y * 1.05);
    let q = vec2<f32>(p.x / max(1.0 - 0.28 * p.y, 0.45), p.y);
    return length(q) - 0.68;
}

// Touhou Ofuda / Amulet talisman card (sleek rectangle aligned with +Y)
fn sd_amulet(p_in: vec2<f32>) -> f32 {
    let b = vec2<f32>(0.42, 0.68);
    let d = abs(p_in) - b;
    return length(max(d, vec2<f32>(0.0, 0.0))) + min(max(d.x, d.y), 0.0) - 0.06;
}

// Touhou Butterfly bullet (symmetric upper & lower wings pointing along +Y)
fn sd_butterfly(p_in: vec2<f32>) -> f32 {
    let p = vec2<f32>(abs(p_in.x), p_in.y);
    let upper = length((p - vec2<f32>(0.34, 0.24)) * vec2<f32>(1.05, 1.35)) - 0.38;
    let lower = length((p - vec2<f32>(0.24, -0.26)) * vec2<f32>(1.25, 1.20)) - 0.28;
    let body = length(vec2<f32>(p.x * 3.2, p.y * 1.15)) - 0.42;
    return min(min(upper, lower), body);
}

// Touhou Heart bullet (pointing along +Y)
fn sd_heart(p_in: vec2<f32>) -> f32 {
    var p = vec2<f32>(abs(p_in.x), p_in.y * 0.95 + 0.48) * 0.92;
    if (p.y + p.x > 1.0) {
        return sqrt(dot(p - vec2<f32>(0.25, 0.75), p - vec2<f32>(0.25, 0.75))) - 0.35355339;
    }
    let d1 = dot(p - vec2<f32>(0.0, 1.0), p - vec2<f32>(0.0, 1.0));
    let m = 0.5 * max(p.x + p.y, 0.0);
    let d2 = dot(p - vec2<f32>(m, m), p - vec2<f32>(m, m));
    return sqrt(min(d1, d2)) * sign(p.x - p.y);
}

// Touhou Crescent / Moon-blade bullet (leading curved edge facing +Y)
fn sd_crescent(p_in: vec2<f32>) -> f32 {
    let outer = length(p_in - vec2<f32>(0.0, -0.05)) - 0.72;
    let inner = length(p_in - vec2<f32>(0.0, -0.34)) - 0.62;
    return max(outer, -inner);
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

    // 3D Oriented Shockwave Ring (wraps around a beam axis in true 3D perspective; pure additive glow)
    if (in.capsule_meta.y < -0.5) {
        let r = length(in.local_uv);
        if (r > 1.0) {
            discard;
        }
        let d_ring = abs(r - 0.72) - 0.028;
        let core = smoothstep(0.032, -0.014, d_ring);
        let halo = exp(-max(d_ring, 0.0) * 14.0) * 0.55;
        let vis = in.color.a * fade;
        let out_rgb = (in.color.rgb * (halo + core * glow_boost) + vec3<f32>(core * 0.95)) * vis;
        if (max(out_rgb.r, max(out_rgb.g, out_rgb.b)) <= 0.002) {
            discard;
        }
        // Pure additive glow (`alpha = 0`) so the 3D hoop wraps luminously without occluding the beam.
        return vec4<f32>(out_rgb, 0.0);
    }

    // 3D Oriented Capsule Primitive (continuous volumetric beam / traditional laser)
    if (in.capsule_meta.y > 0.0) {
        let half_len = in.capsule_meta.x;
        let tube_r = in.capsule_meta.y;
        // `along = 0.0` at capsule `start` (muzzle / tail), `1.0` at capsule `end` (beam tip / head).
        let along = clamp((in.local_uv.x + half_len) / max(2.0 * half_len, 1e-4), 0.0, 1.0);
        let cx = clamp(in.local_uv.x, -half_len, half_len);
        let dist = length(in.local_uv - vec2<f32>(cx, 0.0));

        // Decode closed-form LifecycleEnvelope packed in `env_params = [reach, signed_width]`:
        //   - `env_params.x <= 0.0` => no envelope (full reach `1.0`)
        //   - `env_params.y <  0.0` => non-colliding telegraph phase (`tele_mix = -env_params.y`)
        //   - `env_params.y >  0.0` => active/expand/collapse phase (`width_env = env_params.y`)
        let reach = select(1.0, clamp(in.env_params.x, 0.0, 1.0), in.env_params.x > 0.0);
        let tele_mix = select(0.0, clamp(-in.env_params.y, 0.0, 1.0), in.env_params.y < 0.0);
        let width_env = select(
            select(1.0, clamp(in.env_params.y, 0.0, 1.0), in.env_params.y > 0.0),
            0.0,
            in.env_params.y < 0.0,
        );

        if (reach < 0.999 && along > reach + 0.015) {
            discard;
        }
        let reach_fade = select(1.0, 1.0 - smoothstep(max(reach - 0.04, 0.0), reach + 0.002, along), reach < 0.999);

        // Non-colliding Touhou telegraph thin warning line + muzzle charge glow
        if (tele_mix > 0.98) {
            let tele_r = max(tube_r * 0.09, 0.032);
            let norm_t = dist / tele_r;
            let muzzle_d = length(in.local_uv - vec2<f32>(-half_len, 0.0)) / max(tube_r * 0.85, 0.18);
            let charge = exp(-muzzle_d * muzzle_d * 2.4) * (0.75 + 0.25 * sin(sim_time * 28.0));
            if (norm_t > 2.4 && charge < 0.01) {
                discard;
            }
            let pulse = 0.78 + 0.22 * sin(sim_time * 24.0);
            let line_core = exp(-norm_t * norm_t * 5.2) * reach_fade;
            let line_halo = exp(-norm_t * norm_t * 1.2) * 0.45 * pulse * reach_fade;
            let rgb = in.color.rgb * (line_halo + charge * 0.65) + vec3<f32>(line_core * 0.95 + charge * 0.55);
            let vis = in.color.a * fade;
            let out_rgb = rgb * clamp(line_core * 0.85 + line_halo * 0.55 + charge * 0.45, 0.0, 1.0) * vis;
            if (max(out_rgb.r, max(out_rgb.g, out_rgb.b)) <= 0.002) {
                discard;
            }
            return vec4<f32>(out_rgb, 0.0);
        }

        let beam_width_scale = max(width_env, 0.09);

        if (atlas == 6u) {
            // Volumetric long rainbow cannon (`beam_rainbow` / Master Spark):
            //   - Focused muzzle flare + trumpet expansion near `along = 0.0`
            //   - Unidirectional forward plasma surge waves + 7-color spectral bands
            //   - Pure premultiplied additive glow (`alpha = 0`) so overlapping beams burn white-hot
            let trumpet = mix(0.42, 1.0, smoothstep(0.0, 0.09, along)) * (1.0 + 0.18 * along);
            let eff_r = tube_r * trumpet * beam_width_scale;
            let norm_d = dist / eff_r;
            if (norm_d > 1.95) {
                discard;
            }
            let wave = 0.84 + 0.24 * sin(in.local_uv.x * 1.05 - sim_time * 26.0);
            let streak = 0.90 + 0.14 * sin(in.local_uv.y * 4.5 / max(eff_r, 0.08) + in.local_uv.x * 0.55 - sim_time * 18.0);
            let end_fade = (1.0 - smoothstep(0.84, 1.0, along)) * reach_fade;

            let muzzle_d = length(in.local_uv - vec2<f32>(-half_len, 0.0)) / (tube_r * max(beam_width_scale, 0.35) * 1.15);
            let muzzle_flare = exp(-muzzle_d * muzzle_d * 2.2) * 1.45;

            let core = exp(-norm_d * norm_d * 6.2) * end_fade;
            let body = exp(-norm_d * norm_d * 1.85) * wave * streak * end_fade;
            let halo = exp(-norm_d * norm_d * 0.72) * 0.58 * end_fade;

            let band = in.local_uv.y / (eff_r * 1.55) + in.local_uv.x * 0.035 - sim_time * 1.15;
            let sheath_rgb = in.color.rgb * rainbow_palette(band);
            let vis = in.color.a * fade;
            let out_rgb = (sheath_rgb * (halo + body * glow_boost) + vec3<f32>(core * 1.35 + muzzle_flare)) * vis;
            if (max(out_rgb.r, max(out_rgb.g, out_rgb.b)) <= 0.002) {
                discard;
            }
            return vec4<f32>(out_rgb, 0.0);
        } else if (atlas == 8u) {
            // Classic Touhou Straight Laser (`beam_solid`):
            //   - Uniform tube width (no cannon trumpet), razor-bright snow-white core + vivid colored sheath
            //   - Compact origin pinpoint at `along = 0.0` (forms luminous spiral arcs without an oversized ball)
            //   - Pure premultiplied additive blending (`alpha = 0`) so crossing lattices burn pure white-hot
            let eff_r = tube_r * beam_width_scale;
            let norm_d = dist / eff_r;
            if (norm_d > 1.95) {
                discard;
            }
            let cap_fade = smoothstep(0.0, 0.015, along) * (1.0 - smoothstep(0.95, 1.0, along)) * reach_fade;
            let shimmer = 0.94 + 0.08 * sin(in.local_uv.x * 1.6 - sim_time * 22.0);

            let origin_d = length(in.local_uv - vec2<f32>(-half_len, 0.0)) / (tube_r * max(beam_width_scale, 0.35) * 1.05);
            let origin_pin = exp(-origin_d * origin_d * 3.8) * 0.72 * reach_fade;

            let core = exp(-norm_d * norm_d * 7.5) * cap_fade;
            let body = exp(-norm_d * norm_d * 2.35) * shimmer * cap_fade;
            let halo = exp(-norm_d * norm_d * 0.95) * 0.26 * cap_fade;

            let vis = in.color.a * fade;
            let out_rgb = (in.color.rgb * (halo + body * clamp(glow_boost, 0.9, 1.32))
                + vec3<f32>(core * 0.92 + origin_pin * 0.65)) * vis;
            if (max(out_rgb.r, max(out_rgb.g, out_rgb.b)) <= 0.002) {
                discard;
            }
            return vec4<f32>(out_rgb, 0.0);
        } else if (atlas == 7u) {
            // Traditional STG Loose Laser / Needle Beam:
            //   - Tapered fading tail at `along = 0.0`
            //   - Crisp full-width core through the body
            //   - Sharp spearhead tip + leading spark at `along = 1.0`
            let tail_taper = mix(0.18, 1.0, smoothstep(0.0, 0.32, along));
            let head_taper = mix(1.0, 0.25, smoothstep(0.86, 1.0, along));
            let eff_r = tube_r * tail_taper * head_taper * beam_width_scale;
            let norm_d = dist / max(eff_r, 0.02);
            if (norm_d > 1.95) {
                discard;
            }
            let tail_alpha = smoothstep(0.0, 0.28, along) * reach_fade;
            let head_d = length(in.local_uv - vec2<f32>(half_len * 0.90, 0.0)) / (tube_r * 1.35);
            let head_spark = exp(-head_d * head_d * 3.0) * 1.35 * reach_fade;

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
            let norm_d = dist / (tube_r * beam_width_scale);
            if (norm_d > 1.95) {
                discard;
            }
            let pulse = 0.76 + 0.24 * sin(in.local_uv.x * 2.4 - sim_time * 24.0);
            let end_fade = (1.0 - smoothstep(0.86, 1.0, along)) * reach_fade;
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
    } else if (atlas == 9u) {
        // Directional Rice / Pellet bullet
        let d = sd_rice(in.local_uv);
        core = smoothstep(0.06, -0.05, d);
        white_hot = smoothstep(-0.12, -0.36, d);
        halo = exp(-max(d, 0.0) * 6.5) * 0.48;
    } else if (atlas == 10u) {
        // Directional Ofuda / Amulet card with inner seal highlight
        let d = sd_amulet(in.local_uv);
        core = smoothstep(0.05, -0.03, d);
        let seal = smoothstep(0.04, -0.02, abs(d + 0.14) - 0.025);
        white_hot = max(smoothstep(-0.14, -0.30, d) * 0.72, seal * 0.65);
        halo = exp(-max(d, 0.0) * 7.0) * 0.44;
    } else if (atlas == 11u) {
        // Directional Butterfly bullet
        let d = sd_butterfly(in.local_uv);
        core = smoothstep(0.05, -0.04, d);
        white_hot = smoothstep(-0.08, -0.22, d) * 0.85;
        halo = exp(-max(d, 0.0) * 6.2) * 0.52;
    } else if (atlas == 12u) {
        // Directional Heart bullet
        let d = sd_heart(in.local_uv);
        core = smoothstep(0.05, -0.04, d);
        white_hot = smoothstep(-0.08, -0.24, d) * 0.80;
        halo = exp(-max(d, 0.0) * 6.0) * 0.50;
    } else if (atlas == 13u) {
        // Directional Crescent / Moon-blade bullet
        let d = sd_crescent(in.local_uv);
        core = smoothstep(0.05, -0.04, d);
        white_hot = smoothstep(-0.05, -0.18, d) * 0.90;
        halo = exp(-max(d, 0.0) * 6.5) * 0.54;
    } else if (atlas == 14u || atlas == 15u || atlas == 17u) {
        // Directional slender blade/arrow/kunai silhouette
        let p = in.local_uv;
        let taper = max(0.14, 0.34 - max(p.y, 0.0) * 0.28);
        let d = length(vec2<f32>(p.x / taper, p.y / 0.86)) - 1.0;
        let dn = d * 0.26;
        core = smoothstep(0.05, -0.03, dn);
        white_hot = smoothstep(-0.04, -0.18, dn) * 0.92;
        halo = exp(-max(dn, 0.0) * 7.0) * 0.50;
    } else if (atlas == 16u) {
        // Directional Scale / pointed-peach bullet
        let p = in.local_uv;
        let w = mix(0.58, 0.22, clamp(p.y * 0.7 + 0.35, 0.0, 1.0));
        let d = (length(vec2<f32>(p.x / w, p.y / 0.76)) - 1.0) * 0.38;
        core = smoothstep(0.05, -0.04, d);
        white_hot = smoothstep(-0.06, -0.22, d) * 0.85;
        halo = exp(-max(d, 0.0) * 6.5) * 0.52;
    } else if (atlas == 18u) {
        // Directional plump Oval bullet
        let p = in.local_uv;
        let d = (length(vec2<f32>(p.x / 0.48, p.y / 0.82)) - 1.0) * 0.44;
        core = smoothstep(0.05, -0.04, d);
        white_hot = smoothstep(-0.08, -0.26, d) * 0.88;
        halo = exp(-max(d, 0.0) * 6.5) * 0.50;
    } else if (atlas == 1u) {
        // Touhou Luminous Light Orb (`orb_glow` / 大玉・光玉): soft white heart radiating into a wide saturated aura.
        let r = sqrt(r2);
        let edge = smoothstep(1.0, 0.72, r);
        core = exp(-r2 * 2.35) * edge;
        white_hot = exp(-r2 * 6.2) * edge;
        halo = exp(-r2 * 1.25) * 0.56 * edge;
    } else {
        // Classic Touhou Round Bullet (`orb` / 小玉・中玉): crisp pure-white core + vivid solid colored rim + soft outer glow.
        let r = sqrt(r2);
        core = smoothstep(0.72, 0.64, r);
        white_hot = smoothstep(0.49, 0.34, r);
        halo = exp(-max(r - 0.64, 0.0) * 6.8) * 0.48 * smoothstep(1.0, 0.82, r);
    }

    // Touhou self-luminous compositing:
    //   - Inside `core`: pure snow-white inner center transitioning cleanly to vivid saturated bullet color on the rim.
    //   - Outside `core`: pure additive colored halo (`alpha -> 0`) so dense overlapping patterns stay crisp and readable.
    let vis = in.color.a * fade;
    let body_tint = in.color.rgb * clamp(glow_boost, 1.0, 1.45);
    let body_rgb = mix(body_tint, vec3<f32>(1.0, 1.0, 1.0), clamp(white_hot, 0.0, 1.0));
    let out_rgb = (body_rgb * core + in.color.rgb * (halo * 0.88)) * vis;
    let out_alpha = clamp(core * vis, 0.0, 1.0);
    if (max(out_alpha, max(out_rgb.r, max(out_rgb.g, out_rgb.b))) <= 0.002) {
        discard;
    }
    return vec4<f32>(out_rgb, out_alpha);
}
