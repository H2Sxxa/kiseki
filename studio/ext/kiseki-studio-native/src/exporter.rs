//! Deterministic offline headless `wgpu` video exporter (desktop only).
//!
//! Renders frame-perfect analytical `f64` frames (`t = start + frame / fps`) using the exact same
//! 3D mesh, 3D capsule laser, GPU-driven compute, and HDR Dual-Kawase Bloom pipelines as the live
//! viewport, piping raw RGBA frames directly into a user-installed `ffmpeg` process (MP4 / WebM /
//! GIF) with zero temporary disk files, or writing lossless PNG image sequences when `ffmpeg` is
//! unavailable.

use std::io::Write;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use kiseki_core::{AdvancementConfig, SimulationWorld, Vec3, WallBarrier};
use kiseki_render::{CameraSnapshot, ExportInstanceAbi, KisekiEngine, LodThresholds, TerrainBarrierContext};
use kiseki_world::CompiledWorld;
use nsh_gpu::wgpu;
use serde::{Deserialize, Serialize};

use crate::config::AccelerationMode;
use crate::gpu_driven::{BILLBOARD_INDIRECT_OFFSET, MAX_GPU_SEGMENTS};
use crate::mesh3d::BulletMeshKind;
use crate::scene_lines::{LineVertex, MAX_LINE_VERTICES, SceneOverlays, build_scene_lines};
use crate::session::{RenderStyle, SharedSession};
use crate::textures::CustomTextureAsset;
use crate::viewport::{
    KisekiViewportRenderer, MAX_INSTANCES, encode_mesh3d_indirect, encode_mesh3d_passes,
    pack_camera_uniform,
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Export request deserialized from Studio's Export Video modal.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportRequest {
    pub output_path: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// `"mp4"`, `"webm"`, `"gif"`, or `"png_seq"`.
    pub format: String,
    /// `"current"`, `"top"`, `"persp"`, or `"side"`.
    pub camera_preset: String,
    /// `"static"` or `"orbit"`.
    pub camera_motion: String,
    pub orbit_deg_per_sec: f64,
    pub start_time: f64,
    pub end_time: f64,
    #[serde(default)]
    pub ffmpeg_path: String,
}

/// Live export progress & FFmpeg availability reported to Studio UI.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportStatus {
    pub running: bool,
    pub done: bool,
    pub cancelled: bool,
    pub current_frame: u32,
    pub total_frames: u32,
    pub elapsed_secs: f64,
    pub output_path: String,
    pub error: String,
    pub ffmpeg_available: bool,
    pub ffmpeg_version: String,
}

impl Default for ExportStatus {
    fn default() -> Self {
        Self {
            running: false,
            done: false,
            cancelled: false,
            current_frame: 0,
            total_frames: 0,
            elapsed_secs: 0.0,
            output_path: String::new(),
            error: String::new(),
            ffmpeg_available: false,
            ffmpeg_version: String::new(),
        }
    }
}

static EXPORT_STATUS: OnceLock<Arc<Mutex<ExportStatus>>> = OnceLock::new();
static SHARED_GPU: OnceLock<Mutex<Option<(wgpu::Device, wgpu::Queue)>>> = OnceLock::new();
static CANCEL_FLAG: AtomicBool = AtomicBool::new(false);

/// Registers the live viewport's `wgpu::Device` and `wgpu::Queue` so offline export reuses them
/// instead of spinning up a competing second GPU device (which triggers DXGI device-lost on Windows).
pub fn register_shared_gpu(device: &wgpu::Device, queue: &wgpu::Queue) {
    let slot = SHARED_GPU.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = slot.lock() {
        if guard.is_none() {
            *guard = Some((device.clone(), queue.clone()));
        }
    }
}

fn shared_gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
    SHARED_GPU
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.clone())
}

fn status_store() -> &'static Arc<Mutex<ExportStatus>> {
    EXPORT_STATUS.get_or_init(|| {
        let (avail, ver) = probe_ffmpeg("");
        Arc::new(Mutex::new(ExportStatus {
            ffmpeg_available: avail,
            ffmpeg_version: ver,
            ..Default::default()
        }))
    })
}

/// Probes `ffmpeg` binary (custom path or `PATH` default) without flashing a console window.
pub fn probe_ffmpeg(custom_path: &str) -> (bool, String) {
    let bin = if custom_path.trim().is_empty() {
        "ffmpeg"
    } else {
        custom_path.trim()
    };
    let mut cmd = Command::new(bin);
    cmd.arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    match cmd.output() {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let first = stdout.lines().next().unwrap_or("ffmpeg").trim().to_owned();
            (true, first)
        }
        _ => (false, String::new()),
    }
}

/// Returns the current [`ExportStatus`] snapshot (re-probing FFmpeg if `reprobe` is true).
pub fn current_status(reprobe: bool, custom_ffmpeg: &str) -> ExportStatus {
    let store = status_store();
    if reprobe {
        let (avail, ver) = probe_ffmpeg(custom_ffmpeg);
        if let Ok(mut guard) = store.lock() {
            guard.ffmpeg_available = avail;
            guard.ffmpeg_version = ver;
            return guard.clone();
        }
    }
    store
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

/// Signals an active background export thread to cancel cleanly.
pub fn cancel_export() {
    CANCEL_FLAG.store(true, Ordering::Relaxed);
}

/// Opens an OS native file/folder save dialog for the requested export format.
pub fn pick_export_destination(format: &str, default_stem: &str) -> String {
    let stem = if default_stem.trim().is_empty() {
        "kiseki_export"
    } else {
        default_stem.trim()
    };
    let picked = if format == "png_seq" {
        rfd::FileDialog::new()
            .set_title("Choose PNG Sequence Output Folder")
            .pick_folder()
    } else {
        let (ext, filter_name) = match format {
            "webm" => ("webm", "WebM Video"),
            "gif" => ("gif", "Animated GIF"),
            _ => ("mp4", "MP4 Video"),
        };
        rfd::FileDialog::new()
            .set_title("Export Rendered Video")
            .set_file_name(format!("{stem}.{ext}"))
            .add_filter(filter_name, &[ext])
            .save_file()
    };
    picked
        .map(|p| {
            let s = p.to_string_lossy().replace('\\', "/");
            s.strip_prefix("//?/").unwrap_or(&s).to_owned()
        })
        .unwrap_or_default()
}

/// Immutable simulation + viewport snapshot captured at export start so the background thread
/// runs completely independently without locking `StudioSession` during rendering.
struct ExportSceneSnapshot {
    world: SimulationWorld,
    compiled_world: CompiledWorld,
    advancement: AdvancementConfig,
    lod_thresholds: LodThresholds,
    show_grid: bool,
    show_emitter: bool,
    show_target: bool,
    show_terrain: bool,
    use_mesh3d: bool,
    shader_src: String,
    acceleration_mode: AccelerationMode,
    emitter_origin: [f64; 3],
    camera_target: [f64; 3],
    orbit_yaw: f64,
    orbit_pitch: f64,
    orbit_distance: f64,
    custom_textures: Arc<[CustomTextureAsset]>,
    texture_revision: u64,
}

/// Starts a background offline export job. Returns an empty string on launch, or an error message.
pub fn start_export(session: SharedSession, req: ExportRequest) -> String {
    let store = status_store();
    {
        let Ok(guard) = store.lock() else {
            return "export status lock poisoned".to_owned();
        };
        if guard.running {
            return "An export job is already running".to_owned();
        }
    }

    if req.output_path.trim().is_empty() {
        return "Output path is empty".to_owned();
    }
    if req.format != "png_seq" {
        let (avail, ver) = probe_ffmpeg(&req.ffmpeg_path);
        if let Ok(mut guard) = store.lock() {
            guard.ffmpeg_available = avail;
            guard.ffmpeg_version = ver;
        }
        if !avail {
            return "FFmpeg not found. Install FFmpeg (e.g. `winget install Gyan.FFmpeg`) or export as PNG Sequence.".to_owned();
        }
    }

    // Clamp resolution to even dimensions (required by yuv420p H.264/VP9).
    let width = (req.width.clamp(256, 3840) / 2) * 2;
    let height = (req.height.clamp(256, 2160) / 2) * 2;
    let fps = req.fps.clamp(1, 120);
    let start_t = req.start_time.max(0.0);
    let end_t = req.end_time.max(start_t + (1.0 / fps as f64));
    let total_frames = (((end_t - start_t) * fps as f64).ceil() as u32).max(1);

    let snapshot = {
        let Ok(guard) = session.lock() else {
            return "studio session lock poisoned".to_owned();
        };
        ExportSceneSnapshot {
            world: guard.export_world_clone(),
            compiled_world: guard.export_compiled_world_clone(),
            advancement: guard.export_advancement(),
            lod_thresholds: guard.lod_thresholds(),
            show_grid: guard.show_grid,
            show_emitter: guard.show_emitter,
            show_target: guard.show_target,
            show_terrain: guard.show_terrain,
            use_mesh3d: guard.active_shader.is_none() && guard.render_style == RenderStyle::Mesh3d,
            shader_src: guard.active_shader_source().to_owned(),
            acceleration_mode: guard.acceleration_mode,
            emitter_origin: guard.emitter_origin(),
            camera_target: guard.camera_target,
            orbit_yaw: guard.orbit_yaw,
            orbit_pitch: guard.orbit_pitch,
            orbit_distance: guard.orbit_distance,
            custom_textures: Arc::clone(&guard.custom_textures),
            texture_revision: guard.texture_revision,
        }
    };

    CANCEL_FLAG.store(false, Ordering::Relaxed);
    if let Ok(mut guard) = store.lock() {
        guard.running = true;
        guard.done = false;
        guard.cancelled = false;
        guard.current_frame = 0;
        guard.total_frames = total_frames;
        guard.elapsed_secs = 0.0;
        guard.output_path = req.output_path.clone();
        guard.error.clear();
    }

    let req_norm = ExportRequest {
        width,
        height,
        fps,
        start_time: start_t,
        end_time: end_t,
        ..req
    };

    std::thread::spawn(move || {
        let started = Instant::now();
        let result = run_export_job(&req_norm, &snapshot, total_frames, started);
        if let Ok(mut guard) = status_store().lock() {
            guard.running = false;
            guard.elapsed_secs = started.elapsed().as_secs_f64();
            match result {
                Ok(cancelled) => {
                    guard.cancelled = cancelled;
                    guard.done = !cancelled;
                }
                Err(err) => {
                    guard.done = false;
                    guard.error = err;
                }
            }
        }
    });

    String::new()
}

fn run_export_job(
    req: &ExportRequest,
    snap: &ExportSceneSnapshot,
    total_frames: u32,
    started: Instant,
) -> Result<bool, String> {
    let (device, queue) = match shared_gpu() {
        Some(pair) => pair,
        None => create_headless_device()?,
    };
    let output_format = wgpu::TextureFormat::Rgba8UnormSrgb;
    // Use the lightweight CPU-prepared path on offline export to avoid duplicating ~35 MB of
    // compute storage buffers alongside the live viewport (prevents DXGI OOM / TDR on Windows).
    let mut res = KisekiViewportRenderer::build_resources(
        &device,
        output_format,
        req.width,
        req.height,
        &snap.shader_src,
        1,
        AccelerationMode::Cpu,
    );
    res.textured
        .sync(&device, &queue, snap.texture_revision, &snap.custom_textures);

    let output_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("kiseki-export-target"),
        size: wgpu::Extent3d {
            width: req.width,
            height: req.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: output_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let output_view = output_tex.create_view(&wgpu::TextureViewDescriptor::default());

    let unpadded_bpr = req.width * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded_bpr = unpadded_bpr.div_ceil(align) * align;
    let staging_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("kiseki-export-readback"),
        size: u64::from(padded_bpr) * u64::from(req.height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let engine = KisekiEngine::new();
    let gpu_segments = if snap.acceleration_mode != AccelerationMode::Cpu && res.gpu_driven.is_some() {
        engine.export_gpu_segments(&snap.world, MAX_GPU_SEGMENTS)
    } else {
        None
    };
    if let (Some(gpu), Some(batch)) = (res.gpu_driven.as_mut(), gpu_segments.as_ref()) {
        gpu.upload_segments(&queue, 1, &batch.segments);
    }

    let mut sink = ExportSink::open(req)?;
    let mut barrier = WallBarrier::new();
    let mut line_scratch: Vec<LineVertex> = Vec::with_capacity(MAX_LINE_VERTICES);
    let mut buckets: [Vec<u32>; BulletMeshKind::COUNT + 3] = std::array::from_fn(|_| Vec::new());
    let mut textured_buckets: Vec<(u32, Vec<u32>)> = Vec::new();
    let mut draw_order: Vec<u32> = Vec::new();
    let mut ordered_instances: Vec<ExportInstanceAbi> = Vec::new();
    let mut tight_rgba = vec![0u8; (unpadded_bpr * req.height) as usize];

    let aspect = req.width as f64 / req.height as f64;
    let (base_target, base_yaw, base_pitch, base_dist) = resolve_camera_base(req, snap);
    let orbit_rad_per_sec = if req.camera_motion == "orbit" {
        req.orbit_deg_per_sec.to_radians()
    } else {
        0.0
    };

    for frame_idx in 0..total_frames {
        if CANCEL_FLAG.load(Ordering::Relaxed) {
            sink.abort();
            return Ok(true);
        }

        let rel_t = frame_idx as f64 / req.fps as f64;
        let t = req.start_time + rel_t;
        let camera = build_camera_snapshot(
            base_target,
            base_yaw + orbit_rad_per_sec * rel_t,
            base_pitch,
            base_dist,
            aspect,
        );

        let blocks = snap.compiled_world.solid_voxels_at(t);
        let solids = snap.compiled_world.solids_at(t);
        let terrain_active = snap.show_terrain && (!blocks.is_empty() || !solids.is_empty());
        let entities: Vec<(String, [f64; 3])> = snap
            .compiled_world
            .entities
            .iter()
            .map(|e| (e.name.clone(), snap.compiled_world.entity_pose(&e.name, t)))
            .collect();

        line_scratch.clear();
        build_scene_lines(
            &mut line_scratch,
            &camera,
            &SceneOverlays {
                show_grid: snap.show_grid,
                show_emitter: snap.show_emitter,
                show_target: snap.show_target,
                entities: &entities,
                show_terrain: snap.show_terrain,
                blocks: &blocks,
                solids: &solids,
                emitter_origin: snap.emitter_origin,
            },
        );
        let line_count = line_scratch.len().min(MAX_LINE_VERTICES);
        if line_count > 0 {
            queue.write_buffer(
                &res.line_buf,
                0,
                bytemuck::cast_slice(&line_scratch[..line_count]),
            );
        }

        let use_gpu_driven =
            res.gpu_driven.is_some() && snap.acceleration_mode != AccelerationMode::Cpu;
        let mut cam_uniform = pack_camera_uniform(&camera, t);
        if use_gpu_driven {
            cam_uniform.cam_up[3] = 1.0;
        }
        queue.write_buffer(&res.camera_buf, 0, bytemuck::bytes_of(&cam_uniform));

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("kiseki-export-frame"),
        });

        let mut cpu_draw_ranges = [(0u32, 0u32); BulletMeshKind::COUNT];
        let mut cpu_bb_start = 0u32;
        let mut cpu_bb_count = 0u32;
        let mut cpu_textured_ranges: Vec<(u32, u32, u32)> = Vec::new();

        if use_gpu_driven && !terrain_active && gpu_segments.is_some() {
            if let Some(gpu) = res.gpu_driven.as_ref() {
                let count =
                    gpu.prepare_segments(&queue, &camera, &snap.lod_thresholds, t, snap.use_mesh3d);
                gpu.encode_dispatch(&mut encoder, count);
            }
        } else {
            let batch = if terrain_active {
                let env = snap.compiled_world.build_environment_at(t);
                let mut ctx = TerrainBarrierContext {
                    env: &env,
                    barrier: &mut barrier,
                    advancement: &snap.advancement,
                };
                engine
                    .extract_terrain_batch_with_count(
                        &snap.world,
                        &mut ctx,
                        &camera,
                        &snap.lod_thresholds,
                        t,
                    )
                    .map(|(b, _)| b)
                    .map_err(|e| format!("render extraction failed at t={t:.2}s: {e}"))?
            } else {
                engine
                    .extract_export_batch(&snap.world, &camera, &snap.lod_thresholds, t)
                    .map_err(|e| format!("render extraction failed at t={t:.2}s: {e}"))?
            };
            let src = &batch.instances[..batch.instances.len().min(MAX_INSTANCES)];
            if use_gpu_driven {
                if let Some(gpu) = res.gpu_driven.as_ref() {
                    let count = gpu.prepare_instances(
                        &queue,
                        &camera,
                        &snap.lod_thresholds,
                        t,
                        snap.use_mesh3d,
                        src,
                    );
                    gpu.encode_dispatch(&mut encoder, count);
                }
            } else {
                let (ranges, bb_start, bb_count, tex_ranges) =
                    KisekiViewportRenderer::partition_instances(
                        &mut buckets,
                        &mut textured_buckets,
                        &mut draw_order,
                        src,
                        snap.use_mesh3d,
                        &snap.custom_textures,
                    );
                cpu_draw_ranges = ranges;
                cpu_bb_start = bb_start;
                cpu_bb_count = bb_count;
                cpu_textured_ranges = tex_ranges;
                if !src.is_empty() {
                    ordered_instances.clear();
                    ordered_instances.extend(draw_order.iter().map(|&idx| src[idx as usize]));
                    queue.write_buffer(
                        &res.instance_buf,
                        0,
                        bytemuck::cast_slice(&ordered_instances),
                    );
                }
            }
        }

        // 1. HDR Scene Pass -> hdr_bloom.hdr_view()
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("kiseki-export-hdr-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: res.hdr_bloom.hdr_view(),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.018,
                            g: 0.022,
                            b: 0.030,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &res.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            if line_count > 0 {
                rpass.set_pipeline(&res.line_pipeline);
                rpass.set_bind_group(0, &res.camera_bind_group, &[]);
                rpass.set_vertex_buffer(0, res.line_buf.slice(..));
                rpass.draw(0..line_count as u32, 0..1);
            }

            if use_gpu_driven {
                if let Some(gpu) = &res.gpu_driven {
                    if snap.use_mesh3d {
                        encode_mesh3d_indirect(&mut rpass, &res, &gpu.indirect_buf);
                    }
                    rpass.set_pipeline(&res.billboard_pipeline);
                    rpass.set_bind_group(0, &res.camera_bind_group, &[]);
                    rpass.set_vertex_buffer(0, res.instance_buf.slice(..));
                    rpass.draw_indirect(&gpu.indirect_buf, BILLBOARD_INDIRECT_OFFSET);
                }
            } else {
                if snap.use_mesh3d && cpu_bb_start > 0 {
                    encode_mesh3d_passes(&mut rpass, &res, &cpu_draw_ranges);
                }
                if !cpu_textured_ranges.is_empty() {
                    res.textured.encode_passes(
                        &mut rpass,
                        &res.camera_bind_group,
                        &res.instance_buf,
                        &cpu_textured_ranges,
                    );
                }
                if cpu_bb_count > 0 {
                    rpass.set_pipeline(&res.billboard_pipeline);
                    rpass.set_bind_group(0, &res.camera_bind_group, &[]);
                    rpass.set_vertex_buffer(0, res.instance_buf.slice(..));
                    rpass.draw(0..6, cpu_bb_start..(cpu_bb_start + cpu_bb_count));
                }
            }
        }

        // 2. HDR Dual-Kawase Bloom + Filmic ToneMap -> output_view
        res.hdr_bloom.upload_uniforms(&queue);
        res.hdr_bloom.encode(&mut encoder, &output_view);

        // 3. Copy rendered frame to CPU-readable staging buffer
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &output_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging_buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bpr),
                    rows_per_image: Some(req.height),
                },
            },
            wgpu::Extent3d {
                width: req.width,
                height: req.height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(encoder.finish()));

        // Map staging buffer and extract tightly-packed RGBA bytes
        let slice = staging_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv()
            .map_err(|_| "GPU readback channel closed".to_owned())?
            .map_err(|e| format!("GPU buffer map failed: {e}"))?;

        {
            let mapped = slice
                .get_mapped_range()
                .map_err(|e| format!("GPU mapped range error: {e}"))?;
            for y in 0..(req.height as usize) {
                let src_off = y * (padded_bpr as usize);
                let dst_off = y * (unpadded_bpr as usize);
                tight_rgba[dst_off..(dst_off + unpadded_bpr as usize)]
                    .copy_from_slice(&mapped[src_off..(src_off + unpadded_bpr as usize)]);
            }
        }
        staging_buf.unmap();

        sink.write_frame(frame_idx, req.width, req.height, &tight_rgba)?;

        if let Ok(mut guard) = status_store().lock() {
            guard.current_frame = frame_idx + 1;
            guard.elapsed_secs = started.elapsed().as_secs_f64();
        }
        std::thread::yield_now();
    }

    sink.finish(&CANCEL_FLAG)?;
    Ok(CANCEL_FLAG.load(Ordering::Relaxed))
}

fn create_headless_device() -> Result<(wgpu::Device, wgpu::Queue), String> {
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        ..Default::default()
    }))
    .map_err(|e| format!("Failed to acquire headless GPU adapter: {e}"))?;
    let limits = adapter.limits();
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("kiseki-offline-export-device"),
        required_features: wgpu::Features::empty(),
        required_limits: limits,
        experimental_features: Default::default(),
        memory_hints: wgpu::MemoryHints::Performance,
        trace: Default::default(),
    }))
    .map_err(|e| format!("Failed to create headless GPU device: {e}"))
}

fn resolve_camera_base(req: &ExportRequest, snap: &ExportSceneSnapshot) -> ([f64; 3], f64, f64, f64) {
    let origin = snap.emitter_origin;
    let focused = [origin[0], origin[1] + 0.6, origin[2]];
    match req.camera_preset.as_str() {
        "top" => (focused, 0.0, 1.50, 18.0),
        "side" => (focused, 0.0, 0.04, 16.0),
        "persp" => (focused, 0.58, 0.42, 15.5),
        _ => (
            snap.camera_target,
            snap.orbit_yaw,
            snap.orbit_pitch,
            snap.orbit_distance,
        ),
    }
}

fn build_camera_snapshot(
    target_arr: [f64; 3],
    yaw: f64,
    pitch: f64,
    dist: f64,
    aspect: f64,
) -> CameraSnapshot {
    let cos_p = pitch.cos();
    let target = Vec3::new(target_arr[0], target_arr[1], target_arr[2]);
    let eye = Vec3::new(
        target.x + dist * cos_p * yaw.cos(),
        target.y + dist * pitch.sin(),
        target.z + dist * cos_p * yaw.sin(),
    );
    let d = target - eye;
    let d_len = (d.x * d.x + d.y * d.y + d.z * d.z).sqrt().max(1e-12);
    let forward = Vec3::new(d.x / d_len, d.y / d_len, d.z / d_len);
    let world_up = Vec3::new(0.0, 1.0, 0.0);
    let r_raw = Vec3::new(
        forward.y * world_up.z - forward.z * world_up.y,
        forward.z * world_up.x - forward.x * world_up.z,
        forward.x * world_up.y - forward.y * world_up.x,
    );
    let r_len = (r_raw.x * r_raw.x + r_raw.y * r_raw.y + r_raw.z * r_raw.z)
        .sqrt()
        .max(1e-12);
    let right = Vec3::new(r_raw.x / r_len, r_raw.y / r_len, r_raw.z / r_len);
    let up = Vec3::new(
        right.y * forward.z - right.z * forward.y,
        right.z * forward.x - right.x * forward.z,
        right.x * forward.y - right.y * forward.x,
    );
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

enum ExportSink {
    Ffmpeg { child: Child },
    PngSeq { dir: String },
}

impl ExportSink {
    fn open(req: &ExportRequest) -> Result<Self, String> {
        if req.format == "png_seq" {
            std::fs::create_dir_all(&req.output_path)
                .map_err(|e| format!("Failed to create PNG output directory: {e}"))?;
            return Ok(Self::PngSeq {
                dir: req.output_path.clone(),
            });
        }

        let bin = if req.ffmpeg_path.trim().is_empty() {
            "ffmpeg"
        } else {
            req.ffmpeg_path.trim()
        };
        let size = format!("{}x{}", req.width, req.height);
        let fps = req.fps.to_string();

        let mut cmd = Command::new(bin);
        cmd.args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            &size,
            "-r",
            &fps,
            "-i",
            "-",
        ]);
        match req.format.as_str() {
            "webm" => {
                cmd.args([
                    "-c:v",
                    "libvpx-vp9",
                    "-crf",
                    "24",
                    "-b:v",
                    "0",
                    "-pix_fmt",
                    "yuv420p",
                ]);
            }
            "gif" => {
                // Streaming per-frame palette (`stats_mode=single` + `new=1`) avoids buffering
                // every raw 1080p frame in RAM (which hangs at 100% on global `palettegen`).
                // Cap GIF rate to 20fps (exact 50ms GIF tick) and width <= 960px for crisp size.
                let gif_fps = req.fps.min(20);
                let vf = format!(
                    "fps={gif_fps},scale='min(960,iw)':-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors=256:stats_mode=single[p];[s1][p]paletteuse=new=1:dither=bayer:bayer_scale=3"
                );
                cmd.args(["-vf", &vf]);
            }
            _ => {
                cmd.args([
                    "-c:v",
                    "libx264",
                    "-preset",
                    "medium",
                    "-crf",
                    "18",
                    "-pix_fmt",
                    "yuv420p",
                    "-movflags",
                    "+faststart",
                ]);
            }
        }
        cmd.arg(&req.output_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let child = cmd
            .spawn()
            .map_err(|e| format!("Failed to spawn `{bin}`: {e}"))?;
        Ok(Self::Ffmpeg { child })
    }

    fn write_frame(
        &mut self,
        frame_idx: u32,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), String> {
        match self {
            Self::Ffmpeg { child } => {
                let stdin = child
                    .stdin
                    .as_mut()
                    .ok_or_else(|| "FFmpeg stdin pipe closed unexpectedly".to_owned())?;
                stdin
                    .write_all(rgba)
                    .map_err(|e| format!("Failed writing frame {frame_idx} to FFmpeg: {e}"))
            }
            Self::PngSeq { dir } => {
                let path = Path::new(dir).join(format!("frame_{frame_idx:05}.png"));
                let file = std::fs::File::create(&path)
                    .map_err(|e| format!("Failed to create '{}': {e}", path.display()))?;
                let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                let mut writer = encoder
                    .write_header()
                    .map_err(|e| format!("PNG header error: {e}"))?;
                writer
                    .write_image_data(rgba)
                    .map_err(|e| format!("PNG write error: {e}"))
            }
        }
    }

    fn abort(&mut self) {
        if let Self::Ffmpeg { child } = self {
            let _ = child.stdin.take();
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn finish(self, cancel: &AtomicBool) -> Result<(), String> {
        if let Self::Ffmpeg { mut child } = self {
            drop(child.stdin.take());
            let stderr_handle = child.stderr.take().map(|mut err| {
                std::thread::spawn(move || {
                    let mut buf = String::new();
                    let _ = std::io::Read::read_to_string(&mut err, &mut buf);
                    buf
                })
            });

            let status = loop {
                if cancel.load(Ordering::Relaxed) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Ok(());
                }
                match child.try_wait() {
                    Ok(Some(st)) => break st,
                    Ok(None) => std::thread::sleep(std::time::Duration::from_millis(40)),
                    Err(e) => return Err(format!("Failed waiting for FFmpeg exit: {e}")),
                }
            };

            let stderr = stderr_handle
                .and_then(|h| h.join().ok())
                .unwrap_or_default()
                .trim()
                .to_owned();
            if !status.success() {
                return Err(if stderr.is_empty() {
                    format!("FFmpeg exited with status {status}")
                } else {
                    format!("FFmpeg error: {stderr}")
                });
            }
        }
        Ok(())
    }
}
