//! Custom `wgpu` 3D analytical danmaku viewport implementing [`nsh_gpu::GpuRenderer`].
//!
//! Runs on `nsh-gpu`'s dedicated render thread without blocking the UI thread,
//! rendering live `kiseki-render` `ExportBatch` billboards alongside the analytical
//! world grid, SDF voxel barrier wireframe, and homing target (`player_0`) gizmo.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use kiseki_core::AnalyticSolid;
use kiseki_render::{CameraSnapshot, ExportBatch, ExportInstanceAbi};
use nsh_gpu::wgpu::util::DeviceExt;
use nsh_gpu::{GpuContext, GpuFrame, GpuRenderer, wgpu};

use crate::config::AccelerationMode;
use crate::mesh3d::{
    BulletMeshKind, DEFAULT_MESH3D_WGSL, MeshRange, MeshVertex, build_mesh_library,
};
use crate::scene_lines::{LineVertex, MAX_LINE_VERTICES, SceneOverlays, build_scene_lines};
use crate::session::{
    DEFAULT_BILLBOARD_WGSL, DEFAULT_LINE_WGSL, InstancePath, RenderStyle, RendererStatus, SharedSession,
};

const MAX_INSTANCES: usize = 65_536;
// Amortize the second upload and compute dispatch over a large mesh batch.
const MIN_COMPUTE_MESHES: u32 = 16_384;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CameraUniform {
    view_proj: [[f32; 4]; 4],
    /// `[right.x, right.y, right.z, sim_time]`
    cam_right: [f32; 4],
    /// Camera up vector and prepared mesh count (zero on the vertex-only path).
    cam_up: [f32; 4],
}

struct FrameSnapshot {
    acceleration_mode: AccelerationMode,
    camera: CameraSnapshot,
    sim_time: f64,
    batch: ExportBatch,
    show_grid: bool,
    show_target: bool,
    entities: Vec<(String, [f64; 3])>,
    show_terrain: bool,
    blocks: Arc<[[i32; 3]]>,
    solids: Arc<[(String, AnalyticSolid)]>,
    emitter_origin: [f64; 3],
    shader_rev: u64,
    shader_src: Option<String>,
    use_mesh3d: bool,
}

struct MeshCompute {
    source: wgpu::Buffer,
    order: wgpu::Buffer,
    pipeline: wgpu::ComputePipeline,
    bindings: wgpu::BindGroup,
}

impl MeshCompute {
    fn upload(&self, queue: &wgpu::Queue, src: &[ExportInstanceAbi], order: &[u32]) {
        queue.write_buffer(&self.source, 0, bytemuck::cast_slice(src));
        queue.write_buffer(&self.order, 0, bytemuck::cast_slice(order));
    }

    fn dispatch(&self, encoder: &mut wgpu::CommandEncoder, count: u32) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("kiseki-prepare-mesh-basis"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bindings, &[]);
        pass.dispatch_workgroups(count.div_ceil(64), 1, 1);
    }
}

struct GpuResources {
    compute_supported: bool,
    last_path: Option<InstancePath>,
    mesh_compute: Option<MeshCompute>,
    format: wgpu::TextureFormat,
    depth_size: (u32, u32),
    depth_view: wgpu::TextureView,
    camera_buf: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    pipeline_layout: wgpu::PipelineLayout,
    billboard_pipeline: wgpu::RenderPipeline,
    mesh_core_pipeline: wgpu::RenderPipeline,
    mesh_shell_pipeline: wgpu::RenderPipeline,
    mesh_vb: wgpu::Buffer,
    mesh_ib: wgpu::Buffer,
    mesh_ranges: [MeshRange; BulletMeshKind::COUNT],
    shader_revision: u64,
    line_pipeline: wgpu::RenderPipeline,
    instance_buf: wgpu::Buffer,
    line_buf: wgpu::Buffer,
}

/// Live `wgpu` 3D viewport renderer bound to `nsh`'s [`nsh_core::element::GpuView`].
pub struct KisekiViewportRenderer {
    session: SharedSession,
    resources: Option<GpuResources>,
    line_scratch: Vec<LineVertex>,
    ordered_instances: Vec<ExportInstanceAbi>,
    buckets: [Vec<u32>; BulletMeshKind::COUNT + 3],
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
        format: wgpu::TextureFormat,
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
                    format,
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
        format: wgpu::TextureFormat,
        wgsl_source: &str,
    ) -> wgpu::RenderPipeline {
        let billboard_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kiseki-studio-billboard-wgsl"),
            source: wgpu::ShaderSource::Wgsl(wgsl_source.into()),
        });

        // Direct zero-copy mapping of ExportInstanceAbi (80 bytes: 5 x vec4<f32>).
        let instance_layout = wgpu::VertexBufferLayout {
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
        };

        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("kiseki-studio-billboard-pipeline"),
            layout: Some(pipeline_layout),
            vertex: wgpu::VertexState {
                module: &billboard_shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(instance_layout)],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &billboard_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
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

    fn build_resources(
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
            Self::build_billboard_pipeline(device, &pipeline_layout, format, wgsl_source);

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
                    format,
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
        let limits = device.limits();
        let compute_supported = !matches!(device.adapter_info().backend, wgpu::Backend::Gl)
            && limits.max_storage_buffers_per_shader_stage >= 3
            && limits.max_storage_buffer_binding_size >= instance_bytes
            && limits.max_compute_invocations_per_workgroup >= 64
            && limits.max_compute_workgroup_size_x >= 64
            && limits.max_compute_workgroups_per_dimension >= MAX_INSTANCES.div_ceil(64) as u32;
        let mut usage = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST;
        let mut mesh_source = DEFAULT_MESH3D_WGSL.to_owned();
        let enable_compute = compute_supported && mode != AccelerationMode::Cpu;
        if enable_compute {
            usage |= wgpu::BufferUsages::STORAGE;
            mesh_source.push_str(include_str!("../shaders/mesh_basis.wgsl"));
        }
        let mesh_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kiseki-studio-mesh3d-wgsl"),
            source: wgpu::ShaderSource::Wgsl(mesh_source.into()),
        });
        let mesh_core_pipeline = Self::build_mesh_pipeline(
            device,
            &pipeline_layout,
            format,
            &mesh_shader,
            "vs_core",
            "fs_core",
            true,
        );
        let mesh_shell_pipeline = Self::build_mesh_pipeline(
            device,
            &pipeline_layout,
            format,
            &mesh_shader,
            "vs_shell",
            "fs_shell",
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

        let instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kiseki-studio-instance-buf"),
            size: instance_bytes,
            usage,
            mapped_at_creation: false,
        });
        let mesh_compute = enable_compute.then(|| {
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("kiseki-mesh-basis"),
                layout: None,
                module: &mesh_shader,
                entry_point: Some("prepare_mesh_basis"),
                compilation_options: Default::default(),
                cache: None,
            });
            let source = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("kiseki-unsorted-instances"),
                size: instance_bytes,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let order = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("kiseki-draw-order"),
                size: ((MAX_INSTANCES + 1) * size_of::<u32>()) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("kiseki-mesh-basis-bindings"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: camera_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: instance_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: source.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: order.as_entire_binding(),
                    },
                ],
            });
            MeshCompute {
                source,
                order,
                pipeline,
                bindings,
            }
        });

        let line_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kiseki-studio-line-buf"),
            size: (MAX_LINE_VERTICES * std::mem::size_of::<LineVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        GpuResources {
            compute_supported,
            last_path: None,
            mesh_compute,
            format,
            depth_size: (width.max(1), height.max(1)),
            depth_view,
            camera_buf,
            camera_bind_group,
            pipeline_layout,
            billboard_pipeline,
            mesh_core_pipeline,
            mesh_shell_pipeline,
            mesh_vb,
            mesh_ib,
            mesh_ranges: mesh_lib.ranges,
            shader_revision,
            line_pipeline,
            instance_buf,
            line_buf,
        }
    }

    fn needs_resources(&self, format: wgpu::TextureFormat, mode: AccelerationMode) -> bool {
        self.resources.as_ref().is_none_or(|r| {
            r.format != format
                || (r.compute_supported && r.mesh_compute.is_none() && mode != AccelerationMode::Cpu)
        })
    }

    fn snapshot_frame(&self, aspect: f64, format: wgpu::TextureFormat) -> Option<FrameSnapshot> {
        let mut session = self.session.lock().ok()?;
        session.advance_clock();
        let camera = session.camera(aspect);
        let scene = session.extract_batch(&camera);
        let shader_changed = self.needs_resources(format, session.acceleration_mode)
            || self.resources.as_ref().is_some_and(|r| r.shader_revision != session.shader_revision);
        let shader_src = if session.shader_valid && shader_changed {
            Some(session.active_shader_source().to_owned())
        } else {
            None
        };
        Some(FrameSnapshot {
            acceleration_mode: session.acceleration_mode,
            camera,
            sim_time: session.sim_time,
            batch: scene.batch,
            show_grid: session.show_grid,
            show_target: session.show_target,
            entities: session.evaluated_entities(),
            show_terrain: session.show_terrain,
            blocks: scene.blocks,
            solids: scene.solids,
            emitter_origin: session.emitter_origin(),
            shader_rev: session.shader_revision,
            shader_src,
            use_mesh3d: session.active_shader.is_none()
                && session.render_style == RenderStyle::Mesh3d,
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
            self.resources = Some(Self::build_resources(
                frame.device(),
                frame.format(),
                width,
                height,
                initial_src,
                snap.shader_rev,
                snap.acceleration_mode,
            ));
            return;
        }
        let Some(res) = self.resources.as_mut() else {
            return;
        };
        if res.depth_size != (width, height) {
            res.depth_view = Self::create_depth_view(frame.device(), width, height);
            res.depth_size = (width, height);
        }
        if let Some(src) = shader_src {
            let _scope = frame
                .device()
                .push_error_scope(wgpu::ErrorFilter::Validation);
            let next_pipeline = Self::build_billboard_pipeline(
                frame.device(),
                &res.pipeline_layout,
                res.format,
                src,
            );
            drop(_scope);
            res.billboard_pipeline = next_pipeline;
            res.shader_revision = snap.shader_rev;
        }
    }

    fn partition_instances(
        &mut self,
        src: &[ExportInstanceAbi],
        use_mesh3d: bool,
    ) -> ([(u32, u32); BulletMeshKind::COUNT], u32) {
        for bucket in &mut self.buckets {
            bucket.clear();
        }
        // Preserve input order within each mesh kind, then sprites, beams and rings.
        for (index, inst) in src.iter().enumerate() {
            let bucket = if is_oriented_ring(inst) {
                if use_mesh3d {
                    BulletMeshKind::Torus as usize
                } else {
                    BulletMeshKind::COUNT + 2
                }
            } else if is_volumetric_beam(inst) {
                BulletMeshKind::COUNT + 1
            } else if use_mesh3d {
                mesh_kind_for_instance(inst).map_or(BulletMeshKind::COUNT, |kind| kind as usize)
            } else {
                BulletMeshKind::COUNT
            };
            self.buckets[bucket].push(index as u32);
        }

        // The count guards the partial final compute workgroup.
        self.draw_order.clear();
        self.draw_order.push(src.len() as u32);
        let mut mesh_draw_ranges = [(0, 0); BulletMeshKind::COUNT];
        for (range, bucket) in mesh_draw_ranges.iter_mut().zip(&self.buckets) {
            *range = ((self.draw_order.len() - 1) as u32, bucket.len() as u32);
            self.draw_order.extend_from_slice(bucket);
        }
        let billboard_start = (self.draw_order.len() - 1) as u32;
        for bucket in &self.buckets[BulletMeshKind::COUNT..] {
            self.draw_order.extend_from_slice(bucket);
        }
        (mesh_draw_ranges, billboard_start)
    }
}

impl GpuRenderer for KisekiViewportRenderer {
    fn prepare(&mut self, _cx: &GpuContext<'_>) {}

    fn animating(&self) -> bool {
        true
    }

    fn render(&mut self, frame: &mut GpuFrame<'_>) {
        let width = frame.width().max(1);
        let height = frame.height().max(1);
        let Some(snap) = self.snapshot_frame(width as f64 / height as f64, frame.format()) else {
            return;
        };

        self.ensure_resources(frame, width, height, &snap);

        let src = &snap.batch.instances[..snap.batch.instances.len().min(MAX_INSTANCES)];
        let (mesh_draw_ranges, billboard_start) = self.partition_instances(src, snap.use_mesh3d);

        self.line_scratch.clear();
        build_scene_lines(
            &mut self.line_scratch,
            &snap.camera,
            &SceneOverlays {
                show_grid: snap.show_grid,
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

        let mut cam_uniform = pack_camera_uniform(&snap.camera, snap.sim_time);
        let compute = res.mesh_compute.as_ref().filter(|_| match snap.acceleration_mode {
            AccelerationMode::Auto => billboard_start >= MIN_COMPUTE_MESHES,
            AccelerationMode::Cpu => false,
            AccelerationMode::Gpu => !src.is_empty(),
        });
        if compute.is_some() {
            cam_uniform.cam_up[3] = billboard_start as f32;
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

        let billboard_count = src.len() as u32 - billboard_start;
        if let Some(compute) = compute {
            compute.upload(frame.queue(), src, &self.draw_order);
            compute.dispatch(frame.encoder(), src.len() as u32);
        } else if !src.is_empty() {
            self.ordered_instances.clear();
            self.ordered_instances.extend(
                self.draw_order[1..].iter().map(|&index| src[index as usize]),
            );
            frame.queue().write_buffer(
                &res.instance_buf,
                0,
                bytemuck::cast_slice(&self.ordered_instances),
            );
        }

        let path = if compute.is_some() {
            InstancePath::Gpu
        } else if src.is_empty() {
            InstancePath::Idle
        } else {
            InstancePath::Cpu
        };
        if res.last_path != Some(path) {
            let Ok(mut session) = self.session.lock() else {
                return;
            };
            let adapter = frame.device().adapter_info();
            session.renderer_status = Some(RendererStatus {
                device: adapter.name,
                backend: format!("{:?}", adapter.backend),
                compute_supported: res.compute_supported,
                path,
            });
            res.last_path = Some(path);
        }

        let target = frame.target().clone();
        let mut rpass = frame
            .encoder()
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("kiseki-studio-viewport-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.035,
                            g: 0.039,
                            b: 0.047,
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

        if snap.use_mesh3d && billboard_start > 0 {
            encode_mesh3d_passes(&mut rpass, res, &mesh_draw_ranges);
        }

        if billboard_count > 0 {
            rpass.set_pipeline(&res.billboard_pipeline);
            rpass.set_bind_group(0, &res.camera_bind_group, &[]);
            rpass.set_vertex_buffer(0, res.instance_buf.slice(..));
            rpass.draw(0..6, billboard_start..(billboard_start + billboard_count));
        }
    }
}

fn mesh_kind_for_instance(inst: &ExportInstanceAbi) -> Option<BulletMeshKind> {
    if inst.shape_extent[3] > 0.0 {
        return None;
    }
    BulletMeshKind::from_atlas((inst.material_meta[2] + 0.5).max(0.0) as u32)
}

fn encode_mesh3d_passes<'a>(
    rpass: &mut wgpu::RenderPass<'a>,
    res: &'a GpuResources,
    mesh_draw_ranges: &[(u32, u32); BulletMeshKind::COUNT],
) {
    rpass.set_bind_group(0, &res.camera_bind_group, &[]);
    rpass.set_vertex_buffer(0, res.instance_buf.slice(..));
    rpass.set_vertex_buffer(1, res.mesh_vb.slice(..));
    rpass.set_index_buffer(res.mesh_ib.slice(..), wgpu::IndexFormat::Uint32);

    for pipeline in [&res.mesh_core_pipeline, &res.mesh_shell_pipeline] {
        rpass.set_pipeline(pipeline);
        for kind in BulletMeshKind::all() {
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

fn pack_camera_uniform(camera: &CameraSnapshot, sim_time: f64) -> CameraUniform {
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

    // Column-major view-projection matrix in camera-relative coordinates.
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
