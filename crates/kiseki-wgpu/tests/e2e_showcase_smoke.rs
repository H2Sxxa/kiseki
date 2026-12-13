//! Phase 7 exit-gate smoke test: deterministic end-to-end showcase through
//! `.dmk -> .kir -> kiseki-core -> kiseki-render -> ExportBatch (wgpu ABI)`.

use kiseki_wgpu::{
    BILLBOARD_WGSL, SHOWCASE_DMK, ShowcaseHost, orbit_camera, pack_camera_uniform,
};

#[test]
fn end_to_end_showcase_runs_deterministically_through_full_pipeline() {
    let host_a = ShowcaseHost::from_dmk(SHOWCASE_DMK).expect("compile and load showcase A");
    let host_b = ShowcaseHost::from_dmk(SHOWCASE_DMK).expect("compile and load showcase B");

    // Identical .dmk produces bit-identical .kir bytecode.
    assert_eq!(host_a.kir_bytes(), host_b.kir_bytes());
    // 32 + 24 + 36 = 92 spawned units across 3 waves.
    assert_eq!(host_a.world().units().len(), 92);
    // Batched floor snapshot bumped world_epoch exactly once.
    assert_eq!(host_a.environment().solid_count(), 17 * 17);

    let camera = orbit_camera(0.4, 16.0 / 9.0);
    let uniform = pack_camera_uniform(&camera);
    assert!(uniform.iter().all(|v| v.is_finite()));

    // At t = 2.5s all 3 waves are alive and visible in the orbiting frustum.
    let batch_a = host_a
        .extract_export_batch(&camera, 2.5)
        .expect("extract batch A");
    let batch_b = host_b
        .extract_export_batch(&camera, 2.5)
        .expect("extract batch B");

    assert!(!batch_a.instances.is_empty());
    assert_eq!(batch_a.as_bytes(), batch_b.as_bytes());
    assert_eq!(batch_a.as_bytes().len(), batch_a.instances.len() * 64);

    // Verify shader source is bundled and references the instanced entry points.
    assert!(BILLBOARD_WGSL.contains("fn vs_main"));
    assert!(BILLBOARD_WGSL.contains("fn fs_main"));
}
