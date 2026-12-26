pub mod apca;
pub mod backdrop;
pub mod config;
pub mod icon_renderer;
pub mod layout;
pub mod renderer;
pub mod spring;
pub mod ui_renderer;

pub use apca::{
    analyze_backdrop_region, apca_contrast, AdaptiveContrastSolver, AdaptiveStyle, BackdropStats,
    InkPolarity,
};
pub use backdrop::SyntheticBackdrop;
pub use config::{AppConfig, CompanionPaths, DockItem, DockVisibility, GlassParams, LauncherMode};
pub use icon_renderer::{IconQuad, IconRenderer, ICON_TEX_SIZE, MAX_ICON_LAYERS};
pub use layout::{
    DockLayout, LauncherLayout, SpotlightLayout, SpotlightRowRect, TopBarLayout,
    DOCK_BASE_ICON_SIZE, DOCK_MAX_SCALE, SPOTLIGHT_HEADER_H, SPOTLIGHT_ICON_SIZE, SPOTLIGHT_ROW_H,
};
pub use renderer::{
    panel_rects, panel_rects_with_results, readback_texture_rgba8, render_headless_snapshot,
    render_headless_snapshot_ex, render_headless_snapshot_with_ui, LiquidGlassPipeline,
};
pub use spring::Spring;
pub use ui_renderer::{dock_hover_scale, UiQuad, UiQuadRenderer};
