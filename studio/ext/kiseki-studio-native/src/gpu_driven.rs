//! GPU-Driven closed-form trajectory evaluation, frustum/LOD culling, bucket compaction,
//! 3D basis precomputation, and `draw_indexed_indirect` / `draw_indirect` dispatch.

use bytemuck::{Pod, Zeroable};
use kiseki_render::{CameraSnapshot, ExportInstanceAbi, GpuSegmentAbi, LodThresholds};
use nsh_gpu::wgpu;

use crate::mesh3d::{BulletMeshKind, MeshRange};

/// WGSL source for the 4-pass GPU-driven compute pipeline.
pub const GPU_DRIVEN_WGSL: &str = include_str!("../shaders/gpu_driven.wgsl");

/// Maximum GPU-resident immutable trajectory segments (uploaded once per spell compile).
pub const MAX_GPU_SEGMENTS: usize = 131_072;

/// Total compaction buckets: `BulletMeshKind::COUNT` 3D meshes + 3 billboard sub-buckets.
const NUM_BUCKETS: usize = BulletMeshKind::COUNT + 3;

/// Number of `u32` elements in `indirect_args` (`15 * 5` indexed + `4` non-indexed).
const INDIRECT_U32_COUNT: usize = BulletMeshKind::COUNT * 5 + 4;

/// Byte offset of the billboard `DrawIndirectArgs` inside `indirect_args`.
pub const BILLBOARD_INDIRECT_OFFSET: u64 = (BulletMeshKind::COUNT * 5 * size_of::<u32>()) as u64;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct EvalUniform {
    cam_pos_time: [f32; 4],
    cam_right_flags: [f32; 4],
    cam_up_count: [f32; 4],
    frustum: [[f32; 4]; 6],
    lod_meta: [f32; 4],
    mesh_first: [[u32; 4]; 4],
    mesh_count: [[u32; 4]; 4],
}

/// GPU-driven compute pipeline owning the resident segment buffer, compaction scratch,
/// and `DrawIndexedIndirect` / `DrawIndirect` argument buffer.
pub struct GpuDrivenPipeline {
    eval_uniform_buf: wgpu::Buffer,
    segments_buf: wgpu::Buffer,
    source_instances_buf: wgpu::Buffer,
    pub indirect_buf: wgpu::Buffer,
    clear_pipeline: wgpu::ComputePipeline,
    eval_pipeline: wgpu::ComputePipeline,
    prefix_pipeline: wgpu::ComputePipeline,
    scatter_pipeline: wgpu::ComputePipeline,
    bind_group: wgpu::BindGroup,
    max_instances: u32,
    segment_capacity: usize,
    uploaded_segment_rev: u64,
    uploaded_segment_count: u32,
    mesh_first: [[u32; 4]; 4],
    mesh_count: [[u32; 4]; 4],
}

impl GpuDrivenPipeline {
    /// Checks whether the active `wgpu::Device` supports the 6-storage-buffer GPU-driven pipeline.
    pub fn is_supported(device: &wgpu::Device, max_instances: usize) -> bool {
        let limits = device.limits();
        let inst_bytes = (max_instances * size_of::<ExportInstanceAbi>()) as u64;
        let staging_bytes = (max_instances * (size_of::<ExportInstanceAbi>() + 16)) as u64;
        !matches!(device.adapter_info().backend, wgpu::Backend::Gl)
            && limits.max_storage_buffers_per_shader_stage >= 6
            && limits.max_storage_buffer_binding_size >= staging_bytes.max(inst_bytes)
            && limits.max_compute_invocations_per_workgroup >= 64
            && limits.max_compute_workgroup_size_x >= 64
            && limits.max_compute_workgroups_per_dimension >= MAX_GPU_SEGMENTS.div_ceil(64) as u32
    }

    /// Creates the GPU-driven compute pipelines and storage buffers bound to `out_instance_buf`.
    pub fn new(
        device: &wgpu::Device,
        out_instance_buf: &wgpu::Buffer,
        max_instances: usize,
        max_segments: usize,
        mesh_ranges: &[MeshRange; BulletMeshKind::COUNT],
    ) -> Self {
        let limits = device.limits();
        let max_seg_by_limit =
            (limits.max_storage_buffer_binding_size as usize) / size_of::<GpuSegmentAbi>();
        let segment_capacity = max_segments.min(MAX_GPU_SEGMENTS).min(max_seg_by_limit).max(64);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kiseki-gpu-driven-wgsl"),
            source: wgpu::ShaderSource::Wgsl(GPU_DRIVEN_WGSL.into()),
        });

        let eval_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kiseki-gpu-eval-uniform"),
            size: size_of::<EvalUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let segments_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kiseki-gpu-segments"),
            size: (segment_capacity * size_of::<GpuSegmentAbi>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let source_instances_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kiseki-gpu-source-instances"),
            size: (max_instances * size_of::<ExportInstanceAbi>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let staging_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kiseki-gpu-staging-instances"),
            size: (max_instances * (size_of::<ExportInstanceAbi>() + 16)) as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let counters_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kiseki-gpu-dispatch-counters"),
            size: ((4 + NUM_BUCKETS * 3) * size_of::<u32>()) as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let indirect_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kiseki-gpu-indirect-args"),
            size: (INDIRECT_U32_COUNT * size_of::<u32>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT,
            mapped_at_creation: false,
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("kiseki-gpu-driven-bgl"),
            entries: &[
                bgl_entry(0, wgpu::BufferBindingType::Uniform),
                bgl_entry(1, wgpu::BufferBindingType::Storage { read_only: true }),
                bgl_entry(2, wgpu::BufferBindingType::Storage { read_only: true }),
                bgl_entry(3, wgpu::BufferBindingType::Storage { read_only: false }),
                bgl_entry(4, wgpu::BufferBindingType::Storage { read_only: false }),
                bgl_entry(5, wgpu::BufferBindingType::Storage { read_only: false }),
                bgl_entry(6, wgpu::BufferBindingType::Storage { read_only: false }),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("kiseki-gpu-driven-layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });

        let make_cp = |label: &str, entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let clear_pipeline = make_cp("kiseki-gpu-clear", "clear_counters");
        let eval_pipeline = make_cp("kiseki-gpu-eval-cull", "eval_and_cull");
        let prefix_pipeline = make_cp("kiseki-gpu-prefix-indirect", "prefix_sum_and_indirect");
        let scatter_pipeline = make_cp("kiseki-gpu-scatter-basis", "scatter_and_basis");

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("kiseki-gpu-driven-bg"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: eval_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: segments_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: source_instances_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: staging_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: out_instance_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: counters_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: indirect_buf.as_entire_binding(),
                },
            ],
        });

        let mut mesh_first = [[0u32; 4]; 4];
        let mut mesh_count = [[0u32; 4]; 4];
        for (idx, r) in mesh_ranges.iter().enumerate() {
            mesh_first[idx / 4][idx % 4] = r.first_index;
            mesh_count[idx / 4][idx % 4] = r.index_count;
        }

        Self {
            eval_uniform_buf,
            segments_buf,
            source_instances_buf,
            indirect_buf,
            clear_pipeline,
            eval_pipeline,
            prefix_pipeline,
            scatter_pipeline,
            bind_group,
            max_instances: max_instances as u32,
            segment_capacity,
            uploaded_segment_rev: 0,
            uploaded_segment_count: 0,
            mesh_first,
            mesh_count,
        }
    }

    /// Returns whether `revision` is already uploaded into the GPU-resident segment buffer.
    pub fn has_segments_for(&self, revision: u64) -> bool {
        self.uploaded_segment_rev == revision
    }

    /// Uploads immutable closed-form segments once per spell revision.
    pub fn upload_segments(&mut self, queue: &wgpu::Queue, revision: u64, segs: &[GpuSegmentAbi]) {
        let count = segs.len().min(self.segment_capacity);
        if count > 0 {
            queue.write_buffer(&self.segments_buf, 0, bytemuck::cast_slice(&segs[..count]));
        }
        self.uploaded_segment_rev = revision;
        self.uploaded_segment_count = count as u32;
    }

    /// Uploads the per-frame evaluation uniform for Path A (GPU-resident segments) and returns
    /// the segment count to pass to [`Self::encode_dispatch`].
    pub fn prepare_segments(
        &self,
        queue: &wgpu::Queue,
        camera: &CameraSnapshot,
        lod: &LodThresholds,
        sim_time: f64,
        use_mesh3d: bool,
    ) -> u32 {
        self.write_eval_uniform(
            queue,
            camera,
            lod,
            sim_time,
            use_mesh3d,
            true,
            self.uploaded_segment_count,
        );
        self.uploaded_segment_count
    }

    /// Uploads CPU-extracted instances and the per-frame evaluation uniform for Path B,
    /// returning the instance count to pass to [`Self::encode_dispatch`].
    pub fn prepare_instances(
        &self,
        queue: &wgpu::Queue,
        camera: &CameraSnapshot,
        lod: &LodThresholds,
        sim_time: f64,
        use_mesh3d: bool,
        src: &[ExportInstanceAbi],
    ) -> u32 {
        let count = src.len().min(self.max_instances as usize);
        if count > 0 {
            queue.write_buffer(
                &self.source_instances_buf,
                0,
                bytemuck::cast_slice(&src[..count]),
            );
        }
        self.write_eval_uniform(
            queue,
            camera,
            lod,
            sim_time,
            use_mesh3d,
            false,
            count as u32,
        );
        count as u32
    }

    /// Encodes the 4-pass GPU-driven compute pipeline (`clear -> eval/cull -> prefix/indirect -> scatter/basis`).
    pub fn encode_dispatch(&self, encoder: &mut wgpu::CommandEncoder, input_count: u32) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("kiseki-gpu-driven-compute"),
            timestamp_writes: None,
        });
        pass.set_bind_group(0, &self.bind_group, &[]);

        pass.set_pipeline(&self.clear_pipeline);
        pass.dispatch_workgroups(1, 1, 1);

        if input_count > 0 {
            let groups = input_count.div_ceil(64);
            pass.set_pipeline(&self.eval_pipeline);
            pass.dispatch_workgroups(groups, 1, 1);
        }

        pass.set_pipeline(&self.prefix_pipeline);
        pass.dispatch_workgroups(1, 1, 1);

        if input_count > 0 {
            let scatter_groups = input_count.min(self.max_instances).div_ceil(64);
            pass.set_pipeline(&self.scatter_pipeline);
            pass.dispatch_workgroups(scatter_groups, 1, 1);
        }
    }

    fn write_eval_uniform(
        &self,
        queue: &wgpu::Queue,
        camera: &CameraSnapshot,
        lod: &LodThresholds,
        sim_time: f64,
        use_mesh3d: bool,
        input_is_segments: bool,
        input_count: u32,
    ) {
        let cam_pos = camera.position;
        let planes = camera_relative_frustum_planes(camera);

        // Angular-size LOD: downgrade 3D point bullets to billboards only when their projected
        // angular radius (`bound_r / dist`) falls below 0.0025 rad (~5 px diameter at 1080p),
        // keeping large orbs/stars 3D across the full Studio view distance.
        const BILLBOARD_MIN_ANGULAR_RADIUS: f32 = 0.0025;
        let billboard_min_ang_sq = BILLBOARD_MIN_ANGULAR_RADIUS * BILLBOARD_MIN_ANGULAR_RADIUS;
        let max_dist_sq = (lod.low_max_dist * lod.low_max_dist) as f32;

        let uniform = EvalUniform {
            cam_pos_time: [
                cam_pos.x as f32,
                cam_pos.y as f32,
                cam_pos.z as f32,
                sim_time as f32,
            ],
            cam_right_flags: [
                camera.right.x as f32,
                camera.right.y as f32,
                camera.right.z as f32,
                if use_mesh3d { 1.0 } else { 0.0 },
            ],
            cam_up_count: [
                camera.up.x as f32,
                camera.up.y as f32,
                camera.up.z as f32,
                input_count as f32,
            ],
            frustum: planes,
            lod_meta: [
                billboard_min_ang_sq,
                max_dist_sq,
                if input_is_segments { 1.0 } else { 0.0 },
                self.max_instances as f32,
            ],
            mesh_first: self.mesh_first,
            mesh_count: self.mesh_count,
        };
        queue.write_buffer(&self.eval_uniform_buf, 0, bytemuck::bytes_of(&uniform));
    }
}

fn camera_relative_frustum_planes(cam: &CameraSnapshot) -> [[f32; 4]; 6] {
    let f = [cam.forward.x, cam.forward.y, cam.forward.z];
    let r = [cam.right.x, cam.right.y, cam.right.z];
    let u = [cam.up.x, cam.up.y, cam.up.z];
    let half_v = (cam.fov_y_rad * 0.5).tan();
    let half_h = half_v * cam.aspect.max(0.01);

    let norm = |v: [f64; 3]| -> [f32; 3] {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
        [(v[0] / l) as f32, (v[1] / l) as f32, (v[2] / l) as f32]
    };
    let add = |a: [f64; 3], b: [f64; 3], s: f64| [a[0] + b[0] * s, a[1] + b[1] * s, a[2] + b[2] * s];

    // Inward-pointing camera-relative planes: `dot(n, rel_pos) + d >= -radius`.
    let n_near = norm(f);
    let n_far = [-n_near[0], -n_near[1], -n_near[2]];
    let n_left = norm(add(r, f, half_h));
    let n_right = norm(add([-r[0], -r[1], -r[2]], f, half_h));
    let n_bottom = norm(add(u, f, half_v));
    let n_top = norm(add([-u[0], -u[1], -u[2]], f, half_v));

    [
        [n_near[0], n_near[1], n_near[2], -(cam.near as f32)],
        [n_far[0], n_far[1], n_far[2], cam.far as f32],
        [n_left[0], n_left[1], n_left[2], 0.0],
        [n_right[0], n_right[1], n_right[2], 0.0],
        [n_bottom[0], n_bottom[1], n_bottom[2], 0.0],
        [n_top[0], n_top[1], n_top[2], 0.0],
    ]
}

fn bgl_entry(binding: u32, ty: wgpu::BufferBindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}
