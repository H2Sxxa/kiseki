//! Pure-data appearance contract and O(1) deterministic material evaluation.
//!
//! `kiseki-core` owns material semantics without referencing any graphics API,
//! GPU resource handle, or host engine type.

use kiseki_ir::{ColorCycle, ColorCycleMode, LifecycleEnvelope, ScaleSpec};

use crate::math::SimTime;
use crate::storage::SegmentRecord;

/// Pure-data material appearance state evaluated in `O(1)` time from a located segment.
///
/// Deliberately `repr(Rust)` with zero graphics-backend handles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppearanceState {
    /// Linear RGBA chromaticity `[r, g, b, a]`.
    pub color_rgba: [f32; 4],
    /// Emissive intensity multiplier (`>= 0.0`).
    pub emissive: f32,
    /// Dissolve progress in `[0.0, 1.0]` (`0.0` = solid, `1.0` = fully dissolved).
    pub dissolve: f32,
    /// Texture atlas identifier defined by the host material schema.
    pub atlas_id: u32,
    /// Evaluated closed-form scale multiplier (`>= 0.01`, default `1.0`).
    pub scale: f32,
    /// Generic material parameters for backend-agnostic shaders.
    pub params: [f32; 4],
    /// Optional 3D primitive extent `[half_axis_x, half_axis_y, half_axis_z, tube_radius]`.
    ///
    /// `[0.0; 4]` indicates an isotropic point/sphere primitive using `bounding_radius`.
    /// When `tube_radius > 0.0`, the instance represents a 3D capsule segment spanning
    /// `pos - half_axis` to `pos + half_axis` with radius `tube_radius`.
    pub shape_extent: [f32; 4],
}

/// Immutable declarative appearance program attached to a [`SegmentRecord`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppearanceProgram {
    /// Base linear RGBA color at local segment time `dt = 0`.
    pub base_color: [f32; 4],
    /// Linear color rate of change per second of local segment time.
    pub color_rate: [f32; 4],
    /// Base emissive intensity at `dt = 0`.
    pub base_emissive: f32,
    /// Emissive increment applied per event-baked bounce (`bounce_count`).
    pub emissive_per_bounce: f32,
    /// Dissolve start offset in local segment seconds.
    pub dissolve_start: f64,
    /// Dissolve duration in seconds (`<= 0.0` disables time-based dissolve).
    pub dissolve_duration: f64,
    /// Texture atlas identifier.
    pub atlas_id: u32,
    /// Static generic material parameters.
    pub base_params: [f32; 4],
    /// Optional 3D primitive extent `[half_axis_x, half_axis_y, half_axis_z, tube_radius]`.
    pub shape_extent: [f32; 4],
    /// Optional closed-form periodic multi-color / flash palette evaluated in `O(1)` time.
    pub color_cycle: Option<ColorCycle>,
    /// Optional closed-form lifecycle envelope (`telegraph` -> `expand` -> `hold` -> `collapse`).
    pub envelope: Option<LifecycleEnvelope>,
    /// Segment lifetime in seconds used to evaluate the `collapse` tail of `envelope`.
    pub envelope_lifetime: f64,
    /// Closed-form dynamic scale (`base` + linear `rate` per second).
    pub scale: ScaleSpec,
}

impl AppearanceProgram {
    /// Constructs a static solid-color appearance program with no time fade or bounce boost.
    pub const fn solid(color_rgba: [f32; 4], emissive: f32, atlas_id: u32) -> Self {
        Self {
            base_color: color_rgba,
            color_rate: [0.0, 0.0, 0.0, 0.0],
            base_emissive: emissive,
            emissive_per_bounce: 0.0,
            dissolve_start: 0.0,
            dissolve_duration: 0.0,
            atlas_id,
            base_params: [0.0, 0.0, 0.0, 0.0],
            shape_extent: [0.0, 0.0, 0.0, 0.0],
            color_cycle: None,
            envelope: None,
            envelope_lifetime: f64::INFINITY,
            scale: ScaleSpec::IDENTITY,
        }
    }

    /// Attaches a 3D capsule extent (`half_axis` from midpoint to endpoint + `tube_radius`).
    pub const fn with_capsule_extent(mut self, half_axis: [f32; 3], tube_radius: f32) -> Self {
        self.shape_extent = [half_axis[0], half_axis[1], half_axis[2], tube_radius];
        self
    }

    /// Attaches a closed-form periodic multi-color / warning-flash palette.
    pub const fn with_color_cycle(mut self, cycle: ColorCycle) -> Self {
        self.color_cycle = Some(cycle);
        self
    }

    /// Attaches a closed-form lifecycle envelope (`telegraph` -> `expand` -> `hold` -> `collapse`).
    pub const fn with_envelope(mut self, envelope: LifecycleEnvelope, lifetime: f64) -> Self {
        self.envelope = Some(envelope);
        self.envelope_lifetime = lifetime;
        self
    }

    /// Attaches a closed-form dynamic scale (`base` + linear `rate` per second).
    pub const fn with_scale(mut self, scale: ScaleSpec) -> Self {
        self.scale = scale;
        self
    }
}

/// Pure `O(1)` appearance evaluation from a deduplicated [`AppearanceProgram`],
/// event-baked segment counters, and local elapsed time `dt`.
pub fn eval_appearance_program(
    prog: &AppearanceProgram,
    bounce_count: u32,
    trigger_generation: u32,
    dt: SimTime,
) -> AppearanceState {
    let clamped_dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
    let dt_f32 = clamped_dt as f32;

    let color_rgba = if let Some(cycle) = prog.color_cycle
        && cycle.count >= 2
        && cycle.freq_hz > 0.0
    {
        let count = (cycle.count as usize).min(4);
        let phase = (clamped_dt * f64::from(cycle.freq_hz)).rem_euclid(1.0) * (count as f64);
        let idx = (phase.floor() as usize) % count;
        match cycle.mode {
            ColorCycleMode::Step => cycle.colors[idx],
            ColorCycleMode::Smooth => {
                let next = (idx + 1) % count;
                let u = phase.fract() as f32;
                let a = cycle.colors[idx];
                let b = cycle.colors[next];
                [
                    (a[0] + (b[0] - a[0]) * u).clamp(0.0, 1.0),
                    (a[1] + (b[1] - a[1]) * u).clamp(0.0, 1.0),
                    (a[2] + (b[2] - a[2]) * u).clamp(0.0, 1.0),
                    (a[3] + (b[3] - a[3]) * u).clamp(0.0, 1.0),
                ]
            }
        }
    } else {
        [
            (prog.base_color[0] + prog.color_rate[0] * dt_f32).clamp(0.0, 1.0),
            (prog.base_color[1] + prog.color_rate[1] * dt_f32).clamp(0.0, 1.0),
            (prog.base_color[2] + prog.color_rate[2] * dt_f32).clamp(0.0, 1.0),
            (prog.base_color[3] + prog.color_rate[3] * dt_f32).clamp(0.0, 1.0),
        ]
    };

    let bounces = bounce_count as f32;
    let emissive = (prog.base_emissive + prog.emissive_per_bounce * bounces).max(0.0);

    let mut dissolve = if prog.dissolve_duration > 0.0 && clamped_dt > prog.dissolve_start {
        (((clamped_dt - prog.dissolve_start) / prog.dissolve_duration).clamp(0.0, 1.0)) as f32
    } else {
        0.0
    };

    let mut params = prog.base_params;
    params[0] = bounce_count as f32;
    params[1] = trigger_generation as f32;

    if let Some(env) = prog.envelope
        && !env.is_none()
    {
        let [width_scale, reach, telegraph_mix, env_fade] =
            env.eval(clamped_dt, prog.envelope_lifetime);
        params[2] = reach.max(0.001);
        params[3] = if telegraph_mix > 0.001 {
            -telegraph_mix
        } else {
            width_scale.max(0.001)
        };
        dissolve = 1.0 - (1.0 - dissolve) * env_fade;
    }

    let scale = prog.scale.eval(clamped_dt) as f32;
    let mut shape_extent = prog.shape_extent;
    if shape_extent[3] > 0.0 {
        shape_extent[3] *= scale;
    }

    AppearanceState {
        color_rgba,
        emissive,
        dissolve,
        atlas_id: prog.atlas_id,
        scale,
        params,
        shape_extent,
    }
}

/// Pure `O(1)` appearance evaluation bound to a located segment and its local elapsed time `dt`.
///
/// Uses only immutable segment data and event-baked counters (`bounce_count`,
/// `trigger_generation`) in `segment.header`—never walks event history.
pub fn eval_appearance(segment: &SegmentRecord, dt: SimTime) -> AppearanceState {
    eval_appearance_program(
        &segment.header.appearance,
        segment.header.bounce_count,
        segment.header.trigger_generation,
        dt,
    )
}
