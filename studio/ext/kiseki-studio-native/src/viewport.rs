//! Custom `wgpu` 3D analytical danmaku viewport implementing [`nsh_gpu::GpuRenderer`].
//!
//! Features:
//! - True 3D volumetric procedural meshes (including 3D volumetric capsule lasers & torus rings);
//! - GPU-resident closed-form trajectory evaluation + GPU frustum/LOD culling + `draw_indexed_indirect`;
//! - HDR `Rgba16Float` offscreen rendering + 4-level Dual-Kawase GPU Bloom + ACES filmic tone mapping.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use kiseki_core::AnalyticSolid;
use kiseki_render::{CameraSnapshot, ExportBatch, ExportInstanceAbi, GpuSegmentBatch, LodThresholds};
use nsh_gpu::wgpu::util::DeviceExt;
use nsh_gpu::{GpuContext, GpuFrame, GpuRenderer, wgpu};

use crate::bloom::{HDR_FORMAT, HdrBloomPost};
use crate::config::AccelerationMode;
use crate::gpu_driven::{BILLBOARD_INDIRECT_OFFSET, GpuDrivenPipeline};
use crate::mesh3d::{
    BulletMeshKind, DEFAULT_MESH3D_WGSL, MeshRange, MeshVertex, build_mesh_library,
};
use crate::scene_lines::{LineVertex, MAX_LINE_VERTICES, SceneOverlays, build_scene_lines};
use crate::session::{
    DEFAULT_BILLBOARD_WGSL, DEFAULT_LINE_WGSL, InstancePath, RenderStyle, RendererStatus,
    SharedSession,
};
use crate::textures::{CUSTOM_TEXTURE_ATLAS_BASE, CustomTextureAsset, TexturedRenderer};

pub(crate) const MAX_INSTANCES: usize = 65_536;
pub(crate) const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct CameraUniform {
    pub view_proj: [[f32; 4]; 4],
    /// `[right.x, right.y, right.z, sim_time]`
    pub cam_right: [f32; 4],
    /// `[up.x, up.y, up.z, precomputed_basis_flag]` (`> 0` when GPU compute precomputed 3D bases).
    pub cam_up: [f32; 4],
}

enum FrameSource {
    /// Path A: GPU-resident immutable closed-form segments (zero per-frame CPU eval / upload).
    GpuSegments {
        world_rev: u64,
        /// Populated only on the single frame when `world_rev` changed.
        upload: Option<GpuSegmentBatch>,
    },
    /// Path B / C: CPU-extracted batch (used when terrain clamping, anchors, color_cycle, or CPU mode is active).
    CpuBatch(ExportBatch),
}

struct FrameSnapshot {
    acceleration_mode: AccelerationMode,
    camera: CameraSnapshot,
    lod_thresholds: LodThresholds,
    sim_time: f64,
    source: FrameSource,
    show_grid: bool,
    show_emitter: bool,
    show_target: bool,
    entities: Vec<(String, [f64; 3])>,
    show_terrain: bool,
    blocks: Arc<[[i32; 3]]>,
    solids: Arc<[(String, AnalyticSolid)]>,
    emitter_origin: [f64; 3],
    shader_rev: u64,
    shader_src: Option<String>,
    use_mesh3d: bool,
    custom_textures: Arc<[CustomTextureAsset]>,
    texture_revision: u64,
}

pub(crate) struct GpuResources {
    pub compute_supported: bool,
    pub last_path: Option<InstancePath>,
    pub gpu_driven: Option<GpuDrivenPipeline>,
    pub gpu_segments_eligible_rev: u64,
    pub gpu_segments_eligible: bool,
    pub format: wgpu::TextureFormat,
    pub depth_size: (u32, u32),
    pub depth_view: wgpu::TextureView,
    pub hdr_bloom: HdrBloomPost,
    pub camera_buf: wgpu::Buffer,
    pub camera_bind_group: wgpu::BindGroup,
    pub pipeline_layout: wgpu::PipelineLayout,
    pub billboard_pipeline: wgpu::RenderPipeline,
    pub mesh_core_pipeline: wgpu::RenderPipeline,
    pub mesh_shell_pipeline: wgpu::RenderPipeline,
    pub mesh_capsule_pipeline: wgpu::RenderPipeline,
    pub mesh_vb: wgpu::Buffer,
    pub mesh_ib: wgpu::Buffer,
    pub mesh_ranges: [MeshRange; BulletMeshKind::COUNT],
    pub shader_revision: u64,
    pub line_pipeline: wgpu::RenderPipeline,
    pub textured: TexturedRenderer,
    pub instance_buf: wgpu::Buffer,
    pub line_buf: wgpu::Buffer,
}

/// Live `wgpu` 3D viewport renderer bound to `nsh`'s [`nsh_core::element::GpuView`].
pub struct KisekiViewportRenderer {
    session: SharedSession,
    resources: Option<GpuResources>,
    line_scratch: Vec<LineVertex>,
    ordered_instances: Vec<ExportInstanceAbi>,
    buckets: [Vec<u32>; BulletMeshKind::COUNT + 3],
    textured_buckets: Vec<(u32, Vec<u32>)>,
    draw_order: Vec<u32>,
}

impl KisekiViewportRenderer {
    /// Creates a new viewport renderer reading from the shared studio simulation session.
    pub fn new(session: SharedSession) -> Self {
        Self {
            session,
            resources: None,
            line_scratch: Vec::with_capacity(MAX_LINE_VERTICES),
            ordered_instances: Vec::with_capacity(4096),
            buckets: std::array::from_fn(|_| Vec::new()),
            textured_buckets: Vec::new(),
            draw_order: Vec::new(),
        }
    }

    fn create_depth_view(device: &wgpu::Device, width: u32, height: u32) -> wgpu::TextureView {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("kiseki-studio-depth"),
            size: wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        tex.create_view(&wgpu::TextureViewDescriptor::default())
    }

    fn instance_buffer_layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<ExportInstanceAbi>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 16,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 48,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 64,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        }
    }

    fn build_mesh_pipeline(
        device: &wgpu::Device,
        pipeline_layout: &wgpu::PipelineLayout,
        shader: &wgpu::ShaderModule,
        vs_entry: &str,
        fs_entry: &str,
        depth_write_enabled: bool,
    ) -> wgpu::RenderPipeline {
        let mesh_vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<MeshVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 5,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 6,
                    format: wgpu::VertexFormat::Float32x3,
                },
            ],
        };
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("kiseki-studio-mesh3d-pipeline"),
            layout: Some(pipeline_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some(vs_entry),
                buffers: &[Some(Self::instance_buffer_layout()), Some(mesh_vertex_layout)],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(fs_entry),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(depth_write_enabled),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    }

    fn build_billboard_pipeline(
        device: &wgpu::Device,
        pipeline_layout: &wgpu::PipelineLayout,
        wgsl_source: &str,
    ) -> wgpu::RenderPipeline {
        let billboard_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kiseki-studio-billboard-wgsl"),
            source: wgpu::ShaderSource::Wgsl(wgsl_source.into()),
        });

        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("kiseki-studio-billboard-pipeline"),
            layout: Some(pipeline_layout),
            vertex: wgpu::VertexState {
                module: &billboard_shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(Self::instance_buffer_layout())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &billboard_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    }

    pub(crate) fn build_resources(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        wgsl_source: &str,
        shader_revision: u64,
        mode: AccelerationMode,
    ) -> GpuResources {
        let initial_cam = CameraUniform {
            view_proj: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
            cam_right: [1.0, 0.0, 0.0, 0.0],
            cam_up: [0.0, 1.0, 0.0, 0.0],
        };
        let camera_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("kiseki-studio-camera-uniform"),
            contents: bytemuck::bytes_of(&initial_cam),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let camera_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("kiseki-studio-camera-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("kiseki-studio-camera-bg"),
            layout: &camera_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buf.as_entire_binding(),
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("kiseki-studio-pipeline-layout"),
            bind_group_layouts: &[Some(&camera_bgl)],
            immediate_size: 0,
        });

        let billboard_pipeline =
            Self::build_billboard_pipeline(device, &pipeline_layout, wgsl_source);

        let line_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kiseki-studio-line-wgsl"),
            source: wgpu::ShaderSource::Wgsl(DEFAULT_LINE_WGSL.into()),
        });

        let line_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<LineVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        };

        let line_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("kiseki-studio-line-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &line_shader,
                entry_point: Some("vs_line"),
                buffers: &[Some(line_layout)],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &line_shader,
                entry_point: Some("fs_line"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let instance_bytes = (MAX_INSTANCES * std::mem::size_of::<ExportInstanceAbi>()) as u64;
        let compute_supported = GpuDrivenPipeline::is_supported(device, MAX_INSTANCES);
        let enable_compute = compute_supported && mode != AccelerationMode::Cpu;

        let mesh_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kiseki-studio-mesh3d-wgsl"),
            source: wgpu::ShaderSource::Wgsl(DEFAULT_MESH3D_WGSL.into()),
        });
        let mesh_core_pipeline = Self::build_mesh_pipeline(
            device,
            &pipeline_layout,
            &mesh_shader,
            "vs_core",
            "fs_core",
            true,
        );
        let mesh_shell_pipeline = Self::build_mesh_pipeline(
            device,
            &pipeline_layout,
            &mesh_shader,
            "vs_shell",
            "fs_shell",
            false,
        );
        let mesh_capsule_pipeline = Self::build_mesh_pipeline(
            device,
            &pipeline_layout,
            &mesh_shader,
            "vs_capsule",
            "fs_capsule",
            false,
        );
        let mesh_lib = build_mesh_library();
        let mesh_vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("kiseki-studio-mesh3d-vb"),
            contents: bytemuck::cast_slice(&mesh_lib.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let mesh_ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("kiseki-studio-mesh3d-ib"),
            contents: bytemuck::cast_slice(&mesh_lib.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let depth_view = Self::create_depth_view(device, width, height);
        let hdr_bloom = HdrBloomPost::new(device, format, width, height);

        let mut instance_usage = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST;
        if enable_compute {
            instance_usage |= wgpu::BufferUsages::STORAGE;
        }
        let instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kiseki-studio-instance-buf"),
            size: instance_bytes,
            usage: instance_usage,
            mapped_at_creation: false,
        });

        let gpu_driven = enable_compute.then(|| {
            GpuDrivenPipeline::new(
                device,
                &instance_buf,
                MAX_INSTANCES,
                crate::gpu_driven::MAX_GPU_SEGMENTS,
                &mesh_lib.ranges,
            )
        });

        let line_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kiseki-studio-line-buf"),
            size: (MAX_LINE_VERTICES * std::mem::size_of::<LineVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let textured = TexturedRenderer::new(device, &camera_bgl, Self::instance_buffer_layout());

        GpuResources {
            compute_supported,
            last_path: None,
            gpu_driven,
            gpu_segments_eligible_rev: 0,
            gpu_segments_eligible: false,
            format,
            depth_size: (width.max(1), height.max(1)),
            depth_view,
            hdr_bloom,
            camera_buf,
            camera_bind_group,
            pipeline_layout,
            billboard_pipeline,
            mesh_core_pipeline,
            mesh_shell_pipeline,
            mesh_capsule_pipeline,
            mesh_vb,
            mesh_ib,
            mesh_ranges: mesh_lib.ranges,
            shader_revision,
            line_pipeline,
            textured,
            instance_buf,
            line_buf,
        }
    }

    fn needs_resources(&self, format: wgpu::TextureFormat, mode: AccelerationMode) -> bool {
        self.resources.as_ref().is_none_or(|r| {
            r.format != format
                || (r.compute_supported && r.gpu_driven.is_none() && mode != AccelerationMode::Cpu)
        })
    }

    fn snapshot_frame(&mut self, aspect: f64, format: wgpu::TextureFormat) -> Option<FrameSnapshot> {
        let mut session = self.session.lock().ok()?;
        session.advance_clock();
        let camera = session.camera(aspect);
        let lod_thresholds = session.lod_thresholds();
        let mode = session.acceleration_mode;
        let world_rev = session.world_revision;

        let can_use_gpu_segments = session.custom_textures.is_empty()
            && mode != AccelerationMode::Cpu
            && self
                .resources
                .as_ref()
                .is_some_and(|r| r.gpu_driven.is_some());

        let (source, blocks, solids) = if can_use_gpu_segments {
            let (blocks, solids, terrain_active) = session.refresh_terrain_snapshot();
            if !terrain_active {
                let res = self.resources.as_mut()?;
                let already_uploaded = res
                    .gpu_driven
                    .as_ref()
                    .is_some_and(|g| g.has_segments_for(world_rev));
                if already_uploaded && res.gpu_segments_eligible_rev == world_rev && res.gpu_segments_eligible {
                    (
                        FrameSource::GpuSegments {
                            world_rev,
                            upload: None,
                        },
                        blocks,
                        solids,
                    )
                } else if res.gpu_segments_eligible_rev == world_rev && !res.gpu_segments_eligible {
                    let scene = session.extract_batch(&camera);
                    (FrameSource::CpuBatch(scene.batch), scene.blocks, scene.solids)
                } else if let Some(segs) = session.pack_gpu_segments() {
                    res.gpu_segments_eligible_rev = world_rev;
                    res.gpu_segments_eligible = true;
                    (
                        FrameSource::GpuSegments {
                            world_rev,
                            upload: Some(segs),
                        },
                        blocks,
                        solids,
                    )
                } else {
                    res.gpu_segments_eligible_rev = world_rev;
                    res.gpu_segments_eligible = false;
                    let scene = session.extract_batch(&camera);
                    (FrameSource::CpuBatch(scene.batch), scene.blocks, scene.solids)
                }
            } else {
                let scene = session.extract_batch(&camera);
                (FrameSource::CpuBatch(scene.batch), scene.blocks, scene.solids)
            }
        } else {
            let scene = session.extract_batch(&camera);
            (FrameSource::CpuBatch(scene.batch), scene.blocks, scene.solids)
        };

        let shader_changed = self.needs_resources(format, mode)
            || self
                .resources
                .as_ref()
                .is_some_and(|r| r.shader_revision != session.shader_revision);
        let shader_src = if session.shader_valid && shader_changed {
            Some(session.active_shader_source().to_owned())
        } else {
            None
        };
        Some(FrameSnapshot {
            acceleration_mode: mode,
            camera,
            lod_thresholds,
            sim_time: session.sim_time,
            source,
            show_grid: session.show_grid,
            show_emitter: session.show_emitter,
            show_target: session.show_target,
            entities: session.evaluated_entities(),
            show_terrain: session.show_terrain,
            blocks,
            solids,
            emitter_origin: session.emitter_origin(),
            shader_rev: session.shader_revision,
            shader_src,
            use_mesh3d: session.active_shader.is_none()
                && session.render_style == RenderStyle::Mesh3d,
            custom_textures: Arc::clone(&session.custom_textures),
            texture_revision: session.texture_revision,
        })
    }

    fn ensure_resources(
        &mut self,
        frame: &GpuFrame<'_>,
        width: u32,
        height: u32,
        snap: &FrameSnapshot,
    ) {
        let shader_src = snap.shader_src.as_deref();
        if self.needs_resources(frame.format(), snap.acceleration_mode) {
            let initial_src = shader_src.unwrap_or(DEFAULT_BILLBOARD_WGSL);
            let mut built = Self::build_resources(
                frame.device(),
                frame.format(),
                width,
                height,
                initial_src,
                snap.shader_rev,
                snap.acceleration_mode,
            );
            built.textured.sync(
                frame.device(),
                frame.queue(),
                snap.texture_revision,
                &snap.custom_textures,
            );
            self.resources = Some(built);
            return;
        }
        let Some(res) = self.resources.as_mut() else {
            return;
        };
        if res.depth_size != (width, height) {
            res.depth_view = Self::create_depth_view(frame.device(), width, height);
            res.depth_size = (width, height);
            res.hdr_bloom.resize_if_needed(frame.device(), width, height);
        }
        if let Some(src) = shader_src {
            let _scope = frame
                .device()
                .push_error_scope(wgpu::ErrorFilter::Validation);
            let next_pipeline = Self::build_billboard_pipeline(
                frame.device(),
                &res.pipeline_layout,
                src,
            );
            drop(_scope);
            res.billboard_pipeline = next_pipeline;
            res.shader_revision = snap.shader_rev;
        }
        res.textured.sync(
            frame.device(),
            frame.queue(),
            snap.texture_revision,
            &snap.custom_textures,
        );
    }

    pub(crate) fn partition_instances(
        buckets: &mut [Vec<u32>; BulletMeshKind::COUNT + 3],
        textured_buckets: &mut Vec<(u32, Vec<u32>)>,
        draw_order: &mut Vec<u32>,
        src: &[ExportInstanceAbi],
        use_mesh3d: bool,
        custom_textures: &[CustomTextureAsset],
    ) -> (
        [(u32, u32); BulletMeshKind::COUNT],
        u32,
        u32,
        Vec<(u32, u32, u32)>,
    ) {
        for bucket in buckets.iter_mut() {
            bucket.clear();
        }
        textured_buckets.clear();
        for asset in custom_textures {
            textured_buckets.push((asset.atlas_id, Vec::new()));
        }
        for (index, inst) in src.iter().enumerate() {
            let atlas = (inst.material_meta[2] + 0.5).max(0.0) as u32;
            if atlas >= CUSTOM_TEXTURE_ATLAS_BASE
                && let Some((_, bucket)) =
                    textured_buckets.iter_mut().find(|(id, _)| *id == atlas)
            {
                bucket.push(index as u32);
                continue;
            }
            let bucket = if is_oriented_ring(inst) {
                if use_mesh3d {
                    BulletMeshKind::Torus as usize
                } else {
                    BulletMeshKind::COUNT + 2
                }
            } else if inst.shape_extent[3] > 0.0 {
                if use_mesh3d {
                    BulletMeshKind::Capsule as usize
                } else if is_volumetric_beam(inst) {
                    BulletMeshKind::COUNT + 1
                } else {
                    BulletMeshKind::COUNT
                }
            } else if use_mesh3d {
                mesh_kind_for_instance(inst).map_or(BulletMeshKind::COUNT, |kind| kind as usize)
            } else {
                BulletMeshKind::COUNT
            };
            buckets[bucket].push(index as u32);
        }

        draw_order.clear();
        let mut mesh_draw_ranges = [(0, 0); BulletMeshKind::COUNT];
        for (range, bucket) in mesh_draw_ranges.iter_mut().zip(buckets.iter()) {
            *range = (draw_order.len() as u32, bucket.len() as u32);
            draw_order.extend_from_slice(bucket);
        }
        let billboard_start = draw_order.len() as u32;
        for bucket in &buckets[BulletMeshKind::COUNT..] {
            draw_order.extend_from_slice(bucket);
        }
        let billboard_count = draw_order.len() as u32 - billboard_start;
        let mut textured_ranges = Vec::with_capacity(textured_buckets.len());
        for (atlas_id, bucket) in textured_buckets.iter() {
            if !bucket.is_empty() {
                textured_ranges.push((*atlas_id, draw_order.len() as u32, bucket.len() as u32));
                draw_order.extend_from_slice(bucket);
            }
        }
        (mesh_draw_ranges, billboard_start, billboard_count, textured_ranges)
    }
}

impl GpuRenderer for KisekiViewportRenderer {
    fn prepare(&mut self, _cx: &GpuContext<'_>) {}

    fn animating(&self) -> bool {
        true
    }

    fn render(&mut self, frame: &mut GpuFrame<'_>) {
        #[cfg(not(target_arch = "wasm32"))]
        crate::exporter::register_shared_gpu(frame.device(), frame.queue());

        let width = frame.width().max(1);
        let height = frame.height().max(1);
        let Some(snap) = self.snapshot_frame(width as f64 / height as f64, frame.format()) else {
            return;
        };

        self.ensure_resources(frame, width, height, &snap);

        self.line_scratch.clear();
        build_scene_lines(
            &mut self.line_scratch,
            &snap.camera,
            &SceneOverlays {
                show_grid: snap.show_grid,
                show_emitter: snap.show_emitter,
                show_target: snap.show_target,
                entities: &snap.entities,
                show_terrain: snap.show_terrain,
                blocks: &snap.blocks,
                solids: &snap.solids,
                emitter_origin: snap.emitter_origin,
            },
        );

        let Some(res) = &mut self.resources else {
            return;
        };

        let has_custom_textures = !snap.custom_textures.is_empty();
        let use_gpu_driven = !has_custom_textures
            && snap.acceleration_mode != AccelerationMode::Cpu
            && res.gpu_driven.is_some();

        let mut cam_uniform = pack_camera_uniform(&snap.camera, snap.sim_time);
        if use_gpu_driven {
            cam_uniform.cam_up[3] = 1.0;
        }
        frame
            .queue()
            .write_buffer(&res.camera_buf, 0, bytemuck::bytes_of(&cam_uniform));

        let line_count = self.line_scratch.len().min(MAX_LINE_VERTICES);
        if line_count > 0 {
            frame.queue().write_buffer(
                &res.line_buf,
                0,
                bytemuck::cast_slice(&self.line_scratch[..line_count]),
            );
        }

        let mut cpu_draw_ranges = [(0u32, 0u32); BulletMeshKind::COUNT];
        let mut cpu_billboard_start = 0u32;
        let mut cpu_billboard_count = 0u32;
        let mut cpu_textured_ranges: Vec<(u32, u32, u32)> = Vec::new();

        let path = if use_gpu_driven
            && let Some(gpu) = res.gpu_driven.as_mut()
        {
            match &snap.source {
                FrameSource::GpuSegments { world_rev, upload } => {
                    if let Some(batch) = upload {
                        gpu.upload_segments(frame.queue(), *world_rev, &batch.segments);
                    }
                    let count = gpu.prepare_segments(
                        frame.queue(),
                        &snap.camera,
                        &snap.lod_thresholds,
                        snap.sim_time,
                        snap.use_mesh3d,
                    );
                    gpu.encode_dispatch(frame.encoder(), count);
                    InstancePath::Gpu
                }
                FrameSource::CpuBatch(batch) => {
                    let src = &batch.instances[..batch.instances.len().min(MAX_INSTANCES)];
                    let count = gpu.prepare_instances(
                        frame.queue(),
                        &snap.camera,
                        &snap.lod_thresholds,
                        snap.sim_time,
                        snap.use_mesh3d,
                        src,
                    );
                    gpu.encode_dispatch(frame.encoder(), count);
                    if src.is_empty() {
                        InstancePath::Idle
                    } else {
                        InstancePath::Gpu
                    }
                }
            }
        } else {
            let src: &[ExportInstanceAbi] = match &snap.source {
                FrameSource::CpuBatch(batch) => {
                    &batch.instances[..batch.instances.len().min(MAX_INSTANCES)]
                }
                FrameSource::GpuSegments { .. } => &[],
            };
            let (ranges, bb_start, bb_count, tex_ranges) = Self::partition_instances(
                &mut self.buckets,
                &mut self.textured_buckets,
                &mut self.draw_order,
                src,
                snap.use_mesh3d,
                &snap.custom_textures,
            );
            cpu_draw_ranges = ranges;
            cpu_billboard_start = bb_start;
            cpu_billboard_count = bb_count;
            cpu_textured_ranges = tex_ranges;
            if !src.is_empty() {
                self.ordered_instances.clear();
                self.ordered_instances
                    .extend(self.draw_order.iter().map(|&idx| src[idx as usize]));
                frame.queue().write_buffer(
                    &res.instance_buf,
                    0,
                    bytemuck::cast_slice(&self.ordered_instances),
                );
                InstancePath::Cpu
            } else {
                InstancePath::Idle
            }
        };

        if res.last_path != Some(path) {
            if let Ok(mut session) = self.session.lock() {
                let adapter = frame.device().adapter_info();
                session.renderer_status = Some(RendererStatus {
                    device: adapter.name,
                    backend: format!("{:?}", adapter.backend),
                    compute_supported: res.compute_supported,
                    path,
                });
                res.last_path = Some(path);
            }
        }

        // 1. HDR Scene Pass -> `hdr_bloom.hdr_view()` (Rgba16Float + Depth32Float)
        {
            let mut rpass = frame
                .encoder()
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("kiseki-studio-hdr-scene-pass"),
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
                        encode_mesh3d_indirect(&mut rpass, res, &gpu.indirect_buf);
                    }
                    rpass.set_pipeline(&res.billboard_pipeline);
                    rpass.set_bind_group(0, &res.camera_bind_group, &[]);
                    rpass.set_vertex_buffer(0, res.instance_buf.slice(..));
                    rpass.draw_indirect(&gpu.indirect_buf, BILLBOARD_INDIRECT_OFFSET);
                }
            } else {
                if snap.use_mesh3d && cpu_billboard_start > 0 {
                    encode_mesh3d_passes(&mut rpass, res, &cpu_draw_ranges);
                }
                if !cpu_textured_ranges.is_empty() {
                    res.textured.encode_passes(
                        &mut rpass,
                        &res.camera_bind_group,
                        &res.instance_buf,
                        &cpu_textured_ranges,
                    );
                }
                if cpu_billboard_count > 0 {
                    rpass.set_pipeline(&res.billboard_pipeline);
                    rpass.set_bind_group(0, &res.camera_bind_group, &[]);
                    rpass.set_vertex_buffer(0, res.instance_buf.slice(..));
                    rpass.draw(
                        0..6,
                        cpu_billboard_start..(cpu_billboard_start + cpu_billboard_count),
                    );
                }
            }
        }

        // 2. 4-Level Dual-Kawase GPU Bloom + ACES Filmic Tone Mapping -> swapchain target
        let target = frame.target().clone();
        res.hdr_bloom.upload_uniforms(frame.queue());
        res.hdr_bloom.encode(frame.encoder(), &target);
    }
}

fn mesh_kind_for_instance(inst: &ExportInstanceAbi) -> Option<BulletMeshKind> {
    if inst.shape_extent[3] > 0.0 {
        return None;
    }
    BulletMeshKind::from_atlas((inst.material_meta[2] + 0.5).max(0.0) as u32)
}

pub(crate) fn encode_mesh3d_indirect<'a>(
    rpass: &mut wgpu::RenderPass<'a>,
    res: &'a GpuResources,
    indirect_buf: &'a wgpu::Buffer,
) {
    rpass.set_bind_group(0, &res.camera_bind_group, &[]);
    rpass.set_vertex_buffer(0, res.instance_buf.slice(..));
    rpass.set_vertex_buffer(1, res.mesh_vb.slice(..));
    rpass.set_index_buffer(res.mesh_ib.slice(..), wgpu::IndexFormat::Uint32);

    // Solid inner cores (depth write ON) for bullets & rings (skip Capsule = 9, which is pure additive).
    rpass.set_pipeline(&res.mesh_core_pipeline);
    for kind in BulletMeshKind::all() {
        if kind == BulletMeshKind::Capsule {
            continue;
        }
        let offset = (kind as u64) * 20;
        rpass.draw_indexed_indirect(indirect_buf, offset);
    }

    // Outer luminous Fresnel shells for bullets & rings (depth write OFF).
    rpass.set_pipeline(&res.mesh_shell_pipeline);
    for kind in BulletMeshKind::all() {
        if kind == BulletMeshKind::Capsule {
            continue;
        }
        let offset = (kind as u64) * 20;
        rpass.draw_indexed_indirect(indirect_buf, offset);
    }

    // Dedicated 3D volumetric capsule laser pipeline (handles every `sdf: capsule` regardless of `atlas_id`).
    rpass.set_pipeline(&res.mesh_capsule_pipeline);
    rpass.draw_indexed_indirect(indirect_buf, (BulletMeshKind::Capsule as u64) * 20);
}

pub(crate) fn encode_mesh3d_passes<'a>(
    rpass: &mut wgpu::RenderPass<'a>,
    res: &'a GpuResources,
    mesh_draw_ranges: &[(u32, u32); BulletMeshKind::COUNT],
) {
    rpass.set_bind_group(0, &res.camera_bind_group, &[]);
    rpass.set_vertex_buffer(0, res.instance_buf.slice(..));
    rpass.set_vertex_buffer(1, res.mesh_vb.slice(..));
    rpass.set_index_buffer(res.mesh_ib.slice(..), wgpu::IndexFormat::Uint32);

    rpass.set_pipeline(&res.mesh_core_pipeline);
    for kind in BulletMeshKind::all() {
        if kind == BulletMeshKind::Capsule {
            continue;
        }
        let (inst_start, count) = mesh_draw_ranges[kind as usize];
        if count == 0 {
            continue;
        }
        let mr = res.mesh_ranges[kind as usize];
        rpass.draw_indexed(
            mr.first_index..(mr.first_index + mr.index_count),
            0,
            inst_start..(inst_start + count),
        );
    }

    rpass.set_pipeline(&res.mesh_shell_pipeline);
    for kind in BulletMeshKind::all() {
        if kind == BulletMeshKind::Capsule {
            continue;
        }
        let (inst_start, count) = mesh_draw_ranges[kind as usize];
        if count == 0 {
            continue;
        }
        let mr = res.mesh_ranges[kind as usize];
        rpass.draw_indexed(
            mr.first_index..(mr.first_index + mr.index_count),
            0,
            inst_start..(inst_start + count),
        );
    }

    let (cap_start, cap_count) = mesh_draw_ranges[BulletMeshKind::Capsule as usize];
    if cap_count > 0 {
        let mr = res.mesh_ranges[BulletMeshKind::Capsule as usize];
        rpass.set_pipeline(&res.mesh_capsule_pipeline);
        rpass.draw_indexed(
            mr.first_index..(mr.first_index + mr.index_count),
            0,
            cap_start..(cap_start + cap_count),
        );
    }
}

fn is_oriented_ring(inst: &ExportInstanceAbi) -> bool {
    let atlas = (inst.material_meta[2] + 0.5).max(0.0) as u32;
    atlas == 4 && inst.shape_extent[3] > 0.0
}

fn is_volumetric_beam(inst: &ExportInstanceAbi) -> bool {
    let atlas = (inst.material_meta[2] + 0.5).max(0.0) as u32;
    inst.shape_extent[3] > 0.0 && atlas != 4 && atlas != 7
}

pub(crate) fn pack_camera_uniform(camera: &CameraSnapshot, sim_time: f64) -> CameraUniform {
    let f = camera.forward;
    let r = camera.right;
    let u = camera.up;
    let aspect = camera.aspect.max(0.01);
    let tan_half_fov = (camera.fov_y_rad * 0.5).tan().max(0.01);
    let fy = 1.0 / tan_half_fov;
    let fx = fy / aspect;
    let near = camera.near.max(0.01);
    let far = camera.far.max(near + 1.0);
    let a = far / (far - near);
    let b = -(far * near) / (far - near);

    let view_proj = [
        [(r.x * fx) as f32, (u.x * fy) as f32, (f.x * a) as f32, f.x as f32],
        [(r.y * fx) as f32, (u.y * fy) as f32, (f.y * a) as f32, f.y as f32],
        [(r.z * fx) as f32, (u.z * fy) as f32, (f.z * a) as f32, f.z as f32],
        [0.0, 0.0, b as f32, 0.0],
    ];

    CameraUniform {
        view_proj,
        cam_right: [r.x as f32, r.y as f32, r.z as f32, sim_time as f32],
        cam_up: [u.x as f32, u.y as f32, u.z as f32, 0.0],
    }
}
