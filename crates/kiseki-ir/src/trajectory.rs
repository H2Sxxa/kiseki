//! Closed-form trajectory primitives and deterministic spatiotemporal AABB contracts.

use crate::error::IrError;
use crate::math::{Aabb3, TimeInterval, Vec3};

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
