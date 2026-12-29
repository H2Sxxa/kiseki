//! Custom PNG texture decoding and GPU proxy rendering (`billboard`, `quad`, `sphere`).
//!
//! Works identically on Desktop (filesystem) and Web/WASM (virtual workspace), with zero
//! dependency on model formats or optional WebGPU texture-array extensions.

use std::io::Cursor;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use nsh_gpu::wgpu;
use nsh_gpu::wgpu::util::DeviceExt;

use crate::bloom::HDR_FORMAT;
use crate::directives::TextureCarrier;
use crate::viewport::DEPTH_FORMAT;

/// First `atlas_id` reserved for Studio `// @texture` custom assets (built-ins occupy `0..=18`).
pub const CUSTOM_TEXTURE_ATLAS_BASE: u32 = 32;

/// Maximum simultaneous custom `@texture` bindings per active `.dmk` file.
pub const MAX_CUSTOM_TEXTURES: usize = 32;

const TEXTURED_WGSL: &str = include_str!("../shaders/textured.wgsl");

/// Decoded RGBA8 custom texture asset owned by [`crate::session::StudioSession`].
#[derive(Clone, Debug)]
pub struct CustomTextureAsset {
    /// Assigned Studio `atlas_id` (`>= CUSTOM_TEXTURE_ATLAS_BASE`).
    pub atlas_id: u32,
    /// Geometric proxy carrier (`billboard`, `quad`, or `sphere`).
    pub carrier: TextureCarrier,
    /// Texture width in pixels.
    pub width: u32,
    /// Texture height in pixels.
    pub height: u32,
    /// Tightly packed RGBA8 pixel data (`width * height * 4` bytes).
    pub rgba: Arc<[u8]>,
}

/// Decodes raw PNG bytes into tightly packed RGBA8 pixel data.
pub fn decode_png_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|err| format!("invalid PNG header: {err}"))?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|err| format!("failed to decode PNG frame: {err}"))?;
    let src = &buf[..info.buffer_size()];
    let pixel_count = (info.width as usize)
        .checked_mul(info.height as usize)
        .ok_or_else(|| "PNG dimensions overflow".to_owned())?;
    let rgba = match info.color_type {
        png::ColorType::Rgba => src.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity(pixel_count * 4);
            for chunk in src.chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(pixel_count * 4);
            for &g in src {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity(pixel_count * 4);
            for chunk in src.chunks_exact(2) {
                out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            out
        }
        other => return Err(format!("unsupported PNG color type: {other:?}")),
    };
    Ok((info.width, info.height, rgba))
}

/// Encodes raw bytes as standard Base64 (used on Web/WASM when restoring deleted PNG assets).
#[cfg(target_arch = "wasm32")]
pub fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = if chunk.len() > 1 { chunk[1] } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] } else { 0 };
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(b2 & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Decodes standard Base64 (ignoring ASCII whitespace) into raw bytes.
pub fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity((input.len() / 4) * 3);
    let mut vals = [0u8; 4];
    let mut count = 0usize;
    let mut pad = 0usize;

    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            vals[count] = 0;
            count += 1;
            pad += 1;
        } else {
            if pad > 0 {
                return Err("unexpected data after base64 padding".to_owned());
            }
            let v = match b {
                b'A'..=b'Z' => b - b'A',
                b'a'..=b'z' => b - b'a' + 26,
                b'0'..=b'9' => b - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return Err(format!("invalid base64 byte: 0x{b:02x}")),
            };
            vals[count] = v;
            count += 1;
        }
        if count == 4 {
            out.push((vals[0] << 2) | (vals[1] >> 4));
            if pad < 2 {
                out.push((vals[1] << 4) | (vals[2] >> 2));
            }
            if pad == 0 {
                out.push((vals[2] << 6) | vals[3]);
            }
            count = 0;
            pad = 0;
        }
    }
    if count != 0 {
        return Err("truncated base64 input".to_owned());
    }
    Ok(out)
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TexturedVertex {
    pos: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
}

struct GpuTextureSlot {
    atlas_id: u32,
    carrier: TextureCarrier,
    bind_group: wgpu::BindGroup,
}

/// GPU pipelines, UV-mapped proxy geometry, and uploaded PNG textures for `// @texture` previews.
pub(crate) struct TexturedRenderer {
    tex_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    billboard_pipeline: wgpu::RenderPipeline,
    quad_pipeline: wgpu::RenderPipeline,
    sphere_pipeline: wgpu::RenderPipeline,
    quad_vb: wgpu::Buffer,
    quad_ib: wgpu::Buffer,
    sphere_vb: wgpu::Buffer,
    sphere_ib: wgpu::Buffer,
    sphere_index_count: u32,
    synced_revision: u64,
    slots: Vec<GpuTextureSlot>,
}

impl TexturedRenderer {
    pub fn new(
        device: &wgpu::Device,
        camera_bgl: &wgpu::BindGroupLayout,
        instance_layout: wgpu::VertexBufferLayout<'static>,
    ) -> Self {
        let tex_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("kiseki-studio-custom-tex-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("kiseki-studio-custom-tex-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("kiseki-studio-textured-pipeline-layout"),
            bind_group_layouts: &[Some(camera_bgl), Some(&tex_bgl)],
            immediate_size: 0,
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kiseki-studio-textured-wgsl"),
            source: wgpu::ShaderSource::Wgsl(TEXTURED_WGSL.into()),
        });

        let billboard_pipeline = build_textured_pipeline(
            device,
            &pipeline_layout,
            &shader,
            instance_layout.clone(),
            "vs_billboard",
            "fs_textured_alpha",
            false,
        );
        let quad_pipeline = build_textured_pipeline(
            device,
            &pipeline_layout,
            &shader,
            instance_layout.clone(),
            "vs_quad",
            "fs_textured_alpha",
            false,
        );
        let sphere_pipeline = build_textured_pipeline(
            device,
            &pipeline_layout,
            &shader,
            instance_layout,
            "vs_sphere",
            "fs_textured_sphere",
            true,
        );

        let (quad_verts, quad_inds) = build_unit_quad();
        let quad_vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("kiseki-studio-tex-quad-vb"),
            contents: bytemuck::cast_slice(&quad_verts),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let quad_ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("kiseki-studio-tex-quad-ib"),
            contents: bytemuck::cast_slice(&quad_inds),
            usage: wgpu::BufferUsages::INDEX,
        });

        let (sphere_verts, sphere_inds) = build_uv_sphere(32, 20);
        let sphere_index_count = sphere_inds.len() as u32;
        let sphere_vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("kiseki-studio-tex-sphere-vb"),
            contents: bytemuck::cast_slice(&sphere_verts),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let sphere_ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("kiseki-studio-tex-sphere-ib"),
            contents: bytemuck::cast_slice(&sphere_inds),
            usage: wgpu::BufferUsages::INDEX,
        });

        Self {
            tex_bgl,
            sampler,
            billboard_pipeline,
            quad_pipeline,
            sphere_pipeline,
            quad_vb,
            quad_ib,
            sphere_vb,
            sphere_ib,
            sphere_index_count,
            synced_revision: 0,
            slots: Vec::new(),
        }
    }

    /// Re-uploads GPU textures when `revision` changes.
    pub fn sync(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        revision: u64,
        assets: &[CustomTextureAsset],
    ) {
        if self.synced_revision == revision {
            return;
        }
        self.slots.clear();
        for asset in assets {
            let size = wgpu::Extent3d {
                width: asset.width.max(1),
                height: asset.height.max(1),
                depth_or_array_layers: 1,
            };
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("kiseki-studio-custom-tex"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &asset.rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(asset.width * 4),
                    rows_per_image: Some(asset.height),
                },
                size,
            );
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("kiseki-studio-custom-tex-bg"),
                layout: &self.tex_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            self.slots.push(GpuTextureSlot {
                atlas_id: asset.atlas_id,
                carrier: asset.carrier,
                bind_group,
            });
        }
        self.synced_revision = revision;
    }

    /// Encodes textured proxy draw calls.
    ///
    /// Draws opaque depth-writing `Sphere` carriers first so they occlude alpha-blended
    /// `Quad` and `Billboard` carriers behind them.
    pub fn encode_passes<'a>(
        &'a self,
        rpass: &mut wgpu::RenderPass<'a>,
        camera_bg: &'a wgpu::BindGroup,
        instance_buf: &'a wgpu::Buffer,
        ranges: &[(u32, u32, u32)],
    ) {
        if self.slots.is_empty() || ranges.is_empty() {
            return;
        }
        rpass.set_bind_group(0, camera_bg, &[]);
        rpass.set_vertex_buffer(0, instance_buf.slice(..));

        // Pass 1: depth-writing spheres
        for &(atlas_id, inst_start, count) in ranges {
            if count == 0 {
                continue;
            }
            let Some(slot) = self
                .slots
                .iter()
                .find(|s| s.atlas_id == atlas_id && s.carrier == TextureCarrier::Sphere)
            else {
                continue;
            };
            rpass.set_pipeline(&self.sphere_pipeline);
            rpass.set_bind_group(1, &slot.bind_group, &[]);
            rpass.set_vertex_buffer(1, self.sphere_vb.slice(..));
            rpass.set_index_buffer(self.sphere_ib.slice(..), wgpu::IndexFormat::Uint32);
            rpass.draw_indexed(0..self.sphere_index_count, 0, inst_start..(inst_start + count));
        }

        // Pass 2: alpha-blended quads & billboards
        for &(atlas_id, inst_start, count) in ranges {
            if count == 0 {
                continue;
            }
            let Some(slot) = self
                .slots
                .iter()
                .find(|s| s.atlas_id == atlas_id && s.carrier != TextureCarrier::Sphere)
            else {
                continue;
            };
            let pipeline = match slot.carrier {
                TextureCarrier::Billboard => &self.billboard_pipeline,
                TextureCarrier::Quad => &self.quad_pipeline,
                TextureCarrier::Sphere => continue,
            };
            rpass.set_pipeline(pipeline);
            rpass.set_bind_group(1, &slot.bind_group, &[]);
            rpass.set_vertex_buffer(1, self.quad_vb.slice(..));
            rpass.set_index_buffer(self.quad_ib.slice(..), wgpu::IndexFormat::Uint32);
            rpass.draw_indexed(0..6, 0, inst_start..(inst_start + count));
        }
    }
}

fn build_textured_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    instance_layout: wgpu::VertexBufferLayout<'static>,
    vs_entry: &str,
    fs_entry: &str,
    depth_write_enabled: bool,
) -> wgpu::RenderPipeline {
    let vertex_layout = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<TexturedVertex>() as wgpu::BufferAddress,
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
            wgpu::VertexAttribute {
                offset: 24,
                shader_location: 7,
                format: wgpu::VertexFormat::Float32x2,
            },
        ],
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("kiseki-studio-textured-pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vs_entry),
            buffers: &[Some(instance_layout), Some(vertex_layout)],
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

fn build_unit_quad() -> ([TexturedVertex; 4], [u32; 6]) {
    let verts = [
        TexturedVertex {
            pos: [-1.0, -1.0, 0.0],
            normal: [0.0, 0.0, 1.0],
            uv: [0.0, 1.0],
        },
        TexturedVertex {
            pos: [1.0, -1.0, 0.0],
            normal: [0.0, 0.0, 1.0],
            uv: [1.0, 1.0],
        },
        TexturedVertex {
            pos: [1.0, 1.0, 0.0],
            normal: [0.0, 0.0, 1.0],
            uv: [1.0, 0.0],
        },
        TexturedVertex {
            pos: [-1.0, 1.0, 0.0],
            normal: [0.0, 0.0, 1.0],
            uv: [0.0, 0.0],
        },
    ];
    let inds = [0, 1, 2, 0, 2, 3];
    (verts, inds)
}

fn build_uv_sphere(lon_segments: u32, lat_segments: u32) -> (Vec<TexturedVertex>, Vec<u32>) {
    use std::f32::consts::{PI, TAU};

    let mut verts = Vec::with_capacity(((lat_segments + 1) * (lon_segments + 1)) as usize);
    let mut inds = Vec::with_capacity((lat_segments * lon_segments * 6) as usize);

    for iy in 0..=lat_segments {
        let v = iy as f32 / lat_segments as f32;
        let phi = v * PI;
        let (sin_p, cos_p) = phi.sin_cos();
        for ix in 0..=lon_segments {
            let u = ix as f32 / lon_segments as f32;
            let theta = u * TAU;
            let (sin_t, cos_t) = theta.sin_cos();
            let x = sin_p * cos_t;
            let y = cos_p;
            let z = sin_p * sin_t;
            verts.push(TexturedVertex {
                pos: [x, y, z],
                normal: [x, y, z],
                uv: [u, v],
            });
        }
    }

    let stride = lon_segments + 1;
    for iy in 0..lat_segments {
        for ix in 0..lon_segments {
            let a = iy * stride + ix;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            inds.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    (verts, inds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_base64_roundtrip() {
        assert_eq!(decode_base64("SGVsbG8=").as_deref(), Ok(b"Hello".as_slice()));
        assert_eq!(decode_base64("aGk=").as_deref(), Ok(b"hi".as_slice()));
        assert_eq!(decode_base64("YWJj").as_deref(), Ok(b"abc".as_slice()));
    }

    #[test]
    fn decodes_minimal_rgba_png() {
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 2, 2);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().expect("header");
            let pixels = [
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 128,
            ];
            writer.write_image_data(&pixels).expect("data");
        }
        let (w, h, rgba) = decode_png_rgba(&png_bytes).expect("decode");
        assert_eq!((w, h), (2, 2));
        assert_eq!(rgba.len(), 16);
        assert_eq!(&rgba[0..4], &[255, 0, 0, 255]);
    }
}
