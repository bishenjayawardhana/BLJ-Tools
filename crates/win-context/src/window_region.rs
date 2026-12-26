//! Hardware-level Win32 Window Region clipping (`CreateRoundRectRgn` + `CombineRgn` + `SetWindowRgn`).
//! Clips our overlay HWND to the EXACT union of active floating Liquid Glass pills
//! (Top Status Pill ∪ Spotlight Pill ∪ Floating Dock Pill ∪ Controls HUD).
//!
//! Why this is a game-changer on Windows 10 & 11:
//! - Eliminates the giant opaque/gray/white rectangular window box 100% at the OS kernel level
//! - Eliminates Windows DWM's outer rectangular drop shadow completely
//! - Makes every pixel outside the glass pills 100% natively click-through to apps underneath
//! - Works identically on DX12, Vulkan, Intel, NVIDIA, and AMD regardless of swapchain alpha mode!

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, HRGN, RGN_OR,
};

/// A rounded pill rectangle in window client physical pixels: `[x0, y0, x1, y1, corner_radius]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PillRegion {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
    pub radius: i32,
}

impl PillRegion {
    pub fn from_center_half(rect: [f32; 4], radius: f32, pad_x: f32, pad_top: f32, pad_bottom: f32) -> Option<Self> {
        if rect[2] <= 1.0 || rect[3] <= 1.0 {
            return None;
        }
        Some(Self {
            x0: (rect[0] - rect[2] - pad_x).round() as i32,
            y0: (rect[1] - rect[3] - pad_top).round() as i32,
            x1: (rect[0] + rect[2] + pad_x).round() as i32,
            y1: (rect[1] + rect[3] + pad_bottom).round() as i32,
            radius: radius.round().max(4.0) as i32,
        })
    }
}

/// Apply the exact union of rounded pill regions to `hwnd_raw` via `SetWindowRgn`.
/// Windows takes ownership of the final `HRGN` once `SetWindowRgn` succeeds.
pub fn apply_window_pill_regions(hwnd_raw: isize, pills: &[PillRegion]) {
    if hwnd_raw == 0 {
        return;
    }
    unsafe {
        if pills.is_empty() {
            let empty_rgn = CreateRectRgn(0, 0, 0, 0);
            if !empty_rgn.is_invalid() {
                let res = SetWindowRgn(HWND(hwnd_raw as *mut _), empty_rgn, true);
                if res == 0 {
                    let _ = DeleteObject(empty_rgn);
                }
            }
            return;
        }
        let mut combined: Option<HRGN> = None;
        for p in pills {
            if p.x1 <= p.x0 || p.y1 <= p.y0 {
                continue;
            }
            let diam = (p.radius * 2).max(2);
            let rgn = CreateRoundRectRgn(p.x0, p.y0, p.x1 + 1, p.y1 + 1, diam, diam);
            if rgn.is_invalid() {
                continue;
            }
            if let Some(acc) = combined {
                let _ = CombineRgn(acc, acc, rgn, RGN_OR);
                let _ = DeleteObject(rgn);
            } else {
                combined = Some(rgn);
            }
        }
        if let Some(final_rgn) = combined {
            // If SetWindowRgn succeeds (non-zero), Windows owns `final_rgn`; otherwise we free it.
            let res = SetWindowRgn(HWND(hwnd_raw as *mut _), final_rgn, true);
            if res == 0 {
                let _ = DeleteObject(final_rgn);
            }
        }
    }
}

/// Clear any custom `SetWindowRgn` clipping so the full window renders (used in `F3` synthetic backdrop mode).
pub fn clear_window_region(hwnd_raw: isize) {
    if hwnd_raw == 0 {
        return;
    }
    unsafe {
        let _ = SetWindowRgn(HWND(hwnd_raw as *mut _), HRGN::default(), true);
    }
}
