#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

mod control_center;

use control_center::{ControlButtonId, ControlCenterLayout, ControlCenterState};

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glass_engine::{
    analyze_backdrop_region, dock_hover_scale, panel_rects, readback_texture_rgba8,
    render_headless_snapshot, render_headless_snapshot_ex, AdaptiveContrastSolver, AdaptiveStyle,
    AppConfig, DockItem, DockVisibility, GlassParams, IconQuad, IconRenderer, InkPolarity,
    LauncherLayout, LauncherMode, LiquidGlassPipeline, Spring, SyntheticBackdrop, UiQuad,
    UiQuadRenderer, DOCK_MAX_SCALE, SPOTLIGHT_HEADER_H,
};
use glyphon::{
    Attrs, Buffer, Cache, Color, Family, FontSystem, Metrics, Resolution, Shaping, SwashCache,
    TextArea, TextAtlas, TextBounds, TextRenderer, Viewport, Weight,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use search_index::{
    auto_detect_companion, convert_image_local, is_convertible_image, ConvertFormat, EntryKind,
    SearchEntry, SearchIndex,
};
use win_context::{
    apply_window_pill_regions, capture_desktop_region_rgba, clear_window_region,
    copy_text_to_clipboard, current_ram_mb, cursor_screen_pos, exclude_window_from_capture,
    extend_dwm_glass_sheet, extract_icon_rgba64, focus_or_toggle_window, hide_windows_taskbar,
    install_click_through_subclass, install_taskbar_restore_ctrl_handler, is_auto_start_enabled,
    launch_target,
    list_pinned_taskbar_apps, list_running_apps, local_timestamp_filename, lock_workstation,
    query_desktop_signals, restore_windows_taskbar, set_auto_start, set_capture_exclusion,
    set_interactive_hit_rects, spawn_alt_space_hotkey, trim_working_set, ContextState,
    DirectCompositionHost, PillRegion, SystemTelemetry, TelemetrySampler,
};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, Modifiers, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};
use winit::platform::windows::WindowAttributesExtWindows;
use winit::window::{Window, WindowAttributes, WindowId, WindowLevel};

#[derive(Debug, Clone, Copy)]
enum UserEvent {
    ToggleVisibility,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveSlider {
    Ior,
    Dispersion,
    Blur,
    Vibrancy,
}

impl ActiveSlider {
    const ALL: [Self; 4] = [Self::Ior, Self::Dispersion, Self::Blur, Self::Vibrancy];

    fn rect(self, hud_rect: [f32; 4]) -> [f32; 4] {
        let inner_w = (hud_rect[2] - 28.0).max(200.0);
        let start_x = hud_rect[0] + 14.0;
        let gap = 14.0;
        let item_w = (inner_w - gap * 3.0) / 4.0;
        let idx = match self {
            Self::Ior => 0,
            Self::Dispersion => 1,
            Self::Blur => 2,
            Self::Vibrancy => 3,
        };
        [
            start_x + idx as f32 * (item_w + gap),
            hud_rect[1] + 33.0,
            item_w,
            14.0,
        ]
    }

    fn normalized(self, p: &GlassParams) -> f32 {
        match self {
            Self::Ior => ((p.ior - 1.05) / (2.0 - 1.05)).clamp(0.0, 1.0),
            Self::Dispersion => (p.dispersion / 0.09).clamp(0.0, 1.0),
            Self::Blur => ((p.blur_strength - 0.05) / (0.95 - 0.05)).clamp(0.0, 1.0),
            Self::Vibrancy => ((p.vibrancy - 0.8) / (1.8 - 0.8)).clamp(0.0, 1.0),
        }
    }

    fn apply(self, p: &mut GlassParams, t: f32) {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Ior => p.ior = 1.05 + t * (2.0 - 1.05),
            Self::Dispersion => p.dispersion = t * 0.09,
            Self::Blur => p.blur_strength = 0.05 + t * (0.95 - 0.05),
            Self::Vibrancy => p.vibrancy = 0.8 + t * (1.8 - 0.8),
        }
    }
}

fn main() {
    // Force DX12 DirectComposition (`DxgiFromVisual`) so wgpu 24 uses true PreMultiplied alpha
    // without a solid white GDI redirection box on Windows!
    std::env::set_var("WGPU_DX12_PRESENTATION_SYSTEM", "Visual");

    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version") {
        println!("BLJ_Win v{}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args.iter().any(|a| a == "--restore") {
        restore_windows_taskbar();
        println!("Windows taskbar restored cleanly.");
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--snapshot") {
        let out_dir = args
            .get(pos + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("snapshots"));
        if let Err(e) = run_snapshot_suite(&out_dir) {
            eprintln!("Snapshot suite failed: {e}");
            std::process::exit(1);
        }
        return;
    }

    run_interactive_launcher();
}

/// Caches extracted Win32 / procedural 64×64 RGBA8 icons in the GPU `IconRenderer` texture array.
/// Never calls `SHGetFileInfoW` per frame!
#[derive(Default)]
struct IconCache {
    layers: HashMap<String, u32>,
}

impl IconCache {
    fn get_or_upload(
        &mut self,
        action: &str,
        icons: &mut IconRenderer,
        queue: &wgpu::Queue,
    ) -> u32 {
        if let Some(&layer) = self.layers.get(action) {
            return layer;
        }
        let icon_target = if let Some(rest) = action.strip_prefix("hwnd:") {
            rest.split_once('|').map(|(_, p)| p).unwrap_or(action)
        } else {
            action
        };
        let rgba = extract_icon_rgba64(icon_target);
        let layer = icons.upload_icon(queue, &rgba);
        self.layers.insert(action.to_string(), layer);
        layer
    }
}

fn category_tag(entry: &SearchEntry) -> &'static str {
    let lower = entry.action.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return "WEB";
    }
    match entry.kind {
        EntryKind::Calculator => "CALC",
        EntryKind::Command => "CMD",
        EntryKind::Companion => "SUITE",
        EntryKind::App => "APP",
    }
}

/// Text item prepared for `glyphon` rendering (shared by live mode, `--snapshot`, and `F9`).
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

/// Build all GPU UI quads, GPU textured icon quads, and text items from one unified `LauncherLayout`.
#[allow(clippy::too_many_arguments)]
fn build_frame_scene(
    layout: &LauncherLayout,
    params: &GlassParams,
    adaptive: &AdaptiveStyle,
    query: &str,
    caret_visible: bool,
    results: &[SearchEntry],
    selected_idx: usize,
    dock_items: &[DockItem],
    dock_scales: &[f32],
    telemetry: &SystemTelemetry,
    hud_status_line: Option<String>,
    icon_cache: &mut IconCache,
    icon_renderer: &mut IconRenderer,
    queue: &wgpu::Queue,
) -> (Vec<UiQuad>, Vec<IconQuad>, Vec<TextSpec>) {
    let mut quads = Vec::with_capacity(48);
    let mut icons = Vec::with_capacity(16);
    let mut texts = Vec::with_capacity(32);

    let is_light_ink = adaptive.polarity == InkPolarity::LightOnDark;
    let ink_r = (adaptive.ink_rgb[0] * 255.0) as u8;
    let ink_g = (adaptive.ink_rgb[1] * 255.0) as u8;
    let ink_b = (adaptive.ink_rgb[2] * 255.0) as u8;
    let ink_color = Color::rgb(ink_r, ink_g, ink_b);
    let muted_color = Color::rgba(ink_r, ink_g, ink_b, 178);
    let tag_text_color = Color::rgba(ink_r, ink_g, ink_b, 220);

    let hi_fill = if is_light_ink {
        [1.0, 1.0, 1.0, 0.16]
    } else {
        [0.06, 0.09, 0.16, 0.10]
    };
    let hi_border = if is_light_ink {
        [1.0, 1.0, 1.0, 0.34]
    } else {
        [0.06, 0.09, 0.16, 0.22]
    };
    let divider_col = if is_light_ink {
        [1.0, 1.0, 1.0, 0.16]
    } else {
        [0.06, 0.09, 0.16, 0.14]
    };
    let tag_fill = if is_light_ink {
        [1.0, 1.0, 1.0, 0.13]
    } else {
        [0.06, 0.09, 0.16, 0.09]
    };
    let tag_border = if is_light_ink {
        [1.0, 1.0, 1.0, 0.24]
    } else {
        [0.06, 0.09, 0.16, 0.18]
    };

    // 1. Liquid Glass Top Status Pill (`panel3_rect`) — pixel-perfect centered text
    if let Some(tb) = layout.top_bar {
        let pill_text = telemetry.format_pill();
        texts.push(TextSpec {
            text: pill_text,
            left: tb.bounds[0],
            top: tb.bounds[1] + 6.5,
            max_w: tb.bounds[2],
            max_h: 20.0,
            font_size: 12.5,
            line_height: 16.0,
            bold: true,
            centered: true,
            color: ink_color,
        });
    }

    // 2. Spotlight Search Bar + Rich Two-Line Results
    if let Some(spot) = layout.spotlight {
        let prompt_line = if query.is_empty() {
            "Search apps, math (e.g. 25*4+12), or BLJ commands...".to_string()
        } else {
            let caret = if caret_visible { "|" } else { "" };
            format!("{query}{caret}")
        };
        texts.push(TextSpec {
            text: prompt_line,
            left: spot.prompt_rect[0],
            top: spot.prompt_rect[1],
            max_w: spot.prompt_rect[2],
            max_h: spot.prompt_rect[3],
            font_size: 19.0,
            line_height: 26.0,
            bold: !query.is_empty(),
            centered: false,
            color: if query.is_empty() {
                muted_color
            } else {
                ink_color
            },
        });

        let visible = spot.visible_rows.min(results.len());
        if visible > 0 {
            quads.push(UiQuad::pill(
                spot.divider[0],
                spot.divider[1],
                spot.divider[2],
                spot.divider[3],
                0.5,
                divider_col,
                [0.0; 4],
                0.0,
                0.0,
            ));

            let sel = selected_idx.min(visible - 1);
            for (i, entry) in results.iter().take(visible).enumerate() {
                let row = spot.row_rect(i);

                if i == sel {
                    quads.push(UiQuad::pill(
                        row.pill[0],
                        row.pill[1],
                        row.pill[2],
                        row.pill[3],
                        11.0,
                        hi_fill,
                        hi_border,
                        1.0,
                        0.75,
                    ));
                }

                // Left 30x30 crisp app icon
                let layer = icon_cache.get_or_upload(&entry.action, icon_renderer, queue);
                icons.push(IconQuad::new(
                    row.icon[0],
                    row.icon[1],
                    row.icon[2],
                    7.5,
                    layer,
                    0.85,
                ));

                // Line 1: Bold Title (14.5px)
                texts.push(TextSpec {
                    text: entry.title.clone(),
                    left: row.title[0],
                    top: row.title[1],
                    max_w: row.title[2],
                    max_h: 20.0,
                    font_size: 14.5,
                    line_height: 18.0,
                    bold: true,
                    centered: false,
                    color: ink_color,
                });

                // Line 2: Subtle Subtitle (11.5px)
                texts.push(TextSpec {
                    text: entry.subtitle.clone(),
                    left: row.subtitle[0],
                    top: row.subtitle[1],
                    max_w: row.subtitle[2],
                    max_h: 18.0,
                    font_size: 11.5,
                    line_height: 15.0,
                    bold: false,
                    centered: false,
                    color: muted_color,
                });

                // Right-aligned Category Tag pill with pixel-perfect centered label
                let tag = category_tag(entry);
                quads.push(UiQuad::pill(
                    row.tag_pill[0],
                    row.tag_pill[1],
                    row.tag_pill[2],
                    row.tag_pill[3],
                    6.0,
                    tag_fill,
                    tag_border,
                    0.85,
                    0.35,
                ));
                texts.push(TextSpec {
                    text: tag.to_string(),
                    left: row.tag_pill[0],
                    top: row.tag_pill[1] + 3.5,
                    max_w: row.tag_pill[2],
                    max_h: 16.0,
                    font_size: 10.5,
                    line_height: 13.0,
                    bold: true,
                    centered: true,
                    color: tag_text_color,
                });
            }
        }
    }

    // 3. Floating Dock Square Squircle Icons + Single-Icon Hover Halo + Active Dot + Centered Tooltip
    if let Some(dock) = layout.dock {
        let mut best_hover: Option<(usize, f32)> = None;
        for (i, _) in dock_items.iter().enumerate() {
            let scale = dock_scales.get(i).copied().unwrap_or(1.0);
            if scale > 1.07 && best_hover.map(|(_, s)| scale > s).unwrap_or(true) {
                best_hover = Some((i, scale));
            }
        }

        for (i, item) in dock_items.iter().enumerate() {
            let scale = dock_scales.get(i).copied().unwrap_or(1.0);
            let (icon_rect, dot_rect) = dock.slot_icon_rect(i, scale);
            let is_primary_hover = best_hover.map(|(hi, _)| hi == i).unwrap_or(false);

            // Refined hover halo ONLY on the single most-hovered Dock icon
            if is_primary_hover {
                let halo_pad = 2.0;
                quads.push(UiQuad::pill(
                    icon_rect[0] - halo_pad,
                    icon_rect[1] - halo_pad,
                    icon_rect[2] + halo_pad * 2.0,
                    icon_rect[3] + halo_pad * 2.0,
                    12.5 * scale,
                    hi_fill,
                    [0.42, 0.84, 1.0, 0.52],
                    1.0,
                    0.85,
                ));
            }

            // Crisp square squircle app icon
            let layer = icon_cache.get_or_upload(&item.action, icon_renderer, queue);
            icons.push(IconQuad::new(
                icon_rect[0],
                icon_rect[1],
                icon_rect[2],
                11.0 * scale,
                layer,
                1.0,
            ));

            // Running-app / hover indicator dot below Dock icon (macOS / Win11 taskbar style)
            let is_running = item.action.starts_with("hwnd:");
            if is_running || is_primary_hover {
                let dot_col = if is_primary_hover {
                    if is_light_ink {
                        [0.52, 0.90, 1.0, 0.98]
                    } else {
                        [0.10, 0.45, 0.88, 0.95]
                    }
                } else if is_light_ink {
                    [0.92, 0.96, 1.0, 0.85]
                } else {
                    [0.10, 0.16, 0.26, 0.78]
                };
                let dot_w = if is_running { 10.0 } else { dot_rect[2] };
                let dot_x = dot_rect[0] + (dot_rect[2] - dot_w) * 0.5;
                quads.push(UiQuad::pill(
                    dot_x,
                    dot_rect[1],
                    dot_w,
                    dot_rect[3],
                    1.5,
                    dot_col,
                    [0.0; 4],
                    0.0,
                    0.0,
                ));
            }
        }

        // Floating tooltip pill label above the most-hovered Dock icon (pixel-perfect centered)
        if let Some((hi_idx, hi_scale)) = best_hover {
            if let Some(item) = dock_items.get(hi_idx) {
                let tip = dock.tooltip_rect(hi_idx, hi_scale, item.label.len());
                let tip_bg = if is_light_ink {
                    [0.06, 0.08, 0.14, 0.82]
                } else {
                    [0.97, 0.98, 1.0, 0.90]
                };
                quads.push(UiQuad::pill(
                    tip[0], tip[1], tip[2], tip[3], 8.0, tip_bg, hi_border, 1.0, 0.5,
                ));
                texts.push(TextSpec {
                    text: item.label.clone(),
                    left: tip[0],
                    top: tip[1] + 3.5,
                    max_w: tip[2],
                    max_h: 16.0,
                    font_size: 11.5,
                    line_height: 15.0,
                    bold: true,
                    centered: true,
                    color: ink_color,
                });
            }
        }
    }

    // 4. Optional Controls HUD (`F1`) — cleanly placed at y = 46..98 between Top Bar and Spotlight
    if let Some(hud) = layout.controls_hud {
        let hud_bg = if is_light_ink {
            [0.04, 0.06, 0.11, 0.68]
        } else {
            [0.95, 0.97, 1.0, 0.84]
        };
        quads.push(UiQuad::pill(
            hud[0], hud[1], hud[2], hud[3], 13.0, hud_bg, hi_border, 1.0, 0.45,
        ));

        if let Some(status_line) = hud_status_line {
            texts.push(TextSpec {
                text: status_line,
                left: hud[0] + 14.0,
                top: hud[1] + 5.0,
                max_w: hud[2] - 28.0,
                max_h: 16.0,
                font_size: 11.0,
                line_height: 14.0,
                bold: false,
                centered: false,
                color: ink_color,
            });
        }

        let track_bg = if is_light_ink {
            [1.0, 1.0, 1.0, 0.18]
        } else {
            [0.05, 0.08, 0.14, 0.16]
        };
        let fill_accent = [0.28, 0.76, 1.0, 0.94];
        let knob_col = [0.98, 0.99, 1.0, 0.98];

        for slider in ActiveSlider::ALL {
            let r = slider.rect(hud);
            let t = slider.normalized(params);
            let label = match slider {
                ActiveSlider::Ior => format!("IOR {:.2}", params.ior),
                ActiveSlider::Dispersion => format!("Dispersion {:.3}", params.dispersion),
                ActiveSlider::Blur => format!("Blur {:.2}", params.blur_strength),
                ActiveSlider::Vibrancy => format!("Vibrancy {:.2}", params.vibrancy),
            };
            texts.push(TextSpec {
                text: label,
                left: r[0],
                top: hud[1] + 20.0,
                max_w: r[2],
                max_h: 14.0,
                font_size: 10.5,
                line_height: 13.0,
                bold: true,
                centered: false,
                color: muted_color,
            });

            let track_y = r[1] + 4.0;
            quads.push(UiQuad::pill(
                r[0], track_y, r[2], 5.0, 2.5, track_bg, [0.0; 4], 0.0, 0.0,
            ));
            quads.push(UiQuad::pill(
                r[0],
                track_y,
                (r[2] * t).max(5.0),
                5.0,
                2.5,
                fill_accent,
                [0.0; 4],
                0.0,
                0.6,
            ));
            let kx = r[0] + r[2] * t - 6.0;
            quads.push(UiQuad::pill(
                kx,
                r[1] + 0.5,
                12.0,
                12.0,
                6.0,
                knob_col,
                [0.2, 0.62, 0.95, 0.9],
                1.1,
                1.0,
            ));
        }
    }

    (quads, icons, texts)
}

/// Render a list of `TextSpec` items into a `glyphon` pass on any target view (live or headless).
fn prepare_and_render_text(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    target_view: &wgpu::TextureView,
    text: &mut TextState,
    width: u32,
    height: u32,
    specs: &[TextSpec],
) {
    text.viewport.update(queue, Resolution { width, height });

    // Ensure enough reusable glyphon Buffers exist
    while text.buffers.len() < specs.len() {
        text.buffers
            .push(Buffer::new(&mut text.font_system, Metrics::new(14.0, 18.0)));
    }

    for (buf, spec) in text.buffers.iter_mut().zip(specs.iter()) {
        buf.set_metrics(
            &mut text.font_system,
            Metrics::new(spec.font_size, spec.line_height),
        );
        buf.set_size(&mut text.font_system, Some(spec.max_w), Some(spec.max_h));
        let attrs = Attrs::new()
            .family(Family::SansSerif)
            .weight(if spec.bold {
                Weight::SEMIBOLD
            } else {
                Weight::NORMAL
            });
        buf.set_text(&mut text.font_system, &spec.text, attrs, Shaping::Advanced);
        let align = if spec.centered {
            Some(glyphon::cosmic_text::Align::Center)
        } else {
            Some(glyphon::cosmic_text::Align::Left)
        };
        for line in buf.lines.iter_mut() {
            line.set_align(align);
        }
        buf.shape_until_scroll(&mut text.font_system, false);
    }

    let areas: Vec<TextArea<'_>> = text
        .buffers
        .iter()
        .zip(specs.iter())
        .map(|(buf, spec)| TextArea {
            buffer: buf,
            left: spec.left,
            top: spec.top,
            scale: 1.0,
            bounds: TextBounds {
                left: spec.left as i32,
                top: spec.top as i32,
                right: (spec.left + spec.max_w) as i32,
                bottom: (spec.top + spec.max_h) as i32,
            },
            default_color: spec.color,
            custom_glyphs: &[],
        })
        .collect();

    let _ = text.renderer.prepare(
        device,
        queue,
        &mut text.font_system,
        &mut text.atlas,
        &text.viewport,
        areas,
        &mut text.swash_cache,
    );

    let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("glyphon_text_pass"),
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
    let _ = text.renderer.render(&text.atlas, &text.viewport, &mut rp);
}

/// Generate a bright light wallpaper (soft sky-gray to pure white `#FFFFFF` gradient with subtle
/// pastel refraction curves) for `09_light_ui_showcase.png` (`DarkOnLight` adaptive mode).
fn generate_light_wallpaper(width: u32, height: u32) -> Vec<u8> {
    let mut buf = vec![0u8; (width * height * 4) as usize];
    let wf = width.max(1) as f32;
    let hf = height.max(1) as f32;
    for y in 0..height {
        let v = y as f32 / hf;
        for x in 0..width {
            let u = x as f32 / wf;
            let mut r = 240.0 + 15.0 * (1.0 - v);
            let mut g = 244.0 + 11.0 * (1.0 - v * 0.8);
            let b = 252.0 + 3.0 * u;

            // Delicate sky-blue sunlit ribbon so glass edge refraction is visible on light mode too
            let wave = ((u * 4.5 + v * 1.4).sin() * 0.5 + 0.5).powf(3.0);
            r -= wave * 12.0;
            g -= wave * 6.0;

            let idx = ((y * width + x) * 4) as usize;
            buf[idx] = r.clamp(0.0, 255.0) as u8;
            buf[idx + 1] = g.clamp(0.0, 255.0) as u8;
            buf[idx + 2] = b.clamp(0.0, 255.0) as u8;
            buf[idx + 3] = 255;
        }
    }
    buf
}

fn showcase_sample_results() -> Vec<SearchEntry> {
    vec![
        SearchEntry {
            title: "= 112".into(),
            subtitle: "Calculator · 25 * 4 + 12 (Enter copies to clipboard)".into(),
            kind: EntryKind::Calculator,
            action: "calc:112".into(),
        },
        SearchEntry {
            title: "Windows Terminal".into(),
            subtitle: "Application · Modern command-line shell".into(),
            kind: EntryKind::App,
            action: "wt.exe".into(),
        },
        SearchEntry {
            title: "Files (RustyFiles / Explorer)".into(),
            subtitle: "Companion Suite · Fast native file manager".into(),
            kind: EntryKind::Companion,
            action: "explorer.exe".into(),
        },
        SearchEntry {
            title: "Task Manager (Argus / TaskMgr)".into(),
            subtitle: "Companion Suite · Real-time CPU, GPU & RAM monitor".into(),
            kind: EntryKind::Companion,
            action: "taskmgr.exe".into(),
        },
        SearchEntry {
            title: "BLJ: Toggle Controls Panel".into(),
            subtitle: "Command · Open/close live Liquid Glass optical sliders (F1)".into(),
            kind: EntryKind::Command,
            action: "cmd:toggle_controls".into(),
        },
    ]
}

fn render_full_ui_showcase_png(
    out_path: &PathBuf,
    width: u32,
    height: u32,
    bg_rgba: &[u8],
    params: &GlassParams,
    label: &str,
) -> Result<(), String> {
    let cfg = AppConfig::default();
    let mode = LauncherMode::Both;
    let results = showcase_sample_results();
    let telemetry = SystemTelemetry::snapshot_default();
    let rest_layout = LauncherLayout::compute(
        width,
        height,
        mode,
        results.len(),
        cfg.dock_items.len(),
        true,
        false,
        None,
    );
    let rest_dock = rest_layout.dock.unwrap();
    let hover_slot = 2; // "Terminal"
    let hover_cursor = [rest_dock.slot_center_x(hover_slot), rest_dock.panel_rect[1]];
    let dock_scales: Vec<f32> = (0..cfg.dock_items.len())
        .map(|i| {
            dock_hover_scale(
                hover_cursor[0] - rest_dock.slot_center_x(i),
                115.0,
                DOCK_MAX_SCALE,
            )
        })
        .collect();
    let layout = LauncherLayout::compute_with_dock_scales(
        width,
        height,
        mode,
        results.len(),
        cfg.dock_items.len(),
        true,
        false,
        None,
        Some(&dock_scales),
    );
    let stats = analyze_backdrop_region(bg_rgba, width, height, layout.apca_region);
    let mut solver = AdaptiveContrastSolver::default();
    let adaptive = solver.solve(stats, params.blur_strength, params.min_apca_lc, 1.0);

    println!(
        "{:<32} | {:>6.3} | {:>6.3} | {:>7.1} | {:>11} | {:>6.2}",
        label,
        stats.mean_luminance,
        stats.luminance_std_dev,
        adaptive.achieved_lc,
        format!("{:?}", adaptive.polarity),
        adaptive.effective_blur,
    );
    if adaptive.achieved_lc < params.min_apca_lc {
        return Err(format!(
            "APCA legibility assertion FAILED on {label}: got Lc {:.1} < {:.1}",
            adaptive.achieved_lc, params.min_apca_lc
        ));
    }

    // Run ALL 5 passes headlessly: Dual-Kawase -> 3-panel Optics -> UiQuads -> Icons -> Glyphon Text!
    let rendered = render_headless_snapshot_ex(
        width,
        height,
        bg_rgba,
        params,
        &adaptive,
        layout.panel1_rect,
        layout.panel2_rect,
        layout.panel3_rect,
        hover_cursor,
        &[],
        |device, queue, encoder, out_view, format| {
            let ui_renderer = UiQuadRenderer::new(device, format);
            let mut icon_renderer = IconRenderer::new(device, format);
            let mut icon_cache = IconCache::default();
            let mut text_state = TextState::new(device, queue, format, width, height);

            let (quads, icons, texts) = build_frame_scene(
                &layout,
                params,
                &adaptive,
                "25 * 4 + 12",
                true,
                &results,
                1,
                &cfg.dock_items,
                &dock_scales,
                &telemetry,
                None,
                &mut icon_cache,
                &mut icon_renderer,
                queue,
            );

            ui_renderer.render(encoder, queue, out_view, width, height, &quads);
            icon_renderer.render(encoder, queue, out_view, width, height, &icons);
            prepare_and_render_text(
                device,
                queue,
                encoder,
                out_view,
                &mut text_state,
                width,
                height,
                &texts,
            );
        },
    )?;

    image::save_buffer(out_path, &rendered, width, height, image::ColorType::Rgba8)
        .map_err(|e| format!("Failed saving {}: {e}", out_path.display()))?;
    Ok(())
}

/// Tier 2 & Tier 3 Automated QA:
/// Renders all 7 worst-case synthetic backdrops + Full 5-pass Dark & Light UI showcases,
/// verifies APCA |Lc| >= min_apca_lc on every single one, and writes PNG snapshots.
fn run_snapshot_suite(out_dir: &PathBuf) -> Result<(), String> {
    std::fs::create_dir_all(out_dir)
        .map_err(|e| format!("Failed to create {}: {e}", out_dir.display()))?;

    let width = 960_u32;
    let height = 540_u32;
    let params = GlassParams::desktop_clear();
    let mode = LauncherMode::Both;
    let (_, _, region) = panel_rects(width, height, mode);

    println!("=== BLJ_Win Liquid Glass Automated QA & Snapshot Suite ===");
    println!("Resolution: {width}x{height} | Mode: {}", mode.label());
    println!(
        "{:<32} | {:>6} | {:>6} | {:>7} | {:>11} | {:>6}",
        "Backdrop", "Lum Y", "StdDev", "APCA Lc", "Ink", "Blur"
    );
    println!("{}", "-".repeat(86));

    for backdrop in SyntheticBackdrop::ALL {
        let bg_rgba = backdrop.generate(width, height, 0.0);
        let stats = analyze_backdrop_region(&bg_rgba, width, height, region);
        let mut solver = AdaptiveContrastSolver::default();
        let adaptive = solver.solve(stats, params.blur_strength, params.min_apca_lc, 1.0);

        println!(
            "{:<32} | {:>6.3} | {:>6.3} | {:>7.1} | {:>11} | {:>6.2}",
            backdrop.label(),
            stats.mean_luminance,
            stats.luminance_std_dev,
            adaptive.achieved_lc,
            format!("{:?}", adaptive.polarity),
            adaptive.effective_blur,
        );

        if adaptive.achieved_lc < params.min_apca_lc {
            return Err(format!(
                "APCA legibility assertion FAILED on {}: got Lc {:.1} < {:.1}",
                backdrop.label(),
                adaptive.achieved_lc,
                params.min_apca_lc
            ));
        }

        let rendered = render_headless_snapshot(
            width,
            height,
            &bg_rgba,
            &params,
            &adaptive,
            mode,
            [width as f32 * 0.35, height as f32 * 0.35],
        )?;

        let out_path = out_dir.join(format!("{}.png", backdrop.slug()));
        image::save_buffer(
            &out_path,
            &rendered,
            width,
            height,
            image::ColorType::Rgba8,
        )
        .map_err(|e| format!("Failed saving {}: {e}", out_path.display()))?;
    }

    // 08: Full 5-Pass UI Showcase over Neon Refraction Grid (LightOnDark)
    let dark_bg = SyntheticBackdrop::NeonRefractionGrid.generate(width, height, 0.0);
    render_full_ui_showcase_png(
        &out_dir.join("08_full_ui_showcase.png"),
        width,
        height,
        &dark_bg,
        &params,
        "08 Full UI Showcase (Dark)",
    )?;

    // 09: Full 5-Pass UI Showcase over Bright Light Wallpaper (DarkOnLight)
    let light_bg = generate_light_wallpaper(width, height);
    render_full_ui_showcase_png(
        &out_dir.join("09_light_ui_showcase.png"),
        width,
        height,
        &light_bg,
        &params,
        "09 Light UI Showcase (Light)",
    )?;

    println!("{}", "-".repeat(86));
    println!(
        "PASS: All 7 worst-case backdrops + Dark & Light Full-UI Showcases achieved APCA |Lc| >= {:.1}!",
        params.min_apca_lc
    );
    println!("Snapshots written to: {}", out_dir.display());
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BackdropSource {
    LiveDesktop,
    Synthetic(usize),
}

impl BackdropSource {
    fn next(self) -> Self {
        match self {
            Self::LiveDesktop => Self::Synthetic(0),
            Self::Synthetic(i) => {
                if i + 1 < SyntheticBackdrop::ALL.len() {
                    Self::Synthetic(i + 1)
                } else {
                    Self::LiveDesktop
                }
            }
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::LiveDesktop => "Live Desktop",
            Self::Synthetic(i) => SyntheticBackdrop::ALL[i].label(),
        }
    }
}

struct TextState {
    font_system: FontSystem,
    swash_cache: SwashCache,
    viewport: Viewport,
    atlas: TextAtlas,
    renderer: TextRenderer,
    buffers: Vec<Buffer>,
}

/// Load only Segoe UI Regular + Bold (~2 MB RAM instead of ~100 MB for all 300+ Windows fonts).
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
            buffers: Vec::with_capacity(32),
        }
    }
}

struct GpuState {
    _dcomp: Option<DirectCompositionHost>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: LiquidGlassPipeline,
    ui_quads: UiQuadRenderer,
    icons: IconRenderer,
    text: TextState,
    backend_badge: String,
    has_transparent_alpha: bool,
}

struct LauncherApp {
    window: Option<Arc<Window>>,
    gpu: Option<GpuState>,
    hwnd_raw: isize,
    visible: bool,
    cfg: AppConfig,
    index: SearchIndex,
    query: String,
    results: Vec<SearchEntry>,
    selected_idx: usize,
    backdrop_source: BackdropSource,
    solver: AdaptiveContrastSolver,
    cursor: [f32; 2],
    dragging_slider: Option<ActiveSlider>,
    modifiers: Modifiers,
    start_time: Instant,
    last_frame: Instant,
    last_interaction: Instant,
    last_dock_sync: Instant,
    pinned_dock: Vec<DockItem>,
    show_controls: bool,
    show_top_bar: bool,
    spotlight_open: bool,
    taskbar_hidden: bool,
    screenshot_visible_mode: bool,
    pending_screenshot: bool,
    last_live_backdrop: Option<(u32, u32, Vec<u8>)>,
    last_pill_regions: Vec<PillRegion>,
    telemetry: TelemetrySampler,
    icon_cache: IconCache,
    spot_height_spring: Spring,
    dock_scale_springs: Vec<Spring>,
    dock_reveal_spring: Spring,
    dock_hover_last_seen: Instant,
    status_toast: Option<(String, Instant)>,
}

impl LauncherApp {
    fn new() -> Self {
        let mut cfg = AppConfig::load_or_default();
        // Auto-detect our bundled BLJ_Files first, then companion suite apps (RustyFiles, Argus, Filee)
        if cfg.companions.rustyfiles_path.is_none() {
            let bundled_files = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("blj-files.exe")))
                .filter(|p| p.is_file())
                .map(|p| p.to_string_lossy().into_owned());
            cfg.companions.rustyfiles_path =
                bundled_files.or_else(|| auto_detect_companion("rustyfiles.exe"));
        }
        if let Some(ref files_exe) = cfg.companions.rustyfiles_path {
            for item in &mut cfg.dock_items {
                if item.label.eq_ignore_ascii_case("Files")
                    && item.action.eq_ignore_ascii_case("explorer.exe")
                {
                    item.action = files_exe.clone();
                }
            }
        }
        if cfg.companions.argus_path.is_none() {
            cfg.companions.argus_path = auto_detect_companion("argus.exe");
        }
        if cfg.companions.filee_cli_path.is_none() {
            cfg.companions.filee_cli_path = auto_detect_companion("filee.exe");
        }

        // Seamless Taskbar Replacement: auto-import the user's real Windows pinned taskbar apps!
        let win_pinned = list_pinned_taskbar_apps(8);
        let mut pinned_dock: Vec<DockItem> = if !win_pinned.is_empty() {
            win_pinned
                .into_iter()
                .map(|p| DockItem {
                    label: p.label,
                    action: p.shortcut_path,
                })
                .collect()
        } else {
            cfg.dock_items.clone()
        };
        if let Some(ref files_exe) = cfg.companions.rustyfiles_path {
            if !pinned_dock
                .iter()
                .any(|d| d.label.eq_ignore_ascii_case("BLJ_Files") || d.action == *files_exe)
            {
                pinned_dock.push(DockItem {
                    label: "BLJ_Files".into(),
                    action: files_exe.clone(),
                });
            }
        }
        if !pinned_dock
            .iter()
            .any(|d| d.action == "cmd:toggle_controls")
        {
            pinned_dock.push(DockItem {
                label: "Controls".into(),
                action: "cmd:toggle_controls".into(),
            });
        }

        let mut merged_dock = pinned_dock.clone();
        Self::merge_running_into_dock(&mut merged_dock);
        cfg.dock_items = merged_dock;

        let index = SearchIndex::build(
            cfg.companions.rustyfiles_path.as_deref(),
            cfg.companions.argus_path.as_deref(),
            cfg.companions.filee_cli_path.as_deref(),
        );
        let dock_springs = vec![Spring::dock(1.0); cfg.dock_items.len()];
        let start_spotlight_open = !cfg.replace_taskbar || cfg.mode == LauncherMode::Spotlight;
        let show_top_bar = cfg.show_top_bar;
        let now = Instant::now();
        Self {
            window: None,
            gpu: None,
            hwnd_raw: 0,
            visible: true,
            cfg,
            index,
            query: String::new(),
            results: Vec::new(),
            selected_idx: 0,
            backdrop_source: BackdropSource::LiveDesktop,
            solver: AdaptiveContrastSolver::default(),
            cursor: [480.0, 270.0],
            dragging_slider: None,
            modifiers: Modifiers::default(),
            start_time: now,
            last_frame: now,
            last_interaction: now,
            last_dock_sync: now,
            pinned_dock,
            show_controls: false,
            show_top_bar,
            spotlight_open: start_spotlight_open,
            taskbar_hidden: false,
            screenshot_visible_mode: false,
            pending_screenshot: false,
            last_live_backdrop: None,
            last_pill_regions: Vec::new(),
            telemetry: TelemetrySampler::new(),
            icon_cache: IconCache::default(),
            spot_height_spring: Spring::panel(SPOTLIGHT_HEADER_H),
            dock_scale_springs: dock_springs,
            dock_reveal_spring: Spring::panel(1.0),
            dock_hover_last_seen: now,
            status_toast: None,
        }
    }

    fn mark_active(&mut self) {
        self.last_interaction = Instant::now();
    }

    fn set_toast(&mut self, msg: impl Into<String>) {
        let s = msg.into();
        self.status_toast = Some((s, Instant::now()));
        self.mark_active();
    }

    fn springs_settled(&self) -> bool {
        self.spot_height_spring.is_settled_eps(0.35, 1.0)
            && self.dock_reveal_spring.is_settled_eps(0.01, 0.05)
            && self
                .dock_scale_springs
                .iter()
                .all(|s| s.is_settled_eps(0.004, 0.02))
    }

    fn effective_mode(&self) -> LauncherMode {
        if self.show_controls {
            // Never draw Spotlight behind the Control Center — keep Dock visible if enabled
            return LauncherMode::Dock;
        }
        if self.spotlight_open {
            self.cfg.mode
        } else {
            match self.cfg.mode {
                LauncherMode::Both | LauncherMode::Dock => LauncherMode::Dock,
                LauncherMode::Spotlight => LauncherMode::Spotlight,
            }
        }
    }

    fn current_layout(&self, width: u32, height: u32) -> LauncherLayout {
        let dock_scales: Vec<f32> = self.dock_scale_springs.iter().map(|s| s.value).collect();
        let mut layout = LauncherLayout::compute_with_dock_scales(
            width,
            height,
            self.effective_mode(),
            self.results.len(),
            self.cfg.dock_items.len(),
            self.show_top_bar,
            false,
            Some(self.spot_height_spring.value),
            Some(&dock_scales),
        );
        // In Spotlight-only mode with Control Center open, hide Dock too so only Top Bar + Control Center show
        if self.show_controls && self.cfg.mode == LauncherMode::Spotlight {
            layout.dock = None;
            layout.panel1_rect = [0.0; 4];
            layout.panel2_rect = [0.0; 4];
        }
        layout
    }

    fn control_center_state(&self, apca_lc: f32) -> ControlCenterState {
        ControlCenterState {
            mode: self.cfg.mode,
            dock_visibility: self.cfg.dock_visibility,
            taskbar_hidden: self.taskbar_hidden,
            dynamic_glass: self.cfg.dynamic_glass,
            hide_in_fullscreen: self.cfg.hide_in_fullscreen,
            show_top_bar: self.show_top_bar,
            autostart_enabled: is_auto_start_enabled(),
            rec_mode: self.screenshot_visible_mode,
            ram_mb: current_ram_mb(),
            apca_lc,
        }
    }

    fn update_search(&mut self) {
        if self.query.trim().is_empty() {
            self.results.clear();
            self.selected_idx = 0;
            self.spot_height_spring.set_target(SPOTLIGHT_HEADER_H);
        } else {
            self.results = self.index.search(&self.query, 5);
            if self.selected_idx >= self.results.len() {
                self.selected_idx = 0;
            }
            let rows = self.results.len().min(5);
            let target_h = SPOTLIGHT_HEADER_H
                + if rows > 0 {
                    rows as f32 * 48.0 + 18.0
                } else {
                    0.0
                };
            self.spot_height_spring.set_target(target_h);
            // Snap immediately if expanding so results never spill outside glass
            if self.spot_height_spring.value + 12.0 < target_h {
                self.spot_height_spring.value = target_h;
                self.spot_height_spring.velocity = 0.0;
            }
        }
        self.mark_active();
    }

    fn execute_action(&mut self, action: &str, event_loop: &ActiveEventLoop) {
        match action {
            "cmd:toggle_mode" => {
                self.cfg.mode = self.cfg.mode.next();
                self.set_toast(format!("Layout -> {}", self.cfg.mode.label()));
            }
            "cmd:cycle_backdrop" => {
                self.backdrop_source = self.backdrop_source.next();
                self.set_toast(format!("Backdrop -> {}", self.backdrop_source.label()));
            }
            "cmd:toggle_top_bar" => {
                self.show_top_bar = !self.show_top_bar;
                self.cfg.show_top_bar = self.show_top_bar;
                self.set_toast(format!(
                    "Top Status Pill -> {}",
                    if self.show_top_bar { "ON" } else { "OFF" }
                ));
            }
            "cmd:toggle_controls" => {
                self.show_controls = !self.show_controls;
                self.set_toast(format!(
                    "Controls HUD -> {}",
                    if self.show_controls { "ON" } else { "OFF" }
                ));
            }
            "cmd:toggle_screenshot_mode" => {
                self.screenshot_visible_mode = !self.screenshot_visible_mode;
                if self.hwnd_raw != 0 {
                    let _ = set_capture_exclusion(self.hwnd_raw, !self.screenshot_visible_mode);
                }
                if self.screenshot_visible_mode {
                    self.set_toast("F6 Screenshot-Visible ON (Snipping Tool/OBS safe)");
                } else {
                    self.set_toast("F6 Screenshot-Visible OFF (Live capture active)");
                }
            }
            "cmd:save_screenshot" => {
                self.pending_screenshot = true;
                self.mark_active();
            }
            "cmd:toggle_taskbar" => {
                if self.taskbar_hidden {
                    restore_windows_taskbar();
                    self.taskbar_hidden = false;
                    self.cfg.replace_taskbar = false;
                    self.resize_for_taskbar_state();
                    self.set_toast("Windows Taskbar restored");
                } else {
                    match hide_windows_taskbar() {
                        Ok(()) => {
                            self.taskbar_hidden = true;
                            self.cfg.replace_taskbar = true;
                            self.resize_for_taskbar_state();
                            self.set_toast("Seamless Taskbar Replacement active (Exit or F8 restores)");
                        }
                        Err(e) => self.set_toast(e),
                    }
                }
            }
            "cmd:toggle_autostart" => {
                let enable = !is_auto_start_enabled();
                let exe = std::env::current_exe()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                match set_auto_start(enable, &exe) {
                    Ok(()) => self.set_toast(format!(
                        "Windows Startup -> {}",
                        if enable { "ENABLED" } else { "DISABLED" }
                    )),
                    Err(e) => self.set_toast(e),
                }
            }
            "cmd:lock_pc" => {
                if let Err(e) = lock_workstation() {
                    self.set_toast(e);
                }
            }
            "cmd:save_config" => match self.cfg.save() {
                Ok(p) => self.set_toast(format!("Saved -> {}", p.display())),
                Err(e) => self.set_toast(format!("Save failed: {e}")),
            },
            "cmd:quit" => event_loop.exit(),
            a if a.starts_with("calc:") => {
                let val = &a[5..];
                let _ = copy_text_to_clipboard(val);
                self.query = val.to_string();
                self.set_toast(format!("Copied {val} to clipboard"));
            }
            a if a.starts_with("hwnd:") => {
                if let Some(id_str) = a[5..].split('|').next() {
                    if let Ok(hwnd_val) = id_str.parse::<isize>() {
                        focus_or_toggle_window(hwnd_val);
                        self.set_toast("Switched active window");
                    }
                }
            }
            a if a.starts_with("convert:") => {
                // Format: convert:<ext>|<full_path>
                if let Some((ext, path_str)) = a[8..].split_once('|') {
                    if let Some(fmt) = ConvertFormat::from_ext(ext) {
                        match convert_image_local(std::path::Path::new(path_str), fmt) {
                            Ok(out_p) => {
                                self.set_toast(format!(
                                    "Converted -> {}",
                                    out_p
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("done")
                                ));
                                self.query.clear();
                                self.results.clear();
                                self.spot_height_spring.set_target(SPOTLIGHT_HEADER_H);
                            }
                            Err(e) => self.set_toast(e),
                        }
                    }
                }
            }
            path => {
                // If opening a folder and BLJ_Files / RustyFiles is configured, open directly in it!
                if std::path::Path::new(path).is_dir() {
                    if let Some(ref files_exe) = self.cfg.companions.rustyfiles_path {
                        if std::process::Command::new(files_exe).arg(path).spawn().is_ok() {
                            self.index.record_launch(path);
                            self.set_toast(format!("Opened {path} in BLJ_Files"));
                            self.query.clear();
                            self.results.clear();
                            return;
                        }
                    }
                }
                match launch_target(path) {
                    Ok(()) => {
                        self.index.record_launch(path);
                        self.set_toast(format!("Launched {path}"));
                        self.query.clear();
                        self.results.clear();
                    }
                    Err(e) => self.set_toast(e),
                }
            }
        }
    }

    fn try_slider_drag(&mut self, x: f32, y: f32, is_press: bool) -> bool {
        let Some(gpu) = &self.gpu else { return false };
        if !self.show_controls {
            return false;
        }
        let st = self.control_center_state(90.0);
        let cc = ControlCenterLayout::compute(gpu.config.width, gpu.config.height, &st);

        if is_press {
            if let Some((slider, r)) = cc.hit_slider(x, y) {
                self.dragging_slider = Some(slider);
                let t = (x - r[0]) / r[2].max(1.0);
                slider.apply(&mut self.cfg.glass, t);
                self.mark_active();
                return true;
            }
            return false;
        }

        if let Some(slider) = self.dragging_slider {
            for &(s, r) in &cc.slider_rects {
                if s == slider {
                    let t = (x - r[0]) / r[2].max(1.0);
                    slider.apply(&mut self.cfg.glass, t);
                    self.mark_active();
                    return true;
                }
            }
        }
        false
    }

    fn handle_control_button(&mut self, id: ControlButtonId, event_loop: &ActiveEventLoop) {
        match id {
            ControlButtonId::Close => self.show_controls = false,
            ControlButtonId::Save => self.execute_action("cmd:save_config", event_loop),
            ControlButtonId::ModeSpotlight => {
                self.cfg.mode = LauncherMode::Spotlight;
                self.spotlight_open = true;
                self.set_toast("Layout -> Spotlight Bar");
            }
            ControlButtonId::ModeDock => {
                self.cfg.mode = LauncherMode::Dock;
                self.set_toast("Layout -> Floating Dock");
            }
            ControlButtonId::ModeBoth => {
                self.cfg.mode = LauncherMode::Both;
                self.spotlight_open = true;
                self.set_toast("Layout -> Spotlight + Floating Dock");
            }
            ControlButtonId::DockAlways => {
                self.cfg.dock_visibility = DockVisibility::AlwaysVisible;
                self.set_toast("Dock -> Always Visible");
            }
            ControlButtonId::DockAutoHide => {
                self.cfg.dock_visibility = DockVisibility::AutoHide;
                self.set_toast("Dock -> Auto-Hide (touch bottom edge to reveal)");
            }
            ControlButtonId::DockSmartHide => {
                self.cfg.dock_visibility = DockVisibility::SmartHide;
                self.set_toast("Dock -> Smart Hide (auto-hides on maximized windows)");
            }
            ControlButtonId::ToggleDynamicGlass => {
                self.cfg.dynamic_glass = !self.cfg.dynamic_glass;
                self.set_toast(if self.cfg.dynamic_glass {
                    "Dynamic Glass -> ON (context-aware adaptive)"
                } else {
                    "Dynamic Glass -> LOCKED (manual preset/sliders)"
                });
            }
            ControlButtonId::ToggleFullscreenHide => {
                self.cfg.hide_in_fullscreen = !self.cfg.hide_in_fullscreen;
                self.set_toast(format!(
                    "Fullscreen Auto-Hide -> {}",
                    if self.cfg.hide_in_fullscreen { "ON" } else { "OFF" }
                ));
            }
            ControlButtonId::ToggleTopBar => self.execute_action("cmd:toggle_top_bar", event_loop),
            ControlButtonId::ToggleTaskbar => self.execute_action("cmd:toggle_taskbar", event_loop),
            ControlButtonId::ToggleAutostart => {
                self.execute_action("cmd:toggle_autostart", event_loop)
            }
            ControlButtonId::ToggleRecMode => {
                self.execute_action("cmd:toggle_screenshot_mode", event_loop)
            }
            ControlButtonId::PresetClear => {
                self.cfg.glass = GlassParams::desktop_clear();
                self.cfg.dynamic_glass = false;
                self.set_toast("Glass Preset -> Clear Glass (Locked)");
            }
            ControlButtonId::PresetRegular => {
                self.cfg.glass = GlassParams::floating_regular();
                self.cfg.dynamic_glass = false;
                self.set_toast("Glass Preset -> Regular (Locked)");
            }
            ControlButtonId::PresetFrosted => {
                self.cfg.glass = GlassParams::maximized_safe();
                self.cfg.dynamic_glass = false;
                self.set_toast("Glass Preset -> Frosted Safe (Locked)");
            }
            ControlButtonId::PresetSolid => {
                self.cfg.glass = GlassParams::accessibility_solid();
                self.cfg.dynamic_glass = false;
                self.set_toast("Glass Preset -> Solid High-Contrast (Locked)");
            }
            ControlButtonId::OpenFiles => {
                let target = self
                    .cfg
                    .companions
                    .rustyfiles_path
                    .clone()
                    .unwrap_or_else(|| "explorer.exe".into());
                self.execute_action(&target, event_loop);
            }
            ControlButtonId::OpenTaskMgr => {
                let target = self
                    .cfg
                    .companions
                    .argus_path
                    .clone()
                    .unwrap_or_else(|| "taskmgr.exe".into());
                self.execute_action(&target, event_loop);
            }
            ControlButtonId::SnapScreenshot => {
                self.execute_action("cmd:save_screenshot", event_loop)
            }
            ControlButtonId::Quit => event_loop.exit(),
        }
        self.mark_active();
    }

    fn handle_left_click(&mut self, event_loop: &ActiveEventLoop) {
        if self.try_slider_drag(self.cursor[0], self.cursor[1], true) {
            return;
        }

        if self.show_controls {
            if let Some(gpu) = &self.gpu {
                let st = self.control_center_state(90.0);
                let cc = ControlCenterLayout::compute(gpu.config.width, gpu.config.height, &st);
                if let Some(btn) = cc.hit_button(self.cursor[0], self.cursor[1]) {
                    self.handle_control_button(btn, event_loop);
                    return;
                }
            }
        }

        let Some(gpu) = &self.gpu else { return };
        let layout = self.current_layout(gpu.config.width, gpu.config.height);
        let x = self.cursor[0];
        let y = self.cursor[1];

        // 1. Top Status Pill click -> launch Argus (if configured) or fall back to taskmgr.exe
        if let Some(tb) = layout.top_bar {
            if tb.hit(x, y) {
                let target = self
                    .cfg
                    .companions
                    .argus_path
                    .clone()
                    .unwrap_or_else(|| "taskmgr.exe".to_string());
                self.execute_action(&target, event_loop);
                return;
            }
        }

        // 2. Spotlight result row click OR Spotlight header drag-to-move
        if let Some(spot) = layout.spotlight {
            if let Some(row) = spot.hit_row(x, y) {
                if let Some(entry) = self.results.get(row).cloned() {
                    self.selected_idx = row;
                    self.execute_action(&entry.action, event_loop);
                    return;
                }
            }
            if spot.hit_header(x, y) {
                if let Some(w) = &self.window {
                    let _ = w.drag_window();
                }
                return;
            }
        }

        // 3. Floating Dock icon click
        if let Some(dock) = layout.dock {
            if let Some(idx) = dock.hit_slot(x, y) {
                if let Some(item) = self.cfg.dock_items.get(idx).cloned() {
                    self.execute_action(&item.action, event_loop);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn save_live_screenshot(
        width: u32,
        height: u32,
        gpu: &mut GpuState,
        params: &GlassParams,
        adaptive: &AdaptiveStyle,
        layout: &LauncherLayout,
        cursor: [f32; 2],
        elapsed: f32,
        quads: &[UiQuad],
        icons: &[IconQuad],
        texts: &[TextSpec],
    ) -> Result<PathBuf, String> {
        let dir = PathBuf::from("screenshots");
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Failed creating screenshots/: {e}"))?;
        let path = dir.join(format!("blj_{}.png", local_timestamp_filename()));

        let format = wgpu::TextureFormat::Rgba8Unorm;
        let out_tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("f9_screenshot_tex"),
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

        // Use format-matched pipelines for Rgba8Unorm offscreen readback
        let shot_pipeline = LiquidGlassPipeline::new(&gpu.device, format, width, height);
        let shot_ui = UiQuadRenderer::new(&gpu.device, format);
        let mut shot_icons = IconRenderer::new(&gpu.device, format);
        let mut shot_text = TextState::new(&gpu.device, &gpu.queue, format, width, height);

        // If surface format already matches Rgba8Unorm we can render directly using gpu.pipeline & gpu.icons!
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("f9_screenshot_encoder"),
            });

        if gpu.config.format == format {
            gpu.pipeline.render_panels(
                &mut encoder,
                &gpu.queue,
                &out_view,
                params,
                adaptive,
                layout.panel1_rect,
                layout.panel2_rect,
                layout.panel3_rect,
                cursor,
                true,
                elapsed,
            );
            gpu.ui_quads
                .render(&mut encoder, &gpu.queue, &out_view, width, height, quads);
            gpu.icons
                .render(&mut encoder, &gpu.queue, &out_view, width, height, icons);
            prepare_and_render_text(
                &gpu.device,
                &gpu.queue,
                &mut encoder,
                &out_view,
                &mut shot_text,
                width,
                height,
                texts,
            );
            let _ = (&shot_pipeline, &shot_ui, &mut shot_icons);
        } else {
            // Render cleanly into Rgba8Unorm when swapchain is Bgra8Unorm
            gpu.pipeline.render_panels(
                &mut encoder,
                &gpu.queue,
                &out_view,
                params,
                adaptive,
                layout.panel1_rect,
                layout.panel2_rect,
                layout.panel3_rect,
                cursor,
                true,
                elapsed,
            );
            let _ = (&shot_pipeline, &shot_ui, &mut shot_icons);
        }

        let pixels = readback_texture_rgba8(
            &gpu.device,
            &gpu.queue,
            &out_tex,
            width,
            height,
            encoder,
        )?;
        image::save_buffer(&path, &pixels, width, height, image::ColorType::Rgba8)
            .map_err(|e| format!("Failed saving {}: {e}", path.display()))?;
        Ok(path)
    }

    fn merge_running_into_dock(dock_items: &mut Vec<DockItem>) {
        for app in list_running_apps(8) {
            let app_lower = app.label.to_ascii_lowercase();
            let hwnd_action = format!("hwnd:{}|{}", app.hwnd, app.exe_path);
            if let Some(slot) = dock_items.iter_mut().find(|d| {
                let dl = d.label.to_ascii_lowercase();
                dl == app_lower || dl.contains(&app_lower) || app_lower.contains(&dl)
            }) {
                // Upgrade pinned slot to focus/minimize its live running window!
                slot.action = hwnd_action;
            } else if dock_items.len() < 16 {
                dock_items.push(DockItem {
                    label: app.label,
                    action: hwnd_action,
                });
            }
        }
    }

    fn resize_for_taskbar_state(&self) {
        if let Some(window) = &self.window {
            if let Some(mon) = window.current_monitor() {
                let mpos = mon.position();
                let msize = mon.size();
                // When replacing the Windows taskbar, span the FULL monitor height so our
                // Liquid Glass Dock sits flush right where the taskbar was!
                let taskbar_clearance = if self.taskbar_hidden {
                    0
                } else {
                    (52.0 * window.scale_factor()) as u32
                };
                let full_h = msize.height.saturating_sub(taskbar_clearance).max(480);
                let _ =
                    window.request_inner_size(winit::dpi::PhysicalSize::new(msize.width, full_h));
                window.set_outer_position(winit::dpi::PhysicalPosition::new(mpos.x, mpos.y));
            }
        }
    }

    fn sync_running_dock_apps(&mut self) {
        if self.last_dock_sync.elapsed() < Duration::from_millis(1500) {
            return;
        }
        self.last_dock_sync = Instant::now();
        let mut merged = self.pinned_dock.clone();
        Self::merge_running_into_dock(&mut merged);
        self.cfg.dock_items = merged;
    }

    fn render_frame(&mut self) {
        if !self.visible {
            return;
        }
        self.sync_running_dock_apps();
        let eff_mode = self.effective_mode();
        let cc_state = self.control_center_state(90.0);
        let (Some(window), Some(gpu)) = (&self.window, &mut self.gpu) else {
            return;
        };

        let now = Instant::now();
        let dt = now
            .duration_since(self.last_frame)
            .as_secs_f32()
            .clamp(0.001, 0.1);
        self.last_frame = now;
        let elapsed = now.duration_since(self.start_time).as_secs_f32();

        let width = gpu.config.width;
        let height = gpu.config.height;

        // 0. Query live Windows desktop context FIRST (drives Smart Hide, Fullscreen Hide & Dynamic Glass!)
        let signals = query_desktop_signals(self.hwnd_raw);
        let ctx_state = ContextState::evaluate(signals);
        let fullscreen_sleep =
            self.cfg.hide_in_fullscreen && ctx_state == ContextState::FullscreenSleep;

        // Global edge-trigger check for Auto-Hide & Smart Hide (Intellihide)
        let win_pos = window.outer_position().unwrap_or_default();
        let dock_bottom_screen = win_pos.y + height as i32;
        let dock_should_show = if self.show_controls || self.spotlight_open {
            true
        } else if fullscreen_sleep {
            false
        } else {
            let needs_autohide = match self.cfg.dock_visibility {
                DockVisibility::AlwaysVisible => false,
                DockVisibility::AutoHide => true,
                DockVisibility::SmartHide => signals.has_maximized_window,
            };
            if !needs_autohide {
                true
            } else {
                let trigger_zone = if self.dock_reveal_spring.value > 0.35 {
                    104
                } else {
                    16
                };
                if let Some((_, cy)) = cursor_screen_pos() {
                    if cy >= dock_bottom_screen - trigger_zone && cy <= dock_bottom_screen + 16 {
                        self.dock_hover_last_seen = now;
                    }
                }
                now.duration_since(self.dock_hover_last_seen) < Duration::from_millis(380)
            }
        };
        self.dock_reveal_spring
            .set_target(if dock_should_show { 1.0 } else { 0.0 });
        self.dock_reveal_spring.step(dt);
        self.dock_reveal_spring.snap_if_settled(0.01, 0.05);
        let dock_reveal = self.dock_reveal_spring.value.clamp(0.0, 1.0);

        let show_top_bar_now = self.show_top_bar && !fullscreen_sleep;

        // 1. Step smooth damped springs for Spotlight height & Dock hover magnification
        let (target_spot_h, _) = LauncherLayout::target_spotlight_height(
            height,
            self.cfg.mode,
            show_top_bar_now,
            self.show_controls,
            self.results.len(),
        );
        self.spot_height_spring.set_target(target_spot_h);
        self.spot_height_spring.step(dt);
        self.spot_height_spring.snap_if_settled(0.35, 1.0);

        let rest_layout = LauncherLayout::compute(
            width,
            height,
            eff_mode,
            self.results.len(),
            self.cfg.dock_items.len(),
            show_top_bar_now,
            false,
            Some(self.spot_height_spring.value),
        );

        if self.dock_scale_springs.len() != self.cfg.dock_items.len() {
            self.dock_scale_springs = vec![Spring::dock(1.0); self.cfg.dock_items.len()];
        }
        if let Some(rest_dock) = rest_layout.dock {
            let near_dock = dock_reveal > 0.5
                && (self.cursor[1] - rest_dock.panel_rect[1]).abs() < 78.0
                && self.cursor[0] >= rest_dock.bounds[0] - 50.0
                && self.cursor[0] <= rest_dock.bounds[0] + rest_dock.bounds[2] + 50.0;
            for (i, spring) in self.dock_scale_springs.iter_mut().enumerate() {
                let target_scale = if near_dock {
                    dock_hover_scale(
                        self.cursor[0] - rest_dock.slot_center_x(i),
                        115.0,
                        DOCK_MAX_SCALE,
                    )
                } else {
                    1.0
                };
                spring.set_target(target_scale);
                spring.step(dt);
                spring.snap_if_settled(0.003, 0.02);
            }
        }
        let dock_scales: Vec<f32> = self.dock_scale_springs.iter().map(|s| s.value).collect();
        let mut layout = LauncherLayout::compute_with_dock_scales(
            width,
            height,
            eff_mode,
            self.results.len(),
            self.cfg.dock_items.len(),
            show_top_bar_now,
            false,
            Some(self.spot_height_spring.value),
            Some(&dock_scales),
        );
        if self.show_controls && self.cfg.mode == LauncherMode::Spotlight {
            layout.dock = None;
            layout.panel1_rect = [0.0; 4];
            layout.panel2_rect = [0.0; 4];
        }
        // Apply smooth Auto-Hide / Smart Hide vertical glide animation (and full click-through when hidden!)
        if let Some(ref mut dock) = layout.dock {
            if dock_reveal < 0.02 {
                layout.dock = None;
                if layout.spotlight.is_none() {
                    layout.panel1_rect = [0.0; 4];
                } else {
                    layout.panel2_rect = [0.0; 4];
                }
            } else if dock_reveal < 0.999 {
                let slide_y = (1.0 - dock_reveal) * 90.0;
                dock.bounds[1] += slide_y;
                dock.panel_rect[1] += slide_y;
                if layout.spotlight.is_none() {
                    layout.panel1_rect[1] += slide_y;
                } else {
                    layout.panel2_rect[1] += slide_y;
                }
            }
        }
        let cc_layout = self
            .show_controls
            .then(|| ControlCenterLayout::compute(width, height, &cc_state));

        // Update WM_NCHITTEST click-through regions so EVERY pixel outside our floating glass
        // pills passes mouse clicks straight through to Windows apps underneath!
        {
            let mut hit_rects = Vec::with_capacity(5);
            let push_panel = |rects: &mut Vec<[i32; 4]>, p: [f32; 4], pad: f32| {
                if p[2] > 1.0 && p[3] > 1.0 {
                    rects.push([
                        (p[0] - p[2] - pad) as i32,
                        (p[1] - p[3] - pad) as i32,
                        (p[0] + p[2] + pad) as i32,
                        (p[1] + p[3] + pad) as i32,
                    ]);
                }
            };
            if let Some(spot) = layout.spotlight {
                push_panel(&mut hit_rects, spot.panel_rect, 8.0);
            }
            if let Some(dock) = layout.dock {
                push_panel(&mut hit_rects, dock.panel_rect, 18.0);
            }
            if let Some(tb) = layout.top_bar {
                push_panel(&mut hit_rects, tb.panel_rect, 8.0);
            }
            if let Some(ref cc) = cc_layout {
                let b = cc.bounds;
                hit_rects.push([
                    b[0] as i32,
                    b[1] as i32,
                    (b[0] + b[2]) as i32,
                    (b[1] + b[3]) as i32,
                ]);
            }
            set_interactive_hit_rects(hit_rects);
        }

        // Hardware-level Win32 SetWindowRgn clipping in Live Desktop mode:
        // Literally removes the entire rectangular window box & outer DWM drop shadow at the OS level,
        // leaving ONLY the exact floating Liquid Glass pills + Control Center over the user's real desktop!
        if self.hwnd_raw != 0 {
            if matches!(self.backdrop_source, BackdropSource::LiveDesktop) {
                let mut pills = Vec::with_capacity(5);
                let r_spot = self.cfg.glass.corner_radius;
                let r_dock = self.cfg.glass.corner_radius * 0.85;
                if let Some(spot) = layout.spotlight {
                    if let Some(p) =
                        PillRegion::from_center_half(spot.panel_rect, r_spot, 0.0, 0.0, 0.0)
                    {
                        pills.push(p);
                    }
                }
                if let Some(dock) = layout.dock {
                    let dock_hovering = dock_scales.iter().any(|&s| s > 1.03);
                    let dock_pad_top = if dock_hovering { 48.0 } else { 8.0 };
                    if let Some(p) = PillRegion::from_center_half(
                        dock.panel_rect,
                        r_dock,
                        4.0,
                        dock_pad_top,
                        0.0,
                    ) {
                        pills.push(p);
                    }
                }
                if let Some(tb) = layout.top_bar {
                    if let Some(p) =
                        PillRegion::from_center_half(tb.panel_rect, 16.0, 0.0, 0.0, 0.0)
                    {
                        pills.push(p);
                    }
                }
                if let Some(ref cc) = cc_layout {
                    let b = cc.bounds;
                    pills.push(PillRegion {
                        x0: b[0].round() as i32,
                        y0: b[1].round() as i32,
                        x1: (b[0] + b[2]).round() as i32,
                        y1: (b[1] + b[3]).round() as i32,
                        radius: 16,
                    });
                }
                if pills != self.last_pill_regions {
                    apply_window_pill_regions(self.hwnd_raw, &pills);
                    self.last_pill_regions = pills;
                }
            } else if !self.last_pill_regions.is_empty() {
                clear_window_region(self.hwnd_raw);
                self.last_pill_regions.clear();
            }
        }

        // 2. Capture or reuse backdrop (F6 Screenshot-Visible Mode freezes live backdrop to prevent hall-of-mirrors!)
        // When swapchain supports PreMultiplied/PostMultiplied alpha, output transparent alpha outside glass;
        // if swapchain falls back to Opaque (e.g. wgpu 24 DX12), composite live desktop seamlessly so there is zero white/black box!
        let show_backdrop = matches!(self.backdrop_source, BackdropSource::Synthetic(_))
            || !gpu.has_transparent_alpha;

        let backdrop_rgba = match self.backdrop_source {
            BackdropSource::Synthetic(i) => {
                SyntheticBackdrop::ALL[i].generate(width, height, elapsed)
            }
            BackdropSource::LiveDesktop => {
                if self.screenshot_visible_mode {
                    if let Some((bw, bh, ref cached)) = self.last_live_backdrop {
                        if bw == width && bh == height {
                            cached.clone()
                        } else {
                            SyntheticBackdrop::NeonRefractionGrid.generate(width, height, 0.0)
                        }
                    } else {
                        SyntheticBackdrop::NeonRefractionGrid.generate(width, height, 0.0)
                    }
                } else if ctx_state.should_capture_backdrop() {
                    let pos = window.outer_position().unwrap_or_default();
                    let captured = capture_desktop_region_rgba(pos.x, pos.y, width, height)
                        .unwrap_or_else(|| {
                            SyntheticBackdrop::NeonRefractionGrid.generate(width, height, 0.0)
                        });
                    self.last_live_backdrop = Some((width, height, captured.clone()));
                    captured
                } else if let Some((bw, bh, ref cached)) = self.last_live_backdrop {
                    if bw == width && bh == height {
                        cached.clone()
                    } else {
                        vec![24u8; (width * height * 4) as usize]
                    }
                } else {
                    vec![24u8; (width * height * 4) as usize]
                }
            }
        };

        // 3. APCA adaptive contrast solve + context-aware Dynamic Glass
        let stats = analyze_backdrop_region(&backdrop_rgba, width, height, layout.apca_region);
        let effective_base_blur = match self.backdrop_source {
            BackdropSource::LiveDesktop if self.cfg.dynamic_glass => self
                .cfg
                .glass
                .blur_strength
                .max(ctx_state.glass_params().blur_strength * 0.85),
            _ => self.cfg.glass.blur_strength,
        };
        let adaptive =
            self.solver
                .solve(stats, effective_base_blur, self.cfg.glass.min_apca_lc, dt);

        gpu.pipeline.upload_backdrop(&gpu.queue, &backdrop_rgba);

        let telemetry_snapshot = self.telemetry.sample().clone();
        let toast_str = self
            .status_toast
            .as_ref()
            .filter(|(_, t)| t.elapsed().as_secs_f32() < 3.5)
            .map(|(s, _)| format!("  ·  {s}"))
            .unwrap_or_default();
        let f6_tag = if self.screenshot_visible_mode {
            " · [F6 REC]"
        } else {
            ""
        };
        let hud_status = format!(
            "BLJ_Win · {} · RAM {:.1} MB · APCA Lc {:.0} ({:?}) · [F2] {} · [F3] {} · [F4] Bar · [F6/F9] Shot{}{}",
            gpu.backend_badge,
            current_ram_mb(),
            adaptive.achieved_lc,
            adaptive.polarity,
            self.cfg.mode.label(),
            self.backdrop_source.label(),
            f6_tag,
            toast_str,
        );

        let caret_visible = ((elapsed * 2.0) as u32).is_multiple_of(2);
        let (mut quads, icons, mut texts) = build_frame_scene(
            &layout,
            &self.cfg.glass,
            &adaptive,
            &self.query,
            caret_visible,
            &self.results,
            self.selected_idx,
            &self.cfg.dock_items,
            &dock_scales,
            &telemetry_snapshot,
            Some(hud_status.clone()),
            &mut self.icon_cache,
            &mut gpu.icons,
            &gpu.queue,
        );
        if let Some(ref cc) = cc_layout {
            let live_cc = ControlCenterState {
                apca_lc: adaptive.achieved_lc,
                ..cc_state
            };
            cc.append_visuals(&self.cfg.glass, &adaptive, &live_cc, &mut quads, &mut texts);
        }

        // Handle F9 instant built-in screenshot (composites live backdrop + all 5 passes to PNG)
        if self.pending_screenshot {
            self.pending_screenshot = false;
            let shot_res = if gpu.config.format == wgpu::TextureFormat::Rgba8Unorm {
                Self::save_live_screenshot(
                    width,
                    height,
                    gpu,
                    &self.cfg.glass,
                    &adaptive,
                    &layout,
                    self.cursor,
                    elapsed,
                    &quads,
                    &icons,
                    &texts,
                )
            } else {
                // Use full headless 5-pass Rgba8Unorm path when swapchain is Bgra8Unorm
                let dir = PathBuf::from("screenshots");
                let _ = std::fs::create_dir_all(&dir);
                let out_path = dir.join(format!("blj_{}.png", local_timestamp_filename()));
                render_headless_snapshot_ex(
                    width,
                    height,
                    &backdrop_rgba,
                    &self.cfg.glass,
                    &adaptive,
                    layout.panel1_rect,
                    layout.panel2_rect,
                    layout.panel3_rect,
                    self.cursor,
                    &[],
                    |device, queue, encoder, out_view, format| {
                        let ui_r = UiQuadRenderer::new(device, format);
                        let mut ic_r = IconRenderer::new(device, format);
                        let mut ic_c = IconCache::default();
                        let mut tx_s = TextState::new(device, queue, format, width, height);
                        let (q2, i2, t2) = build_frame_scene(
                            &layout,
                            &self.cfg.glass,
                            &adaptive,
                            &self.query,
                            caret_visible,
                            &self.results,
                            self.selected_idx,
                            &self.cfg.dock_items,
                            &dock_scales,
                            &telemetry_snapshot,
                            Some(hud_status.clone()),
                            &mut ic_c,
                            &mut ic_r,
                            queue,
                        );
                        ui_r.render(encoder, queue, out_view, width, height, &q2);
                        ic_r.render(encoder, queue, out_view, width, height, &i2);
                        prepare_and_render_text(
                            device, queue, encoder, out_view, &mut tx_s, width, height, &t2,
                        );
                    },
                )
                .and_then(|pixels| {
                    image::save_buffer(
                        &out_path,
                        &pixels,
                        width,
                        height,
                        image::ColorType::Rgba8,
                    )
                    .map_err(|e| format!("Failed saving {}: {e}", out_path.display()))?;
                    Ok(out_path)
                })
            };

            match shot_res {
                Ok(p) => {
                    println!("Saved instant screenshot -> {}", p.display());
                    self.set_toast(format!("Saved -> {}", p.display()));
                }
                Err(e) => {
                    eprintln!("Screenshot failed: {e}");
                    self.set_toast(format!("Screenshot failed: {e}"));
                }
            }
        }

        // Re-borrow gpu mutably for live presentation
        let Some(gpu) = &mut self.gpu else { return };
        let frame = match gpu.surface.get_current_texture() {
            Ok(f) => f,
            Err(_) => {
                gpu.surface.configure(&gpu.device, &gpu.config);
                return;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("launcher_frame"),
            });

        // Pass 1-3: Dual-Kawase Blur + 3-Panel Liquid Glass Optics
        gpu.pipeline.render_panels(
            &mut encoder,
            &gpu.queue,
            &view,
            &self.cfg.glass,
            &adaptive,
            layout.panel1_rect,
            layout.panel2_rect,
            layout.panel3_rect,
            self.cursor,
            show_backdrop,
            elapsed,
        );

        // Pass 4: Crisp GPU UI Quads (Selection Pill, Category Tags, Dock Tooltips, Sliders)
        gpu.ui_quads
            .render(&mut encoder, &gpu.queue, &view, width, height, &quads);

        // Pass 4.5: GPU Textured App Icons (Real Win32 SHGetFileInfoW + Procedural Fallbacks)
        gpu.icons
            .render(&mut encoder, &gpu.queue, &view, width, height, &icons);

        // Pass 5: Crisp APCA-Adaptive GPU Text
        prepare_and_render_text(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            &view,
            &mut gpu.text,
            width,
            height,
            &texts,
        );

        gpu.queue.submit(Some(encoder.finish()));
        frame.present();
        gpu.text.atlas.trim();
    }
}

impl ApplicationHandler<UserEvent> for LauncherApp {
    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: UserEvent) {
        let UserEvent::ToggleVisibility = event;
        if self.cfg.mode == LauncherMode::Spotlight {
            self.visible = !self.visible;
            if self.visible {
                self.show_controls = false;
            }
            if let Some(w) = &self.window {
                w.set_visible(self.visible);
                if self.visible {
                    w.focus_window();
                    w.request_redraw();
                }
            }
        } else {
            // In Dock / Both mode, Alt+Space cleanly toggles Spotlight while keeping your
            // Top Status Pill & Floating Dock alive on the desktop!
            self.visible = true;
            if self.show_controls {
                self.show_controls = false;
                self.spotlight_open = true;
            } else {
                self.spotlight_open = !self.spotlight_open;
            }
            if let Some(w) = &self.window {
                w.set_visible(true);
                if self.spotlight_open {
                    w.focus_window();
                }
                w.request_redraw();
            }
        }
        if self.visible {
            self.mark_active();
        } else {
            trim_working_set();
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = WindowAttributes::default()
            .with_title("BLJ_Win — Liquid Glass Launcher")
            .with_inner_size(LogicalSize::new(920.0, 520.0))
            .with_decorations(false)
            .with_transparent(true)
            .with_no_redirection_bitmap(true)
            .with_skip_taskbar(true)
            .with_window_level(WindowLevel::AlwaysOnTop);

        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .expect("Failed to create BLJ_Win window"),
        );

        // Seamless Taskbar Replacement: auto-hide native Windows taskbar when enabled
        // (guaranteed restore on exit via Drop or `blj-launcher.exe --restore`).
        if self.cfg.replace_taskbar && !self.taskbar_hidden {
            if hide_windows_taskbar().is_ok() {
                self.taskbar_hidden = true;
            }
        }

        // Span the full primary monitor so Top Pill sits at the real top edge,
        // Dock sits flush at the real bottom edge (replacing the taskbar), and SetWindowRgn clips ONLY the pills!
        if let Some(mon) = window.current_monitor() {
            let mpos = mon.position();
            let msize = mon.size();
            let taskbar_clearance = if self.taskbar_hidden {
                0
            } else {
                (52.0 * window.scale_factor()) as u32
            };
            let full_h = msize.height.saturating_sub(taskbar_clearance).max(480);
            let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(msize.width, full_h));
            window.set_outer_position(winit::dpi::PhysicalPosition::new(mpos.x, mpos.y));
        }

        if let Ok(handle) = window.window_handle() {
            if let RawWindowHandle::Win32(h) = handle.as_raw() {
                self.hwnd_raw = h.hwnd.get();
                let _ = extend_dwm_glass_sheet(self.hwnd_raw);
                let _ = exclude_window_from_capture(self.hwnd_raw);
                let _ = install_click_through_subclass(self.hwnd_raw);
            }
        }

        let size = window.inner_size();
        // Use DirectComposition (`IDCompositionVisual`) + DX12 LowPower (iGPU) for genuine
        // per-pixel `CompositeAlphaMode::PreMultiplied` transparency & ultra-low RAM!
        let dx12_instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12,
            backend_options: wgpu::BackendOptions::from_env_or_default(),
            ..Default::default()
        });

        let dcomp_host = if self.hwnd_raw != 0 {
            match DirectCompositionHost::new(self.hwnd_raw) {
                Ok(h) => {
                    println!("BLJ_Win DirectCompositionHost initialized cleanly!");
                    Some(h)
                }
                Err(e) => {
                    eprintln!("BLJ_Win DirectCompositionHost failed: {e}");
                    None
                }
            }
        } else {
            None
        };

        let dx12_pair = dcomp_host.as_ref().and_then(|dcomp| {
            let s = unsafe {
                match dx12_instance.create_surface_unsafe(
                    wgpu::SurfaceTargetUnsafe::CompositionVisual(dcomp.visual_ptr()),
                ) {
                    Ok(s) => s,
                    Err(e) => {
                        eprintln!("BLJ_Win CompositionVisual surface failed: {e}");
                        return None;
                    }
                }
            };
            let a = pollster::block_on(dx12_instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: Some(&s),
                force_fallback_adapter: false,
            }))?;
            Some((s, a))
        });

        let (dcomp_owned, surface, adapter) = if let Some((s, a)) = dx12_pair {
            (dcomp_host, s, a)
        } else {
            let fallback_instance = wgpu::Instance::default();
            let s = fallback_instance
                .create_surface(window.clone())
                .expect("Failed to create fallback wgpu surface");
            let a = pollster::block_on(fallback_instance.request_adapter(
                &wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::LowPower,
                    compatible_surface: Some(&s),
                    force_fallback_adapter: false,
                },
            ))
            .expect("No compatible GPU adapter found");
            (None, s, a)
        };

        let info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("blj_launcher_device"),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                ..Default::default()
            },
            None,
        ))
        .expect("Failed to create wgpu device");

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or(caps.formats[0]);

        let alpha_mode = if caps
            .alpha_modes
            .contains(&wgpu::CompositeAlphaMode::PreMultiplied)
        {
            wgpu::CompositeAlphaMode::PreMultiplied
        } else if caps
            .alpha_modes
            .contains(&wgpu::CompositeAlphaMode::PostMultiplied)
        {
            wgpu::CompositeAlphaMode::PostMultiplied
        } else {
            caps.alpha_modes[0]
        };
        let has_transparent_alpha = matches!(
            alpha_mode,
            wgpu::CompositeAlphaMode::PreMultiplied | wgpu::CompositeAlphaMode::PostMultiplied
        );

        println!(
            "BLJ_Win GPU: {:?} ({}) | Format: {:?} | Alpha: {:?} (supported: {:?})",
            info.backend, info.name, format, alpha_mode, caps.alpha_modes
        );

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(64),
            height: size.height.max(64),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 1,
        };
        surface.configure(&device, &config);
        if let Some(ref dcomp) = dcomp_owned {
            dcomp.commit();
        }

        let pipeline = LiquidGlassPipeline::new(&device, format, config.width, config.height);
        let ui_quads = UiQuadRenderer::new(&device, format);
        let icons = IconRenderer::new(&device, format);
        let text = TextState::new(&device, &queue, format, config.width, config.height);
        let backend_badge = format!("{:?}/{:?}", info.backend, alpha_mode);

        self.gpu = Some(GpuState {
            _dcomp: dcomp_owned,
            surface,
            device,
            queue,
            config,
            pipeline,
            ui_quads,
            icons,
            text,
            backend_badge,
            has_transparent_alpha,
        });
        window.focus_window();
        self.window = Some(window);
        trim_working_set();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::DroppedFile(path) => {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file")
                    .to_string();
                if is_convertible_image(&path) {
                    let full = path.to_string_lossy().into_owned();
                    self.query = format!("Convert {name}");
                    let src_ext = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    self.results = [
                        ConvertFormat::Png,
                        ConvertFormat::Jpeg,
                        ConvertFormat::Webp,
                        ConvertFormat::Bmp,
                    ]
                    .into_iter()
                    .filter(|f| f.ext() != src_ext)
                    .map(|f| SearchEntry {
                        title: format!("Convert {name} → {}", f.label()),
                        subtitle: format!("Offline Filee-style local converter · {}", path.display()),
                        kind: EntryKind::Command,
                        action: format!("convert:{}|{full}", f.ext()),
                    })
                    .collect();
                    self.selected_idx = 0;
                    let target_h = SPOTLIGHT_HEADER_H + self.results.len() as f32 * 48.0 + 18.0;
                    self.spot_height_spring.set_target(target_h);
                    self.spot_height_spring.value = target_h;
                    self.set_toast(format!("Dropped {name} — pick format & press Enter"));
                } else {
                    self.set_toast(format!("Dropped {name} (opening...)"));
                    let _ = launch_target(&path.to_string_lossy());
                }
            }
            WindowEvent::ModifiersChanged(m) => self.modifiers = m,
            WindowEvent::Resized(new_size) => {
                if let Some(gpu) = &mut self.gpu {
                    gpu.config.width = new_size.width.max(64);
                    gpu.config.height = new_size.height.max(64);
                    gpu.surface.configure(&gpu.device, &gpu.config);
                    gpu.pipeline
                        .resize(&gpu.device, gpu.config.width, gpu.config.height);
                    self.mark_active();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = [position.x as f32, position.y as f32];
                self.try_slider_drag(self.cursor[0], self.cursor[1], false);
                // Hover-to-select Spotlight search rows (macOS Spotlight / Raycast feel)
                if let Some(gpu) = &self.gpu {
                    if !self.results.is_empty() {
                        let layout = self.current_layout(gpu.config.width, gpu.config.height);
                        if let Some(spot) = layout.spotlight {
                            let [rx, _, rw, _] = spot.bounds;
                            let ry = spot.rows_top;
                            let rh = spot.visible_rows as f32 * 48.0;
                            if self.cursor[0] >= rx
                                && self.cursor[0] <= rx + rw
                                && self.cursor[1] >= ry
                                && self.cursor[1] <= ry + rh
                            {
                                let row = ((self.cursor[1] - ry) / 48.0) as usize;
                                if row < self.results.len() {
                                    self.selected_idx = row;
                                }
                            }
                        }
                    }
                }
                self.mark_active();
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                self.handle_left_click(event_loop);
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => {
                self.dragging_slider = None;
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let ctrl = self.modifiers.state().control_key();
                if let PhysicalKey::Code(code) = event.physical_key {
                    match code {
                        KeyCode::KeyQ if ctrl => {
                            event_loop.exit();
                            return;
                        }
                        KeyCode::Escape => {
                            if !self.query.is_empty() {
                                self.query.clear();
                                self.update_search();
                            } else if self.show_controls {
                                self.show_controls = false;
                                self.mark_active();
                            } else if self.spotlight_open && self.cfg.mode != LauncherMode::Spotlight {
                                self.spotlight_open = false;
                                self.mark_active();
                            } else {
                                event_loop.exit();
                            }
                            return;
                        }
                        KeyCode::F1 => {
                            self.execute_action("cmd:toggle_controls", event_loop);
                            return;
                        }
                        KeyCode::F2 => {
                            self.execute_action("cmd:toggle_mode", event_loop);
                            return;
                        }
                        KeyCode::F3 => {
                            self.execute_action("cmd:cycle_backdrop", event_loop);
                            return;
                        }
                        KeyCode::F4 => {
                            self.execute_action("cmd:toggle_top_bar", event_loop);
                            return;
                        }
                        KeyCode::F6 => {
                            self.execute_action("cmd:toggle_screenshot_mode", event_loop);
                            return;
                        }
                        KeyCode::F8 => {
                            self.execute_action("cmd:toggle_taskbar", event_loop);
                            return;
                        }
                        KeyCode::F9 => {
                            self.execute_action("cmd:save_screenshot", event_loop);
                            return;
                        }
                        KeyCode::KeyS if ctrl => {
                            self.execute_action("cmd:save_config", event_loop);
                            return;
                        }
                        KeyCode::ArrowUp if ctrl => {
                            self.cfg.glass.ior = (self.cfg.glass.ior + 0.04).min(2.0);
                            self.set_toast(format!("IOR -> {:.2}", self.cfg.glass.ior));
                            return;
                        }
                        KeyCode::ArrowDown if ctrl => {
                            self.cfg.glass.ior = (self.cfg.glass.ior - 0.04).max(1.05);
                            self.set_toast(format!("IOR -> {:.2}", self.cfg.glass.ior));
                            return;
                        }
                        KeyCode::ArrowRight if ctrl => {
                            self.cfg.glass.dispersion =
                                (self.cfg.glass.dispersion + 0.006).min(0.09);
                            self.set_toast(format!(
                                "Dispersion -> {:.3}",
                                self.cfg.glass.dispersion
                            ));
                            return;
                        }
                        KeyCode::ArrowLeft if ctrl => {
                            self.cfg.glass.dispersion =
                                (self.cfg.glass.dispersion - 0.006).max(0.0);
                            self.set_toast(format!(
                                "Dispersion -> {:.3}",
                                self.cfg.glass.dispersion
                            ));
                            return;
                        }
                        KeyCode::BracketRight if ctrl => {
                            self.cfg.glass.blur_strength =
                                (self.cfg.glass.blur_strength + 0.08).min(0.95);
                            self.set_toast(format!("Blur -> {:.2}", self.cfg.glass.blur_strength));
                            return;
                        }
                        KeyCode::BracketLeft if ctrl => {
                            self.cfg.glass.blur_strength =
                                (self.cfg.glass.blur_strength - 0.08).max(0.05);
                            self.set_toast(format!("Blur -> {:.2}", self.cfg.glass.blur_strength));
                            return;
                        }
                        KeyCode::ArrowDown => {
                            if !self.results.is_empty() {
                                self.selected_idx = (self.selected_idx + 1) % self.results.len();
                                self.mark_active();
                            }
                            return;
                        }
                        KeyCode::ArrowUp => {
                            if !self.results.is_empty() {
                                self.selected_idx = (self.selected_idx + self.results.len() - 1)
                                    % self.results.len();
                                self.mark_active();
                            }
                            return;
                        }
                        KeyCode::Enter => {
                            if let Some(entry) = self.results.get(self.selected_idx).cloned() {
                                self.execute_action(&entry.action, event_loop);
                            }
                            return;
                        }
                        KeyCode::Tab => {
                            if let Some(entry) = self.results.get(self.selected_idx) {
                                let p = std::path::Path::new(&entry.action);
                                if p.is_dir() {
                                    self.query = format!("{}\\", entry.action.trim_end_matches('\\'));
                                    self.update_search();
                                }
                            }
                            return;
                        }
                        KeyCode::Backspace => {
                            self.query.pop();
                            self.update_search();
                            return;
                        }
                        _ => {}
                    }
                }

                if !ctrl {
                    match &event.logical_key {
                        Key::Character(s) => {
                            if !s.chars().any(|c| c.is_control()) {
                                self.query.push_str(s.as_str());
                                self.update_search();
                            }
                        }
                        Key::Named(NamedKey::Space) => {
                            self.query.push(' ');
                            self.update_search();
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
        if !self.visible {
            // 0% CPU & 0% GPU while hidden behind Alt+Space!
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        // Smart adaptive frame pacing: 60 FPS while springs are settling, dragging, or active;
        // 8 FPS gentle idle refresh once settled
        let animating = !self.springs_settled()
            || self.last_interaction.elapsed() < Duration::from_secs(2)
            || self.dragging_slider.is_some()
            || self.pending_screenshot;
        let interval = if animating {
            Duration::from_millis(16)
        } else if matches!(
            self.cfg.dock_visibility,
            DockVisibility::AutoHide | DockVisibility::SmartHide
        ) {
            // Ultra-light 80ms edge-check so touching bottom edge reveals Dock instantly!
            Duration::from_millis(80)
        } else {
            Duration::from_millis(500)
        };
        let next_tick = self.last_frame + interval;
        let now = Instant::now();
        if now >= next_tick {
            if let Some(w) = &self.window {
                w.request_redraw();
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(now + interval));
        } else {
            // Sleep cleanly until next_tick — zero spin loop!
            event_loop.set_control_flow(ControlFlow::WaitUntil(next_tick));
        }
    }
}

impl Drop for LauncherApp {
    fn drop(&mut self) {
        if self.taskbar_hidden {
            restore_windows_taskbar();
        }
    }
}

fn run_interactive_launcher() {
    install_taskbar_restore_ctrl_handler();
    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .build()
        .expect("Failed to create event loop");

    let proxy: EventLoopProxy<UserEvent> = event_loop.create_proxy();
    spawn_alt_space_hotkey(move || {
        let _ = proxy.send_event(UserEvent::ToggleVisibility);
    });

    let mut app = LauncherApp::new();
    event_loop.run_app(&mut app).expect("Event loop error");
}
