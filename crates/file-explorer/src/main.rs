#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

mod fs_engine;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use fs_engine::{
    available_convert_targets, batch_convert, collect_selected_paths, copy_files_into,
    create_new_folder, default_quick_places, list_directory, quick_preview_summary, ConvertTarget,
    FileRow, QuickPlace, SortMode,
};
use glass_engine::{IconQuad, IconRenderer, UiQuad, UiQuadRenderer};
use glyphon::{
    Attrs, Buffer, Cache, Color, Family, FontSystem, Metrics, Resolution, Shaping, SwashCache,
    TextArea, TextAtlas, TextBounds, TextRenderer, Viewport, Weight,
};
use win_context::{
    current_ram_mb, extract_icon_rgba64, launch_target, move_to_recycle_bin, trim_working_set,
};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, Modifiers, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};
use winit::window::{Window, WindowAttributes, WindowId};

const TOP_BAR_H: f32 = 56.0;
const SIDEBAR_W: f32 = 196.0;
const BOTTOM_BAR_H: f32 = 64.0;
const ROW_H: f32 = 38.0;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--snapshot") {
        let out_path = args
            .get(pos + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("snapshots/10_file_explorer_showcase.png"));
        if let Err(e) = render_explorer_snapshot(&out_path) {
            eprintln!("Explorer snapshot failed: {e}");
            std::process::exit(1);
        }
        return;
    }

    let initial_dir = args
        .get(1)
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .or_else(|| std::env::var("USERPROFILE").ok().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("C:\\"));

    let event_loop = EventLoop::new().expect("Failed to create event loop");
    let mut app = FilesApp::new(initial_dir);
    event_loop.run_app(&mut app).expect("Event loop error");
}

fn create_minimal_font_system() -> FontSystem {
    let mut db = glyphon::fontdb::Database::new();
    let fonts_dir = std::env::var("SystemRoot")
        .map(|r| PathBuf::from(r).join("Fonts"))
        .unwrap_or_else(|_| PathBuf::from("C:\\Windows\\Fonts"));
    let mut loaded = 0_usize;
    for file in ["segoeui.ttf", "segoeuib.ttf", "seguisym.ttf"] {
        let p = fonts_dir.join(file);
        if p.is_file() && db.load_font_file(&p).is_ok() {
            loaded += 1;
        }
    }
    if loaded > 0 {
        db.set_sans_serif_family("Segoe UI");
        FontSystem::new_with_locale_and_db("en-US".to_string(), db)
    } else {
        FontSystem::new()
    }
}

struct TextSpec {
    text: String,
    left: f32,
    top: f32,
    max_w: f32,
    max_h: f32,
    font_size: f32,
    line_height: f32,
    bold: bool,
    centered: bool,
    color: Color,
}

struct TextState {
    font_system: FontSystem,
    swash_cache: SwashCache,
    viewport: Viewport,
    atlas: TextAtlas,
    renderer: TextRenderer,
    buffers: Vec<Buffer>,
}

impl TextState {
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        let font_system = create_minimal_font_system();
        let swash_cache = SwashCache::new();
        let cache = Cache::new(device);
        let mut viewport = Viewport::new(device, &cache);
        viewport.update(queue, Resolution { width, height });
        let mut atlas = TextAtlas::new(device, queue, &cache, format);
        let renderer = TextRenderer::new(
            &mut atlas,
            device,
            wgpu::MultisampleState::default(),
            None,
        );
        Self {
            font_system,
            swash_cache,
            viewport,
            atlas,
            renderer,
            buffers: Vec::with_capacity(64),
        }
    }

    fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        width: u32,
        height: u32,
        specs: &[TextSpec],
    ) {
        self.viewport.update(queue, Resolution { width, height });
        self.buffers.clear();
        for spec in specs {
            let mut buf = Buffer::new(
                &mut self.font_system,
                Metrics::new(spec.font_size, spec.line_height),
            );
            buf.set_size(
                &mut self.font_system,
                Some(spec.max_w.max(16.0)),
                Some(spec.max_h.max(16.0)),
            );
            let mut attrs = Attrs::new().family(Family::SansSerif);
            if spec.bold {
                attrs = attrs.weight(Weight::SEMIBOLD);
            }
            let align = if spec.centered {
                Some(glyphon::cosmic_text::Align::Center)
            } else {
                None
            };
            buf.set_rich_text(
                &mut self.font_system,
                [(spec.text.as_str(), attrs)],
                attrs,
                Shaping::Advanced,
            );
            if let Some(a) = align {
                for line in buf.lines.iter_mut() {
                    line.set_align(Some(a));
                }
            }
            buf.shape_until_scroll(&mut self.font_system, false);
            self.buffers.push(buf);
        }

        let areas: Vec<TextArea<'_>> = self
            .buffers
            .iter()
            .zip(specs.iter())
            .map(|(buf, s)| TextArea {
                buffer: buf,
                left: s.left,
                top: s.top,
                scale: 1.0,
                bounds: TextBounds {
                    left: s.left as i32,
                    top: s.top as i32,
                    right: (s.left + s.max_w) as i32,
                    bottom: (s.top + s.max_h) as i32,
                },
                default_color: s.color,
                custom_glyphs: &[],
            })
            .collect();

        let _ = self.renderer.prepare(
            device,
            queue,
            &mut self.font_system,
            &mut self.atlas,
            &self.viewport,
            areas,
            &mut self.swash_cache,
        );

        {
            let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("files_text_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            let _ = self.renderer.render(&self.atlas, &self.viewport, &mut rp);
        }
        self.atlas.trim();
    }
}

#[derive(Default)]
struct IconCache {
    layers: HashMap<String, u32>,
}

impl IconCache {
    fn get_or_upload(
        &mut self,
        key: &str,
        icons: &mut IconRenderer,
        queue: &wgpu::Queue,
    ) -> u32 {
        if let Some(&l) = self.layers.get(key) {
            return l;
        }
        let rgba = extract_icon_rgba64(key);
        let layer = icons.upload_icon(queue, &rgba);
        self.layers.insert(key.to_string(), layer);
        layer
    }
}

#[allow(clippy::too_many_arguments)]
fn build_explorer_scene(
    width: u32,
    height: u32,
    current_dir: &Path,
    filter: &str,
    sort_mode: SortMode,
    places: &[QuickPlace],
    rows: &[FileRow],
    scroll_offset: usize,
    cursor_idx: usize,
    multi_selected: &HashSet<usize>,
    targets: &[ConvertTarget],
    status_msg: &str,
    ram_mb: f64,
    icon_cache: &mut IconCache,
    icon_renderer: &mut IconRenderer,
    queue: &wgpu::Queue,
) -> (Vec<UiQuad>, Vec<IconQuad>, Vec<TextSpec>, Vec<[f32; 4]>) {
    let w = width as f32;
    let h = height as f32;
    let mut quads = Vec::with_capacity(96);
    let mut icons = Vec::with_capacity(32);
    let mut texts = Vec::with_capacity(96);
    let mut convert_pill_rects = Vec::new();

    let ink = Color::rgb(242, 246, 252);
    let muted = Color::rgb(156, 170, 192);
    let accent_txt = Color::rgb(110, 212, 255);

    // Background obsidian glass canvas
    quads.push(UiQuad::pill(
        0.0,
        0.0,
        w,
        h,
        0.0,
        [0.055, 0.068, 0.095, 1.0],
        [0.0; 4],
        0.0,
        0.0,
    ));

    // Top Toolbar glass bar
    quads.push(UiQuad::pill(
        10.0,
        8.0,
        w - 20.0,
        TOP_BAR_H - 12.0,
        12.0,
        [0.10, 0.125, 0.175, 0.92],
        [1.0, 1.0, 1.0, 0.14],
        1.0,
        0.6,
    ));

    // Back & Up pills
    quads.push(UiQuad::pill(
        18.0,
        15.0,
        34.0,
        30.0,
        8.0,
        [1.0, 1.0, 1.0, 0.09],
        [1.0, 1.0, 1.0, 0.16],
        1.0,
        0.4,
    ));
    texts.push(TextSpec {
        text: "←".into(),
        left: 18.0,
        top: 19.0,
        max_w: 34.0,
        max_h: 24.0,
        font_size: 15.0,
        line_height: 20.0,
        bold: true,
        centered: true,
        color: ink,
    });
    quads.push(UiQuad::pill(
        58.0,
        15.0,
        34.0,
        30.0,
        8.0,
        [1.0, 1.0, 1.0, 0.09],
        [1.0, 1.0, 1.0, 0.16],
        1.0,
        0.4,
    ));
    texts.push(TextSpec {
        text: "↑".into(),
        left: 58.0,
        top: 19.0,
        max_w: 34.0,
        max_h: 24.0,
        font_size: 15.0,
        line_height: 20.0,
        bold: true,
        centered: true,
        color: ink,
    });

    // Path breadcrumb & filter display
    let path_str = current_dir.display().to_string();
    let header_text = if filter.is_empty() {
        format!("{path_str}   ·   {} items", rows.len())
    } else {
        format!("{path_str}   ·   Filter: \"{filter}\" ({} matches)", rows.len())
    };
    texts.push(TextSpec {
        text: header_text,
        left: 106.0,
        top: 20.0,
        max_w: (w - 340.0).max(160.0),
        max_h: 24.0,
        font_size: 14.5,
        line_height: 20.0,
        bold: true,
        centered: false,
        color: ink,
    });

    // Right toolbar badge: Sort + RAM
    texts.push(TextSpec {
        text: format!("[F2] {} · {:.0} MB", sort_mode.label(), ram_mb),
        left: w - 220.0,
        top: 21.0,
        max_w: 200.0,
        max_h: 22.0,
        font_size: 12.5,
        line_height: 18.0,
        bold: false,
        centered: true,
        color: muted,
    });

    // Left Sidebar panel
    let content_top = TOP_BAR_H + 6.0;
    let content_h = (h - content_top - BOTTOM_BAR_H - 8.0).max(120.0);
    quads.push(UiQuad::pill(
        10.0,
        content_top,
        SIDEBAR_W - 14.0,
        content_h,
        12.0,
        [0.085, 0.105, 0.148, 0.88],
        [1.0, 1.0, 1.0, 0.11],
        1.0,
        0.3,
    ));

    texts.push(TextSpec {
        text: "QUICK ACCESS".into(),
        left: 24.0,
        top: content_top + 12.0,
        max_w: SIDEBAR_W - 36.0,
        max_h: 20.0,
        font_size: 11.0,
        line_height: 16.0,
        bold: true,
        centered: false,
        color: muted,
    });

    for (i, place) in places.iter().enumerate() {
        let py = content_top + 36.0 + i as f32 * 34.0;
        if py + 30.0 > content_top + content_h {
            break;
        }
        let active = place.path == current_dir;
        if active {
            quads.push(UiQuad::pill(
                18.0,
                py,
                SIDEBAR_W - 30.0,
                28.0,
                8.0,
                [0.24, 0.62, 0.95, 0.24],
                [0.38, 0.78, 1.0, 0.45],
                1.0,
                0.5,
            ));
        }
        texts.push(TextSpec {
            text: place.label.clone(),
            left: 28.0,
            top: py + 5.0,
            max_w: SIDEBAR_W - 48.0,
            max_h: 22.0,
            font_size: 13.5,
            line_height: 18.0,
            bold: active,
            centered: false,
            color: if active { accent_txt } else { ink },
        });
    }

    // Center File List panel
    let list_x = SIDEBAR_W + 6.0;
    let list_w = (w - list_x - 10.0).max(200.0);
    quads.push(UiQuad::pill(
        list_x,
        content_top,
        list_w,
        content_h,
        12.0,
        [0.08, 0.098, 0.138, 0.88],
        [1.0, 1.0, 1.0, 0.11],
        1.0,
        0.2,
    ));

    let visible_rows = ((content_h - 16.0) / ROW_H).floor().max(1.0) as usize;
    for slot in 0..visible_rows {
        let idx = scroll_offset + slot;
        let Some(row) = rows.get(idx) else { break };
        let ry = content_top + 8.0 + slot as f32 * ROW_H;
        let is_focused = idx == cursor_idx;
        let is_checked = multi_selected.contains(&idx);

        if is_focused || is_checked {
            let (fill, border) = if is_checked {
                ([0.22, 0.66, 0.96, 0.26], [0.40, 0.82, 1.0, 0.55])
            } else {
                ([1.0, 1.0, 1.0, 0.11], [1.0, 1.0, 1.0, 0.24])
            };
            quads.push(UiQuad::pill(
                list_x + 8.0,
                ry,
                list_w - 16.0,
                ROW_H - 4.0,
                9.0,
                fill,
                border,
                1.0,
                0.5,
            ));
        }

        // Real Windows 64×64 icon (cached by extension for files, or explorer.exe for folders)
        let icon_key = if row.is_dir {
            "explorer.exe".to_string()
        } else {
            row.path.to_string_lossy().into_owned()
        };
        let layer = icon_cache.get_or_upload(&icon_key, icon_renderer, queue);
        icons.push(IconQuad::new(list_x + 16.0, ry + 4.0, 26.0, 6.0, layer, 0.2));

        let prefix = if is_checked { "✓ " } else { "" };
        texts.push(TextSpec {
            text: format!("{prefix}{}", row.name),
            left: list_x + 52.0,
            top: ry + 8.0,
            max_w: (list_w - 220.0).max(120.0),
            max_h: 22.0,
            font_size: 13.5,
            line_height: 18.0,
            bold: row.is_dir || is_focused,
            centered: false,
            color: ink,
        });

        texts.push(TextSpec {
            text: row.size_label.clone(),
            left: list_x + list_w - 156.0,
            top: ry + 9.0,
            max_w: 84.0,
            max_h: 20.0,
            font_size: 12.0,
            line_height: 16.0,
            bold: false,
            centered: true,
            color: muted,
        });

        // Type pill
        quads.push(UiQuad::pill(
            list_x + list_w - 66.0,
            ry + 7.0,
            50.0,
            20.0,
            6.0,
            [1.0, 1.0, 1.0, 0.08],
            [1.0, 1.0, 1.0, 0.14],
            0.8,
            0.0,
        ));
        texts.push(TextSpec {
            text: row.ext_upper.chars().take(5).collect(),
            left: list_x + list_w - 66.0,
            top: ry + 9.0,
            max_w: 50.0,
            max_h: 16.0,
            font_size: 10.5,
            line_height: 14.0,
            bold: true,
            centered: true,
            color: if row.is_dir { accent_txt } else { muted },
        });
    }

    // Bottom Integrated "Filee" Drag-and-Convert + Quick-Look Bar
    let bot_y = h - BOTTOM_BAR_H;
    quads.push(UiQuad::pill(
        10.0,
        bot_y,
        w - 20.0,
        BOTTOM_BAR_H - 8.0,
        12.0,
        [0.10, 0.13, 0.19, 0.94],
        [0.35, 0.78, 1.0, 0.28],
        1.1,
        0.6,
    ));

    texts.push(TextSpec {
        text: status_msg.to_string(),
        left: 24.0,
        top: bot_y + 10.0,
        max_w: (w - 48.0).max(200.0),
        max_h: 20.0,
        font_size: 12.0,
        line_height: 16.0,
        bold: false,
        centered: false,
        color: muted,
    });

    if targets.is_empty() {
        texts.push(TextSpec {
            text: "BLJ_Files + Integrated Filee Converter  ·  Select/Drop images or press [Space] to batch-select  ·  Type to filter".into(),
            left: 24.0,
            top: bot_y + 30.0,
            max_w: w - 48.0,
            max_h: 20.0,
            font_size: 12.5,
            line_height: 16.0,
            bold: true,
            centered: false,
            color: accent_txt,
        });
    } else {
        texts.push(TextSpec {
            text: "QUICK CONVERT:".into(),
            left: 24.0,
            top: bot_y + 31.0,
            max_w: 120.0,
            max_h: 20.0,
            font_size: 11.5,
            line_height: 16.0,
            bold: true,
            centered: false,
            color: accent_txt,
        });
        let mut px = 148.0;
        for target in targets {
            let pw = 76.0;
            let pr = [px, bot_y + 27.0, pw, 24.0];
            quads.push(UiQuad::pill(
                pr[0],
                pr[1],
                pr[2],
                pr[3],
                7.0,
                [0.24, 0.68, 0.98, 0.28],
                [0.45, 0.85, 1.0, 0.68],
                1.0,
                0.8,
            ));
            texts.push(TextSpec {
                text: target.label.clone(),
                left: pr[0],
                top: pr[1] + 4.0,
                max_w: pr[2],
                max_h: 18.0,
                font_size: 11.5,
                line_height: 15.0,
                bold: true,
                centered: true,
                color: ink,
            });
            convert_pill_rects.push(pr);
            px += pw + 10.0;
        }
    }

    (quads, icons, texts, convert_pill_rects)
}

fn render_explorer_snapshot(out_path: &Path) -> Result<(), String> {
    if let Some(p) = out_path.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    let width = 1040_u32;
    let height = 620_u32;
    let sample_dir = PathBuf::from("D:\\Work\\Private Repos\\BLJ_Win\\snapshots");
    let dir = if sample_dir.is_dir() {
        sample_dir
    } else {
        PathBuf::from("C:\\Windows")
    };
    let places = default_quick_places();
    let rows = list_directory(&dir, "", SortMode::NameAsc);
    let mut multi = HashSet::new();
    if rows.len() >= 2 {
        multi.insert(0);
        multi.insert(1);
    }
    let selected = collect_selected_paths(&rows, &multi, 0);
    let targets = available_convert_targets(&selected);
    let status = selected
        .first()
        .map(|p| quick_preview_summary(p))
        .unwrap_or_else(|| "Ready".into());

    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        compatible_surface: None,
        force_fallback_adapter: false,
    }))
    .ok_or("No GPU adapter")?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default(), None))
        .map_err(|e| format!("{e}"))?;

    let format = wgpu::TextureFormat::Rgba8Unorm;
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("files_snap_tex"),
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
    let view = tex.create_view(&Default::default());

    let ui = UiQuadRenderer::new(&device, format);
    let mut icons_r = IconRenderer::new(&device, format);
    let mut icon_cache = IconCache::default();
    let mut text_s = TextState::new(&device, &queue, format, width, height);

    let (quads, icons, texts, _) = build_explorer_scene(
        width,
        height,
        &dir,
        "",
        SortMode::NameAsc,
        &places,
        &rows,
        0,
        0,
        &multi,
        &targets,
        &status,
        current_ram_mb(),
        &mut icon_cache,
        &mut icons_r,
        &queue,
    );

    let mut encoder = device.create_command_encoder(&Default::default());
    ui.render(&mut encoder, &queue, &view, width, height, &quads);
    icons_r.render(&mut encoder, &queue, &view, width, height, &icons);
    text_s.render(&device, &queue, &mut encoder, &view, width, height, &texts);

    let unpadded = width * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded = unpadded.div_ceil(align) * align;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("files_readback"),
        size: (padded * height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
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

    let slice = buf.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device.poll(wgpu::Maintain::Wait);
    rx.recv()
        .map_err(|e| format!("{e}"))?
        .map_err(|e| format!("{e}"))?;

    let mapped = slice.get_mapped_range();
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for r in 0..height as usize {
        let start = r * padded as usize;
        pixels.extend_from_slice(&mapped[start..start + unpadded as usize]);
    }
    drop(mapped);
    buf.unmap();

    image::save_buffer(out_path, &pixels, width, height, image::ColorType::Rgba8)
        .map_err(|e| format!("Failed saving {}: {e}", out_path.display()))?;
    println!("BLJ_Files snapshot written -> {}", out_path.display());
    Ok(())
}

struct GpuState {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    ui: UiQuadRenderer,
    icons: IconRenderer,
    text: TextState,
}

struct FilesApp {
    window: Option<Arc<Window>>,
    gpu: Option<GpuState>,
    current_dir: PathBuf,
    tabs: Vec<PathBuf>,
    active_tab: usize,
    clipboard_files: Vec<PathBuf>,
    history: Vec<PathBuf>,
    filter: String,
    sort_mode: SortMode,
    places: Vec<QuickPlace>,
    rows: Vec<FileRow>,
    scroll_offset: usize,
    cursor_idx: usize,
    multi_selected: HashSet<usize>,
    convert_targets: Vec<ConvertTarget>,
    convert_rects: Vec<[f32; 4]>,
    cursor: [f32; 2],
    modifiers: Modifiers,
    icon_cache: IconCache,
    toast: Option<(String, Instant)>,
    dirty: bool,
}

impl FilesApp {
    fn new(initial_dir: PathBuf) -> Self {
        let places = default_quick_places();
        let rows = list_directory(&initial_dir, "", SortMode::NameAsc);
        let mut app = Self {
            window: None,
            gpu: None,
            tabs: vec![initial_dir.clone()],
            active_tab: 0,
            clipboard_files: Vec::new(),
            current_dir: initial_dir,
            history: Vec::new(),
            filter: String::new(),
            sort_mode: SortMode::NameAsc,
            places,
            rows,
            scroll_offset: 0,
            cursor_idx: 0,
            multi_selected: HashSet::new(),
            convert_targets: Vec::new(),
            convert_rects: Vec::new(),
            cursor: [0.0, 0.0],
            modifiers: Modifiers::default(),
            icon_cache: IconCache::default(),
            toast: None,
            dirty: true,
        };
        app.refresh_convert_targets();
        app
    }

    fn navigate_to(&mut self, dir: PathBuf, push_history: bool) {
        if !dir.is_dir() {
            return;
        }
        if push_history && dir != self.current_dir {
            self.history.push(self.current_dir.clone());
        }
        self.current_dir = dir.clone();
        if let Some(slot) = self.tabs.get_mut(self.active_tab) {
            *slot = dir;
        }
        self.filter.clear();
        self.scroll_offset = 0;
        self.cursor_idx = 0;
        self.multi_selected.clear();
        self.reload_dir();
    }

    fn reload_dir(&mut self) {
        self.rows = list_directory(&self.current_dir, &self.filter, self.sort_mode);
        if self.cursor_idx >= self.rows.len() {
            self.cursor_idx = self.rows.len().saturating_sub(1);
        }
        self.refresh_convert_targets();
        self.dirty = true;
    }

    fn refresh_convert_targets(&mut self) {
        let selected = collect_selected_paths(&self.rows, &self.multi_selected, self.cursor_idx);
        self.convert_targets = available_convert_targets(&selected);
    }

    fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
        self.dirty = true;
    }

    fn open_current(&mut self) {
        if let Some(row) = self.rows.get(self.cursor_idx).cloned() {
            if row.is_dir {
                self.navigate_to(row.path, true);
            } else {
                let _ = launch_target(&row.path.to_string_lossy());
                self.set_toast(format!("Opened {}", row.name));
            }
        }
    }

    fn handle_click(&mut self) {
        let Some(gpu) = &self.gpu else { return };
        let w = gpu.config.width as f32;
        let h = gpu.config.height as f32;
        let [mx, my] = self.cursor;

        // Back button
        if (18.0..=52.0).contains(&mx) && (15.0..=45.0).contains(&my) {
            if let Some(prev) = self.history.pop() {
                self.navigate_to(prev, false);
            }
            return;
        }
        // Up button
        if (58.0..=92.0).contains(&mx) && (15.0..=45.0).contains(&my) {
            if let Some(parent) = self.current_dir.parent().map(Path::to_path_buf) {
                self.navigate_to(parent, true);
            }
            return;
        }

        // Convert bar pills
        for (i, r) in self.convert_rects.iter().enumerate() {
            if mx >= r[0] && mx <= r[0] + r[2] && my >= r[1] && my <= r[1] + r[3] {
                if let Some(target) = self.convert_targets.get(i).cloned() {
                    let selected =
                        collect_selected_paths(&self.rows, &self.multi_selected, self.cursor_idx);
                    let (ok, err) = batch_convert(&selected, &target);
                    self.reload_dir();
                    if let Some(e) = err {
                        self.set_toast(format!("Converted {ok} file(s) · Error: {e}"));
                    } else {
                        self.set_toast(format!(
                            "Converted {ok} file(s) {} in-place!",
                            target.label
                        ));
                    }
                }
                return;
            }
        }

        // Sidebar clicks
        let content_top = TOP_BAR_H + 6.0;
        if (14.0..=SIDEBAR_W - 8.0).contains(&mx) && my >= content_top + 36.0 {
            let idx = ((my - (content_top + 36.0)) / 34.0) as usize;
            if let Some(place) = self.places.get(idx).cloned() {
                self.navigate_to(place.path, true);
            }
            return;
        }

        // File list clicks
        let list_x = SIDEBAR_W + 6.0;
        let content_h = (h - content_top - BOTTOM_BAR_H - 8.0).max(120.0);
        if mx >= list_x && mx <= w - 10.0 && my >= content_top + 8.0 && my <= content_top + content_h
        {
            let slot = ((my - (content_top + 8.0)) / ROW_H) as usize;
            let idx = self.scroll_offset + slot;
            if idx < self.rows.len() {
                if self.modifiers.state().control_key() {
                    if !self.multi_selected.remove(&idx) {
                        self.multi_selected.insert(idx);
                    }
                    self.cursor_idx = idx;
                } else if self.cursor_idx == idx {
                    self.open_current();
                    return;
                } else {
                    self.multi_selected.clear();
                    self.cursor_idx = idx;
                }
                self.refresh_convert_targets();
                self.dirty = true;
            }
        }
    }

    fn render_frame(&mut self) {
        let Some(gpu) = &mut self.gpu else { return };
        let w = gpu.config.width;
        let h = gpu.config.height;

        let status = self
            .toast
            .as_ref()
            .filter(|(_, t)| t.elapsed() < Duration::from_secs(4))
            .map(|(s, _)| s.clone())
            .unwrap_or_else(|| {
                let selected =
                    collect_selected_paths(&self.rows, &self.multi_selected, self.cursor_idx);
                if selected.len() > 1 {
                    format!("{} items selected for batch action", selected.len())
                } else if let Some(p) = selected.first() {
                    quick_preview_summary(p)
                } else {
                    "Empty folder".into()
                }
            });

        let (quads, icons, texts, convert_rects) = build_explorer_scene(
            w,
            h,
            &self.current_dir,
            &self.filter,
            self.sort_mode,
            &self.places,
            &self.rows,
            self.scroll_offset,
            self.cursor_idx,
            &self.multi_selected,
            &self.convert_targets,
            &status,
            current_ram_mb(),
            &mut self.icon_cache,
            &mut gpu.icons,
            &gpu.queue,
        );
        self.convert_rects = convert_rects;

        let frame = match gpu.surface.get_current_texture() {
            Ok(f) => f,
            Err(_) => {
                gpu.surface.configure(&gpu.device, &gpu.config);
                return;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());

        gpu.ui
            .render(&mut encoder, &gpu.queue, &view, w, h, &quads);
        gpu.icons
            .render(&mut encoder, &gpu.queue, &view, w, h, &icons);
        gpu.text
            .render(&gpu.device, &gpu.queue, &mut encoder, &view, w, h, &texts);

        gpu.queue.submit(Some(encoder.finish()));
        frame.present();
        self.dirty = false;
    }
}

impl ApplicationHandler for FilesApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = WindowAttributes::default()
            .with_title("BLJ_Files — Fast Explorer + Integrated Converter")
            .with_inner_size(LogicalSize::new(920.0, 520.0));
        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .expect("Failed to create BLJ_Files window"),
        );

        // Center cleanly inside the primary monitor (DPI-safe so Quick Convert Bar is ALWAYS visible!)
        if let Some(mon) = window.current_monitor() {
            let mpos = mon.position();
            let msize = mon.size();
            let wsize = window.outer_size();
            let x = mpos.x + ((msize.width as i32 - wsize.width as i32) / 2).max(0);
            let y = mpos.y + ((msize.height as i32 - wsize.height as i32) / 2).max(0);
            window.set_outer_position(winit::dpi::PhysicalPosition::new(x, y));
        }

        let size = window.inner_size();
        // Prefer DX12 + LowPower (iGPU) to save ~180 MB RAM over waking the discrete GPU!
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12,
            ..Default::default()
        });
        let surface = instance
            .create_surface(window.clone())
            .expect("Failed to create surface");
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .expect("No GPU adapter");
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("blj_files_device"),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                ..Default::default()
            },
            None,
        ))
        .expect("Failed to create device");

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(320),
            height: size.height.max(240),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 1,
        };
        surface.configure(&device, &config);

        let ui = UiQuadRenderer::new(&device, format);
        let icons = IconRenderer::new(&device, format);
        let text = TextState::new(&device, &queue, format, config.width, config.height);

        self.gpu = Some(GpuState {
            surface,
            device,
            queue,
            config,
            ui,
            icons,
            text,
        });
        self.window = Some(window);
        trim_working_set();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::ModifiersChanged(m) => self.modifiers = m,
            WindowEvent::Resized(s) => {
                if let Some(gpu) = &mut self.gpu {
                    gpu.config.width = s.width.max(320);
                    gpu.config.height = s.height.max(240);
                    gpu.surface.configure(&gpu.device, &gpu.config);
                    self.dirty = true;
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = [position.x as f32, position.y as f32];
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                self.handle_click();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => (p.y / 30.0) as f32,
                };
                if dy < 0.0 {
                    self.scroll_offset = (self.scroll_offset + 3).min(self.rows.len().saturating_sub(1));
                } else if dy > 0.0 {
                    self.scroll_offset = self.scroll_offset.saturating_sub(3);
                }
                self.dirty = true;
            }
            WindowEvent::DroppedFile(path) => {
                if path.is_dir() {
                    self.navigate_to(path, true);
                } else if let Some(parent) = path.parent().map(Path::to_path_buf) {
                    self.navigate_to(parent, true);
                    if let Some(idx) = self.rows.iter().position(|r| r.path == path) {
                        self.cursor_idx = idx;
                        self.refresh_convert_targets();
                    }
                    self.set_toast(format!(
                        "Dropped {} — pick a Quick Convert format below!",
                        path.file_name().and_then(|n| n.to_str()).unwrap_or("file")
                    ));
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let ctrl = self.modifiers.state().control_key();
                let shift = self.modifiers.state().shift_key();
                if let PhysicalKey::Code(code) = event.physical_key {
                    match code {
                        KeyCode::KeyC if ctrl => {
                            let sel = collect_selected_paths(
                                &self.rows,
                                &self.multi_selected,
                                self.cursor_idx,
                            );
                            if !sel.is_empty() {
                                let n = sel.len();
                                self.clipboard_files = sel;
                                self.set_toast(format!("Copied {n} item(s) — press Ctrl+V to paste"));
                            }
                            return;
                        }
                        KeyCode::KeyV if ctrl => {
                            if !self.clipboard_files.is_empty() {
                                let (ok, err) =
                                    copy_files_into(&self.clipboard_files, &self.current_dir);
                                self.reload_dir();
                                if let Some(e) = err {
                                    self.set_toast(format!("Pasted {ok} · {e}"));
                                } else {
                                    self.set_toast(format!("Pasted {ok} file(s)"));
                                }
                            }
                            return;
                        }
                        KeyCode::KeyN if ctrl && shift => {
                            match create_new_folder(&self.current_dir) {
                                Ok(p) => {
                                    self.reload_dir();
                                    self.set_toast(format!(
                                        "Created {}",
                                        p.file_name().and_then(|n| n.to_str()).unwrap_or("New Folder")
                                    ));
                                }
                                Err(e) => self.set_toast(e),
                            }
                            return;
                        }
                        KeyCode::KeyT if ctrl => {
                            self.tabs.push(self.current_dir.clone());
                            self.active_tab = self.tabs.len() - 1;
                            self.set_toast(format!(
                                "Opened Tab {}/{}",
                                self.active_tab + 1,
                                self.tabs.len()
                            ));
                            return;
                        }
                        KeyCode::KeyW if ctrl => {
                            if self.tabs.len() > 1 {
                                self.tabs.remove(self.active_tab);
                                self.active_tab = self.active_tab.min(self.tabs.len() - 1);
                                let next_dir = self.tabs[self.active_tab].clone();
                                self.navigate_to(next_dir, false);
                                self.set_toast(format!(
                                    "Switched to Tab {}/{}",
                                    self.active_tab + 1,
                                    self.tabs.len()
                                ));
                            }
                            return;
                        }
                        KeyCode::Tab if ctrl => {
                            if self.tabs.len() > 1 {
                                self.active_tab = (self.active_tab + 1) % self.tabs.len();
                                let next_dir = self.tabs[self.active_tab].clone();
                                self.navigate_to(next_dir, false);
                                self.set_toast(format!(
                                    "Tab {}/{}",
                                    self.active_tab + 1,
                                    self.tabs.len()
                                ));
                            }
                            return;
                        }
                        KeyCode::Delete => {
                            let sel = collect_selected_paths(
                                &self.rows,
                                &self.multi_selected,
                                self.cursor_idx,
                            );
                            let mut deleted = 0_usize;
                            for p in &sel {
                                if move_to_recycle_bin(&p.to_string_lossy()).is_ok() {
                                    deleted += 1;
                                }
                            }
                            if deleted > 0 {
                                self.multi_selected.clear();
                                self.reload_dir();
                                self.set_toast(format!("Moved {deleted} item(s) to Recycle Bin"));
                            }
                            return;
                        }
                        KeyCode::F4 => {
                            let _ = std::process::Command::new("wt.exe")
                                .args(["-d", &self.current_dir.to_string_lossy()])
                                .spawn();
                            self.set_toast("Opened Windows Terminal here");
                            return;
                        }
                        KeyCode::Escape => {
                            if !self.filter.is_empty() {
                                self.filter.clear();
                                self.reload_dir();
                            } else {
                                self.multi_selected.clear();
                                self.refresh_convert_targets();
                                self.dirty = true;
                            }
                            return;
                        }
                        KeyCode::F2 => {
                            self.sort_mode = self.sort_mode.toggle();
                            self.reload_dir();
                            return;
                        }
                        KeyCode::ArrowDown => {
                            if self.cursor_idx + 1 < self.rows.len() {
                                self.cursor_idx += 1;
                                self.refresh_convert_targets();
                                self.dirty = true;
                            }
                            return;
                        }
                        KeyCode::ArrowUp => {
                            if self.cursor_idx > 0 {
                                self.cursor_idx -= 1;
                                if self.cursor_idx < self.scroll_offset {
                                    self.scroll_offset = self.cursor_idx;
                                }
                                self.refresh_convert_targets();
                                self.dirty = true;
                            }
                            return;
                        }
                        KeyCode::Enter => {
                            self.open_current();
                            return;
                        }
                        KeyCode::Backspace => {
                            if !self.filter.is_empty() {
                                self.filter.pop();
                                self.reload_dir();
                            } else if let Some(parent) = self.current_dir.parent().map(Path::to_path_buf) {
                                self.navigate_to(parent, true);
                            }
                            return;
                        }
                        _ => {}
                    }
                }
                if !self.modifiers.state().control_key() {
                    match &event.logical_key {
                        Key::Named(NamedKey::Space) => {
                            if self.filter.is_empty() {
                                if !self.multi_selected.remove(&self.cursor_idx) {
                                    self.multi_selected.insert(self.cursor_idx);
                                }
                                self.refresh_convert_targets();
                                self.dirty = true;
                            } else {
                                self.filter.push(' ');
                                self.reload_dir();
                            }
                        }
                        Key::Character(s)
                            if !s.chars().any(|c| c.is_control()) => {
                                self.filter.push_str(s.as_str());
                                self.reload_dir();
                            }
                        _ => {}
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                self.render_frame();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.dirty {
            if let Some(w) = &self.window {
                w.request_redraw();
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_millis(16),
            ));
        } else {
            // 0% CPU & 0% GPU while idle!
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}
