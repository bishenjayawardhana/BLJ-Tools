//! GPU Liquid Glass Pipeline (wgpu — DX12/Vulkan on Windows)
//! Runs Dual Kawase Blur -> Liquid Glass Optics (SDF Squircle + Snell Refraction + Cauchy Dispersion + Fresnel Specular + APCA Tint).
//! Supports both headless offscreen snapshots (for automated QA) and real-time windowed rendering.

use bytemuck::{Pod, Zeroable};

use crate::apca::AdaptiveStyle;
use crate::config::{GlassParams, LauncherMode};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BlurUniforms {
    texel_size: [f32; 2],
    offset: f32,
    _pad: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GlassUniforms {
    resolution: [f32; 2],
    cursor: [f32; 2],
    panel1_rect: [f32; 4],
    panel2_rect: [f32; 4],
    panel3_rect: [f32; 4],
    ior: f32,
    dispersion: f32,
    blur_strength: f32,
    bevel_width: f32,
    corner_radius: f32,
    vibrancy: f32,
    specular_strength: f32,
    refraction_strength: f32,
    tint_rgba: [f32; 4],
    ink_rgb: [f32; 4],
    show_backdrop: f32,
    time_secs: f32,
    _pad0: f32,
    _pad1: f32,
}

/// Compute normalized [x0, y0, x1, y1] region and pixel rects for the active launcher mode.
/// Delegates to `LauncherLayout` so all glass panels, icons, quads, and text stay unified.
pub fn panel_rects_with_results(
    width: u32,
    height: u32,
    mode: LauncherMode,
    result_rows: usize,
) -> ([f32; 4], [f32; 4], [f32; 4]) {
    let layout = crate::layout::LauncherLayout::compute(
        width,
        height,
        mode,
        result_rows,
        5,
        true,
        false,
        None,
    );
    (layout.panel1_rect, layout.panel2_rect, layout.apca_region)
}

pub fn panel_rects(width: u32, height: u32, mode: LauncherMode) -> ([f32; 4], [f32; 4], [f32; 4]) {
    panel_rects_with_results(width, height, mode, 0)
}

pub struct LiquidGlassPipeline {
    width: u32,
    height: u32,
    backdrop_tex: wgpu::Texture,
    backdrop_view: wgpu::TextureView,
    blur_tex_a: wgpu::Texture,
    blur_view_a: wgpu::TextureView,
    blur_tex_b: wgpu::Texture,
    blur_view_b: wgpu::TextureView,
    sampler: wgpu::Sampler,
    blur_bgl: wgpu::BindGroupLayout,
    blur_pipeline: wgpu::RenderPipeline,
    blur_uniform_buf_1: wgpu::Buffer,
    blur_uniform_buf_2: wgpu::Buffer,
    optics_bgl: wgpu::BindGroupLayout,
    optics_pipeline: wgpu::RenderPipeline,
    optics_uniform_buf: wgpu::Buffer,
    bg_blur_pass1: wgpu::BindGroup,
    bg_blur_pass2: wgpu::BindGroup,
    bg_optics: wgpu::BindGroup,
}

impl LiquidGlassPipeline {
    pub fn new(
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        let width = width.max(64);
        let height = height.max(64);

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("glass_linear_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let blur_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kawase_wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/kawase.wgsl").into()),
        });
        let optics_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("optics_wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/optics.wgsl").into()),
        });

        let blur_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blur_bgl"),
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
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let blur_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("blur_pl"),
            bind_group_layouts: &[&blur_bgl],
            push_constant_ranges: &[],
        });

        let blur_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("kawase_blur_pipeline"),
            layout: Some(&blur_pl),
            vertex: wgpu::VertexState {
                module: &blur_shader,
                entry_point: Some("vs_fullscreen"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &blur_shader,
                entry_point: Some("fs_kawase_blur"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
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

        let optics_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("optics_bgl"),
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
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let optics_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("optics_pl"),
            bind_group_layouts: &[&optics_bgl],
            push_constant_ranges: &[],
        });

        let optics_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("liquid_glass_optics_pipeline"),
            layout: Some(&optics_pl),
            vertex: wgpu::VertexState {
                module: &optics_shader,
                entry_point: Some("vs_fullscreen"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &optics_shader,
                entry_point: Some("fs_liquid_glass"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: None,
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

        let blur_uniform_buf_1 = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("blur_u1"),
            size: std::mem::size_of::<BlurUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let blur_uniform_buf_2 = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("blur_u2"),
            size: std::mem::size_of::<BlurUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let optics_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("optics_u"),
            size: std::mem::size_of::<GlassUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let (
            backdrop_tex,
            backdrop_view,
            blur_tex_a,
            blur_view_a,
            blur_tex_b,
            blur_view_b,
            bg_blur_pass1,
            bg_blur_pass2,
            bg_optics,
        ) = Self::create_size_dependent(
            device,
            width,
            height,
            &sampler,
            &blur_bgl,
            &optics_bgl,
            &blur_uniform_buf_1,
            &blur_uniform_buf_2,
            &optics_uniform_buf,
        );

        Self {
            width,
            height,
            backdrop_tex,
            backdrop_view,
            blur_tex_a,
            blur_view_a,
            blur_tex_b,
            blur_view_b,
            sampler,
            blur_bgl,
            blur_pipeline,
            blur_uniform_buf_1,
            blur_uniform_buf_2,
            optics_bgl,
            optics_pipeline,
            optics_uniform_buf,
            bg_blur_pass1,
            bg_blur_pass2,
            bg_optics,
        }
    }

    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn create_size_dependent(
        device: &wgpu::Device,
        width: u32,
        height: u32,
        sampler: &wgpu::Sampler,
        blur_bgl: &wgpu::BindGroupLayout,
        optics_bgl: &wgpu::BindGroupLayout,
        blur_u1: &wgpu::Buffer,
        blur_u2: &wgpu::Buffer,
        optics_u: &wgpu::Buffer,
    ) -> (
        wgpu::Texture,
        wgpu::TextureView,
        wgpu::Texture,
        wgpu::TextureView,
        wgpu::Texture,
        wgpu::TextureView,
        wgpu::BindGroup,
        wgpu::BindGroup,
        wgpu::BindGroup,
    ) {
        let backdrop_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("backdrop_tex"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let backdrop_view = backdrop_tex.create_view(&Default::default());

        // Half-resolution blur targets keep GPU memory & frame time tiny!
        let bw = (width / 2).max(32);
        let bh = (height / 2).max(32);
        let make_blur_tex = |label| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: bw,
                    height: bh,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
        };
        let blur_tex_a = make_blur_tex("blur_tex_a");
        let blur_view_a = blur_tex_a.create_view(&Default::default());
        let blur_tex_b = make_blur_tex("blur_tex_b");
        let blur_view_b = blur_tex_b.create_view(&Default::default());

        let bg_blur_pass1 = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg_blur_1"),
            layout: blur_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&backdrop_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: blur_u1.as_entire_binding(),
                },
            ],
        });
        let bg_blur_pass2 = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg_blur_2"),
            layout: blur_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&blur_view_a),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: blur_u2.as_entire_binding(),
                },
            ],
        });
        let bg_optics = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg_optics"),
            layout: optics_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&backdrop_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&blur_view_b),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: optics_u.as_entire_binding(),
                },
            ],
        });

        (
            backdrop_tex,
            backdrop_view,
            blur_tex_a,
            blur_view_a,
            blur_tex_b,
            blur_view_b,
            bg_blur_pass1,
            bg_blur_pass2,
            bg_optics,
        )
    }

    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let width = width.max(64);
        let height = height.max(64);
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;
        let (bt, bv, ba, bva, bb, bvb, bg1, bg2, bgo) = Self::create_size_dependent(
            device,
            width,
            height,
            &self.sampler,
            &self.blur_bgl,
            &self.optics_bgl,
            &self.blur_uniform_buf_1,
            &self.blur_uniform_buf_2,
            &self.optics_uniform_buf,
        );
        self.backdrop_tex = bt;
        self.backdrop_view = bv;
        self.blur_tex_a = ba;
        self.blur_view_a = bva;
        self.blur_tex_b = bb;
        self.blur_view_b = bvb;
        self.bg_blur_pass1 = bg1;
        self.bg_blur_pass2 = bg2;
        self.bg_optics = bgo;
    }

    pub fn upload_backdrop(&self, queue: &wgpu::Queue, rgba: &[u8]) {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.backdrop_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(self.width * 4),
                rows_per_image: Some(self.height),
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        target_view: &wgpu::TextureView,
        params: &GlassParams,
        adaptive: &AdaptiveStyle,
        mode: LauncherMode,
        result_rows: usize,
        cursor: [f32; 2],
        show_backdrop: bool,
        time_secs: f32,
    ) {
        let layout = crate::layout::LauncherLayout::compute(
            self.width,
            self.height,
            mode,
            result_rows,
            5,
            true,
            false,
            None,
        );
        self.render_panels(
            encoder,
            queue,
            target_view,
            params,
            adaptive,
            layout.panel1_rect,
            layout.panel2_rect,
            layout.panel3_rect,
            cursor,
            show_backdrop,
            time_secs,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_panels(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        target_view: &wgpu::TextureView,
        params: &GlassParams,
        adaptive: &AdaptiveStyle,
        panel1_rect: [f32; 4],
        panel2_rect: [f32; 4],
        panel3_rect: [f32; 4],
        cursor: [f32; 2],
        show_backdrop: bool,
        time_secs: f32,
    ) {
        let bw = (self.width / 2).max(32) as f32;
        let bh = (self.height / 2).max(32) as f32;

        // Dual-Kawase blur uniforms scaled by adaptive effective_blur
        let blur_scale = 1.0 + adaptive.effective_blur * 4.5;
        let u1 = BlurUniforms {
            texel_size: [1.0 / self.width as f32, 1.0 / self.height as f32],
            offset: blur_scale,
            _pad: 0.0,
        };
        let u2 = BlurUniforms {
            texel_size: [1.0 / bw, 1.0 / bh],
            offset: blur_scale * 1.65,
            _pad: 0.0,
        };
        queue.write_buffer(&self.blur_uniform_buf_1, 0, bytemuck::bytes_of(&u1));
        queue.write_buffer(&self.blur_uniform_buf_2, 0, bytemuck::bytes_of(&u2));

        let optics_u = GlassUniforms {
            resolution: [self.width as f32, self.height as f32],
            cursor,
            panel1_rect,
            panel2_rect,
            panel3_rect,
            ior: params.ior,
            dispersion: params.dispersion,
            blur_strength: adaptive.effective_blur,
            bevel_width: params.bevel_width,
            corner_radius: params.corner_radius,
            vibrancy: params.vibrancy,
            specular_strength: params.specular_strength,
            refraction_strength: params.refraction_strength,
            tint_rgba: adaptive.tint_rgba,
            ink_rgb: [
                adaptive.ink_rgb[0],
                adaptive.ink_rgb[1],
                adaptive.ink_rgb[2],
                1.0,
            ],
            show_backdrop: if show_backdrop { 1.0 } else { 0.0 },
            time_secs,
            _pad0: 0.0,
            _pad1: 0.0,
        };
        queue.write_buffer(&self.optics_uniform_buf, 0, bytemuck::bytes_of(&optics_u));

        // Pass 1: Kawase blur into half-res A
        {
            let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("kawase_pass_1"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.blur_view_a,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            rp.set_pipeline(&self.blur_pipeline);
            rp.set_bind_group(0, &self.bg_blur_pass1, &[]);
            rp.draw(0..3, 0..1);
        }

        // Pass 2: Kawase blur A -> half-res B
        {
            let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("kawase_pass_2"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.blur_view_b,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            rp.set_pipeline(&self.blur_pipeline);
            rp.set_bind_group(0, &self.bg_blur_pass2, &[]);
            rp.draw(0..3, 0..1);
        }

        // Pass 3: Liquid Glass Optics -> Target
        {
            let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("liquid_glass_optics_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            rp.set_pipeline(&self.optics_pipeline);
            rp.set_bind_group(0, &self.bg_optics, &[]);
            rp.draw(0..3, 0..1);
        }
    }
}

/// Read back an offscreen `Rgba8Unorm` texture on an existing `wgpu::Device` & `Queue`.
pub fn readback_texture_rgba8(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    mut encoder: wgpu::CommandEncoder,
) -> Result<Vec<u8>, String> {
    let unpadded_bpr = width * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded_bpr = unpadded_bpr.div_ceil(align) * align;

    let readback_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback_buf"),
        size: (padded_bpr * height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback_buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_bpr),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );

    queue.submit(Some(encoder.finish()));

    let slice = readback_buf.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    device.poll(wgpu::Maintain::Wait);
    rx.recv()
        .map_err(|e| format!("Readback recv failed: {e}"))?
        .map_err(|e| format!("Buffer map failed: {e}"))?;

    let mapped = slice.get_mapped_range();
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for row in 0..height as usize {
        let start = row * padded_bpr as usize;
        pixels.extend_from_slice(&mapped[start..start + unpadded_bpr as usize]);
    }
    drop(mapped);
    readback_buf.unmap();
    Ok(pixels)
}

/// Full 5-pass headless snapshot renderer:
/// Runs Dual-Kawase blur -> 3-panel Liquid Glass Optics -> `UiQuadRenderer` -> custom `post_ui`
/// closure (for `IconRenderer` + `glyphon::TextRenderer`).
#[allow(clippy::too_many_arguments)]
pub fn render_headless_snapshot_ex<F>(
    width: u32,
    height: u32,
    backdrop_rgba: &[u8],
    params: &GlassParams,
    adaptive: &AdaptiveStyle,
    panel1_rect: [f32; 4],
    panel2_rect: [f32; 4],
    panel3_rect: [f32; 4],
    cursor: [f32; 2],
    quads: &[crate::ui_renderer::UiQuad],
    post_ui: F,
) -> Result<Vec<u8>, String>
where
    F: FnOnce(
        &wgpu::Device,
        &wgpu::Queue,
        &mut wgpu::CommandEncoder,
        &wgpu::TextureView,
        wgpu::TextureFormat,
    ),
{
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        compatible_surface: None,
        force_fallback_adapter: false,
    }))
    .ok_or_else(|| "No compatible GPU adapter found".to_string())?;

    let (device, queue) = pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            label: Some("blj_headless_device"),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        },
        None,
    ))
    .map_err(|e| format!("Failed to create wgpu device: {e}"))?;

    let format = wgpu::TextureFormat::Rgba8Unorm;
    let out_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("headless_out_tex"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let out_view = out_tex.create_view(&Default::default());

    let pipeline = LiquidGlassPipeline::new(&device, format, width, height);
    let ui_renderer = crate::ui_renderer::UiQuadRenderer::new(&device, format);
    pipeline.upload_backdrop(&queue, backdrop_rgba);

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("headless_encoder"),
    });
    pipeline.render_panels(
        &mut encoder,
        &queue,
        &out_view,
        params,
        adaptive,
        panel1_rect,
        panel2_rect,
        panel3_rect,
        cursor,
        true,
        0.0,
    );
    if !quads.is_empty() {
        ui_renderer.render(&mut encoder, &queue, &out_view, width, height, quads);
    }
    post_ui(&device, &queue, &mut encoder, &out_view, format);

    readback_texture_rgba8(&device, &queue, &out_tex, width, height, encoder)
}

/// Render a single headless offscreen frame to RGBA8 bytes (for `--snapshot` visual QA & CI),
/// optionally including GPU UI quads (selection pills, dock tiles, sliders).
#[allow(clippy::too_many_arguments)]
pub fn render_headless_snapshot_with_ui(
    width: u32,
    height: u32,
    backdrop_rgba: &[u8],
    params: &GlassParams,
    adaptive: &AdaptiveStyle,
    mode: LauncherMode,
    result_rows: usize,
    cursor: [f32; 2],
    quads: &[crate::ui_renderer::UiQuad],
) -> Result<Vec<u8>, String> {
    let layout = crate::layout::LauncherLayout::compute(
        width,
        height,
        mode,
        result_rows,
        5,
        true,
        false,
        None,
    );
    render_headless_snapshot_ex(
        width,
        height,
        backdrop_rgba,
        params,
        adaptive,
        layout.panel1_rect,
        layout.panel2_rect,
        layout.panel3_rect,
        cursor,
        quads,
        |_, _, _, _, _| {},
    )
}

pub fn render_headless_snapshot(
    width: u32,
    height: u32,
    backdrop_rgba: &[u8],
    params: &GlassParams,
    adaptive: &AdaptiveStyle,
    mode: LauncherMode,
    cursor: [f32; 2],
) -> Result<Vec<u8>, String> {
    render_headless_snapshot_with_ui(
        width,
        height,
        backdrop_rgba,
        params,
        adaptive,
        mode,
        0,
        cursor,
        &[],
    )
}
