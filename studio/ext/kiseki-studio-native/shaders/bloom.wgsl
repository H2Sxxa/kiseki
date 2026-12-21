// Kiseki Studio — HDR Dual-Kawase Multi-Level GPU Bloom & Filmic Tone Mapping (WGSL)

struct BloomUniform {
    // [inv_width, inv_height, threshold / bloom_intensity, knee / encode_srgb]
    params: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u_bloom: BloomUniform;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var src_sampler: sampler;
@group(0) @binding(3) var aux_tex: texture_2d<f32>;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_fullscreen(@builtin(vertex_index) vid: u32) -> VsOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    let p = pos[vid];
    var out: VsOut;
    out.clip_pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

fn soft_threshold(col_in: vec3<f32>, threshold: f32, knee: f32) -> vec3<f32> {
    // Cap extreme additive stacks so dense laser clusters glow cleanly without foggy washout.
    let col = min(col_in, vec3<f32>(4.5));
    let br = max(col.r, max(col.g, col.b));
    let soft = clamp(br - threshold + knee, 0.0, 2.0 * knee);
    let soft_term = (soft * soft) / max(4.0 * knee, 1e-4);
    let contrib = max(soft_term, br - threshold) / max(br, 1e-4);
    return col * max(contrib, 0.0);
}

// Pass 0: Prefilter HDR bright energy + 5-tap Dual-Kawase downsample.
@fragment
fn fs_prefilter(in: VsOut) -> @location(0) vec4<f32> {
    let hp = u_bloom.params.xy;
    let thresh = u_bloom.params.z;
    let knee = u_bloom.params.w;

    var sum = soft_threshold(textureSample(src_tex, src_sampler, in.uv).rgb, thresh, knee) * 4.0;
    sum += soft_threshold(textureSample(src_tex, src_sampler, in.uv + vec2<f32>(-hp.x, -hp.y)).rgb, thresh, knee);
    sum += soft_threshold(textureSample(src_tex, src_sampler, in.uv + vec2<f32>( hp.x, -hp.y)).rgb, thresh, knee);
    sum += soft_threshold(textureSample(src_tex, src_sampler, in.uv + vec2<f32>(-hp.x,  hp.y)).rgb, thresh, knee);
    sum += soft_threshold(textureSample(src_tex, src_sampler, in.uv + vec2<f32>( hp.x,  hp.y)).rgb, thresh, knee);
    return vec4<f32>(sum * 0.125, 1.0);
}

// Downsample passes: 5-tap Dual-Kawase filter.
@fragment
fn fs_downsample(in: VsOut) -> @location(0) vec4<f32> {
    let hp = u_bloom.params.xy;
    var sum = textureSample(src_tex, src_sampler, in.uv).rgb * 4.0;
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>(-hp.x, -hp.y)).rgb;
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>( hp.x, -hp.y)).rgb;
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>(-hp.x,  hp.y)).rgb;
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>( hp.x,  hp.y)).rgb;
    return vec4<f32>(sum * 0.125, 1.0);
}

// Upsample passes: 8-tap Dual-Kawase tent filter (blended additively onto next larger mip).
@fragment
fn fs_upsample(in: VsOut) -> @location(0) vec4<f32> {
    let hp = u_bloom.params.xy;
    var sum = textureSample(src_tex, src_sampler, in.uv + vec2<f32>(-hp.x * 2.0, 0.0)).rgb;
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>( hp.x * 2.0, 0.0)).rgb;
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>(0.0, -hp.y * 2.0)).rgb;
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>(0.0,  hp.y * 2.0)).rgb;
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>(-hp.x, -hp.y)).rgb * 2.0;
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>( hp.x, -hp.y)).rgb * 2.0;
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>(-hp.x,  hp.y)).rgb * 2.0;
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>( hp.x,  hp.y)).rgb * 2.0;
    return vec4<f32>(sum * (1.0 / 12.0), 1.0);
}

// Vivid ACES-inspired filmic curve: preserves saturated neon danmaku colors while
// rolling over-bright laser intersections cleanly into luminous pure white.
fn aces_vivid(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

// Final composite: HDR scene + multi-level bloom -> tone-mapped display target.
@fragment
fn fs_composite(in: VsOut) -> @location(0) vec4<f32> {
    let hdr = textureSample(src_tex, src_sampler, in.uv).rgb;
    let bloom = textureSample(aux_tex, src_sampler, in.uv).rgb;
    let intensity = u_bloom.params.z;
    let combined = max(hdr + bloom * intensity, vec3<f32>(0.0));
    var mapped = aces_vivid(combined);
    if (u_bloom.params.w > 0.5) {
        mapped = pow(mapped, vec3<f32>(1.0 / 2.2));
    }
    return vec4<f32>(mapped, 1.0);
}
