pub mod glass_shell_host;
pub mod hit_test;
pub mod hw_monitor;
pub mod icons;
pub mod shell_beautify;
pub mod state_machine;
pub mod taskbar;
pub mod taskbar_hud;
pub mod telemetry;
pub mod tracker;
pub mod tray;
pub mod tweaks;
pub mod wallpaper;
pub mod widgets;
pub mod win_native;
pub mod window_region;
pub mod xaml_tap_host;
pub mod zen_mode;

pub use hit_test::{install_click_through_subclass, set_interactive_hit_rects};
pub use hw_monitor::{HardwareMonitor, HardwareSnapshot};
pub use icons::{extract_icon_rgba64, generate_procedural_icon_rgba64, resolve_executable_path};
pub use shell_beautify::{
    apply_native_taskbar_style, apply_per_surface_beautify, apply_shell_beautify,
    are_desktop_icons_visible, is_taskbar_aligned_left, reset_stuck_shell_accents,
    set_taskbar_aligned_left, toggle_desktop_icons, DesktopDoubleClickWatcher, NativeTaskbarStyle,
    ShellBeautifyTargets, ShellSurface,
};
pub use glass_shell_host::{
    acquire_host_mutex, is_glass_shell_running, launch_glass_shell, locate_glass_shell_exe,
    open_glass_shell_settings, stop_glass_shell,
};
pub use xaml_tap_host::{
    aabbggrr_to_argb, evaluate_active_scenario, is_primary_taskbar_autohide_tucked,
    is_start_menu_open, is_translucent_tb_running, query_shell_flyout_states, stop_translucent_tb,
    HoverAnimConfig, ScenarioRule, TaskbarScenario, XamlTapHost,
};
pub use state_machine::{ContextState, DesktopSignals};
pub use taskbar::{
    hide_windows_taskbar, install_taskbar_restore_ctrl_handler, restore_windows_taskbar,
};
pub use taskbar_hud::{
    TaskbarHudStrip, HUD_ALL, HUD_CPU, HUD_GPU, HUD_NET, HUD_RAM, HUD_TEMP,
};
pub use telemetry::{local_timestamp_filename, SystemTelemetry, TelemetrySampler};
pub use tracker::{
    focus_or_toggle_window, list_pinned_taskbar_apps, list_running_apps, PinnedTaskbarApp,
    RunningApp,
};
pub use tray::{SystemTrayHost, TrayCommand};
pub use tweaks::{
    read_tweak_state, restart_explorer, restore_default_tweaks, set_keep_awake, set_tweak_state,
    TweakId,
};
pub use wallpaper::{pick_video_file_dialog, LiveWallpaperHost};
pub use widgets::{ClockWidgetStyle, DesktopClockWidget, DesktopStatsWidget};
pub use zen_mode::{system_idle_seconds, ZenModeController, ZenModeSettings};
pub use win_native::{
    capture_desktop_region_rgba, copy_text_to_clipboard, current_ram_mb, cursor_screen_pos,
    exclude_window_from_capture, extend_dwm_glass_sheet, is_auto_start_enabled, launch_target,
    lock_workstation, move_to_recycle_bin, query_desktop_signals, set_auto_start,
    set_capture_exclusion, spawn_alt_space_hotkey, trim_working_set, DirectCompositionHost,
};
pub use window_region::{apply_window_pill_regions, clear_window_region, PillRegion};
