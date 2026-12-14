//! Custom `wgpu` 3D analytical danmaku viewport implementing [`nsh_gpu::GpuRenderer`].
//!
//! Runs on `nsh-gpu`'s dedicated render thread without blocking the UI thread,
//! rendering live `kiseki-render` `ExportBatch` billboards alongside the analytical
//! world grid, SDF voxel barrier wireframe, and homing target (`player_0`) gizmo.

use bytemuck::{Pod, Zeroable};
use kiseki_core::AnalyticSolid;
use kiseki_render::{CameraSnapshot, ExportInstanceAbi};
use nsh_gpu::wgpu::util::DeviceExt;
use nsh_gpu::{GpuContext, GpuFrame, GpuRenderer, wgpu};

use crate::mesh3d::{
    BulletMeshKind, DEFAULT_MESH3D_WGSL, MeshRange, MeshVertex, build_mesh_library,
};
use crate::session::{DEFAULT_BILLBOARD_WGSL, DEFAULT_LINE_WGSL, RenderStyle, SharedSession};

const MAX_INSTANCES: usize = 65_536;
const MAX_LINE_VERTICES: usize = 16_384;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CameraUniform {
    view_proj: [[f32; 4]; 4],
    /// `[right.x, right.y, right.z, sim_time]`
    cam_right: [f32; 4],
    cam_up: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LineVertex {
    pos: [f32; 3],
    color: [f32; 4],
}

struct GpuResources {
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
    mesh_buckets: [Vec<ExportInstanceAbi>; BulletMeshKind::COUNT],
}

impl KisekiViewportRenderer {
    /// Creates a new viewport renderer reading from the shared studio simulation session.
    pub fn new(session: SharedSession) -> Self {
        Self {
            session,
            resources: None,
            line_scratch: Vec::with_capacity(MAX_LINE_VERTICES),
            ordered_instances: Vec::with_capacity(4096),
            mesh_buckets: std::array::from_fn(|_| Vec::new()),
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

        let mesh_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kiseki-studio-mesh3d-wgsl"),
            source: wgpu::ShaderSource::Wgsl(DEFAULT_MESH3D_WGSL.into()),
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
            size: (MAX_INSTANCES * std::mem::size_of::<ExportInstanceAbi>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let line_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kiseki-studio-line-buf"),
            size: (MAX_LINE_VERTICES * std::mem::size_of::<LineVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        GpuResources {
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
}

impl GpuRenderer for KisekiViewportRenderer {
    fn prepare(&mut self, _cx: &GpuContext<'_>) {}

    fn animating(&self) -> bool {
        true
    }

    fn render(&mut self, frame: &mut GpuFrame<'_>) {
        let width = frame.width().max(1);
        let height = frame.height().max(1);
        let aspect = width as f64 / height as f64;

        let (
            camera,
            sim_time,
            batch,
            show_grid,
            show_target,
            entities,
            show_terrain,
            blocks,
            solids,
            emitter_origin,
            shader_rev,
            shader_src,
            use_mesh3d,
        ) = {
            let Ok(mut session) = self.session.lock() else {
                return;
            };
            session.advance_clock();
            let cam = session.camera(aspect);
            let batch = session.extract_batch(&cam);
            let current_rev = self.resources.as_ref().map_or(0, |r| r.shader_revision);
            let shader_src = if session.shader_valid && session.shader_revision != current_rev {
                Some(session.active_shader_source().to_owned())
            } else {
                None
            };
            (
                cam,
                session.sim_time,
                batch,
                session.show_grid,
                session.show_target,
                session.evaluated_entities(),
                session.show_terrain,
                session.current_terrain_blocks(),
                session.current_solids(),
                session.emitter_origin(),
                session.shader_revision,
                shader_src,
                session.active_shader.is_none() && session.render_style == RenderStyle::Mesh3d,
            )
        };

        let needs_rebuild = self
            .resources
            .as_ref()
            .is_none_or(|r| r.format != frame.format());
        if needs_rebuild {
            let initial_src = shader_src.as_deref().unwrap_or(DEFAULT_BILLBOARD_WGSL);
            self.resources = Some(Self::build_resources(
                frame.device(),
                frame.format(),
                width,
                height,
                initial_src,
                shader_rev,
            ));
        } else if let Some(res) = self.resources.as_mut() {
            if res.depth_size != (width, height) {
                res.depth_view = Self::create_depth_view(frame.device(), width, height);
                res.depth_size = (width, height);
            }
            if let Some(src) = shader_src.as_deref() {
                // Hot-reload custom WGSL inside an RAII validation scope so bad user edits cannot crash GPU.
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
                res.shader_revision = shader_rev;
            }
        }

        let Some(res) = &self.resources else {
            return;
        };

        let cam_uniform = pack_camera_uniform(&camera, sim_time);
        frame
            .queue()
            .write_buffer(&res.camera_buf, 0, bytemuck::bytes_of(&cam_uniform));

        // Build camera-relative analytical grid, SDF colliders, emitter gizmo, and entity crosshairs
        self.line_scratch.clear();
        build_scene_lines(
            &mut self.line_scratch,
            &camera,
            &SceneOverlays {
                show_grid,
                show_target,
                entities: &entities,
                show_terrain,
                blocks: &blocks,
                solids: &solids,
                emitter_origin,
            },
        );
        let line_count = self.line_scratch.len().min(MAX_LINE_VERTICES);
        if line_count > 0 {
            frame.queue().write_buffer(
                &res.line_buf,
                0,
                bytemuck::cast_slice(&self.line_scratch[..line_count]),
            );
        }

        // Partition instances:
        //   - When using built-in renderer: solid bullets go to DanmakuCore 3D instanced mesh buckets,
        //     while capsule beams & 3D oriented rings go to the volumetric billboard pass.
        //   - When using a custom user `.wgsl`: all instances go to `billboard_pipeline`.
        self.ordered_instances.clear();
        for b in &mut self.mesh_buckets {
            b.clear();
        }
        let src = &batch.instances[..batch.instances.len().min(MAX_INSTANCES)];
        let mut mesh_draw_ranges: [(u32, u32); BulletMeshKind::COUNT] =
            [(0, 0); BulletMeshKind::COUNT];
        let billboard_start: u32;

        if use_mesh3d {
            for &inst in src {
                if inst.shape_extent[3] <= 0.0
                    && let Some(kind) =
                        BulletMeshKind::from_atlas((inst.material_meta[2] + 0.5).max(0.0) as u32)
                {
                    self.mesh_buckets[kind as usize].push(inst);
                }
            }
            for kind in BulletMeshKind::all() {
                let start = self.ordered_instances.len() as u32;
                let bucket = &self.mesh_buckets[kind as usize];
                self.ordered_instances.extend_from_slice(bucket);
                mesh_draw_ranges[kind as usize] = (start, bucket.len() as u32);
            }
            billboard_start = self.ordered_instances.len() as u32;
            // Non-mesh billboards (loose lasers, energy rings, volumetric beams)
            for &inst in src {
                let is_mesh = inst.shape_extent[3] <= 0.0
                    && BulletMeshKind::from_atlas((inst.material_meta[2] + 0.5).max(0.0) as u32)
                        .is_some();
                if !is_mesh && !is_volumetric_beam(&inst) && !is_oriented_ring(&inst) {
                    self.ordered_instances.push(inst);
                }
            }
            for &inst in src {
                if is_volumetric_beam(&inst) {
                    self.ordered_instances.push(inst);
                }
            }
            for &inst in src {
                if is_oriented_ring(&inst) {
                    self.ordered_instances.push(inst);
                }
            }
        } else {
            billboard_start = 0;
            for &inst in src {
                if !is_volumetric_beam(&inst) && !is_oriented_ring(&inst) {
                    self.ordered_instances.push(inst);
                }
            }
            for &inst in src {
                if is_volumetric_beam(&inst) {
                    self.ordered_instances.push(inst);
                }
            }
            for &inst in src {
                if is_oriented_ring(&inst) {
                    self.ordered_instances.push(inst);
                }
            }
        }

        let inst_count = self.ordered_instances.len();
        let billboard_count = (inst_count as u32).saturating_sub(billboard_start);
        if inst_count > 0 {
            frame.queue().write_buffer(
                &res.instance_buf,
                0,
                bytemuck::cast_slice(&self.ordered_instances),
            );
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

        // Pass 1 & 2: DanmakuCore 3D instanced dual-shell bullets (opaque depth-writing core + additive Fresnel aura)
        if use_mesh3d && billboard_start > 0 {
            rpass.set_bind_group(0, &res.camera_bind_group, &[]);
            rpass.set_vertex_buffer(0, res.instance_buf.slice(..));
            rpass.set_vertex_buffer(1, res.mesh_vb.slice(..));
            rpass.set_index_buffer(res.mesh_ib.slice(..), wgpu::IndexFormat::Uint32);

            rpass.set_pipeline(&res.mesh_core_pipeline);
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

            rpass.set_pipeline(&res.mesh_shell_pipeline);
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

        // Pass 3: Volumetric 3D capsule beams, loose lasers, 3D oriented rings (or custom user WGSL)
        if billboard_count > 0 {
            rpass.set_pipeline(&res.billboard_pipeline);
            rpass.set_bind_group(0, &res.camera_bind_group, &[]);
            rpass.set_vertex_buffer(0, res.instance_buf.slice(..));
            rpass.draw(0..6, billboard_start..(billboard_start + billboard_count));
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

fn push_line(
    out: &mut Vec<LineVertex>,
    cam: &CameraSnapshot,
    a: [f64; 3],
    b: [f64; 3],
    color: [f32; 4],
) {
    if out.len() + 2 > MAX_LINE_VERTICES {
        return;
    }
    let pa = [
        (a[0] - cam.position.x) as f32,
        (a[1] - cam.position.y) as f32,
        (a[2] - cam.position.z) as f32,
    ];
    let pb = [
        (b[0] - cam.position.x) as f32,
        (b[1] - cam.position.y) as f32,
        (b[2] - cam.position.z) as f32,
    ];
    out.push(LineVertex { pos: pa, color });
    out.push(LineVertex { pos: pb, color });
}

struct SceneOverlays<'a> {
    show_grid: bool,
    show_target: bool,
    entities: &'a [(String, [f64; 3])],
    show_terrain: bool,
    blocks: &'a [[i32; 3]],
    solids: &'a [(String, AnalyticSolid)],
    emitter_origin: [f64; 3],
}

fn push_box_wireframe(
    out: &mut Vec<LineVertex>,
    cam: &CameraSnapshot,
    min: [f64; 3],
    max: [f64; 3],
    col: [f32; 4],
) {
    let [x0, y0, z0] = min;
    let [x1, y1, z1] = max;
    let edges = [
        ([x0, y0, z0], [x1, y0, z0]),
        ([x1, y0, z0], [x1, y0, z1]),
        ([x1, y0, z1], [x0, y0, z1]),
        ([x0, y0, z1], [x0, y0, z0]),
        ([x0, y1, z0], [x1, y1, z0]),
        ([x1, y1, z0], [x1, y1, z1]),
        ([x1, y1, z1], [x0, y1, z1]),
        ([x0, y1, z1], [x0, y1, z0]),
        ([x0, y0, z0], [x0, y1, z0]),
        ([x1, y0, z0], [x1, y1, z0]),
        ([x1, y0, z1], [x1, y1, z1]),
        ([x0, y0, z1], [x0, y1, z1]),
    ];
    for (a, b) in edges {
        push_line(out, cam, a, b, col);
    }
}

fn push_ring_wireframe(
    out: &mut Vec<LineVertex>,
    cam: &CameraSnapshot,
    center: [f64; 3],
    u: [f64; 3],
    v: [f64; 3],
    radius: f64,
    col: [f32; 4],
) {
    const SEGS: usize = 20;
    for i in 0..SEGS {
        let a0 = (i as f64 / SEGS as f64) * std::f64::consts::TAU;
        let a1 = ((i + 1) as f64 / SEGS as f64) * std::f64::consts::TAU;
        let p0 = [
            center[0] + radius * (a0.cos() * u[0] + a0.sin() * v[0]),
            center[1] + radius * (a0.cos() * u[1] + a0.sin() * v[1]),
            center[2] + radius * (a0.cos() * u[2] + a0.sin() * v[2]),
        ];
        let p1 = [
            center[0] + radius * (a1.cos() * u[0] + a1.sin() * v[0]),
            center[1] + radius * (a1.cos() * u[1] + a1.sin() * v[1]),
            center[2] + radius * (a1.cos() * u[2] + a1.sin() * v[2]),
        ];
        push_line(out, cam, p0, p1, col);
    }
}

fn build_scene_lines(
    out: &mut Vec<LineVertex>,
    cam: &CameraSnapshot,
    overlays: &SceneOverlays<'_>,
) {
    // 1. Subtle architectural ground grid on y = 0
    if overlays.show_grid {
        for i in -8..=8 {
            let f = i as f64;
            let col = if i == 0 {
                [0.65, 0.72, 0.84, 0.22]
            } else {
                [0.55, 0.62, 0.74, 0.08]
            };
            push_line(out, cam, [f, 0.0, -8.0], [f, 0.0, 8.0], col);
            push_line(out, cam, [-8.0, 0.0, f], [8.0, 0.0, f], col);
        }
    }

    // 2. Active spell emitter origin core gizmo
    {
        let [ox, oy, oz] = overlays.emitter_origin;
        let col = [0.76, 0.88, 1.0, 0.72];
        let s = 0.28;
        push_line(out, cam, [ox - s, oy, oz], [ox + s, oy, oz], col);
        push_line(out, cam, [ox, oy - s, oz], [ox, oy + s, oz], col);
        push_line(out, cam, [ox, oy, oz - s], [ox, oy, oz + s], col);
    }

    // 3. Universal SDF Colliders (Analytic Solids + Voxel Terrain)
    if overlays.show_terrain {
        let solid_col = [0.45, 0.85, 0.98, 0.58];
        for (_, solid) in overlays.solids {
            match *solid {
                AnalyticSolid::Box { min, max } => {
                    push_box_wireframe(
                        out,
                        cam,
                        [min.x, min.y, min.z],
                        [max.x, max.y, max.z],
                        solid_col,
                    );
                }
                AnalyticSolid::Sphere { center, radius } => {
                    let c = [center.x, center.y, center.z];
                    push_ring_wireframe(out, cam, c, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], radius, solid_col);
                    push_ring_wireframe(out, cam, c, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], radius, solid_col);
                    push_ring_wireframe(out, cam, c, [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], radius, solid_col);
                }
                AnalyticSolid::Capsule { a, b, radius } => {
                    let pa = [a.x, a.y, a.z];
                    let pb = [b.x, b.y, b.z];
                    let dx = pb[0] - pa[0];
                    let dy = pb[1] - pa[1];
                    let dz = pb[2] - pa[2];
                    let len = (dx * dx + dy * dy + dz * dz).sqrt();
                    if len <= 1e-6 {
                        push_ring_wireframe(out, cam, pa, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], radius, solid_col);
                    } else {
                        let axis = [dx / len, dy / len, dz / len];
                        let up = if axis[1].abs() < 0.9 {
                            [0.0, 1.0, 0.0]
                        } else {
                            [1.0, 0.0, 0.0]
                        };
                        let ux = axis[1] * up[2] - axis[2] * up[1];
                        let uy = axis[2] * up[0] - axis[0] * up[2];
                        let uz = axis[0] * up[1] - axis[1] * up[0];
                        let u_len = (ux * ux + uy * uy + uz * uz).sqrt().max(1e-6);
                        let u = [ux / u_len, uy / u_len, uz / u_len];
                        let v = [
                            axis[1] * u[2] - axis[2] * u[1],
                            axis[2] * u[0] - axis[0] * u[2],
                            axis[0] * u[1] - axis[1] * u[0],
                        ];
                        push_ring_wireframe(out, cam, pa, u, v, radius, solid_col);
                        push_ring_wireframe(out, cam, pb, u, v, radius, solid_col);
                        for dir in [u, [-u[0], -u[1], -u[2]], v, [-v[0], -v[1], -v[2]]] {
                            let p0 = [pa[0] + radius * dir[0], pa[1] + radius * dir[1], pa[2] + radius * dir[2]];
                            let p1 = [pb[0] + radius * dir[0], pb[1] + radius * dir[1], pb[2] + radius * dir[2]];
                            push_line(out, cam, p0, p1, solid_col);
                        }
                    }
                }
                AnalyticSolid::Plane { .. } => {}
            }
        }

        let vox_col = [0.66, 0.78, 0.98, 0.45];
        for &[vx, vy, vz] in overlays.blocks {
            let x0 = vx as f64;
            let y0 = vy as f64;
            let z0 = vz as f64;
            push_box_wireframe(out, cam, [x0, y0, z0], [x0 + 1.0, y0 + 1.0, z0 + 1.0], vox_col);
        }
    }

    // 4. Programmable World Entities (`player_0`, etc.) 3D crosshair gizmos + drop lines
    if overlays.show_target {
        let col = [0.66, 0.78, 0.98, 0.92];
        let drop_col = [0.66, 0.78, 0.98, 0.28];
        let s = 0.55;
        for (_, target_pose) in overlays.entities {
            let [tx, ty, tz] = *target_pose;
            push_line(out, cam, [tx - s, ty, tz], [tx + s, ty, tz], col);
            push_line(out, cam, [tx, ty - s, tz], [tx, ty + s, tz], col);
            push_line(out, cam, [tx, ty, tz - s], [tx, ty, tz + s], col);
            push_line(out, cam, [tx, 0.0, tz], [tx, ty, tz], drop_col);
        }
    }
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
