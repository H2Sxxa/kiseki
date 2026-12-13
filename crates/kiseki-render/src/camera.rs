//! `f64` camera snapshot and jitter-free camera-relative `f32` coordinate conversion.

use kiseki_core::Vec3;

/// Read-only `f64` camera snapshot supplied by the host at render extraction time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraSnapshot {
    /// Camera world-space position in `f64`.
    pub position: Vec3,
    /// Unit forward direction vector in world space.
    pub forward: Vec3,
    /// Unit right direction vector in world space.
    pub right: Vec3,
    /// Unit up direction vector in world space.
    pub up: Vec3,
    /// Near clip distance (`> 0.0`).
    pub near: f64,
    /// Far clip distance (`> near`).
    pub far: f64,
    /// Vertical field of view in radians.
    pub fov_y_rad: f64,
    /// Viewport aspect ratio (`width / height`).
    pub aspect: f64,
}

impl CameraSnapshot {
    /// Constructs a canonical camera looking down `-Z` from `position` with `+Y` up and `+X` right.
    pub fn looking_neg_z(position: Vec3, near: f64, far: f64, fov_y_rad: f64, aspect: f64) -> Self {
        Self {
            position,
            forward: Vec3::new(0.0, 0.0, -1.0),
            right: Vec3::new(1.0, 0.0, 0.0),
            up: Vec3::new(0.0, 1.0, 0.0),
            near,
            far,
            fov_y_rad,
            aspect,
        }
    }

    /// Converts an `f64` world-space coordinate into a camera-relative `f32` offset.
    ///
    /// Subtraction is performed in `f64` before casting to `f32` so coordinates far
    /// from the world origin retain full single-precision accuracy near the camera.
    pub fn world_to_camera_relative_f32(&self, world_pos: Vec3) -> [f32; 3] {
        let rel = world_pos - self.position;
        [rel.x as f32, rel.y as f32, rel.z as f32]
    }

    /// Computes Euclidean distance from camera origin to `world_pos` in `f64`.
    pub fn distance_to(&self, world_pos: Vec3) -> f64 {
        let rel = world_pos - self.position;
        (rel.x * rel.x + rel.y * rel.y + rel.z * rel.z).sqrt()
    }
}
