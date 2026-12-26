#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

//! BLJ Tools — 1:1 English Native Rust Recreation of CTM工具 (CTM Tools).
//! Matches the exact Top Header Bar, Collapsible 15-Item Sidebar, Scrollable Warm-Gold
//! Accordion Cards, Color Swatches, Widget Preset Grid, and Resource Monitor Sensor Matrix —
//! with every feature wired to real zero-bloat Windows 10/11 APIs!

mod pages;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glass_engine::{
    readback_texture_rgba8, IconQuad, IconRenderer, UiQuad, UiQuadRenderer, ICON_TEX_SIZE,
};
use glyphon::{
    Attrs, Buffer, Cache, Color, Family, FontSystem, Metrics, Resolution, Shaping, SwashCache,
    TextArea, TextAtlas, TextBounds, TextRenderer, Viewport, Weight,
};
use pages::{
    cycle_non_normal_style, next_tint, tint_preview, widget_presets_for_cat, ActionId, PageId,
    ShellSetting, WIDGET_CATEGORIES,
};
use serde::{Deserialize, Serialize};
use win_context::hw_monitor::{
    collect_feature_ram_usage, total_ecosystem_ram_mb, FeatureRamEntry, FeatureRamKind,
    InProcessFeatureFlags,
};
use win_context::win_native::{
    is_startup_enabled, migrate_legacy_startup_entry, set_startup_enabled,
};
use win_context::{
    apply_per_surface_beautify, apply_shell_beautify, are_desktop_icons_visible, current_ram_mb,
    evaluate_active_scenario, is_glass_shell_running,
    is_primary_taskbar_autohide_tucked, is_taskbar_aligned_left, is_translucent_tb_running,
    launch_glass_shell, launch_target, open_glass_shell_settings, pick_video_file_dialog,
    query_desktop_signals, read_tweak_state, reset_stuck_shell_accents, restart_explorer,
    restore_default_tweaks, restore_windows_taskbar, set_keep_awake,
    set_taskbar_aligned_left, set_tweak_state, stop_glass_shell, stop_translucent_tb,
    system_idle_seconds, toggle_desktop_icons, trim_working_set, ClockWidgetStyle, DesktopClockWidget,
    DesktopDoubleClickWatcher, DesktopStatsWidget, HardwareMonitor, HardwareSnapshot,
    HoverAnimConfig, LiveWallpaperHost, NativeTaskbarStyle, ScenarioRule, ShellBeautifyTargets,
    ShellSurface, SystemTrayHost, TaskbarHudStrip, TaskbarScenario, TrayCommand, TweakId,
    XamlTapHost, ZenModeController, ZenModeSettings, HUD_ALL, HUD_CPU, HUD_GPU, HUD_NET, HUD_RAM,
    HUD_TEMP,
};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Icon, Window, WindowAttributes, WindowId};

const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/blj_tools_256.png");
const LUCIDE_TTF: &[u8] = include_bytes!("../../../assets/lucide.ttf");
const EMBEDDED_XAML_TAP_DLL: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/blj_xaml_tap.dll"));
const TOPBAR_H: f32 = 52.0;
const FOOTER_H: f32 = 30.0;
const SIDEBAR_W: f32 = 236.0;

// Verified Lucide v0.469.0 vector icon codepoints (loaded from `assets/lucide.ttf`)
const IC_HOUSE: &str = "\u{e0f8}";
const IC_PALETTE: &str = "\u{e1dc}";
const IC_REFRESH_CW: &str = "\u{e148}";
const IC_LAYOUT_GRID: &str = "\u{e104}";
const IC_ACTIVITY: &str = "\u{e038}";
const IC_SPARKLES: &str = "\u{e416}";
const IC_WRENCH: &str = "\u{e1b0}";
const IC_INFO: &str = "\u{e0fe}";
const IC_HISTORY: &str = "\u{e1f4}";
const IC_CLOUD: &str = "\u{e08c}";
const IC_SEARCH: &str = "\u{e154}";
const IC_SUN: &str = "\u{e17b}";
const IC_MOON: &str = "\u{e121}";
const IC_SETTINGS: &str = "\u{e157}";
const IC_CHEVRON_DOWN: &str = "\u{e071}";
const IC_CHEVRON_RIGHT: &str = "\u{e073}";
const IC_X: &str = "\u{e1b1}";
const IC_CHECK: &str = "\u{e070}";

fn load_window_icon() -> Option<Icon> {
    // Downsample cleanly to 32x32 so Win11 dark titlebar `WM_SETICON` displays crisp icon!
    let img = image::load_from_memory(APP_ICON_PNG)
        .ok()?
        .resize_exact(32, 32, image::imageops::FilterType::Lanczos3)
        .into_rgba8();
    let (w, h) = img.dimensions();
    Icon::from_rgba(img.into_raw(), w, h).ok()
}

fn load_logo_rgba64() -> Vec<u8> {
    if let Ok(img) = image::load_from_memory(APP_ICON_PNG) {
        img.resize_exact(
            ICON_TEX_SIZE,
            ICON_TEX_SIZE,
            image::imageops::FilterType::Lanczos3,
        )
        .into_rgba8()
        .into_raw()
    } else {
        vec![0u8; (ICON_TEX_SIZE * ICON_TEX_SIZE * 4) as usize]
    }
}

fn is_lucide_glyph(s: &str) -> bool {
    s.chars()
        .next()
        .is_some_and(|c| ('\u{e000}'..='\u{f8ff}').contains(&c))
}

fn style_to_u8(s: NativeTaskbarStyle) -> u8 {
    match s {
        NativeTaskbarStyle::Normal => 0,
        NativeTaskbarStyle::Clear => 1,
        NativeTaskbarStyle::Blur => 2,
        NativeTaskbarStyle::Acrylic => 3,
        NativeTaskbarStyle::Opaque => 4,
    }
}

fn u8_to_style(v: u8) -> NativeTaskbarStyle {
    match v {
        1 => NativeTaskbarStyle::Clear,
        2 => NativeTaskbarStyle::Blur,
        3 => NativeTaskbarStyle::Acrylic,
        4 => NativeTaskbarStyle::Opaque,
        _ => NativeTaskbarStyle::Normal,
    }
}

fn style_short(s: NativeTaskbarStyle) -> &'static str {
    match s {
        NativeTaskbarStyle::Normal => "Default",
        NativeTaskbarStyle::Clear => "Clear",
        NativeTaskbarStyle::Blur => "Blur",
        NativeTaskbarStyle::Acrylic => "Acrylic",
        NativeTaskbarStyle::Opaque => "Opaque",
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ToolboxConfig {
    #[serde(default = "default_surf_on")]
    surf_on: [bool; 8],
    #[serde(default = "default_surf_styles")]
    surf_style: [u8; 8],
    #[serde(default = "default_surf_tints")]
    surf_tint: [u32; 8],
    #[serde(default)]
    dynamic_taskbar: bool,
    #[serde(default = "ScenarioRule::default_rules")]
    tb_scenarios: [ScenarioRule; 8],
    #[serde(default)]
    tray_overflow_glass: bool,
    #[serde(default = "default_tray_ov_style")]
    tray_overflow_style: u8,
    #[serde(default = "default_tray_ov_tint")]
    tray_overflow_tint: u32,
    #[serde(default = "default_true_b")]
    taskview_bar_glass: bool,
    #[serde(default)]
    hover_anim: HoverAnimConfig,
    #[serde(default)]
    hud_enabled: bool,
    #[serde(default)]
    hud_x_offset: i32,
    #[serde(default = "default_hud_all")]
    hud_metrics_mask: u8,
    #[serde(default)]
    double_click_desktop_hide: bool,
    #[serde(default = "default_true_b")]
    light_theme: bool,
    #[serde(default)]
    keep_awake: bool,
    #[serde(default)]
    clock_widget_enabled: bool,
    #[serde(default)]
    clock_widget_style: u8,
    #[serde(default)]
    stats_widget_enabled: bool,
    #[serde(default = "default_true_b")]
    wallpaper_auto_pause: bool,
    #[serde(default)]
    zen_auto_enabled: bool,
    #[serde(default = "default_zen_mins")]
    zen_idle_minutes: u32,
    #[serde(default = "default_true_b")]
    zen_hide_icons: bool,
    #[serde(default = "default_true_b")]
    zen_hide_taskbar: bool,
    #[serde(default = "default_true_b")]
    zen_minimize_windows: bool,
    #[serde(default = "default_true_b")]
    zen_skip_video: bool,
    #[serde(default)]
    glass_shell_enabled: bool,
    #[serde(default = "default_true_b")]
    genie_animation_enabled: bool,
    #[serde(default)]
    live_wallpaper_path: Option<String>,
    #[serde(default)]
    start_with_windows: bool,
    #[serde(default = "default_brand_name")]
    app_brand_name: String,
    #[serde(default = "default_true_b")]
    cursive_brand_monogram: bool,
}

fn default_brand_name() -> String {
    "BLJ Tools".into()
}

fn split_brand_header(name: &str, cursive: bool) -> (Option<String>, String) {
    let trimmed = name.trim();
    let base = if trimmed.is_empty() { "BLJ Tools" } else { trimmed };
    if !cursive {
        return (None, base.to_string());
    }
    let mut parts = base.split_whitespace();
    if let Some(first) = parts.next() {
        let rest: Vec<&str> = parts.collect();
        if !rest.is_empty()
            && (2..=4).contains(&first.chars().count())
            && first.chars().all(|c| c.is_ascii_uppercase())
        {
            return (Some(first.to_string()), rest.join(" "));
        }
    }
    let initials: String = base
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(3)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if initials.is_empty() {
        (None, base.to_string())
    } else {
        (Some(initials), format!("· {base}"))
    }
}

fn default_surf_on() -> [bool; 8] {
    [false, false, false, false, false, false, false, false]
}
fn default_surf_styles() -> [u8; 8] {
    [3, 3, 2, 3, 3, 3, 3, 3] // Default to Acrylic/Blur when turned ON
}
fn default_surf_tints() -> [u32; 8] {
    [0x8818_1412; 8]
}
fn default_hud_all() -> u8 {
    HUD_ALL
}
fn default_zen_mins() -> u32 {
    3
}
fn default_true_b() -> bool {
    true
}
fn default_tray_ov_style() -> u8 {
    3 // Acrylic inside rounded tray overflow border
}
fn default_tray_ov_tint() -> u32 {
    0x9918_1412
}

impl Default for ToolboxConfig {
    fn default() -> Self {
        Self {
            surf_on: default_surf_on(),
            surf_style: default_surf_styles(),
            surf_tint: default_surf_tints(),
            dynamic_taskbar: false,
            tb_scenarios: ScenarioRule::default_rules(),
            tray_overflow_glass: false,
            tray_overflow_style: default_tray_ov_style(),
            tray_overflow_tint: default_tray_ov_tint(),
            taskview_bar_glass: true,
            hover_anim: HoverAnimConfig::default(),
            hud_enabled: false,
            hud_x_offset: 0,
            hud_metrics_mask: HUD_ALL,
            double_click_desktop_hide: false,
            light_theme: true,
            keep_awake: false,
            clock_widget_enabled: false,
            clock_widget_style: 0,
            stats_widget_enabled: false,
            wallpaper_auto_pause: true,
            zen_auto_enabled: false,
            zen_idle_minutes: 3,
            zen_hide_icons: true,
            zen_hide_taskbar: true,
            zen_minimize_windows: true,
            zen_skip_video: true,
            glass_shell_enabled: false,
            genie_animation_enabled: true,
            live_wallpaper_path: None,
            start_with_windows: false,
            app_brand_name: default_brand_name(),
            cursive_brand_monogram: true,
        }
    }
}

impl ToolboxConfig {
    fn path() -> PathBuf {
        let base = std::env::var("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        base.join("BLJ_Tools").join("config.json")
    }

    fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn save(&self) -> Result<(), String> {
        let p = Self::path();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let txt = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&p, txt).map_err(|e| e.to_string())
    }
}

struct HitBtn {
    rect: [f32; 4],
    clip_y: [f32; 2],
    action: ActionId,
}

struct TextSpec {
    text: String,
    left: f32,
    top: f32,
    max_w: f32,
    max_h: f32,
    clip_top: f32,
    clip_bottom: f32,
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
        let mut db = glyphon::cosmic_text::fontdb::Database::new();
        for name in ["segoeui.ttf", "segoeuib.ttf"] {
            let p = PathBuf::from(r"C:\Windows\Fonts").join(name);
            if p.is_file() {
                let _ = db.load_font_file(p);
            }
        }
        db.load_font_data(LUCIDE_TTF.to_vec());
        let font_system = FontSystem::new_with_locale_and_db("en-US".to_string(), db);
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
            buffers: Vec::with_capacity(128),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn prepare_and_render_text(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    target_view: &wgpu::TextureView,
    text: &mut TextState,
    width: u32,
    height: u32,
    ui_scale: f32,
    specs: &[TextSpec],
) {
    text.viewport.update(queue, Resolution { width, height });
    while text.buffers.len() < specs.len() {
        text.buffers
            .push(Buffer::new(&mut text.font_system, Metrics::new(14.0, 18.0)));
    }
    for (buf, spec) in text.buffers.iter_mut().zip(specs.iter()) {
        buf.set_metrics(
            &mut text.font_system,
            Metrics::new(spec.font_size, spec.line_height),
        );
        buf.set_size(&mut text.font_system, Some(spec.max_w.max(8.0)), Some(spec.max_h.max(8.0)));
        let (display_text, use_cursive) = if let Some(s) = spec.text.strip_prefix('\u{2063}') {
            (s, true)
        } else {
            (spec.text.as_str(), false)
        };
        let attrs = if !use_cursive && is_lucide_glyph(display_text) {
            Attrs::new()
                .family(Family::Name("lucide"))
                .weight(Weight::NORMAL)
        } else if use_cursive {
            Attrs::new()
                .family(Family::Name("Segoe Script"))
                .weight(Weight::BOLD)
        } else {
            Attrs::new()
                .family(Family::SansSerif)
                .weight(if spec.bold {
                    Weight::SEMIBOLD
                } else {
                    Weight::NORMAL
                })
        };
        buf.set_text(&mut text.font_system, display_text, attrs, Shaping::Advanced);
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

    let s = ui_scale.max(1.0);
    let areas: Vec<TextArea<'_>> = text
        .buffers
        .iter()
        .zip(specs.iter())
        .filter(|(_, sp)| sp.top + sp.max_h > sp.clip_top && sp.top < sp.clip_bottom)
        .map(|(buf, spec)| TextArea {
            buffer: buf,
            left: spec.left * s,
            top: spec.top * s,
            scale: s,
            bounds: TextBounds {
                left: (spec.left * s).floor() as i32,
                top: (spec.top.max(spec.clip_top) * s).floor() as i32,
                right: ((spec.left + spec.max_w) * s).ceil() as i32,
                bottom: ((spec.top + spec.max_h).min(spec.clip_bottom) * s).ceil() as i32,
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
        label: Some("toolbox_text_pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target_view,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
    });
    let _ = text.renderer.render(&text.atlas, &text.viewport, &mut rp);
}

#[derive(Clone, Copy)]
struct ThemePalette {
    light: bool,
    bg_app: [f32; 4],
    bg_sidebar: [f32; 4],
    bg_card: [f32; 4],
    bg_card_hdr: [f32; 4],
    bg_input: [f32; 4],
    border: [f32; 4],
    accent: [f32; 4],
    accent_soft: [f32; 4],
    gold_soft: [f32; 4],
    danger_soft: [f32; 4],
    danger_bdr: [f32; 4],
    switch_off: [f32; 4],
    ink: Color,
    muted: Color,
    accent_ink: Color,
    gold_ink: Color,
    danger_ink: Color,
}

impl ThemePalette {
    fn new(light: bool) -> Self {
        if light {
            Self {
                light: true,
                bg_app: [0.969, 0.973, 0.984, 1.0],
                bg_sidebar: [0.941, 0.945, 0.961, 1.0],
                bg_card: [1.0, 1.0, 1.0, 1.0],
                bg_card_hdr: [0.965, 0.969, 0.984, 1.0],
                bg_input: [0.945, 0.949, 0.968, 1.0],
                border: [0.06, 0.09, 0.16, 0.09],
                accent: [0.424, 0.361, 0.906, 1.0],
                accent_soft: [0.424, 0.361, 0.906, 0.13],
                gold_soft: [0.65, 0.48, 0.22, 0.14],
                danger_soft: [0.88, 0.24, 0.24, 0.13],
                danger_bdr: [0.88, 0.24, 0.24, 0.38],
                switch_off: [0.82, 0.84, 0.89, 1.0],
                ink: Color::rgb(24, 28, 40),
                muted: Color::rgb(107, 114, 128),
                accent_ink: Color::rgb(96, 72, 224),
                gold_ink: Color::rgb(158, 112, 42),
                danger_ink: Color::rgb(212, 48, 48),
            }
        } else {
            Self {
                light: false,
                bg_app: [0.043, 0.043, 0.059, 1.0],
                bg_sidebar: [0.067, 0.067, 0.090, 1.0],
                bg_card: [0.086, 0.086, 0.118, 1.0],
                bg_card_hdr: [0.106, 0.106, 0.145, 1.0],
                bg_input: [0.122, 0.122, 0.168, 1.0],
                border: [1.0, 1.0, 1.0, 0.085],
                accent: [0.486, 0.361, 1.0, 1.0],
                accent_soft: [0.486, 0.361, 1.0, 0.22],
                gold_soft: [0.83, 0.66, 0.33, 0.16],
                danger_soft: [0.94, 0.32, 0.32, 0.20],
                danger_bdr: [0.94, 0.32, 0.32, 0.55],
                switch_off: [0.19, 0.20, 0.26, 1.0],
                ink: Color::rgb(241, 243, 249),
                muted: Color::rgb(148, 153, 173),
                accent_ink: Color::rgb(166, 142, 255),
                gold_ink: Color::rgb(218, 172, 86),
                danger_ink: Color::rgb(248, 102, 102),
            }
        }
    }
}

#[derive(Clone)]
enum RowCtrl {
    Switch(bool, ActionId),
    Btn(&'static str, bool, bool, ActionId), // label, primary, danger, action
    DynBtn(String, bool, ActionId),
    Swatch([f32; 4], ActionId),
    Badge(&'static str, bool), // text, gold?
}

struct SettingRow {
    title: &'static str,
    desc: &'static str,
    ctrls: Vec<RowCtrl>,
}

struct ShellConfigState {
    size: String,
    win_key: bool,
    alt_tab: bool,
    clips_key: bool,
    theme: String,
    glass: String,
    tint: f32,
    style: String,
    speed: String,
    genie_animation: bool,
    marquee: bool,
    album_colour: bool,
    edge: String,
    all_screens: bool,
    floating_panels: bool,
    hide: String,
    reserve_space: bool,
    icon_size: i32,
    magnify: bool,
    middle_click_closes: bool,
    labels: bool,
    disk: String,
    show_hw_strip: bool,
    show_net: bool,
    show_tray: bool,
    show_ai_limits: bool,
    search_files: bool,
    search_recent: bool,
    search_all_apps: bool,
    dnd: bool,
    alerts_in_pill: bool,
    alerts_codes: bool,
    alerts_shots: bool,
    games_step_aside: bool,
    clock: String,
    apps_on: String,
    home_media: bool,
    home_stash: bool,
    home_todo: bool,
    home_notes: bool,
    weather_units: String,
    search_engine: String,
    alert_seconds: i32,
    media_keys: bool,
    clipboard_feed: bool,
}

impl Default for ShellConfigState {
    fn default() -> Self {
        Self {
            size: "normal".into(),
            win_key: true,
            alt_tab: true,
            clips_key: true,
            theme: "auto".into(),
            glass: "wallpaper".into(),
            tint: 0.62,
            style: "springy".into(),
            speed: "normal".into(),
            genie_animation: true,
            marquee: true,
            album_colour: true,
            edge: "bottom".into(),
            all_screens: true,
            floating_panels: false,
            hide: "never".into(),
            reserve_space: true,
            icon_size: 26,
            magnify: true,
            middle_click_closes: false,
            labels: true,
            disk: "free".into(),
            show_hw_strip: true,
            show_net: false,
            show_tray: false,
            show_ai_limits: false,
            search_files: true,
            search_recent: true,
            search_all_apps: true,
            dnd: false,
            alerts_in_pill: true,
            alerts_codes: true,
            alerts_shots: true,
            games_step_aside: true,
            clock: "auto".into(),
            apps_on: "everywhere".into(),
            home_media: true,
            home_stash: true,
            home_todo: true,
            home_notes: true,
            weather_units: "celsius".into(),
            search_engine: "google".into(),
            alert_seconds: 6,
            media_keys: true,
            clipboard_feed: true,
        }
    }
}

impl ShellConfigState {
    fn path() -> PathBuf {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("BLJ_Glass").join("config.toml")
    }

    fn load() -> Self {
        let mut s = Self::default();
        let Ok(raw) = std::fs::read_to_string(Self::path()) else {
            return s;
        };
        let mut sec = String::new();
        let mut in_order = false;
        let mut order_items: Vec<String> = Vec::new();
        for line in raw.lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            if t.starts_with('[') && t.ends_with(']') {
                sec = t[1..t.len() - 1].to_string();
                in_order = false;
                continue;
            }
            if in_order {
                if t.starts_with(']') {
                    in_order = false;
                } else {
                    let clean = t.trim_end_matches(',').trim().trim_matches('"');
                    if !clean.is_empty() {
                        order_items.push(clean.to_string());
                    }
                }
                continue;
            }
            let Some((k, v)) = t.split_once('=') else {
                continue;
            };
            let k = k.trim();
            let v = v.trim();
            let unq = v.trim_matches('"').to_string();
            let b = v == "true";
            match (sec.as_str(), k) {
                ("general", "size") => s.size = unq,
                ("general", "win_key") => s.win_key = b,
                ("general", "alt_tab") => s.alt_tab = b,
                ("general", "clips_key") => s.clips_key = b,
                ("general", "media_keys") => s.media_keys = b,
                ("general", "clock") => s.clock = unq,
                ("look", "theme") => s.theme = unq,
                ("look", "glass") => s.glass = unq,
                ("look", "tint") => {
                    if let Ok(f) = v.parse::<f32>() {
                        s.tint = f.clamp(0.30, 0.95);
                    }
                }
                ("look", "style") => s.style = unq,
                ("look", "speed") => s.speed = unq,
                ("look", "genie_animation") => s.genie_animation = b,
                ("look", "marquee") => s.marquee = b,
                ("look", "album_colour") => s.album_colour = b,
                ("bar", "edge") => s.edge = unq,
                ("bar", "all_screens") => s.all_screens = b,
                ("bar", "apps_on") => s.apps_on = unq,
                ("bar", "floating_panels") => s.floating_panels = b,
                ("bar", "hide") => s.hide = unq,
                ("bar", "reserve_space") => s.reserve_space = b,
                ("bar", "icon_size") => {
                    if let Ok(f) = v.parse::<f32>() {
                        s.icon_size = (f.round() as i32).clamp(16, 32);
                    }
                }
                ("bar", "magnify") => s.magnify = b,
                ("bar", "middle_click_closes") => s.middle_click_closes = b,
                ("bar", "labels") => s.labels = b,
                ("bar", "disk") => s.disk = unq,
                ("bar", "order") => {
                    if v.starts_with('[') && v.ends_with(']') {
                        for part in v[1..v.len() - 1].split(',') {
                            let clean = part.trim().trim_matches('"');
                            if !clean.is_empty() {
                                order_items.push(clean.to_string());
                            }
                        }
                    } else if v.starts_with('[') {
                        in_order = true;
                    }
                }
                ("search", "engine") => s.search_engine = unq,
                ("search", "files") => s.search_files = b,
                ("search", "recent") => s.search_recent = b,
                ("search", "all_apps") => s.search_all_apps = b,
                ("home", "media") => s.home_media = b,
                ("home", "stash") => s.home_stash = b,
                ("home", "todo") => s.home_todo = b,
                ("home", "notifications") => s.home_notes = b,
                ("weather", "units") => s.weather_units = unq,
                ("alerts", "do_not_disturb") => s.dnd = b,
                ("alerts", "in_pill") => s.alerts_in_pill = b,
                ("alerts", "codes") => s.alerts_codes = b,
                ("alerts", "shots") => s.alerts_shots = b,
                ("alerts", "seconds") => {
                    if let Ok(n) = v.parse::<i32>() {
                        s.alert_seconds = n.clamp(2, 15);
                    }
                }
                ("feeds", "clipboard") => s.clipboard_feed = b,
                ("games", "step_aside") => s.games_step_aside = b,
                _ => {}
            }
        }
        if !order_items.is_empty() {
            s.show_hw_strip = order_items.iter().any(|x| x == "cpu" || x == "memory" || x == "disk");
            s.show_net = order_items.iter().any(|x| x == "network");
            s.show_tray = order_items.iter().any(|x| x == "tray");
            s.show_ai_limits = order_items.iter().any(|x| x == "ai");
        }
        s
    }

    fn upsert_toml_key(raw: &str, section: &str, key: &str, value_repr: &str) -> String {
        let mut lines: Vec<String> = raw.lines().map(|l| l.to_string()).collect();
        let mut cur_sec = String::new();
        let mut sec_idx: Option<usize> = None;
        let mut key_idx: Option<usize> = None;
        for (i, line) in lines.iter().enumerate() {
            let t = line.trim();
            if t.starts_with('[') && t.ends_with(']') {
                cur_sec = t[1..t.len() - 1].to_string();
                if cur_sec == section {
                    sec_idx = Some(i);
                }
                continue;
            }
            if cur_sec == section {
                if let Some((k, _)) = t.split_once('=') {
                    if k.trim() == key {
                        key_idx = Some(i);
                        break;
                    }
                }
            }
        }
        let new_line = format!("{key} = {value_repr}");
        if let Some(idx) = key_idx {
            lines[idx] = new_line;
        } else if let Some(sidx) = sec_idx {
            lines.insert(sidx + 1, new_line);
        } else {
            if !lines.is_empty() && !lines.last().unwrap().is_empty() {
                lines.push(String::new());
            }
            lines.push(format!("[{section}]"));
            lines.push(new_line);
        }
        let mut out = lines.join("\n");
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out
    }

    fn save_toml_key(&self, section: &str, key: &str, value_repr: &str) {
        let path = Self::path();
        let raw = std::fs::read_to_string(&path).unwrap_or_default();
        let out = Self::upsert_toml_key(&raw, section, key, value_repr);
        if out == raw {
            return;
        }
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&path, out);
    }

    fn save_order(&self) {
        let mut items: Vec<&str> = Vec::new();
        if self.show_hw_strip {
            items.extend(["disk", "memory", "cpu"]);
        }
        if self.show_net {
            items.push("network");
        }
        if self.show_tray {
            items.push("tray");
        }
        items.extend(["status", "pill", "apps"]);
        if self.show_ai_limits {
            items.push("ai");
        }
        let joined = items
            .iter()
            .map(|s| format!("\"{s}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let path = Self::path();
        let raw = std::fs::read_to_string(&path).unwrap_or_default();
        let mut out_lines: Vec<String> = Vec::new();
        let mut cur_sec = String::new();
        let mut skip_multiline = false;
        let mut replaced = false;
        for line in raw.lines() {
            let t = line.trim();
            if skip_multiline {
                if t.starts_with(']') {
                    skip_multiline = false;
                }
                continue;
            }
            if t.starts_with('[') && t.ends_with(']') {
                cur_sec = t[1..t.len() - 1].to_string();
                out_lines.push(line.to_string());
                continue;
            }
            if cur_sec == "bar" {
                if let Some((k, v)) = t.split_once('=') {
                    if k.trim() == "order" {
                        out_lines.push(format!("order = [{joined}]"));
                        replaced = true;
                        if v.trim().starts_with('[') && !v.trim().ends_with(']') {
                            skip_multiline = true;
                        }
                        continue;
                    }
                }
            }
            out_lines.push(line.to_string());
        }
        if !replaced {
            self.save_toml_key("bar", "order", &format!("[{joined}]"));
            return;
        }
        let mut out = out_lines.join("\n");
        if !out.ends_with('\n') {
            out.push('\n');
        }
        let _ = std::fs::write(&path, out);
    }
}

struct GpuState {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    ui_quads: UiQuadRenderer,
    icons: IconRenderer,
    logo_layer: u32,
    text: TextState,
}

struct ToolboxApp {
    window: Option<Arc<Window>>,
    gpu: Option<GpuState>,
    window_visible: bool,
    light_theme: bool,
    logs_enabled: bool,
    _tray: Option<SystemTrayHost>,
    page: PageId,
    pers_expanded: bool,
    wp_expanded: bool,
    accordion_collapsed: [bool; 16],
    scroll_y: f32,
    max_scroll_y: f32,
    sidebar_scroll_y: f32,
    max_sidebar_scroll_y: f32,
    search_query: String,
    search_focused: bool,
    app_brand_name: String,
    cursive_brand_monogram: bool,
    brand_focused: bool,
    widget_cat: usize,

    // Live per-surface personalization state + Win11 Native XAML TAP Engine
    headless: bool,
    ui_scale: f32,
    surf_on: [bool; 8],
    surf_style: [NativeTaskbarStyle; 8],
    surf_tint: [u32; 8],
    dynamic_taskbar: bool,
    tb_scenarios: [ScenarioRule; 8],
    active_scenario: TaskbarScenario,
    tray_overflow_glass: bool,
    tray_overflow_style: NativeTaskbarStyle,
    tray_overflow_tint: u32,
    taskview_bar_glass: bool,
    hover_anim: HoverAnimConfig,
    translucent_tb_running: bool,
    glass_shell_running: bool,
    last_ttb_check: Instant,
    xaml_tap: Option<XamlTapHost>,
    taskbar_left: bool,

    // Zen Mode, Widgets, Tweaks, Monitor & Wallpaper
    zen_settings: ZenModeSettings,
    zen_ctrl: ZenModeController,
    desktop_icons_visible: bool,
    desktop_dbl_click: DesktopDoubleClickWatcher,
    clock_widget: DesktopClockWidget,
    stats_widget: DesktopStatsWidget,
    tweak_states: [bool; 12],
    keep_awake: bool,
    hw_monitor: HardwareMonitor,
    hw_snap: HardwareSnapshot,
    taskbar_hud: TaskbarHudStrip,
    shell_cfg: ShellConfigState,
    wallpaper: LiveWallpaperHost,
    wallpaper_auto_pause: bool,
    paused_video_path: Option<PathBuf>,
    startup_silent: bool,
    glass_shell_enabled: bool,
    genie_animation_enabled: bool,
    live_wallpaper_path: Option<String>,
    start_with_windows: bool,
    clock_widget_enabled: bool,
    stats_widget_enabled: bool,
    feature_ram_entries: Vec<FeatureRamEntry>,
    last_ram_sample: Instant,
    last_hw_sample: Instant,

    cursor: [f32; 2],
    hit_buttons: Vec<HitBtn>,
    toast: Option<(String, Instant)>,
    ui_dirty: bool,
    last_toast_visible: bool,
    last_tick: Instant,
}

impl ToolboxApp {
    fn new_with_mode(headless: bool, startup_silent: bool) -> Self {
        if !headless {
            // Immediately cure any stuck brown 3-finger touchpad switcher or rectangular tray frame!
            reset_stuck_shell_accents();
        }
        let mut cfg = ToolboxConfig::load();
        let exe_path = std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        if !headless && !exe_path.is_empty() {
            let _ = migrate_legacy_startup_entry(&exe_path);
            if cfg.start_with_windows && !is_startup_enabled() {
                let _ = set_startup_enabled(true, &exe_path);
            }
        }
        let start_with_windows = if !headless {
            is_startup_enabled()
        } else {
            cfg.start_with_windows
        };

        let mut hw_monitor = HardwareMonitor::new();
        let hw_snap = hw_monitor.sample().clone();
        let mut tweak_states = [false; 12];
        for (i, &t) in TweakId::ALL.iter().enumerate() {
            tweak_states[i] = read_tweak_state(t);
        }
        let taskbar_hud = TaskbarHudStrip::new();
        taskbar_hud.set_x_offset(cfg.hud_x_offset);
        taskbar_hud.set_metrics_mask(cfg.hud_metrics_mask);
        if !headless && cfg.hud_enabled {
            taskbar_hud.update(&hw_snap);
            taskbar_hud.start();
        }
        let desktop_dbl_click = DesktopDoubleClickWatcher::new();
        if !headless && cfg.double_click_desktop_hide {
            desktop_dbl_click.start();
        }
        let clock_widget = DesktopClockWidget::new();
        clock_widget.set_style(ClockWidgetStyle::from_u8(cfg.clock_widget_style));
        if !headless && cfg.clock_widget_enabled {
            clock_widget.update_stats(&hw_snap);
            clock_widget.start();
        }
        let stats_widget = DesktopStatsWidget::new();
        if !headless && cfg.stats_widget_enabled {
            stats_widget.update_stats(&hw_snap);
            stats_widget.start();
        }
        if !headless && cfg.keep_awake {
            set_keep_awake(true);
        }

        let mut wallpaper = LiveWallpaperHost::new();
        if !headless {
            if let Some(ref wp_str) = cfg.live_wallpaper_path {
                let wp_path = PathBuf::from(wp_str);
                if wp_path.is_file() {
                    let _ = wallpaper.start_video(&wp_path);
                } else {
                    cfg.live_wallpaper_path = None;
                }
            }
        }

        let mut shell_cfg = ShellConfigState::load();
        shell_cfg.genie_animation = cfg.genie_animation_enabled;
        if !headless {
            shell_cfg.save_toml_key(
                "look",
                "genie_animation",
                if cfg.genie_animation_enabled { "true" } else { "false" },
            );
            shell_cfg.save_toml_key("bar", "hide", &format!("\"{}\"", shell_cfg.hide));
            shell_cfg.save_toml_key(
                "bar",
                "reserve_space",
                if shell_cfg.reserve_space { "true" } else { "false" },
            );
            if cfg.glass_shell_enabled && !is_glass_shell_running() {
                let _ = launch_glass_shell(false);
            }
        }

        let mut surf_style = [NativeTaskbarStyle::Acrylic; 8];
        for i in 0..8 {
            surf_style[i] = u8_to_style(cfg.surf_style[i]);
        }
        let xaml_tap = if headless {
            None
        } else {
            Some(XamlTapHost::new(Some(EMBEDDED_XAML_TAP_DLL)))
        };
        let ttb_running = if headless {
            false
        } else {
            is_translucent_tb_running()
        };
        let glass_shell_running = if headless {
            false
        } else {
            is_glass_shell_running()
        };

        let feature_ram_entries = Vec::new();

        let mut app = Self {
            window: None,
            gpu: None,
            window_visible: !startup_silent,
            light_theme: cfg.light_theme,
            logs_enabled: false,
            _tray: None,
            page: PageId::Home,
            pers_expanded: true,
            wp_expanded: true,
            accordion_collapsed: [false; 16],
            scroll_y: 0.0,
            max_scroll_y: 0.0,
            sidebar_scroll_y: 0.0,
            max_sidebar_scroll_y: 0.0,
            search_query: String::new(),
            search_focused: false,
            app_brand_name: if cfg.app_brand_name.trim().is_empty() {
                default_brand_name()
            } else {
                cfg.app_brand_name.clone()
            },
            cursive_brand_monogram: cfg.cursive_brand_monogram,
            brand_focused: false,
            widget_cat: 3, // Preset Clocks selected initially (matches HTML ref!)
            headless,
            ui_scale: 1.0,
            surf_on: cfg.surf_on,
            surf_style,
            surf_tint: cfg.surf_tint,
            dynamic_taskbar: cfg.dynamic_taskbar,
            tb_scenarios: cfg.tb_scenarios,
            active_scenario: TaskbarScenario::Desktop,
            tray_overflow_glass: cfg.tray_overflow_glass,
            tray_overflow_style: u8_to_style(cfg.tray_overflow_style),
            tray_overflow_tint: cfg.tray_overflow_tint,
            taskview_bar_glass: cfg.taskview_bar_glass,
            hover_anim: cfg.hover_anim,
            translucent_tb_running: ttb_running,
            glass_shell_running,
            last_ttb_check: Instant::now(),
            xaml_tap,
            taskbar_left: is_taskbar_aligned_left(),
            zen_settings: ZenModeSettings {
                enabled: cfg.zen_auto_enabled,
                idle_minutes: cfg.zen_idle_minutes.clamp(1, 60),
                hide_desktop_icons: cfg.zen_hide_icons,
                hide_taskbar: cfg.zen_hide_taskbar,
                minimize_windows: cfg.zen_minimize_windows,
                skip_on_video_fullscreen: cfg.zen_skip_video,
            },
            zen_ctrl: ZenModeController::new(),
            desktop_icons_visible: are_desktop_icons_visible(),
            desktop_dbl_click,
            clock_widget,
            stats_widget,
            tweak_states,
            keep_awake: cfg.keep_awake,
            hw_monitor,
            hw_snap,
            taskbar_hud,
            shell_cfg,
            wallpaper,
            wallpaper_auto_pause: cfg.wallpaper_auto_pause,
            paused_video_path: None,
            startup_silent,
            glass_shell_enabled: cfg.glass_shell_enabled,
            genie_animation_enabled: cfg.genie_animation_enabled,
            live_wallpaper_path: cfg.live_wallpaper_path,
            start_with_windows,
            clock_widget_enabled: cfg.clock_widget_enabled,
            stats_widget_enabled: cfg.stats_widget_enabled,
            feature_ram_entries,
            last_ram_sample: Instant::now(),
            last_hw_sample: Instant::now(),
            cursor: [0.0, 0.0],
            hit_buttons: Vec::with_capacity(96),
            toast: Some((
                if ttb_running {
                    "Note: TranslucentTB is running in tray — click 'Close TranslucentTB' in Taskbar tab so BLJ Tools can control Win11 XAML".into()
                } else {
                    "BLJ Tools ready — Native Win11 XAML Clear, 8 Scenarios & Hover Float Active".into()
                },
                Instant::now(),
            )),
            ui_dirty: true,
            last_toast_visible: true,
            last_tick: Instant::now() - Duration::from_secs(2),
        };
        if !headless {
            app.apply_all_surfaces_now();
        }
        app
    }

    fn in_process_ram_flags(&mut self) -> InProcessFeatureFlags {
        InProcessFeatureFlags {
            clock_widget: self.clock_widget.is_running(),
            stats_widget: self.stats_widget.is_running(),
            live_wallpaper: self.wallpaper.is_running(),
            search_index: false,
        }
    }

    fn save_config(&self) {
        let mut raw_styles = [0u8; 8];
        for (i, &s) in self.surf_style.iter().enumerate() {
            raw_styles[i] = style_to_u8(s);
        }
        let cfg = ToolboxConfig {
            surf_on: self.surf_on,
            surf_style: raw_styles,
            surf_tint: self.surf_tint,
            dynamic_taskbar: self.dynamic_taskbar,
            tb_scenarios: self.tb_scenarios,
            tray_overflow_glass: self.tray_overflow_glass,
            tray_overflow_style: style_to_u8(self.tray_overflow_style),
            tray_overflow_tint: self.tray_overflow_tint,
            taskview_bar_glass: self.taskview_bar_glass,
            hover_anim: self.hover_anim,
            hud_enabled: self.taskbar_hud.is_running(),
            hud_x_offset: self.taskbar_hud.x_offset(),
            hud_metrics_mask: self.taskbar_hud.metrics_mask(),
            double_click_desktop_hide: self.desktop_dbl_click.is_running(),
            light_theme: self.light_theme,
            keep_awake: self.keep_awake,
            clock_widget_enabled: self.clock_widget_enabled,
            clock_widget_style: self.clock_widget.style() as u8,
            stats_widget_enabled: self.stats_widget_enabled,
            wallpaper_auto_pause: self.wallpaper_auto_pause,
            zen_auto_enabled: self.zen_settings.enabled,
            zen_idle_minutes: self.zen_settings.idle_minutes,
            zen_hide_icons: self.zen_settings.hide_desktop_icons,
            zen_hide_taskbar: self.zen_settings.hide_taskbar,
            zen_minimize_windows: self.zen_settings.minimize_windows,
            zen_skip_video: self.zen_settings.skip_on_video_fullscreen,
            glass_shell_enabled: self.glass_shell_enabled,
            genie_animation_enabled: self.genie_animation_enabled,
            live_wallpaper_path: self.live_wallpaper_path.clone(),
            start_with_windows: self.start_with_windows,
            app_brand_name: self.app_brand_name.clone(),
            cursive_brand_monogram: self.cursive_brand_monogram,
        };
        let _ = cfg.save();
    }

    fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
        self.ui_dirty = true;
    }

    fn refresh_tweaks(&mut self) {
        for (i, &t) in TweakId::ALL.iter().enumerate() {
            self.tweak_states[i] = read_tweak_state(t);
        }
        self.taskbar_left = is_taskbar_aligned_left();
    }

    fn apply_all_surfaces_now(&mut self) {
        if self.headless {
            return;
        }
        // 1. Evaluate active Win11 dynamic taskbar scenario & auto-hide tucked protection
        let (scen, rule) = evaluate_active_scenario(0, &self.tb_scenarios);
        self.active_scenario = scen;
        let autohide_tucked = is_primary_taskbar_autohide_tucked();
        let tb_on = self.surf_on[ShellSurface::Taskbar as usize];

        // Task View 3-finger-up Virtual Desktops bottom bar & 3-finger left/right switcher match Task View scenario (if enabled) or active style!
        let tv_scen = self.tb_scenarios[TaskbarScenario::TaskViewOpened as usize];
        let (tv_style, tv_tint) = if tv_scen.enabled {
            (tv_scen.style, tv_scen.tint_aabbggrr)
        } else {
            (rule.style, rule.tint_aabbggrr)
        };
        let tv_on = self.taskview_bar_glass;

        if let Some(ref mut tap) = self.xaml_tap {
            tap.sync_state(
                tb_on,
                rule,
                autohide_tucked,
                self.tray_overflow_glass,
                style_to_u8(self.tray_overflow_style),
                self.tray_overflow_tint,
                tv_on,
                tv_style,
                tv_tint,
                self.hover_anim,
            );
        }

        // 2. Non-taskbar Win32 surfaces (Explorer / Settings / IME — never touching 3-finger switcher or outer Tray frame!)
        let rules: [(ShellSurface, bool, NativeTaskbarStyle, u32); 3] = [
            ShellSurface::SettingsApp,
            ShellSurface::MicrosoftIme,
            ShellSurface::FileExplorer,
        ]
        .map(|s| {
            let idx = s as usize;
            (s, self.surf_on[idx], self.surf_style[idx], self.surf_tint[idx])
        });
        let _ = apply_per_surface_beautify(&rules);
    }

    fn any_surface_active(&self) -> bool {
        self.surf_on.iter().any(|&b| b)
            || self.tray_overflow_glass
            || self.hover_anim.enabled
    }

    fn tick_background_services(&mut self) -> bool {
        if self.headless {
            return false;
        }
        if self.last_ttb_check.elapsed() >= Duration::from_secs(4) {
            let prev_ttb = self.translucent_tb_running;
            let prev_glass = self.glass_shell_running;
            self.translucent_tb_running = is_translucent_tb_running();
            self.glass_shell_running = is_glass_shell_running();
            self.last_ttb_check = Instant::now();
            if self.translucent_tb_running != prev_ttb || self.glass_shell_running != prev_glass {
                self.ui_dirty = true;
            }
        }
        let mut live_sample_ticked = false;
        if self.last_hw_sample.elapsed() >= Duration::from_millis(820) {
            self.hw_snap = self.hw_monitor.sample().clone();
            self.taskbar_hud.update(&self.hw_snap);
            self.clock_widget.update_stats(&self.hw_snap);
            self.stats_widget.update_stats(&self.hw_snap);
            self.last_hw_sample = Instant::now();
            live_sample_ticked = true;
        }

        // R2: Persist widget close (`×`) so closed widgets stay closed on next launch
        let mut widget_closed_dirty = false;
        if self.clock_widget_enabled && !self.clock_widget.is_running() {
            self.clock_widget_enabled = false;
            self.clock_widget.stop();
            widget_closed_dirty = true;
        }
        if self.stats_widget_enabled && !self.stats_widget.is_running() {
            self.stats_widget_enabled = false;
            self.stats_widget.stop();
            widget_closed_dirty = true;
        }
        if widget_closed_dirty {
            self.save_config();
            self.ui_dirty = true;
        }

        // Follow-Up 2: Refresh Feature RAM Breakdown every ~1.2s while ResourceMonitor is active
        if self.page == PageId::ResourceMonitor
            && self.last_ram_sample.elapsed() >= Duration::from_millis(1200)
        {
            let flags = self.in_process_ram_flags();
            self.feature_ram_entries = collect_feature_ram_usage(&flags);
            self.last_ram_sample = Instant::now();
            live_sample_ticked = true;
        }

        if let Some(entered) = self.zen_ctrl.tick(self.zen_settings) {
            self.desktop_icons_visible = are_desktop_icons_visible();
            self.set_toast(if entered {
                "Auto-Idle Zen Mode active (move mouse to restore)"
            } else {
                "Welcome back — Zen Mode restored your desktop"
            });
            self.ui_dirty = true;
        }

        // Auto-pause Live Video Wallpaper during fullscreen games/movies!
        if self.wallpaper_auto_pause
            && (self.wallpaper.is_running() || self.paused_video_path.is_some())
        {
            let sig = query_desktop_signals(0);
            if sig.has_fullscreen_app {
                if self.wallpaper.is_running() {
                    if let Some(ref p) = self.wallpaper.active_path {
                        self.paused_video_path = Some(PathBuf::from(p));
                    }
                    self.wallpaper.stop();
                    self.ui_dirty = true;
                }
            } else if let Some(resume_p) = self.paused_video_path.take() {
                let _ = self.wallpaper.start_video(&resume_p);
                self.ui_dirty = true;
            }
        }

        if self.any_surface_active() {
            let prev_scenario = self.active_scenario;
            self.apply_all_surfaces_now();
            if self.active_scenario != prev_scenario {
                self.ui_dirty = true;
            }
        }
        live_sample_ticked
    }

    fn handle_action(&mut self, action: ActionId) {
        match action {
            ActionId::SelectPage(p) => {
                self.page = p;
                self.scroll_y = 0.0;
                self.accordion_collapsed = [false; 16];
                self.refresh_tweaks();
                self.desktop_icons_visible = are_desktop_icons_visible();
                if p == PageId::ResourceMonitor && !self.headless {
                    let flags = self.in_process_ram_flags();
                    self.feature_ram_entries = collect_feature_ram_usage(&flags);
                    self.last_ram_sample = Instant::now();
                }
            }
            ActionId::ToggleSidebarGroup(g) => {
                if g == 0 {
                    self.pers_expanded = !self.pers_expanded;
                } else {
                    self.wp_expanded = !self.wp_expanded;
                }
            }
            ActionId::ToggleAccordion(idx) => {
                let i = (idx as usize).min(15);
                self.accordion_collapsed[i] = !self.accordion_collapsed[i];
            }
            ActionId::FocusSearch => {
                self.search_focused = true;
                self.brand_focused = false;
            }
            ActionId::ClearSearch => {
                self.search_query.clear();
                self.search_focused = false;
            }
            ActionId::FocusBrandInput => {
                self.brand_focused = true;
                self.search_focused = false;
            }
            ActionId::ToggleCursiveBrand => {
                self.cursive_brand_monogram = !self.cursive_brand_monogram;
                self.save_config();
            }
            ActionId::ResetBrandName => {
                self.app_brand_name = default_brand_name();
                self.brand_focused = false;
                if let Some(w) = &self.window {
                    w.set_title(&format!(
                        "{} — Windows Customization, Hardware Monitor & Tweaks",
                        self.app_brand_name
                    ));
                }
                self.save_config();
                self.set_toast("Software name reset to BLJ Tools");
            }
            ActionId::ToggleLogs => {
                self.logs_enabled = !self.logs_enabled;
                self.set_toast(if self.logs_enabled {
                    "Verbose diagnostic status logs enabled"
                } else {
                    "Diagnostic logs hidden"
                });
            }
            ActionId::ToggleTheme => {
                self.light_theme = !self.light_theme;
                self.save_config();
                self.set_toast(if self.light_theme {
                    "Switched to CTM Light Pearl Theme"
                } else {
                    "Switched to CTM Obsidian Dark Theme"
                });
            }
            ActionId::ToggleSurfaceOn(surf) => {
                let idx = surf as usize;
                self.surf_on[idx] = !self.surf_on[idx];
                if self.surf_on[idx] && surf == ShellSurface::Taskbar {
                    self.tb_scenarios[0].enabled = true;
                }
                self.apply_all_surfaces_now();
                self.save_config();
                if self.surf_on[idx] && surf == ShellSurface::Taskbar && self.translucent_tb_running {
                    self.set_toast("Taskbar ON — Close TranslucentTB above so it doesn't override Win11 XAML Clear!");
                } else {
                    self.set_toast(format!(
                        "{:?} -> {}",
                        surf,
                        if self.surf_on[idx] { "ON" } else { "OFF (Restored Default)" }
                    ));
                }
            }
            ActionId::StopTranslucentTb => {
                let stopped = stop_translucent_tb();
                self.translucent_tb_running = is_translucent_tb_running();
                if let Some(ref mut tap) = self.xaml_tap {
                    tap.restore_all_now();
                }
                self.apply_all_surfaces_now();
                self.set_toast(if stopped || !self.translucent_tb_running {
                    "Closed TranslucentTB — BLJ Tools now has full exclusive Win11 XAML Taskbar control!"
                } else {
                    "Could not close TranslucentTB automatically — right-click TB in tray and click Exit"
                });
            }
            ActionId::ToggleScenarioEnabled(si) => {
                let i = (si as usize).min(7);
                if i == 0 {
                    // Desktop base state toggles the Taskbar Master Switch
                    self.surf_on[0] = !self.surf_on[0];
                    self.tb_scenarios[0].enabled = true;
                } else {
                    self.tb_scenarios[i].enabled = !self.tb_scenarios[i].enabled;
                    if self.tb_scenarios[i].enabled {
                        self.surf_on[0] = true;
                    }
                }
                self.apply_all_surfaces_now();
                self.save_config();
                let sc = TaskbarScenario::ALL[i];
                self.set_toast(format!(
                    "Scenario [{}] -> {}",
                    sc.short_name(),
                    if self.surf_on[0] && self.tb_scenarios[i].enabled { "ON" } else { "OFF" }
                ));
            }
            ActionId::CycleScenarioStyle(si) => {
                let i = (si as usize).min(7);
                let cur = u8_to_style(self.tb_scenarios[i].style);
                let next = match cur {
                    NativeTaskbarStyle::Clear => NativeTaskbarStyle::Acrylic,
                    NativeTaskbarStyle::Acrylic => NativeTaskbarStyle::Blur,
                    NativeTaskbarStyle::Blur => NativeTaskbarStyle::Opaque,
                    NativeTaskbarStyle::Opaque => NativeTaskbarStyle::Normal,
                    NativeTaskbarStyle::Normal => NativeTaskbarStyle::Clear,
                };
                self.tb_scenarios[i].style = style_to_u8(next);
                self.tb_scenarios[i].enabled = true;
                self.surf_on[0] = true;
                self.apply_all_surfaces_now();
                self.save_config();
                self.set_toast(format!(
                    "{} Style -> {}",
                    TaskbarScenario::ALL[i].short_name(),
                    next.label()
                ));
            }
            ActionId::CycleScenarioTint(si) => {
                let i = (si as usize).min(7);
                self.tb_scenarios[i].tint_aabbggrr = next_tint(self.tb_scenarios[i].tint_aabbggrr);
                if self.tb_scenarios[i].style <= 1 {
                    // Automatically switch from Clear/Default to Acrylic when picking a tint color!
                    self.tb_scenarios[i].style = 3;
                }
                self.tb_scenarios[i].enabled = true;
                self.surf_on[0] = true;
                self.apply_all_surfaces_now();
                self.save_config();
                let (tname, _) = tint_preview(self.tb_scenarios[i].tint_aabbggrr);
                self.set_toast(format!(
                    "{} Tint -> {tname}",
                    TaskbarScenario::ALL[i].short_name()
                ));
            }
            ActionId::ToggleScenarioBorder(si) => {
                let i = (si as usize).min(7);
                self.tb_scenarios[i].show_border = !self.tb_scenarios[i].show_border;
                self.apply_all_surfaces_now();
                self.save_config();
                self.set_toast(format!(
                    "{} Top 1px Line -> {}",
                    TaskbarScenario::ALL[i].short_name(),
                    if self.tb_scenarios[i].show_border { "SHOWN" } else { "HIDDEN" }
                ));
            }
            ActionId::ToggleTrayOverflowGlass => {
                self.tray_overflow_glass = !self.tray_overflow_glass;
                reset_stuck_shell_accents();
                self.apply_all_surfaces_now();
                self.save_config();
                self.set_toast(format!(
                    "System Tray Overflow (^) Rounded Glass -> {}",
                    if self.tray_overflow_glass { "ON" } else { "OFF (Windows Default)" }
                ));
            }
            ActionId::CycleTrayOverflowStyle => {
                self.tray_overflow_style = match self.tray_overflow_style {
                    NativeTaskbarStyle::Clear => NativeTaskbarStyle::Acrylic,
                    NativeTaskbarStyle::Acrylic => NativeTaskbarStyle::Opaque,
                    _ => NativeTaskbarStyle::Clear,
                };
                self.tray_overflow_glass = true;
                self.apply_all_surfaces_now();
                self.save_config();
                self.set_toast(format!(
                    "Tray Overflow (^) Mode -> {}",
                    style_short(self.tray_overflow_style)
                ));
            }
            ActionId::CycleTrayOverflowTint => {
                self.tray_overflow_tint = next_tint(self.tray_overflow_tint);
                if self.tray_overflow_style == NativeTaskbarStyle::Clear {
                    self.tray_overflow_style = NativeTaskbarStyle::Acrylic;
                }
                self.tray_overflow_glass = true;
                self.apply_all_surfaces_now();
                self.save_config();
                let (name, _) = tint_preview(self.tray_overflow_tint);
                self.set_toast(format!("Tray Overflow (^) Tint -> {name}"));
            }
            ActionId::ToggleTaskViewBarGlass => {
                self.taskview_bar_glass = !self.taskview_bar_glass;
                self.apply_all_surfaces_now();
                self.save_config();
                self.set_toast(format!(
                    "3-Finger Swipe Up (Task View) Virtual Desktops Bar Sync -> {}",
                    if self.taskview_bar_glass { "ON" } else { "OFF" }
                ));
            }
            ActionId::ToggleHoverAnim => {
                self.hover_anim.enabled = !self.hover_anim.enabled;
                self.apply_all_surfaces_now();
                self.save_config();
                self.set_toast(format!(
                    "Taskbar Icon Hover Float Animation -> {}",
                    if self.hover_anim.enabled { "ON" } else { "OFF" }
                ));
            }
            ActionId::CycleHoverAnimMode => {
                self.hover_anim.mode = (self.hover_anim.mode + 1) % 3;
                self.hover_anim.enabled = true;
                self.apply_all_surfaces_now();
                self.save_config();
                self.set_toast(format!(
                    "Icon Hover Style -> {}",
                    HoverAnimConfig::mode_label(self.hover_anim.mode)
                ));
            }
            ActionId::CycleHoverLiftPx => {
                self.hover_anim.lift_px = match self.hover_anim.lift_px {
                    0..=5 => 7,
                    6..=8 => 10,
                    9..=11 => 13,
                    _ => 4,
                };
                self.hover_anim.enabled = true;
                self.apply_all_surfaces_now();
                self.save_config();
                self.set_toast(format!("Icon Float Lift -> -{}px", self.hover_anim.lift_px));
            }
            ActionId::CycleHoverScalePct => {
                self.hover_anim.scale_pct = match self.hover_anim.scale_pct {
                    0..=112 => 118,
                    113..=121 => 125,
                    122..=129 => 132,
                    _ => 110,
                };
                if self.hover_anim.mode == 0 {
                    self.hover_anim.mode = 1;
                }
                self.hover_anim.enabled = true;
                self.apply_all_surfaces_now();
                self.save_config();
                self.set_toast(format!("Icon Hover Scale -> {}%", self.hover_anim.scale_pct));
            }
            ActionId::CycleHoverSpeedPct => {
                self.hover_anim.speed_pct = match self.hover_anim.speed_pct {
                    0..=85 => 100,
                    86..=115 => 135,
                    116..=150 => 170,
                    _ => 75,
                };
                self.hover_anim.enabled = true;
                self.apply_all_surfaces_now();
                self.save_config();
                self.set_toast(format!("Icon Spring Speed -> {}%", self.hover_anim.speed_pct));
            }
            ActionId::CycleSurfaceStyle(surf) => {
                let idx = surf as usize;
                self.surf_style[idx] = cycle_non_normal_style(self.surf_style[idx]);
                self.surf_on[idx] = true;
                self.apply_all_surfaces_now();
                self.save_config();
                self.set_toast(format!(
                    "{:?} Mode -> {}",
                    surf,
                    self.surf_style[idx].label()
                ));
            }
            ActionId::CycleSurfaceTint(surf) => {
                let idx = surf as usize;
                self.surf_tint[idx] = next_tint(self.surf_tint[idx]);
                self.surf_on[idx] = true;
                self.apply_all_surfaces_now();
                self.save_config();
                let (name, _) = tint_preview(self.surf_tint[idx]);
                self.set_toast(format!("{:?} Tint -> {name}", surf));
            }
            ActionId::ToggleDynamicTaskbar => {
                self.dynamic_taskbar = !self.dynamic_taskbar;
                if self.dynamic_taskbar {
                    self.surf_on[ShellSurface::Taskbar as usize] = true;
                    self.tb_scenarios[TaskbarScenario::Desktop as usize].enabled = true;
                    self.tb_scenarios[TaskbarScenario::Desktop as usize].style = 1; // Clear
                    self.tb_scenarios[TaskbarScenario::MaximizedWindow as usize].enabled = true;
                    self.tb_scenarios[TaskbarScenario::MaximizedWindow as usize].style = 3; // Acrylic
                } else {
                    self.tb_scenarios[TaskbarScenario::MaximizedWindow as usize].enabled = false;
                }
                self.apply_all_surfaces_now();
                self.save_config();
                self.set_toast(if self.dynamic_taskbar {
                    "Dynamic Scenarios ON (Desktop Clear -> Maximized Acrylic)"
                } else {
                    "Maximized Override OFF (Desktop Base Scenario Active)"
                });
            }
            ActionId::SetAlignLeft => {
                if set_taskbar_aligned_left(true).is_ok() {
                    self.taskbar_left = true;
                    self.set_toast("Taskbar Alignment -> Left (Classic)");
                }
            }
            ActionId::SetAlignCenter => {
                if set_taskbar_aligned_left(false).is_ok() {
                    self.taskbar_left = false;
                    self.set_toast("Taskbar Alignment -> Center (Win11)");
                }
            }
            ActionId::ToggleAlign => {
                let next = !self.taskbar_left;
                if set_taskbar_aligned_left(next).is_ok() {
                    self.taskbar_left = next;
                    self.set_toast(if next {
                        "Taskbar Alignment -> Left (Classic)"
                    } else {
                        "Taskbar Alignment -> Center (Win11)"
                    });
                }
            }
            ActionId::RestoreTaskbar => {
                self.surf_on = [false; 8];
                self.dynamic_taskbar = false;
                self.tray_overflow_glass = false;
                self.hover_anim.enabled = false;
                if let Some(ref mut tap) = self.xaml_tap {
                    tap.restore_all_now();
                }
                reset_stuck_shell_accents();
                restore_windows_taskbar();
                let _ = apply_shell_beautify(
                    NativeTaskbarStyle::Normal,
                    0,
                    ShellBeautifyTargets::default(),
                );
                self.save_config();
                self.set_toast("Restored stock Windows 11 taskbar, tray flyout & 3-finger switcher");
            }
            ActionId::ToggleDesktopIcons => match toggle_desktop_icons() {
                Ok(vis) => {
                    self.desktop_icons_visible = vis;
                    self.set_toast(if vis {
                        "Desktop Icons -> SHOWN"
                    } else {
                        "Desktop Icons -> HIDDEN"
                    });
                }
                Err(e) => self.set_toast(e),
            },
            ActionId::ToggleDoubleClickDesktop => {
                if self.desktop_dbl_click.is_running() {
                    self.desktop_dbl_click.stop();
                    self.set_toast("Double-Click Desktop to Hide Icons -> OFF");
                } else {
                    self.desktop_dbl_click.start();
                    self.set_toast("Double-Click Desktop to Hide Icons -> ON");
                }
                self.save_config();
            }
            ActionId::PickVideoWallpaper => {
                if let Some(video) = pick_video_file_dialog() {
                    match self.wallpaper.start_video(&video) {
                        Ok(()) => {
                            self.live_wallpaper_path = Some(video.display().to_string());
                            self.save_config();
                            self.set_toast(format!(
                                "Live Wallpaper active -> {}",
                                video.file_name().and_then(|n| n.to_str()).unwrap_or("video")
                            ));
                        }
                        Err(e) => self.set_toast(e),
                    }
                } else {
                    self.set_toast("No video selected (or drag & drop any .mp4 / .webm onto window)");
                }
            }
            ActionId::StopWallpaper => {
                self.paused_video_path = None;
                self.wallpaper.stop();
                self.live_wallpaper_path = None;
                self.save_config();
                self.set_toast("Live Wallpaper stopped — static wallpaper restored");
            }
            ActionId::ToggleWallpaperAutoPause => {
                self.wallpaper_auto_pause = !self.wallpaper_auto_pause;
                self.save_config();
                self.set_toast(format!(
                    "Auto-Pause Live Wallpaper on Fullscreen -> {}",
                    if self.wallpaper_auto_pause { "ON" } else { "OFF" }
                ));
            }
            ActionId::ToggleClockWidget => {
                if self.clock_widget.is_running() {
                    self.clock_widget.stop();
                    self.clock_widget_enabled = false;
                    self.set_toast("Desktop Clock Widget -> OFF");
                } else {
                    self.clock_widget.update_stats(&self.hw_snap);
                    self.clock_widget.start();
                    self.clock_widget_enabled = true;
                    self.set_toast(format!(
                        "Desktop Clock Widget -> ON ({})",
                        self.clock_widget.style().label()
                    ));
                }
                self.save_config();
            }
            ActionId::CycleClockStyle => {
                let next = self.clock_widget.style().next();
                self.clock_widget.set_style(next);
                self.save_config();
                self.set_toast(format!("Clock Style -> {}", next.label()));
            }
            ActionId::SetClockStyleAndStart(st) => {
                let style = ClockWidgetStyle::from_u8(st);
                self.clock_widget.set_style(style);
                if !self.clock_widget.is_running() {
                    self.clock_widget.update_stats(&self.hw_snap);
                    self.clock_widget.start();
                }
                self.clock_widget_enabled = true;
                self.save_config();
                self.set_toast(format!("Activated Desktop Clock -> {}", style.label()));
            }
            ActionId::ToggleStatsWidget => {
                if self.stats_widget.is_running() {
                    self.stats_widget.stop();
                    self.stats_widget_enabled = false;
                    self.set_toast("Desktop System Overview HUD -> OFF");
                } else {
                    self.stats_widget.update_stats(&self.hw_snap);
                    self.stats_widget.start();
                    self.stats_widget_enabled = true;
                    self.set_toast("Desktop System Overview HUD -> ON");
                }
                self.save_config();
            }
            ActionId::SelectWidgetCat(cat) => {
                self.widget_cat = cat.min(5);
            }
            ActionId::ActivateWidgetPreset(cat, idx) => match (cat, idx) {
                (0, 0) | (1, 0) | (3, 0) | (4, 1) => self.handle_action(ActionId::SetClockStyleAndStart(0)),
                (0, 1) | (2, 1) | (3, 1) => self.handle_action(ActionId::SetClockStyleAndStart(1)),
                (0, 2) | (2, 5) | (3, 2) | (5, 2) => self.handle_action(ActionId::SetClockStyleAndStart(2)),
                (0, 3) | (1, 2) | (2, 2) | (5, 0) => self.handle_action(ActionId::ToggleStatsWidget),
                (0, 4) | (2, 3) => self.handle_action(ActionId::ToggleDesktopIcons),
                (0, 5) | (1, 1) | (2, 0) | (5, 1) => self.handle_action(ActionId::ToggleTaskbarHud),
                (1, 3) => self.handle_action(ActionId::ToggleZenNow),
                (1, 4) => self.handle_action(ActionId::ToggleDynamicTaskbar),
                (1, 5) => self.handle_action(ActionId::ToggleTweak(TweakId::DarkMode)),
                (2, 4) => self.handle_action(ActionId::PickVideoWallpaper),
                (3, 3) => self.handle_action(ActionId::ToggleTweak(TweakId::ShowClockSeconds)),
                (3, 4) => self.handle_action(ActionId::SetAlignCenter),
                (3, 5) => self.handle_action(ActionId::SetAlignLeft),
                (4, 0) => self.handle_action(ActionId::ToggleTweak(TweakId::HideTaskbarWidgets)),
                _ => self.handle_action(ActionId::ToggleClockWidget),
            },
            ActionId::RemoveAllWidgets => {
                self.clock_widget.stop();
                self.stats_widget.stop();
                self.clock_widget_enabled = false;
                self.stats_widget_enabled = false;
                self.save_config();
                self.set_toast("Removed all active Desktop / Wallpaper Widgets");
            }
            ActionId::LaunchGlassShell(try_mode) => {
                match launch_glass_shell(try_mode) {
                    Ok(()) => {
                        self.glass_shell_running = true;
                        self.glass_shell_enabled = true;
                        self.save_config();
                        self.set_toast(if try_mode {
                            "BLJ Glass Shell started alongside Windows taskbar (--try)"
                        } else {
                            "BLJ Glass Shell active — Bar, Pill, Start, Quick Settings & Spotify!"
                        });
                    }
                    Err(e) => self.set_toast(e),
                }
            }
            ActionId::OpenGlassShellSettings => {
                if let Err(e) = open_glass_shell_settings() {
                    self.set_toast(e);
                } else {
                    self.glass_shell_running = true;
                    self.set_toast("Opened BLJ Glass Shell Settings");
                }
            }
            ActionId::StopGlassShell => {
                stop_glass_shell();
                self.glass_shell_running = false;
                self.glass_shell_enabled = false;
                self.save_config();
                self.set_toast("Stopped BLJ Glass Shell and restored Windows taskbar");
            }
            ActionId::ShellSet(s) => {
                let c = &mut self.shell_cfg;
                let msg = match s {
                    ShellSetting::IconSizeDec => {
                        c.icon_size = (c.icon_size - 2).clamp(16, 32);
                        c.save_toml_key("bar", "icon_size", &format!("{}.0", c.icon_size));
                        format!("Glass Shell taskbar icon size: {} px", c.icon_size)
                    }
                    ShellSetting::IconSizeInc => {
                        c.icon_size = (c.icon_size + 2).clamp(16, 32);
                        c.save_toml_key("bar", "icon_size", &format!("{}.0", c.icon_size));
                        format!("Glass Shell taskbar icon size: {} px", c.icon_size)
                    }
                    ShellSetting::CycleEdge => {
                        c.edge = if c.edge == "bottom" { "top" } else { "bottom" }.into();
                        c.save_toml_key("bar", "edge", &format!("\"{}\"", c.edge));
                        format!("Glass Shell bar position: {}", c.edge)
                    }
                    ShellSetting::CycleHide => {
                        c.hide = match c.hide.as_str() {
                            "never" => "covered",
                            "covered" | "smart" => "always",
                            _ => "never",
                        }
                        .into();
                        c.save_toml_key("bar", "hide", &format!("\"{}\"", c.hide));
                        format!("Glass Shell auto-hide: {}", if c.hide == "covered" { "smart (when covered)" } else { &c.hide })
                    }
                    ShellSetting::ToggleReserveSpace => {
                        c.reserve_space = !c.reserve_space;
                        c.save_toml_key("bar", "reserve_space", if c.reserve_space { "true" } else { "false" });
                        format!("Reserve screen space: {}", if c.reserve_space { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleMagnify => {
                        c.magnify = !c.magnify;
                        c.save_toml_key("bar", "magnify", if c.magnify { "true" } else { "false" });
                        format!("Hover icon magnify: {}", if c.magnify { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleLabels => {
                        c.labels = !c.labels;
                        c.save_toml_key("bar", "labels", if c.labels { "true" } else { "false" });
                        format!("Taskbar app labels: {}", if c.labels { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleMiddleClickCloses => {
                        c.middle_click_closes = !c.middle_click_closes;
                        c.save_toml_key("bar", "middle_click_closes", if c.middle_click_closes { "true" } else { "false" });
                        format!("Middle-click closes app: {}", if c.middle_click_closes { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleAllScreens => {
                        c.all_screens = !c.all_screens;
                        c.save_toml_key("bar", "all_screens", if c.all_screens { "true" } else { "false" });
                        format!("Show bar on all screens: {}", if c.all_screens { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleFloatingPanels => {
                        c.floating_panels = !c.floating_panels;
                        c.save_toml_key("bar", "floating_panels", if c.floating_panels { "true" } else { "false" });
                        format!("Floating panels: {}", if c.floating_panels { "On" } else { "Off" })
                    }
                    ShellSetting::CycleUiScale => {
                        c.size = match c.size.as_str() {
                            "small" => "normal",
                            "normal" => "large",
                            _ => "small",
                        }
                        .into();
                        c.save_toml_key("general", "size", &format!("\"{}\"", c.size));
                        format!("Glass Shell UI scale: {}", c.size)
                    }
                    ShellSetting::CycleTheme => {
                        c.theme = match c.theme.as_str() {
                            "auto" => "dark",
                            "dark" => "light",
                            _ => "auto",
                        }
                        .into();
                        c.save_toml_key("look", "theme", &format!("\"{}\"", c.theme));
                        format!("Glass Shell theme: {}", c.theme)
                    }
                    ShellSetting::CycleGlass => {
                        c.glass = if c.glass == "live" { "wallpaper" } else { "live" }.into();
                        c.save_toml_key("look", "glass", &format!("\"{}\"", c.glass));
                        format!("Glass backdrop: {}", c.glass)
                    }
                    ShellSetting::TintDec => {
                        c.tint = (c.tint - 0.08).clamp(0.30, 0.95);
                        c.save_toml_key("look", "tint", &format!("{:.2}", c.tint));
                        format!("Glass tint strength: {:.0}%", c.tint * 100.0)
                    }
                    ShellSetting::TintInc => {
                        c.tint = (c.tint + 0.08).clamp(0.30, 0.95);
                        c.save_toml_key("look", "tint", &format!("{:.2}", c.tint));
                        format!("Glass tint strength: {:.0}%", c.tint * 100.0)
                    }
                    ShellSetting::CycleMotionStyle => {
                        c.style = match c.style.as_str() {
                            "springy" => "gentle",
                            "gentle" => "crisp",
                            _ => "springy",
                        }
                        .into();
                        c.save_toml_key("look", "style", &format!("\"{}\"", c.style));
                        format!("Motion character: {}", c.style)
                    }
                    ShellSetting::CycleMotionSpeed => {
                        c.speed = match c.speed.as_str() {
                            "relaxed" => "normal",
                            "normal" => "brisk",
                            _ => "relaxed",
                        }
                        .into();
                        c.save_toml_key("look", "speed", &format!("\"{}\"", c.speed));
                        format!("Motion speed: {}", c.speed)
                    }
                    ShellSetting::ToggleGenieAnimation => {
                        c.genie_animation = !c.genie_animation;
                        let val = c.genie_animation;
                        c.save_toml_key("look", "genie_animation", if val { "true" } else { "false" });
                        self.genie_animation_enabled = val;
                        self.save_config();
                        format!(
                            "Genie / Lamp Window Animation: {}",
                            if val { "On" } else { "Off" }
                        )
                    }
                    ShellSetting::ToggleMarquee => {
                        c.marquee = !c.marquee;
                        c.save_toml_key("look", "marquee", if c.marquee { "true" } else { "false" });
                        format!("Scroll long titles: {}", if c.marquee { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleAlbumColour => {
                        c.album_colour = !c.album_colour;
                        c.save_toml_key("look", "album_colour", if c.album_colour { "true" } else { "false" });
                        format!("Album cover accent tint: {}", if c.album_colour { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleHwStrip => {
                        c.show_hw_strip = !c.show_hw_strip;
                        c.save_order();
                        format!("Inline Disk·RAM·CPU strip: {}", if c.show_hw_strip { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleNetIsland => {
                        c.show_net = !c.show_net;
                        c.save_order();
                        format!("Network speed island: {}", if c.show_net { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleTrayIsland => {
                        c.show_tray = !c.show_tray;
                        c.save_order();
                        format!("System tray island: {}", if c.show_tray { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleAiLimits => {
                        c.show_ai_limits = !c.show_ai_limits;
                        c.save_order();
                        format!("AI Limits pill: {}", if c.show_ai_limits { "On" } else { "Off" })
                    }
                    ShellSetting::CycleDiskMode => {
                        c.disk = if c.disk == "free" { "activity" } else { "free" }.into();
                        c.save_toml_key("bar", "disk", &format!("\"{}\"", c.disk));
                        format!("Disk island mode: {}", c.disk)
                    }
                    ShellSetting::ToggleWinKey => {
                        c.win_key = !c.win_key;
                        c.save_toml_key("general", "win_key", if c.win_key { "true" } else { "false" });
                        format!("Win key opens BLJ Start: {}", if c.win_key { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleAltTab => {
                        c.alt_tab = !c.alt_tab;
                        c.save_toml_key("general", "alt_tab", if c.alt_tab { "true" } else { "false" });
                        format!("BLJ Alt+Tab switcher: {}", if c.alt_tab { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleClipsKey => {
                        c.clips_key = !c.clips_key;
                        c.save_toml_key("general", "clips_key", if c.clips_key { "true" } else { "false" });
                        format!("Win+V clipboard stash: {}", if c.clips_key { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleSearchAllApps => {
                        c.search_all_apps = !c.search_all_apps;
                        c.save_toml_key("search", "all_apps", if c.search_all_apps { "true" } else { "false" });
                        format!("Show all apps below pins: {}", if c.search_all_apps { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleSearchFiles => {
                        c.search_files = !c.search_files;
                        c.save_toml_key("search", "files", if c.search_files { "true" } else { "false" });
                        format!("Include files in Start search: {}", if c.search_files { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleSearchRecent => {
                        c.search_recent = !c.search_recent;
                        c.save_toml_key("search", "recent", if c.search_recent { "true" } else { "false" });
                        format!("Include recent items in search: {}", if c.search_recent { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleGamesStepAside => {
                        c.games_step_aside = !c.games_step_aside;
                        c.save_toml_key("games", "step_aside", if c.games_step_aside { "true" } else { "false" });
                        format!("Step aside for fullscreen games: {}", if c.games_step_aside { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleDnd => {
                        c.dnd = !c.dnd;
                        c.save_toml_key("alerts", "do_not_disturb", if c.dnd { "true" } else { "false" });
                        format!("Do Not Disturb: {}", if c.dnd { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleAlertsInPill => {
                        c.alerts_in_pill = !c.alerts_in_pill;
                        c.save_toml_key("alerts", "in_pill", if c.alerts_in_pill { "true" } else { "false" });
                        format!("Show alerts in Pill: {}", if c.alerts_in_pill { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleAlertsShots => {
                        c.alerts_shots = !c.alerts_shots;
                        c.save_toml_key("alerts", "shots", if c.alerts_shots { "true" } else { "false" });
                        format!("Screenshot drop in Pill: {}", if c.alerts_shots { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleAlertsCodes => {
                        c.alerts_codes = !c.alerts_codes;
                        c.save_toml_key("alerts", "codes", if c.alerts_codes { "true" } else { "false" });
                        format!("2FA code capture: {}", if c.alerts_codes { "On" } else { "Off" })
                    }
                    ShellSetting::ImportWinStart => {
                        let ps = r#"
$tmp = "$env:TEMP\blj_start_layout.json"
Export-StartLayout -Path $tmp -ErrorAction Stop
$json = Get-Content $tmp -Raw | ConvertFrom-Json
$shell = New-Object -ComObject Shell.Application
$ns = $shell.NameSpace("shell:AppsFolder")
$byName = @{}
foreach ($it in $ns.Items()) { if (-not $byName.ContainsKey($it.Name)) { $byName[$it.Name] = $it.Path } }
$pins = @()
foreach ($p in $json.pinnedList) {
    if ($p.packagedAppId) { $pins += $p.packagedAppId }
    elseif ($p.desktopAppLink) {
        $stem = [System.IO.Path]::GetFileNameWithoutExtension($p.desktopAppLink)
        if ($byName.ContainsKey($stem)) { $pins += $byName[$stem] }
    }
}
if ($pins.Count -gt 0) {
    $cfgPath = "$env:LOCALAPPDATA\BLJ_Glass\config.toml"
    $raw = if (Test-Path $cfgPath) { Get-Content $cfgPath -Raw } else { "[bar]`n" }
    $grouped = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
    foreach ($m in [regex]::Matches($raw, '(?ms)\[\[bar\.start_folders\]\].*?(?=\[\[|\[[a-z]|\z)')) {
        foreach ($q in [regex]::Matches($m.Value, '"([^"]+)"|''([^'']+)''')) {
            $val = if ($q.Groups[1].Success) { $q.Groups[1].Value.Replace('\\','\') } else { $q.Groups[2].Value }
            if ($val) { $null = $grouped.Add($val) }
        }
    }
    $pins = @($pins | Where-Object { -not $grouped.Contains($_) })
    $lines = $raw -split "`r?`n" | Where-Object { -not $_.Trim().StartsWith("start_pins =") }
    $pinsToml = "start_pins = [" + (($pins | ForEach-Object { '"' + ($_.Replace('\','\\')) + '"' }) -join ", ") + "]"
    $out = New-Object System.Collections.Generic.List[string]
    $ins = $false
    foreach ($l in $lines) {
        $out.Add($l)
        if (-not $ins -and $l.Trim() -eq "[bar]") { $out.Add($pinsToml); $ins = $true }
    }
    if (-not $ins) { $out.Add("[bar]"); $out.Add($pinsToml) }
    [System.IO.File]::WriteAllText($cfgPath, ($out -join "`n") + "`n")
}
"#;
                        let mut cmd = std::process::Command::new("powershell");
                        cmd.args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", ps]);
                        #[cfg(target_os = "windows")]
                        {
                            use std::os::windows::process::CommandExt;
                            cmd.creation_flags(0x0800_0000);
                        }
                        match cmd.status() {
                            Ok(st) if st.success() => "Imported pinned apps from Windows 11 Start!".into(),
                            _ => "Could not export Windows Start layout".into(),
                        }
                    }
                    ShellSetting::CycleClock => {
                        c.clock = match c.clock.as_str() {
                            "auto" => "h12",
                            "h12" => "h24",
                            _ => "auto",
                        }
                        .into();
                        c.save_toml_key("general", "clock", &format!("\"{}\"", c.clock));
                        format!("Taskbar clock format: {}", c.clock)
                    }
                    ShellSetting::CycleAppsOn => {
                        c.apps_on = match c.apps_on.as_str() {
                            "everywhere" => "main_and_own",
                            "main_and_own" => "own",
                            _ => "everywhere",
                        }
                        .into();
                        c.save_toml_key("bar", "apps_on", &format!("\"{}\"", c.apps_on));
                        format!("Multi-monitor taskbar apps: {}", c.apps_on)
                    }
                    ShellSetting::ToggleHomeMedia => {
                        c.home_media = !c.home_media;
                        c.save_toml_key("home", "media", if c.home_media { "true" } else { "false" });
                        format!("Home pill Music card: {}", if c.home_media { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleHomeStash => {
                        c.home_stash = !c.home_stash;
                        c.save_toml_key("home", "stash", if c.home_stash { "true" } else { "false" });
                        format!("Home pill Clipboard Stash: {}", if c.home_stash { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleHomeTodo => {
                        c.home_todo = !c.home_todo;
                        c.save_toml_key("home", "todo", if c.home_todo { "true" } else { "false" });
                        format!("Home pill To-Do list: {}", if c.home_todo { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleHomeNotes => {
                        c.home_notes = !c.home_notes;
                        c.save_toml_key("home", "notifications", if c.home_notes { "true" } else { "false" });
                        format!("Home pill Notifications: {}", if c.home_notes { "On" } else { "Off" })
                    }
                    ShellSetting::CycleWeatherUnits => {
                        c.weather_units = if c.weather_units == "celsius" { "fahrenheit" } else { "celsius" }.into();
                        c.save_toml_key("weather", "units", &format!("\"{}\"", c.weather_units));
                        format!("Weather units: {}", c.weather_units)
                    }
                    ShellSetting::CycleSearchEngine => {
                        c.search_engine = match c.search_engine.as_str() {
                            "google" => "bing",
                            "bing" => "duckduckgo",
                            _ => "google",
                        }
                        .into();
                        c.save_toml_key("search", "engine", &format!("\"{}\"", c.search_engine));
                        format!("Start web search engine: {}", c.search_engine)
                    }
                    ShellSetting::CycleAlertSeconds => {
                        c.alert_seconds = match c.alert_seconds {
                            3 => 6,
                            6 => 10,
                            _ => 3,
                        };
                        c.save_toml_key("alerts", "seconds", &c.alert_seconds.to_string());
                        format!("Pill alert duration: {}s", c.alert_seconds)
                    }
                    ShellSetting::ToggleMediaKeys => {
                        c.media_keys = !c.media_keys;
                        c.save_toml_key("general", "media_keys", if c.media_keys { "true" } else { "false" });
                        format!("Media keys HUD override: {}", if c.media_keys { "On" } else { "Off" })
                    }
                    ShellSetting::ToggleClipboardFeed => {
                        c.clipboard_feed = !c.clipboard_feed;
                        c.save_toml_key("feeds", "clipboard", if c.clipboard_feed { "true" } else { "false" });
                        format!("Clipboard stash capture: {}", if c.clipboard_feed { "On" } else { "Off" })
                    }
                };
                self.set_toast(msg);
            }
            ActionId::ToggleTaskbarHud => {
                if self.taskbar_hud.is_running() {
                    self.taskbar_hud.stop();
                    self.set_toast("Taskbar Hardware Monitor Strip -> OFF");
                } else {
                    self.taskbar_hud.update(&self.hw_snap);
                    self.taskbar_hud.start();
                    self.set_toast("Taskbar Hardware Monitor Strip -> ON (pinned next to Tray)");
                }
                self.save_config();
            }
            ActionId::ToggleHudMetric(bit) => {
                self.taskbar_hud.toggle_metric(bit);
                self.save_config();
                self.set_toast("Updated Taskbar Monitor Strip sensors");
            }
            ActionId::HudNudgeLeft => {
                let next = self.taskbar_hud.x_offset() - 20;
                self.taskbar_hud.set_x_offset(next);
                self.save_config();
                self.set_toast(format!("Taskbar Strip X Offset -> {next}px"));
            }
            ActionId::HudNudgeRight => {
                let next = self.taskbar_hud.x_offset() + 20;
                self.taskbar_hud.set_x_offset(next);
                self.save_config();
                self.set_toast(format!("Taskbar Strip X Offset -> {next}px"));
            }
            ActionId::ToggleZenAuto => {
                self.zen_settings.enabled = !self.zen_settings.enabled;
                if !self.zen_settings.enabled {
                    self.zen_ctrl.exit();
                }
                self.save_config();
                self.set_toast(format!(
                    "Auto-Idle Zen Mode -> {} ({} min)",
                    if self.zen_settings.enabled { "ON" } else { "OFF" },
                    self.zen_settings.idle_minutes
                ));
            }
            ActionId::ZenMinsDec => {
                self.zen_settings.idle_minutes = self.zen_settings.idle_minutes.saturating_sub(1).max(1);
                self.save_config();
            }
            ActionId::ZenMinsInc => {
                self.zen_settings.idle_minutes = (self.zen_settings.idle_minutes + 1).min(60);
                self.save_config();
            }
            ActionId::ToggleZenIcons => {
                self.zen_settings.hide_desktop_icons = !self.zen_settings.hide_desktop_icons;
                self.save_config();
            }
            ActionId::ToggleZenTaskbar => {
                self.zen_settings.hide_taskbar = !self.zen_settings.hide_taskbar;
                self.save_config();
            }
            ActionId::ToggleZenMinimize => {
                self.zen_settings.minimize_windows = !self.zen_settings.minimize_windows;
                self.save_config();
            }
            ActionId::ToggleZenSkipVideo => {
                self.zen_settings.skip_on_video_fullscreen = !self.zen_settings.skip_on_video_fullscreen;
                self.save_config();
            }
            ActionId::ToggleZenNow => {
                if self.zen_ctrl.active {
                    self.zen_ctrl.exit();
                    self.desktop_icons_visible = are_desktop_icons_visible();
                    self.set_toast("Zen Mode OFF — Desktop restored");
                } else {
                    self.zen_ctrl.enter(self.zen_settings);
                    self.desktop_icons_visible = are_desktop_icons_visible();
                    self.set_toast("Zen Mode ACTIVE — move mouse to restore");
                }
            }
            ActionId::ToggleTweak(tweak) => {
                let idx = TweakId::ALL.iter().position(|&t| t == tweak).unwrap_or(0);
                let new_val = !self.tweak_states[idx];
                match set_tweak_state(tweak, new_val) {
                    Ok(()) => {
                        self.tweak_states[idx] = new_val;
                        self.set_toast(format!(
                            "{} -> {}",
                            tweak.title(),
                            if new_val { "ENABLED" } else { "DISABLED" }
                        ));
                    }
                    Err(e) => self.set_toast(e),
                }
            }
            ActionId::ToggleKeepAwake => {
                self.keep_awake = !self.keep_awake;
                set_keep_awake(self.keep_awake);
                self.save_config();
                self.set_toast(if self.keep_awake {
                    "Prevent Auto-Sleep (Keep Awake) -> ON"
                } else {
                    "Prevent Auto-Sleep (Keep Awake) -> OFF"
                });
            }
            ActionId::OpenWinUpdate => {
                let _ = launch_target("ms-settings:windowsupdate");
                self.set_toast("Opened Windows Update Settings");
            }
            ActionId::OpenBitLocker => {
                let _ = launch_target("control.exe");
                self.set_toast("Opened Control Panel / BitLocker");
            }
            ActionId::RestartExplorer => match restart_explorer() {
                Ok(()) => self.set_toast("Restarted Windows Explorer — shell changes applied!"),
                Err(e) => self.set_toast(e),
            },
            ActionId::RestoreDefaultTweaks => match restore_default_tweaks() {
                Ok(()) => {
                    self.refresh_tweaks();
                    self.set_toast("Restored all Windows tweaks to defaults");
                }
                Err(e) => self.set_toast(e),
            },
            ActionId::ToggleAutostart => {
                let enable = !is_startup_enabled();
                let exe = std::env::current_exe()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                match set_startup_enabled(enable, &exe) {
                    Ok(()) => {
                        self.start_with_windows = enable;
                        self.save_config();
                        self.set_toast(format!(
                            "Start with Windows -> {}",
                            if enable { "ENABLED (--startup)" } else { "DISABLED" }
                        ));
                    }
                    Err(e) => self.set_toast(e),
                }
            }
            ActionId::OpenConfigFolder => {
                let dir = std::env::var("APPDATA")
                    .map(|a| format!("{a}\\BLJ_Tools"))
                    .unwrap_or_else(|_| ".".into());
                let _ = std::fs::create_dir_all(&dir);
                let _ = launch_target(&dir);
                self.set_toast("Opened %APPDATA%\\BLJ_Tools");
            }
            ActionId::OpenTaskManager => {
                let _ = launch_target("taskmgr.exe");
            }
            ActionId::LaunchFloatingDock => {
                let adj = std::env::current_exe()
                    .ok()
                    .and_then(|p| p.parent().map(|d| d.join("blj-launcher.exe")))
                    .filter(|p| p.is_file());
                if let Some(exe) = adj {
                    let _ = std::process::Command::new(exe).spawn();
                    self.set_toast("Launched Floating Dock Bar");
                } else {
                    self.set_toast("Floating Dock binary (blj-launcher.exe) is in target/release");
                }
            }
            ActionId::QuitCompletely => {}
        }
    }

    fn matches_search(&self, title: &str, desc: &str) -> bool {
        let q = self.search_query.trim();
        if q.is_empty() {
            return true;
        }
        let ql = q.to_ascii_lowercase();
        title.to_ascii_lowercase().contains(&ql) || desc.to_ascii_lowercase().contains(&ql)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_accordion(
        &self,
        pal: &ThemePalette,
        quads: &mut Vec<UiQuad>,
        texts: &mut Vec<TextSpec>,
        hits: &mut Vec<HitBtn>,
        acc_idx: u8,
        x: f32,
        mut y: f32,
        w: f32,
        clip_top: f32,
        clip_bot: f32,
        hdr_title: &str,
        hdr_sub: &str,
        rows: &[SettingRow],
    ) -> f32 {
        let visible_rows: Vec<&SettingRow> = rows
            .iter()
            .filter(|r| self.matches_search(r.title, r.desc))
            .collect();
        if visible_rows.is_empty() && !self.search_query.trim().is_empty() {
            return y;
        }

        let collapsed = self.accordion_collapsed[(acc_idx as usize).min(15)];
        let hdr_h = 52.0;
        let row_h = 52.0;
        let body_h = if collapsed {
            0.0
        } else {
            visible_rows.len() as f32 * row_h + 6.0
        };
        let total_h = hdr_h + body_h;

        // Card container
        quads.push(UiQuad::pill(
            x, y, w, total_h, 12.0, pal.bg_card, pal.border, 1.0, 0.25,
        ));
        // Header strip
        quads.push(UiQuad::pill(
            x + 1.0,
            y + 1.0,
            w - 2.0,
            hdr_h - 1.0,
            11.0,
            pal.bg_card_hdr,
            [0.0; 4],
            0.0,
            0.0,
        ));
        texts.push(TextSpec {
            text: hdr_title.into(),
            left: x + 16.0,
            top: y + 9.0,
            max_w: w - 60.0,
            max_h: 20.0,
            clip_top,
            clip_bottom: clip_bot,
            font_size: 13.8,
            line_height: 17.0,
            bold: true,
            centered: false,
            color: pal.gold_ink,
        });
        texts.push(TextSpec {
            text: hdr_sub.into(),
            left: x + 16.0,
            top: y + 29.0,
            max_w: w - 60.0,
            max_h: 16.0,
            clip_top,
            clip_bottom: clip_bot,
            font_size: 11.0,
            line_height: 14.0,
            bold: false,
            centered: false,
            color: pal.muted,
        });
        texts.push(TextSpec {
            text: if collapsed {
                IC_CHEVRON_RIGHT.into()
            } else {
                IC_CHEVRON_DOWN.into()
            },
            left: x + w - 34.0,
            top: y + 18.0,
            max_w: 20.0,
            max_h: 20.0,
            clip_top,
            clip_bottom: clip_bot,
            font_size: 15.0,
            line_height: 18.0,
            bold: false,
            centered: true,
            color: pal.muted,
        });
        hits.push(HitBtn {
            rect: [x, y, w, hdr_h],
            clip_y: [clip_top, clip_bot],
            action: ActionId::ToggleAccordion(acc_idx),
        });

        if !collapsed {
            let mut ry = y + hdr_h;
            for (ri, row) in visible_rows.iter().enumerate() {
                if ri > 0 {
                    quads.push(UiQuad::pill(
                        x + 16.0,
                        ry,
                        w - 32.0,
                        1.0,
                        0.0,
                        pal.border,
                        [0.0; 4],
                        0.0,
                        0.0,
                    ));
                }
                // Right-aligned controls laid out right-to-left FIRST so we know exact remaining text width
                let mut rx = x + w - 16.0;
                for ctrl in row.ctrls.iter().rev() {
                    match ctrl {
                        RowCtrl::Switch(on, act) => {
                            let sw = 42.0;
                            let sh = 22.0;
                            rx -= sw;
                            let sy = ry + (row_h - sh) * 0.5;
                            let fill = if *on { pal.accent } else { pal.switch_off };
                            quads.push(UiQuad::pill(rx, sy, sw, sh, 11.0, fill, [0.0; 4], 0.0, 0.4));
                            let kx = if *on { rx + sw - 19.0 } else { rx + 3.0 };
                            quads.push(UiQuad::pill(
                                kx,
                                sy + 3.0,
                                16.0,
                                16.0,
                                8.0,
                                [1.0, 1.0, 1.0, 0.98],
                                [0.0; 4],
                                0.0,
                                0.7,
                            ));
                            hits.push(HitBtn {
                                rect: [rx - 3.0, sy - 3.0, sw + 6.0, sh + 6.0],
                                clip_y: [clip_top, clip_bot],
                                action: *act,
                            });
                            rx -= 8.0;
                        }
                        RowCtrl::Swatch(rgba, act) => {
                            let sz = 24.0;
                            rx -= sz;
                            let sy = ry + (row_h - sz) * 0.5;
                            quads.push(UiQuad::pill(
                                rx, sy, sz, sz, 6.0, *rgba, pal.border, 1.2, 0.3,
                            ));
                            hits.push(HitBtn {
                                rect: [rx, sy, sz, sz],
                                clip_y: [clip_top, clip_bot],
                                action: *act,
                            });
                            rx -= 8.0;
                        }
                        RowCtrl::Btn(lbl, primary, danger, act) => {
                            let bw = (lbl.len() as f32 * 7.2 + 22.0).max(58.0);
                            let bh = 28.0;
                            rx -= bw;
                            let by = ry + (row_h - bh) * 0.5;
                            let (fill, bdr, col) = if *danger {
                                (pal.danger_soft, pal.danger_bdr, pal.danger_ink)
                            } else if *primary {
                                (pal.accent, [0.0; 4], Color::rgb(255, 255, 255))
                            } else {
                                (pal.bg_input, pal.border, pal.ink)
                            };
                            quads.push(UiQuad::pill(rx, by, bw, bh, 7.0, fill, bdr, 1.0, 0.3));
                            texts.push(TextSpec {
                                text: (*lbl).into(),
                                left: rx,
                                top: by + 6.0,
                                max_w: bw,
                                max_h: 17.0,
                                clip_top,
                                clip_bottom: clip_bot,
                                font_size: 11.5,
                                line_height: 15.0,
                                bold: true,
                                centered: true,
                                color: col,
                            });
                            hits.push(HitBtn {
                                rect: [rx, by, bw, bh],
                                clip_y: [clip_top, clip_bot],
                                action: *act,
                            });
                            rx -= 8.0;
                        }
                        RowCtrl::DynBtn(lbl, active, act) => {
                            let bw = (lbl.len() as f32 * 7.2 + 22.0).max(64.0);
                            let bh = 28.0;
                            rx -= bw;
                            let by = ry + (row_h - bh) * 0.5;
                            let (fill, bdr, col) = if *active {
                                (pal.accent_soft, pal.accent, pal.accent_ink)
                            } else {
                                (pal.bg_input, pal.border, pal.ink)
                            };
                            quads.push(UiQuad::pill(rx, by, bw, bh, 7.0, fill, bdr, 1.0, 0.3));
                            texts.push(TextSpec {
                                text: lbl.clone(),
                                left: rx,
                                top: by + 6.0,
                                max_w: bw,
                                max_h: 17.0,
                                clip_top,
                                clip_bottom: clip_bot,
                                font_size: 11.5,
                                line_height: 15.0,
                                bold: true,
                                centered: true,
                                color: col,
                            });
                            hits.push(HitBtn {
                                rect: [rx, by, bw, bh],
                                clip_y: [clip_top, clip_bot],
                                action: *act,
                            });
                            rx -= 8.0;
                        }
                        RowCtrl::Badge(lbl, gold) => {
                            let bw = (lbl.len() as f32 * 6.8 + 16.0).max(52.0);
                            let bh = 22.0;
                            rx -= bw;
                            let by = ry + (row_h - bh) * 0.5;
                            let (fill, col) = if *gold {
                                (pal.gold_soft, pal.gold_ink)
                            } else {
                                (pal.accent_soft, pal.accent_ink)
                            };
                            quads.push(UiQuad::pill(rx, by, bw, bh, 11.0, fill, [0.0; 4], 0.0, 0.0));
                            texts.push(TextSpec {
                                text: (*lbl).into(),
                                left: rx,
                                top: by + 4.0,
                                max_w: bw,
                                max_h: 15.0,
                                clip_top,
                                clip_bottom: clip_bot,
                                font_size: 10.5,
                                line_height: 13.0,
                                bold: true,
                                centered: true,
                                color: col,
                            });
                            rx -= 8.0;
                        }
                    }
                }

                let text_max_w = (rx - (x + 16.0) - 10.0).max(120.0);
                let has_desc = !row.desc.is_empty();
                texts.push(TextSpec {
                    text: row.title.into(),
                    left: x + 16.0,
                    top: if has_desc { ry + 9.0 } else { ry + 16.0 },
                    max_w: text_max_w,
                    max_h: 19.0,
                    clip_top,
                    clip_bottom: clip_bot,
                    font_size: 13.0,
                    line_height: 16.5,
                    bold: true,
                    centered: false,
                    color: pal.ink,
                });
                if has_desc {
                    texts.push(TextSpec {
                        text: row.desc.into(),
                        left: x + 16.0,
                        top: ry + 28.5,
                        max_w: text_max_w,
                        max_h: 16.0,
                        clip_top,
                        clip_bottom: clip_bot,
                        font_size: 11.0,
                        line_height: 14.0,
                        bold: false,
                        centered: false,
                        color: pal.muted,
                    });
                }
                ry += row_h;
            }
        }

        y += total_h + 14.0;
        y
    }

    fn build_scene(&mut self, width: u32, height: u32) -> (Vec<UiQuad>, Vec<TextSpec>) {
        let w = width as f32;
        let h = height as f32;
        let pal = ThemePalette::new(self.light_theme);

        // We build scrollable content quads FIRST so sticky TopBar / Sidebar / Footer overlay cleanly!
        let mut content_quads = Vec::with_capacity(128);
        let mut chrome_quads = Vec::with_capacity(64);
        let mut content_texts = Vec::with_capacity(128);
        let mut chrome_texts = Vec::with_capacity(64);
        let mut hits = Vec::with_capacity(96);

        let clip_top = TOPBAR_H;
        let clip_bot = (h - FOOTER_H).max(TOPBAR_H + 40.0);
        let content_x = SIDEBAR_W + 24.0;
        let content_w = (w - content_x - 28.0).max(320.0);
        let mut cy = TOPBAR_H + 18.0 - self.scroll_y;

        // =========================================================================
        // A. MAIN SCROLLABLE PAGE CONTENT (Matches BLJ_Tools_CTM_Reference.html 1:1)
        // =========================================================================

        // Page Header Bar (Title + Subtitle + Master Switch for surface pages)
        if self.page != PageId::Home {
            content_texts.push(TextSpec {
                text: self.page.label().into(),
                left: content_x,
                top: cy,
                max_w: content_w - 180.0,
                max_h: 26.0,
                clip_top,
                clip_bottom: clip_bot,
                font_size: 19.5,
                line_height: 24.0,
                bold: true,
                centered: false,
                color: pal.ink,
            });
            content_texts.push(TextSpec {
                text: self.page.subtitle().into(),
                left: content_x,
                top: cy + 25.0,
                max_w: content_w - 180.0,
                max_h: 18.0,
                clip_top,
                clip_bottom: clip_bot,
                font_size: 11.8,
                line_height: 15.0,
                bold: false,
                centered: false,
                color: pal.muted,
            });

            if let Some(surf) = self.page.surface() {
                let on = self.surf_on[surf as usize];
                let bx = content_x + content_w - 144.0;
                content_quads.push(UiQuad::pill(
                    bx,
                    cy + 10.0,
                    88.0,
                    22.0,
                    11.0,
                    pal.gold_soft,
                    [0.0; 4],
                    0.0,
                    0.0,
                ));
                content_texts.push(TextSpec {
                    text: "Master Switch".into(),
                    left: bx,
                    top: cy + 13.5,
                    max_w: 88.0,
                    max_h: 15.0,
                    clip_top,
                    clip_bottom: clip_bot,
                    font_size: 10.5,
                    line_height: 13.0,
                    bold: true,
                    centered: true,
                    color: pal.gold_ink,
                });
                let sx = content_x + content_w - 46.0;
                let sy = cy + 10.0;
                content_quads.push(UiQuad::pill(
                    sx,
                    sy,
                    42.0,
                    22.0,
                    11.0,
                    if on { pal.accent } else { pal.switch_off },
                    [0.0; 4],
                    0.0,
                    0.4,
                ));
                content_quads.push(UiQuad::pill(
                    if on { sx + 23.0 } else { sx + 3.0 },
                    sy + 3.0,
                    16.0,
                    16.0,
                    8.0,
                    [1.0; 4],
                    [0.0; 4],
                    0.0,
                    0.7,
                ));
                hits.push(HitBtn {
                    rect: [sx - 4.0, sy - 4.0, 50.0, 30.0],
                    clip_y: [clip_top, clip_bot],
                    action: ActionId::ToggleSurfaceOn(surf),
                });
            }
            cy += 58.0;
        }

        match self.page {
            PageId::Home => {
                // 2-Column Hero Grid (1.5fr / 1fr — matches HTML `.home-grid` 1:1!)
                let gap = 14.0;
                let w_left = (content_w - gap) * 0.58;
                let w_right = content_w - gap - w_left;
                let hero_h = 166.0;

                // Left Hero Card: RUST EDITION
                content_quads.push(UiQuad::pill(
                    content_x,
                    cy,
                    w_left,
                    hero_h,
                    14.0,
                    pal.accent_soft,
                    pal.accent,
                    1.0,
                    0.35,
                ));
                content_quads.push(UiQuad::pill(
                    content_x + 16.0,
                    cy + 14.0,
                    92.0,
                    20.0,
                    10.0,
                    pal.bg_card,
                    [0.0; 4],
                    0.0,
                    0.0,
                ));
                content_texts.push(TextSpec {
                    text: "RUST EDITION".into(),
                    left: content_x + 16.0,
                    top: cy + 17.0,
                    max_w: 92.0,
                    max_h: 15.0,
                    clip_top,
                    clip_bottom: clip_bot,
                    font_size: 10.2,
                    line_height: 13.0,
                    bold: true,
                    centered: true,
                    color: pal.accent_ink,
                });
                content_texts.push(TextSpec {
                    text: "BLJ Tools · All Features Unlocked".into(),
                    left: content_x + 16.0,
                    top: cy + 42.0,
                    max_w: w_left - 32.0,
                    max_h: 24.0,
                    clip_top,
                    clip_bottom: clip_bot,
                    font_size: 17.0,
                    line_height: 21.0,
                    bold: true,
                    centered: false,
                    color: pal.ink,
                });
                content_texts.push(TextSpec {
                    text: "100% English native Rust suite — multi-surface Win11 transparency, taskbar sensor strip, live video wallpaper, desktop widgets & Auto-Idle Zen Mode with zero login walls.".into(),
                    left: content_x + 16.0,
                    top: cy + 68.0,
                    max_w: w_left - 32.0,
                    max_h: 54.0,
                    clip_top,
                    clip_bottom: clip_bot,
                    font_size: 11.8,
                    line_height: 16.0,
                    bold: false,
                    centered: false,
                    color: pal.muted,
                });
                for (bi, badge) in ["~8 MB Binary", "Native Rust", "Win10 / Win11"].iter().enumerate() {
                    let bx = content_x + 16.0 + bi as f32 * 100.0;
                    content_quads.push(UiQuad::pill(
                        bx,
                        cy + 130.0,
                        92.0,
                        22.0,
                        11.0,
                        pal.bg_card,
                        pal.border,
                        1.0,
                        0.0,
                    ));
                    content_texts.push(TextSpec {
                        text: (*badge).into(),
                        left: bx,
                        top: cy + 134.0,
                        max_w: 92.0,
                        max_h: 15.0,
                        clip_top,
                        clip_bottom: clip_bot,
                        font_size: 10.5,
                        line_height: 13.0,
                        bold: true,
                        centered: true,
                        color: pal.accent_ink,
                    });
                }

                // Right Hero Card: ALL MODULES Checklist
                let rx0 = content_x + w_left + gap;
                content_quads.push(UiQuad::pill(
                    rx0, cy, w_right, hero_h, 14.0, pal.bg_card, pal.border, 1.0, 0.25,
                ));
                content_quads.push(UiQuad::pill(
                    rx0 + 16.0,
                    cy + 14.0,
                    88.0,
                    20.0,
                    10.0,
                    pal.gold_soft,
                    [0.0; 4],
                    0.0,
                    0.0,
                ));
                content_texts.push(TextSpec {
                    text: "ALL MODULES".into(),
                    left: rx0 + 16.0,
                    top: cy + 17.0,
                    max_w: 88.0,
                    max_h: 15.0,
                    clip_top,
                    clip_bottom: clip_bot,
                    font_size: 10.2,
                    line_height: 13.0,
                    bold: true,
                    centered: true,
                    color: pal.gold_ink,
                });
                content_texts.push(TextSpec {
                    text: "Deep Shell Customization".into(),
                    left: rx0 + 16.0,
                    top: cy + 40.0,
                    max_w: w_right - 32.0,
                    max_h: 20.0,
                    clip_top,
                    clip_bottom: clip_bot,
                    font_size: 14.5,
                    line_height: 18.0,
                    bold: true,
                    centered: false,
                    color: pal.ink,
                });
                let checks = [
                    "Taskbar transparency & dynamic rules",
                    "Start, Search, Control & Notify glass",
                    "Settings App, IME & Explorer glass",
                    "Inline Taskbar Hardware Sensor Strip",
                    "Live Wallpaper, Widgets & Zen Mode",
                ];
                for (ci, line) in checks.iter().enumerate() {
                    let row_top = cy + 64.0 + ci as f32 * 18.5;
                    content_texts.push(TextSpec {
                        text: IC_CHECK.into(),
                        left: rx0 + 16.0,
                        top: row_top + 1.0,
                        max_w: 16.0,
                        max_h: 16.0,
                        clip_top,
                        clip_bottom: clip_bot,
                        font_size: 12.5,
                        line_height: 15.0,
                        bold: false,
                        centered: false,
                        color: pal.accent_ink,
                    });
                    content_texts.push(TextSpec {
                        text: (*line).into(),
                        left: rx0 + 34.0,
                        top: row_top,
                        max_w: w_right - 46.0,
                        max_h: 17.0,
                        clip_top,
                        clip_bottom: clip_bot,
                        font_size: 11.5,
                        line_height: 15.0,
                        bold: false,
                        centered: false,
                        color: pal.muted,
                    });
                }
                cy += hero_h + 16.0;

                // Home Quick Toggles Card (matches CTM Home bottom rows 1:1!)
                let dark_on = self.tweak_states[4];
                let rows = vec![
                    SettingRow {
                        title: "Double-Click Desktop to Hide Icons",
                        desc: "Double-click empty desktop space to cleanly hide/show all desktop icons",
                        ctrls: vec![
                            RowCtrl::Btn("Hide / Show Now", false, false, ActionId::ToggleDesktopIcons),
                            RowCtrl::Badge("Fade / Instant", false),
                            RowCtrl::Switch(
                                self.desktop_dbl_click.is_running(),
                                ActionId::ToggleDoubleClickDesktop,
                            ),
                        ],
                    },
                    SettingRow {
                        title: "System Dark Mode",
                        desc: "Toggle Windows Apps & System chrome between Dark and Light mode",
                        ctrls: vec![RowCtrl::Switch(
                            dark_on,
                            ActionId::ToggleTweak(TweakId::DarkMode),
                        )],
                    },
                    SettingRow {
                        title: "BLJ Glass Shell (Floating Bar, Spotify Pill, Start & Quick Settings)",
                        desc: "Full Win11 taskbar replacement with floating glass islands, Spotify playlists, Win+V clipboard & Alt+Tab",
                        ctrls: if self.glass_shell_running {
                            vec![
                                RowCtrl::Badge("Active", true),
                                RowCtrl::Btn("Shell Settings", false, false, ActionId::OpenGlassShellSettings),
                                RowCtrl::Btn("Stop & Restore", false, true, ActionId::StopGlassShell),
                            ]
                        } else {
                            vec![
                                RowCtrl::Btn("Replace Taskbar", true, false, ActionId::LaunchGlassShell(false)),
                            ]
                        },
                    },
                    SettingRow {
                        title: "Taskbar Inline Hardware Monitor Strip",
                        desc: "Pin live color-coded CPU · RAM · GPU · Temp · Up · Down stats next to System Tray",
                        ctrls: vec![RowCtrl::Switch(
                            self.taskbar_hud.is_running(),
                            ActionId::ToggleTaskbarHud,
                        )],
                    },
                ];
                cy = self.draw_accordion(
                    &pal,
                    &mut content_quads,
                    &mut content_texts,
                    &mut hits,
                    0,
                    content_x,
                    cy,
                    content_w,
                    clip_top,
                    clip_bot,
                    "Quick Desktop & System Toggles",
                    "Double-Click Clean Desktop · System Dark Mode · Inline Taskbar Sensor Strip",
                    &rows,
                );
            }

            PageId::Taskbar => {
                let tb_master = self.surf_on[ShellSurface::Taskbar as usize];

                // Integrated BLJ Glass Shell bar switcher card + Start with Windows quick toggle
                let auto_on = is_startup_enabled();
                let glass_shell_rows = vec![
                    SettingRow {
                        title: "BLJ Glass Shell",
                        desc: "Floating glass bar, Spotify playlists pill, Start & Quick Settings (live sync)",
                        ctrls: if self.glass_shell_running {
                            vec![
                                RowCtrl::Badge("Running", true),
                                RowCtrl::Btn("Shell Settings", false, false, ActionId::OpenGlassShellSettings),
                                RowCtrl::Btn("Stop & Restore", false, true, ActionId::StopGlassShell),
                            ]
                        } else {
                            vec![
                                RowCtrl::Btn("Replace Taskbar", true, false, ActionId::LaunchGlassShell(false)),
                            ]
                        },
                    },
                    SettingRow {
                        title: "Start with Windows",
                        desc: "Launch BLJ Tools silently to System Tray at login & auto-apply saved settings",
                        ctrls: vec![RowCtrl::Switch(auto_on, ActionId::ToggleAutostart)],
                    },
                ];
                cy = self.draw_accordion(
                    &pal,
                    &mut content_quads,
                    &mut content_texts,
                    &mut hits,
                    14,
                    content_x,
                    cy,
                    content_w,
                    clip_top,
                    clip_bot,
                    "BLJ Glass Shell Mode",
                    "Replace the Windows 11 taskbar with BLJ floating glass islands or run alongside",
                    &glass_shell_rows,
                );

                // Native BLJ Glass Shell Taskbar & Icon Controls
                let sc = &self.shell_cfg;
                let bar_rows = vec![
                    SettingRow {
                        title: "Taskbar Icon Size",
                        desc: "Adjust app icon size in the floating taskbar (16 px – 32 px)",
                        ctrls: vec![
                            RowCtrl::Btn("-", false, false, ActionId::ShellSet(ShellSetting::IconSizeDec)),
                            RowCtrl::DynBtn(format!("{} px", sc.icon_size), true, ActionId::ShellSet(ShellSetting::IconSizeInc)),
                            RowCtrl::Btn("+", false, false, ActionId::ShellSet(ShellSetting::IconSizeInc)),
                        ],
                    },
                    SettingRow {
                        title: "Bar Position & Auto-Hide",
                        desc: "Dock bar on Bottom or Top edge and control smart auto-hide",
                        ctrls: vec![
                            RowCtrl::DynBtn(format!("Edge: {}", sc.edge), false, ActionId::ShellSet(ShellSetting::CycleEdge)),
                            RowCtrl::DynBtn(format!("Hide: {}", if sc.hide == "covered" { "smart" } else { &sc.hide }), sc.hide != "never", ActionId::ShellSet(ShellSetting::CycleHide)),
                        ],
                    },
                    SettingRow {
                        title: "Reserve Screen Space",
                        desc: "Keep maximized windows from sliding behind the bar when never hiding",
                        ctrls: vec![RowCtrl::Switch(sc.reserve_space, ActionId::ShellSet(ShellSetting::ToggleReserveSpace))],
                    },
                    SettingRow {
                        title: "Hover Icon Magnify",
                        desc: "Smoothly enlarge taskbar app icons as your cursor glides over them",
                        ctrls: vec![RowCtrl::Switch(sc.magnify, ActionId::ShellSet(ShellSetting::ToggleMagnify))],
                    },
                    SettingRow {
                        title: "Show App Labels & Middle-Click Close",
                        desc: "Display app names beside icons and middle-click to close windows",
                        ctrls: vec![
                            RowCtrl::DynBtn(if sc.middle_click_closes { "Mid-Click: Close" } else { "Mid-Click: Off" }.into(), sc.middle_click_closes, ActionId::ShellSet(ShellSetting::ToggleMiddleClickCloses)),
                            RowCtrl::Switch(sc.labels, ActionId::ShellSet(ShellSetting::ToggleLabels)),
                        ],
                    },
                    SettingRow {
                        title: "All Monitors, Clock & Multi-Monitor Apps",
                        desc: "Show bar on every display, pick 12h/24h clock, and choose where apps appear",
                        ctrls: vec![
                            RowCtrl::DynBtn(format!("Clock: {}", sc.clock), false, ActionId::ShellSet(ShellSetting::CycleClock)),
                            RowCtrl::DynBtn(format!("Apps: {}", sc.apps_on), false, ActionId::ShellSet(ShellSetting::CycleAppsOn)),
                            RowCtrl::DynBtn(if sc.floating_panels { "Panels: Float" } else { "Panels: Inline" }.into(), sc.floating_panels, ActionId::ShellSet(ShellSetting::ToggleFloatingPanels)),
                            RowCtrl::Switch(sc.all_screens, ActionId::ShellSet(ShellSetting::ToggleAllScreens)),
                        ],
                    },
                ];
                cy = self.draw_accordion(
                    &pal,
                    &mut content_quads,
                    &mut content_texts,
                    &mut hits,
                    11,
                    content_x,
                    cy,
                    content_w,
                    clip_top,
                    clip_bot,
                    "BLJ Glass Shell — Bar & Icon Size",
                    "Live-synced with BLJ Glass Shell (icon size, edge, auto-hide, magnify & labels)",
                    &bar_rows,
                );

                let look_rows = vec![
                    SettingRow {
                        title: "UI Scale & Theme",
                        desc: "Adjust overall shell scale (Small/Normal/Large) and Dark/Light/Auto theme",
                        ctrls: vec![
                            RowCtrl::DynBtn(format!("Scale: {}", sc.size), false, ActionId::ShellSet(ShellSetting::CycleUiScale)),
                            RowCtrl::DynBtn(format!("Theme: {}", sc.theme), false, ActionId::ShellSet(ShellSetting::CycleTheme)),
                        ],
                    },
                    SettingRow {
                        title: "Glass Backdrop & Tint Strength",
                        desc: "Choose Live real-time blur or lighter Wallpaper glass, and tune tint opacity",
                        ctrls: vec![
                            RowCtrl::DynBtn(format!("Glass: {}", sc.glass), sc.glass == "live", ActionId::ShellSet(ShellSetting::CycleGlass)),
                            RowCtrl::Btn("-", false, false, ActionId::ShellSet(ShellSetting::TintDec)),
                            RowCtrl::DynBtn(format!("{:.0}%", sc.tint * 100.0), false, ActionId::ShellSet(ShellSetting::TintInc)),
                            RowCtrl::Btn("+", false, false, ActionId::ShellSet(ShellSetting::TintInc)),
                        ],
                    },
                    SettingRow {
                        title: "Animation Character & Speed",
                        desc: "Tune spring physics feel (Springy / Gentle / Crisp) and speed",
                        ctrls: vec![
                            RowCtrl::DynBtn(format!("Feel: {}", sc.style), false, ActionId::ShellSet(ShellSetting::CycleMotionStyle)),
                            RowCtrl::DynBtn(format!("Speed: {}", sc.speed), false, ActionId::ShellSet(ShellSetting::CycleMotionSpeed)),
                        ],
                    },
                    SettingRow {
                        title: "Genie / Lamp Window Animation",
                        desc: "Smoothly animate windows from/to their taskbar pill on minimize & restore",
                        ctrls: vec![RowCtrl::Switch(sc.genie_animation, ActionId::ShellSet(ShellSetting::ToggleGenieAnimation))],
                    },
                    SettingRow {
                        title: "Album Cover Accent & Marquee",
                        desc: "Tint glass from Spotify album art and scroll long song titles",
                        ctrls: vec![
                            RowCtrl::DynBtn(if sc.marquee { "Marquee: On" } else { "Marquee: Off" }.into(), sc.marquee, ActionId::ShellSet(ShellSetting::ToggleMarquee)),
                            RowCtrl::Switch(sc.album_colour, ActionId::ShellSet(ShellSetting::ToggleAlbumColour)),
                        ],
                    },
                    SettingRow {
                        title: "Taskbar Islands (Telemetry, Network, Tray & AI Limits)",
                        desc: "Toggle inline Disk·RAM·CPU strip, Disk display mode, Network, Tray & AI Limits",
                        ctrls: vec![
                            RowCtrl::DynBtn(if sc.show_hw_strip { "HW: On" } else { "HW: Off" }.into(), sc.show_hw_strip, ActionId::ShellSet(ShellSetting::ToggleHwStrip)),
                            RowCtrl::DynBtn(format!("Disk: {}", sc.disk), false, ActionId::ShellSet(ShellSetting::CycleDiskMode)),
                            RowCtrl::DynBtn(if sc.show_net { "Net: On" } else { "Net: Off" }.into(), sc.show_net, ActionId::ShellSet(ShellSetting::ToggleNetIsland)),
                            RowCtrl::DynBtn(if sc.show_tray { "Tray: On" } else { "Tray: Off" }.into(), sc.show_tray, ActionId::ShellSet(ShellSetting::ToggleTrayIsland)),
                            RowCtrl::DynBtn(if sc.show_ai_limits { "AI: On" } else { "AI: Off" }.into(), sc.show_ai_limits, ActionId::ShellSet(ShellSetting::ToggleAiLimits)),
                        ],
                    },
                    SettingRow {
                        title: "Home Pill Modules & Weather Units",
                        desc: "Choose which cards appear in the expanded Pill and temperature units",
                        ctrls: vec![
                            RowCtrl::DynBtn(if sc.home_media { "Music: On" } else { "Music: Off" }.into(), sc.home_media, ActionId::ShellSet(ShellSetting::ToggleHomeMedia)),
                            RowCtrl::DynBtn(if sc.home_stash { "Stash: On" } else { "Stash: Off" }.into(), sc.home_stash, ActionId::ShellSet(ShellSetting::ToggleHomeStash)),
                            RowCtrl::DynBtn(if sc.home_todo { "To-Do: On" } else { "To-Do: Off" }.into(), sc.home_todo, ActionId::ShellSet(ShellSetting::ToggleHomeTodo)),
                            RowCtrl::DynBtn(if sc.home_notes { "Alerts: On" } else { "Alerts: Off" }.into(), sc.home_notes, ActionId::ShellSet(ShellSetting::ToggleHomeNotes)),
                            RowCtrl::DynBtn(if sc.weather_units == "celsius" { "°C" } else { "°F" }.into(), false, ActionId::ShellSet(ShellSetting::CycleWeatherUnits)),
                        ],
                    },
                ];
                cy = self.draw_accordion(
                    &pal,
                    &mut content_quads,
                    &mut content_texts,
                    &mut hits,
                    12,
                    content_x,
                    cy,
                    content_w,
                    clip_top,
                    clip_bot,
                    "BLJ Glass Shell — Appearance, Motion & Islands",
                    "Glass blur, tint strength, spring animations & taskbar telemetry islands",
                    &look_rows,
                );

                if !self.glass_shell_running {
                // Conflict detection banner if TranslucentTB.exe is also running in tray
                if self.translucent_tb_running {
                    let warn_rows = vec![SettingRow {
                        title: "TranslucentTB Detected Running in Background",
                        desc: "Two XAML hooks cannot style explorer.exe at once — close TranslucentTB so BLJ Tools Clear & Scenarios work!",
                        ctrls: vec![RowCtrl::Btn(
                            "Close TranslucentTB & Take Over",
                            true,
                            false,
                            ActionId::StopTranslucentTb,
                        )],
                    }];
                    cy = self.draw_accordion(
                        &pal,
                        &mut content_quads,
                        &mut content_texts,
                        &mut hits,
                        15,
                        content_x,
                        cy,
                        content_w,
                        clip_top,
                        clip_bot,
                        "Conflict Detected — Action Recommended",
                        "TranslucentTB.exe is currently overriding explorer.exe's XAML BackgroundFill",
                        &warn_rows,
                    );
                }

                // 1. All 8 Dynamic Taskbar Scenarios (Context-Aware + Fullscreen!)
                let mut scen_rows = Vec::with_capacity(8);
                for sc in TaskbarScenario::ALL {
                    let si = sc as usize;
                    let r = self.tb_scenarios[si];
                    let st = u8_to_style(r.style);
                    let (_, rgba) = tint_preview(r.tint_aabbggrr);
                    let row_on = if si == 0 {
                        tb_master
                    } else {
                        tb_master && r.enabled
                    };
                    let mut ctrls = Vec::with_capacity(5);
                    if tb_master && self.active_scenario == sc {
                        ctrls.push(RowCtrl::Badge("Active Now", true));
                    }
                    ctrls.push(RowCtrl::DynBtn(
                        format!("Mode: {}", style_short(st)),
                        row_on,
                        ActionId::CycleScenarioStyle(si as u8),
                    ));
                    ctrls.push(RowCtrl::DynBtn(
                        if r.show_border {
                            "Line: On".into()
                        } else {
                            "Line: Off".into()
                        },
                        r.show_border,
                        ActionId::ToggleScenarioBorder(si as u8),
                    ));
                    // Only show tint swatch when mode actually uses color (Acrylic / Blur / Opaque)
                    if matches!(
                        st,
                        NativeTaskbarStyle::Acrylic
                            | NativeTaskbarStyle::Blur
                            | NativeTaskbarStyle::Opaque
                    ) {
                        ctrls.push(RowCtrl::Swatch(rgba, ActionId::CycleScenarioTint(si as u8)));
                    }
                    ctrls.push(RowCtrl::Switch(
                        row_on,
                        ActionId::ToggleScenarioEnabled(si as u8),
                    ));
                    scen_rows.push(SettingRow {
                        title: sc.title(),
                        desc: sc.subtitle(),
                        ctrls,
                    });
                }
                let active_hdr = format!(
                    "Active State: {}  ·  True Win11 XAML Clear · Auto-Hide 0px Edge Safe",
                    if tb_master {
                        self.active_scenario.short_name()
                    } else {
                        "Windows Default (Master Switch OFF)"
                    }
                );
                cy = self.draw_accordion(
                    &pal,
                    &mut content_quads,
                    &mut content_texts,
                    &mut hits,
                    0,
                    content_x,
                    cy,
                    content_w,
                    clip_top,
                    clip_bot,
                    "Dynamic Taskbar Scenarios (Per-State Appearance & Top Line)",
                    &active_hdr,
                    &scen_rows,
                );

                // 2. Multitasking Virtual Desktops Bar & Rounded System Tray Overflow
                let (_, ov_rgba) = tint_preview(self.tray_overflow_tint);
                let mut ov_ctrls = vec![RowCtrl::DynBtn(
                    format!("Mode: {}", style_short(self.tray_overflow_style)),
                    self.tray_overflow_glass,
                    ActionId::CycleTrayOverflowStyle,
                )];
                if self.tray_overflow_style != NativeTaskbarStyle::Clear {
                    ov_ctrls.push(RowCtrl::Swatch(ov_rgba, ActionId::CycleTrayOverflowTint));
                }
                ov_ctrls.push(RowCtrl::Switch(
                    self.tray_overflow_glass,
                    ActionId::ToggleTrayOverflowGlass,
                ));

                let extra_rows = vec![
                    SettingRow {
                        title: "3-Finger Swipe Up (Task View) Virtual Desktops Bar",
                        desc: "Make the bottom Virtual Desktops strip in Win+Tab / 3-finger swipe up match Clear / Glass",
                        ctrls: vec![
                            RowCtrl::Badge("Win+Tab XAML", false),
                            RowCtrl::Switch(
                                self.taskview_bar_glass,
                                ActionId::ToggleTaskViewBarGlass,
                            ),
                        ],
                    },
                    SettingRow {
                        title: "System Tray Overflow (^) Rounded Flyout Glass",
                        desc: "Styles inner rounded XAML Border (zero outer sharp rectangular border frame!)",
                        ctrls: ov_ctrls,
                    },
                    SettingRow {
                        title: "Hide Search Box on Taskbar",
                        desc: "Hide the Windows 11 Search pill on the taskbar for a cleaner bar",
                        ctrls: vec![RowCtrl::Switch(
                            self.tweak_states[10],
                            ActionId::ToggleTweak(TweakId::HideTaskbarSearch),
                        )],
                    },
                ];
                cy = self.draw_accordion(
                    &pal,
                    &mut content_quads,
                    &mut content_texts,
                    &mut hits,
                    1,
                    content_x,
                    cy,
                    content_w,
                    clip_top,
                    clip_bot,
                    "Multitasking Desktops Bar & System Tray Flyout",
                    "3-Finger Swipe Up Virtual Desktops Bar · Rounded Tray Overflow · Search Pill",
                    &extra_rows,
                );

                // 3. Icon Area & Native Hover Float-Up Animation
                let icon_rows = vec![
                    SettingRow {
                        title: "Taskbar Icon Hover Float-Up Animation",
                        desc: "Smoothly lift native Windows 11 taskbar icons upward on mouse hover (60fps spring)",
                        ctrls: vec![
                            RowCtrl::DynBtn(
                                format!(
                                    "Style: {}",
                                    HoverAnimConfig::mode_label(self.hover_anim.mode)
                                ),
                                self.hover_anim.enabled,
                                ActionId::CycleHoverAnimMode,
                            ),
                            RowCtrl::Switch(self.hover_anim.enabled, ActionId::ToggleHoverAnim),
                        ],
                    },
                    SettingRow {
                        title: "Hover Float Height, Scale & Spring Speed",
                        desc: "Click pills to tune lift height (px), magnification (%), and spring responsiveness",
                        ctrls: vec![
                            RowCtrl::DynBtn(
                                format!("Lift: {}px", self.hover_anim.lift_px),
                                self.hover_anim.enabled,
                                ActionId::CycleHoverLiftPx,
                            ),
                            RowCtrl::DynBtn(
                                format!("Scale: {}%", self.hover_anim.scale_pct),
                                self.hover_anim.enabled && self.hover_anim.mode != 0,
                                ActionId::CycleHoverScalePct,
                            ),
                            RowCtrl::DynBtn(
                                format!("Speed: {}%", self.hover_anim.speed_pct),
                                false,
                                ActionId::CycleHoverSpeedPct,
                            ),
                        ],
                    },
                    SettingRow {
                        title: "Taskbar Icon Alignment (Center / Left)",
                        desc: "Switch Windows 11 Start & taskbar icons between Center and Classic Left",
                        ctrls: vec![
                            RowCtrl::DynBtn(
                                if self.taskbar_left {
                                    "Left (Classic)".into()
                                } else {
                                    "Center (Win11)".into()
                                },
                                true,
                                ActionId::ToggleAlign,
                            ),
                            RowCtrl::Switch(self.taskbar_left, ActionId::ToggleAlign),
                        ],
                    },
                    SettingRow {
                        title: "Hide Taskbar Widgets Button",
                        desc: "Remove the News & Weather Widgets icon from the taskbar",
                        ctrls: vec![RowCtrl::Switch(
                            self.tweak_states[6],
                            ActionId::ToggleTweak(TweakId::HideTaskbarWidgets),
                        )],
                    },
                ];
                cy = self.draw_accordion(
                    &pal,
                    &mut content_quads,
                    &mut content_texts,
                    &mut hits,
                    2,
                    content_x,
                    cy,
                    content_w,
                    clip_top,
                    clip_bot,
                    "Icon Area & Hover Float Animation",
                    "60fps Icon Hover Float-Up · Magnify / Dock Wave · Left / Center Alignment",
                    &icon_rows,
                );

                let tray_rows = vec![
                    SettingRow {
                        title: "Show Seconds in System Tray Clock",
                        desc: "Display live HH:MM:SS seconds in the native Windows 11 taskbar clock",
                        ctrls: vec![RowCtrl::Switch(
                            self.tweak_states[9],
                            ActionId::ToggleTweak(TweakId::ShowClockSeconds),
                        )],
                    },
                    SettingRow {
                        title: "Inline Taskbar Hardware Sensor Strip",
                        desc: "Pin CPU · RAM · GPU · Temp · Net speed directly left of System Tray",
                        ctrls: vec![
                            RowCtrl::Btn("Move Left", false, false, ActionId::HudNudgeLeft),
                            RowCtrl::Btn("Move Right", false, false, ActionId::HudNudgeRight),
                            RowCtrl::Switch(
                                self.taskbar_hud.is_running(),
                                ActionId::ToggleTaskbarHud,
                            ),
                        ],
                    },
                    SettingRow {
                        title: "Safety Reset Taskbar",
                        desc: "Restore Windows taskbar & all shell surfaces to stock defaults",
                        ctrls: vec![RowCtrl::Btn(
                            "Restore Default Taskbar",
                            false,
                            true,
                            ActionId::RestoreTaskbar,
                        )],
                    },
                ];
                cy = self.draw_accordion(
                    &pal,
                    &mut content_quads,
                    &mut content_texts,
                    &mut hits,
                    3,
                    content_x,
                    cy,
                    content_w,
                    clip_top,
                    clip_bot,
                    "System Tray & Safety Settings",
                    "Clock Seconds · Inline Sensor Strip · Emergency Reset",
                    &tray_rows,
                );
                }

                // Always show Multitasking Desktops Bar & 3-Finger Switcher Glass (works with both BLJ Glass Shell & Win11 Taskbar!)
                let tv_idx = TaskbarScenario::TaskViewOpened as usize;
                let tv_scen = self.tb_scenarios[tv_idx];
                let tv_style_enum = u8_to_style(tv_scen.style);
                let (_, tv_rgba) = tint_preview(tv_scen.tint_aabbggrr);
                let mut tv_ctrls = vec![RowCtrl::DynBtn(
                    format!("Mode: {}", style_short(tv_style_enum)),
                    self.taskview_bar_glass,
                    ActionId::CycleScenarioStyle(tv_idx as u8),
                )];
                if tv_style_enum != NativeTaskbarStyle::Clear {
                    tv_ctrls.push(RowCtrl::Swatch(tv_rgba, ActionId::CycleScenarioTint(tv_idx as u8)));
                }
                tv_ctrls.push(RowCtrl::Switch(
                    self.taskview_bar_glass,
                    ActionId::ToggleTaskViewBarGlass,
                ));
                let multitasking_rows = vec![SettingRow {
                    title: "Multitasking Desktops Bar & 3-Finger Switcher",
                    desc: "Make the Win+Tab Virtual Desktops strip and 3-finger swipe switcher Clear or match your Glass theme",
                    ctrls: tv_ctrls,
                }];
                cy = self.draw_accordion(
                    &pal,
                    &mut content_quads,
                    &mut content_texts,
                    &mut hits,
                    14,
                    content_x,
                    cy,
                    content_w,
                    clip_top,
                    clip_bot,
                    "Multitasking & 3-Finger Switcher Glass",
                    "Task View Desktops Strip · 3-Finger Swipe Left/Right Switcher",
                    &multitasking_rows,
                );
            }

            PageId::DesktopWidgets => {
                let rows = vec![
                    SettingRow {
                        title: "Clock Widget (Native Desktop Overlay)",
                        desc: "Click-through floating digital / neon / stats clock with 0% GPU overhead",
                        ctrls: vec![
                            RowCtrl::DynBtn(
                                format!("Style: {}", self.clock_widget.style().label()),
                                false,
                                ActionId::CycleClockStyle,
                            ),
                            RowCtrl::Badge("Desktop Layer", false),
                            RowCtrl::Switch(
                                self.clock_widget.is_running(),
                                ActionId::ToggleClockWidget,
                            ),
                        ],
                    },
                    SettingRow {
                        title: "System Overview HUD Widget (Native)",
                        desc: "Floating 5-row CPU, RAM, GPU, Network, Disk & Battery card on desktop",
                        ctrls: vec![
                            RowCtrl::Badge("Desktop Layer", false),
                            RowCtrl::Switch(
                                self.stats_widget.is_running(),
                                ActionId::ToggleStatsWidget,
                            ),
                        ],
                    },
                    SettingRow {
                        title: "Floating Dock Bar (Optional)",
                        desc: "Launch macOS-style optical Liquid Glass app dock & Alt+Space launcher",
                        ctrls: vec![RowCtrl::Btn(
                            "Launch Dock",
                            true,
                            false,
                            ActionId::LaunchFloatingDock,
                        )],
                    },
                    SettingRow {
                        title: "Classic Desktop Right-Click Context Menu",
                        desc: "Restore full fast Windows 10 right-click menu on desktop & Explorer",
                        ctrls: vec![RowCtrl::Switch(
                            self.tweak_states[0],
                            ActionId::ToggleTweak(TweakId::ClassicContextMenu),
                        )],
                    },
                    SettingRow {
                        title: "Double-Click Desktop to Hide Icons",
                        desc: "Double-click empty desktop space to toggle all desktop icons instantly",
                        ctrls: vec![RowCtrl::Switch(
                            self.desktop_dbl_click.is_running(),
                            ActionId::ToggleDoubleClickDesktop,
                        )],
                    },
                ];
                cy = self.draw_accordion(
                    &pal,
                    &mut content_quads,
                    &mut content_texts,
                    &mut hits,
                    0,
                    content_x,
                    cy,
                    content_w,
                    clip_top,
                    clip_bot,
                    "Native Desktop Widgets & Overlays",
                    "Clock Widget · System Overview HUD · Floating Dock · Classic Menu",
                    &rows,
                );
            }

            PageId::StartMenu
            | PageId::SearchCenter
            | PageId::ControlCenter
            | PageId::NotifyCenter
            | PageId::SettingsApp
            | PageId::Ime
            | PageId::Explorer => {
                let surf = self.page.surface().unwrap_or(ShellSurface::StartMenu);
                let idx = surf as usize;
                let (tint_name, tint_rgba) = tint_preview(self.surf_tint[idx]);
                let mut rows: Vec<SettingRow> = Vec::new();
                let is_glass_managed = self.glass_shell_running
                    && matches!(
                        self.page,
                        PageId::StartMenu | PageId::SearchCenter | PageId::ControlCenter | PageId::NotifyCenter
                    );
                if !is_glass_managed {
                    rows.push(SettingRow {
                        title: "Window Background Transparency Mode",
                        desc: "Apply Clear, Frosted Blur, Acrylic Glass, or Opaque backdrop to this surface",
                        ctrls: vec![
                            RowCtrl::DynBtn(
                                format!("Mode: {}", style_short(self.surf_style[idx])),
                                self.surf_on[idx],
                                ActionId::CycleSurfaceStyle(surf),
                            ),
                            RowCtrl::Switch(self.surf_on[idx], ActionId::ToggleSurfaceOn(surf)),
                        ],
                    });
                    rows.push(SettingRow {
                        title: "Surface Glass Tint Color",
                        desc: "Cycle curated translucent tint color for this specific Windows 11 surface",
                        ctrls: vec![
                            RowCtrl::DynBtn(
                                format!("Tint: {tint_name}"),
                                false,
                                ActionId::CycleSurfaceTint(surf),
                            ),
                            RowCtrl::Swatch(tint_rgba, ActionId::CycleSurfaceTint(surf)),
                        ],
                    });
                }

                if self.page == PageId::StartMenu {
                    let sc = &self.shell_cfg;
                    rows.push(SettingRow {
                        title: "BLJ Glass Shell: Win Key, Alt+Tab & Win+V",
                        desc: "Let BLJ Glass Shell handle Win Start, Alt+Tab switcher & Win+V clipboard",
                        ctrls: vec![
                            RowCtrl::DynBtn(if sc.win_key { "Win: On" } else { "Win: Off" }.into(), sc.win_key, ActionId::ShellSet(ShellSetting::ToggleWinKey)),
                            RowCtrl::DynBtn(if sc.alt_tab { "Alt+Tab: On" } else { "Alt+Tab: Off" }.into(), sc.alt_tab, ActionId::ShellSet(ShellSetting::ToggleAltTab)),
                            RowCtrl::DynBtn(if sc.clips_key { "Win+V: On" } else { "Win+V: Off" }.into(), sc.clips_key, ActionId::ShellSet(ShellSetting::ToggleClipsKey)),
                        ],
                    });
                    rows.push(SettingRow {
                        title: "BLJ Start Search: Files, Recent & All Apps",
                        desc: "Include local files, recent items, and all apps below Start pins",
                        ctrls: vec![
                            RowCtrl::DynBtn(if sc.search_files { "Files: On" } else { "Files: Off" }.into(), sc.search_files, ActionId::ShellSet(ShellSetting::ToggleSearchFiles)),
                            RowCtrl::DynBtn(if sc.search_recent { "Recent: On" } else { "Recent: Off" }.into(), sc.search_recent, ActionId::ShellSet(ShellSetting::ToggleSearchRecent)),
                            RowCtrl::DynBtn(if sc.search_all_apps { "All Apps: On" } else { "All Apps: Off" }.into(), sc.search_all_apps, ActionId::ShellSet(ShellSetting::ToggleSearchAllApps)),
                        ],
                    });
                    rows.push(SettingRow {
                        title: "Sync Pinned Apps from Windows 11 Start",
                        desc: "Import your Windows 11 Start Menu pinned apps order into BLJ Start",
                        ctrls: vec![RowCtrl::Btn("Import Start Pins", true, false, ActionId::ShellSet(ShellSetting::ImportWinStart))],
                    });
                    rows.push(SettingRow {
                        title: "Step Aside for Fullscreen Games",
                        desc: "Hide Glass Shell & release hotkeys automatically while playing fullscreen games",
                        ctrls: vec![RowCtrl::Switch(sc.games_step_aside, ActionId::ShellSet(ShellSetting::ToggleGamesStepAside))],
                    });
                    if !self.glass_shell_running {
                        rows.push(SettingRow {
                            title: "More Pins Layout (Shrink Recommended Section)",
                            desc: "Give Start Menu more rows for pinned apps and reduce Recommended clutter",
                            ctrls: vec![RowCtrl::Switch(
                                self.tweak_states[11],
                                ActionId::ToggleTweak(TweakId::StartMorePins),
                            )],
                        });
                    }
                } else if self.page == PageId::NotifyCenter {
                    let sc = &self.shell_cfg;
                    rows.push(SettingRow {
                        title: "BLJ Pill Alerts & Do Not Disturb",
                        desc: "Control Pill notification popups, Do Not Disturb, 2FA codes & screenshots",
                        ctrls: vec![
                            RowCtrl::DynBtn(if sc.dnd { "DND: On" } else { "DND: Off" }.into(), sc.dnd, ActionId::ShellSet(ShellSetting::ToggleDnd)),
                            RowCtrl::DynBtn(if sc.alerts_in_pill { "In Pill: On" } else { "In Pill: Off" }.into(), sc.alerts_in_pill, ActionId::ShellSet(ShellSetting::ToggleAlertsInPill)),
                            RowCtrl::DynBtn(if sc.alerts_shots { "Shots: On" } else { "Shots: Off" }.into(), sc.alerts_shots, ActionId::ShellSet(ShellSetting::ToggleAlertsShots)),
                            RowCtrl::DynBtn(if sc.alerts_codes { "2FA: On" } else { "2FA: Off" }.into(), sc.alerts_codes, ActionId::ShellSet(ShellSetting::ToggleAlertsCodes)),
                        ],
                    });
                    rows.push(SettingRow {
                        title: "Pill Toast Duration & Clipboard Capture",
                        desc: "Set how long alerts stay in the Pill and whether Win+V captures copies",
                        ctrls: vec![
                            RowCtrl::DynBtn(format!("Duration: {}s", sc.alert_seconds), false, ActionId::ShellSet(ShellSetting::CycleAlertSeconds)),
                            RowCtrl::Switch(sc.clipboard_feed, ActionId::ShellSet(ShellSetting::ToggleClipboardFeed)),
                        ],
                    });
                } else if self.page == PageId::ControlCenter {
                    let sc = &self.shell_cfg;
                    rows.push(SettingRow {
                        title: "BLJ Quick Settings & Media Keys HUD",
                        desc: "Show volume/brightness Pill feedback when pressing keyboard media keys",
                        ctrls: vec![
                            RowCtrl::Btn("Open Shell Settings", false, false, ActionId::OpenGlassShellSettings),
                            RowCtrl::Switch(sc.media_keys, ActionId::ShellSet(ShellSetting::ToggleMediaKeys)),
                        ],
                    });
                } else if self.page == PageId::SearchCenter {
                    let sc = &self.shell_cfg;
                    rows.push(SettingRow {
                        title: "Web Search Engine & Local File Index",
                        desc: "Choose fallback web search engine and Windows indexed file search",
                        ctrls: vec![
                            RowCtrl::DynBtn(format!("Engine: {}", sc.search_engine), true, ActionId::ShellSet(ShellSetting::CycleSearchEngine)),
                            RowCtrl::DynBtn(if sc.search_files { "Files: On" } else { "Files: Off" }.into(), sc.search_files, ActionId::ShellSet(ShellSetting::ToggleSearchFiles)),
                            RowCtrl::DynBtn(if sc.search_recent { "Recent: On" } else { "Recent: Off" }.into(), sc.search_recent, ActionId::ShellSet(ShellSetting::ToggleSearchRecent)),
                        ],
                    });
                    rows.push(SettingRow {
                        title: "Disable Bing Web Search & Search Highlights Ads",
                        desc: "Remove online web clutter from Windows Search Center",
                        ctrls: vec![RowCtrl::Switch(
                            self.tweak_states[1],
                            ActionId::ToggleTweak(TweakId::DisableBingSearch),
                        )],
                    });
                } else if self.page == PageId::SettingsApp {
                    rows.push(SettingRow {
                        title: "Hide Windows Settings Home Page",
                        desc: "Skip the Win11 Settings Home ads/cards and open System settings directly",
                        ctrls: vec![RowCtrl::Switch(
                            self.tweak_states[8],
                            ActionId::ToggleTweak(TweakId::HideSettingsHome),
                        )],
                    });
                } else if self.page == PageId::Explorer {
                    rows.push(SettingRow {
                        title: "Always Show File Name Extensions (.exe, .png, .zip)",
                        desc: "Never hide known file extensions in Windows File Explorer",
                        ctrls: vec![RowCtrl::Switch(
                            self.tweak_states[2],
                            ActionId::ToggleTweak(TweakId::ShowFileExtensions),
                        )],
                    });
                    rows.push(SettingRow {
                        title: "Show Hidden Files & System Folders",
                        desc: "Reveal hidden items in Windows File Explorer",
                        ctrls: vec![RowCtrl::Switch(
                            self.tweak_states[3],
                            ActionId::ToggleTweak(TweakId::ShowHiddenFiles),
                        )],
                    });
                }

                cy = self.draw_accordion(
                    &pal,
                    &mut content_quads,
                    &mut content_texts,
                    &mut hits,
                    0,
                    content_x,
                    cy,
                    content_w,
                    clip_top,
                    clip_bot,
                    "Background & Behavior Settings",
                    "Independent Glass Mode · Custom Tint Color · Surface-Specific Optimizations",
                    &rows,
                );
            }

            PageId::LiveWallpaper => {
                let wp_on = self.wallpaper.is_running();
                let rows = vec![
                    SettingRow {
                        title: "Local Video Wallpaper (MP4 / WebM)",
                        desc: "Host hardware-decoded looping video behind desktop icons (or drag & drop video)",
                        ctrls: vec![
                            RowCtrl::Btn(
                                "Pick Video...",
                                true,
                                false,
                                ActionId::PickVideoWallpaper,
                            ),
                            RowCtrl::Btn(
                                "Stop & Restore",
                                false,
                                wp_on,
                                ActionId::StopWallpaper,
                            ),
                        ],
                    },
                    SettingRow {
                        title: "Auto-Pause on Fullscreen Games & Movies",
                        desc: "0% GPU/CPU usage whenever any fullscreen app or video is active",
                        ctrls: vec![RowCtrl::Switch(
                            self.wallpaper_auto_pause,
                            ActionId::ToggleWallpaperAutoPause,
                        )],
                    },
                    SettingRow {
                        title: "Hide Desktop Icons for Pure Wallpaper View",
                        desc: "Cleanly hide desktop shortcut clutter (1-click reversible)",
                        ctrls: vec![RowCtrl::Switch(
                            !self.desktop_icons_visible,
                            ActionId::ToggleDesktopIcons,
                        )],
                    },
                ];
                cy = self.draw_accordion(
                    &pal,
                    &mut content_quads,
                    &mut content_texts,
                    &mut hits,
                    0,
                    content_x,
                    cy,
                    content_w,
                    clip_top,
                    clip_bot,
                    "Live Wallpaper Engine (WorkerW)",
                    "MP4 / WebM Video Backdrop · Fullscreen Smart Pause · Clean Desktop",
                    &rows,
                );
            }

            PageId::WallpaperWidgets => {
                // Active Widgets & 1-Click Removal Bar (so any added widget can always be removed!)
                let clk_on = self.clock_widget.is_running();
                let hud_on = self.stats_widget.is_running();
                let active_rows = vec![
                    SettingRow {
                        title: "Active Clock Widget",
                        desc: if clk_on {
                            "Apple-style tabular digits pinned on desktop (immune to 3-finger minimize)"
                        } else {
                            "Click any clock preset below to add it to your desktop"
                        },
                        ctrls: if clk_on {
                            vec![
                                RowCtrl::DynBtn(
                                    format!("Style: {}", self.clock_widget.style().label()),
                                    true,
                                    ActionId::CycleClockStyle,
                                ),
                                RowCtrl::Btn("Remove Clock", false, true, ActionId::ToggleClockWidget),
                            ]
                        } else {
                            vec![RowCtrl::Badge("Inactive", false)]
                        },
                    },
                    SettingRow {
                        title: "Active System Overview HUD Widget",
                        desc: if hud_on {
                            "Pinned on desktop (immune to 3-finger minimize)"
                        } else {
                            "Click System Overview HUD below to add it to your desktop"
                        },
                        ctrls: if hud_on {
                            vec![
                                RowCtrl::Btn("Remove HUD", false, true, ActionId::ToggleStatsWidget),
                                RowCtrl::Btn("Remove All Widgets", false, true, ActionId::RemoveAllWidgets),
                            ]
                        } else if clk_on {
                            vec![RowCtrl::Btn("Remove All Widgets", false, true, ActionId::RemoveAllWidgets)]
                        } else {
                            vec![RowCtrl::Badge("Inactive", false)]
                        },
                    },
                ];
                cy = self.draw_accordion(
                    &pal,
                    &mut content_quads,
                    &mut content_texts,
                    &mut hits,
                    13,
                    content_x,
                    cy,
                    content_w,
                    clip_top,
                    clip_bot,
                    "Active Wallpaper Widgets (Manage & Remove)",
                    "Desktop-pinned widgets stay visible on 3-finger swipe · Remove in 1 click here",
                    &active_rows,
                );

                // 6 Category Sub-Tabs (matches HTML `.subtabs` 1:1!)
                let mut sx = content_x;
                for (ci, &cat_lbl) in WIDGET_CATEGORIES.iter().enumerate() {
                    let tw = (cat_lbl.len() as f32 * 6.9 + 20.0).max(74.0);
                    let active = self.widget_cat == ci;
                    let fill = if active {
                        [0.65, 0.48, 0.22, 0.92]
                    } else {
                        pal.bg_card
                    };
                    let col = if active {
                        Color::rgb(255, 255, 255)
                    } else {
                        pal.muted
                    };
                    content_quads.push(UiQuad::pill(
                        sx, cy, tw, 30.0, 8.0, fill, pal.border, 1.0, 0.3,
                    ));
                    content_texts.push(TextSpec {
                        text: cat_lbl.into(),
                        left: sx,
                        top: cy + 7.0,
                        max_w: tw,
                        max_h: 17.0,
                        clip_top,
                        clip_bottom: clip_bot,
                        font_size: 11.5,
                        line_height: 15.0,
                        bold: true,
                        centered: true,
                        color: col,
                    });
                    hits.push(HitBtn {
                        rect: [sx, cy, tw, 30.0],
                        clip_y: [clip_top, clip_bot],
                        action: ActionId::SelectWidgetCat(ci),
                    });
                    sx += tw + 8.0;
                }
                cy += 44.0;

                // 3-Column Dark Preset Tiles Grid (matches HTML `.preset-grid` 1:1!)
                let presets = widget_presets_for_cat(self.widget_cat);
                let cols = 3;
                let gap = 12.0;
                let tw = (content_w - gap * 2.0) / 3.0;
                let th = 96.0;
                for (pi, &(ptitle, psub)) in presets.iter().enumerate() {
                    let c = pi % cols;
                    let r = pi / cols;
                    let tx = content_x + c as f32 * (tw + gap);
                    let ty = cy + r as f32 * (th + gap);
                    content_quads.push(UiQuad::pill(
                        tx,
                        ty,
                        tw,
                        th,
                        12.0,
                        [0.055, 0.062, 0.094, 0.98],
                        pal.border,
                        1.0,
                        0.35,
                    ));
                    content_texts.push(TextSpec {
                        text: IC_SPARKLES.into(),
                        left: tx + 12.0,
                        top: ty + 14.0,
                        max_w: tw - 24.0,
                        max_h: 18.0,
                        clip_top,
                        clip_bottom: clip_bot,
                        font_size: 15.0,
                        line_height: 17.0,
                        bold: false,
                        centered: true,
                        color: Color::rgb(166, 142, 255),
                    });
                    content_texts.push(TextSpec {
                        text: ptitle.into(),
                        left: tx + 12.0,
                        top: ty + 36.0,
                        max_w: tw - 24.0,
                        max_h: 20.0,
                        clip_top,
                        clip_bottom: clip_bot,
                        font_size: 12.8,
                        line_height: 17.0,
                        bold: true,
                        centered: true,
                        color: Color::rgb(242, 245, 255),
                    });
                    content_texts.push(TextSpec {
                        text: psub.into(),
                        left: tx + 12.0,
                        top: ty + 58.0,
                        max_w: tw - 24.0,
                        max_h: 30.0,
                        clip_top,
                        clip_bottom: clip_bot,
                        font_size: 10.8,
                        line_height: 14.0,
                        bold: false,
                        centered: true,
                        color: Color::rgb(156, 166, 192),
                    });
                    hits.push(HitBtn {
                        rect: [tx, ty, tw, th],
                        clip_y: [clip_top, clip_bot],
                        action: ActionId::ActivateWidgetPreset(self.widget_cat, pi),
                    });
                }
                let rows_cnt = presets.len().div_ceil(cols);
                cy += rows_cnt as f32 * (th + gap) + 12.0;
            }

            PageId::ResourceMonitor => {
                // Dark Inline Taskbar Monitor Strip Preview Card (matches HTML 1:1!)
                content_quads.push(UiQuad::pill(
                    content_x, cy, content_w, 108.0, 12.0, pal.bg_card, pal.border, 1.0, 0.25,
                ));
                content_texts.push(TextSpec {
                    text: "Taskbar Inline Monitor Strip Preview".into(),
                    left: content_x + 16.0,
                    top: cy + 12.0,
                    max_w: 280.0,
                    max_h: 20.0,
                    clip_top,
                    clip_bottom: clip_bot,
                    font_size: 13.5,
                    line_height: 17.0,
                    bold: true,
                    centered: false,
                    color: pal.ink,
                });

                // Left / Right / Toggle buttons on header
                let mut bx = content_x + content_w - 16.0;
                for (lbl, act, prim) in [
                    (
                        if self.taskbar_hud.is_running() {
                            "Strip: ON"
                        } else {
                            "Enable Strip"
                        },
                        ActionId::ToggleTaskbarHud,
                        self.taskbar_hud.is_running(),
                    ),
                    ("Move Right", ActionId::HudNudgeRight, false),
                    ("Move Left", ActionId::HudNudgeLeft, false),
                ] {
                    let bw = 96.0;
                    bx -= bw;
                    content_quads.push(UiQuad::pill(
                        bx,
                        cy + 9.0,
                        bw,
                        26.0,
                        7.0,
                        if prim { pal.accent } else { pal.bg_input },
                        pal.border,
                        1.0,
                        0.3,
                    ));
                    content_texts.push(TextSpec {
                        text: lbl.into(),
                        left: bx,
                        top: cy + 14.5,
                        max_w: bw,
                        max_h: 16.0,
                        clip_top,
                        clip_bottom: clip_bot,
                        font_size: 11.2,
                        line_height: 14.0,
                        bold: true,
                        centered: true,
                        color: if prim { Color::rgb(255, 255, 255) } else { pal.ink },
                    });
                    hits.push(HitBtn {
                        rect: [bx, cy + 9.0, bw, 26.0],
                        clip_y: [clip_top, clip_bot],
                        action: act,
                    });
                    bx -= 8.0;
                }

                // Dark preview strip inside card
                let px = content_x + 16.0;
                let py = cy + 44.0;
                let pw = content_w - 32.0;
                content_quads.push(UiQuad::pill(
                    px,
                    py,
                    pw,
                    50.0,
                    10.0,
                    [0.051, 0.059, 0.086, 1.0],
                    [0.0; 4],
                    0.0,
                    0.0,
                ));
                let gpu_s = self
                    .hw_snap
                    .gpu_percent
                    .map(|g| format!("{g:.0}%"))
                    .unwrap_or_else(|| "iGPU".into());
                let tmp_s = self
                    .hw_snap
                    .gpu_temp_c
                    .map(|t| format!("{t:.0}°C"))
                    .unwrap_or_else(|| {
                        format!("{}%", self.hw_snap.battery_percent.unwrap_or(100))
                    });
                let preview_cols = [
                    (format!("{:.0}%", self.hw_snap.cpu_percent), "CPU", Color::rgb(255, 232, 85)),
                    (format!("{:.0}%", self.hw_snap.ram_percent), "RAM", Color::rgb(255, 184, 214)),
                    (gpu_s, "GPU", Color::rgb(120, 245, 120)),
                    (tmp_s, "TEMP/BAT", Color::rgb(255, 139, 92)),
                    (
                        HardwareSnapshot::format_speed(self.hw_snap.net_up_kbps),
                        "UP",
                        Color::rgb(232, 104, 255),
                    ),
                    (
                        HardwareSnapshot::format_speed(self.hw_snap.net_down_kbps),
                        "DOWN",
                        Color::rgb(102, 255, 204),
                    ),
                ];
                let sw6 = pw / 6.0;
                for (i, (val, lbl, col)) in preview_cols.iter().enumerate() {
                    let sx = px + i as f32 * sw6;
                    content_texts.push(TextSpec {
                        text: val.clone(),
                        left: sx,
                        top: py + 7.0,
                        max_w: sw6,
                        max_h: 19.0,
                        clip_top,
                        clip_bottom: clip_bot,
                        font_size: 13.5,
                        line_height: 17.0,
                        bold: true,
                        centered: true,
                        color: *col,
                    });
                    content_texts.push(TextSpec {
                        text: (*lbl).into(),
                        left: sx,
                        top: py + 28.0,
                        max_w: sw6,
                        max_h: 15.0,
                        clip_top,
                        clip_bottom: clip_bot,
                        font_size: 10.0,
                        line_height: 13.0,
                        bold: true,
                        centered: true,
                        color: *col,
                    });
                }
                cy += 122.0;

                // Sensor Matrix Table (matches HTML `.sensor-table` 1:1!)
                let mask = self.taskbar_hud.metrics_mask();
                let sensor_rows = vec![
                    SettingRow {
                        title: "CPU Total Usage",
                        desc: "Prefix: CPU  ·  Font: 12px Segoe UI Semibold",
                        ctrls: vec![
                            RowCtrl::Swatch([1.0, 0.91, 0.33, 1.0], ActionId::ToggleHudMetric(HUD_CPU)),
                            RowCtrl::Switch((mask & HUD_CPU) != 0, ActionId::ToggleHudMetric(HUD_CPU)),
                        ],
                    },
                    SettingRow {
                        title: "Memory (RAM) Load",
                        desc: "Prefix: RAM  ·  Used / Total GB & Percentage",
                        ctrls: vec![
                            RowCtrl::Swatch([1.0, 0.72, 0.84, 1.0], ActionId::ToggleHudMetric(HUD_RAM)),
                            RowCtrl::Switch((mask & HUD_RAM) != 0, ActionId::ToggleHudMetric(HUD_RAM)),
                        ],
                    },
                    SettingRow {
                        title: "GPU Load",
                        desc: "Prefix: GPU  ·  Real-time core utilization",
                        ctrls: vec![
                            RowCtrl::Swatch([0.47, 0.96, 0.47, 1.0], ActionId::ToggleHudMetric(HUD_GPU)),
                            RowCtrl::Switch((mask & HUD_GPU) != 0, ActionId::ToggleHudMetric(HUD_GPU)),
                        ],
                    },
                    SettingRow {
                        title: "GPU Temperature / Battery %",
                        desc: "Prefix: °C / BAT  ·  Thermal & laptop battery sensor",
                        ctrls: vec![
                            RowCtrl::Swatch([1.0, 0.55, 0.36, 1.0], ActionId::ToggleHudMetric(HUD_TEMP)),
                            RowCtrl::Switch((mask & HUD_TEMP) != 0, ActionId::ToggleHudMetric(HUD_TEMP)),
                        ],
                    },
                    SettingRow {
                        title: "Network Upload / Download Speed",
                        desc: "Prefix: UP / DOWN  ·  Live NIC throughput via GetIfTable2",
                        ctrls: vec![
                            RowCtrl::Swatch([0.40, 1.0, 0.80, 1.0], ActionId::ToggleHudMetric(HUD_NET)),
                            RowCtrl::Switch((mask & HUD_NET) != 0, ActionId::ToggleHudMetric(HUD_NET)),
                        ],
                    },
                    SettingRow {
                        title: "Windows Task Manager",
                        desc: "Launch full process & performance diagnostics",
                        ctrls: vec![RowCtrl::Btn(
                            "Open Task Manager",
                            false,
                            false,
                            ActionId::OpenTaskManager,
                        )],
                    },
                ];
                cy = self.draw_accordion(
                    &pal,
                    &mut content_quads,
                    &mut content_texts,
                    &mut hits,
                    0,
                    content_x,
                    cy,
                    content_w,
                    clip_top,
                    clip_bot,
                    "Hardware Sensors & Taskbar Visibility Matrix",
                    "Toggle which live sensors appear on your inline Windows Taskbar Monitor Strip",
                    &sensor_rows,
                );

                // Feature RAM Usage Breakdown Panel (Follow-Up 2)
                let ram_entries = if self.feature_ram_entries.is_empty() && !self.headless {
                    let flags = self.in_process_ram_flags();
                    self.feature_ram_entries = collect_feature_ram_usage(&flags);
                    self.last_ram_sample = Instant::now();
                    &self.feature_ram_entries
                } else {
                    &self.feature_ram_entries
                };
                if !ram_entries.is_empty() {
                    let total_mb = total_ecosystem_ram_mb(ram_entries);
                    let max_mb = ram_entries
                        .iter()
                        .map(|e| e.ram_mb)
                        .fold(1.0_f64, f64::max);
                    let hdr_h = 52.0;
                    let row_h = 48.0;
                    let card_h = hdr_h + ram_entries.len() as f32 * row_h + 8.0;

                    content_quads.push(UiQuad::pill(
                        content_x, cy, content_w, card_h, 12.0, pal.bg_card, pal.border, 1.0, 0.25,
                    ));
                    content_quads.push(UiQuad::pill(
                        content_x + 1.0,
                        cy + 1.0,
                        content_w - 2.0,
                        hdr_h - 1.0,
                        11.0,
                        pal.bg_card_hdr,
                        [0.0; 4],
                        0.0,
                        0.0,
                    ));
                    content_texts.push(TextSpec {
                        text: "Feature RAM Usage Breakdown".into(),
                        left: content_x + 16.0,
                        top: cy + 9.0,
                        max_w: content_w - 240.0,
                        max_h: 20.0,
                        clip_top,
                        clip_bottom: clip_bot,
                        font_size: 13.8,
                        line_height: 17.0,
                        bold: true,
                        centered: false,
                        color: pal.gold_ink,
                    });
                    content_texts.push(TextSpec {
                        text: "Live OS Working Set (Process) & In-Process Surface Footprint (no double-count)".into(),
                        left: content_x + 16.0,
                        top: cy + 29.0,
                        max_w: content_w - 240.0,
                        max_h: 16.0,
                        clip_top,
                        clip_bottom: clip_bot,
                        font_size: 11.0,
                        line_height: 14.0,
                        bold: false,
                        centered: false,
                        color: pal.muted,
                    });
                    let sum_w = 204.0;
                    let sum_x = content_x + content_w - sum_w - 14.0;
                    content_quads.push(UiQuad::pill(
                        sum_x,
                        cy + 13.0,
                        sum_w,
                        26.0,
                        13.0,
                        pal.accent_soft,
                        [0.0; 4],
                        0.0,
                        0.0,
                    ));
                    content_texts.push(TextSpec {
                        text: format!("Ecosystem Working Set: {:.1} MB", total_mb),
                        left: sum_x,
                        top: cy + 18.5,
                        max_w: sum_w,
                        max_h: 16.0,
                        clip_top,
                        clip_bottom: clip_bot,
                        font_size: 11.0,
                        line_height: 14.0,
                        bold: true,
                        centered: true,
                        color: pal.accent_ink,
                    });

                    let mut ry = cy + hdr_h;
                    for (ri, entry) in ram_entries.iter().enumerate() {
                        if ri > 0 {
                            content_quads.push(UiQuad::pill(
                                content_x + 16.0,
                                ry,
                                content_w - 32.0,
                                1.0,
                                0.0,
                                pal.border,
                                [0.0; 4],
                                0.0,
                                0.0,
                            ));
                        }
                        // Left: Component name + process/surface label
                        content_texts.push(TextSpec {
                            text: entry.name.clone(),
                            left: content_x + 16.0,
                            top: ry + 7.5,
                            max_w: 170.0,
                            max_h: 18.0,
                            clip_top,
                            clip_bottom: clip_bot,
                            font_size: 12.8,
                            line_height: 16.0,
                            bold: true,
                            centered: false,
                            color: pal.ink,
                        });
                        content_texts.push(TextSpec {
                            text: entry.process_name.clone(),
                            left: content_x + 16.0,
                            top: ry + 26.0,
                            max_w: 170.0,
                            max_h: 15.0,
                            clip_top,
                            clip_bottom: clip_bot,
                            font_size: 10.6,
                            line_height: 13.5,
                            bold: false,
                            centered: false,
                            color: pal.muted,
                        });

                        // Badges: Process/In-Process + Active/Inactive
                        let kind_x = content_x + 190.0;
                        let kind_w = 78.0;
                        let is_proc = entry.kind == FeatureRamKind::Process;
                        content_quads.push(UiQuad::pill(
                            kind_x,
                            ry + 13.0,
                            kind_w,
                            22.0,
                            11.0,
                            if is_proc { pal.accent_soft } else { pal.gold_soft },
                            [0.0; 4],
                            0.0,
                            0.0,
                        ));
                        content_texts.push(TextSpec {
                            text: entry.kind.label().into(),
                            left: kind_x,
                            top: ry + 17.0,
                            max_w: kind_w,
                            max_h: 14.0,
                            clip_top,
                            clip_bottom: clip_bot,
                            font_size: 10.3,
                            line_height: 13.0,
                            bold: true,
                            centered: true,
                            color: if is_proc { pal.accent_ink } else { pal.gold_ink },
                        });

                        let act_x = kind_x + kind_w + 8.0;
                        let act_w = 66.0;
                        let act_bg = if entry.active {
                            [0.14, 0.76, 0.48, 0.16]
                        } else {
                            pal.bg_input
                        };
                        let act_col = if entry.active {
                            Color::rgb(26, 168, 102)
                        } else {
                            pal.muted
                        };
                        content_quads.push(UiQuad::pill(
                            act_x,
                            ry + 13.0,
                            act_w,
                            22.0,
                            11.0,
                            act_bg,
                            [0.0; 4],
                            0.0,
                            0.0,
                        ));
                        content_texts.push(TextSpec {
                            text: if entry.active { "Active".into() } else { "Inactive".into() },
                            left: act_x,
                            top: ry + 17.0,
                            max_w: act_w,
                            max_h: 14.0,
                            clip_top,
                            clip_bottom: clip_bot,
                            font_size: 10.3,
                            line_height: 13.0,
                            bold: true,
                            centered: true,
                            color: act_col,
                        });

                        // Right: XX.X MB + proportional bar
                        let mb_w = 72.0;
                        let mb_x = content_x + content_w - mb_w - 14.0;
                        content_texts.push(TextSpec {
                            text: format!("{:.1} MB", entry.ram_mb),
                            left: mb_x,
                            top: ry + 16.0,
                            max_w: mb_w,
                            max_h: 16.0,
                            clip_top,
                            clip_bottom: clip_bot,
                            font_size: 12.2,
                            line_height: 15.0,
                            bold: true,
                            centered: true,
                            color: if entry.active { pal.ink } else { pal.muted },
                        });

                        let bar_x = act_x + act_w + 14.0;
                        let bar_w = (mb_x - bar_x - 12.0).max(40.0);
                        let bar_y = ry + 19.5;
                        content_quads.push(UiQuad::pill(
                            bar_x,
                            bar_y,
                            bar_w,
                            8.0,
                            4.0,
                            pal.bg_input,
                            [0.0; 4],
                            0.0,
                            0.0,
                        ));
                        let frac = (entry.ram_mb / max_mb).clamp(0.0, 1.0) as f32;
                        if entry.ram_mb > 0.01 {
                            let fill_w = (bar_w * frac).max(8.0);
                            let fill_col = if is_proc {
                                pal.accent
                            } else {
                                [0.85, 0.62, 0.24, 0.90]
                            };
                            content_quads.push(UiQuad::pill(
                                bar_x,
                                bar_y,
                                fill_w,
                                8.0,
                                4.0,
                                fill_col,
                                [0.0; 4],
                                0.0,
                                0.0,
                            ));
                        }
                        ry += row_h;
                    }
                    cy += card_h + 14.0;
                }
            }

            PageId::ZenMode => {
                let idle_s = system_idle_seconds();
                let rows = vec![
                    SettingRow {
                        title: "Enable Auto-Idle Zen Mode",
                        desc: "Automatically clears desktop when idle and restores everything on mouse move",
                        ctrls: vec![
                            RowCtrl::DynBtn(
                                format!("Idle now: {idle_s}s"),
                                false,
                                ActionId::ToggleZenNow,
                            ),
                            RowCtrl::Switch(self.zen_settings.enabled, ActionId::ToggleZenAuto),
                        ],
                    },
                    SettingRow {
                        title: "Idle Trigger Time (Minutes)",
                        desc: "Minutes of no mouse/keyboard input before Zen Mode triggers",
                        ctrls: vec![
                            RowCtrl::Btn("-", false, false, ActionId::ZenMinsDec),
                            RowCtrl::DynBtn(
                                format!("{} min", self.zen_settings.idle_minutes),
                                true,
                                ActionId::ZenMinsInc,
                            ),
                            RowCtrl::Btn("+", false, false, ActionId::ZenMinsInc),
                        ],
                    },
                    SettingRow {
                        title: "Hide Desktop Icons",
                        desc: "Cleanly hide all desktop icons while idle",
                        ctrls: vec![RowCtrl::Switch(
                            self.zen_settings.hide_desktop_icons,
                            ActionId::ToggleZenIcons,
                        )],
                    },
                    SettingRow {
                        title: "Hide Windows Taskbar",
                        desc: "Hide the taskbar while idle (restores immediately when you return)",
                        ctrls: vec![RowCtrl::Switch(
                            self.zen_settings.hide_taskbar,
                            ActionId::ToggleZenTaskbar,
                        )],
                    },
                    SettingRow {
                        title: "Minimize Open Windows",
                        desc: "Minimize open windows to showcase your clean wallpaper, restoring on return",
                        ctrls: vec![
                            RowCtrl::Badge("Minimize All", false),
                            RowCtrl::Switch(
                                self.zen_settings.minimize_windows,
                                ActionId::ToggleZenMinimize,
                            ),
                        ],
                    },
                    SettingRow {
                        title: "Disable While Playing Video / Fullscreen",
                        desc: "Never trigger Zen Mode while watching movies or playing fullscreen games",
                        ctrls: vec![RowCtrl::Switch(
                            self.zen_settings.skip_on_video_fullscreen,
                            ActionId::ToggleZenSkipVideo,
                        )],
                    },
                    SettingRow {
                        title: "Manual Test Trigger",
                        desc: "Test entering or exiting Zen Mode immediately",
                        ctrls: vec![RowCtrl::Btn(
                            if self.zen_ctrl.active {
                                "Exit Zen Mode Now"
                            } else {
                                "Trigger Zen Mode Now"
                            },
                            true,
                            false,
                            ActionId::ToggleZenNow,
                        )],
                    },
                ];
                cy = self.draw_accordion(
                    &pal,
                    &mut content_quads,
                    &mut content_texts,
                    &mut hits,
                    0,
                    content_x,
                    cy,
                    content_w,
                    clip_top,
                    clip_bot,
                    "Zen Mode (Auto-Idle Clean Desktop)",
                    "Idle Timer · Hide Icons · Hide Taskbar · Minimize Windows · Video Protection",
                    &rows,
                );
            }

            PageId::Win11Tweaks => {
                let mut rows = vec![
                    SettingRow {
                        title: "Windows Update Control",
                        desc: "Open Windows Update settings to pause or resume automatic updates",
                        ctrls: vec![RowCtrl::Btn(
                            "Open Windows Update",
                            false,
                            false,
                            ActionId::OpenWinUpdate,
                        )],
                    },
                    SettingRow {
                        title: "BitLocker Drive Encryption",
                        desc: "Quickly manage BitLocker drive unlock & encryption settings",
                        ctrls: vec![RowCtrl::Btn(
                            "Open BitLocker",
                            false,
                            false,
                            ActionId::OpenBitLocker,
                        )],
                    },
                    SettingRow {
                        title: "Prevent Auto-Sleep (Keep PC & Display Awake)",
                        desc: "Stops Windows from sleeping or dimming display while BLJ Tools runs",
                        ctrls: vec![RowCtrl::Switch(self.keep_awake, ActionId::ToggleKeepAwake)],
                    },
                ];
                for (i, &tweak) in TweakId::ALL.iter().enumerate() {
                    rows.push(SettingRow {
                        title: tweak.title(),
                        desc: tweak.description(),
                        ctrls: vec![RowCtrl::Switch(
                            self.tweak_states[i],
                            ActionId::ToggleTweak(tweak),
                        )],
                    });
                }
                rows.push(SettingRow {
                    title: "Apply Shell Changes / Reset All Tweaks",
                    desc: "Restart Windows Explorer to apply context-menu changes, or restore defaults",
                    ctrls: vec![
                        RowCtrl::Btn("Restart Explorer", true, false, ActionId::RestartExplorer),
                        RowCtrl::Btn(
                            "Restore Defaults",
                            false,
                            true,
                            ActionId::RestoreDefaultTweaks,
                        ),
                    ],
                });
                cy = self.draw_accordion(
                    &pal,
                    &mut content_quads,
                    &mut content_texts,
                    &mut hits,
                    0,
                    content_x,
                    cy,
                    content_w,
                    clip_top,
                    clip_bot,
                    "Windows 10 / 11 Optimizations",
                    "All 15 Reversible System Tweaks · Zero Admin Required",
                    &rows,
                );
            }

            PageId::About | PageId::Settings => {
                let auto_on = is_startup_enabled();
                let brand_label_owned = if self.brand_focused {
                    format!("{}|", self.app_brand_name)
                } else if self.app_brand_name.trim().is_empty() {
                    "Click to rename...".to_string()
                } else {
                    self.app_brand_name.clone()
                };
                let rows = vec![
                    SettingRow {
                        title: "Software Name & Cursive Initials",
                        desc: "Customize the app title & cursive initials shown in the header (saved locally for anyone cloning the repo)",
                        ctrls: vec![
                            RowCtrl::DynBtn(
                                brand_label_owned,
                                self.brand_focused,
                                ActionId::FocusBrandInput,
                            ),
                            RowCtrl::Btn("Reset", false, false, ActionId::ResetBrandName),
                            RowCtrl::Switch(
                                self.cursive_brand_monogram,
                                ActionId::ToggleCursiveBrand,
                            ),
                        ],
                    },
                    SettingRow {
                        title: "BLJ Tools (Native Rust Edition)",
                        desc: "100% English Windows 10/11 customization, monitoring & tweaking utility — zero ads, zero login",
                        ctrls: vec![RowCtrl::Badge("MIT Open Source", false)],
                    },
                    SettingRow {
                        title: "Start with Windows",
                        desc: "Launch BLJ Tools silently to System Tray at login & auto-apply saved settings",
                        ctrls: vec![RowCtrl::Switch(auto_on, ActionId::ToggleAutostart)],
                    },
                    SettingRow {
                        title: "Minimize to System Tray on Close",
                        desc: "Closing the window keeps background transparency & monitors running silently",
                        ctrls: vec![RowCtrl::Badge("Always Active", true)],
                    },
                    SettingRow {
                        title: "Configuration Folder",
                        desc: "%APPDATA%\\BLJ_Tools\\config.json",
                        ctrls: vec![RowCtrl::Btn(
                            "Open Folder",
                            false,
                            false,
                            ActionId::OpenConfigFolder,
                        )],
                    },
                    SettingRow {
                        title: "Emergency Reset / Quit Completely",
                        desc: "Restore stock Windows taskbar or exit BLJ Tools completely",
                        ctrls: vec![
                            RowCtrl::Btn(
                                "Restore Default Taskbar",
                                false,
                                false,
                                ActionId::RestoreTaskbar,
                            ),
                            RowCtrl::Btn(
                                "Quit BLJ Tools",
                                false,
                                true,
                                ActionId::QuitCompletely,
                            ),
                        ],
                    },
                ];
                cy = self.draw_accordion(
                    &pal,
                    &mut content_quads,
                    &mut content_texts,
                    &mut hits,
                    0,
                    content_x,
                    cy,
                    content_w,
                    clip_top,
                    clip_bot,
                    "App Settings & Diagnostics",
                    "Startup · System Tray · Config · Complete Exit",
                    &rows,
                );
            }
        }

        // Compute max_scroll_y and clamp scroll_y
        let raw_content_h = (cy + self.scroll_y) - (TOPBAR_H + 18.0);
        let avail_h = (clip_bot - clip_top - 24.0).max(100.0);
        self.max_scroll_y = (raw_content_h - avail_h + 24.0).max(0.0);
        self.scroll_y = self.scroll_y.clamp(0.0, self.max_scroll_y);

        // Scrollbar thumb on right edge when content overflows
        if self.max_scroll_y > 2.0 {
            let track_h = clip_bot - clip_top - 12.0;
            let thumb_h = ((avail_h / raw_content_h.max(1.0)) * track_h).clamp(28.0, track_h);
            let t = self.scroll_y / self.max_scroll_y;
            let thumb_y = clip_top + 6.0 + t * (track_h - thumb_h);
            content_quads.push(UiQuad::pill(
                w - 10.0,
                thumb_y,
                5.0,
                thumb_h,
                2.5,
                pal.switch_off,
                [0.0; 4],
                0.0,
                0.0,
            ));
        }

        // =========================================================================
        // B. LEFT COLLAPSIBLE SIDEBAR (All 15 CTM items — matches HTML 1:1!)
        // =========================================================================
        chrome_quads.push(UiQuad::pill(
            0.0,
            TOPBAR_H,
            SIDEBAR_W,
            clip_bot - TOPBAR_H,
            0.0,
            pal.bg_sidebar,
            pal.border,
            1.0,
            0.0,
        ));

        let sb_footer_h = 54.0;
        let sb_clip_top = TOPBAR_H + 6.0;
        let sb_clip_bot = (clip_bot - sb_footer_h).max(sb_clip_top + 60.0);
        let mut sy = TOPBAR_H + 10.0 - self.sidebar_scroll_y;

        let mut push_nav = |icon: &'static str,
                            label: &str,
                            is_sub: bool,
                            item_h: f32,
                            active: bool,
                            bold_hdr: bool,
                            chevron: Option<bool>,
                            act: ActionId| {
            let rect = [10.0, sy, SIDEBAR_W - 20.0, item_h];
            let hovered = self.cursor[0] >= rect[0]
                && self.cursor[0] <= rect[0] + rect[2]
                && self.cursor[1] >= rect[1].max(sb_clip_top)
                && self.cursor[1] <= (rect[1] + rect[3]).min(sb_clip_bot);
            if sy + item_h > sb_clip_top && sy < sb_clip_bot {
                if active || hovered {
                    chrome_quads.push(UiQuad::pill(
                        rect[0],
                        rect[1],
                        rect[2],
                        rect[3],
                        8.0,
                        if active { pal.accent_soft } else { pal.bg_input },
                        [0.0; 4],
                        0.0,
                        0.0,
                    ));
                }
                if !icon.is_empty() {
                    chrome_texts.push(TextSpec {
                        text: icon.into(),
                        left: if is_sub { rect[0] + 18.0 } else { rect[0] + 10.0 },
                        top: rect[1] + (item_h - 14.0) * 0.5,
                        max_w: 18.0,
                        max_h: 16.0,
                        clip_top: sb_clip_top,
                        clip_bottom: sb_clip_bot,
                        font_size: if is_sub { 11.8 } else { 14.2 },
                        line_height: 15.0,
                        bold: false,
                        centered: false,
                        color: if active { pal.accent_ink } else { pal.muted },
                    });
                }
                let text_x = if is_sub { 38.0 } else { 32.0 };
                chrome_texts.push(TextSpec {
                    text: label.into(),
                    left: rect[0] + text_x,
                    top: rect[1] + (item_h - 16.0) * 0.5,
                    max_w: rect[2] - text_x - 22.0,
                    max_h: 18.0,
                    clip_top: sb_clip_top,
                    clip_bottom: sb_clip_bot,
                    font_size: if is_sub { 12.3 } else { 13.0 },
                    line_height: 16.0,
                    bold: active || bold_hdr,
                    centered: false,
                    color: if active {
                        pal.accent_ink
                    } else if is_sub {
                        pal.muted
                    } else {
                        pal.ink
                    },
                });
                if let Some(exp) = chevron {
                    chrome_texts.push(TextSpec {
                        text: if exp {
                            IC_CHEVRON_DOWN.into()
                        } else {
                            IC_CHEVRON_RIGHT.into()
                        },
                        left: rect[0] + rect[2] - 22.0,
                        top: rect[1] + (item_h - 14.0) * 0.5,
                        max_w: 16.0,
                        max_h: 16.0,
                        clip_top: sb_clip_top,
                        clip_bottom: sb_clip_bot,
                        font_size: 13.5,
                        line_height: 15.0,
                        bold: false,
                        centered: true,
                        color: pal.muted,
                    });
                }
                hits.push(HitBtn {
                    rect,
                    clip_y: [sb_clip_top, sb_clip_bot],
                    action: act,
                });
            }
            sy += item_h + 2.0;
        };

        push_nav(
            IC_HOUSE,
            "Home",
            false,
            32.0,
            self.page == PageId::Home,
            false,
            None,
            ActionId::SelectPage(PageId::Home),
        );
        push_nav(
            IC_PALETTE,
            "Personalization",
            false,
            32.0,
            false,
            true,
            Some(self.pers_expanded),
            ActionId::ToggleSidebarGroup(0),
        );
        if self.pers_expanded {
            for &sub in &PageId::PERS_SUBS {
                push_nav(
                    IC_REFRESH_CW,
                    sub.label(),
                    true,
                    25.5,
                    self.page == sub,
                    false,
                    None,
                    ActionId::SelectPage(sub),
                );
            }
        }
        push_nav(
            IC_LAYOUT_GRID,
            "Live Wallpaper & Widgets",
            false,
            30.0,
            false,
            true,
            Some(self.wp_expanded),
            ActionId::ToggleSidebarGroup(1),
        );
        if self.wp_expanded {
            for &sub in &PageId::WP_SUBS {
                push_nav(
                    "",
                    sub.label(),
                    true,
                    25.5,
                    self.page == sub,
                    false,
                    None,
                    ActionId::SelectPage(sub),
                );
            }
        }
        for (ic, p) in [
            (IC_ACTIVITY, PageId::ResourceMonitor),
            (IC_SPARKLES, PageId::ZenMode),
            (IC_WRENCH, PageId::Win11Tweaks),
            (IC_INFO, PageId::About),
        ] {
            push_nav(
                ic,
                p.label(),
                false,
                30.0,
                self.page == p,
                false,
                None,
                ActionId::SelectPage(p),
            );
        }

        let sb_raw_h = (sy + self.sidebar_scroll_y) - (TOPBAR_H + 10.0);
        let sb_avail = (sb_clip_bot - sb_clip_top).max(60.0);
        self.max_sidebar_scroll_y = (sb_raw_h - sb_avail + 10.0).max(0.0);
        self.sidebar_scroll_y = self.sidebar_scroll_y.clamp(0.0, self.max_sidebar_scroll_y);

        // Sticky Sidebar Bottom Telemetry Strip
        chrome_quads.push(UiQuad::pill(
            0.0,
            sb_clip_bot,
            SIDEBAR_W,
            sb_footer_h,
            0.0,
            pal.bg_sidebar,
            pal.border,
            1.0,
            0.0,
        ));
        chrome_texts.push(TextSpec {
            text: format!(
                "CPU {:>2.0}%  ·  RAM {:>2.0}%  ·  {:.0} MB",
                self.hw_snap.cpu_percent,
                self.hw_snap.ram_percent,
                current_ram_mb()
            ),
            left: 14.0,
            top: sb_clip_bot + 8.0,
            max_w: SIDEBAR_W - 24.0,
            max_h: 16.0,
            clip_top: 0.0,
            clip_bottom: h,
            font_size: 11.2,
            line_height: 14.0,
            bold: true,
            centered: false,
            color: pal.ink,
        });
        chrome_texts.push(TextSpec {
            text: format!(
                "DL {}  ·  UL {}",
                HardwareSnapshot::format_speed(self.hw_snap.net_down_kbps),
                HardwareSnapshot::format_speed(self.hw_snap.net_up_kbps)
            ),
            left: 14.0,
            top: sb_clip_bot + 27.0,
            max_w: SIDEBAR_W - 24.0,
            max_h: 16.0,
            clip_top: 0.0,
            clip_bottom: h,
            font_size: 10.8,
            line_height: 14.0,
            bold: false,
            centered: false,
            color: pal.accent_ink,
        });

        // =========================================================================
        // C. TOP HEADER BAR (`52px` — Real App Logo + Lucide Controls + Search Box)
        // =========================================================================
        chrome_quads.push(UiQuad::pill(
            0.0, 0.0, w, TOPBAR_H, 0.0, pal.bg_app, pal.border, 1.0, 0.0,
        ));
        // Real `assets/blj_tools_256.png` logo is rendered at (14.0, 10.0, 32x32) via IconRenderer!
        let (cursive_init, brand_rest) = split_brand_header(&self.app_brand_name, self.cursive_brand_monogram);
        let text_left = if let Some(init) = cursive_init {
            let init_w = (init.chars().count() as f32 * 11.2 + 4.0).clamp(24.0, 56.0);
            chrome_texts.push(TextSpec {
                text: format!("\u{2063}{init}"),
                left: 54.0,
                top: 7.5,
                max_w: init_w + 8.0,
                max_h: 22.0,
                clip_top: 0.0,
                clip_bottom: TOPBAR_H,
                font_size: 15.0,
                line_height: 20.0,
                bold: true,
                centered: false,
                color: pal.accent_ink,
            });
            54.0 + init_w
        } else {
            54.0
        };
        chrome_texts.push(TextSpec {
            text: brand_rest,
            left: text_left,
            top: 9.0,
            max_w: (192.0 - text_left).max(40.0),
            max_h: 20.0,
            clip_top: 0.0,
            clip_bottom: TOPBAR_H,
            font_size: 15.5,
            line_height: 19.0,
            bold: true,
            centered: false,
            color: pal.ink,
        });
        chrome_texts.push(TextSpec {
            text: format!("v{} · Win11 Rust", env!("CARGO_PKG_VERSION")),
            left: 54.0,
            top: 29.0,
            max_w: 124.0,
            max_h: 15.0,
            clip_top: 0.0,
            clip_bottom: TOPBAR_H,
            font_size: 10.5,
            line_height: 13.0,
            bold: false,
            centered: false,
            color: pal.muted,
        });

        // CTM-matched History & Cloud Config vector icon buttons next to brand
        for (bx, ic, act) in [
            (178.0, IC_HISTORY, ActionId::SelectPage(PageId::About)),
            (214.0, IC_CLOUD, ActionId::OpenConfigFolder),
        ] {
            chrome_quads.push(UiQuad::pill(
                bx, 11.0, 30.0, 30.0, 8.0, pal.bg_input, pal.border, 1.0, 0.2,
            ));
            chrome_texts.push(TextSpec {
                text: ic.into(),
                left: bx,
                top: 18.0,
                max_w: 30.0,
                max_h: 16.0,
                clip_top: 0.0,
                clip_bottom: TOPBAR_H,
                font_size: 14.2,
                line_height: 16.0,
                bold: false,
                centered: true,
                color: pal.muted,
            });
            hits.push(HitBtn {
                rect: [bx, 11.0, 30.0, 30.0],
                clip_y: [0.0, TOPBAR_H],
                action: act,
            });
        }

        // Center Global Search Pill (`Search any setting...`)
        let sb_w = 290.0_f32.min((w - 530.0).max(160.0));
        let sb_x = ((w - sb_w) * 0.5).max(256.0);
        let sb_bdr = if self.search_focused || !self.search_query.is_empty() {
            pal.accent
        } else {
            pal.border
        };
        chrome_quads.push(UiQuad::pill(
            sb_x, 10.0, sb_w, 32.0, 16.0, pal.bg_input, sb_bdr, 1.0, 0.25,
        ));
        chrome_texts.push(TextSpec {
            text: IC_SEARCH.into(),
            left: sb_x + 12.0,
            top: 18.5,
            max_w: 16.0,
            max_h: 16.0,
            clip_top: 0.0,
            clip_bottom: TOPBAR_H,
            font_size: 13.5,
            line_height: 15.0,
            bold: false,
            centered: false,
            color: pal.muted,
        });
        let search_txt = if self.search_query.is_empty() {
            "Search any setting... (type to filter)".into()
        } else {
            format!("Filter: {}|", self.search_query)
        };
        chrome_texts.push(TextSpec {
            text: search_txt,
            left: sb_x + 32.0,
            top: 17.5,
            max_w: sb_w - 60.0,
            max_h: 18.0,
            clip_top: 0.0,
            clip_bottom: TOPBAR_H,
            font_size: 12.0,
            line_height: 15.0,
            bold: !self.search_query.is_empty(),
            centered: false,
            color: if self.search_query.is_empty() {
                pal.muted
            } else {
                pal.ink
            },
        });
        hits.push(HitBtn {
            rect: [sb_x, 10.0, sb_w - 30.0, 32.0],
            clip_y: [0.0, TOPBAR_H],
            action: ActionId::FocusSearch,
        });
        if !self.search_query.is_empty() {
            chrome_texts.push(TextSpec {
                text: IC_X.into(),
                left: sb_x + sb_w - 28.0,
                top: 18.5,
                max_w: 20.0,
                max_h: 16.0,
                clip_top: 0.0,
                clip_bottom: TOPBAR_H,
                font_size: 13.5,
                line_height: 15.0,
                bold: false,
                centered: true,
                color: pal.muted,
            });
            hits.push(HitBtn {
                rect: [sb_x + sb_w - 30.0, 10.0, 30.0, 32.0],
                clip_y: [0.0, TOPBAR_H],
                action: ActionId::ClearSearch,
            });
        }

        // Top-Right Controls: Logs Switch + Sun/Moon Theme Button + Settings Gear
        let gear_x = w - 44.0;
        chrome_quads.push(UiQuad::pill(
            gear_x, 11.0, 30.0, 30.0, 8.0, pal.bg_input, pal.border, 1.0, 0.2,
        ));
        chrome_texts.push(TextSpec {
            text: IC_SETTINGS.into(),
            left: gear_x,
            top: 18.0,
            max_w: 30.0,
            max_h: 16.0,
            clip_top: 0.0,
            clip_bottom: TOPBAR_H,
            font_size: 14.5,
            line_height: 16.0,
            bold: false,
            centered: true,
            color: pal.ink,
        });
        hits.push(HitBtn {
            rect: [gear_x, 11.0, 30.0, 30.0],
            clip_y: [0.0, TOPBAR_H],
            action: ActionId::SelectPage(PageId::Settings),
        });

        let th_x = gear_x - 88.0;
        chrome_quads.push(UiQuad::pill(
            th_x, 11.0, 80.0, 30.0, 8.0, pal.bg_input, pal.border, 1.0, 0.2,
        ));
        chrome_texts.push(TextSpec {
            text: if pal.light { IC_SUN.into() } else { IC_MOON.into() },
            left: th_x + 11.0,
            top: 18.5,
            max_w: 16.0,
            max_h: 16.0,
            clip_top: 0.0,
            clip_bottom: TOPBAR_H,
            font_size: 13.5,
            line_height: 15.0,
            bold: false,
            centered: false,
            color: pal.ink,
        });
        chrome_texts.push(TextSpec {
            text: if pal.light { "Light".into() } else { "Dark".into() },
            left: th_x + 31.0,
            top: 18.0,
            max_w: 44.0,
            max_h: 16.0,
            clip_top: 0.0,
            clip_bottom: TOPBAR_H,
            font_size: 11.5,
            line_height: 15.0,
            bold: true,
            centered: false,
            color: pal.ink,
        });
        hits.push(HitBtn {
            rect: [th_x, 11.0, 80.0, 30.0],
            clip_y: [0.0, TOPBAR_H],
            action: ActionId::ToggleTheme,
        });

        let log_x = th_x - 84.0;
        chrome_quads.push(UiQuad::pill(
            log_x,
            15.0,
            38.0,
            22.0,
            11.0,
            if self.logs_enabled { pal.accent } else { pal.switch_off },
            [0.0; 4],
            0.0,
            0.3,
        ));
        chrome_quads.push(UiQuad::pill(
            if self.logs_enabled { log_x + 19.0 } else { log_x + 3.0 },
            18.0,
            16.0,
            16.0,
            8.0,
            [1.0; 4],
            [0.0; 4],
            0.0,
            0.6,
        ));
        chrome_texts.push(TextSpec {
            text: "Logs".into(),
            left: log_x + 43.0,
            top: 18.5,
            max_w: 36.0,
            max_h: 16.0,
            clip_top: 0.0,
            clip_bottom: TOPBAR_H,
            font_size: 11.5,
            line_height: 15.0,
            bold: false,
            centered: false,
            color: pal.muted,
        });
        hits.push(HitBtn {
            rect: [log_x, 12.0, 76.0, 28.0],
            clip_y: [0.0, TOPBAR_H],
            action: ActionId::ToggleLogs,
        });

        // =========================================================================
        // D. BOTTOM STATUS BAR (`30px`)
        // =========================================================================
        chrome_quads.push(UiQuad::pill(
            0.0,
            clip_bot,
            w,
            FOOTER_H,
            0.0,
            pal.bg_sidebar,
            pal.border,
            1.0,
            0.0,
        ));
        let status_msg = self
            .toast
            .as_ref()
            .map(|(s, _)| {
                if self.logs_enabled {
                    format!(
                        "[LOG] {s}  |  Active Surfaces: {}  |  Idle: {}s",
                        self.surf_on.iter().filter(|&&b| b).count(),
                        system_idle_seconds()
                    )
                } else {
                    s.clone()
                }
            })
            .unwrap_or_else(|| "Ready".into());
        chrome_texts.push(TextSpec {
            text: status_msg,
            left: 16.0,
            top: clip_bot + 7.5,
            max_w: w - 32.0,
            max_h: 16.0,
            clip_top: clip_bot,
            clip_bottom: h,
            font_size: 11.2,
            line_height: 14.0,
            bold: false,
            centered: false,
            color: pal.muted,
        });

        self.hit_buttons = hits;
        content_quads.extend(chrome_quads);
        content_texts.extend(chrome_texts);
        (content_quads, content_texts)
    }

    fn render_frame(&mut self) {
        let (width, height) = match &self.gpu {
            Some(g) => (g.config.width, g.config.height),
            None => return,
        };
        let sc = self.ui_scale.max(1.0);
        let lw = ((width as f32) / sc).round().max(320.0) as u32;
        let lh = ((height as f32) / sc).round().max(240.0) as u32;
        let (quads, texts) = self.build_scene(lw, lh);
        let pal = ThemePalette::new(self.light_theme);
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
                label: Some("toolbox_frame"),
            });

        {
            let _clear = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("toolbox_clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: pal.bg_app[0] as f64,
                            g: pal.bg_app[1] as f64,
                            b: pal.bg_app[2] as f64,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
        }

        gpu.ui_quads
            .render(&mut encoder, &gpu.queue, &view, lw, lh, &quads);
        let logo_quad = [IconQuad::new(14.0, 10.0, 32.0, 1.0, gpu.logo_layer, 0.0)];
        gpu.icons
            .render(&mut encoder, &gpu.queue, &view, lw, lh, &logo_quad);
        prepare_and_render_text(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            &view,
            &mut gpu.text,
            width,
            height,
            sc,
            &texts,
        );

        gpu.queue.submit(Some(encoder.finish()));
        frame.present();
        gpu.text.atlas.trim();
        self.ui_dirty = false;
        self.last_toast_visible = self.toast.is_some();
    }
}

fn is_live_telemetry_page(page: PageId) -> bool {
    matches!(
        page,
        PageId::Home
            | PageId::ResourceMonitor
            | PageId::DesktopWidgets
            | PageId::WallpaperWidgets
            | PageId::Taskbar
    )
}

fn needs_idle_redraw(
    window_visible: bool,
    ui_dirty: bool,
    toast_changed: bool,
    page: PageId,
    logs_enabled: bool,
    live_sample_ticked: bool,
) -> bool {
    if !window_visible {
        return false;
    }
    let live_telemetry_page_ticked =
        live_sample_ticked && (is_live_telemetry_page(page) || logs_enabled);
    ui_dirty || toast_changed || live_telemetry_page_ticked
}

impl ApplicationHandler<TrayCommand> for ToolboxApp {
    fn user_event(&mut self, event_loop: &ActiveEventLoop, cmd: TrayCommand) {
        match cmd {
            TrayCommand::OpenWindow => {
                self.window_visible = true;
                self.ui_dirty = true;
                if let Some(w) = &self.window {
                    w.set_visible(true);
                    w.focus_window();
                    w.request_redraw();
                }
            }
            TrayCommand::ToggleHud => {
                self.handle_action(ActionId::ToggleTaskbarHud);
                self.ui_dirty = true;
                if self.window_visible {
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                }
            }
            TrayCommand::ToggleDesktopIcons => {
                self.handle_action(ActionId::ToggleDesktopIcons);
                self.ui_dirty = true;
                if self.window_visible {
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                }
            }
            TrayCommand::RestoreTaskbar => {
                self.handle_action(ActionId::RestoreTaskbar);
                self.ui_dirty = true;
                if self.window_visible {
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                }
            }
            TrayCommand::ExitApp => {
                if let Some(ref mut tap) = self.xaml_tap {
                    tap.restore_all_now();
                }
                self.taskbar_hud.stop();
                self.clock_widget.stop();
                self.stats_widget.stop();
                self.desktop_dbl_click.stop();
                self.zen_ctrl.exit();
                self.wallpaper.stop();
                set_keep_awake(false);
                event_loop.exit();
            }
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let mut attrs = WindowAttributes::default()
            .with_title(&format!(
                "{} — Windows Customization, Hardware Monitor & Tweaks",
                self.app_brand_name
            ))
            .with_inner_size(LogicalSize::new(1060.0, 700.0))
            .with_visible(!self.startup_silent);
        if let Some(icon) = load_window_icon() {
            attrs = attrs.with_window_icon(Some(icon));
        }
        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .expect("Failed creating BLJ Tools window"),
        );

        if let Some(mon) = window.current_monitor() {
            let mpos = mon.position();
            let msize = mon.size();
            let wsize = window.outer_size();
            let x = mpos.x + ((msize.width as i32 - wsize.width as i32) / 2).max(0);
            let y = mpos.y + ((msize.height as i32 - wsize.height as i32) / 2).max(0);
            window.set_outer_position(winit::dpi::PhysicalPosition::new(x, y));
        }

        self.ui_scale = (window.scale_factor() as f32).clamp(1.0, 3.0);
        let size = window.inner_size();
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12,
            ..Default::default()
        });
        let surface = instance
            .create_surface(window.clone())
            .expect("Failed creating toolbox surface");
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .expect("No GPU adapter found");
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("blj_toolbox_device"),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                ..Default::default()
            },
            None,
        ))
        .expect("Failed creating toolbox device");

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
            width: size.width.max(64),
            height: size.height.max(64),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 1,
        };
        surface.configure(&device, &config);

        let ui_quads = UiQuadRenderer::new(&device, format);
        let mut icons = IconRenderer::new(&device, format);
        let logo_layer = icons.upload_icon(&queue, &load_logo_rgba64());
        let text = TextState::new(&device, &queue, format, config.width, config.height);
        self.gpu = Some(GpuState {
            surface,
            device,
            queue,
            config,
            ui_quads,
            icons,
            logo_layer,
            text,
        });
        if !self.startup_silent {
            self.ui_dirty = true;
            window.request_redraw();
        }
        self.window = Some(window);
        trim_working_set();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                self.window_visible = false;
                if let Some(w) = &self.window {
                    w.set_visible(false);
                }
                trim_working_set();
            }
            WindowEvent::Resized(s) => {
                self.ui_dirty = true;
                if let Some(g) = &mut self.gpu {
                    g.config.width = s.width.max(64);
                    g.config.height = s.height.max(64);
                    g.surface.configure(&g.device, &g.config);
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.ui_dirty = true;
                self.ui_scale = (scale_factor as f32).clamp(1.0, 3.0);
                if let Some(w) = &self.window {
                    let s = w.inner_size();
                    if let Some(g) = &mut self.gpu {
                        g.config.width = s.width.max(64);
                        g.config.height = s.height.max(64);
                        g.surface.configure(&g.device, &g.config);
                    }
                    w.request_redraw();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let sc = self.ui_scale.max(1.0);
                self.cursor = [position.x as f32 / sc, position.y as f32 / sc];
                self.ui_dirty = true;
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y * 44.0,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / self.ui_scale.max(1.0),
                };
                if self.cursor[0] < SIDEBAR_W {
                    self.sidebar_scroll_y =
                        (self.sidebar_scroll_y - dy).clamp(0.0, self.max_sidebar_scroll_y);
                } else {
                    self.scroll_y = (self.scroll_y - dy).clamp(0.0, self.max_scroll_y);
                }
                self.ui_dirty = true;
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if self.brand_focused {
                    match &event.logical_key {
                        Key::Named(NamedKey::Escape) | Key::Named(NamedKey::Enter) => {
                            if self.app_brand_name.trim().is_empty() {
                                self.app_brand_name = default_brand_name();
                            }
                            self.brand_focused = false;
                            self.save_config();
                        }
                        Key::Named(NamedKey::Backspace) => {
                            self.app_brand_name.pop();
                            self.save_config();
                        }
                        Key::Named(NamedKey::Space) => {
                            if self.app_brand_name.chars().count() < 28 {
                                self.app_brand_name.push(' ');
                                self.save_config();
                            }
                        }
                        Key::Character(s) => {
                            if !s.chars().any(|c| c.is_control())
                                && self.app_brand_name.chars().count() < 28
                            {
                                self.app_brand_name.push_str(s.as_str());
                                self.save_config();
                            }
                        }
                        _ => {}
                    }
                    if let Some(w) = &self.window {
                        let title_brand = if self.app_brand_name.trim().is_empty() {
                            "BLJ Tools"
                        } else {
                            self.app_brand_name.trim()
                        };
                        w.set_title(&format!(
                            "{title_brand} — Windows Customization, Hardware Monitor & Tweaks"
                        ));
                        w.request_redraw();
                    }
                    self.ui_dirty = true;
                } else if matches!(&event.logical_key, Key::Named(NamedKey::Escape)) {
                    self.search_query.clear();
                    self.search_focused = false;
                    self.scroll_y = 0.0;
                    self.ui_dirty = true;
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                } else if self.search_focused {
                    match &event.logical_key {
                        Key::Named(NamedKey::Backspace) => {
                            self.search_query.pop();
                            self.scroll_y = 0.0;
                        }
                        Key::Named(NamedKey::Space) => {
                            self.search_query.push(' ');
                            self.scroll_y = 0.0;
                        }
                        Key::Character(s) => {
                            if !s.chars().any(|c| c.is_control()) {
                                self.search_query.push_str(s.as_str());
                                self.scroll_y = 0.0;
                            }
                        }
                        _ => {}
                    }
                    self.ui_dirty = true;
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let [mx, my] = self.cursor;
                // Iterate in reverse so top chrome buttons win over scrolled content underneath!
                if let Some(act) = self
                    .hit_buttons
                    .iter()
                    .rev()
                    .find(|b| {
                        my >= b.clip_y[0]
                            && my <= b.clip_y[1]
                            && mx >= b.rect[0]
                            && mx <= b.rect[0] + b.rect[2]
                            && my >= b.rect[1]
                            && my <= b.rect[1] + b.rect[3]
                    })
                    .map(|b| b.action)
                {
                    if act != ActionId::FocusSearch {
                        self.search_focused = false;
                    }
                    if act != ActionId::FocusBrandInput {
                        self.brand_focused = false;
                    }
                    if act == ActionId::QuitCompletely {
                        if let Some(ref mut tap) = self.xaml_tap {
                            tap.restore_all_now();
                        }
                        self.taskbar_hud.stop();
                        self.clock_widget.stop();
                        self.stats_widget.stop();
                        self.desktop_dbl_click.stop();
                        self.zen_ctrl.exit();
                        self.wallpaper.stop();
                        set_keep_awake(false);
                        event_loop.exit();
                        return;
                    }
                    self.handle_action(act);
                    self.ui_dirty = true;
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                }
            }
            WindowEvent::DroppedFile(path) => {
                let is_video = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("mp4") || e.eq_ignore_ascii_case("webm"))
                    .unwrap_or(false);
                if is_video {
                    self.page = PageId::LiveWallpaper;
                    match self.wallpaper.start_video(&path) {
                        Ok(()) => {
                            self.live_wallpaper_path = Some(path.display().to_string());
                            self.save_config();
                            self.set_toast(format!(
                                "Live Wallpaper active -> {}",
                                path.file_name().and_then(|n| n.to_str()).unwrap_or("video")
                            ));
                        }
                        Err(e) => self.set_toast(e),
                    }
                } else {
                    self.set_toast("Drop an .mp4 or .webm video file to set Live Wallpaper");
                }
                self.ui_dirty = true;
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => self.render_frame(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let interval = if self.any_surface_active() {
            Duration::from_millis(150)
        } else {
            Duration::from_millis(1000)
        };
        let next = self.last_tick + interval;
        let now = Instant::now();
        if now >= next {
            let live_sample_ticked = self.tick_background_services();
            self.last_tick = now;
            let toast_visible = self.toast.is_some();
            let toast_changed = toast_visible != self.last_toast_visible;
            self.last_toast_visible = toast_visible;
            if needs_idle_redraw(
                self.window_visible,
                self.ui_dirty,
                toast_changed,
                self.page,
                self.logs_enabled,
                live_sample_ticked,
            ) {
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(now + interval));
        } else {
            event_loop.set_control_flow(ControlFlow::WaitUntil(next));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_page_snapshot(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    ui_quads: &UiQuadRenderer,
    icons: &IconRenderer,
    logo_layer: u32,
    text: &mut TextState,
    app: &mut ToolboxApp,
    page: PageId,
    out_path: &PathBuf,
) -> Result<(), String> {
    let width = 1060;
    let height = 700;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("toolbox_snap"),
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
    app.page = page;
    app.scroll_y = 0.0;
    let (quads, texts) = app.build_scene(width, height);
    let pal = ThemePalette::new(app.light_theme);

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("toolbox_snap_enc"),
    });
    {
        let _clear = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: pal.bg_app[0] as f64,
                        g: pal.bg_app[1] as f64,
                        b: pal.bg_app[2] as f64,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
    }
    ui_quads.render(&mut encoder, queue, &view, width, height, &quads);
    let logo_quad = [IconQuad::new(14.0, 10.0, 32.0, 1.0, logo_layer, 0.0)];
    icons.render(&mut encoder, queue, &view, width, height, &logo_quad);
    prepare_and_render_text(
        device, queue, &mut encoder, &view, text, width, height, 1.0, &texts,
    );

    let pixels = readback_texture_rgba8(device, queue, &tex, width, height, encoder)?;
    if let Some(p) = out_path.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    image::save_buffer(out_path, &pixels, width, height, image::ColorType::Rgba8)
        .map_err(|e| format!("Failed saving {}: {e}", out_path.display()))?;
    println!("BLJ Tools snapshot written -> {}", out_path.display());
    Ok(())
}

fn run_headless_snapshot(out_path: &PathBuf) -> Result<(), String> {
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        compatible_surface: None,
        force_fallback_adapter: false,
    }))
    .ok_or("No GPU adapter for snapshot")?;
    let (device, queue) = pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            label: Some("toolbox_snapshot_device"),
            ..Default::default()
        },
        None,
    ))
    .map_err(|e| format!("{e}"))?;

    let format = wgpu::TextureFormat::Rgba8Unorm;
    let ui_quads = UiQuadRenderer::new(&device, format);
    let mut icons = IconRenderer::new(&device, format);
    let logo_layer = icons.upload_icon(&queue, &load_logo_rgba64());
    let mut text = TextState::new(&device, &queue, format, 1060, 700);
    let mut app = ToolboxApp::new_with_mode(true, false);
    app.light_theme = true;
    app.surf_on[0] = true;
    app.hover_anim.enabled = true;

    render_page_snapshot(
        &device, &queue, &ui_quads, &icons, logo_layer, &mut text, &mut app, PageId::Home,
        out_path,
    )?;
    let taskbar_out = out_path.with_file_name("12_toolbox_taskbar_page.png");
    render_page_snapshot(
        &device,
        &queue,
        &ui_quads,
        &icons,
        logo_layer,
        &mut text,
        &mut app,
        PageId::Taskbar,
        &taskbar_out,
    )?;
    let widgets_out = out_path.with_file_name("13_toolbox_widgets_page.png");
    render_page_snapshot(
        &device,
        &queue,
        &ui_quads,
        &icons,
        logo_layer,
        &mut text,
        &mut app,
        PageId::WallpaperWidgets,
        &widgets_out,
    )?;
    let monitor_out = out_path.with_file_name("14_toolbox_monitor_page.png");
    render_page_snapshot(
        &device,
        &queue,
        &ui_quads,
        &icons,
        logo_layer,
        &mut text,
        &mut app,
        PageId::ResourceMonitor,
        &monitor_out,
    )?;
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--snapshot") {
        let out = args
            .get(pos + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("snapshots/11_toolbox_showcase.png"));
        if let Err(e) = run_headless_snapshot(&out) {
            eprintln!("Toolbox snapshot failed: {e}");
            std::process::exit(1);
        }
        return;
    }

    let startup_silent = args.iter().any(|a| a == "--startup");
    let event_loop = EventLoop::<TrayCommand>::with_user_event()
        .build()
        .expect("Failed creating event loop");
    let proxy: EventLoopProxy<TrayCommand> = event_loop.create_proxy();
    let tray = SystemTrayHost::start(move |cmd| {
        let _ = proxy.send_event(cmd);
    });
    let mut app = ToolboxApp::new_with_mode(false, startup_silent);
    app._tray = Some(tray);
    event_loop.run_app(&mut app).expect("Event loop error");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbox_config_defaults_and_backwards_compat() {
        // Empty JSON object and legacy config missing new R3 / Follow-Up 1 fields deserialize cleanly
        let empty: ToolboxConfig = serde_json::from_str("{}").unwrap();
        assert!(empty.light_theme);
        assert!(!empty.glass_shell_enabled);
        assert!(empty.genie_animation_enabled);
        assert_eq!(empty.live_wallpaper_path, None);
        assert!(!empty.start_with_windows);
        assert!(!empty.clock_widget_enabled);
        assert!(!empty.stats_widget_enabled);

        let legacy = r#"{"light_theme": false}"#;
        let cfg: ToolboxConfig = serde_json::from_str(legacy).unwrap();
        assert!(!cfg.light_theme);
        assert!(!cfg.glass_shell_enabled);
        assert!(cfg.genie_animation_enabled);
        assert_eq!(cfg.live_wallpaper_path, None);
        assert!(!cfg.start_with_windows);
    }

    #[test]
    fn toolbox_config_round_trip_persistence() {
        let mut orig = ToolboxConfig::default();
        orig.glass_shell_enabled = true;
        orig.genie_animation_enabled = false;
        orig.live_wallpaper_path = Some(r"C:\Media\wall.mp4".to_string());
        orig.start_with_windows = true;
        orig.clock_widget_enabled = true;
        orig.clock_widget_style = 2;
        orig.stats_widget_enabled = true;
        orig.light_theme = false;

        let tmp = std::env::temp_dir().join(format!(
            "blj_toolbox_cfg_roundtrip_{}.json",
            std::process::id()
        ));
        let json = serde_json::to_string_pretty(&orig).unwrap();
        std::fs::write(&tmp, &json).unwrap();
        let read_back: ToolboxConfig =
            serde_json::from_str(&std::fs::read_to_string(&tmp).unwrap()).unwrap();
        let _ = std::fs::remove_file(&tmp);

        assert!(read_back.glass_shell_enabled);
        assert!(!read_back.genie_animation_enabled);
        assert_eq!(
            read_back.live_wallpaper_path.as_deref(),
            Some(r"C:\Media\wall.mp4")
        );
        assert!(read_back.start_with_windows);
        assert!(read_back.clock_widget_enabled);
        assert_eq!(read_back.clock_widget_style, 2);
        assert!(read_back.stats_widget_enabled);
        assert!(!read_back.light_theme);
    }

    #[test]
    fn toml_upsert_preserves_existing_keys() {
        let initial = "# BLJ Glass Shell config\n[general]\nsize = \"normal\"\n\n[look]\ntheme = \"dark\"\ngen_keep = 1\n\n[bar]\nhide = \"covered\"\npermanent_pins = [\"WhatsApp\"]\n";
        let updated = ShellConfigState::upsert_toml_key(initial, "look", "genie_animation", "false");
        assert!(updated.contains("# BLJ Glass Shell config"));
        assert!(updated.contains("size = \"normal\""));
        assert!(updated.contains("theme = \"dark\""));
        assert!(updated.contains("gen_keep = 1"));
        assert!(updated.contains("genie_animation = false"));
        assert!(updated.contains("hide = \"covered\""));
        assert!(updated.contains("permanent_pins = [\"WhatsApp\"]"));

        let updated2 = ShellConfigState::upsert_toml_key(&updated, "look", "genie_animation", "true");
        assert!(updated2.contains("genie_animation = true"));
        assert!(!updated2.contains("genie_animation = false"));

        // Creating a missing section from empty input and updating scoped duplicate keys
        let from_empty = ShellConfigState::upsert_toml_key("", "look", "genie_animation", "false");
        assert_eq!(from_empty, "[look]\ngenie_animation = false\n");

        let scoped = "[a]\nx = 1\n[b]\nx = 2\n";
        let scoped_out = ShellConfigState::upsert_toml_key(scoped, "b", "x", "9");
        assert!(scoped_out.contains("[a]\nx = 1\n"));
        assert!(scoped_out.contains("[b]\nx = 9\n"));
    }

    #[test]
    fn idle_redraw_gating_skips_static_pages_and_hidden_window() {
        let static_pages = [
            PageId::StartMenu,
            PageId::SearchCenter,
            PageId::ControlCenter,
            PageId::NotifyCenter,
            PageId::SettingsApp,
            PageId::Ime,
            PageId::Explorer,
            PageId::LiveWallpaper,
            PageId::ZenMode,
            PageId::Win11Tweaks,
            PageId::About,
            PageId::Settings,
        ];
        for page in static_pages {
            assert!(
                !needs_idle_redraw(true, false, false, page, false, true),
                "static page {page:?} must not redraw when ui_dirty == false"
            );
            assert!(
                needs_idle_redraw(true, true, false, page, false, false),
                "static page {page:?} must redraw when ui_dirty == true"
            );
            assert!(
                needs_idle_redraw(true, false, true, page, false, false),
                "static page {page:?} must redraw when toast_changed == true"
            );
            assert!(
                needs_idle_redraw(true, false, false, page, true, true),
                "static page {page:?} must redraw on telemetry tick when logs_enabled == true"
            );
        }

        let live_pages = [
            PageId::Home,
            PageId::ResourceMonitor,
            PageId::DesktopWidgets,
            PageId::WallpaperWidgets,
            PageId::Taskbar,
        ];
        for page in live_pages {
            assert!(
                needs_idle_redraw(true, false, false, page, false, true),
                "live page {page:?} must redraw when telemetry updates"
            );
            assert!(
                !needs_idle_redraw(true, false, false, page, false, false),
                "live page {page:?} must not redraw when no sample updated and ui_dirty == false"
            );
            assert!(
                !needs_idle_redraw(false, true, true, page, true, true),
                "hidden window must never request idle redraw on {page:?}"
            );
        }
    }
}
