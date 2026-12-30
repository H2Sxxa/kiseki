// Kiseki Studio — GPU-Driven Closed-Form Trajectory Evaluator, Frustum/LOD Culler,
// Bucket Compaction, 3D Basis Precomputer & Indirect Draw Argument Generator (WGSL).

struct MeshInstance {
    pos_radius: vec4<f32>,
    color_rgba: vec4<f32>,
    material_meta: vec4<f32>,
    params: vec4<f32>,
    shape_extent: vec4<f32>,
}

struct GpuSegment {
    // [t_start, t_end, bounding_radius, traj_kind]
    time_meta: vec4<f32>,
    // Static/Linear/Accel: [origin.xyz, 0]
    // CircularArc:         [center.xyz, radius]
    // CubicHermite:        [p0.xyz, duration]
    p0: vec4<f32>,
    // Linear/Accel:        [vel.xyz, 0]
    // CircularArc:         [initial_angle, angular_velocity, axial_velocity, 0]
    // CubicHermite:        [v0.xyz, p1.x]
    p1: vec4<f32>,
    // Accel:               [acc.xyz, 0]
    // CubicHermite:        [p1.y, p1.z, v1.x, v1.y]
    p2: vec4<f32>,
    // CubicHermite:        [v1.z, 0, 0, 0]
    p3: vec4<f32>,
    color_rgba: vec4<f32>,
    color_rate: vec4<f32>,
    // [emissive, dissolve_start, dissolve_duration, atlas_id]
    mat_meta: vec4<f32>,
    // [telegraph, expand, collapse, envelope_lifetime (<0 => none)]
    env_meta: vec4<f32>,
    // [bounce_count, trigger_generation, base_params[2], base_params[3]]
    params: vec4<f32>,
    // [half_axis.xyz, tube_radius]
    shape_extent: vec4<f32>,
}

struct StagedInstance {
    inst: MeshInstance,
    bucket: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

struct EvalUniform {
    cam_pos_time: vec4<f32>,      // [cam_pos.xyz, sim_time]
    cam_right_flags: vec4<f32>,   // [cam_right.xyz, use_mesh3d (0/1)]
    cam_up_count: vec4<f32>,      // [cam_up.xyz, input_count]
    frustum: array<vec4<f32>, 6>, // camera-relative inward planes (nx, ny, nz, d)
    lod_meta: vec4<f32>,          // [billboard_min_ang_sq, max_dist_sq, input_is_segments (0/1), max_instances]
    mesh_first: array<vec4<u32>, 4>,
    mesh_count: array<vec4<u32>, 4>,
}

// 15 3D mesh kinds (0..14) + 3 billboard sub-buckets (15 = sprites, 16 = beams, 17 = rings)
const NUM_MESH_KINDS: u32 = 15u;
const NUM_BUCKETS: u32 = 18u;

struct DispatchCounters {
    visible_count: atomic<u32>,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
    bucket_counts: array<atomic<u32>, 18>,
    bucket_offsets: array<u32, 18>,
    bucket_cursors: array<atomic<u32>, 18>,
}

@group(0) @binding(0) var<uniform> u_eval: EvalUniform;
@group(0) @binding(1) var<storage, read> in_segments: array<GpuSegment>;
@group(0) @binding(2) var<storage, read> in_instances: array<MeshInstance>;
@group(0) @binding(3) var<storage, read_write> staging: array<StagedInstance>;
@group(0) @binding(4) var<storage, read_write> out_instances: array<MeshInstance>;
@group(0) @binding(5) var<storage, read_write> counters: DispatchCounters;
@group(0) @binding(6) var<storage, read_write> indirect_args: array<u32>;

fn smoothstep_clamped(e0: f32, e1: f32, x: f32) -> f32 {
    if (e1 <= e0) {
        return select(0.0, 1.0, x >= e0);
    }
    let t = clamp((x - e0) / (e1 - e0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn frustum_visible(rel_pos: vec3<f32>, radius: f32) -> bool {
    for (var p = 0u; p < 6u; p = p + 1u) {
        let plane = u_eval.frustum[p];
        if (dot(plane.xyz, rel_pos) + plane.w < -radius) {
            return false;
        }
    }
    return true;
}

fn classify_bucket(inst: MeshInstance, dist_sq: f32, use_mesh3d: bool) -> u32 {
    let atlas = u32(max(inst.material_meta.z + 0.5, 0.0));
    let is_capsule_geo = inst.shape_extent.w > 0.0;
    if (atlas == 4u && is_capsule_geo) {
        return select(17u, 8u, use_mesh3d); // Torus (8) vs 2D ring (17)
    }
    if (is_capsule_geo) {
        // True 3D Volumetric Capsule Laser in 3D mode; billboard beam in 2D mode.
        if (use_mesh3d) {
            return 9u;
        }
        return select(16u, 15u, atlas == 7u);
    }
    let r = max(inst.pos_radius.w, 0.0);
    if (!use_mesh3d || (r * r) < dist_sq * u_eval.lod_meta.x) {
        return 15u; // Billboard sprite (or sub-pixel distant LOD downgrade)
    }
    switch atlas {
        case 0u, 1u: { return 0u; }  // Sphere
        case 2u:     { return 1u; }  // Star5
        case 3u, 5u: { return 2u; }  // Diamond
        case 4u:     { return 8u; }  // Torus
        case 9u:     { return 3u; }  // Rice
        case 10u:    { return 4u; }  // Amulet
        case 11u:    { return 5u; }  // Butterfly
        case 12u:    { return 6u; }  // Heart
        case 13u:    { return 7u; }  // Crescent
        case 14u:    { return 10u; } // Knife
        case 15u:    { return 11u; } // Arrow
        case 16u:    { return 12u; } // Scale
        case 17u:    { return 13u; } // Kunai
        case 18u:    { return 14u; } // Oval
        default:     { return 15u; }
    }
}

fn build_flight_basis_gpu(tangent: vec3<f32>, spin: f32, do_spin: bool) -> mat3x3<f32> {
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
    return mat3x3<f32>(right, up, fwd);
}

fn mesh_first_for(kind: u32) -> u32 {
    let v = u_eval.mesh_first[kind / 4u];
    switch (kind % 4u) {
        case 0u: { return v.x; }
        case 1u: { return v.y; }
        case 2u: { return v.z; }
        default: { return v.w; }
    }
}

fn mesh_count_for(kind: u32) -> u32 {
    let v = u_eval.mesh_count[kind / 4u];
    switch (kind % 4u) {
        case 0u: { return v.x; }
        case 1u: { return v.y; }
        case 2u: { return v.z; }
        default: { return v.w; }
    }
}

@compute @workgroup_size(1)
fn clear_counters() {
    atomicStore(&counters.visible_count, 0u);
    for (var b = 0u; b < NUM_BUCKETS; b = b + 1u) {
        atomicStore(&counters.bucket_counts[b], 0u);
        atomicStore(&counters.bucket_cursors[b], 0u);
        counters.bucket_offsets[b] = 0u;
    }
}

@compute @workgroup_size(64)
fn eval_and_cull(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    let total = u32(u_eval.cam_up_count.w);
    if (i >= total) {
        return;
    }

    let use_mesh3d = u_eval.cam_right_flags.w > 0.5;
    let max_inst = u32(u_eval.lod_meta.w);
    var inst: MeshInstance;
    var dist_sq = 0.0;

    if (u_eval.lod_meta.z > 0.5) {
        // Path A: GPU-Resident Closed-Form Trajectory & Appearance Evaluation
        let seg = in_segments[i];
        let sim_time = u_eval.cam_pos_time.w;
        if (sim_time < seg.time_meta.x || sim_time >= seg.time_meta.y) {
            return;
        }
        let tau = max(sim_time - seg.time_meta.x, 0.0);
        let kind = u32(seg.time_meta.w + 0.5);

        var world_pos = seg.p0.xyz;
        var vel = vec3<f32>(0.0, 0.0, 0.0);

        if (kind == 1u) {
            // Linear
            vel = seg.p1.xyz;
            world_pos = seg.p0.xyz + vel * tau;
        } else if (kind == 2u) {
            // ConstantAcceleration
            vel = seg.p1.xyz + seg.p2.xyz * tau;
            world_pos = seg.p0.xyz + seg.p1.xyz * tau + seg.p2.xyz * (0.5 * tau * tau);
        } else if (kind == 3u) {
            // CircularArc
            let r = seg.p0.w;
            let angle = seg.p1.x + seg.p1.y * tau;
            let ca = cos(angle);
            let sa = sin(angle);
            world_pos = vec3<f32>(
                seg.p0.x + r * ca,
                seg.p0.y + seg.p1.z * tau,
                seg.p0.z + r * sa,
            );
            vel = vec3<f32>(-r * seg.p1.y * sa, seg.p1.z, r * seg.p1.y * ca);
        } else if (kind == 4u) {
            // CubicHermite
            let dur = max(seg.p0.w, 1e-5);
            let u = clamp(tau / dur, 0.0, 1.0);
            let u2 = u * u;
            let u3 = u2 * u;
            let p0 = seg.p0.xyz;
            let v0 = seg.p1.xyz;
            let p1 = vec3<f32>(seg.p1.w, seg.p2.x, seg.p2.y);
            let v1 = vec3<f32>(seg.p2.z, seg.p2.w, seg.p3.x);
            let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
            let h10 = u3 - 2.0 * u2 + u;
            let h01 = -2.0 * u3 + 3.0 * u2;
            let h11 = u3 - u2;
            world_pos = h00 * p0 + (h10 * dur) * v0 + h01 * p1 + (h11 * dur) * v1;
            let dh00 = 6.0 * u2 - 6.0 * u;
            let dh10 = 3.0 * u2 - 4.0 * u + 1.0;
            let dh01 = -6.0 * u2 + 6.0 * u;
            let dh11 = 3.0 * u2 - 2.0 * u;
            vel = (dh00 * p0 + dh01 * p1) / dur + dh10 * v0 + dh11 * v1;
        }

        let rel_pos = world_pos - u_eval.cam_pos_time.xyz;
        let bound_r = seg.time_meta.z;
        dist_sq = dot(rel_pos, rel_pos);
        if (dist_sq > u_eval.lod_meta.y || !frustum_visible(rel_pos, bound_r)) {
            return;
        }

        // Closed-form Appearance + LifecycleEnvelope
        let color = clamp(seg.color_rgba + seg.color_rate * tau, vec4<f32>(0.0), vec4<f32>(1.0));
        var dissolve = 0.0;
        if (seg.mat_meta.z > 0.0 && tau > seg.mat_meta.y) {
            dissolve = clamp((tau - seg.mat_meta.y) / seg.mat_meta.z, 0.0, 1.0);
        }
        var params = seg.params;
        let t_tele = max(seg.env_meta.x, 0.0);
        let t_exp = max(seg.env_meta.y, 0.0);
        let t_col = max(seg.env_meta.z, 0.0);
        let env_life = seg.env_meta.w;
        if (env_life >= 0.0 && (t_tele > 0.0 || t_exp > 0.0 || t_col > 0.0)) {
            var reach = 1.0;
            if (t_tele > 0.0) {
                reach = smoothstep_clamped(0.0, max(min(t_tele, 0.10), 0.02), tau);
            } else if (t_exp > 0.0) {
                reach = smoothstep_clamped(0.0, max(t_exp * 0.85, 0.04), tau);
            }
            var tele_mix = 0.0;
            if (t_tele > 0.0) {
                if (tau < t_tele) {
                    tele_mix = 1.0;
                } else if (t_exp > 0.0) {
                    tele_mix = 1.0 - smoothstep_clamped(t_tele, t_tele + max(t_exp * 0.65, 0.01), tau);
                }
            }
            var expand_w = 1.0;
            if (tau < t_tele) {
                expand_w = 0.0;
            } else if (t_exp > 0.0) {
                expand_w = smoothstep_clamped(t_tele, t_tele + t_exp, tau);
            }
            var collapse_w = 1.0;
            if (t_col > 0.0 && env_life > 0.0) {
                collapse_w = smoothstep_clamped(0.0, t_col, max(env_life - tau, 0.0));
            }
            let width_scale = expand_w * collapse_w;
            let env_fade = select(collapse_w, 1.0, tau < t_tele);
            params.z = max(reach, 0.001);
            params.w = select(max(width_scale, 0.001), -tele_mix, tele_mix > 0.001);
            dissolve = 1.0 - (1.0 - dissolve) * env_fade;
        }

        var shape_extent = seg.shape_extent;
        if (shape_extent.w == 0.0) {
            let vlen = length(vel);
            if (vlen > 1e-5) {
                shape_extent = vec4<f32>(vel / vlen, 0.0);
            }
        }

        inst = MeshInstance(
            vec4<f32>(rel_pos, bound_r),
            color,
            vec4<f32>(seg.mat_meta.x, dissolve, seg.mat_meta.w, 0.0),
            params,
            shape_extent,
        );
    } else {
        // Path B: CPU-extracted batch (terrain / anchored / color_cycle) -> GPU bucketing + Indirect Draw
        inst = in_instances[i];
        dist_sq = dot(inst.pos_radius.xyz, inst.pos_radius.xyz);
    }

    let bucket = classify_bucket(inst, dist_sq, use_mesh3d);
    let slot = atomicAdd(&counters.visible_count, 1u);
    if (slot >= max_inst) {
        return;
    }
    staging[slot] = StagedInstance(inst, bucket, 0u, 0u, 0u);
    atomicAdd(&counters.bucket_counts[bucket], 1u);
}

@compute @workgroup_size(1)
fn prefix_sum_and_indirect() {
    var running = 0u;
    for (var b = 0u; b < NUM_BUCKETS; b = b + 1u) {
        let count = atomicLoad(&counters.bucket_counts[b]);
        counters.bucket_offsets[b] = running;
        if (b < NUM_MESH_KINDS) {
            let base = b * 5u;
            indirect_args[base + 0u] = mesh_count_for(b);
            indirect_args[base + 1u] = count;
            indirect_args[base + 2u] = mesh_first_for(b);
            indirect_args[base + 3u] = 0u;
            indirect_args[base + 4u] = running;
        }
        running = running + count;
    }
    // Single DrawIndirectArgs for all billboard sub-buckets (15, 16, 17) combined
    let bb_start = counters.bucket_offsets[15u];
    let bb_count = atomicLoad(&counters.bucket_counts[15u])
        + atomicLoad(&counters.bucket_counts[16u])
        + atomicLoad(&counters.bucket_counts[17u]);
    let bb_base = NUM_MESH_KINDS * 5u;
    indirect_args[bb_base + 0u] = 6u;
    indirect_args[bb_base + 1u] = bb_count;
    indirect_args[bb_base + 2u] = 0u;
    indirect_args[bb_base + 3u] = bb_start;
}

@compute @workgroup_size(64)
fn scatter_and_basis(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    let total = min(atomicLoad(&counters.visible_count), u32(u_eval.lod_meta.w));
    if (i >= total) {
        return;
    }
    let staged = staging[i];
    let bucket = staged.bucket;
    let local_idx = atomicAdd(&counters.bucket_cursors[bucket], 1u);
    let dst = counters.bucket_offsets[bucket] + local_idx;

    var inst = staged.inst;
    // Precompute 3x3 flight basis for non-capsule 3D meshes (buckets 0..8 and 10..14).
    // Capsule lasers (bucket 9) preserve `params.zw` (envelope) & `shape_extent` (axis + tube_r).
    if (bucket < NUM_MESH_KINDS && bucket != 9u) {
        let sim_time = u_eval.cam_pos_time.w;
        let atlas = u32(max(inst.material_meta.z + 0.5, 0.0));
        let spin_mesh = (atlas == 2u || atlas == 3u || atlas == 5u);
        let phase = inst.shape_extent.x * 1.7 + inst.shape_extent.z * 2.3 + inst.shape_extent.y * 1.3;
        let basis = build_flight_basis_gpu(inst.shape_extent.xyz, sim_time * 2.8 + phase, spin_mesh);
        inst.params = vec4<f32>(basis[0], basis[2].x);
        inst.shape_extent = vec4<f32>(basis[1], basis[2].y);
        inst.material_meta.w = basis[2].z;
    }
    out_instances[dst] = inst;
}
