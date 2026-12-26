//! Instanced GPU UI Rounded-Rect Renderer (Selection pills, Dock squircle tiles, Interactive Sliders).

use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct UiGlobals {
    resolution: [f32; 2],
    _pad: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct UiQuad {
    /// `[x, y, width, height]` in pixels (top-left origin)
    pub rect: [f32; 4],
    /// Fill RGBA `[0..1]`
    pub fill_color: [f32; 4],
    /// Border RGBA `[0..1]`
    pub border_color: [f32; 4],
    /// `[corner_radius, border_width, top_sheen_0_or_1, 0.0]`
    pub params: [f32; 4],
}

impl UiQuad {
    pub fn pill(
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        fill_color: [f32; 4],
        border_color: [f32; 4],
        border_width: f32,
        sheen: f32,
    ) -> Self {
        Self {
            rect: [x, y, w, h],
            fill_color,
            border_color,
            params: [radius, border_width, sheen, 0.0],
        }
    }
}

pub struct UiQuadRenderer {
    pipeline: wgpu::RenderPipeline,
    globals_buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    instance_buf: wgpu::Buffer,
    max_instances: usize,
}

impl UiQuadRenderer {
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ui_quad_wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/ui.wgsl").into()),
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ui_quad_bgl"),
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

        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ui_quad_pl"),
            bind_group_layouts: &[&bgl],
            push_constant_ranges: &[],
        });

        let instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<UiQuad>() as wgpu::BufferAddress,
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

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ui_quad_pipeline"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_ui_quad"),
                buffers: &[instance_layout],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_ui_quad"),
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
            label: Some("ui_globals_buf"),
            size: std::mem::size_of::<UiGlobals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ui_globals_bg"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals_buf.as_entire_binding(),
            }],
        });

        let max_instances = 128;
        let instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ui_instance_buf"),
            size: (max_instances * std::mem::size_of::<UiQuad>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            pipeline,
            globals_buf,
            bind_group,
            instance_buf,
            max_instances,
        }
    }

    pub fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        target_view: &wgpu::TextureView,
        width: u32,
        height: u32,
        quads: &[UiQuad],
    ) {
        if quads.is_empty() {
            return;
        }
        let count = quads.len().min(self.max_instances);
        let globals = UiGlobals {
            resolution: [width as f32, height as f32],
            _pad: [0.0, 0.0],
        };
        queue.write_buffer(&self.globals_buf, 0, bytemuck::bytes_of(&globals));
        queue.write_buffer(
            &self.instance_buf,
            0,
            bytemuck::cast_slice(&quads[..count]),
        );

        let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ui_quad_pass"),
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

/// Smooth macOS-style cosine hover magnification factor for dock tiles.
/// Returns a scale in `[1.0, max_scale]` based on horizontal distance `dx` in pixels.
pub fn dock_hover_scale(dx_px: f32, influence_radius_px: f32, max_scale: f32) -> f32 {
    let dist = dx_px.abs();
    if dist >= influence_radius_px {
        return 1.0;
    }
    let t = (dist / influence_radius_px) * std::f32::consts::FRAC_PI_2;
    let bell = t.cos().powf(2.0);
    1.0 + (max_scale - 1.0) * bell
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_hover_peaks_at_cursor_and_decays_smoothly() {
        let center = dock_hover_scale(0.0, 120.0, 1.38);
        let mid = dock_hover_scale(60.0, 120.0, 1.38);
        let far = dock_hover_scale(130.0, 120.0, 1.38);
        assert!((center - 1.38).abs() < 1e-4);
        assert!(mid > 1.0 && mid < center);
        assert!((far - 1.0).abs() < 1e-4);
    }
}
