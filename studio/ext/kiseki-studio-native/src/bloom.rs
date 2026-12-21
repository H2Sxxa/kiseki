//! HDR `Rgba16Float` offscreen target + 4-level Dual-Kawase GPU Bloom + Filmic Tone Mapping.

use bytemuck::{Pod, Zeroable};
use nsh_gpu::wgpu;

/// Offscreen HDR color format shared by all scene pipelines (linear, unclamped luminance).
pub const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

const BLOOM_LEVELS: usize = 4;
const BLOOM_WGSL: &str = include_str!("../shaders/bloom.wgsl");

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BloomUniform {
    params: [f32; 4],
}

struct MipLevel {
    width: u32,
    height: u32,
    view: wgpu::TextureView,
}

/// Manages the HDR offscreen render target, 4-level Dual-Kawase bloom pyramid, and tone-map composite.
pub struct HdrBloomPost {
    size: (u32, u32),
    target_format: wgpu::TextureFormat,
    sampler: wgpu::Sampler,
    bgl: wgpu::BindGroupLayout,
    prefilter_pipeline: wgpu::RenderPipeline,
    downsample_pipeline: wgpu::RenderPipeline,
    upsample_pipeline: wgpu::RenderPipeline,
    composite_pipeline: wgpu::RenderPipeline,
    hdr_view: wgpu::TextureView,
    mips: Vec<MipLevel>,
    pass_uniforms: Vec<wgpu::Buffer>,
    prefilter_bg: wgpu::BindGroup,
    down_bgs: Vec<wgpu::BindGroup>,
    up_bgs: Vec<wgpu::BindGroup>,
    composite_bg: wgpu::BindGroup,
}

impl HdrBloomPost {
    /// Creates the HDR render target, bloom pyramid, and fullscreen post-process pipelines.
    pub fn new(
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kiseki-hdr-bloom-wgsl"),
            source: wgpu::ShaderSource::Wgsl(BLOOM_WGSL.into()),
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("kiseki-bloom-linear-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("kiseki-bloom-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("kiseki-bloom-layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });

        let additive_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        };

        let make_pipe = |label: &str, fs_entry: &str, format: wgpu::TextureFormat, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_fullscreen"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs_entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };

        let prefilter_pipeline = make_pipe("kiseki-bloom-prefilter", "fs_prefilter", HDR_FORMAT, None);
        let downsample_pipeline =
            make_pipe("kiseki-bloom-downsample", "fs_downsample", HDR_FORMAT, None);
        let upsample_pipeline = make_pipe(
            "kiseki-bloom-upsample",
            "fs_upsample",
            HDR_FORMAT,
            Some(additive_blend),
        );
        let composite_pipeline =
            make_pipe("kiseki-bloom-composite", "fs_composite", target_format, None);

        // Allocate 1 uniform buffer per pass: 1 prefilter + (L-1) down + (L-1) up + 1 composite.
        let total_passes = 2 + 2 * (BLOOM_LEVELS - 1);
        let pass_uniforms: Vec<wgpu::Buffer> = (0..total_passes)
            .map(|i| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(&format!("kiseki-bloom-u-{i}")),
                    size: size_of::<BloomUniform>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            })
            .collect();

        let (hdr_view, mips, prefilter_bg, down_bgs, up_bgs, composite_bg) =
            Self::build_targets(device, &bgl, &sampler, &pass_uniforms, width, height);

        Self {
            size: (width.max(1), height.max(1)),
            target_format,
            sampler,
            bgl,
            prefilter_pipeline,
            downsample_pipeline,
            upsample_pipeline,
            composite_pipeline,
            hdr_view,
            mips,
            pass_uniforms,
            prefilter_bg,
            down_bgs,
            up_bgs,
            composite_bg,
        }
    }

    /// Returns the HDR offscreen texture view that scene passes render into.
    pub fn hdr_view(&self) -> &wgpu::TextureView {
        &self.hdr_view
    }

    /// Resizes the HDR target and bloom mip chain if the viewport dimensions changed.
    pub fn resize_if_needed(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let next = (width.max(1), height.max(1));
        if self.size == next {
            return;
        }
        let (hdr_view, mips, prefilter_bg, down_bgs, up_bgs, composite_bg) =
            Self::build_targets(device, &self.bgl, &self.sampler, &self.pass_uniforms, next.0, next.1);
        self.size = next;
        self.hdr_view = hdr_view;
        self.mips = mips;
        self.prefilter_bg = prefilter_bg;
        self.down_bgs = down_bgs;
        self.up_bgs = up_bgs;
        self.composite_bg = composite_bg;
    }

    /// Uploads texel-step uniforms for every Dual-Kawase bloom pass.
    pub fn upload_uniforms(&self, queue: &wgpu::Queue) {
        let mut u_idx = 0usize;
        let write_u = |idx: usize, params: [f32; 4]| {
            queue.write_buffer(
                &self.pass_uniforms[idx],
                0,
                bytemuck::bytes_of(&BloomUniform { params }),
            );
        };

        // High threshold (1.35) + tight knee (0.30) keeps normal bullets & grid razor-sharp;
        // only true HDR over-bright cores and crossing laser intersections enter Bloom.
        write_u(
            u_idx,
            [1.0 / self.size.0 as f32, 1.0 / self.size.1 as f32, 1.35, 0.30],
        );
        u_idx += 1;
        for i in 0..(BLOOM_LEVELS - 1) {
            let src = &self.mips[i];
            write_u(u_idx, [1.0 / src.width as f32, 1.0 / src.height as f32, 0.0, 0.0]);
            u_idx += 1;
        }
        for i in (1..BLOOM_LEVELS).rev() {
            let src = &self.mips[i];
            write_u(
                u_idx,
                [0.5 / src.width as f32, 0.5 / src.height as f32, 0.0, 0.0],
            );
            u_idx += 1;
        }
        let encode_srgb = if self.target_format.is_srgb() { 0.0 } else { 1.0 };
        write_u(u_idx, [0.0, 0.0, 0.16, encode_srgb]);
    }

    /// Encodes the Dual-Kawase bloom chain and tone-maps `hdr_view + bloom` into `swapchain_view`.
    pub fn encode(&self, encoder: &mut wgpu::CommandEncoder, swapchain_view: &wgpu::TextureView) {

        // 1. Prefilter
        Self::run_pass(
            encoder,
            "kiseki-bloom-prefilter-pass",
            &self.mips[0].view,
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            &self.prefilter_pipeline,
            &self.prefilter_bg,
        );
        // 2. Downsample chain
        for (i, bg) in self.down_bgs.iter().enumerate() {
            Self::run_pass(
                encoder,
                "kiseki-bloom-down-pass",
                &self.mips[i + 1].view,
                wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                &self.downsample_pipeline,
                bg,
            );
        }
        // 3. Upsample additive chain (3->2, 2->1, 1->0)
        for (step, bg) in self.up_bgs.iter().enumerate() {
            let dst_idx = (BLOOM_LEVELS - 2) - step;
            Self::run_pass(
                encoder,
                "kiseki-bloom-up-pass",
                &self.mips[dst_idx].view,
                wgpu::LoadOp::Load,
                &self.upsample_pipeline,
                bg,
            );
        }
        // 4. Composite HDR + Bloom -> swapchain target
        Self::run_pass(
            encoder,
            "kiseki-bloom-composite-pass",
            swapchain_view,
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            &self.composite_pipeline,
            &self.composite_bg,
        );
    }

    fn run_pass(
        encoder: &mut wgpu::CommandEncoder,
        label: &str,
        target: &wgpu::TextureView,
        load: wgpu::LoadOp<wgpu::Color>,
        pipeline: &wgpu::RenderPipeline,
        bg: &wgpu::BindGroup,
    ) {
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(label),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rpass.set_pipeline(pipeline);
        rpass.set_bind_group(0, bg, &[]);
        rpass.draw(0..3, 0..1);
    }

    fn create_hdr_tex(device: &wgpu::Device, label: &str, width: u32, height: u32) -> wgpu::TextureView {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        tex.create_view(&wgpu::TextureViewDescriptor::default())
    }

    fn make_bg(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        uniform: &wgpu::Buffer,
        src: &wgpu::TextureView,
        aux: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("kiseki-bloom-bg"),
            layout: bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(src),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(aux),
                },
            ],
        })
    }

    fn build_targets(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        pass_uniforms: &[wgpu::Buffer],
        width: u32,
        height: u32,
    ) -> (
        wgpu::TextureView,
        Vec<MipLevel>,
        wgpu::BindGroup,
        Vec<wgpu::BindGroup>,
        Vec<wgpu::BindGroup>,
        wgpu::BindGroup,
    ) {
        let hdr_view = Self::create_hdr_tex(device, "kiseki-hdr-scene", width, height);
        let mut mips = Vec::with_capacity(BLOOM_LEVELS);
        let mut mw = (width / 2).max(1);
        let mut mh = (height / 2).max(1);
        for level in 0..BLOOM_LEVELS {
            let view = Self::create_hdr_tex(device, &format!("kiseki-bloom-mip-{level}"), mw, mh);
            mips.push(MipLevel {
                width: mw,
                height: mh,
                view,
            });
            mw = (mw / 2).max(1);
            mh = (mh / 2).max(1);
        }

        let mut u = 0usize;
        let prefilter_bg = Self::make_bg(device, bgl, sampler, &pass_uniforms[u], &hdr_view, &hdr_view);
        u += 1;
        let mut down_bgs = Vec::with_capacity(BLOOM_LEVELS - 1);
        for i in 0..(BLOOM_LEVELS - 1) {
            down_bgs.push(Self::make_bg(
                device,
                bgl,
                sampler,
                &pass_uniforms[u],
                &mips[i].view,
                &mips[i].view,
            ));
            u += 1;
        }
        let mut up_bgs = Vec::with_capacity(BLOOM_LEVELS - 1);
        for i in (1..BLOOM_LEVELS).rev() {
            up_bgs.push(Self::make_bg(
                device,
                bgl,
                sampler,
                &pass_uniforms[u],
                &mips[i].view,
                &mips[i].view,
            ));
            u += 1;
        }
        let composite_bg =
            Self::make_bg(device, bgl, sampler, &pass_uniforms[u], &hdr_view, &mips[0].view);

        (hdr_view, mips, prefilter_bg, down_bgs, up_bgs, composite_bg)
    }
}
