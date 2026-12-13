//! Lightweight `wgpu` host backend and preview studio for `kiseki`.
//!
//! Demonstrates the full unidirectional pipeline:
//! `.dmk -> kiseki-dsl -> .kir -> kiseki-core -> kiseki-render -> wgpu`.

pub mod renderer;
pub mod showcase;

pub use renderer::{BILLBOARD_WGSL, WgpuError, WgpuRenderer};
pub use showcase::{
    DEFAULT_SHOWCASE_DMK_PATH, SHOWCASE_DMK, ShowcaseError, ShowcaseHost, orbit_camera,
    pack_camera_uniform,
};
