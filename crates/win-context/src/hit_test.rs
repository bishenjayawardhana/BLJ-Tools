//! Per-pixel-region click-through subclass (`WM_NCHITTEST` -> `HTTRANSPARENT` outside glass pills).
//! Allows BLJ_Win to span the full monitor so the Top Status Pill sits at the top edge,
//! the Floating Dock sits at the bottom edge, and Spotlight floats in the center — while every
//! click outside those exact glass rectangles passes 100% straight through to Windows apps underneath!

use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, SetWindowLongPtrW, GWLP_WNDPROC, HTCLIENT, HTTRANSPARENT, WM_NCHITTEST,
    WNDPROC,
};

struct HitTestState {
    orig_proc: WNDPROC,
    /// Active interactive rectangles `[x0, y0, x1, y1]` in client physical pixels.
    rects: Mutex<Vec<[i32; 4]>>,
}

static HIT_STATE: OnceLock<HitTestState> = OnceLock::new();

/// Update the interactive client-pixel rectangles `[x0, y0, x1, y1]` that should receive mouse events.
/// Everything outside these rectangles becomes 100% click-through (`HTTRANSPARENT`).
pub fn set_interactive_hit_rects(rects: Vec<[i32; 4]>) {
    if let Some(state) = HIT_STATE.get() {
        if let Ok(mut guard) = state.rects.lock() {
            *guard = rects;
        }
    }
}

unsafe extern "system" fn hit_test_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCHITTEST {
        if let Some(state) = HIT_STATE.get() {
            // Unpack signed 16-bit screen coordinates from LPARAM
            let sx = (lparam.0 & 0xFFFF) as i16 as i32;
            let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut pt = POINT { x: sx, y: sy };
            if ScreenToClient(hwnd, &mut pt).as_bool() {
                if let Ok(rects) = state.rects.lock() {
                    if rects.is_empty() {
                        return LRESULT(HTCLIENT as isize);
                    }
                    let inside = rects
                        .iter()
                        .any(|r| pt.x >= r[0] && pt.x <= r[2] && pt.y >= r[1] && pt.y <= r[3]);
                    return LRESULT(if inside {
                        HTCLIENT as isize
                    } else {
                        HTTRANSPARENT as isize
                    });
                }
            }
        }
    }

    if let Some(state) = HIT_STATE.get() {
        CallWindowProcW(state.orig_proc, hwnd, msg, wparam, lparam)
    } else {
        LRESULT(0)
    }
}

/// Install the `WM_NCHITTEST` click-through subclass on `hwnd_raw`.
pub fn install_click_through_subclass(hwnd_raw: isize) -> Result<(), String> {
    if HIT_STATE.get().is_some() {
        return Ok(());
    }
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let prev = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, hit_test_wndproc as *const () as isize);
        if prev == 0 {
            return Err("SetWindowLongPtrW(GWLP_WNDPROC) failed".into());
        }
        let orig_proc: WNDPROC = std::mem::transmute(prev);
        let _ = HIT_STATE.set(HitTestState {
            orig_proc,
            rects: Mutex::new(Vec::new()),
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn rect_hit_test_bounds_logic() {
        let rects = [[100, 10, 400, 50], [200, 900, 800, 970]];
        let hit = |x: i32, y: i32| {
            rects
                .iter()
                .any(|r| x >= r[0] && x <= r[2] && y >= r[1] && y <= r[3])
        };
        assert!(hit(250, 30)); // inside top bar
        assert!(hit(500, 940)); // inside dock
        assert!(!hit(50, 500)); // empty desktop -> click-through!
    }
}
