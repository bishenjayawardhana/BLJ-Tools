//! Unified, non-overlapping UI layout shared by `LiquidGlassPipeline`, `UiQuadRenderer`,
//! `IconRenderer`, `glyphon` text, and Win32 mouse hit-testing.

use crate::config::LauncherMode;

/// Fixed Spotlight metrics so glass panel, selection highlight, icons, text, and clicks never drift.
pub const SPOTLIGHT_HEADER_H: f32 = 56.0;
pub const SPOTLIGHT_ROW_H: f32 = 48.0;
pub const SPOTLIGHT_RESULTS_PAD_TOP: f32 = 4.0;
pub const SPOTLIGHT_RESULTS_PAD_BOTTOM: f32 = 8.0;
pub const SPOTLIGHT_ICON_SIZE: f32 = 30.0;

/// Top Status Pill metrics (`panel3_rect`, toggled by `F4`).
pub const TOP_BAR_TOP: f32 = 10.0;
pub const TOP_BAR_H: f32 = 30.0;

/// Optional Controls HUD metrics (`F1`), positioned cleanly below Top Status Pill.
pub const CONTROLS_HUD_TOP: f32 = 46.0;
pub const CONTROLS_HUD_H: f32 = 52.0;

/// Floating Dock metrics (`panel2_rect`) with elastic macOS-style spacing.
pub const DOCK_BOTTOM_MARGIN: f32 = 14.0;
pub const DOCK_H: f32 = 64.0;
pub const DOCK_BASE_ICON_SIZE: f32 = 44.0;
pub const DOCK_MAX_SCALE: f32 = 1.32; // 44 * 1.32 ≈ 58.1px
pub const DOCK_ICON_GAP: f32 = 12.0;
pub const DOCK_PAD_X: f32 = 16.0;
pub const MAX_DOCK_SLOTS: usize = 16;

#[derive(Debug, Clone, Copy)]
pub struct SpotlightRowRect {
    /// Highlight pill `[x, y, w, h]`
    pub pill: [f32; 4],
    /// App icon `[x, y, size, size]`
    pub icon: [f32; 4],
    /// Title text origin `[x, y, max_w]`
    pub title: [f32; 3],
    /// Subtitle text origin `[x, y, max_w]`
    pub subtitle: [f32; 3],
    /// Right-aligned Category Tag pill `[x, y, w, h]`
    pub tag_pill: [f32; 4],
}

#[derive(Debug, Clone, Copy)]
pub struct SpotlightLayout {
    /// Glass panel `[cx, cy, half_w, half_h]`
    pub panel_rect: [f32; 4],
    /// Top-left `[x, y, w, h]`
    pub bounds: [f32; 4],
    /// Search input text box `[x, y, w, h]`
    pub prompt_rect: [f32; 4],
    /// Horizontal divider `[x, y, w, h]`
    pub divider: [f32; 4],
    /// Y coordinate where row 0 begins
    pub rows_top: f32,
    /// Number of visible rows clamped to fit cleanly above Dock
    pub visible_rows: usize,
}

impl SpotlightLayout {
    pub fn row_rect(&self, index: usize) -> SpotlightRowRect {
        let pad_x = 14.0;
        let pill_x = self.bounds[0] + pad_x;
        let pill_w = (self.bounds[2] - pad_x * 2.0).max(120.0);
        let row_y = self.rows_top + (index as f32) * SPOTLIGHT_ROW_H;
        let pill = [pill_x, row_y + 2.0, pill_w, SPOTLIGHT_ROW_H - 4.0];

        let icon_x = pill_x + 10.0;
        let icon_y = row_y + (SPOTLIGHT_ROW_H - SPOTLIGHT_ICON_SIZE) * 0.5;
        let icon = [icon_x, icon_y, SPOTLIGHT_ICON_SIZE, SPOTLIGHT_ICON_SIZE];

        let tag_w = 50.0;
        let tag_h = 20.0;
        let tag_x = pill_x + pill_w - tag_w - 10.0;
        let tag_y = row_y + (SPOTLIGHT_ROW_H - tag_h) * 0.5;
        let tag_pill = [tag_x, tag_y, tag_w, tag_h];

        let text_x = icon_x + SPOTLIGHT_ICON_SIZE + 12.0;
        let text_w = (tag_x - text_x - 10.0).max(60.0);

        SpotlightRowRect {
            pill,
            icon,
            title: [text_x, row_y + 8.0, text_w],
            subtitle: [text_x, row_y + 27.5, text_w],
            tag_pill,
        }
    }

    /// True if `(x, y)` lies in the Spotlight header area (for left-drag-to-move).
    pub fn hit_header(&self, x: f32, y: f32) -> bool {
        x >= self.bounds[0]
            && x <= self.bounds[0] + self.bounds[2]
            && y >= self.bounds[1]
            && y <= self.bounds[1] + SPOTLIGHT_HEADER_H
    }

    /// Returns row index if `(x, y)` hits one of the visible result rows.
    pub fn hit_row(&self, x: f32, y: f32) -> Option<usize> {
        if self.visible_rows == 0 {
            return None;
        }
        let left = self.bounds[0] + 10.0;
        let right = self.bounds[0] + self.bounds[2] - 10.0;
        if x < left || x > right || y < self.rows_top {
            return None;
        }
        let idx = ((y - self.rows_top) / SPOTLIGHT_ROW_H) as usize;
        if idx < self.visible_rows {
            Some(idx)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DockLayout {
    /// Glass panel `[cx, cy, half_w, half_h]`
    pub panel_rect: [f32; 4],
    /// Top-left `[x, y, w, h]`
    pub bounds: [f32; 4],
    pub item_count: usize,
    /// Per-slot elastic center X coordinates
    pub slot_centers: [f32; MAX_DOCK_SLOTS],
    /// Per-slot rendered icon size (`DOCK_BASE_ICON_SIZE * scale_i`)
    pub slot_sizes: [f32; MAX_DOCK_SLOTS],
}

impl DockLayout {
    pub fn slot_center_x(&self, index: usize) -> f32 {
        if index < MAX_DOCK_SLOTS {
            self.slot_centers[index]
        } else {
            self.panel_rect[0]
        }
    }

    /// Compute the icon square `[x, y, size, size]` and active dot `[x, y, w, h]` for slot `index`
    /// given its spring-smoothed `scale` in `[1.0, DOCK_MAX_SCALE]`.
    pub fn slot_icon_rect(&self, index: usize, scale: f32) -> ([f32; 4], [f32; 4]) {
        let cx = self.slot_center_x(index);
        let size = if index < MAX_DOCK_SLOTS && self.slot_sizes[index] > 1.0 {
            self.slot_sizes[index]
        } else {
            DOCK_BASE_ICON_SIZE * scale
        };
        let eff_scale = size / DOCK_BASE_ICON_SIZE;
        let lift = (eff_scale - 1.0) * 44.0;
        let x = cx - size * 0.5;
        let y = self.panel_rect[1] - size * 0.5 - lift - 2.0;
        let dot_w = if eff_scale > 1.06 { 6.0 } else { 4.0 };
        let dot_x = cx - dot_w * 0.5;
        let dot_y = self.bounds[1] + self.bounds[3] - 8.5;
        ([x, y, size, size], [dot_x, dot_y, dot_w, 3.0])
    }

    /// Floating tooltip pill `[x, y, w, h]` positioned cleanly above the hovered Dock icon.
    pub fn tooltip_rect(&self, index: usize, scale: f32, label_len: usize) -> [f32; 4] {
        let (icon, _) = self.slot_icon_rect(index, scale);
        let cx = icon[0] + icon[2] * 0.5;
        let tip_w = ((label_len as f32) * 7.6 + 24.0).clamp(62.0, 156.0);
        let tip_h = 22.0;
        let tip_y = icon[1] - tip_h - 8.0;
        [cx - tip_w * 0.5, tip_y, tip_w, tip_h]
    }

    pub fn hit_slot(&self, x: f32, y: f32) -> Option<usize> {
        let count = self.item_count.min(MAX_DOCK_SLOTS);
        if count == 0 {
            return None;
        }
        let top = self.bounds[1] - 24.0;
        let bottom = self.bounds[1] + self.bounds[3];
        if x < self.bounds[0] || x > self.bounds[0] + self.bounds[2] || y < top || y > bottom {
            return None;
        }
        let mut best_idx = None;
        let mut best_dist = f32::MAX;
        for i in 0..count {
            let half_hit = self.slot_sizes[i] * 0.5 + DOCK_ICON_GAP * 0.5;
            let d = (x - self.slot_centers[i]).abs();
            if d <= half_hit && d < best_dist {
                best_dist = d;
                best_idx = Some(i);
            }
        }
        best_idx
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TopBarLayout {
    /// Glass panel `[cx, cy, half_w, half_h]`
    pub panel_rect: [f32; 4],
    /// Top-left `[x, y, w, h]`
    pub bounds: [f32; 4],
}

impl TopBarLayout {
    pub fn hit(&self, x: f32, y: f32) -> bool {
        x >= self.bounds[0]
            && x <= self.bounds[0] + self.bounds[2]
            && y >= self.bounds[1]
            && y <= self.bounds[1] + self.bounds[3]
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LauncherLayout {
    pub top_bar: Option<TopBarLayout>,
    pub controls_hud: Option<[f32; 4]>,
    pub spotlight: Option<SpotlightLayout>,
    pub dock: Option<DockLayout>,
    /// Panel 1 (Spotlight, or Dock in Dock-only mode) `[cx, cy, half_w, half_h]`
    pub panel1_rect: [f32; 4],
    /// Panel 2 (Dock in Both mode, else zeros) `[cx, cy, half_w, half_h]`
    pub panel2_rect: [f32; 4],
    /// Panel 3 (Top Status Pill if visible, else zeros) `[cx, cy, half_w, half_h]`
    pub panel3_rect: [f32; 4],
    /// Normalized `[x0, y0, x1, y1]` primary glass sampling region for APCA analysis
    pub apca_region: [f32; 4],
}

impl LauncherLayout {
    /// Compute the target height of the Spotlight panel for `requested_rows` clamped to fit
    /// cleanly above the Dock with zero overlap.
    pub fn target_spotlight_height(
        height: u32,
        mode: LauncherMode,
        show_top_bar: bool,
        show_controls: bool,
        requested_rows: usize,
    ) -> (f32, usize) {
        let h = height as f32;
        let spot_top = Self::spotlight_top(show_top_bar, show_controls);
        let show_dock = matches!(mode, LauncherMode::Dock | LauncherMode::Both);
        let dock_top = h - DOCK_BOTTOM_MARGIN - DOCK_H;
        // Leave 42px clearance above Dock for magnified icon lift + floating tooltip pill
        let max_bottom = if show_dock {
            (dock_top - 42.0).max(spot_top + SPOTLIGHT_HEADER_H)
        } else {
            (h - 24.0).max(spot_top + SPOTLIGHT_HEADER_H)
        };
        let avail_for_rows = (max_bottom
            - spot_top
            - SPOTLIGHT_HEADER_H
            - SPOTLIGHT_RESULTS_PAD_TOP
            - SPOTLIGHT_RESULTS_PAD_BOTTOM)
            .max(0.0);
        let max_rows = (avail_for_rows / SPOTLIGHT_ROW_H).floor() as usize;
        let visible_rows = requested_rows.min(max_rows).min(6);
        let total_h = if visible_rows == 0 {
            SPOTLIGHT_HEADER_H
        } else {
            SPOTLIGHT_HEADER_H
                + SPOTLIGHT_RESULTS_PAD_TOP
                + (visible_rows as f32) * SPOTLIGHT_ROW_H
                + SPOTLIGHT_RESULTS_PAD_BOTTOM
        };
        (total_h, visible_rows)
    }

    pub fn spotlight_top(show_top_bar: bool, show_controls: bool) -> f32 {
        if show_controls {
            CONTROLS_HUD_TOP + CONTROLS_HUD_H + 8.0 // 106.0
        } else if show_top_bar {
            TOP_BAR_TOP + TOP_BAR_H + 16.0 // 56.0
        } else {
            48.0
        }
    }

    /// Compute the complete, unified, non-overlapping layout at rest Dock scale (`1.0`).
    #[allow(clippy::too_many_arguments)]
    pub fn compute(
        width: u32,
        height: u32,
        mode: LauncherMode,
        result_rows: usize,
        dock_count: usize,
        show_top_bar: bool,
        show_controls: bool,
        animated_spot_height: Option<f32>,
    ) -> Self {
        Self::compute_with_dock_scales(
            width,
            height,
            mode,
            result_rows,
            dock_count,
            show_top_bar,
            show_controls,
            animated_spot_height,
            None,
        )
    }

    /// Compute the complete, unified, non-overlapping layout with elastic macOS Dock spacing
    /// driven by per-slot `dock_scales` (zero icon overlap, smooth glass pill widening).
    #[allow(clippy::too_many_arguments)]
    pub fn compute_with_dock_scales(
        width: u32,
        height: u32,
        mode: LauncherMode,
        result_rows: usize,
        dock_count: usize,
        show_top_bar: bool,
        show_controls: bool,
        animated_spot_height: Option<f32>,
        dock_scales: Option<&[f32]>,
    ) -> Self {
        let w = width.max(64) as f32;
        let h = height.max(64) as f32;

        // 1. Top Status Pill (`panel3_rect`)
        let top_bar = if show_top_bar {
            let tb_w = (w * 0.56).clamp(360.0, 520.0).min(w - 24.0);
            let tb_h = TOP_BAR_H;
            let cx = w * 0.5;
            let cy = TOP_BAR_TOP + tb_h * 0.5;
            Some(TopBarLayout {
                panel_rect: [cx, cy, tb_w * 0.5, tb_h * 0.5],
                bounds: [cx - tb_w * 0.5, TOP_BAR_TOP, tb_w, tb_h],
            })
        } else {
            None
        };

        // 2. Optional Controls HUD (`F1`)
        let controls_hud = if show_controls {
            let hud_w = (w - 24.0).min(880.0);
            let hud_x = (w - hud_w) * 0.5;
            Some([hud_x, CONTROLS_HUD_TOP, hud_w, CONTROLS_HUD_H])
        } else {
            None
        };

        // 3. Elastic Floating Dock (expands smoothly with magnified icon widths — zero overlap!)
        let show_dock = matches!(mode, LauncherMode::Dock | LauncherMode::Both);
        let dock = if show_dock {
            let count = dock_count.clamp(1, MAX_DOCK_SLOTS);
            let mut slot_sizes = [DOCK_BASE_ICON_SIZE; MAX_DOCK_SLOTS];
            let mut sum_sizes = 0.0_f32;
            for (i, slot_sz) in slot_sizes.iter_mut().take(count).enumerate() {
                let sc = dock_scales
                    .and_then(|s| s.get(i).copied())
                    .unwrap_or(1.0)
                    .clamp(1.0, DOCK_MAX_SCALE);
                *slot_sz = DOCK_BASE_ICON_SIZE * sc;
                sum_sizes += *slot_sz;
            }
            let total_gaps = DOCK_ICON_GAP * (count.saturating_sub(1) as f32);
            let max_dock_w = (w - 24.0).max(80.0);
            let desired_icons_w = sum_sizes + total_gaps;
            let dock_w = (desired_icons_w + DOCK_PAD_X * 2.0).min(max_dock_w);

            // If viewport is narrower than desired width, shrink proportionally so icons never clip
            let inner_avail = (dock_w - DOCK_PAD_X * 2.0).max(40.0);
            let fit_ratio = if desired_icons_w > inner_avail && desired_icons_w > 0.0 {
                inner_avail / desired_icons_w
            } else {
                1.0
            };
            let eff_gap = DOCK_ICON_GAP * fit_ratio;
            let eff_total_w = desired_icons_w * fit_ratio;

            let cx = w * 0.5;
            let mut slot_centers = [cx; MAX_DOCK_SLOTS];
            let mut cursor_x = cx - eff_total_w * 0.5;
            for i in 0..count {
                slot_sizes[i] *= fit_ratio;
                slot_centers[i] = cursor_x + slot_sizes[i] * 0.5;
                cursor_x += slot_sizes[i] + eff_gap;
            }

            let dock_top = h - DOCK_BOTTOM_MARGIN - DOCK_H;
            let cy = dock_top + DOCK_H * 0.5;
            let left = cx - dock_w * 0.5;
            Some(DockLayout {
                panel_rect: [cx, cy, dock_w * 0.5, DOCK_H * 0.5],
                bounds: [left, dock_top, dock_w, DOCK_H],
                item_count: dock_count.min(MAX_DOCK_SLOTS),
                slot_centers,
                slot_sizes,
            })
        } else {
            None
        };

        // 4. Spotlight
        let show_spotlight = matches!(mode, LauncherMode::Spotlight | LauncherMode::Both);
        let spotlight = if show_spotlight {
            let (target_h, visible_rows) = Self::target_spotlight_height(
                height,
                mode,
                show_top_bar,
                show_controls,
                result_rows,
            );
            let spot_h = animated_spot_height
                .unwrap_or(target_h)
                .max(SPOTLIGHT_HEADER_H);
            let spot_w = (w * 0.62).clamp(440.0, 620.0).min(w - 32.0);
            let spot_top = Self::spotlight_top(show_top_bar, show_controls);
            let cx = w * 0.5;
            let cy = spot_top + spot_h * 0.5;
            let left = cx - spot_w * 0.5;
            let divider_y = spot_top + SPOTLIGHT_HEADER_H;
            Some(SpotlightLayout {
                panel_rect: [cx, cy, spot_w * 0.5, spot_h * 0.5],
                bounds: [left, spot_top, spot_w, spot_h],
                prompt_rect: [left + 20.0, spot_top + 16.5, spot_w - 40.0, 30.0],
                divider: [left + 16.0, divider_y, spot_w - 32.0, 1.0],
                rows_top: divider_y + SPOTLIGHT_RESULTS_PAD_TOP,
                visible_rows,
            })
        } else {
            None
        };

        let (panel1_rect, panel2_rect) = match mode {
            LauncherMode::Spotlight => (
                spotlight.map(|s| s.panel_rect).unwrap_or([0.0; 4]),
                [0.0; 4],
            ),
            LauncherMode::Dock => (dock.map(|d| d.panel_rect).unwrap_or([0.0; 4]), [0.0; 4]),
            LauncherMode::Both => (
                spotlight.map(|s| s.panel_rect).unwrap_or([0.0; 4]),
                dock.map(|d| d.panel_rect).unwrap_or([0.0; 4]),
            ),
        };
        let panel3_rect = top_bar.map(|t| t.panel_rect).unwrap_or([0.0; 4]);

        let primary = if panel1_rect[2] > 1.0 {
            panel1_rect
        } else if panel3_rect[2] > 1.0 {
            panel3_rect
        } else {
            [w * 0.5, h * 0.5, w * 0.25, h * 0.1]
        };
        let apca_region = [
            ((primary[0] - primary[2]) / w).clamp(0.0, 1.0),
            ((primary[1] - primary[3]) / h).clamp(0.0, 1.0),
            ((primary[0] + primary[2]) / w).clamp(0.0, 1.0),
            ((primary[1] + primary[3]) / h).clamp(0.0, 1.0),
        ];

        Self {
            top_bar,
            controls_hud,
            spotlight,
            dock,
            panel1_rect,
            panel2_rect,
            panel3_rect,
            apca_region,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_never_overlaps_at_960x540_with_or_without_hud() {
        for show_controls in [false, true] {
            for rows in [0, 3, 5, 6] {
                let layout = LauncherLayout::compute(
                    960,
                    540,
                    LauncherMode::Both,
                    rows,
                    5,
                    true,
                    show_controls,
                    None,
                );
                let tb = layout.top_bar.unwrap();
                let spot = layout.spotlight.unwrap();
                let dock = layout.dock.unwrap();

                let tb_bottom = tb.bounds[1] + tb.bounds[3];
                if let Some(hud) = layout.controls_hud {
                    assert!(
                        tb_bottom < hud[1],
                        "Top bar ({tb_bottom}) must sit above Controls HUD ({})",
                        hud[1]
                    );
                    assert!(
                        hud[1] + hud[3] < spot.bounds[1],
                        "Controls HUD bottom ({}) must sit above Spotlight top ({})",
                        hud[1] + hud[3],
                        spot.bounds[1]
                    );
                } else {
                    assert!(
                        tb_bottom < spot.bounds[1],
                        "Top bar ({tb_bottom}) must sit above Spotlight ({})",
                        spot.bounds[1]
                    );
                }

                let spot_bottom = spot.bounds[1] + spot.bounds[3];
                assert!(
                    spot_bottom <= dock.bounds[1] - 20.0,
                    "Spotlight bottom ({spot_bottom}) must stay well above Dock top ({}) (show_controls={show_controls}, rows={rows})",
                    dock.bounds[1]
                );
                assert!(
                    dock.bounds[1] + dock.bounds[3] <= 540.0,
                    "Dock must stay within viewport height"
                );
            }
        }
    }

    #[test]
    fn dock_icons_are_square_squircles() {
        let rest_scales = [1.0, 1.0, 1.0, 1.0, 1.0];
        let hover_scales = [1.0, 1.16, DOCK_MAX_SCALE, 1.16, 1.0];
        let layout_rest = LauncherLayout::compute_with_dock_scales(
            960,
            540,
            LauncherMode::Both,
            0,
            5,
            true,
            false,
            None,
            Some(&rest_scales),
        );
        let layout_hover = LauncherLayout::compute_with_dock_scales(
            960,
            540,
            LauncherMode::Both,
            0,
            5,
            true,
            false,
            None,
            Some(&hover_scales),
        );
        let dock_rest = layout_rest.dock.unwrap();
        let dock_hover = layout_hover.dock.unwrap();

        let (icon_rest, _) = dock_rest.slot_icon_rect(0, 1.0);
        let (icon_hover, _) = dock_hover.slot_icon_rect(2, DOCK_MAX_SCALE);
        assert!((icon_rest[2] - icon_rest[3]).abs() < 1e-4);
        assert!((icon_rest[2] - DOCK_BASE_ICON_SIZE).abs() < 1e-4);
        assert!((icon_hover[2] - icon_hover[3]).abs() < 1e-4);
        assert!(icon_hover[2] > 56.0 && icon_hover[2] < 60.0);
        assert!(icon_hover[1] < icon_rest[1], "Hovered icon must lift upward");
        assert!(
            dock_hover.panel_rect[2] > dock_rest.panel_rect[2],
            "Dock glass pill must expand elastically when icons magnify"
        );
    }

    #[test]
    fn elastic_dock_spacing_has_zero_overlap_and_fits_inside_panel() {
        let hover_cases = [
            [DOCK_MAX_SCALE, 1.16, 1.0, 1.0, 1.0],
            [1.0, 1.16, DOCK_MAX_SCALE, 1.16, 1.0],
            [1.0, 1.0, 1.0, 1.16, DOCK_MAX_SCALE],
        ];
        for scales in hover_cases {
            let layout = LauncherLayout::compute_with_dock_scales(
                960,
                540,
                LauncherMode::Both,
                5,
                5,
                true,
                false,
                None,
                Some(&scales),
            );
            let dock = layout.dock.unwrap();
            let panel_left = dock.panel_rect[0] - dock.panel_rect[2];
            let panel_right = dock.panel_rect[0] + dock.panel_rect[2];

            let mut prev_right: Option<f32> = None;
            for (i, &sc) in scales.iter().enumerate() {
                let (rect, _) = dock.slot_icon_rect(i, sc);
                let left = rect[0];
                let right = rect[0] + rect[2];
                assert!(
                    left >= panel_left + 8.0 && right <= panel_right - 8.0,
                    "Icon {i} [{left}..{right}] must fit comfortably inside dock [{panel_left}..{panel_right}]"
                );
                if let Some(pr) = prev_right {
                    let gap = left - pr;
                    assert!(
                        gap >= 8.0,
                        "Adjacent Dock icons {i}-1 and {i} must have gap >= 8.0px, got {gap:.2}px"
                    );
                }
                prev_right = Some(right);
            }
        }
    }
}
