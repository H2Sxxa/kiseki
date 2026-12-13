//! View-frustum sphere culling and distance-based LOD classification.

use kiseki_core::Vec3;

use crate::camera::CameraSnapshot;

/// Distance-classified Level of Detail tier assigned after frustum culling.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum LodTier {
    /// Closest, highest-detail visual representation.
    High = 0,
    /// Mid-range simplified representation.
    Medium = 1,
    /// Far-distance billboard/point representation.
    Low = 2,
}

/// Distance thresholds (in world units) separating [`LodTier`] bands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodThresholds {
    /// Maximum camera distance for [`LodTier::High`].
    pub high_max_dist: f64,
    /// Maximum camera distance for [`LodTier::Medium`].
    pub medium_max_dist: f64,
    /// Maximum camera distance for [`LodTier::Low`]; beyond this, instances are culled.
    pub low_max_dist: f64,
}

impl LodThresholds {
    /// Classifies a camera-to-unit distance into a visible [`LodTier`], or `None` if beyond `low_max_dist`.
    #[inline]
    pub fn classify(&self, distance: f64) -> Option<LodTier> {
        if distance <= self.high_max_dist {
            Some(LodTier::High)
        } else if distance <= self.medium_max_dist {
            Some(LodTier::Medium)
        } else if distance <= self.low_max_dist {
            Some(LodTier::Low)
        } else {
            None
        }
    }

    /// Classifies a squared camera-to-unit distance without calling `sqrt()`.
    #[inline]
    pub fn classify_dist_sq(&self, dist_sq: f64) -> Option<LodTier> {
        let high_sq = self.high_max_dist * self.high_max_dist;
        if dist_sq <= high_sq {
            return Some(LodTier::High);
        }
        let med_sq = self.medium_max_dist * self.medium_max_dist;
        if dist_sq <= med_sq {
            return Some(LodTier::Medium);
        }
        let low_sq = self.low_max_dist * self.low_max_dist;
        if dist_sq <= low_sq {
            Some(LodTier::Low)
        } else {
            None
        }
    }
}

/// Half-space plane `dot(normal, p) + d >= 0` pointing into the visible view frustum.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Plane {
    normal: Vec3,
    d: f64,
}

impl Plane {
    #[inline]
    fn from_point_normal(point: Vec3, normal: Vec3) -> Self {
        Self {
            normal,
            d: -dot(normal, point),
        }
    }

    #[inline]
    fn signed_distance(&self, p: Vec3) -> f64 {
        self.normal.x * p.x + self.normal.y * p.y + self.normal.z * p.z + self.d
    }
}

/// Six-plane view frustum derived in `f64` from a [`CameraSnapshot`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewFrustum {
    planes: [Plane; 6],
}

impl ViewFrustum {
    /// Derives the 6 inward-facing frustum planes from `camera`.
    pub fn from_camera(camera: &CameraSnapshot) -> Self {
        let half_v = (camera.fov_y_rad * 0.5).tan();
        let half_h = half_v * camera.aspect;

        let near_center = camera.position + camera.forward.scale(camera.near);
        let far_center = camera.position + camera.forward.scale(camera.far);

        let near_plane = Plane::from_point_normal(near_center, normalize(camera.forward));
        let far_plane = Plane::from_point_normal(far_center, normalize(camera.forward.scale(-1.0)));

        // Inward normals for left, right, top, bottom planes passing through camera.position.
        let left_normal = normalize(camera.forward.scale(half_h) + camera.right);
        let right_normal = normalize(camera.forward.scale(half_h) - camera.right);
        let bottom_normal = normalize(camera.forward.scale(half_v) + camera.up);
        let top_normal = normalize(camera.forward.scale(half_v) - camera.up);

        Self {
            planes: [
                near_plane,
                far_plane,
                Plane::from_point_normal(camera.position, left_normal),
                Plane::from_point_normal(camera.position, right_normal),
                Plane::from_point_normal(camera.position, bottom_normal),
                Plane::from_point_normal(camera.position, top_normal),
            ],
        }
    }

    /// Returns `true` if a bounding sphere `(center, radius)` intersects or lies inside the frustum.
    #[inline]
    pub fn intersects_sphere(&self, center: Vec3, radius: f64) -> bool {
        let neg_r = -radius;
        self.planes[0].signed_distance(center) >= neg_r
            && self.planes[1].signed_distance(center) >= neg_r
            && self.planes[2].signed_distance(center) >= neg_r
            && self.planes[3].signed_distance(center) >= neg_r
            && self.planes[4].signed_distance(center) >= neg_r
            && self.planes[5].signed_distance(center) >= neg_r
    }
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a.x * b.x + a.y * b.y + a.z * b.z
}

fn normalize(v: Vec3) -> Vec3 {
    let len = dot(v, v).sqrt();
    if len > 1e-12 && len.is_finite() {
        v.scale(1.0 / len)
    } else {
        Vec3::new(0.0, 0.0, -1.0)
    }
}
