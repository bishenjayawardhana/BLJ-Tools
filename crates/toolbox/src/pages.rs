//! All 16 1:1 CTM-Matched Pages, Collapsible Sidebar Groups, Accordions & Widget Presets.

use win_context::{NativeTaskbarStyle, ShellSurface, TweakId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageId {
    Home,
    // Personalization (9 sub-pages)
    Taskbar,
    DesktopWidgets,
    StartMenu,
    SearchCenter,
    ControlCenter,
    NotifyCenter,
    SettingsApp,
    Ime,
    Explorer,
    // Live Wallpaper & Widgets (2 sub-pages)
    LiveWallpaper,
    WallpaperWidgets,
    // Standalone top-level pages
    ResourceMonitor,
    ZenMode,
    Win11Tweaks,
    About,
    Settings,
}

impl PageId {
    pub const PERS_SUBS: [Self; 9] = [
        Self::Taskbar,
        Self::DesktopWidgets,
        Self::StartMenu,
        Self::SearchCenter,
        Self::ControlCenter,
        Self::NotifyCenter,
        Self::SettingsApp,
        Self::Ime,
        Self::Explorer,
    ];

    pub const WP_SUBS: [Self; 2] = [Self::LiveWallpaper, Self::WallpaperWidgets];

    pub fn label(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Taskbar => "Taskbar",
            Self::DesktopWidgets => "Desktop Widgets",
            Self::StartMenu => "Start Menu",
            Self::SearchCenter => "Search Center",
            Self::ControlCenter => "Control Center",
            Self::NotifyCenter => "Notification Center",
            Self::SettingsApp => "Settings App",
            Self::Ime => "Microsoft IME",
            Self::Explorer => "File Explorer",
            Self::LiveWallpaper => "Live Wallpaper",
            Self::WallpaperWidgets => "Wallpaper Widgets",
            Self::ResourceMonitor => "Resource Monitor",
            Self::ZenMode => "Zen Mode (Auto-Idle)",
            Self::Win11Tweaks => "Win11 Tweaks",
            Self::About => "About",
            Self::Settings => "App Settings",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::Home => "All modules unlocked locally — 100% English, zero login walls, native Rust",
            Self::Taskbar => "Background transparency, dynamic window rules, icon alignment, system tray clock & behavior",
            Self::DesktopWidgets => "Native floating desktop overlays (Clock, System Overview HUD, Dock & Clean Desktop)",
            Self::StartMenu => "Start Menu glass transparency, tint color, layout & More Pins / Recommended controls",
            Self::SearchCenter => "Windows Search flyout background blur, acrylic glass & tint customization",
            Self::ControlCenter => "Windows 11 Quick Settings flyout glass transparency & tile accent tint",
            Self::NotifyCenter => "Notifications & Calendar flyout glass transparency and tint styling",
            Self::SettingsApp => "Windows 11 Settings app glass backdrop & Skip Home Page optimization",
            Self::Ime => "Microsoft IME candidate popup glass transparency & border tint",
            Self::Explorer => "Windows File Explorer window Acrylic/Blur backdrop & extension/hidden file controls",
            Self::LiveWallpaper => "Host looping MP4 / WebM videos behind desktop icons (WorkerW) with fullscreen auto-pause",
            Self::WallpaperWidgets => "Preset desktop widgets: Clocks, System HUDs & Quick Overlays",
            Self::ResourceMonitor => "Live hardware sensors — pin color-coded CPU, RAM, GPU & Net stats onto your taskbar",
            Self::ZenMode => "Automatically clears your desktop after N idle minutes and restores on mouse move",
            Self::Win11Tweaks => "Safe, 100% reversible Windows 10/11 system optimizations (HKCU / zero bloat)",
            Self::About => "Open-source, 100% English native Rust Windows customization & monitoring suite",
            Self::Settings => "Windows Startup, System Tray behavior, config folder & emergency taskbar reset",
        }
    }

    pub fn surface(self) -> Option<ShellSurface> {
        match self {
            Self::Taskbar => Some(ShellSurface::Taskbar),
            Self::StartMenu => Some(ShellSurface::StartMenu),
            Self::SearchCenter => Some(ShellSurface::SearchCenter),
            Self::ControlCenter => Some(ShellSurface::ControlCenter),
            Self::NotifyCenter => Some(ShellSurface::NotificationCenter),
            Self::SettingsApp => Some(ShellSurface::SettingsApp),
            Self::Ime => Some(ShellSurface::MicrosoftIme),
            Self::Explorer => Some(ShellSurface::FileExplorer),
            _ => None,
        }
    }
}

/// Curated CTM glass tint palette: `(Label, Win32 0xAABBGGRR, UI Preview RGBA)`.
pub const TINT_PALETTE: [(&str, u32, [f32; 4]); 6] = [
    ("Obsidian", 0x8818_1412, [0.09, 0.10, 0.14, 1.0]),
    ("Indigo", 0x8858_2632, [0.42, 0.34, 0.92, 1.0]),
    ("Midnight", 0x8848_2412, [0.12, 0.32, 0.62, 1.0]),
    ("Rose Tint", 0x7778_68A8, [0.88, 0.48, 0.58, 1.0]),
    ("Frost Pearl", 0x66EE_EAE6, [0.86, 0.89, 0.95, 1.0]),
    ("Crystal", 0x1410_1010, [0.25, 0.78, 0.95, 1.0]),
];

pub fn next_tint(current: u32) -> u32 {
    let pos = TINT_PALETTE
        .iter()
        .position(|&(_, v, _)| v == current)
        .unwrap_or(0);
    TINT_PALETTE[(pos + 1) % TINT_PALETTE.len()].1
}

pub fn tint_preview(current: u32) -> (&'static str, [f32; 4]) {
    TINT_PALETTE
        .iter()
        .find(|&&(_, v, _)| v == current)
        .map(|&(l, _, c)| (l, c))
        .unwrap_or(("Obsidian", [0.09, 0.10, 0.14, 1.0]))
}

pub fn cycle_non_normal_style(s: NativeTaskbarStyle) -> NativeTaskbarStyle {
    match s {
        NativeTaskbarStyle::Clear => NativeTaskbarStyle::Blur,
        NativeTaskbarStyle::Blur => NativeTaskbarStyle::Acrylic,
        NativeTaskbarStyle::Acrylic => NativeTaskbarStyle::Opaque,
        NativeTaskbarStyle::Opaque | NativeTaskbarStyle::Normal => NativeTaskbarStyle::Clear,
    }
}

pub const WIDGET_CATEGORIES: [&str; 6] = [
    "Custom",
    "Other Presets (6)",
    "Audio Spectrum (6)",
    "Preset Clocks (6)",
    "Weather (2)",
    "Resource HUDs (3)",
];

pub fn widget_presets_for_cat(cat: usize) -> &'static [(&'static str, &'static str)] {
    match cat {
        0 => &[
            ("Modern Digital Clock", "Click to toggle live Desktop Clock"),
            ("Neon Seconds Clock", "Click to activate HH:MM:SS neon clock"),
            ("Minimal Clock + Stats", "Click to activate clock + CPU/RAM bar"),
            ("System Overview HUD", "Click to toggle live 5-row System HUD"),
            ("Clean Desktop Mode", "Click to hide/show all desktop icons"),
            ("Taskbar Inline Strip", "Click to pin stats onto taskbar"),
        ],
        1 => &[
            ("Glass Time Card", "Applies Modern Digital Clock overlay"),
            ("Taskbar Sensor Strip", "Pins CPU/RAM/GPU/Net next to tray"),
            ("System Quick HUD", "Toggles floating System Overview card"),
            ("Distraction-Free Zen", "Activates clean Zen desktop mode"),
            ("Dynamic Glass Shell", "Enables per-state taskbar transparency"),
            ("Dark / Light Sync", "Toggles Windows System Dark Mode"),
        ],
        2 => &[
            ("Taskbar Live Activity", "Pins live CPU & Net throughput strip"),
            ("Neon Pulse Clock", "Activates glowing cyan seconds clock"),
            ("System Telemetry HUD", "Floating real-time resource visualizer"),
            ("Clean Wallpaper Stage", "Hides desktop icons for pure visuals"),
            ("Live Video Backdrop", "Browse MP4/WebM video wallpaper"),
            ("Minimal Stats Bar", "Clock + live CPU/RAM/Download overlay"),
        ],
        3 => &[
            ("Modern Digital 15:52", "Clean bold white digital desktop clock"),
            ("Neon Cyan 15:52:08", "Precision seconds + soft magenta date"),
            ("Minimal + Live Stats", "Time + live CPU, RAM & Download speed"),
            ("Taskbar Seconds Clock", "Enables native Win11 tray seconds"),
            ("Centered Taskbar Clock", "Pairs with centered Win11 taskbar"),
            ("Classic Left Layout", "Pairs with classic left-aligned bar"),
        ],
        4 => &[
            ("Hide Win11 Weather Ad", "Removes cluttered taskbar Widgets icon"),
            ("Clean Clock + Date", "Minimalist date & time desktop overlay"),
        ],
        _ => &[
            ("System Overview HUD", "Floating CPU · RAM · GPU · Net · Disk card"),
            ("Taskbar Inline Strip", "Color-coded 6-sensor taskbar monitor"),
            ("Clock + Live Telemetry", "Combined clock + CPU/RAM/Net widget"),
        ],
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionId {
    SelectPage(PageId),
    ToggleSidebarGroup(u8), // 0 = Personalization, 1 = Wallpaper & Widgets
    ToggleAccordion(u8),    // 0..15 per page
    FocusSearch,
    ClearSearch,
    ToggleLogs,
    ToggleTheme,
    // Per-surface Personalization (0..8)
    ToggleSurfaceOn(ShellSurface),
    CycleSurfaceStyle(ShellSurface),
    CycleSurfaceTint(ShellSurface),
    // 8 Dynamic Win11 XAML Taskbar Scenarios + Tray Overflow + Task View Bar + Hover Float
    StopTranslucentTb,
    ToggleScenarioEnabled(u8),
    CycleScenarioStyle(u8),
    CycleScenarioTint(u8),
    ToggleScenarioBorder(u8),
    ToggleTrayOverflowGlass,
    CycleTrayOverflowStyle,
    CycleTrayOverflowTint,
    ToggleTaskViewBarGlass,
    ToggleHoverAnim,
    CycleHoverAnimMode,
    CycleHoverLiftPx,
    CycleHoverScalePct,
    CycleHoverSpeedPct,
    ToggleDynamicTaskbar,
    SetAlignLeft,
    SetAlignCenter,
    ToggleAlign,
    RestoreTaskbar,
    // Desktop & Wallpaper & Widgets
    ToggleDesktopIcons,
    ToggleDoubleClickDesktop,
    PickVideoWallpaper,
    StopWallpaper,
    ToggleWallpaperAutoPause,
    ToggleClockWidget,
    CycleClockStyle,
    SetClockStyleAndStart(u8),
    ToggleStatsWidget,
    SelectWidgetCat(usize),
    ActivateWidgetPreset(usize, usize),
    RemoveAllWidgets,
    // Integrated BLJ Glass Shell (Bar, Home Pill, Start, Quick Settings, Win+V, Alt+Tab)
    LaunchGlassShell(bool), // false = Full Shell (replaces taskbar), true = --try (side-by-side)
    OpenGlassShellSettings,
    StopGlassShell,
    ShellSet(ShellSetting),
    // Resource Monitor
    ToggleTaskbarHud,
    ToggleHudMetric(u8),
    HudNudgeLeft,
    HudNudgeRight,
    // Zen Mode
    ToggleZenAuto,
    ZenMinsDec,
    ZenMinsInc,
    ToggleZenIcons,
    ToggleZenTaskbar,
    ToggleZenMinimize,
    ToggleZenSkipVideo,
    ToggleZenNow,
    // Tweaks & System
    ToggleTweak(TweakId),
    ToggleKeepAwake,
    OpenWinUpdate,
    OpenBitLocker,
    RestartExplorer,
    RestoreDefaultTweaks,
    ToggleAutostart,
    OpenConfigFolder,
    OpenTaskManager,
    LaunchFloatingDock,
    FocusBrandInput,
    ToggleCursiveBrand,
    ResetBrandName,
    QuitCompletely,
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellSetting {
    IconSizeDec,
    IconSizeInc,
    CycleEdge,
    CycleHide,
    ToggleReserveSpace,
    ToggleMagnify,
    ToggleLabels,
    ToggleMiddleClickCloses,
    ToggleAllScreens,
    ToggleFloatingPanels,
    CycleUiScale,
    CycleTheme,
    CycleGlass,
    TintDec,
    TintInc,
    CycleMotionStyle,
    CycleMotionSpeed,
    ToggleGenieAnimation,
    ToggleMarquee,
    ToggleAlbumColour,
    ToggleHwStrip,
    ToggleNetIsland,
    ToggleTrayIsland,
    ToggleAiLimits,
    CycleDiskMode,
    ToggleWinKey,
    ToggleAltTab,
    ToggleClipsKey,
    ToggleSearchAllApps,
    ToggleSearchFiles,
    ToggleSearchRecent,
    ToggleGamesStepAside,
    ToggleDnd,
    ToggleAlertsInPill,
    ToggleAlertsShots,
    ToggleAlertsCodes,
    ImportWinStart,
    CycleClock,
    CycleAppsOn,
    ToggleHomeMedia,
    ToggleHomeStash,
    ToggleHomeTodo,
    ToggleHomeNotes,
    CycleWeatherUnits,
    CycleSearchEngine,
    CycleAlertSeconds,
    ToggleMediaKeys,
    ToggleClipboardFeed,
}
