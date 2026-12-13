//! End-to-end host showcase driving `.dmk -> .kir -> kiseki-core -> kiseki-render`.

use kiseki_core::{CoreError, SimTime, SimulationWorld, Vec3, VoxelDelta, VoxelEnvironmentSnapshot};
use kiseki_dsl::{DslError, compile_dmk_to_kir};
use kiseki_render::{CameraSnapshot, ExportBatch, KisekiEngine, LodThresholds};
use thiserror::Error;

/// Built-in declarative `.dmk` spell card demonstrating alternating folded `Repeat` rings.
pub const SHOWCASE_DMK: &str = r#"
    // Wave 1: fast crimson orb ring
    shot crimson_orb {
        trajectory: linear(0, 0, 0; 6.0, 0.3, 0.0)
        sdf: sphere(0.32)
        lifetime: 6.0
        color: 1.0, 0.22, 0.32, 1.0
        emissive: 1.8
        atlas: 1
    }

    // Wave 1 alt: arching cyan lance with smooth-union SDF
    shot cyan_arc {
        trajectory: accel(0, 0, 0; 4.8, 3.2, 0.0; 0.0, -2.4, 0.0)
        sdf: smooth_union(sphere(0.24), capsule(0, 0, 0; 0, 0.6, 0; 0.16), 0.12)
        lifetime: 6.0
        color: 0.18, 0.78, 1.0, 1.0
        emissive: 2.1
        atlas: 2
    }

    // Wave 2: golden rising fountain
    shot gold_spark {
        trajectory: accel(0, 0.5, 0; 3.4, 5.2, 0.0; 0.0, -3.6, 0.0)
        sdf: sphere(0.26)
        lifetime: 5.5
        color: 1.0, 0.82, 0.25, 1.0
        emissive: 2.3
        atlas: 3
    }

    repeat 32 ring(radius: 1.2, t_birth: 0.0, group: 1, mask: 2) {
        alt(crimson_orb, cyan_arc)
    }

    repeat 24 ring(radius: 0.8, t_birth: 1.0, group: 1, mask: 2) {
        alt(gold_spark, crimson_orb)
    }

    repeat 36 ring(radius: 1.6, t_birth: 2.2, group: 1, mask: 2) {
        alt(cyan_arc, gold_spark)
    }
"#;

/// Errors produced while compiling or running the host showcase.
#[derive(Debug, Error)]
pub enum ShowcaseError {
    /// `.dmk` compilation failed.
    #[error("DSL compilation failed: {0}")]
    Dsl(#[from] DslError),

    /// `kiseki-core` simulation or `.kir` load failed.
    #[error("core simulation failed: {0}")]
    Core(#[from] CoreError),
}

/// Host-side coordinator owning the compiled `.kir`, `SimulationWorld`, batched
/// `VoxelEnvironmentSnapshot`, and `KisekiEngine` render extractor.
pub struct ShowcaseHost {
    world: SimulationWorld,
    env: VoxelEnvironmentSnapshot,
    engine: KisekiEngine,
    lod: LodThresholds,
    kir_bytes: Vec<u8>,
}

impl ShowcaseHost {
    /// Compiles `dmk_source` into `.kir`, loads it atomically into `SimulationWorld`,
    /// and initializes a batched voxel arena snapshot.
    pub fn from_dmk(dmk_source: &str) -> Result<Self, ShowcaseError> {
        let kir_bytes = compile_dmk_to_kir(dmk_source)?;
        let mut world = SimulationWorld::new();
        world.load_kir_program(&kir_bytes)?;

        // Batched terrain snapshot update (single epoch increment, zero per-query callbacks).
        let mut env = VoxelEnvironmentSnapshot::new(16, 4);
        let mut floor_deltas = Vec::new();
        for x in -8..=8 {
            for z in -8..=8 {
                floor_deltas.push(VoxelDelta {
                    x,
                    y: -4,
                    z,
                    solid: true,
                });
            }
        }
        env.apply_delta_batch(&floor_deltas);

        Ok(Self {
            world,
            env,
            engine: KisekiEngine::new(),
            lod: LodThresholds {
                high_max_dist: 25.0,
                medium_max_dist: 80.0,
                low_max_dist: 220.0,
            },
            kir_bytes,
        })
    }

    /// Hot-reloads the simulation world from new `.dmk` source via `.kir` bytecode.
    pub fn reload_dmk(&mut self, dmk_source: &str) -> Result<(), ShowcaseError> {
        let kir_bytes = compile_dmk_to_kir(dmk_source)?;
        let mut fresh_world = SimulationWorld::new();
        fresh_world.load_kir_program(&kir_bytes)?;
        self.world = fresh_world;
        self.kir_bytes = kir_bytes;
        Ok(())
    }

    /// Returns the compiled `.kir` bytes currently loaded.
    pub fn kir_bytes(&self) -> &[u8] {
        &self.kir_bytes
    }

    /// Returns read-only access to the simulation world.
    pub fn world(&self) -> &SimulationWorld {
        &self.world
    }

    /// Returns read-only access to the batched environment snapshot.
    pub fn environment(&self) -> &VoxelEnvironmentSnapshot {
        &self.env
    }

    /// Extracts a zero-copy [`ExportBatch`] for `camera` at continuous timestamp `t`.
    pub fn extract_export_batch(
        &self,
        camera: &CameraSnapshot,
        t: SimTime,
    ) -> Result<ExportBatch, ShowcaseError> {
        Ok(self
            .engine
            .extract_export_batch(&self.world, camera, &self.lod, t)?)
    }
}

/// Builds an orbiting `f64` [`CameraSnapshot`] looking toward `(0, 1.5, 0)`.
pub fn orbit_camera(angle_rad: f64, aspect: f64) -> CameraSnapshot {
    let radius = 22.0;
    let height = 9.0;
    let pos = Vec3::new(radius * angle_rad.cos(), height, radius * angle_rad.sin());
    let target = Vec3::new(0.0, 1.5, 0.0);
    let forward = normalize(target - pos);
    let world_up = Vec3::new(0.0, 1.0, 0.0);
    let right = normalize(cross(forward, world_up));
    let up = normalize(cross(right, forward));

    CameraSnapshot {
        position: pos,
        forward,
        right,
        up,
        near: 0.2,
        far: 300.0,
        fov_y_rad: 55.0_f64.to_radians(),
        aspect: aspect.max(0.1),
    }
}

/// Packs the camera-relative `view_proj` matrix (`4x4` column-major) + `right_vec` + `up_vec`
/// into a flat `[f32; 24]` uniform buffer compatible with `shader.wgsl`.
///
/// Because `kiseki-render` already subtracts `camera.position` in `f64`, the camera-relative
/// view matrix has zero translation and only rotates into camera space.
pub fn pack_camera_uniform(camera: &CameraSnapshot) -> [f32; 24] {
    let f = 1.0 / (camera.fov_y_rad * 0.5).tan();
    let near = camera.near;
    let far = camera.far;
    // Right-handed perspective matrix for wgpu depth range [0, 1] (camera looks along -Z in view space).
    let a = f / camera.aspect;
    let b = f;
    let c = far / (near - far);
    let d = (far * near) / (near - far);

    let r = camera.right;
    let u = camera.up;
    let fwd = camera.forward;
    // View basis rows: row0 = right, row1 = up, row2 = -forward.
    // Multiply P * V_rot (column-major):
    let col0 = [
        (a * r.x) as f32,
        (b * u.x) as f32,
        (c * -fwd.x) as f32,
        fwd.x as f32,
    ];
    let col1 = [
        (a * r.y) as f32,
        (b * u.y) as f32,
        (c * -fwd.y) as f32,
        fwd.y as f32,
    ];
    let col2 = [
        (a * r.z) as f32,
        (b * u.z) as f32,
        (c * -fwd.z) as f32,
        fwd.z as f32,
    ];
    let col3 = [0.0_f32, 0.0_f32, d as f32, 0.0_f32];

    [
        col0[0], col0[1], col0[2], col0[3],
        col1[0], col1[1], col1[2], col1[3],
        col2[0], col2[1], col2[2], col2[3],
        col3[0], col3[1], col3[2], col3[3],
        r.x as f32, r.y as f32, r.z as f32, 0.0,
        u.x as f32, u.y as f32, u.z as f32, 0.0,
    ]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(
        a.y * b.z - a.z * b.y,
        a.z * b.x - a.x * b.z,
        a.x * b.y - a.y * b.x,
    )
}

fn normalize(v: Vec3) -> Vec3 {
    let len = (v.x * v.x + v.y * v.y + v.z * v.z).sqrt();
    if len > 1e-12 && len.is_finite() {
        v.scale(1.0 / len)
    } else {
        Vec3::new(0.0, 0.0, -1.0)
    }
}
