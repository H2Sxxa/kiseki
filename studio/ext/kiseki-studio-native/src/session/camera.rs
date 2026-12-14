//! Orbit camera framing, pan/zoom controls, presets, and `f64` vector math for [`StudioSession`].

use kiseki_core::Vec3;
use kiseki_render::CameraSnapshot;

use super::StudioSession;

impl StudioSession {
    /// Builds the perspective camera snapshot from the studio orbit + pan parameters.
    pub fn camera(&self, aspect: f64) -> CameraSnapshot {
        let cos_p = self.orbit_pitch.cos();
        let target = Vec3::new(
            self.camera_target[0],
            self.camera_target[1],
            self.camera_target[2],
        );
        let eye = Vec3::new(
            target.x + self.orbit_distance * cos_p * self.orbit_yaw.cos(),
            target.y + self.orbit_distance * self.orbit_pitch.sin(),
            target.z + self.orbit_distance * cos_p * self.orbit_yaw.sin(),
        );
        let forward = normalize_vec3(target - eye);
        let world_up = Vec3::new(0.0, 1.0, 0.0);
        let right = normalize_vec3(cross_vec3(forward, world_up));
        let up = cross_vec3(right, forward);
        CameraSnapshot {
            position: eye,
            forward,
            right,
            up,
            near: 0.1,
            far: 240.0,
            fov_y_rad: 52.0_f64.to_radians(),
            aspect: aspect.max(0.1),
        }
    }

    /// Pans the camera look-at target in the camera's local `(right, up)` plane.
    pub fn pan_by(&mut self, dx_px: f64, dy_px: f64) {
        let cam = self.camera(1.5);
        let scale = self.orbit_distance * 0.0022;
        self.camera_target[0] += (-cam.right.x * dx_px + cam.up.x * dy_px) * scale;
        self.camera_target[1] += (-cam.right.y * dx_px + cam.up.y * dy_px) * scale;
        self.camera_target[2] += (-cam.right.z * dx_px + cam.up.z * dy_px) * scale;
        self.auto_orbit = false;
    }

    /// Applies multiplicative zoom to `orbit_distance` (`< 1.0` zooms in, `> 1.0` zooms out).
    pub fn zoom_by(&mut self, factor: f64) {
        if factor.is_finite() && factor > 0.0 {
            self.orbit_distance = (self.orbit_distance * factor).clamp(2.5, 65.0);
        }
    }

    /// Frames the camera target onto the active `.world`'s spell emission origin.
    pub fn focus_emitter(&mut self) {
        let origin = self.emitter_origin();
        self.camera_target = [origin[0], origin[1] + 0.6, origin[2]];
        self.orbit_distance = 15.0;
    }

    /// Applies a named camera preset (`"persp"`, `"top"`, or `"side"`).
    pub fn set_camera_preset(&mut self, preset: &str) {
        let origin = self.emitter_origin();
        self.camera_target = [origin[0], origin[1] + 0.6, origin[2]];
        self.auto_orbit = false;
        match preset {
            "top" => {
                self.orbit_yaw = 0.0;
                self.orbit_pitch = 1.50;
                self.orbit_distance = 18.0;
            }
            "side" => {
                self.orbit_yaw = 0.0;
                self.orbit_pitch = 0.04;
                self.orbit_distance = 16.0;
            }
            _ => {
                self.orbit_yaw = 0.58;
                self.orbit_pitch = 0.42;
                self.orbit_distance = 15.5;
            }
        }
    }
}

fn len_sq(v: Vec3) -> f64 {
    v.x * v.x + v.y * v.y + v.z * v.z
}

fn scale_vec3(v: Vec3, s: f64) -> Vec3 {
    Vec3::new(v.x * s, v.y * s, v.z * s)
}

fn normalize_vec3(v: Vec3) -> Vec3 {
    let len = len_sq(v).sqrt();
    if len > 1e-12 {
        scale_vec3(v, 1.0 / len)
    } else {
        Vec3::new(0.0, 0.0, -1.0)
    }
}

fn cross_vec3(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(
        a.y * b.z - a.z * b.y,
        a.z * b.x - a.x * b.z,
        a.x * b.y - a.y * b.x,
    )
}
