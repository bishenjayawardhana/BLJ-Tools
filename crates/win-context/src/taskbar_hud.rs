//! CTM工具-Style Inline Color-Coded Taskbar Hardware Monitor Strip!
//! Renders a lightweight, click-through, transparent Win32 overlay positioned right on your
//! Windows taskbar (just left of the system tray), showing live color-coded stats:
//!   `13% CPU  ·  59% RAM  ·  9% GPU  ·  49°C  ·  ↑ 0.7K  ·  ↓ 1.5K`
//! Zero GPU overhead, < 1 MB RAM, 0% idle CPU, automatically cleans up on drop!

use std::mem::size_of;
use std::sync::{
    atomic::{AtomicBool, AtomicI32, AtomicU8, Ordering},
    Arc, Mutex,
};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint, FillRect,
    InvalidateRect, SelectObject, SetBkMode, SetTextColor, DT_CENTER, DT_SINGLELINE, DT_VCENTER,
    FW_SEMIBOLD, PAINTSTRUCT, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowExW, FindWindowW,
    GetSystemMetrics, GetWindowRect, PeekMessageW, RegisterClassW, SetLayeredWindowAttributes,
    SetWindowPos, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, LWA_COLORKEY,
    MSG, PM_REMOVE, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_SHOWNOACTIVATE,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    WS_POPUP,
};

use crate::hw_monitor::HardwareSnapshot;

/// Exact color-key background (`#010101` — visually invisible via `LWA_COLORKEY` so text floats crisply on taskbar!)
const COLORKEY_RGB: u32 = 0x0001_0101;

pub const HUD_CPU: u8 = 1 << 0;
pub const HUD_RAM: u8 = 1 << 1;
pub const HUD_GPU: u8 = 1 << 2;
pub const HUD_TEMP: u8 = 1 << 3;
pub const HUD_NET: u8 = 1 << 4;
pub const HUD_ALL: u8 = HUD_CPU | HUD_RAM | HUD_GPU | HUD_TEMP | HUD_NET;

pub struct TaskbarHudStrip {
    running: Arc<AtomicBool>,
    x_offset: Arc<AtomicI32>,
    metrics_mask: Arc<AtomicU8>,
    shared: Arc<Mutex<HardwareSnapshot>>,
}

impl Default for TaskbarHudStrip {
    fn default() -> Self {
        Self::new()
    }
}

impl TaskbarHudStrip {
    pub fn new() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            x_offset: Arc::new(AtomicI32::new(0)),
            metrics_mask: Arc::new(AtomicU8::new(HUD_ALL)),
            shared: Arc::new(Mutex::new(HardwareSnapshot::default())),
        }
    }

    pub fn set_metrics_mask(&self, mask: u8) {
        self.metrics_mask.store(mask.max(1), Ordering::Relaxed);
    }

    pub fn metrics_mask(&self) -> u8 {
        self.metrics_mask.load(Ordering::Relaxed)
    }

    pub fn toggle_metric(&self, bit: u8) -> u8 {
        let cur = self.metrics_mask();
        let next = if (cur & bit) != 0 {
            let cleared = cur & !bit;
            if cleared == 0 { cur } else { cleared }
        } else {
            cur | bit
        };
        self.set_metrics_mask(next);
        next
    }

    pub fn set_x_offset(&self, offset: i32) {
        self.x_offset.store(offset.clamp(-800, 400), Ordering::Relaxed);
    }

    pub fn x_offset(&self) -> i32 {
        self.x_offset.load(Ordering::Relaxed)
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    pub fn update(&self, snap: &HardwareSnapshot) {
        if let Ok(mut guard) = self.shared.lock() {
            *guard = snap.clone();
        }
    }

    pub fn start(&self) {
        if self.running.swap(true, Ordering::SeqCst) {
            return;
        }
        let running = self.running.clone();
        let x_offset = self.x_offset.clone();
        let metrics_mask = self.metrics_mask.clone();
        let shared = self.shared.clone();
        std::thread::spawn(move || {
            run_hud_window_loop(running, x_offset, metrics_mask, shared);
        });
    }

    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
    }
}

impl Drop for TaskbarHudStrip {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Clone, Copy)]
struct StackStr<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> StackStr<N> {
    const fn new() -> Self {
        Self {
            buf: [0; N],
            len: 0,
        }
    }

    fn as_str(&self) -> &str {
        // Safety: only valid UTF-8 slices are written via fmt::Write.
        unsafe { std::str::from_utf8_unchecked(&self.buf[..self.len]) }
    }
}

impl<const N: usize> std::fmt::Write for StackStr<N> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let avail = N.saturating_sub(self.len);
        let mut take = s.len().min(avail);
        while take > 0 && !s.is_char_boundary(take) {
            take -= 1;
        }
        self.buf[self.len..self.len + take].copy_from_slice(&s.as_bytes()[..take]);
        self.len += take;
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct HudSlot {
    top: StackStr<24>,
    bottom: &'static str,
    color_bgr: u32, // Win32 COLORREF is 0x00BBGGRR
}

impl HudSlot {
    const fn empty() -> Self {
        Self {
            top: StackStr::new(),
            bottom: "",
            color_bgr: 0,
        }
    }
}

fn format_hud_speed(kbps: f32, out: &mut StackStr<24>) {
    use std::fmt::Write;
    if kbps >= 1024.0 {
        let _ = write!(out, "{:.1}M", kbps / 1024.0);
    } else {
        let _ = write!(out, "{:.0}K", kbps);
    }
}

fn build_slots(s: &HardwareSnapshot, mask: u8) -> ([HudSlot; 6], usize) {
    use std::fmt::Write;

    let mut out = [HudSlot::empty(); 6];
    let mut count = 0usize;

    if (mask & HUD_CPU) != 0 {
        let mut top = StackStr::new();
        let _ = write!(top, "{:.0}%", s.cpu_percent);
        out[count] = HudSlot {
            top,
            bottom: "CPU",
            color_bgr: 0x0055_E8FF,
        };
        count += 1;
    }
    if (mask & HUD_RAM) != 0 {
        let mut top = StackStr::new();
        let _ = write!(top, "{:.0}%", s.ram_percent);
        out[count] = HudSlot {
            top,
            bottom: "RAM",
            color_bgr: 0x00D6_B8FF,
        };
        count += 1;
    }
    if (mask & HUD_GPU) != 0 {
        let mut top = StackStr::new();
        if let Some(g) = s.gpu_percent {
            let _ = write!(top, "{g:.0}%");
        } else {
            let _ = top.write_str("iGPU");
        }
        out[count] = HudSlot {
            top,
            bottom: "GPU",
            color_bgr: 0x0078_F578,
        };
        count += 1;
    }
    if (mask & HUD_TEMP) != 0 {
        let mut top = StackStr::new();
        if let Some(t) = s.gpu_temp_c {
            let _ = write!(top, "{t:.0}°C");
        } else if let Some(b) = s.battery_percent {
            let _ = write!(top, "{b}%");
        } else {
            let _ = top.write_str("AC");
        }
        let temp_lbl = if s.gpu_temp_c.is_some() { "GPU°C" } else { "BAT" };
        out[count] = HudSlot {
            top,
            bottom: temp_lbl,
            color_bgr: 0x005C_8BFF,
        };
        count += 1;
    }
    if (mask & HUD_NET) != 0 {
        let mut up = StackStr::new();
        format_hud_speed(s.net_up_kbps, &mut up);
        out[count] = HudSlot {
            top: up,
            bottom: "UP",
            color_bgr: 0x00E8_68FF,
        };
        count += 1;

        let mut down = StackStr::new();
        format_hud_speed(s.net_down_kbps, &mut down);
        out[count] = HudSlot {
            top: down,
            bottom: "DOWN",
            color_bgr: 0x0066_FFCC,
        };
        count += 1;
    }
    if count == 0 {
        let mut top = StackStr::new();
        let _ = write!(top, "{:.0}%", s.cpu_percent);
        out[0] = HudSlot {
            top,
            bottom: "CPU",
            color_bgr: 0x0055_E8FF,
        };
        count = 1;
    }
    (out, count)
}

fn hud_snap_eq(a: &HardwareSnapshot, b: &HardwareSnapshot) -> bool {
    a.cpu_percent.to_bits() == b.cpu_percent.to_bits()
        && a.ram_percent.to_bits() == b.ram_percent.to_bits()
        && a.gpu_percent.map(f32::to_bits) == b.gpu_percent.map(f32::to_bits)
        && a.gpu_temp_c.map(f32::to_bits) == b.gpu_temp_c.map(f32::to_bits)
        && a.battery_percent == b.battery_percent
        && a.net_up_kbps.to_bits() == b.net_up_kbps.to_bits()
        && a.net_down_kbps.to_bits() == b.net_down_kbps.to_bits()
}

fn encode_utf16_stack<const N: usize>(s: &str, out: &mut [u16; N]) -> usize {
    let mut len = 0usize;
    for u in s.encode_utf16() {
        if len >= N {
            break;
        }
        out[len] = u;
        len += 1;
    }
    len
}

unsafe fn compute_taskbar_strip_rect() -> (i32, i32, i32, i32) {
    let sw = GetSystemMetrics(SM_CXSCREEN);
    let sh = GetSystemMetrics(SM_CYSCREEN);
    let strip_w = 348;
    let mut strip_h = 44;
    let mut y = sh - strip_h - 2;
    let mut x = (sw - strip_w - 280).max(16);

    if let Ok(tb) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) {
        let mut tbrect = RECT::default();
        if !tb.0.is_null() && GetWindowRect(tb, &mut tbrect).is_ok() {
            let tbh = (tbrect.bottom - tbrect.top).clamp(36, 72);
            strip_h = tbh - 4;
            y = tbrect.top + 2;
            if let Ok(tray) =
                FindWindowExW(tb, HWND(std::ptr::null_mut()), w!("TrayNotifyWnd"), PCWSTR::null())
            {
                let mut tray_rect = RECT::default();
                if !tray.0.is_null() && GetWindowRect(tray, &mut tray_rect).is_ok() {
                    x = (tray_rect.left - strip_w - 10).max(16);
                }
            }
        }
    }
    (x, y, strip_w, strip_h)
}

thread_local! {
    static HUD_SNAPSHOT: std::cell::RefCell<(HardwareSnapshot, u8)> =
        std::cell::RefCell::new((HardwareSnapshot::default(), HUD_ALL));
}

unsafe extern "system" fn hud_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    const WM_PAINT: u32 = 0x000F;
    if msg == WM_PAINT {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetWindowRect(hwnd, &mut rc);
        let w = (rc.right - rc.left).max(1);
        let h = (rc.bottom - rc.top).max(1);
        let client = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };

        let bg = CreateSolidBrush(COLORREF(COLORKEY_RGB));
        FillRect(hdc, &client, bg);
        let _ = DeleteObject(bg);

        SetBkMode(hdc, TRANSPARENT);
        let font_top = CreateFontW(
            -14,
            0,
            0,
            0,
            FW_SEMIBOLD.0 as i32,
            0,
            0,
            0,
            0,
            0,
            0,
            5, // CLEARTYPE_QUALITY
            0,
            w!("Segoe UI"),
        );
        let font_bot = CreateFontW(
            -11,
            0,
            0,
            0,
            FW_SEMIBOLD.0 as i32,
            0,
            0,
            0,
            0,
            0,
            0,
            5,
            0,
            w!("Segoe UI"),
        );

        let (slots, slot_count) = HUD_SNAPSHOT.with(|c| {
            let borrow = c.borrow();
            build_slots(&borrow.0, borrow.1)
        });
        let slot_w = w / slot_count.max(1) as i32;
        let mid_y = h / 2;
        let mut top_w = [0u16; 32];
        let mut bot_w = [0u16; 16];

        for (i, slot) in slots[..slot_count].iter().enumerate() {
            let x0 = i as i32 * slot_w;
            let x1 = x0 + slot_w;
            SetTextColor(hdc, COLORREF(slot.color_bgr));

            let old = SelectObject(hdc, font_top);
            let top_len = encode_utf16_stack(slot.top.as_str(), &mut top_w);
            let mut r_top = RECT {
                left: x0,
                top: 2,
                right: x1,
                bottom: mid_y + 2,
            };
            DrawTextW(
                hdc,
                &mut top_w[..top_len],
                &mut r_top,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );

            SelectObject(hdc, font_bot);
            let bot_len = encode_utf16_stack(slot.bottom, &mut bot_w);
            let mut r_bot = RECT {
                left: x0,
                top: mid_y - 1,
                right: x1,
                bottom: h - 1,
            };
            DrawTextW(
                hdc,
                &mut bot_w[..bot_len],
                &mut r_bot,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            SelectObject(hdc, old);
        }

        let _ = DeleteObject(font_top);
        let _ = DeleteObject(font_bot);
        let _ = EndPaint(hwnd, &ps);
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn run_hud_window_loop(
    running: Arc<AtomicBool>,
    x_offset: Arc<AtomicI32>,
    metrics_mask: Arc<AtomicU8>,
    shared: Arc<Mutex<HardwareSnapshot>>,
) {
    unsafe {
        let hinst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
        let class_name = w!("BLJ_Win_TaskbarHudStrip");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(hud_wndproc),
            hInstance: hinst.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let (bx, y, w, h) = compute_taskbar_strip_rect();
        let x = (bx + x_offset.load(Ordering::Relaxed)).max(8);
        let ex_style =
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let Ok(hwnd) = CreateWindowExW(
            ex_style,
            class_name,
            w!("BLJ_Win Taskbar Monitor"),
            WS_POPUP,
            x,
            y,
            w,
            h,
            HWND(std::ptr::null_mut()),
            None,
            hinst,
            None,
        ) else {
            running.store(false, Ordering::SeqCst);
            return;
        };

        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(COLORKEY_RGB), 255, LWA_COLORKEY);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);

        let mut msg = MSG::default();
        let mut tick: u32 = 0;
        let mut prev_rect = (x, y, w, h);
        let mut prev_snap: Option<(HardwareSnapshot, u8)> = None;
        while running.load(Ordering::Relaxed) {
            while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if tick % 16 == 0 {
                let mask = metrics_mask.load(Ordering::Relaxed);
                let snap_opt = shared.lock().ok().map(|s| s.clone());
                let (nbx, ny, nw, nh) = compute_taskbar_strip_rect();
                let nx = (nbx + x_offset.load(Ordering::Relaxed)).max(8);
                let cur_rect = (nx, ny, nw, nh);

                let pos_changed = cur_rect != prev_rect;
                let size_changed = nw != prev_rect.2 || nh != prev_rect.3;
                let data_changed = match (&snap_opt, &prev_snap) {
                    (Some(cur), Some((prev, prev_mask))) => {
                        mask != *prev_mask || !hud_snap_eq(cur, prev)
                    }
                    (Some(_), None) => true,
                    (None, _) => false,
                };

                if pos_changed {
                    prev_rect = cur_rect;
                    let _ = SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        nx,
                        ny,
                        nw,
                        nh,
                        SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                }
                if data_changed {
                    if let Some(s) = snap_opt {
                        HUD_SNAPSHOT.with(|c| *c.borrow_mut() = (s.clone(), mask));
                        prev_snap = Some((s, mask));
                    }
                    let _ = InvalidateRect(hwnd, None, true);
                } else if size_changed {
                    let _ = InvalidateRect(hwnd, None, true);
                }
            }
            tick = tick.wrapping_add(1);
            std::thread::sleep(std::time::Duration::from_millis(60));
        }

        let _ = DestroyWindow(hwnd);
        let _ = size_of::<WNDCLASSW>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_slots_stack_formatting_and_fallback() {
        let snap = HardwareSnapshot {
            cpu_percent: 24.4,
            ram_percent: 61.8,
            gpu_percent: Some(12.0),
            gpu_temp_c: Some(53.0),
            net_up_kbps: 512.0,
            net_down_kbps: 2048.0,
            ..Default::default()
        };
        let (slots, count) = build_slots(&snap, HUD_ALL);
        assert_eq!(count, 6);
        assert_eq!(slots[0].top.as_str(), "24%");
        assert_eq!(slots[0].bottom, "CPU");
        assert_eq!(slots[1].top.as_str(), "62%");
        assert_eq!(slots[1].bottom, "RAM");
        assert_eq!(slots[2].top.as_str(), "12%");
        assert_eq!(slots[2].bottom, "GPU");
        assert_eq!(slots[3].top.as_str(), "53°C");
        assert_eq!(slots[3].bottom, "GPU°C");
        assert_eq!(slots[4].top.as_str(), "512K");
        assert_eq!(slots[4].bottom, "UP");
        assert_eq!(slots[5].top.as_str(), "2.0M");
        assert_eq!(slots[5].bottom, "DOWN");

        let (fallback, fb_count) = build_slots(&snap, 0);
        assert_eq!(fb_count, 1);
        assert_eq!(fallback[0].bottom, "CPU");
    }

    #[test]
    fn hud_snap_eq_detects_display_changes() {
        let a = HardwareSnapshot {
            cpu_percent: 10.0,
            ram_percent: 40.0,
            net_down_kbps: 120.0,
            ..Default::default()
        };
        let mut b = a.clone();
        assert!(hud_snap_eq(&a, &b));
        b.cpu_percent = 11.0;
        assert!(!hud_snap_eq(&a, &b));
    }
}
