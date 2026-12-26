//! Instanced GPU Textured Icon Quad Renderer (`Texture2dArray` of 64×64 RGBA8 app icons).
//! Renders crisp, anti-aliased squircle-masked app icons over Liquid Glass in both live and headless modes.

use bytemuck::{Pod, Zeroable};

pub const ICON_TEX_SIZE: u32 = 64;
pub const MAX_ICON_LAYERS: u32 = 64;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct IconGlobals {
    resolution: [f32; 2],
    _pad: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct IconQuad {
    /// `[x, y, width, height]` in pixels (top-left origin)
    pub rect: [f32; 4],
    /// `[corner_radius, layer_index, opacity, sheen]`
    pub params: [f32; 4],
}

impl IconQuad {
    pub fn new(x: f32, y: f32, size: f32, radius: f32, layer: u32, sheen: f32) -> Self {
        Self {
            rect: [x, y, size, size],
            params: [radius, layer as f32, 1.0, sheen],
        }
    }
}

pub struct IconRenderer {
    pipeline: wgpu::RenderPipeline,
    globals_buf: wgpu::Buffer,
    icon_tex: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    instance_buf: wgpu::Buffer,
    max_instances: usize,
    next_layer: u32,
}

impl IconRenderer {
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("icon_quad_wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/icon.wgsl").into()),
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("icon_linear_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let icon_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("icon_array_tex"),
            size: wgpu::Extent3d {
                width: ICON_TEX_SIZE,
                height: ICON_TEX_SIZE,
                depth_or_array_layers: MAX_ICON_LAYERS,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        let icon_view = icon_tex.create_view(&wgpu::TextureViewDescriptor {
            label: Some("icon_array_view"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            base_array_layer: 0,
            array_layer_count: Some(MAX_ICON_LAYERS),
            ..Default::default()
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("icon_quad_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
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
                        view_dimension: wgpu::TextureViewDimension::D2Array,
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
            ],
        });

        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("icon_quad_pl"),
            bind_group_layouts: &[&bgl],
            push_constant_ranges: &[],
        });

        let instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<IconQuad>() as wgpu::BufferAddress,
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
            ],
        };

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("icon_quad_pipeline"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_icon_quad"),
                buffers: &[instance_layout],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_icon_quad"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let globals_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("icon_globals_buf"),
            size: std::mem::size_of::<IconGlobals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("icon_quad_bg"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&icon_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        let max_instances = 64;
        let instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("icon_instance_buf"),
            size: (max_instances * std::mem::size_of::<IconQuad>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            pipeline,
            globals_buf,
            icon_tex,
            bind_group,
            instance_buf,
            max_instances,
            next_layer: 0,
        }
    }

    /// Upload a `64×64` RGBA8 icon into the next available texture array layer and return its layer ID.
    pub fn upload_icon(&mut self, queue: &wgpu::Queue, rgba64: &[u8]) -> u32 {
        let expected = (ICON_TEX_SIZE * ICON_TEX_SIZE * 4) as usize;
        let layer = self.next_layer.min(MAX_ICON_LAYERS - 1);
        if self.next_layer + 1 < MAX_ICON_LAYERS {
            self.next_layer += 1;
        }
        if rgba64.len() >= expected {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.icon_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &rgba64[..expected],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(ICON_TEX_SIZE * 4),
                    rows_per_image: Some(ICON_TEX_SIZE),
                },
                wgpu::Extent3d {
                    width: ICON_TEX_SIZE,
                    height: ICON_TEX_SIZE,
                    depth_or_array_layers: 1,
                },
            );
        }
        layer
    }

    pub fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        target_view: &wgpu::TextureView,
        width: u32,
        height: u32,
        icons: &[IconQuad],
    ) {
        if icons.is_empty() {
            return;
        }
        let count = icons.len().min(self.max_instances);
        let globals = IconGlobals {
            resolution: [width as f32, height as f32],
            _pad: [0.0, 0.0],
        };
        queue.write_buffer(&self.globals_buf, 0, bytemuck::bytes_of(&globals));
        queue.write_buffer(
            &self.instance_buf,
            0,
            bytemuck::cast_slice(&icons[..count]),
        );

        let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("icon_quad_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            ..Default::default()
        });
        rp.set_pipeline(&self.pipeline);
        rp.set_bind_group(0, &self.bind_group, &[]);
        rp.set_vertex_buffer(0, self.instance_buf.slice(..));
        rp.draw(0..6, 0..count as u32);
    }
}
