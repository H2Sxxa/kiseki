//! Read-only `EnvironmentField`, epoch-versioned `EnvironmentSnapshot`, `RegionVersion`,
//! and `DirtyRegionIndex` for localized `t_wall` invalidation.

use std::collections::{HashMap, HashSet};

use kiseki_ir::{Aabb3, LipschitzBound, Vec3};

/// Discrete chunk/section coordinate used for localized region versioning.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct RegionCoord {
    /// Region X index.
    pub x: i32,
    /// Region Y index.
    pub y: i32,
    /// Region Z index.
    pub z: i32,
}

impl RegionCoord {
    /// Computes the region coordinate containing integer voxel `(vx, vy, vz)`.
    pub const fn from_voxel(vx: i32, vy: i32, vz: i32, region_size: i32) -> Self {
        Self {
            x: vx.div_euclid(region_size),
            y: vy.div_euclid(region_size),
            z: vz.div_euclid(region_size),
        }
    }

    /// Returns the world-space AABB covered by this region.
    pub fn world_aabb(self, region_size: i32) -> Aabb3 {
        let s = f64::from(region_size);
        let min = Vec3::new(f64::from(self.x) * s, f64::from(self.y) * s, f64::from(self.z) * s);
        let max = Vec3::new(min.x + s, min.y + s, min.z + s);
        // Region bounds are always finite with min < max when region_size > 0.
        Aabb3::new(min, max).unwrap_or_else(|_| {
            // Fallback unreachable for positive i32 region_size; preserves panic-free guarantee.
            Aabb3::from_point(Vec3::ZERO).unwrap_or_else(|_| unreachable!())
        })
    }
}

/// Per-region monotonic version incremented only when that region changes.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct RegionVersion(pub u64);

/// Single voxel edit within a batched host environment delta.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VoxelDelta {
    /// Integer voxel X coordinate.
    pub x: i32,
    /// Integer voxel Y coordinate.
    pub y: i32,
    /// Integer voxel Z coordinate.
    pub z: i32,
    /// New solidity state (`true` = solid wall, `false` = empty air).
    pub solid: bool,
}

/// Record of a region dirtied at a specific `world_epoch`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DirtyRegionRecord {
    /// Affected region coordinate.
    pub region: RegionCoord,
    /// World-space bounding box of the affected region.
    pub aabb: Aabb3,
    /// `world_epoch` at which this region was last dirtied.
    pub epoch: u64,
    /// Updated `RegionVersion` of the region.
    pub version: RegionVersion,
}

/// Spatial index of regions changed across epochs, preventing global epoch bumps from
/// invalidating unaffected projectile caches (Corollary 1.4).
#[derive(Clone, Debug)]
pub struct DirtyRegionIndex {
    records: HashMap<RegionCoord, DirtyRegionRecord>,
    churn_counts: HashMap<RegionCoord, u32>,
    dirty_rate_budget: u32,
}

impl DirtyRegionIndex {
    /// Creates an empty dirty-region index with a per-region dirty-rate budget.
    ///
    /// Regions whose churn count exceeds `dirty_rate_budget` switch to on-demand
    /// evaluation until stabilized.
    pub fn new(dirty_rate_budget: u32) -> Self {
        Self {
            records: HashMap::new(),
            churn_counts: HashMap::new(),
            dirty_rate_budget: dirty_rate_budget.max(1),
        }
    }

    /// Marks `region` as dirty at `epoch` with `version` and world-space `aabb`.
    pub fn mark_dirty(&mut self, region: RegionCoord, aabb: Aabb3, epoch: u64, version: RegionVersion) {
        self.records.insert(
            region,
            DirtyRegionRecord {
                region,
                aabb,
                epoch,
                version,
            },
        );
        let count = self.churn_counts.entry(region).or_insert(0);
        *count = count.saturating_add(1);
    }

    /// Returns `true` if any region dirtied strictly after `since_epoch` intersects `aabb`.
    pub fn intersects_since(&self, aabb: Aabb3, since_epoch: u64) -> bool {
        self.records
            .values()
            .any(|rec| rec.epoch > since_epoch && rec.aabb.intersects(aabb))
    }

    /// Returns `true` if any region intersecting `aabb` currently exceeds the dirty-rate budget,
    /// requiring on-demand fallback instead of `t_wall` prebaking.
    pub fn exceeds_budget_for_aabb(&self, aabb: Aabb3) -> bool {
        self.records.values().any(|rec| {
            rec.aabb.intersects(aabb)
                && self
                    .churn_counts
                    .get(&rec.region)
                    .copied()
                    .unwrap_or(0)
                    > self.dirty_rate_budget
        })
    }

    /// Prunes dirty records older than or equal to `min_live_epoch` once no cache depends on them.
    pub fn prune_older_than(&mut self, min_live_epoch: u64) {
        self.records.retain(|_, rec| rec.epoch > min_live_epoch);
    }

    /// Resets churn counters once dynamic regions stabilize so prebaking may resume.
    pub fn reset_churn_counts(&mut self) {
        self.churn_counts.clear();
    }

    /// Returns the number of tracked dirty regions.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Returns `true` if no dirty regions are currently retained.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

/// Read-only environment contract queried by `kiseki-core` via static monomorphization.
///
/// Implementations must be backed by Rust-owned snapshot memory—never per-query FFI callbacks.
pub trait EnvironmentField {
    /// Returns the current global monotonic environment epoch.
    fn world_epoch(&self) -> u64;

    /// Returns the localized version of `region`.
    fn region_version(&self, region: RegionCoord) -> RegionVersion;

    /// Returns the dirty-region index tracking edits across epochs.
    fn dirty_regions(&self) -> &DirtyRegionIndex;

    /// Returns `true` if the unit voxel `[vx, vx+1] x [vy, vy+1] x [vz, vz+1]` is solid.
    fn is_solid_voxel(&self, vx: i32, vy: i32, vz: i32) -> bool;

    /// Evaluates the conservative signed distance from `point` to the nearest solid terrain.
    fn signed_distance(&self, point: Vec3) -> f64;

    /// Returns the proven upper Lipschitz bound of [`Self::signed_distance`].
    fn lipschitz_bound(&self) -> LipschitzBound;
}

/// Rust-owned read-only voxel terrain snapshot with batched epoch updates and localized versioning.
#[derive(Clone, Debug)]
pub struct VoxelEnvironmentSnapshot {
    solid_voxels: HashSet<(i32, i32, i32)>,
    region_size: i32,
    world_epoch: u64,
    region_versions: HashMap<RegionCoord, RegionVersion>,
    dirty_index: DirtyRegionIndex,
    lipschitz: LipschitzBound,
}

impl VoxelEnvironmentSnapshot {
    /// Creates an empty voxel environment snapshot with chunk size `region_size` (clamped `>= 1`)
    /// and a per-region dirty-rate budget.
    pub fn new(region_size: i32, dirty_rate_budget: u32) -> Self {
        let clamped_size = region_size.max(1);
        // Exact Euclidean distance to axis-aligned solid voxel boxes has proven L = 1.0.
        let lipschitz = LipschitzBound::new(1.0).unwrap_or_else(|_| unreachable!());
        Self {
            solid_voxels: HashSet::new(),
            region_size: clamped_size,
            world_epoch: 0,
            region_versions: HashMap::new(),
            dirty_index: DirtyRegionIndex::new(dirty_rate_budget),
            lipschitz,
        }
    }

    /// Applies a batch of voxel edits atomically, incrementing `world_epoch` **once**
    /// for the entire batch and updating only the affected [`RegionVersion`] entries.
    ///
    /// Returns the resulting `world_epoch`. If `deltas` is empty or produces no state change,
    /// `world_epoch` is not incremented.
    pub fn apply_delta_batch(&mut self, deltas: &[VoxelDelta]) -> u64 {
        let mut affected_regions: HashSet<RegionCoord> = HashSet::new();

        for &delta in deltas {
            let key = (delta.x, delta.y, delta.z);
            let changed = if delta.solid {
                self.solid_voxels.insert(key)
            } else {
                self.solid_voxels.remove(&key)
            };
            if changed {
                let region = RegionCoord::from_voxel(delta.x, delta.y, delta.z, self.region_size);
                affected_regions.insert(region);
            }
        }

        if affected_regions.is_empty() {
            return self.world_epoch;
        }

        self.world_epoch = self.world_epoch.saturating_add(1);
        let epoch = self.world_epoch;

        for region in affected_regions {
            let entry = self
                .region_versions
                .entry(region)
                .or_insert(RegionVersion(0));
            entry.0 = entry.0.saturating_add(1);
            let aabb = region.world_aabb(self.region_size);
            self.dirty_index.mark_dirty(region, aabb, epoch, *entry);
        }

        self.world_epoch
    }

    /// Returns mutable access to the dirty-region index for epoch pruning or churn reset.
    pub fn dirty_regions_mut(&mut self) -> &mut DirtyRegionIndex {
        &mut self.dirty_index
    }

    /// Returns the number of solid voxels stored in this snapshot.
    pub fn solid_count(&self) -> usize {
        self.solid_voxels.len()
    }
}

impl EnvironmentField for VoxelEnvironmentSnapshot {
    fn world_epoch(&self) -> u64 {
        self.world_epoch
    }

    fn region_version(&self, region: RegionCoord) -> RegionVersion {
        self.region_versions
            .get(&region)
            .copied()
            .unwrap_or(RegionVersion(0))
    }

    fn dirty_regions(&self) -> &DirtyRegionIndex {
        &self.dirty_index
    }

    fn is_solid_voxel(&self, vx: i32, vy: i32, vz: i32) -> bool {
        self.solid_voxels.contains(&(vx, vy, vz))
    }

    fn signed_distance(&self, point: Vec3) -> f64 {
        if self.solid_voxels.is_empty() {
            return f64::INFINITY;
        }
        let mut best_dist = f64::INFINITY;
        for &(vx, vy, vz) in &self.solid_voxels {
            let d = signed_distance_to_unit_voxel(point, vx, vy, vz);
            if d < best_dist {
                best_dist = d;
            }
        }
        best_dist
    }

    fn lipschitz_bound(&self) -> LipschitzBound {
        self.lipschitz
    }
}

/// Exact signed Euclidean distance from `point` to unit voxel `[vx, vx+1] x [vy, vy+1] x [vz, vz+1]`.
fn signed_distance_to_unit_voxel(point: Vec3, vx: i32, vy: i32, vz: i32) -> f64 {
    let cx = f64::from(vx) + 0.5;
    let cy = f64::from(vy) + 0.5;
    let cz = f64::from(vz) + 0.5;
    let qx = (point.x - cx).abs() - 0.5;
    let qy = (point.y - cy).abs() - 0.5;
    let qz = (point.z - cz).abs() - 0.5;

    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    let oz = qz.max(0.0);
    let outside = (ox * ox + oy * oy + oz * oz).sqrt();
    let inside = qx.max(qy).max(qz).min(0.0);
    outside + inside
}
