//! Custom `wgpu` 3D analytical danmaku viewport implementing [`nsh_gpu::GpuRenderer`].
//!
//! Runs on `nsh-gpu`'s dedicated render thread without blocking the UI thread,
//! rendering live `kiseki-render` `ExportBatch` billboards alongside the analytical
//! world grid, SDF voxel barrier wireframe, and homing target (`player_0`) gizmo.

use std::time::Instant;

use bytemuck::{Pod, Zeroable};
use kiseki_render::{CameraSnapshot, ExportInstanceAbi};
use nsh_gpu::wgpu::util::DeviceExt;
use nsh_gpu::{GpuContext, GpuFrame, GpuRenderer, wgpu};

use crate::session::SharedSession;

const MAX_INSTANCES: usize = 65_536;
const MAX_LINE_VERTICES: usize = 2048;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CameraUniform {
    view_proj: [[f32; 4]; 4],
    cam_right: [f32; 4],
    cam_up: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LineVertex {
    pos: [f32; 3],
    color: [f32; 4],
}

const BILLBOARD_WGSL: &str = r#"
struct CameraUniform {
    view_proj: mat4x4<f32>,
    cam_right: vec4<f32>,
    cam_up: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u_camera: CameraUniform;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) emissive: f32,
};

@vertex
fn vs_main(
    @builtin(vertex_index) vid: u32,
    @location(0) pos_radius: vec4<f32>,
    @location(1) color_rgba: vec4<f32>,
    @location(2) material_meta: vec4<f32>,
    @location(3) _params: vec4<f32>,
) -> VsOut {
    var quad = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let uv = quad[vid];
    let radius = max(pos_radius.w, 0.14) * 1.85;
    let world_rel = pos_radius.xyz
        + u_camera.cam_right.xyz * (uv.x * radius)
        + u_camera.cam_up.xyz * (uv.y * radius);

    var out: VsOut;
    out.clip_pos = u_camera.view_proj * vec4<f32>(world_rel, 1.0);
    out.local_uv = uv;
    out.color = color_rgba;
    out.emissive = material_meta.x;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let r2 = dot(in.local_uv, in.local_uv);
    if (r2 > 1.0) {
        discard;
    }
    let core = exp(-r2 * 6.5);
    let halo = exp(-r2 * 2.2) * 0.42;
    let rgb = in.color.rgb * (halo + core * max(in.emissive, 1.2)) + vec3<f32>(core * 0.72);
    let alpha = clamp((core + halo) * in.color.a, 0.0, 1.0);
    // Premultiplied alpha sRGB output as required by nsh-gpu.
    return vec4<f32>(rgb * alpha, alpha);
}
"#;

const LINE_WGSL: &str = r#"
struct CameraUniform {
    view_proj: mat4x4<f32>,
    cam_right: vec4<f32>,
    cam_up: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u_camera: CameraUniform;

struct LineOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_line(
    @location(0) pos_rel: vec3<f32>,
    @location(1) color: vec4<f32>,
) -> LineOut {
    var out: LineOut;
    out.clip_pos = u_camera.view_proj * vec4<f32>(pos_rel, 1.0);
    out.color = color;
    return out;
}

@fragment
fn fs_line(in: LineOut) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color.rgb * in.color.a, in.color.a);
}
"#;

struct GpuResources {
    format: wgpu::TextureFormat,
    camera_buf: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    billboard_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    instance_buf: wgpu::Buffer,
    line_buf: wgpu::Buffer,
}

/// Live `wgpu` 3D viewport renderer bound to `nsh`'s [`nsh_core::element::GpuView`].
pub struct KisekiViewportRenderer {
    session: SharedSession,
    resources: Option<GpuResources>,
    last_frame: Instant,
    line_scratch: Vec<LineVertex>,
}

impl KisekiViewportRenderer {
    /// Creates a new viewport renderer reading from the shared studio simulation session.
    pub fn new(session: SharedSession) -> Self {
        Self {
            session,
            resources: None,
            last_frame: Instant::now(),
            line_scratch: Vec::with_capacity(MAX_LINE_VERTICES),
        }
    }

    fn build_resources(device: &wgpu::Device, format: wgpu::TextureFormat) -> GpuResources {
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
                visibility: wgpu::ShaderStages::VERTEX,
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

        let billboard_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kiseki-studio-billboard-wgsl"),
            source: wgpu::ShaderSource::Wgsl(BILLBOARD_WGSL.into()),
        });

        // Direct zero-copy mapping of ExportInstanceAbi (64 bytes: 4 x vec4<f32>).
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
            ],
        };

        let billboard_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("kiseki-studio-billboard-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &billboard_shader,
                entry_point: Some("vs_main"),
                buffers: &[instance_layout],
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
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let line_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kiseki-studio-line-wgsl"),
            source: wgpu::ShaderSource::Wgsl(LINE_WGSL.into()),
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
                buffers: &[line_layout],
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
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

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
            camera_buf,
            camera_bind_group,
            billboard_pipeline,
            line_pipeline,
            instance_buf,
            line_buf,
        }
    }
}

impl GpuRenderer for KisekiViewportRenderer {
    fn prepare(&mut self, _cx: &GpuContext<'_>) {
        self.last_frame = Instant::now();
    }

    fn animating(&self) -> bool {
        true
    }

    fn render(&mut self, frame: &mut GpuFrame<'_>) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f64().min(0.05);
        self.last_frame = now;

        let width = frame.width().max(1);
        let height = frame.height().max(1);
        let aspect = width as f64 / height as f64;

        let needs_rebuild = self
            .resources
            .as_ref()
            .is_none_or(|r| r.format != frame.format());
        if needs_rebuild {
            self.resources = Some(Self::build_resources(frame.device(), frame.format()));
        }

        let (camera, batch, show_target, target_pose, show_terrain, blocks) = {
            let Ok(mut session) = self.session.lock() else {
                return;
            };
            if session.playing {
                let dur = session.telemetry.duration.max(1.0);
                session.sim_time = (session.sim_time + dt) % dur;
                session.orbit_yaw += dt * 0.14;
            }
            let cam = session.camera(aspect);
            let batch = session.extract_batch(&cam);
            (
                cam,
                batch,
                session.show_target,
                session.primary_target_pose(),
                session.show_terrain,
                session.current_terrain_blocks(),
            )
        };

        let Some(res) = &self.resources else {
            return;
        };

        let cam_uniform = pack_camera_uniform(&camera);
        frame
            .queue()
            .write_buffer(&res.camera_buf, 0, bytemuck::bytes_of(&cam_uniform));

        // Build camera-relative analytical grid, SDF voxel barrier, and target crosshair
        self.line_scratch.clear();
        build_scene_lines(
            &mut self.line_scratch,
            &camera,
            show_target,
            target_pose,
            show_terrain,
            &blocks,
        );
        let line_count = self.line_scratch.len().min(MAX_LINE_VERTICES);
        if line_count > 0 {
            frame.queue().write_buffer(
                &res.line_buf,
                0,
                bytemuck::cast_slice(&self.line_scratch[..line_count]),
            );
        }

        let inst_count = batch.instances.len().min(MAX_INSTANCES);
        if inst_count > 0 {
            frame.queue().write_buffer(
                &res.instance_buf,
                0,
                bytemuck::cast_slice(&batch.instances[..inst_count]),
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
                depth_stencil_attachment: None,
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

        if inst_count > 0 {
            rpass.set_pipeline(&res.billboard_pipeline);
            rpass.set_bind_group(0, &res.camera_bind_group, &[]);
            rpass.set_vertex_buffer(0, res.instance_buf.slice(..));
            rpass.draw(0..6, 0..inst_count as u32);
        }
    }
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

fn build_scene_lines(
    out: &mut Vec<LineVertex>,
    cam: &CameraSnapshot,
    show_target: bool,
    target_pose: [f64; 3],
    show_terrain: bool,
    blocks: &[[i32; 3]],
) {
    // 1. Subtle architectural ground grid on y = 0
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

    // 2. Voxel SDF Barrier wireframe cubes
    if show_terrain {
        let col = [0.66, 0.78, 0.98, 0.45];
        for &[vx, vy, vz] in blocks {
            let x0 = vx as f64;
            let y0 = vy as f64;
            let z0 = vz as f64;
            let x1 = x0 + 1.0;
            let y1 = y0 + 1.0;
            let z1 = z0 + 1.0;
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
    }

    // 3. Homing Target (`player_0`) 3D crosshair gizmo + ground drop line
    if show_target {
        let [tx, ty, tz] = target_pose;
        let col = [0.66, 0.78, 0.98, 0.92];
        let s = 0.55;
        push_line(out, cam, [tx - s, ty, tz], [tx + s, ty, tz], col);
        push_line(out, cam, [tx, ty - s, tz], [tx, ty + s, tz], col);
        push_line(out, cam, [tx, ty, tz - s], [tx, ty, tz + s], col);
        push_line(out, cam, [tx, 0.0, tz], [tx, ty, tz], [0.66, 0.78, 0.98, 0.28]);
    }
}

fn pack_camera_uniform(camera: &CameraSnapshot) -> CameraUniform {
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
        cam_right: [r.x as f32, r.y as f32, r.z as f32, 0.0],
        cam_up: [u.x as f32, u.y as f32, u.z as f32, 0.0],
    }
}
