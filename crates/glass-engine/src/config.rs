use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Which launcher surface(s) are active — user has full in-app control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LauncherMode {
    /// Spotlight-style centered command bar
    Spotlight,
    /// macOS / IronBar-style floating bottom dock
    Dock,
    /// Both Spotlight bar and Floating Dock visible together
    Both,
}

impl LauncherMode {
    pub fn next(self) -> Self {
        match self {
            Self::Spotlight => Self::Dock,
            Self::Dock => Self::Both,
            Self::Both => Self::Spotlight,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Spotlight => "Spotlight Bar",
            Self::Dock => "Floating Dock",
            Self::Both => "Dual (Spotlight + Dock)",
        }
    }
}

/// Physical & aesthetic parameters for the Liquid Glass shader.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct GlassParams {
    /// Index of refraction (typical crown glass: 1.45 - 1.52)
    pub ior: f32,
    /// Cauchy chromatic dispersion strength at curved bevel edges (0.0 - 0.08)
    pub dispersion: f32,
    /// Base blur blend amount (0.0 = crystal clear lens, 1.0 = frosted)
    pub blur_strength: f32,
    /// Width of the 3D curved bevel rim in pixels
    pub bevel_width: f32,
    /// Corner radius in pixels
    pub corner_radius: f32,
    /// Vibrancy saturation boost (1.0 = neutral, 1.25 = Apple-like vivid glass)
    pub vibrancy: f32,
    /// Specular Fresnel rim highlight intensity
    pub specular_strength: f32,
    /// Optical refraction displacement multiplier (in pixels)
    pub refraction_strength: f32,
    /// Minimum APCA target contrast (60.0 = body/UI, 75.0 = crisp primary text)
    pub min_apca_lc: f32,
}

impl Default for GlassParams {
    fn default() -> Self {
        Self {
            ior: 1.48,
            dispersion: 0.028,
            blur_strength: 0.32,
            bevel_width: 26.0,
            corner_radius: 28.0,
            vibrancy: 1.24,
            specular_strength: 0.72,
            refraction_strength: 22.0,
            min_apca_lc: 65.0,
        }
    }
}

impl GlassParams {
    pub fn desktop_clear() -> Self {
        Self {
            blur_strength: 0.22,
            refraction_strength: 26.0,
            dispersion: 0.032,
            ..Self::default()
        }
    }

    pub fn floating_regular() -> Self {
        Self::default()
    }

    pub fn maximized_safe() -> Self {
        Self {
            blur_strength: 0.78,
            refraction_strength: 12.0,
            dispersion: 0.012,
            min_apca_lc: 72.0,
            ..Self::default()
        }
    }

    pub fn accessibility_solid() -> Self {
        Self {
            ior: 1.0,
            dispersion: 0.0,
            blur_strength: 1.0,
            refraction_strength: 0.0,
            specular_strength: 0.2,
            min_apca_lc: 80.0,
            ..Self::default()
        }
    }
}

/// Optional paths to modular companion apps (RustyFiles, Argus, Filee).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CompanionPaths {
    pub rustyfiles_path: Option<String>,
    pub argus_path: Option<String>,
    pub filee_cli_path: Option<String>,
}

/// Pinned dock item rendered on the Floating Dock.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockItem {
    pub label: String,
    pub action: String,
}

/// Taskbar / Dock visibility & auto-hide behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DockVisibility {
    /// Always visible at the bottom edge (except fullscreen if hide_in_fullscreen is enabled)
    AlwaysVisible,
    /// Automatically slides off-screen until the mouse touches the bottom edge
    AutoHide,
    /// Stays visible on Desktop/Floating windows; auto-hides when a window is maximized (Intellihide)
    SmartHide,
}

impl Default for DockVisibility {
    fn default() -> Self {
        Self::AlwaysVisible
    }
}

impl DockVisibility {
    pub fn label(self) -> &'static str {
        match self {
            Self::AlwaysVisible => "Always Visible",
            Self::AutoHide => "Auto-Hide",
            Self::SmartHide => "Smart Hide",
        }
    }
}

fn default_true() -> bool {
    true
}

/// Full user-controllable configuration persisted at `%APPDATA%\BLJ_Win\config.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub mode: LauncherMode,
    pub glass: GlassParams,
    pub companions: CompanionPaths,
    pub dock_items: Vec<DockItem>,
    /// Seamlessly replace the native Windows taskbar on launch (auto-hides on start, restores on exit)
    #[serde(default = "default_true")]
    pub replace_taskbar: bool,
    /// Dock visibility mode: AlwaysVisible, AutoHide, or SmartHide (Intellihide on maximized windows)
    #[serde(default)]
    pub dock_visibility: DockVisibility,
    /// Context-aware automatic glass adaptation per window state (Desktop Clear -> Maximized Frosted)
    #[serde(default = "default_true")]
    pub dynamic_glass: bool,
    /// Automatically hide Dock & Top Status Pill during fullscreen games/videos
    #[serde(default = "default_true")]
    pub hide_in_fullscreen: bool,
    /// Show the Top Status Pill (Clock, CPU, RAM, Battery)
    #[serde(default = "default_true")]
    pub show_top_bar: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            mode: LauncherMode::Both,
            glass: GlassParams::desktop_clear(),
            companions: CompanionPaths::default(),
            dock_items: vec![
                DockItem { label: "Files".into(), action: "explorer.exe".into() },
                DockItem { label: "Browser".into(), action: "https://google.com".into() },
                DockItem { label: "Terminal".into(), action: "wt.exe".into() },
                DockItem { label: "TaskMgr".into(), action: "taskmgr.exe".into() },
                DockItem { label: "Controls".into(), action: "cmd:toggle_controls".into() },
            ],
            replace_taskbar: true,
            dock_visibility: DockVisibility::AlwaysVisible,
            dynamic_glass: true,
            hide_in_fullscreen: true,
            show_top_bar: true,
        }
    }
}

impl AppConfig {
    pub fn config_path() -> PathBuf {
        let base = std::env::var("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        base.join("BLJ_Win").join("config.json")
    }

    pub fn load_or_default() -> Self {
        let path = Self::config_path();
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Ok(cfg) = serde_json::from_str::<Self>(&text) {
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self) -> Result<PathBuf, String> {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create config dir: {e}"))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Failed to serialize config: {e}"))?;
        std::fs::write(&path, json).map_err(|e| format!("Failed to write config: {e}"))?;
        Ok(path)
    }
}
