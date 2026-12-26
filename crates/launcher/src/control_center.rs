//! Interactive Visual Control Center for BLJ_Win.
//! Provides 1-click toggle pills for Taskbar Replacement, Dock Auto-Hide / Smart Hide,
//! Context-aware Dynamic Glass, Fullscreen Hide, Optical Presets, draggable sliders,
//! and quick suite actions — no memorized function keys required!

use glass_engine::{AdaptiveStyle, DockVisibility, GlassParams, InkPolarity, LauncherMode, UiQuad};
use glyphon::Color;

use crate::{ActiveSlider, TextSpec};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlButtonId {
    Close,
    Save,
    ModeSpotlight,
    ModeDock,
    ModeBoth,
    DockAlways,
    DockAutoHide,
    DockSmartHide,
    ToggleTaskbar,
    ToggleDynamicGlass,
    ToggleFullscreenHide,
    ToggleTopBar,
    ToggleAutostart,
    ToggleRecMode,
    PresetClear,
    PresetRegular,
    PresetFrosted,
    PresetSolid,
    OpenFiles,
    OpenTaskMgr,
    SnapScreenshot,
    Quit,
}

#[derive(Debug, Clone)]
pub struct ControlButton {
    pub id: ControlButtonId,
    pub rect: [f32; 4],
    pub label: String,
    pub active: bool,
    pub danger: bool,
}

pub struct ControlCenterLayout {
    pub bounds: [f32; 4], // [x, y, w, h]
    pub buttons: Vec<ControlButton>,
    pub slider_rects: [(ActiveSlider, [f32; 4]); 4],
}

pub struct ControlCenterState {
    pub mode: LauncherMode,
    pub dock_visibility: DockVisibility,
    pub taskbar_hidden: bool,
    pub dynamic_glass: bool,
    pub hide_in_fullscreen: bool,
    pub show_top_bar: bool,
    pub autostart_enabled: bool,
    pub rec_mode: bool,
    pub ram_mb: f64,
    pub apca_lc: f32,
}

impl ControlCenterLayout {
    pub fn compute(width: u32, height: u32, st: &ControlCenterState) -> Self {
        let panel_w = (width as f32 - 32.0).min(600.0);
        let panel_h = 330.0_f32.min(height as f32 - 120.0).max(260.0);
        let x = ((width as f32 - panel_w) * 0.5).max(16.0);
        let y = 52.0;
        let pad = 16.0;
        let inner_w = panel_w - pad * 2.0;

        let mut buttons = Vec::with_capacity(24);

        // Header action buttons (top-right): Save & Close
        buttons.push(ControlButton {
            id: ControlButtonId::Save,
            rect: [x + panel_w - 134.0, y + 12.0, 68.0, 24.0],
            label: "Save".into(),
            active: true,
            danger: false,
        });
        buttons.push(ControlButton {
            id: ControlButtonId::Close,
            rect: [x + panel_w - 58.0, y + 12.0, 42.0, 24.0],
            label: "✕".into(),
            active: false,
            danger: false,
        });

        let mut push_row = |row_y: f32, items: &[(&str, ControlButtonId, bool, bool)]| {
            let gap = 8.0;
            let n = items.len() as f32;
            let bw = (inner_w - gap * (n - 1.0)) / n;
            for (i, &(label, id, active, danger)) in items.iter().enumerate() {
                buttons.push(ControlButton {
                    id,
                    rect: [x + pad + i as f32 * (bw + gap), row_y, bw, 28.0],
                    label: label.into(),
                    active,
                    danger,
                });
            }
        };

        // Row 1: Layout Mode
        push_row(
            y + 52.0,
            &[
                (
                    "Spotlight",
                    ControlButtonId::ModeSpotlight,
                    st.mode == LauncherMode::Spotlight,
                    false,
                ),
                (
                    "Floating Dock",
                    ControlButtonId::ModeDock,
                    st.mode == LauncherMode::Dock,
                    false,
                ),
                (
                    "Both",
                    ControlButtonId::ModeBoth,
                    st.mode == LauncherMode::Both,
                    false,
                ),
            ],
        );

        // Row 2: Dock Auto-Hide & Windows Taskbar Replacement Behavior
        push_row(
            y + 92.0,
            &[
                (
                    "Always Visible",
                    ControlButtonId::DockAlways,
                    st.dock_visibility == DockVisibility::AlwaysVisible,
                    false,
                ),
                (
                    "Auto-Hide",
                    ControlButtonId::DockAutoHide,
                    st.dock_visibility == DockVisibility::AutoHide,
                    false,
                ),
                (
                    "Smart Hide",
                    ControlButtonId::DockSmartHide,
                    st.dock_visibility == DockVisibility::SmartHide,
                    false,
                ),
                (
                    if st.taskbar_hidden {
                        "Win Bar: REPLACED"
                    } else {
                        "Win Bar: SHOWN"
                    },
                    ControlButtonId::ToggleTaskbar,
                    st.taskbar_hidden,
                    false,
                ),
            ],
        );

        // Row 3: Context-aware Dynamic Glass & Shell Toggles
        push_row(
            y + 132.0,
            &[
                (
                    if st.dynamic_glass {
                        "Dynamic: ON"
                    } else {
                        "Dynamic: LOCKED"
                    },
                    ControlButtonId::ToggleDynamicGlass,
                    st.dynamic_glass,
                    false,
                ),
                (
                    if st.hide_in_fullscreen {
                        "FS Hide: ON"
                    } else {
                        "FS Hide: OFF"
                    },
                    ControlButtonId::ToggleFullscreenHide,
                    st.hide_in_fullscreen,
                    false,
                ),
                (
                    if st.show_top_bar {
                        "Top Bar: ON"
                    } else {
                        "Top Bar: OFF"
                    },
                    ControlButtonId::ToggleTopBar,
                    st.show_top_bar,
                    false,
                ),
                (
                    if st.autostart_enabled {
                        "Startup: ON"
                    } else {
                        "Startup: OFF"
                    },
                    ControlButtonId::ToggleAutostart,
                    st.autostart_enabled,
                    false,
                ),
            ],
        );

        // Row 4: Optical Glass Presets
        push_row(
            y + 172.0,
            &[
                ("Clear Glass", ControlButtonId::PresetClear, false, false),
                ("Regular", ControlButtonId::PresetRegular, false, false),
                ("Frosted Safe", ControlButtonId::PresetFrosted, false, false),
                ("Solid", ControlButtonId::PresetSolid, false, false),
            ],
        );

        // Row 5: 4 Draggable Optical Sliders
        let s_gap = 12.0;
        let sw = (inner_w - s_gap * 3.0) / 4.0;
        let sy = y + 236.0;
        let slider_rects = [
            (ActiveSlider::Ior, [x + pad, sy, sw, 16.0]),
            (ActiveSlider::Dispersion, [x + pad + (sw + s_gap), sy, sw, 16.0]),
            (ActiveSlider::Blur, [x + pad + 2.0 * (sw + s_gap), sy, sw, 16.0]),
            (ActiveSlider::Vibrancy, [x + pad + 3.0 * (sw + s_gap), sy, sw, 16.0]),
        ];

        // Row 6: Quick Suite Actions
        push_row(
            y + 278.0,
            &[
                ("BLJ_Files", ControlButtonId::OpenFiles, false, false),
                ("Task Mgr", ControlButtonId::OpenTaskMgr, false, false),
                (
                    if st.rec_mode { "Rec: ON" } else { "Rec: OFF" },
                    ControlButtonId::ToggleRecMode,
                    st.rec_mode,
                    false,
                ),
                ("Snap PNG", ControlButtonId::SnapScreenshot, false, false),
                ("Quit BLJ Tools", ControlButtonId::Quit, false, true),
            ],
        );

        Self {
            bounds: [x, y, panel_w, panel_h],
            buttons,
            slider_rects,
        }
    }

    pub fn hit_button(&self, mx: f32, my: f32) -> Option<ControlButtonId> {
        for b in &self.buttons {
            if mx >= b.rect[0]
                && mx <= b.rect[0] + b.rect[2]
                && my >= b.rect[1]
                && my <= b.rect[1] + b.rect[3]
            {
                return Some(b.id);
            }
        }
        None
    }

    pub fn hit_slider(&self, mx: f32, my: f32) -> Option<(ActiveSlider, [f32; 4])> {
        for &(s, r) in &self.slider_rects {
            if mx >= r[0] - 8.0
                && mx <= r[0] + r[2] + 8.0
                && my >= r[1] - 8.0
                && my <= r[1] + r[3] + 8.0
            {
                return Some((s, r));
            }
        }
        None
    }

    pub fn append_visuals(
        &self,
        params: &GlassParams,
        adaptive: &AdaptiveStyle,
        st: &ControlCenterState,
        quads: &mut Vec<UiQuad>,
        texts: &mut Vec<TextSpec>,
    ) {
        let is_light_ink = adaptive.polarity == InkPolarity::LightOnDark;
        let bg = if is_light_ink {
            [0.055, 0.072, 0.11, 0.90]
        } else {
            [0.95, 0.96, 0.99, 0.92]
        };
        let border = if is_light_ink {
            [1.0, 1.0, 1.0, 0.22]
        } else {
            [0.08, 0.12, 0.20, 0.22]
        };
        let ink = if is_light_ink {
            Color::rgb(244, 247, 252)
        } else {
            Color::rgb(16, 22, 32)
        };
        let muted = if is_light_ink {
            Color::rgb(164, 178, 200)
        } else {
            Color::rgb(82, 94, 114)
        };

        let [x, y, w, h] = self.bounds;
        quads.push(UiQuad::pill(x, y, w, h, 16.0, bg, border, 1.1, 0.5));

        // Title + live telemetry
        texts.push(TextSpec {
            text: format!(
                "BLJ Tools Control Center  ·  {:.0} MB RAM  ·  APCA Lc {:.0}",
                st.ram_mb, st.apca_lc
            ),
            left: x + 16.0,
            top: y + 14.0,
            max_w: w - 160.0,
            max_h: 22.0,
            font_size: 13.5,
            line_height: 18.0,
            bold: true,
            centered: false,
            color: ink,
        });

        // Buttons
        for b in &self.buttons {
            let (fill, bdr) = if b.danger {
                ([0.85, 0.22, 0.26, 0.30], [0.98, 0.40, 0.44, 0.65])
            } else if b.active {
                ([0.22, 0.64, 0.98, 0.36], [0.42, 0.84, 1.0, 0.78])
            } else if is_light_ink {
                ([1.0, 1.0, 1.0, 0.09], [1.0, 1.0, 1.0, 0.18])
            } else {
                ([0.05, 0.08, 0.14, 0.08], [0.05, 0.08, 0.14, 0.18])
            };
            quads.push(UiQuad::pill(
                b.rect[0], b.rect[1], b.rect[2], b.rect[3], 8.0, fill, bdr, 1.0, 0.5,
            ));
            texts.push(TextSpec {
                text: b.label.clone(),
                left: b.rect[0],
                top: b.rect[1] + (b.rect[3] - 16.0) * 0.5,
                max_w: b.rect[2],
                max_h: 18.0,
                font_size: 11.2,
                line_height: 15.0,
                bold: b.active || b.danger,
                centered: true,
                color: ink,
            });
        }

        // Sliders + labels
        let track_bg = if is_light_ink {
            [1.0, 1.0, 1.0, 0.18]
        } else {
            [0.05, 0.08, 0.14, 0.16]
        };
        let fill_accent = [0.32, 0.78, 1.0, 0.94];
        let knob_col = [0.98, 0.99, 1.0, 0.98];

        let labels = [
            format!("IOR: {:.2}", params.ior),
            format!("Dispersion: {:.3}", params.dispersion),
            format!("Blur: {:.2}", params.blur_strength),
            format!("Vibrancy: {:.2}", params.vibrancy),
        ];

        for ((slider, r), lbl) in self.slider_rects.iter().zip(labels.iter()) {
            let t = slider.normalized(params);
            texts.push(TextSpec {
                text: lbl.clone(),
                left: r[0],
                top: r[1] - 18.0,
                max_w: r[2],
                max_h: 16.0,
                font_size: 11.0,
                line_height: 14.0,
                bold: false,
                centered: false,
                color: muted,
            });
            let ty = r[1] + 5.0;
            quads.push(UiQuad::pill(
                r[0], ty, r[2], 6.0, 3.0, track_bg, [0.0; 4], 0.0, 0.0,
            ));
            quads.push(UiQuad::pill(
                r[0],
                ty,
                (r[2] * t).max(6.0),
                6.0,
                3.0,
                fill_accent,
                [0.0; 4],
                0.0,
                0.6,
            ));
            let kx = r[0] + r[2] * t - 7.0;
            quads.push(UiQuad::pill(
                kx,
                r[1] + 1.0,
                14.0,
                14.0,
                7.0,
                knob_col,
                [0.2, 0.65, 0.95, 0.9],
                1.2,
                1.0,
            ));
        }
    }
}
