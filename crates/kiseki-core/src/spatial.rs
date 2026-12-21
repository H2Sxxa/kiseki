//! Sliding-window hierarchical multi-scale spatial hash with deterministic
//! window-preserving `O(k)` per-cell eviction (Axiom III).

use std::collections::{HashMap, HashSet};

use kiseki_ir::{Aabb3, TimeInterval};

use crate::error::CoreError;
use crate::math::SimTime;
use crate::simulation::SimulationWorld;
use crate::storage::{SegmentId, UnitId};

/// Discrete 3D grid cell key within a single spatial scale tier.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CellCoord {
    /// Cell X index.
    pub x: i32,
    /// Cell Y index.
    pub y: i32,
    /// Cell Z index.
    pub z: i32,
}

/// Preserved window and cell range for deterministic eviction without per-cell back-pointers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpatialIndexEntry {
    /// Indexed unit handle.
    pub unit: UnitId,
    /// Segment active when indexed.
    pub segment: SegmentId,
    /// Scale tier index (`0` = finest).
    pub tier: usize,
    /// Original preserved lookahead window `(indexed_t_start, indexed_t_end)`.
    pub indexed_window: TimeInterval,
    /// Inclusive minimum cell coordinate covered by the indexed AABB.
    pub cell_min: CellCoord,
    /// Inclusive maximum cell coordinate covered by the indexed AABB.
    pub cell_max: CellCoord,
}

#[derive(Clone, Debug)]
struct ScaleTier {
    cell_size: f64,
    cells: HashMap<CellCoord, Vec<UnitId>>,
}

impl ScaleTier {
    fn new(cell_size: f64) -> Self {
        Self {
            cell_size,
            cells: HashMap::new(),
        }
    }

    fn cell_range(&self, aabb: Aabb3) -> (CellCoord, CellCoord) {
        let min = aabb.min();
        let max = aabb.max();
        let inv = 1.0 / self.cell_size;
        (
            CellCoord {
                x: (min.x * inv).floor() as i32,
                y: (min.y * inv).floor() as i32,
                z: (min.z * inv).floor() as i32,
            },
            CellCoord {
                x: (max.x * inv).floor() as i32,
                y: (max.y * inv).floor() as i32,
                z: (max.z * inv).floor() as i32,
            },
        )
    }
}

/// Reusable scratch buffer enabling zero-allocation broad-phase AABB queries
/// via generation-stamped unit deduplication.
#[derive(Clone, Debug, Default)]
pub struct SpatialQueryScratch {
    seen_epoch: Vec<u32>,
    current_epoch: u32,
}

impl SpatialQueryScratch {
    /// Creates an empty reusable query scratch buffer.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a scratch buffer pre-sized for `unit_capacity` units to avoid
    /// dynamic resizing during hot broad-phase loops.
    pub fn with_unit_capacity(unit_capacity: usize) -> Self {
        Self {
            seen_epoch: vec![0; unit_capacity],
            current_epoch: 0,
        }
    }

    fn next_epoch(&mut self) -> u32 {
        let next = self.current_epoch.wrapping_add(1);
        if next == 0 {
            self.seen_epoch.fill(0);
            self.current_epoch = 1;
        } else {
            self.current_epoch = next;
        }
        self.current_epoch
    }

    #[inline]
    fn mark_seen(&mut self, unit: UnitId, epoch: u32) -> bool {
        let idx = unit.0 as usize;
        if idx >= self.seen_epoch.len() {
            self.seen_epoch.resize(idx + 1, 0);
        }
        if self.seen_epoch[idx] == epoch {
            return false;
        }
        self.seen_epoch[idx] = epoch;
        true
    }
}

/// Sliding-window hierarchical multi-scale spatial hash.
///
/// - Broad-phase queries scale with local cell density rather than global unit count.
/// - Large AABBs are placed into coarser tiers so they never pollute fine-grid cells.
/// - Eviction replays the preserved `CellRange` and uses `swap_remove` (`O(k)` per touched cell).
#[derive(Clone, Debug)]
pub struct SlidingSpatialHash {
    tiers: Vec<ScaleTier>,
    entries: Vec<Option<SpatialIndexEntry>>,
    active_count: usize,
    max_cells_per_axis_before_promote: f64,
}

impl SlidingSpatialHash {
    /// Creates a hierarchical spatial hash with ascending tier cell sizes (e.g. `[2.0, 8.0, 32.0]`).
    pub fn new(cell_sizes: &[f64]) -> Result<Self, CoreError> {
        if cell_sizes.is_empty() {
            return Err(CoreError::InvalidCollisionConfig {
                param: "cell_sizes",
                reason: "at least one spatial scale tier is required",
            });
        }
        let mut prev = 0.0;
        let mut tiers = Vec::with_capacity(cell_sizes.len());
        for &size in cell_sizes {
            if !size.is_finite() || size <= prev {
                return Err(CoreError::InvalidCollisionConfig {
                    param: "cell_sizes",
                    reason: "tier cell sizes must be finite, positive, and strictly ascending",
                });
            }
            prev = size;
            tiers.push(ScaleTier::new(size));
        }

        Ok(Self {
            tiers,
            entries: Vec::new(),
            active_count: 0,
            max_cells_per_axis_before_promote: 2.0,
        })
    }

    /// Selects the finest tier whose cell size prevents `aabb` from polluting fine cells.
    pub fn select_tier(&self, aabb: Aabb3) -> usize {
        let extent_x = aabb.max().x - aabb.min().x;
        let extent_y = aabb.max().y - aabb.min().y;
        let extent_z = aabb.max().z - aabb.min().z;
        let max_extent = extent_x.max(extent_y).max(extent_z);

        for (idx, tier) in self.tiers.iter().enumerate() {
            if max_extent <= tier.cell_size * self.max_cells_per_axis_before_promote {
                return idx;
            }
        }
        self.tiers.len() - 1
    }

    /// Inserts or re-indexes `unit` over its swept `aabb` and preserved `window`.
    pub fn upsert(
        &mut self,
        unit: UnitId,
        segment: SegmentId,
        aabb: Aabb3,
        window: TimeInterval,
    ) -> SpatialIndexEntry {
        let idx = unit.0 as usize;
        if idx < self.entries.len() && self.entries[idx].is_some() {
            self.evict(unit);
        }

        let tier_idx = self.select_tier(aabb);
        let (cell_min, cell_max) = self.tiers[tier_idx].cell_range(aabb);
        let tier = &mut self.tiers[tier_idx];

        for cx in cell_min.x..=cell_max.x {
            for cy in cell_min.y..=cell_max.y {
                for cz in cell_min.z..=cell_max.z {
                    let coord = CellCoord {
                        x: cx,
                        y: cy,
                        z: cz,
                    };
                    tier.cells.entry(coord).or_default().push(unit);
                }
            }
        }

        let entry = SpatialIndexEntry {
            unit,
            segment,
            tier: tier_idx,
            indexed_window: window,
            cell_min,
            cell_max,
        };
        if idx >= self.entries.len() {
            self.entries.resize(idx + 1, None);
        }
        self.entries[idx] = Some(entry);
        self.active_count += 1;
        entry
    }

    /// Deterministically evicts `unit` by replaying its preserved cell range with `swap_remove`
    /// (`O(k)` per touched cell, where `k` is local cell density).
    pub fn evict(&mut self, unit: UnitId) -> bool {
        let idx = unit.0 as usize;
        let Some(entry) = self.entries.get_mut(idx).and_then(Option::take) else {
            return false;
        };
        self.active_count = self.active_count.saturating_sub(1);
        let tier = &mut self.tiers[entry.tier];
        for cx in entry.cell_min.x..=entry.cell_max.x {
            for cy in entry.cell_min.y..=entry.cell_max.y {
                for cz in entry.cell_min.z..=entry.cell_max.z {
                    let coord = CellCoord {
                        x: cx,
                        y: cy,
                        z: cz,
                    };
                    if let Some(list) = tier.cells.get_mut(&coord) {
                        if let Some(pos) = list.iter().position(|&id| id == unit) {
                            list.swap_remove(pos);
                        }
                        if list.is_empty() {
                            tier.cells.remove(&coord);
                        }
                    }
                }
            }
        }
        true
    }

    /// Slides the active spatial index to `[t_now, t_now + lookahead_dw]`, evicting dead units
    /// and indexing alive units over their clipped local segment window.
    pub fn rebuild_window(
        &mut self,
        world: &SimulationWorld,
        t_now: SimTime,
        lookahead_dw: SimTime,
    ) -> Result<(), CoreError> {
        if !t_now.is_finite() || !lookahead_dw.is_finite() || lookahead_dw < 0.0 {
            return Err(CoreError::InvalidCollisionConfig {
                param: "lookahead_dw",
                reason: "t_now must be finite and lookahead_dw must be finite and >= 0",
            });
        }
        let window_end = t_now + lookahead_dw;

        for raw_idx in 0..world.units().len() {
            let unit = UnitId(raw_idx as u32);
            let Some(seg_id) = world.locate_segment_random(unit, t_now)? else {
                self.evict(unit);
                continue;
            };
            let Some(seg) = world.segment_record(seg_id) else {
                self.evict(unit);
                continue;
            };

            let clipped_end = window_end
                .min(seg.t_end)
                .min(world.units().t_raw_death[raw_idx])
                .min(world.units().t_kill[raw_idx]);
            if clipped_end < t_now {
                self.evict(unit);
                continue;
            }

            // Incremental fast-path: if this unit's preserved index entry still covers
            // `[t_now, clipped_end]` on the same segment, skip eviction + AABB rebuild + re-insert.
            if let Some(existing) = self.entries.get(raw_idx).and_then(|e| *e)
                && existing.segment == seg_id
                && existing.indexed_window.start() <= t_now
                && existing.indexed_window.end() >= clipped_end
            {
                continue;
            }

            let local_window = TimeInterval::new(t_now - seg.t_start, clipped_end - seg.t_start)?;
            let mut swept = seg
                .trajectory
                .swept_aabb(local_window, seg.header.bounding_radius)?;

            // Include parent anchor offset AABB if attached.
            if let Some(anchor_id) = world.units().anchor[raw_idx] {
                let offset_start = world.anchors().eval_world_offset(anchor_id, t_now)?;
                let offset_end = world.anchors().eval_world_offset(anchor_id, clipped_end)?;
                let min_off = offset_start.min_components(offset_end);
                let max_off = offset_start.max_components(offset_end);
                swept = Aabb3::new(swept.min() + min_off, swept.max() + max_off)?;
            }

            let global_window = TimeInterval::new(t_now, clipped_end)?;
            self.upsert(unit, seg_id, swept, global_window);
        }
        Ok(())
    }

    /// Queries all units whose indexed cells across all scale tiers overlap `aabb`,
    /// writing sorted deduplicated results into `out` without per-query heap allocations
    /// once `scratch` and `out` are warmed up.
    pub fn query_aabb_into(
        &self,
        aabb: Aabb3,
        scratch: &mut SpatialQueryScratch,
        out: &mut Vec<UnitId>,
    ) {
        out.clear();
        let epoch = scratch.next_epoch();
        for tier in &self.tiers {
            if tier.cells.is_empty() {
                continue;
            }
            let (cell_min, cell_max) = tier.cell_range(aabb);
            for cx in cell_min.x..=cell_max.x {
                for cy in cell_min.y..=cell_max.y {
                    for cz in cell_min.z..=cell_max.z {
                        let coord = CellCoord {
                            x: cx,
                            y: cy,
                            z: cz,
                        };
                        if let Some(list) = tier.cells.get(&coord) {
                            for &unit in list {
                                if scratch.mark_seen(unit, epoch) {
                                    out.push(unit);
                                }
                            }
                        }
                    }
                }
            }
        }
        out.sort_unstable();
    }

    /// Queries all units whose indexed cells across all scale tiers overlap `aabb`.
    pub fn query_aabb(&self, aabb: Aabb3) -> Vec<UnitId> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for tier in &self.tiers {
            if tier.cells.is_empty() {
                continue;
            }
            let (cell_min, cell_max) = tier.cell_range(aabb);
            for cx in cell_min.x..=cell_max.x {
                for cy in cell_min.y..=cell_max.y {
                    for cz in cell_min.z..=cell_max.z {
                        let coord = CellCoord {
                            x: cx,
                            y: cy,
                            z: cz,
                        };
                        if let Some(list) = tier.cells.get(&coord) {
                            for &unit in list {
                                if seen.insert(unit) {
                                    out.push(unit);
                                }
                            }
                        }
                    }
                }
            }
        }
        out.sort_unstable();
        out
    }

    /// Returns the preserved [`SpatialIndexEntry`] for `unit`, if currently indexed.
    #[inline]
    pub fn entry(&self, unit: UnitId) -> Option<&SpatialIndexEntry> {
        self.entries.get(unit.0 as usize).and_then(Option::as_ref)
    }

    /// Returns the number of currently indexed units.
    #[inline]
    pub fn len(&self) -> usize {
        self.active_count
    }

    /// Returns `true` if no units are currently indexed.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.active_count == 0
    }
}
