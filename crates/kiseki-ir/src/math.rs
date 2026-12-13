//! World-space `f64` math, time interval, and axis-aligned bounding box contracts.

use core::ops::{Add, Sub};

use crate::error::IrError;

/// World-space 3D vector stored in `f64` precision.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vec3 {
    /// X coordinate in world space.
    pub x: f64,
    /// Y coordinate in world space.
    pub y: f64,
    /// Z coordinate in world space.
    pub z: f64,
}

impl Vec3 {
    /// Zero vector `(0.0, 0.0, 0.0)`.
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    /// Creates a new 3D vector.
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    /// Returns `true` if all components are finite (`!is_nan() && !is_infinite()`).
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    /// Uniform scalar multiplication.
    pub fn scale(self, factor: f64) -> Self {
        Self {
            x: self.x * factor,
            y: self.y * factor,
            z: self.z * factor,
        }
    }

    /// Component-wise minimum of two vectors.
    pub fn min_components(self, rhs: Self) -> Self {
        Self {
            x: self.x.min(rhs.x),
            y: self.y.min(rhs.y),
            z: self.z.min(rhs.z),
        }
    }

    /// Component-wise maximum of two vectors.
    pub fn max_components(self, rhs: Self) -> Self {
        Self {
            x: self.x.max(rhs.x),
            y: self.y.max(rhs.y),
            z: self.z.max(rhs.z),
        }
    }
}

impl Add for Vec3 {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self {
            x: self.x + rhs.x,
            y: self.y + rhs.y,
            z: self.z + rhs.z,
        }
    }
}

impl Sub for Vec3 {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self::Output {
        Self {
            x: self.x - rhs.x,
            y: self.y - rhs.y,
            z: self.z - rhs.z,
        }
    }
}

/// Validated continuous time interval `[start, end]` in `f64` seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeInterval {
    start: f64,
    end: f64,
}

impl TimeInterval {
    /// Constructs a validated time interval requiring finite bounds with `start <= end`.
    pub fn new(start: f64, end: f64) -> Result<Self, IrError> {
        if !start.is_finite() || !end.is_finite() || start > end {
            return Err(IrError::InvalidTimeInterval { start, end });
        }
        Ok(Self { start, end })
    }

    /// Returns the inclusive interval start timestamp.
    pub const fn start(self) -> f64 {
        self.start
    }

    /// Returns the inclusive interval end timestamp.
    pub const fn end(self) -> f64 {
        self.end
    }

    /// Returns the non-negative duration `end - start`.
    pub fn duration(self) -> f64 {
        self.end - self.start
    }
}

/// Deterministic world-space 3D axis-aligned bounding box in `f64`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb3 {
    min: Vec3,
    max: Vec3,
}

impl Aabb3 {
    /// Constructs a validated AABB requiring finite corners with `min <= max` on all axes.
    pub fn new(min: Vec3, max: Vec3) -> Result<Self, IrError> {
        if !min.is_finite() || !max.is_finite() {
            return Err(IrError::InvalidGeometry {
                primitive: "Aabb3",
                reason: "min and max corners must be finite",
            });
        }
        if min.x > max.x || min.y > max.y || min.z > max.z {
            return Err(IrError::InvalidGeometry {
                primitive: "Aabb3",
                reason: "min corner must be <= max corner on every axis",
            });
        }
        Ok(Self { min, max })
    }

    /// Constructs a zero-volume AABB enclosing a single finite point.
    pub fn from_point(point: Vec3) -> Result<Self, IrError> {
        Self::new(point, point)
    }

    /// Returns the minimum corner.
    pub const fn min(self) -> Vec3 {
        self.min
    }

    /// Returns the maximum corner.
    pub const fn max(self) -> Vec3 {
        self.max
    }

    /// Expands the AABB outward on all axes by a finite non-negative `radius`.
    pub fn expand_by_radius(self, radius: f64) -> Result<Self, IrError> {
        if !radius.is_finite() || radius < 0.0 {
            return Err(IrError::InvalidGeometry {
                primitive: "Aabb3",
                reason: "expansion radius must be finite and >= 0",
            });
        }
        let delta = Vec3::new(radius, radius, radius);
        Self::new(self.min - delta, self.max + delta)
    }

    /// Returns the smallest AABB containing both `self` and `other`.
    pub fn union(self, other: Self) -> Self {
        Self {
            min: self.min.min_components(other.min),
            max: self.max.max_components(other.max),
        }
    }

    /// Returns `true` if `self` and `other` overlap or touch on all axes.
    pub fn intersects(self, other: Self) -> bool {
        self.min.x <= other.max.x
            && self.max.x >= other.min.x
            && self.min.y <= other.max.y
            && self.max.y >= other.min.y
            && self.min.z <= other.max.z
            && self.max.z >= other.min.z
    }
}
