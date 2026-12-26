//! Native Desktop Clock & System Telemetry Widgets.
//! Rendered with Win32 `UpdateLayeredWindow` + 32-bit premultiplied ARGB DIBSection + GDI+ (`gdiplus.dll`)
//! for silky anti-aliased frosted glassmorphism, zero `LWA_COLORKEY` jaggies, and interactive controls:
//!   - Drag anywhere on the card to reposition on the desktop
//!   - Hover to reveal subtle glass action pills (Close `×`, and Style cycle `◐` on the clock)
//!   - `DesktopClockWidget` styles:
//!       0: Modern Digital (`15:52` + `Wed, Dec 23`)
//!       1: Neon Seconds (`15:52:08` + date)
//!       2: Minimal Stats (`15:52` + live `CPU · RAM · Net`)

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::{
    atomic::{AtomicBool, AtomicU8, Ordering},
    Arc, Mutex,
};

use windows::core::{s, w, PCSTR, PCWSTR};
use windows::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_DISALLOW_PEEK, DWMWA_EXCLUDED_FROM_PEEK,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP,
    HDC, HGDIOBJ,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumWindows,
    FindWindowExW, FindWindowW, GetClassNameW, GetSystemMetrics, GetWindow, GetWindowLongPtrW,
    IsIconic, IsWindowVisible, LoadCursorW, PeekMessageW, PostMessageW, RegisterClassW,
    SendMessageW, SetCursor, SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage,
    UpdateLayeredWindow, CS_HREDRAW, CS_VREDRAW, GWLP_HWNDPARENT, GW_HWNDPREV, HTCAPTION,
    HWND_TOP, IDC_ARROW, IDC_HAND, MA_NOACTIVATE, MSG, PM_REMOVE, SET_WINDOW_POS_FLAGS,
    SM_CXSCREEN, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_RESTORE,
    SW_SHOWNOACTIVATE, ULW_ALPHA, WINDOWPOS, WM_CLOSE, WM_DISPLAYCHANGE, WM_LBUTTONDOWN,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_NCLBUTTONDOWN, WM_SETCURSOR, WM_SETTINGCHANGE,
    WM_SHOWWINDOW, WM_SYSCOMMAND, WM_WINDOWPOSCHANGING, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::hw_monitor::HardwareSnapshot;

// ============================================================================
// Public API (kept 100% compatible with `crates/toolbox`)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockWidgetStyle {
    ModernDigital = 0,
    NeonSeconds = 1,
    MinimalStats = 2,
}

impl ClockWidgetStyle {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::NeonSeconds,
            2 => Self::MinimalStats,
            _ => Self::ModernDigital,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::ModernDigital => Self::NeonSeconds,
            Self::NeonSeconds => Self::MinimalStats,
            Self::MinimalStats => Self::ModernDigital,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ModernDigital => "Modern Digital",
            Self::NeonSeconds => "Neon Seconds",
            Self::MinimalStats => "Minimal + Stats",
        }
    }

    fn short_pill_label(self) -> &'static str {
        match self {
            Self::ModernDigital => "◐ Digital",
            Self::NeonSeconds => "◐ Neon",
            Self::MinimalStats => "◐ Stats",
        }
    }
}

pub struct DesktopClockWidget {
    running: Arc<AtomicBool>,
    user_closed: Arc<AtomicBool>,
    style: Arc<AtomicU8>,
    stats: Arc<Mutex<HardwareSnapshot>>,
}

impl Default for DesktopClockWidget {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopClockWidget {
    pub fn new() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            user_closed: Arc::new(AtomicBool::new(false)),
            style: Arc::new(AtomicU8::new(0)),
            stats: Arc::new(Mutex::new(HardwareSnapshot::default())),
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    pub fn style(&self) -> ClockWidgetStyle {
        ClockWidgetStyle::from_u8(self.style.load(Ordering::Relaxed))
    }

    pub fn set_style(&self, s: ClockWidgetStyle) {
        self.style.store(s as u8, Ordering::Relaxed);
    }

    pub fn update_stats(&self, snap: &HardwareSnapshot) {
        if let Ok(mut g) = self.stats.lock() {
            *g = snap.clone();
        }
    }

    pub fn start(&self) {
        if self.running.swap(true, Ordering::SeqCst) {
            return;
        }
        self.user_closed.store(false, Ordering::SeqCst);
        let running = self.running.clone();
        let user_closed = self.user_closed.clone();
        let style = self.style.clone();
        let stats = self.stats.clone();
        std::thread::spawn(move || {
            run_clock_loop(running, user_closed, style, stats);
        });
    }

    pub fn stop(&self) {
        self.user_closed.store(true, Ordering::SeqCst);
        self.running.store(false, Ordering::SeqCst);
    }
}

impl Drop for DesktopClockWidget {
    fn drop(&mut self) {
        self.stop();
    }
}

/// CTM-Style Big Floating Desktop System Overview Widget (CPU · RAM · GPU · Net · Disk · Battery).
pub struct DesktopStatsWidget {
    running: Arc<AtomicBool>,
    user_closed: Arc<AtomicBool>,
    stats: Arc<Mutex<HardwareSnapshot>>,
}

impl Default for DesktopStatsWidget {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopStatsWidget {
    pub fn new() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            user_closed: Arc::new(AtomicBool::new(false)),
            stats: Arc::new(Mutex::new(HardwareSnapshot::default())),
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    pub fn update_stats(&self, snap: &HardwareSnapshot) {
        if let Ok(mut g) = self.stats.lock() {
            *g = snap.clone();
        }
    }

    pub fn start(&self) {
        if self.running.swap(true, Ordering::SeqCst) {
            return;
        }
        self.user_closed.store(false, Ordering::SeqCst);
        let running = self.running.clone();
        let user_closed = self.user_closed.clone();
        let stats = self.stats.clone();
        std::thread::spawn(move || {
            run_stats_widget_loop(running, user_closed, stats);
        });
    }

    pub fn stop(&self) {
        self.user_closed.store(true, Ordering::SeqCst);
        self.running.store(false, Ordering::SeqCst);
    }
}

impl Drop for DesktopStatsWidget {
    fn drop(&mut self) {
        self.stop();
    }
}

// ============================================================================
// GDI+ Flat API FFI & RAII Helpers
// ============================================================================

#[allow(non_snake_case)]
mod gdip {
    use super::*;

    #[repr(C)]
    pub struct GdiplusStartupInput {
        pub gdiplus_version: u32,
        pub debug_event_callback: usize,
        pub suppress_background_thread: i32,
        pub suppress_external_codecs: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct GpRectF {
        pub x: f32,
        pub y: f32,
        pub width: f32,
        pub height: f32,
    }

    const SMOOTHING_MODE_ANTI_ALIAS: i32 = 4;
    const PIXEL_OFFSET_MODE_HALF: i32 = 4;
    const COMPOSITING_QUALITY_HIGH: i32 = 2;
    const TEXT_HINT_ANTI_ALIAS_GRID_FIT: i32 = 4;
    const UNIT_PIXEL: i32 = 2;
    const LINEAR_GRADIENT_VERTICAL: i32 = 1;
    const LINEAR_GRADIENT_HORIZONTAL: i32 = 0;
    const WRAP_MODE_TILE_FLIP_XY: i32 = 3;

    struct GdipFns {
        startup: unsafe extern "system" fn(*mut usize, *const GdiplusStartupInput, *mut c_void) -> i32,
        shutdown: unsafe extern "system" fn(usize),
        create_from_hdc: unsafe extern "system" fn(HDC, *mut *mut c_void) -> i32,
        delete_graphics: unsafe extern "system" fn(*mut c_void) -> i32,
        set_smoothing_mode: unsafe extern "system" fn(*mut c_void, i32) -> i32,
        set_pixel_offset_mode: unsafe extern "system" fn(*mut c_void, i32) -> i32,
        set_compositing_quality: unsafe extern "system" fn(*mut c_void, i32) -> i32,
        set_text_rendering_hint: unsafe extern "system" fn(*mut c_void, i32) -> i32,
        create_path: unsafe extern "system" fn(i32, *mut *mut c_void) -> i32,
        delete_path: unsafe extern "system" fn(*mut c_void) -> i32,
        add_path_arc: unsafe extern "system" fn(*mut c_void, f32, f32, f32, f32, f32, f32) -> i32,
        close_path_figure: unsafe extern "system" fn(*mut c_void) -> i32,
        create_solid_fill: unsafe extern "system" fn(u32, *mut *mut c_void) -> i32,
        create_line_brush_from_rect: unsafe extern "system" fn(
            *const GpRectF,
            u32,
            u32,
            i32,
            i32,
            *mut *mut c_void,
        ) -> i32,
        delete_brush: unsafe extern "system" fn(*mut c_void) -> i32,
        create_pen1: unsafe extern "system" fn(u32, f32, i32, *mut *mut c_void) -> i32,
        delete_pen: unsafe extern "system" fn(*mut c_void) -> i32,
        fill_path: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> i32,
        draw_path: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> i32,
        create_font_family_from_name: unsafe extern "system" fn(
            *const u16,
            *mut c_void,
            *mut *mut c_void,
        ) -> i32,
        delete_font_family: unsafe extern "system" fn(*mut c_void) -> i32,
        create_font: unsafe extern "system" fn(
            *const c_void,
            f32,
            i32,
            i32,
            *mut *mut c_void,
        ) -> i32,
        delete_font: unsafe extern "system" fn(*mut c_void) -> i32,
        create_string_format: unsafe extern "system" fn(i32, u16, *mut *mut c_void) -> i32,
        delete_string_format: unsafe extern "system" fn(*mut c_void) -> i32,
        set_string_format_align: unsafe extern "system" fn(*mut c_void, i32) -> i32,
        set_string_format_line_align: unsafe extern "system" fn(*mut c_void, i32) -> i32,
        draw_string: unsafe extern "system" fn(
            *mut c_void,
            *const u16,
            i32,
            *const c_void,
            *const GpRectF,
            *const c_void,
            *const c_void,
        ) -> i32,
    }

    static GDIP: std::sync::OnceLock<Option<GdipFns>> = std::sync::OnceLock::new();

    unsafe fn load_sym<T: Copy>(h: windows::Win32::Foundation::HMODULE, name: PCSTR) -> Option<T> {
        let p = GetProcAddress(h, name)?;
        Some(std::mem::transmute_copy(&p))
    }

    fn gdip_fns() -> Option<&'static GdipFns> {
        GDIP.get_or_init(|| unsafe {
            let h = LoadLibraryW(w!("gdiplus.dll")).ok()?;
            Some(GdipFns {
                startup: load_sym(h, s!("GdiplusStartup"))?,
                shutdown: load_sym(h, s!("GdiplusShutdown"))?,
                create_from_hdc: load_sym(h, s!("GdipCreateFromHDC"))?,
                delete_graphics: load_sym(h, s!("GdipDeleteGraphics"))?,
                set_smoothing_mode: load_sym(h, s!("GdipSetSmoothingMode"))?,
                set_pixel_offset_mode: load_sym(h, s!("GdipSetPixelOffsetMode"))?,
                set_compositing_quality: load_sym(h, s!("GdipSetCompositingQuality"))?,
                set_text_rendering_hint: load_sym(h, s!("GdipSetTextRenderingHint"))?,
                create_path: load_sym(h, s!("GdipCreatePath"))?,
                delete_path: load_sym(h, s!("GdipDeletePath"))?,
                add_path_arc: load_sym(h, s!("GdipAddPathArc"))?,
                close_path_figure: load_sym(h, s!("GdipClosePathFigure"))?,
                create_solid_fill: load_sym(h, s!("GdipCreateSolidFill"))?,
                create_line_brush_from_rect: load_sym(h, s!("GdipCreateLineBrushFromRect"))?,
                delete_brush: load_sym(h, s!("GdipDeleteBrush"))?,
                create_pen1: load_sym(h, s!("GdipCreatePen1"))?,
                delete_pen: load_sym(h, s!("GdipDeletePen"))?,
                fill_path: load_sym(h, s!("GdipFillPath"))?,
                draw_path: load_sym(h, s!("GdipDrawPath"))?,
                create_font_family_from_name: load_sym(h, s!("GdipCreateFontFamilyFromName"))?,
                delete_font_family: load_sym(h, s!("GdipDeleteFontFamily"))?,
                create_font: load_sym(h, s!("GdipCreateFont"))?,
                delete_font: load_sym(h, s!("GdipDeleteFont"))?,
                create_string_format: load_sym(h, s!("GdipCreateStringFormat"))?,
                delete_string_format: load_sym(h, s!("GdipDeleteStringFormat"))?,
                set_string_format_align: load_sym(h, s!("GdipSetStringFormatAlign"))?,
                set_string_format_line_align: load_sym(h, s!("GdipSetStringFormatLineAlign"))?,
                draw_string: load_sym(h, s!("GdipDrawString"))?,
            })
        })
        .as_ref()
    }

    unsafe fn GdiplusStartup(token: *mut usize, input: *const GdiplusStartupInput, output: *mut c_void) -> i32 {
        match gdip_fns() { Some(f) => (f.startup)(token, input, output), None => -1 }
    }
    unsafe fn GdiplusShutdown(token: usize) {
        if let Some(f) = gdip_fns() { (f.shutdown)(token); }
    }
    unsafe fn GdipCreateFromHDC(hdc: HDC, graphics: *mut *mut c_void) -> i32 {
        match gdip_fns() { Some(f) => (f.create_from_hdc)(hdc, graphics), None => -1 }
    }
    unsafe fn GdipDeleteGraphics(graphics: *mut c_void) -> i32 {
        match gdip_fns() { Some(f) => (f.delete_graphics)(graphics), None => -1 }
    }
    unsafe fn GdipSetSmoothingMode(graphics: *mut c_void, mode: i32) -> i32 {
        match gdip_fns() { Some(f) => (f.set_smoothing_mode)(graphics, mode), None => -1 }
    }
    unsafe fn GdipSetPixelOffsetMode(graphics: *mut c_void, mode: i32) -> i32 {
        match gdip_fns() { Some(f) => (f.set_pixel_offset_mode)(graphics, mode), None => -1 }
    }
    unsafe fn GdipSetCompositingQuality(graphics: *mut c_void, quality: i32) -> i32 {
        match gdip_fns() { Some(f) => (f.set_compositing_quality)(graphics, quality), None => -1 }
    }
    unsafe fn GdipSetTextRenderingHint(graphics: *mut c_void, mode: i32) -> i32 {
        match gdip_fns() { Some(f) => (f.set_text_rendering_hint)(graphics, mode), None => -1 }
    }
    unsafe fn GdipCreatePath(brush_mode: i32, path: *mut *mut c_void) -> i32 {
        match gdip_fns() { Some(f) => (f.create_path)(brush_mode, path), None => -1 }
    }
    unsafe fn GdipDeletePath(path: *mut c_void) -> i32 {
        match gdip_fns() { Some(f) => (f.delete_path)(path), None => -1 }
    }
    unsafe fn GdipAddPathArc(path: *mut c_void, x: f32, y: f32, width: f32, height: f32, start_angle: f32, sweep_angle: f32) -> i32 {
        match gdip_fns() { Some(f) => (f.add_path_arc)(path, x, y, width, height, start_angle, sweep_angle), None => -1 }
    }
    unsafe fn GdipClosePathFigure(path: *mut c_void) -> i32 {
        match gdip_fns() { Some(f) => (f.close_path_figure)(path), None => -1 }
    }
    unsafe fn GdipCreateSolidFill(color: u32, brush: *mut *mut c_void) -> i32 {
        match gdip_fns() { Some(f) => (f.create_solid_fill)(color, brush), None => -1 }
    }
    unsafe fn GdipCreateLineBrushFromRect(rect: *const GpRectF, color1: u32, color2: u32, mode: i32, wrap_mode: i32, line_gradient: *mut *mut c_void) -> i32 {
        match gdip_fns() { Some(f) => (f.create_line_brush_from_rect)(rect, color1, color2, mode, wrap_mode, line_gradient), None => -1 }
    }
    unsafe fn GdipDeleteBrush(brush: *mut c_void) -> i32 {
        match gdip_fns() { Some(f) => (f.delete_brush)(brush), None => -1 }
    }
    unsafe fn GdipCreatePen1(color: u32, width: f32, unit: i32, pen: *mut *mut c_void) -> i32 {
        match gdip_fns() { Some(f) => (f.create_pen1)(color, width, unit, pen), None => -1 }
    }
    unsafe fn GdipDeletePen(pen: *mut c_void) -> i32 {
        match gdip_fns() { Some(f) => (f.delete_pen)(pen), None => -1 }
    }
    unsafe fn GdipFillPath(graphics: *mut c_void, brush: *mut c_void, path: *mut c_void) -> i32 {
        match gdip_fns() { Some(f) => (f.fill_path)(graphics, brush, path), None => -1 }
    }
    unsafe fn GdipDrawPath(graphics: *mut c_void, pen: *mut c_void, path: *mut c_void) -> i32 {
        match gdip_fns() { Some(f) => (f.draw_path)(graphics, pen, path), None => -1 }
    }
    unsafe fn GdipCreateFontFamilyFromName(name: *const u16, font_collection: *mut c_void, font_family: *mut *mut c_void) -> i32 {
        match gdip_fns() { Some(f) => (f.create_font_family_from_name)(name, font_collection, font_family), None => -1 }
    }
    unsafe fn GdipDeleteFontFamily(font_family: *mut c_void) -> i32 {
        match gdip_fns() { Some(f) => (f.delete_font_family)(font_family), None => -1 }
    }
    unsafe fn GdipCreateFont(font_family: *const c_void, em_size: f32, style: i32, unit: i32, font: *mut *mut c_void) -> i32 {
        match gdip_fns() { Some(f) => (f.create_font)(font_family, em_size, style, unit, font), None => -1 }
    }
    unsafe fn GdipDeleteFont(font: *mut c_void) -> i32 {
        match gdip_fns() { Some(f) => (f.delete_font)(font), None => -1 }
    }
    unsafe fn GdipCreateStringFormat(format_attributes: i32, language: u16, format: *mut *mut c_void) -> i32 {
        match gdip_fns() { Some(f) => (f.create_string_format)(format_attributes, language, format), None => -1 }
    }
    unsafe fn GdipDeleteStringFormat(format: *mut c_void) -> i32 {
        match gdip_fns() { Some(f) => (f.delete_string_format)(format), None => -1 }
    }
    unsafe fn GdipSetStringFormatAlign(format: *mut c_void, align: i32) -> i32 {
        match gdip_fns() { Some(f) => (f.set_string_format_align)(format, align), None => -1 }
    }
    unsafe fn GdipSetStringFormatLineAlign(format: *mut c_void, align: i32) -> i32 {
        match gdip_fns() { Some(f) => (f.set_string_format_line_align)(format, align), None => -1 }
    }
    unsafe fn GdipDrawString(graphics: *mut c_void, string: *const u16, length: i32, font: *const c_void, layout_rect: *const GpRectF, string_format: *const c_void, brush: *const c_void) -> i32 {
        match gdip_fns() { Some(f) => (f.draw_string)(graphics, string, length, font, layout_rect, string_format, brush), None => -1 }
    }

    pub struct GdiplusGuard {
        token: usize,
    }

    impl GdiplusGuard {
        pub fn new() -> Option<Self> {
            let mut token = 0usize;
            let input = GdiplusStartupInput {
                gdiplus_version: 1,
                debug_event_callback: 0,
                suppress_background_thread: 0,
                suppress_external_codecs: 0,
            };
            let status = unsafe { GdiplusStartup(&mut token, &input, std::ptr::null_mut()) };
            if status == 0 {
                Some(Self { token })
            } else {
                None
            }
        }
    }

    impl Drop for GdiplusGuard {
        fn drop(&mut self) {
            unsafe { GdiplusShutdown(self.token) };
        }
    }

    pub struct LayeredSurface {
        pub w: i32,
        pub h: i32,
        pub hdc: HDC,
        hbmp: HBITMAP,
        old_bmp: HGDIOBJ,
        bits: *mut u32,
    }

    impl LayeredSurface {
        pub fn new(w: i32, h: i32) -> Option<Self> {
            unsafe {
                let hdc = CreateCompatibleDC(None);
                if hdc.is_invalid() {
                    return None;
                }
                let mut bmi = BITMAPINFO::default();
                bmi.bmiHeader = BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                };
                let mut bits: *mut c_void = std::ptr::null_mut();
                let Ok(hbmp) = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                else {
                    let _ = DeleteDC(hdc);
                    return None;
                };
                if bits.is_null() {
                    let _ = DeleteObject(hbmp);
                    let _ = DeleteDC(hdc);
                    return None;
                }
                let old_bmp = SelectObject(hdc, hbmp);
                Some(Self {
                    w,
                    h,
                    hdc,
                    hbmp,
                    old_bmp,
                    bits: bits as *mut u32,
                })
            }
        }

        pub fn clear(&mut self) {
            unsafe {
                std::ptr::write_bytes(self.bits, 0, (self.w * self.h) as usize);
            }
        }

        pub fn present(&self, hwnd: HWND) {
            let sz = SIZE {
                cx: self.w,
                cy: self.h,
            };
            let pt_src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            unsafe {
                    let _ = UpdateLayeredWindow(
                    hwnd,
                    None,
                    None,
                    Some(&sz),
                    self.hdc,
                    Some(&pt_src),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
            }
        }
    }

    impl Drop for LayeredSurface {
        fn drop(&mut self) {
            unsafe {
                SelectObject(self.hdc, self.old_bmp);
                let _ = DeleteObject(self.hbmp);
                let _ = DeleteDC(self.hdc);
            }
        }
    }

    pub struct GdipPath(*mut c_void);

    impl GdipPath {
        pub fn rounded_rect(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<Self> {
            let mut path = std::ptr::null_mut();
            unsafe {
                if GdipCreatePath(0, &mut path) != 0 || path.is_null() {
                    return None;
                }
                let r = radius.min(w * 0.5).min(h * 0.5).max(0.5);
                let d = r * 2.0;
                GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
                GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
                GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
                GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
                GdipClosePathFigure(path);
            }
            Some(Self(path))
        }
    }

    impl Drop for GdipPath {
        fn drop(&mut self) {
            unsafe {
                GdipDeletePath(self.0);
            }
        }
    }

    pub struct GdipGraphics(*mut c_void);

    impl GdipGraphics {
        pub fn from_hdc(hdc: HDC) -> Option<Self> {
            let mut g = std::ptr::null_mut();
            unsafe {
                if GdipCreateFromHDC(hdc, &mut g) != 0 || g.is_null() {
                    return None;
                }
                GdipSetSmoothingMode(g, SMOOTHING_MODE_ANTI_ALIAS);
                GdipSetPixelOffsetMode(g, PIXEL_OFFSET_MODE_HALF);
                GdipSetCompositingQuality(g, COMPOSITING_QUALITY_HIGH);
                GdipSetTextRenderingHint(g, TEXT_HINT_ANTI_ALIAS_GRID_FIT);
            }
            Some(Self(g))
        }

        pub fn draw_soft_shadow(&self, x: f32, y: f32, w: f32, h: f32, r: f32) {
            let layers = [
                (4.0_f32, 0x0A00_0000_u32),
                (2.5_f32, 0x1200_0000_u32),
                (1.0_f32, 0x1C00_0000_u32),
            ];
            for (pad, col) in layers {
                self.fill_rounded_rect_solid(
                    x - pad,
                    y - pad + 2.0,
                    w + pad * 2.0,
                    h + pad * 2.0,
                    r + pad * 0.6,
                    col,
                );
            }
        }

        pub fn fill_rounded_rect_solid(&self, x: f32, y: f32, w: f32, h: f32, r: f32, argb: u32) {
            let Some(path) = GdipPath::rounded_rect(x, y, w, h, r) else {
                return;
            };
            let mut brush = std::ptr::null_mut();
            unsafe {
                if GdipCreateSolidFill(argb, &mut brush) == 0 && !brush.is_null() {
                    GdipFillPath(self.0, brush, path.0);
                    GdipDeleteBrush(brush);
                }
            }
        }

        pub fn fill_rounded_rect_gradient(
            &self,
            x: f32,
            y: f32,
            w: f32,
            h: f32,
            r: f32,
            argb1: u32,
            argb2: u32,
            vertical: bool,
        ) {
            let Some(path) = GdipPath::rounded_rect(x, y, w, h, r) else {
                return;
            };
            let rect = GpRectF {
                x,
                y,
                width: w.max(1.0),
                height: h.max(1.0),
            };
            let mode = if vertical {
                LINEAR_GRADIENT_VERTICAL
            } else {
                LINEAR_GRADIENT_HORIZONTAL
            };
            let mut brush = std::ptr::null_mut();
            unsafe {
                if GdipCreateLineBrushFromRect(
                    &rect,
                    argb1,
                    argb2,
                    mode,
                    WRAP_MODE_TILE_FLIP_XY,
                    &mut brush,
                ) == 0
                    && !brush.is_null()
                {
                    GdipFillPath(self.0, brush, path.0);
                    GdipDeleteBrush(brush);
                }
            }
        }

        pub fn stroke_rounded_rect(
            &self,
            x: f32,
            y: f32,
            w: f32,
            h: f32,
            r: f32,
            argb: u32,
            width: f32,
        ) {
            let Some(path) = GdipPath::rounded_rect(x, y, w, h, r) else {
                return;
            };
            let mut pen = std::ptr::null_mut();
            unsafe {
                if GdipCreatePen1(argb, width, UNIT_PIXEL, &mut pen) == 0 && !pen.is_null() {
                    GdipDrawPath(self.0, pen, path.0);
                    GdipDeletePen(pen);
                }
            }
        }

        #[allow(clippy::too_many_arguments)]
        pub fn draw_text(
            &self,
            text: &str,
            x: f32,
            y: f32,
            w: f32,
            h: f32,
            font_name: PCWSTR,
            em_size: f32,
            bold: bool,
            argb: u32,
            h_align: i32,
            v_align: i32,
        ) {
            if text.is_empty() {
                return;
            }
            unsafe {
                let mut family = std::ptr::null_mut();
                if GdipCreateFontFamilyFromName(font_name.as_ptr(), std::ptr::null_mut(), &mut family)
                    != 0
                    || family.is_null()
                {
                    let fallback = w!("Segoe UI");
                    if GdipCreateFontFamilyFromName(
                        fallback.as_ptr(),
                        std::ptr::null_mut(),
                        &mut family,
                    ) != 0
                        || family.is_null()
                    {
                        return;
                    }
                }
                let style = if bold { 1 } else { 0 };
                let mut font = std::ptr::null_mut();
                if GdipCreateFont(family, em_size, style, UNIT_PIXEL, &mut font) == 0
                    && !font.is_null()
                {
                    let mut fmt = std::ptr::null_mut();
                    if GdipCreateStringFormat(0, 0, &mut fmt) == 0 && !fmt.is_null() {
                        GdipSetStringFormatAlign(fmt, h_align);
                        GdipSetStringFormatLineAlign(fmt, v_align);
                        let mut brush = std::ptr::null_mut();
                        if GdipCreateSolidFill(argb, &mut brush) == 0 && !brush.is_null() {
                            let utf16: Vec<u16> = text.encode_utf16().collect();
                            let rect = GpRectF {
                                x,
                                y,
                                width: w,
                                height: h,
                            };
                            GdipDrawString(
                                self.0,
                                utf16.as_ptr(),
                                utf16.len() as i32,
                                font,
                                &rect,
                                fmt,
                                brush,
                            );
                            GdipDeleteBrush(brush);
                        }
                        GdipDeleteStringFormat(fmt);
                    }
                    GdipDeleteFont(font);
                }
                GdipDeleteFontFamily(family);
            }
        }
    }

    impl Drop for GdipGraphics {
        fn drop(&mut self) {
            unsafe {
                GdipDeleteGraphics(self.0);
            }
        }
    }
}

// ============================================================================
// Geometry & Hover Hit-Testing Helpers
// ============================================================================

#[derive(Clone, Copy, Default)]
struct HitRect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl HitRect {
    const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    fn contains(self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

const WM_MOUSELEAVE: u32 = 0x02A3;

fn mouse_xy(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

unsafe fn arm_mouse_leave(hwnd: HWND) {
    let mut tme = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    let _ = TrackMouseEvent(&mut tme);
}

// ============================================================================
// Desktop Host Discovery & Z-Order Anchoring (R2: Survive Win+D / 3-Finger)
// ============================================================================

/// Given our widget's HWND and `GetWindow(desktop_host, GW_HWNDPREV)`, returns:
/// - `None` if our widget is ALREADY immediately above `desktop_host`
/// - `Some(0)` if `desktop_host` is at the very top (insert at `HWND_TOP`)
/// - `Some(prev)` to insert immediately below `prev` (which is immediately above `desktop_host`)
#[inline]
pub(crate) fn compute_anchor_insert_after(self_hwnd: isize, prev_hwnd: isize) -> Option<isize> {
    if prev_hwnd == 0 {
        Some(0)
    } else if prev_hwnd == self_hwnd {
        None
    } else {
        Some(prev_hwnd)
    }
}

/// Strip `SWP_HIDEWINDOW` when the user has not explicitly closed the widget.
#[inline]
pub(crate) fn strip_hide_flag_if_active(flags: u32, user_closed: bool) -> u32 {
    if user_closed {
        flags
    } else {
        flags & !SWP_HIDEWINDOW.0
    }
}

const CLASS_PROGMAN: &[u16] = &[b'P' as u16, b'r' as u16, b'o' as u16, b'g' as u16, b'm' as u16, b'a' as u16, b'n' as u16];
const CLASS_WORKERW: &[u16] = &[b'W' as u16, b'o' as u16, b'r' as u16, b'k' as u16, b'e' as u16, b'r' as u16, b'W' as u16];

/// Locate the active desktop host (`Progman` or `WorkerW`) containing child `SHELLDLL_DefView`.
/// Zero heap allocations. Falls back to `FindWindowW("Progman", NULL)` if enumeration finds none.
unsafe fn find_desktop_host() -> Option<HWND> {
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let mut cbuf = [0u16; 16];
        let clen = GetClassNameW(hwnd, &mut cbuf);
        if clen <= 0 {
            return BOOL(1);
        }
        let slice = &cbuf[..clen as usize];
        if slice != CLASS_PROGMAN && slice != CLASS_WORKERW {
            return BOOL(1);
        }
        if let Ok(def_view) = FindWindowExW(
            hwnd,
            HWND(std::ptr::null_mut()),
            w!("SHELLDLL_DefView"),
            PCWSTR::null(),
        ) {
            if !def_view.0.is_null() {
                *(lparam.0 as *mut HWND) = hwnd;
                return BOOL(0);
            }
        }
        BOOL(1)
    }

    let mut host = HWND(std::ptr::null_mut());
    let _ = EnumWindows(Some(enum_proc), LPARAM(&mut host as *mut HWND as isize));
    if !host.0.is_null() {
        return Some(host);
    }
    if let Ok(progman) = FindWindowW(w!("Progman"), PCWSTR::null()) {
        if !progman.0.is_null() {
            return Some(progman);
        }
    }
    None
}

unsafe fn configure_widget_dwm_peek(hwnd: HWND) {
    let one: u32 = 1;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_EXCLUDED_FROM_PEEK,
        &one as *const u32 as *const _,
        size_of::<u32>() as u32,
    );
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_DISALLOW_PEEK,
        &one as *const u32 as *const _,
        size_of::<u32>() as u32,
    );
}

/// Pin `hwnd` to the active `SHELLDLL_DefView` desktop host via `GWLP_HWNDPARENT` and
/// anchor its Z-order immediately ABOVE `desktop_host` (below normal app windows).
unsafe fn anchor_above_desktop_host(hwnd: HWND) {
    let Some(desktop_host) = find_desktop_host() else {
        return;
    };
    let cur_owner = GetWindowLongPtrW(hwnd, GWLP_HWNDPARENT);
    if cur_owner != desktop_host.0 as isize {
        let _ = SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, desktop_host.0 as isize);
    }
    let prev = GetWindow(desktop_host, GW_HWNDPREV).unwrap_or_default();
    if let Some(target) = compute_anchor_insert_after(hwnd.0 as isize, prev.0 as isize) {
        let insert_after = if target == 0 {
            HWND_TOP
        } else {
            HWND(target as *mut _)
        };
        let _ = SetWindowPos(
            hwnd,
            insert_after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

// ============================================================================
// DesktopClockWidget Implementation
// ============================================================================

const CLOCK_WIN_W: i32 = 380;
const CLOCK_WIN_H: i32 = 130;
const CLOCK_CARD_X: f32 = 6.0;
const CLOCK_CARD_Y: f32 = 4.0;
const CLOCK_CARD_W: f32 = 368.0;
const CLOCK_CARD_H: f32 = 120.0;
const CLOCK_RADIUS: f32 = 22.0;

const CLOCK_CLOSE_RECT: HitRect = HitRect::new(342, 12, 22, 22);
const CLOCK_STYLE_RECT: HitRect = HitRect::new(264, 12, 72, 22);

struct ClockThreadState {
    running: Arc<AtomicBool>,
    user_closed: Arc<AtomicBool>,
    shared_style: Arc<AtomicU8>,
    style_u8: u8,
    snap: HardwareSnapshot,
    hovered: bool,
    hover_close: bool,
    hover_style: bool,
    tracking_leave: bool,
    surface: Option<gdip::LayeredSurface>,
}

impl Default for ClockThreadState {
    fn default() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            user_closed: Arc::new(AtomicBool::new(false)),
            shared_style: Arc::new(AtomicU8::new(0)),
            style_u8: 0,
            snap: HardwareSnapshot::default(),
            hovered: false,
            hover_close: false,
            hover_style: false,
            tracking_leave: false,
            surface: None,
        }
    }
}

thread_local! {
    static CLOCK_STATE: std::cell::RefCell<ClockThreadState> =
        std::cell::RefCell::new(ClockThreadState::default());
}

fn format_local_clock(with_seconds: bool) -> (String, String) {
    let st = unsafe { GetLocalTime() };
    let dow = match st.wDayOfWeek {
        0 => "Sun",
        1 => "Mon",
        2 => "Tue",
        3 => "Wed",
        4 => "Thu",
        5 => "Fri",
        _ => "Sat",
    };
    let mon = match st.wMonth {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    };
    let time = if with_seconds {
        format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond)
    } else {
        format!("{:02}:{:02}", st.wHour, st.wMinute)
    };
    let date = format!("{dow}, {mon} {}  ·  {}", st.wDay, st.wYear);
    (time, date)
}

fn render_clock(hwnd: HWND) {
    CLOCK_STATE.with(|cell| {
        let mut st = cell.borrow_mut();
        let style = ClockWidgetStyle::from_u8(st.style_u8);
        let snap = st.snap.clone();
        let hovered = st.hovered;
        let hover_close = st.hover_close;
        let hover_style = st.hover_style;

        let Some(surf) = st.surface.as_mut() else {
            return;
        };
        surf.clear();
        let Some(g) = gdip::GdipGraphics::from_hdc(surf.hdc) else {
            return;
        };

        // 1. Soft outer shadow + frosted glass card gradient
        g.draw_soft_shadow(
            CLOCK_CARD_X,
            CLOCK_CARD_Y,
            CLOCK_CARD_W,
            CLOCK_CARD_H,
            CLOCK_RADIUS,
        );
        let (grad_top, grad_bot, main_col, sec_col, sub_col) = match style {
            ClockWidgetStyle::ModernDigital => (
                0xD8_1A1F2B,
                0xCC_0E121A,
                0xFF_F8FAFC,
                0xFF_F8FAFC,
                0xCC_CBD5E1,
            ),
            ClockWidgetStyle::NeonSeconds => (
                0xDA_151A2A,
                0xCE_0B0F1A,
                0xFF_38BDF8,
                0xFF_C084FC,
                0xCC_E2E8F0,
            ),
            ClockWidgetStyle::MinimalStats => (
                0xD8_131E1C,
                0xCC_0B1311,
                0xFF_F0FDF4,
                0xFF_F0FDF4,
                0xEE_6EE7B7,
            ),
        };
        g.fill_rounded_rect_gradient(
            CLOCK_CARD_X,
            CLOCK_CARD_Y,
            CLOCK_CARD_W,
            CLOCK_CARD_H,
            CLOCK_RADIUS,
            grad_top,
            grad_bot,
            true,
        );

        // 2. Subtle 1px specular outer border + inner top-edge highlight
        g.stroke_rounded_rect(
            CLOCK_CARD_X,
            CLOCK_CARD_Y,
            CLOCK_CARD_W,
            CLOCK_CARD_H,
            CLOCK_RADIUS,
            0x33_FFFFFF,
            1.0,
        );
        g.stroke_rounded_rect(
            CLOCK_CARD_X + 1.0,
            CLOCK_CARD_Y + 1.0,
            CLOCK_CARD_W - 2.0,
            CLOCK_CARD_H - 2.0,
            CLOCK_RADIUS - 1.0,
            0x18_FFFFFF,
            1.0,
        );

        // 3. Tabular fixed-width clock digits
        let has_secs = style == ClockWidgetStyle::NeonSeconds;
        let (time_str, date_str) = format_local_clock(has_secs);
        let font_disp = w!("Segoe UI Variable Display");
        let font_text = w!("Segoe UI Variable Text");

        let (font_size, digit_w, colon_w, time_y, time_h) = if has_secs {
            (46.0_f32, 29.0_f32, 13.0_f32, CLOCK_CARD_Y + 16.0, 56.0_f32)
        } else {
            (54.0_f32, 34.0_f32, 15.0_f32, CLOCK_CARD_Y + 13.0, 62.0_f32)
        };
        let total_w: f32 = time_str
            .chars()
            .map(|c| if c == ':' { colon_w } else { digit_w })
            .sum();
        let mut cx = CLOCK_CARD_X + (CLOCK_CARD_W - total_w) * 0.5;
        let mut buf = [0u8; 4];
        for (idx, ch) in time_str.chars().enumerate() {
            let cw = if ch == ':' { colon_w } else { digit_w };
            let col = if has_secs && idx >= 6 { sec_col } else { main_col };
            let s = ch.encode_utf8(&mut buf);
            g.draw_text(
                s,
                cx,
                time_y,
                cw,
                time_h,
                font_disp,
                font_size,
                true,
                col,
                1,
                1,
            );
            cx += cw;
        }

        // 4. Subtitle (Date or Live Telemetry)
        let sub_str = match style {
            ClockWidgetStyle::MinimalStats => format!(
                "CPU {:.0}%  ·  RAM {:.0}%  ·  ↓ {}",
                snap.cpu_percent,
                snap.ram_percent,
                HardwareSnapshot::format_speed(snap.net_down_kbps)
            ),
            _ => date_str,
        };
        g.draw_text(
            &sub_str,
            CLOCK_CARD_X + 16.0,
            CLOCK_CARD_Y + 78.0,
            CLOCK_CARD_W - 32.0,
            26.0,
            font_text,
            13.5,
            true,
            sub_col,
            1,
            1,
        );

        // 5. Hover action pills (Style cycle + Close)
        if hovered {
            let style_bg = if hover_style { 0x48_FFFFFF } else { 0x26_FFFFFF };
            let style_border = if hover_style { 0x66_FFFFFF } else { 0x38_FFFFFF };
            g.fill_rounded_rect_solid(
                CLOCK_STYLE_RECT.x as f32,
                CLOCK_STYLE_RECT.y as f32,
                CLOCK_STYLE_RECT.w as f32,
                CLOCK_STYLE_RECT.h as f32,
                11.0,
                style_bg,
            );
            g.stroke_rounded_rect(
                CLOCK_STYLE_RECT.x as f32,
                CLOCK_STYLE_RECT.y as f32,
                CLOCK_STYLE_RECT.w as f32,
                CLOCK_STYLE_RECT.h as f32,
                11.0,
                style_border,
                1.0,
            );
            g.draw_text(
                style.short_pill_label(),
                CLOCK_STYLE_RECT.x as f32,
                CLOCK_STYLE_RECT.y as f32,
                CLOCK_STYLE_RECT.w as f32,
                CLOCK_STYLE_RECT.h as f32,
                font_text,
                11.0,
                true,
                0xEE_F8FAFC,
                1,
                1,
            );

            let close_bg = if hover_close { 0xCC_EF4444 } else { 0x26_FFFFFF };
            let close_border = if hover_close { 0xEE_FCA5A5 } else { 0x38_FFFFFF };
            g.fill_rounded_rect_solid(
                CLOCK_CLOSE_RECT.x as f32,
                CLOCK_CLOSE_RECT.y as f32,
                CLOCK_CLOSE_RECT.w as f32,
                CLOCK_CLOSE_RECT.h as f32,
                11.0,
                close_bg,
            );
            g.stroke_rounded_rect(
                CLOCK_CLOSE_RECT.x as f32,
                CLOCK_CLOSE_RECT.y as f32,
                CLOCK_CLOSE_RECT.w as f32,
                CLOCK_CLOSE_RECT.h as f32,
                11.0,
                close_border,
                1.0,
            );
            g.draw_text(
                "×",
                CLOCK_CLOSE_RECT.x as f32,
                CLOCK_CLOSE_RECT.y as f32 - 0.5,
                CLOCK_CLOSE_RECT.w as f32,
                CLOCK_CLOSE_RECT.h as f32,
                font_text,
                14.0,
                true,
                0xFF_FFFFFF,
                1,
                1,
            );
        }

        drop(g);
        surf.present(hwnd);
    });
}

unsafe extern "system" fn clock_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    const SC_MINIMIZE: usize = 0xF020;
    if msg == WM_SYSCOMMAND && (wparam.0 & 0xFFF0) == SC_MINIMIZE {
        return LRESULT(0);
    }

    match msg {
        WM_MOUSEACTIVATE => {
            return LRESULT(MA_NOACTIVATE as isize);
        }
        WM_WINDOWPOSCHANGING => {
            let uc = CLOCK_STATE.with(|cell| cell.borrow().user_closed.load(Ordering::SeqCst));
            if !uc && lparam.0 != 0 {
                let pos = &mut *(lparam.0 as *mut WINDOWPOS);
                pos.flags = SET_WINDOW_POS_FLAGS(strip_hide_flag_if_active(pos.flags.0, uc));
            }
        }
        WM_SHOWWINDOW => {
            if wparam.0 == 0 {
                let uc = CLOCK_STATE.with(|cell| cell.borrow().user_closed.load(Ordering::SeqCst));
                if !uc {
                    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    anchor_above_desktop_host(hwnd);
                    return LRESULT(0);
                }
            }
        }
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE => {
            anchor_above_desktop_host(hwnd);
        }
        WM_MOUSEMOVE => {
            let (mx, my) = mouse_xy(lparam);
            let mut need_arm = false;
            let mut changed = false;
            CLOCK_STATE.with(|cell| {
                let mut st = cell.borrow_mut();
                if !st.tracking_leave {
                    st.tracking_leave = true;
                    need_arm = true;
                }
                let hc = CLOCK_CLOSE_RECT.contains(mx, my);
                let hs = CLOCK_STYLE_RECT.contains(mx, my);
                if !st.hovered || st.hover_close != hc || st.hover_style != hs {
                    st.hovered = true;
                    st.hover_close = hc;
                    st.hover_style = hs;
                    changed = true;
                }
            });
            if need_arm {
                arm_mouse_leave(hwnd);
            }
            if changed {
                render_clock(hwnd);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            let mut changed = false;
            CLOCK_STATE.with(|cell| {
                let mut st = cell.borrow_mut();
                st.tracking_leave = false;
                if st.hovered || st.hover_close || st.hover_style {
                    st.hovered = false;
                    st.hover_close = false;
                    st.hover_style = false;
                    changed = true;
                }
            });
            if changed {
                render_clock(hwnd);
            }
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            let over_btn = CLOCK_STATE.with(|cell| {
                let st = cell.borrow();
                st.hover_close || st.hover_style
            });
            let id = if over_btn { IDC_HAND } else { IDC_ARROW };
            if let Ok(cur) = LoadCursorW(None, id) {
                SetCursor(cur);
                return LRESULT(1);
            }
        }
        WM_LBUTTONDOWN => {
            let (mx, my) = mouse_xy(lparam);
            if CLOCK_CLOSE_RECT.contains(mx, my) {
                CLOCK_STATE.with(|cell| {
                    let st = cell.borrow();
                    st.user_closed.store(true, Ordering::SeqCst);
                    st.running.store(false, Ordering::SeqCst);
                });
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                return LRESULT(0);
            }
            if CLOCK_STYLE_RECT.contains(mx, my) {
                CLOCK_STATE.with(|cell| {
                    let mut st = cell.borrow_mut();
                    let next = ClockWidgetStyle::from_u8(st.style_u8).next() as u8;
                    st.style_u8 = next;
                    st.shared_style.store(next, Ordering::Relaxed);
                });
                render_clock(hwnd);
                return LRESULT(0);
            }
            let _ = ReleaseCapture();
            SendMessageW(hwnd, WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), LPARAM(0));
            return LRESULT(0);
        }
        _ => {}
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn run_clock_loop(
    running: Arc<AtomicBool>,
    user_closed: Arc<AtomicBool>,
    style: Arc<AtomicU8>,
    stats: Arc<Mutex<HardwareSnapshot>>,
) {
    let Some(_gdip) = gdip::GdiplusGuard::new() else {
        running.store(false, Ordering::SeqCst);
        return;
    };

    unsafe {
        let hinst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
        let class_name = w!("BLJ_Tools_DesktopClockWidget");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(clock_wndproc),
            hInstance: hinst.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let sw = GetSystemMetrics(SM_CXSCREEN);
        let x = (sw - CLOCK_WIN_W) / 2;
        let y = 72;

        let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let Ok(hwnd) = CreateWindowExW(
            ex,
            class_name,
            w!("BLJ Tools Clock"),
            WS_POPUP,
            x,
            y,
            CLOCK_WIN_W,
            CLOCK_WIN_H,
            HWND(std::ptr::null_mut()),
            None,
            hinst,
            None,
        ) else {
            running.store(false, Ordering::SeqCst);
            return;
        };

        configure_widget_dwm_peek(hwnd);
        anchor_above_desktop_host(hwnd);

        let Some(surface) = gdip::LayeredSurface::new(CLOCK_WIN_W, CLOCK_WIN_H) else {
            let _ = DestroyWindow(hwnd);
            running.store(false, Ordering::SeqCst);
            return;
        };

        let init_style = style.load(Ordering::Relaxed);
        let init_snap = stats.lock().map(|g| g.clone()).unwrap_or_default();
        CLOCK_STATE.with(|cell| {
            let mut st = cell.borrow_mut();
            st.running = running.clone();
            st.user_closed = user_closed.clone();
            st.shared_style = style.clone();
            st.style_u8 = init_style;
            st.snap = init_snap;
            st.hovered = false;
            st.hover_close = false;
            st.hover_style = false;
            st.tracking_leave = false;
            st.surface = Some(surface);
        });

        render_clock(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        anchor_above_desktop_host(hwnd);

        let mut msg = MSG::default();
        let mut tick: u32 = 0;
        while running.load(Ordering::Relaxed) {
            while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_CLOSE {
                    running.store(false, Ordering::SeqCst);
                    break;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if !running.load(Ordering::Relaxed) {
                break;
            }
            // Guard against 3-finger swipe down / Win+D / WorkerW respawn hiding desktop widgets
            if !user_closed.load(Ordering::SeqCst) {
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                if !IsWindowVisible(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                }
                if tick % 4 == 0 {
                    anchor_above_desktop_host(hwnd);
                }
            }
            if tick % 12 == 0 {
                let st_u8 = style.load(Ordering::Relaxed);
                let snap = stats.lock().map(|g| g.clone()).unwrap_or_default();
                CLOCK_STATE.with(|cell| {
                    let mut st = cell.borrow_mut();
                    st.style_u8 = st_u8;
                    st.snap = snap;
                });
                render_clock(hwnd);
            }
            tick = tick.wrapping_add(1);
            std::thread::sleep(std::time::Duration::from_millis(80));
        }

        CLOCK_STATE.with(|cell| {
            cell.borrow_mut().surface = None;
        });
        let _ = DestroyWindow(hwnd);
    }
}

// ============================================================================
// DesktopStatsWidget Implementation
// ============================================================================

const STATS_WIN_W: i32 = 320;
const STATS_WIN_H: i32 = 216;
const STATS_CARD_X: f32 = 6.0;
const STATS_CARD_Y: f32 = 4.0;
const STATS_CARD_W: f32 = 308.0;
const STATS_CARD_H: f32 = 206.0;
const STATS_RADIUS: f32 = 20.0;

const STATS_CLOSE_RECT: HitRect = HitRect::new(282, 12, 22, 22);

struct StatsThreadState {
    running: Arc<AtomicBool>,
    user_closed: Arc<AtomicBool>,
    snap: HardwareSnapshot,
    hovered: bool,
    hover_close: bool,
    tracking_leave: bool,
    surface: Option<gdip::LayeredSurface>,
}

impl Default for StatsThreadState {
    fn default() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            user_closed: Arc::new(AtomicBool::new(false)),
            snap: HardwareSnapshot::default(),
            hovered: false,
            hover_close: false,
            tracking_leave: false,
            surface: None,
        }
    }
}

thread_local! {
    static STATS_STATE: std::cell::RefCell<StatsThreadState> =
        std::cell::RefCell::new(StatsThreadState::default());
}

#[allow(clippy::too_many_arguments)]
fn draw_telemetry_bar(
    g: &gdip::GdipGraphics,
    font_text: PCWSTR,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    value_text: &str,
    fraction: f32,
    col_start: u32,
    col_end: u32,
) {
    // Label (left) & Value (right)
    g.draw_text(
        label,
        x,
        y,
        90.0,
        16.0,
        font_text,
        11.5,
        true,
        0xDD_CBD5E1,
        0,
        1,
    );
    g.draw_text(
        value_text,
        x + 80.0,
        y,
        w - 80.0,
        16.0,
        font_text,
        11.5,
        true,
        0xFF_F8FAFC,
        2,
        1,
    );

    // Track pill
    let bar_y = y + 18.0;
    let bar_h = 6.5_f32;
    let bar_r = bar_h * 0.5;
    g.fill_rounded_rect_solid(x, bar_y, w, bar_h, bar_r, 0x22_FFFFFF);

    // Fill pill
    let clamped = fraction.clamp(0.0, 1.0);
    if clamped > 0.005 {
        let fill_w = (w * clamped).max(bar_h);
        g.fill_rounded_rect_gradient(x, bar_y, fill_w, bar_h, bar_r, col_start, col_end, false);
    }
}

fn render_stats(hwnd: HWND) {
    STATS_STATE.with(|cell| {
        let mut st = cell.borrow_mut();
        let snap = st.snap.clone();
        let hovered = st.hovered;
        let hover_close = st.hover_close;

        let Some(surf) = st.surface.as_mut() else {
            return;
        };
        surf.clear();
        let Some(g) = gdip::GdipGraphics::from_hdc(surf.hdc) else {
            return;
        };

        let font_text = w!("Segoe UI Variable Text");

        // 1. Soft outer shadow + frosted glass card
        g.draw_soft_shadow(
            STATS_CARD_X,
            STATS_CARD_Y,
            STATS_CARD_W,
            STATS_CARD_H,
            STATS_RADIUS,
        );
        g.fill_rounded_rect_gradient(
            STATS_CARD_X,
            STATS_CARD_Y,
            STATS_CARD_W,
            STATS_CARD_H,
            STATS_RADIUS,
            0xDA_151A26,
            0xCE_0C1018,
            true,
        );
        g.stroke_rounded_rect(
            STATS_CARD_X,
            STATS_CARD_Y,
            STATS_CARD_W,
            STATS_CARD_H,
            STATS_RADIUS,
            0x33_FFFFFF,
            1.0,
        );
        g.stroke_rounded_rect(
            STATS_CARD_X + 1.0,
            STATS_CARD_Y + 1.0,
            STATS_CARD_W - 2.0,
            STATS_CARD_H - 2.0,
            STATS_RADIUS - 1.0,
            0x18_FFFFFF,
            1.0,
        );

        // 2. Header: "SYSTEM TELEMETRY" + live uptime pill
        let pad_x = STATS_CARD_X + 16.0;
        let inner_w = STATS_CARD_W - 32.0;
        g.draw_text(
            "SYSTEM TELEMETRY",
            pad_x,
            STATS_CARD_Y + 11.0,
            150.0,
            18.0,
            font_text,
            11.0,
            true,
            0xBB_94A3B8,
            0,
            1,
        );

        let up_text = format!("UP {}", snap.format_uptime());
        let up_w = 72.0_f32;
        let up_x = if hovered {
            STATS_CLOSE_RECT.x as f32 - up_w - 6.0
        } else {
            STATS_CARD_X + STATS_CARD_W - up_w - 14.0
        };
        let up_y = STATS_CARD_Y + 10.0;
        g.fill_rounded_rect_solid(up_x, up_y, up_w, 20.0, 10.0, 0x20_FFFFFF);
        g.stroke_rounded_rect(up_x, up_y, up_w, 20.0, 10.0, 0x2A_FFFFFF, 1.0);
        g.draw_text(
            &up_text,
            up_x,
            up_y,
            up_w,
            20.0,
            font_text,
            10.5,
            true,
            0xEE_E2E8F0,
            1,
            1,
        );

        // 3. Four smooth rounded pill progress bars
        let row_y0 = STATS_CARD_Y + 38.0;
        let row_step = 32.0_f32;

        // CPU
        let (cpu_c1, cpu_c2) = if snap.cpu_percent >= 85.0 {
            (0xFF_F87171, 0xFF_EF4444)
        } else {
            (0xFF_38BDF8, 0xFF_0EA5E9)
        };
        draw_telemetry_bar(
            &g,
            font_text,
            pad_x,
            row_y0,
            inner_w,
            "CPU",
            &format!("{:.0}%", snap.cpu_percent),
            snap.cpu_percent / 100.0,
            cpu_c1,
            cpu_c2,
        );

        // RAM
        draw_telemetry_bar(
            &g,
            font_text,
            pad_x,
            row_y0 + row_step,
            inner_w,
            "RAM",
            &format!("{:.0}%  ({:.1} GB)", snap.ram_percent, snap.ram_used_gb),
            snap.ram_percent / 100.0,
            0xFF_A78BFA,
            0xFF_8B5CF6,
        );

        // GPU
        let (gpu_val, gpu_frac) = match (snap.gpu_percent, snap.gpu_temp_c) {
            (Some(u), Some(t)) => (format!("{u:.0}%  ·  {t:.0}°C"), u / 100.0),
            (Some(u), None) => (format!("{u:.0}%"), u / 100.0),
            _ => ("Integrated".to_string(), 0.0),
        };
        draw_telemetry_bar(
            &g,
            font_text,
            pad_x,
            row_y0 + row_step * 2.0,
            inner_w,
            "GPU",
            &gpu_val,
            gpu_frac,
            0xFF_34D399,
            0xFF_10B981,
        );

        // Disk C:
        let disk_pct = if snap.disk_c_total_gb > 0.0 {
            snap.disk_c_used_gb / snap.disk_c_total_gb
        } else {
            0.0
        };
        draw_telemetry_bar(
            &g,
            font_text,
            pad_x,
            row_y0 + row_step * 3.0,
            inner_w,
            "DISK C:",
            &format!(
                "{:.0}%  ({:.0}/{:.0} GB)",
                disk_pct * 100.0,
                snap.disk_c_used_gb,
                snap.disk_c_total_gb
            ),
            disk_pct,
            0xFF_FBBF24,
            0xFF_F59E0B,
        );

        // 4. Bottom row: NET ↓ / ↑ & Battery %
        let bot_y = STATS_CARD_Y + STATS_CARD_H - 34.0;
        g.fill_rounded_rect_solid(pad_x, bot_y, inner_w, 24.0, 12.0, 0x16_FFFFFF);

        let net_txt = format!(
            "NET  ↓ {}   ↑ {}",
            HardwareSnapshot::format_speed(snap.net_down_kbps),
            HardwareSnapshot::format_speed(snap.net_up_kbps)
        );
        g.draw_text(
            &net_txt,
            pad_x + 10.0,
            bot_y,
            inner_w - 86.0,
            24.0,
            font_text,
            11.0,
            true,
            0xFF_67E8F9,
            0,
            1,
        );

        let bat_txt = match (snap.battery_percent, snap.on_ac_power) {
            (Some(b), true) => format!("⚡ {b}%"),
            (Some(b), false) => format!("BAT {b}%"),
            (None, _) => "AC".to_string(),
        };
        g.draw_text(
            &bat_txt,
            pad_x + inner_w - 82.0,
            bot_y,
            72.0,
            24.0,
            font_text,
            11.0,
            true,
            0xFF_A7F3D0,
            2,
            1,
        );

        // 5. Hover Close button (`×`)
        if hovered {
            let close_bg = if hover_close { 0xCC_EF4444 } else { 0x26_FFFFFF };
            let close_border = if hover_close { 0xEE_FCA5A5 } else { 0x38_FFFFFF };
            g.fill_rounded_rect_solid(
                STATS_CLOSE_RECT.x as f32,
                STATS_CLOSE_RECT.y as f32,
                STATS_CLOSE_RECT.w as f32,
                STATS_CLOSE_RECT.h as f32,
                11.0,
                close_bg,
            );
            g.stroke_rounded_rect(
                STATS_CLOSE_RECT.x as f32,
                STATS_CLOSE_RECT.y as f32,
                STATS_CLOSE_RECT.w as f32,
                STATS_CLOSE_RECT.h as f32,
                11.0,
                close_border,
                1.0,
            );
            g.draw_text(
                "×",
                STATS_CLOSE_RECT.x as f32,
                STATS_CLOSE_RECT.y as f32 - 0.5,
                STATS_CLOSE_RECT.w as f32,
                STATS_CLOSE_RECT.h as f32,
                font_text,
                14.0,
                true,
                0xFF_FFFFFF,
                1,
                1,
            );
        }

        drop(g);
        surf.present(hwnd);
    });
}

unsafe extern "system" fn stats_widget_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    const SC_MINIMIZE: usize = 0xF020;
    if msg == WM_SYSCOMMAND && (wparam.0 & 0xFFF0) == SC_MINIMIZE {
        return LRESULT(0);
    }

    match msg {
        WM_MOUSEACTIVATE => {
            return LRESULT(MA_NOACTIVATE as isize);
        }
        WM_WINDOWPOSCHANGING => {
            let uc = STATS_STATE.with(|cell| cell.borrow().user_closed.load(Ordering::SeqCst));
            if !uc && lparam.0 != 0 {
                let pos = &mut *(lparam.0 as *mut WINDOWPOS);
                pos.flags = SET_WINDOW_POS_FLAGS(strip_hide_flag_if_active(pos.flags.0, uc));
            }
        }
        WM_SHOWWINDOW => {
            if wparam.0 == 0 {
                let uc = STATS_STATE.with(|cell| cell.borrow().user_closed.load(Ordering::SeqCst));
                if !uc {
                    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    anchor_above_desktop_host(hwnd);
                    return LRESULT(0);
                }
            }
        }
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE => {
            anchor_above_desktop_host(hwnd);
        }
        WM_MOUSEMOVE => {
            let (mx, my) = mouse_xy(lparam);
            let mut need_arm = false;
            let mut changed = false;
            STATS_STATE.with(|cell| {
                let mut st = cell.borrow_mut();
                if !st.tracking_leave {
                    st.tracking_leave = true;
                    need_arm = true;
                }
                let hc = STATS_CLOSE_RECT.contains(mx, my);
                if !st.hovered || st.hover_close != hc {
                    st.hovered = true;
                    st.hover_close = hc;
                    changed = true;
                }
            });
            if need_arm {
                arm_mouse_leave(hwnd);
            }
            if changed {
                render_stats(hwnd);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            let mut changed = false;
            STATS_STATE.with(|cell| {
                let mut st = cell.borrow_mut();
                st.tracking_leave = false;
                if st.hovered || st.hover_close {
                    st.hovered = false;
                    st.hover_close = false;
                    changed = true;
                }
            });
            if changed {
                render_stats(hwnd);
            }
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            let over_btn = STATS_STATE.with(|cell| cell.borrow().hover_close);
            let id = if over_btn { IDC_HAND } else { IDC_ARROW };
            if let Ok(cur) = LoadCursorW(None, id) {
                SetCursor(cur);
                return LRESULT(1);
            }
        }
        WM_LBUTTONDOWN => {
            let (mx, my) = mouse_xy(lparam);
            if STATS_CLOSE_RECT.contains(mx, my) {
                STATS_STATE.with(|cell| {
                    let st = cell.borrow();
                    st.user_closed.store(true, Ordering::SeqCst);
                    st.running.store(false, Ordering::SeqCst);
                });
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                return LRESULT(0);
            }
            let _ = ReleaseCapture();
            SendMessageW(hwnd, WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), LPARAM(0));
            return LRESULT(0);
        }
        _ => {}
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn run_stats_widget_loop(
    running: Arc<AtomicBool>,
    user_closed: Arc<AtomicBool>,
    stats: Arc<Mutex<HardwareSnapshot>>,
) {
    let Some(_gdip) = gdip::GdiplusGuard::new() else {
        running.store(false, Ordering::SeqCst);
        return;
    };

    unsafe {
        let hinst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
        let class_name = w!("BLJ_Tools_DesktopStatsWidget");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(stats_widget_wndproc),
            hInstance: hinst.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let sw = GetSystemMetrics(SM_CXSCREEN);
        let x = (sw - STATS_WIN_W - 28).max(16);
        let y = 72;

        let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let Ok(hwnd) = CreateWindowExW(
            ex,
            class_name,
            w!("BLJ Tools Stats"),
            WS_POPUP,
            x,
            y,
            STATS_WIN_W,
            STATS_WIN_H,
            HWND(std::ptr::null_mut()),
            None,
            hinst,
            None,
        ) else {
            running.store(false, Ordering::SeqCst);
            return;
        };

        configure_widget_dwm_peek(hwnd);
        anchor_above_desktop_host(hwnd);

        let Some(surface) = gdip::LayeredSurface::new(STATS_WIN_W, STATS_WIN_H) else {
            let _ = DestroyWindow(hwnd);
            running.store(false, Ordering::SeqCst);
            return;
        };

        let init_snap = stats.lock().map(|g| g.clone()).unwrap_or_default();
        STATS_STATE.with(|cell| {
            let mut st = cell.borrow_mut();
            st.running = running.clone();
            st.user_closed = user_closed.clone();
            st.snap = init_snap;
            st.hovered = false;
            st.hover_close = false;
            st.tracking_leave = false;
            st.surface = Some(surface);
        });

        render_stats(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        anchor_above_desktop_host(hwnd);

        let mut msg = MSG::default();
        let mut tick: u32 = 0;
        while running.load(Ordering::Relaxed) {
            while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_CLOSE {
                    running.store(false, Ordering::SeqCst);
                    break;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if !running.load(Ordering::Relaxed) {
                break;
            }
            if !user_closed.load(Ordering::SeqCst) {
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                if !IsWindowVisible(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                }
                if tick % 4 == 0 {
                    anchor_above_desktop_host(hwnd);
                }
            }
            if tick % 12 == 0 {
                let snap = stats.lock().map(|g| g.clone()).unwrap_or_default();
                STATS_STATE.with(|cell| {
                    cell.borrow_mut().snap = snap;
                });
                render_stats(hwnd);
            }
            tick = tick.wrapping_add(1);
            std::thread::sleep(std::time::Duration::from_millis(80));
        }

        STATS_STATE.with(|cell| {
            cell.borrow_mut().surface = None;
        });
        let _ = DestroyWindow(hwnd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn z_order_anchor_insert_after_semantics() {
        // desktop_host at top of Z-order (prev == 0) -> HWND_TOP (0)
        assert_eq!(compute_anchor_insert_after(100, 0), Some(0));
        // widget already directly above desktop_host (prev == self) -> None (no-op)
        assert_eq!(compute_anchor_insert_after(100, 100), None);
        // another window above desktop_host -> insert below `prev` (immediately above desktop_host)
        assert_eq!(compute_anchor_insert_after(100, 250), Some(250));
    }

    #[test]
    fn windowpos_hide_flag_stripped_unless_user_closed() {
        let flags = SWP_NOMOVE.0 | SWP_NOSIZE.0 | SWP_HIDEWINDOW.0;
        let active = strip_hide_flag_if_active(flags, false);
        assert_eq!(active & SWP_HIDEWINDOW.0, 0);
        assert_ne!(active & SWP_NOMOVE.0, 0);

        let closed = strip_hide_flag_if_active(flags, true);
        assert_ne!(closed & SWP_HIDEWINDOW.0, 0);
    }

    #[test]
    fn z_order_anchor_handles_zero_and_high_hwnd_edges() {
        // Even if self_hwnd were 0, prev == 0 must still return Some(0) (HWND_TOP)
        assert_eq!(compute_anchor_insert_after(0, 0), Some(0));
        // Negative/high-bit 64-bit HWNDs (valid as opaque isize handles)
        assert_eq!(compute_anchor_insert_after(-42, -42), None);
        assert_eq!(compute_anchor_insert_after(-42, -99), Some(-99));
        assert_eq!(compute_anchor_insert_after(isize::MAX, 0), Some(0));
    }

    #[test]
    fn strip_hide_flag_preserves_non_hide_flags_and_handles_only_hide() {
        use windows::Win32::UI::WindowsAndMessaging::SWP_SHOWWINDOW;
        let show_only = SWP_SHOWWINDOW.0 | SWP_NOACTIVATE.0;
        assert_eq!(strip_hide_flag_if_active(show_only, false), show_only);
        assert_eq!(strip_hide_flag_if_active(show_only, true), show_only);
        assert_eq!(strip_hide_flag_if_active(0, false), 0);
        assert_eq!(strip_hide_flag_if_active(SWP_HIDEWINDOW.0, false), 0);
        assert_eq!(
            strip_hide_flag_if_active(SWP_HIDEWINDOW.0, true),
            SWP_HIDEWINDOW.0
        );
    }

    #[test]
    fn clock_style_and_widget_initial_lifecycle_edges() {
        assert_eq!(ClockWidgetStyle::from_u8(0), ClockWidgetStyle::ModernDigital);
        assert_eq!(ClockWidgetStyle::from_u8(1), ClockWidgetStyle::NeonSeconds);
        assert_eq!(ClockWidgetStyle::from_u8(2), ClockWidgetStyle::MinimalStats);
        assert_eq!(ClockWidgetStyle::from_u8(255), ClockWidgetStyle::ModernDigital);
        assert_eq!(
            ClockWidgetStyle::ModernDigital.next().next().next(),
            ClockWidgetStyle::ModernDigital
        );

        let clock = DesktopClockWidget::new();
        assert!(!clock.is_running());
        clock.stop();
        assert!(!clock.is_running());

        let stats = DesktopStatsWidget::new();
        assert!(!stats.is_running());
        stats.stop();
        assert!(!stats.is_running());
    }
}
