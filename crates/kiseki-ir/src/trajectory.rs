//! Closed-form trajectory primitives and deterministic spatiotemporal AABB contracts.

use crate::error::IrError;
use crate::math::{Aabb3, TimeInterval, Vec3};

/// Maximum number of segments permitted in a single short-horizon baked spline chain.
pub const MAX_BAKED_SPLINE_SEGMENTS: usize = 64;

/// Immutable closed-form trajectory primitive evaluated from local segment time `tau` (`f64`).
///
/// Segments never advance via per-tick integration; position and swept AABBs are
/// derived purely from analytical parameters and local time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrajectoryPrimitive {
    /// Stationary point at `origin`.
    Static {
        /// World-space origin position.
        origin: Vec3,
    },
    /// Constant-velocity linear trajectory: `origin + velocity * tau`.
    Linear {
        /// World-space origin at `tau = 0`.
        origin: Vec3,
        /// Constant velocity vector in world units per second.
        velocity: Vec3,
    },
    /// Constant-acceleration parabolic trajectory:
    /// `origin + velocity * tau + 0.5 * acceleration * tau^2`.
    ConstantAcceleration {
        /// World-space origin at `tau = 0`.
        origin: Vec3,
        /// Initial velocity vector at `tau = 0`.
        velocity: Vec3,
        /// Constant acceleration vector in world units per second squared.
        acceleration: Vec3,
    },
    /// Closed-form circular/helical orbital arc in the XZ plane with constant Y climb:
    /// `x(tau) = center.x + radius * cos(initial_angle + angular_velocity * tau)`,
    /// `y(tau) = center.y + axial_velocity * tau`,
    /// `z(tau) = center.z + radius * sin(initial_angle + angular_velocity * tau)`.
    CircularArc {
        /// Center of the orbital axis at `tau = 0`.
        center: Vec3,
        /// Non-negative orbital radius (`>= 0.0`).
        radius: f64,
        /// Initial azimuth angle in radians at `tau = 0`.
        initial_angle: f64,
        /// Constant angular velocity in radians per second.
        angular_velocity: f64,
        /// Constant vertical (Y-axis) velocity in world units per second.
        axial_velocity: f64,
    },
    /// Controlled short-horizon cubic Hermite spline segment over `[0, duration]`.
    ///
    /// Parameterized by `u = tau / duration` with exact endpoint positions `(p0, p1)`
    /// and endpoint velocities `(v0, v1)`.
    CubicHermite {
        /// Start position at `tau = 0`.
        p0: Vec3,
        /// Start velocity (`dp/dt`) at `tau = 0`.
        v0: Vec3,
        /// End position at `tau = duration`.
        p1: Vec3,
        /// End velocity (`dp/dt`) at `tau = duration`.
        v1: Vec3,
        /// Strictly positive segment duration in seconds (`> 0.0`).
        duration: f64,
    },
}

impl TrajectoryPrimitive {
    /// Constructs a validated stationary trajectory.
    pub fn static_at(origin: Vec3) -> Result<Self, IrError> {
        if !origin.is_finite() {
            return Err(IrError::InvalidTrajectory {
                primitive: "Static",
                reason: "origin must be finite",
            });
        }
        Ok(Self::Static { origin })
    }

    /// Constructs a validated constant-velocity linear trajectory.
    pub fn linear(origin: Vec3, velocity: Vec3) -> Result<Self, IrError> {
        if !origin.is_finite() || !velocity.is_finite() {
            return Err(IrError::InvalidTrajectory {
                primitive: "Linear",
                reason: "origin and velocity must be finite",
            });
        }
        Ok(Self::Linear { origin, velocity })
    }

    /// Constructs a validated constant-acceleration trajectory.
    pub fn constant_acceleration(
        origin: Vec3,
        velocity: Vec3,
        acceleration: Vec3,
    ) -> Result<Self, IrError> {
        if !origin.is_finite() || !velocity.is_finite() || !acceleration.is_finite() {
            return Err(IrError::InvalidTrajectory {
                primitive: "ConstantAcceleration",
                reason: "origin, velocity, and acceleration must be finite",
            });
        }
        Ok(Self::ConstantAcceleration {
            origin,
            velocity,
            acceleration,
        })
    }

    /// Constructs a validated circular/helical orbital arc trajectory.
    pub fn circular_arc(
        center: Vec3,
        radius: f64,
        initial_angle: f64,
        angular_velocity: f64,
        axial_velocity: f64,
    ) -> Result<Self, IrError> {
        if !center.is_finite()
            || !radius.is_finite()
            || radius < 0.0
            || !initial_angle.is_finite()
            || !angular_velocity.is_finite()
            || !axial_velocity.is_finite()
        {
            return Err(IrError::InvalidTrajectory {
                primitive: "CircularArc",
                reason: "center/angles/velocities must be finite and radius must be >= 0",
            });
        }
        Ok(Self::CircularArc {
            center,
            radius,
            initial_angle,
            angular_velocity,
            axial_velocity,
        })
    }

    /// Constructs a validated short-horizon cubic Hermite spline segment.
    pub fn cubic_hermite(
        p0: Vec3,
        v0: Vec3,
        p1: Vec3,
        v1: Vec3,
        duration: f64,
    ) -> Result<Self, IrError> {
        if !p0.is_finite()
            || !v0.is_finite()
            || !p1.is_finite()
            || !v1.is_finite()
            || !duration.is_finite()
            || duration <= 0.0
        {
            return Err(IrError::InvalidTrajectory {
                primitive: "CubicHermite",
                reason: "control vectors must be finite and duration must be finite and > 0",
            });
        }
        Ok(Self::CubicHermite {
            p0,
            v0,
            p1,
            v1,
            duration,
        })
    }

    /// Evaluates the closed-form world-space position at local time `tau`.
    pub fn eval(&self, tau: f64) -> Result<Vec3, IrError> {
        if !tau.is_finite() {
            return Err(IrError::InvalidTrajectory {
                primitive: "TrajectoryPrimitive",
                reason: "local evaluation time tau must be finite",
            });
        }
        let pos = match *self {
            Self::Static { origin } => origin,
            Self::Linear { origin, velocity } => origin + velocity.scale(tau),
            Self::ConstantAcceleration {
                origin,
                velocity,
                acceleration,
            } => origin + velocity.scale(tau) + acceleration.scale(0.5 * tau * tau),
            Self::CircularArc {
                center,
                radius,
                initial_angle,
                angular_velocity,
                axial_velocity,
            } => {
                let theta = initial_angle + angular_velocity * tau;
                let (sin_t, cos_t) = theta.sin_cos();
                Vec3::new(
                    center.x + radius * cos_t,
                    center.y + axial_velocity * tau,
                    center.z + radius * sin_t,
                )
            }
            Self::CubicHermite {
                p0,
                v0,
                p1,
                v1,
                duration,
            } => {
                let u = tau / duration;
                let u2 = u * u;
                let u3 = u2 * u;
                let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
                let h10 = u3 - 2.0 * u2 + u;
                let h01 = -2.0 * u3 + 3.0 * u2;
                let h11 = u3 - u2;
                p0.scale(h00)
                    + v0.scale(h10 * duration)
                    + p1.scale(h01)
                    + v1.scale(h11 * duration)
            }
        };
        if !pos.is_finite() {
            return Err(IrError::InvalidTrajectory {
                primitive: "TrajectoryPrimitive",
                reason: "evaluated position overflowed f64 range",
            });
        }
        Ok(pos)
    }

    /// Computes the exact deterministic spatiotemporal AABB of the trajectory centerline
    /// over the local time window `window`.
    pub fn spatiotemporal_aabb(&self, window: TimeInterval) -> Result<Aabb3, IrError> {
        match *self {
            Self::Static { origin } => Aabb3::from_point(origin),
            Self::Linear { .. } => {
                let p_start = self.eval(window.start())?;
                let p_end = self.eval(window.end())?;
                Aabb3::new(p_start.min_components(p_end), p_start.max_components(p_end))
            }
            Self::ConstantAcceleration {
                origin,
                velocity,
                acceleration,
            } => {
                let (min_x, max_x) =
                    quadratic_axis_bounds(origin.x, velocity.x, acceleration.x, window);
                let (min_y, max_y) =
                    quadratic_axis_bounds(origin.y, velocity.y, acceleration.y, window);
                let (min_z, max_z) =
                    quadratic_axis_bounds(origin.z, velocity.z, acceleration.z, window);
                Aabb3::new(
                    Vec3::new(min_x, min_y, min_z),
                    Vec3::new(max_x, max_y, max_z),
                )
            }
            Self::CircularArc {
                center,
                radius,
                initial_angle,
                angular_velocity,
                axial_velocity,
            } => {
                let theta0 = initial_angle + angular_velocity * window.start();
                let theta1 = initial_angle + angular_velocity * window.end();
                let (cos_min, cos_max) = cos_interval_bounds(theta0, theta1);
                let (sin_min, sin_max) = sin_interval_bounds(theta0, theta1);
                let y0 = center.y + axial_velocity * window.start();
                let y1 = center.y + axial_velocity * window.end();
                Aabb3::new(
                    Vec3::new(
                        center.x + radius * cos_min,
                        y0.min(y1),
                        center.z + radius * sin_min,
                    ),
                    Vec3::new(
                        center.x + radius * cos_max,
                        y0.max(y1),
                        center.z + radius * sin_max,
                    ),
                )
            }
            Self::CubicHermite {
                p0,
                v0,
                p1,
                v1,
                duration,
            } => {
                let u_start = window.start() / duration;
                let u_end = window.end() / duration;
                let (min_x, max_x) =
                    hermite_axis_bounds(p0.x, v0.x * duration, p1.x, v1.x * duration, u_start, u_end);
                let (min_y, max_y) =
                    hermite_axis_bounds(p0.y, v0.y * duration, p1.y, v1.y * duration, u_start, u_end);
                let (min_z, max_z) =
                    hermite_axis_bounds(p0.z, v0.z * duration, p1.z, v1.z * duration, u_start, u_end);
                Aabb3::new(
                    Vec3::new(min_x, min_y, min_z),
                    Vec3::new(max_x, max_y, max_z),
                )
            }
        }
    }

    /// Computes the deterministic swept AABB over `window` expanded by `bounding_radius`.
    pub fn swept_aabb(&self, window: TimeInterval, bounding_radius: f64) -> Result<Aabb3, IrError> {
        self.spatiotemporal_aabb(window)?
            .expand_by_radius(bounding_radius)
    }
}

/// Exact min/max of `p0 + v * t + 0.5 * a * t^2` over `window = [t0, t1]`.
fn quadratic_axis_bounds(p0: f64, v: f64, a: f64, window: TimeInterval) -> (f64, f64) {
    let eval_axis = |t: f64| p0 + v * t + 0.5 * a * t * t;
    let v_start = eval_axis(window.start());
    let v_end = eval_axis(window.end());
    let mut min_val = v_start.min(v_end);
    let mut max_val = v_start.max(v_end);

    if a != 0.0 {
        let t_vertex = -v / a;
        if t_vertex > window.start() && t_vertex < window.end() {
            let v_vertex = eval_axis(t_vertex);
            min_val = min_val.min(v_vertex);
            max_val = max_val.max(v_vertex);
        }
    }

    (min_val, max_val)
}

/// Exact min/max of `cos(theta)` over the closed interval between `theta0` and `theta1`.
fn cos_interval_bounds(theta0: f64, theta1: f64) -> (f64, f64) {
    let a = theta0.min(theta1);
    let b = theta0.max(theta1);
    if b - a >= core::f64::consts::TAU {
        return (-1.0, 1.0);
    }
    let mut min_v = a.cos().min(b.cos());
    let mut max_v = a.cos().max(b.cos());
    let k_start = (a / core::f64::consts::PI).ceil() as i64;
    let k_end = (b / core::f64::consts::PI).floor() as i64;
    for k in k_start..=k_end {
        let extreme = if k.rem_euclid(2) == 0 { 1.0 } else { -1.0 };
        min_v = min_v.min(extreme);
        max_v = max_v.max(extreme);
    }
    (min_v, max_v)
}

/// Exact min/max of `sin(theta)` over the closed interval between `theta0` and `theta1`.
fn sin_interval_bounds(theta0: f64, theta1: f64) -> (f64, f64) {
    cos_interval_bounds(
        theta0 - core::f64::consts::FRAC_PI_2,
        theta1 - core::f64::consts::FRAC_PI_2,
    )
}

/// Exact min/max of a scalar cubic Hermite polynomial over normalized `u in [u0, u1]`.
fn hermite_axis_bounds(p0: f64, m0: f64, p1: f64, m1: f64, u0: f64, u1: f64) -> (f64, f64) {
    let a = 2.0 * p0 - 2.0 * p1 + m0 + m1;
    let b = -3.0 * p0 + 3.0 * p1 - 2.0 * m0 - m1;
    let c = m0;
    let d = p0;

    let eval = |u: f64| ((a * u + b) * u + c) * u + d;
    let v0 = eval(u0);
    let v1 = eval(u1);
    let mut min_v = v0.min(v1);
    let mut max_v = v0.max(v1);

    // Derivative f'(u) = 3a u^2 + 2b u + c = 0.
    let qa = 3.0 * a;
    let qb = 2.0 * b;
    let qc = c;
    if qa.abs() > 1e-14 {
        let disc = qb * qb - 4.0 * qa * qc;
        if disc >= 0.0 {
            let sqrt_disc = disc.sqrt();
            for root in [(-qb - sqrt_disc) / (2.0 * qa), (-qb + sqrt_disc) / (2.0 * qa)] {
                if root > u0 && root < u1 {
                    let val = eval(root);
                    min_v = min_v.min(val);
                    max_v = max_v.max(val);
                }
            }
        }
    } else if qb.abs() > 1e-14 {
        let root = -qc / qb;
        if root > u0 && root < u1 {
            let val = eval(root);
            min_v = min_v.min(val);
            max_v = max_v.max(val);
        }
    }

    (min_v, max_v)
}

/// Bakes a controlled short-horizon sequence of `waypoints` over `total_duration` into a
/// $C^1$-continuous chain of [`TrajectoryPrimitive::CubicHermite`] segments using
/// Catmull-Rom finite-difference tangents.
///
/// Rejects chains exceeding `max_segments.min(MAX_BAKED_SPLINE_SEGMENTS)` to prevent
/// unbounded spline explosion at compile time.
pub fn bake_hermite_chain(
    waypoints: &[Vec3],
    total_duration: f64,
    max_segments: usize,
) -> Result<Vec<TrajectoryPrimitive>, IrError> {
    if waypoints.len() < 2 {
        return Err(IrError::InvalidTrajectory {
            primitive: "CubicHermite",
            reason: "spline baking requires at least 2 waypoints",
        });
    }
    if !total_duration.is_finite() || total_duration <= 0.0 {
        return Err(IrError::InvalidTrajectory {
            primitive: "CubicHermite",
            reason: "spline total_duration must be finite and > 0",
        });
    }
    let seg_count = waypoints.len() - 1;
    let budget = max_segments.min(MAX_BAKED_SPLINE_SEGMENTS);
    if seg_count > budget {
        return Err(IrError::InvalidTrajectory {
            primitive: "CubicHermite",
            reason: "spline segment count exceeds short-horizon baking budget",
        });
    }
    for &pt in waypoints {
        if !pt.is_finite() {
            return Err(IrError::InvalidTrajectory {
                primitive: "CubicHermite",
                reason: "all spline waypoints must be finite",
            });
        }
    }

    let seg_dt = total_duration / (seg_count as f64);
    let mut tangents = Vec::with_capacity(waypoints.len());
    for i in 0..waypoints.len() {
        let tangent = if i == 0 {
            (waypoints[1] - waypoints[0]).scale(1.0 / seg_dt)
        } else if i + 1 == waypoints.len() {
            (waypoints[i] - waypoints[i - 1]).scale(1.0 / seg_dt)
        } else {
            (waypoints[i + 1] - waypoints[i - 1]).scale(0.5 / seg_dt)
        };
        tangents.push(tangent);
    }

    let mut segments = Vec::with_capacity(seg_count);
    for i in 0..seg_count {
        segments.push(TrajectoryPrimitive::cubic_hermite(
            waypoints[i],
            tangents[i],
            waypoints[i + 1],
            tangents[i + 1],
            seg_dt,
        )?);
    }
    Ok(segments)
}
