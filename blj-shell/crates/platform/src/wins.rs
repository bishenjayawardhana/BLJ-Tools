//! Open windows: which there are, whose they are, and what can be done with them.
use crate::util::{file_stem, hwnd, id, process_path, reg_keys, reg_text, text};
use crate::Post;
use blj_shell_core::layout::land;
use blj_shell_core::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::EnhancedStorage::*;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Win {
    pub hwnd: isize,
    pub title: String,
    /// The app's own id if it has one.
    pub aumid: String,
    pub exe: String,
    pub pid: u32,
    pub minimized: bool,
    pub monitor: isize,
}

#[derive(Clone)]
struct Owner {
    aumid: String,
    exe: String,
    pid: u32,
}

/// Remembers who owns which window, so listing them is cheap.
#[derive(Default)]
pub struct Lister {
    owners: RefCell<HashMap<isize, Owner>>,
}

fn class(h: HWND) -> String {
    let mut b = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
fn cloaked(h: HWND) -> bool {
    let mut v = 0u32;
    unsafe {
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut v as *mut _ as _, 4);
    }
    v != 0
}
pub fn title(h: isize) -> String {
    let mut b = [0u16; 512];
    let n = unsafe { GetWindowTextW(hwnd(h), &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

/// A transparent window that lets clicks through.
fn click_through(ex: WINDOW_EX_STYLE) -> bool {
    ex.contains(WS_EX_TRANSPARENT | WS_EX_LAYERED)
}
/// Overlays that never take focus or clicks do not count as full-screen apps.
fn overlay_style(ex: WINDOW_EX_STYLE) -> bool {
    click_through(ex) || ex.contains(WS_EX_NOACTIVATE)
}

/// Would the taskbar show it?
fn on_taskbar(h: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(h).as_bool() {
            return false;
        }
        let ex = WINDOW_EX_STYLE(GetWindowLongW(h, GWL_EXSTYLE) as u32);
        if click_through(ex) {
            return false;
        }
        let forced = ex.contains(WS_EX_APPWINDOW);
        if !forced && (ex.contains(WS_EX_TOOLWINDOW) || ex.contains(WS_EX_NOACTIVATE) || GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid())) {
            return false;
        }
        // Apps may ask the taskbar to leave a window out.
        if !GetPropW(h, w!("ITaskList_Deleted")).is_invalid() || cloaked(h) {
            return false;
        }
        !matches!(class(h).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
    }
}

fn window_aumid(h: HWND) -> Option<String> {
    unsafe {
        let s: IPropertyStore = SHGetPropertyStoreForWindow(h).ok()?;
        let v = s.GetValue(&PKEY_AppUserModel_ID).ok()?;
        let t = v.to_string();
        (!t.is_empty()).then_some(t)
    }
}
fn process_aumid(pid: u32) -> Option<String> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut b, mut n) = ([0u16; 256], 256u32);
        let r = GetApplicationUserModelId(p, &mut n, Some(PWSTR(b.as_mut_ptr())));
        let _ = CloseHandle(p);
        r.is_ok().then(|| text(&b))
    }
}
fn owner_of(h: HWND) -> Owner {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        // Store apps live inside a frame that belongs to someone else.
        if class(h) == "ApplicationFrameWindow" {
            if let Ok(c) = FindWindowExW(Some(h), None, w!("Windows.UI.Core.CoreWindow"), None) {
                GetWindowThreadProcessId(c, Some(&mut pid));
            }
        }
        Owner { aumid: window_aumid(h).or_else(|| process_aumid(pid)).unwrap_or_default(), exe: process_path(pid).unwrap_or_default(), pid }
    }
}

impl Lister {
    /// Front to back.
    pub fn list(&self) -> Vec<Win> {
        unsafe extern "system" fn add(h: HWND, l: LPARAM) -> BOOL {
            unsafe { (*(l.0 as *mut Vec<HWND>)).push(h) };
            true.into()
        }
        let mut all: Vec<HWND> = Vec::with_capacity(256);
        unsafe {
            let _ = EnumWindows(Some(add), LPARAM(&mut all as *mut _ as isize));
        }
        let mut owners = self.owners.borrow_mut();
        let out: Vec<Win> = all
            .into_iter()
            .filter(|h| on_taskbar(*h))
            .filter_map(|h| {
                let t = title(id(h));
                if t.is_empty() {
                    return None;
                }
                let o = owners.entry(id(h)).or_insert_with(|| owner_of(h)).clone();
                let monitor = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST).0 as isize };
                Some(Win { hwnd: id(h), title: t, aumid: o.aumid, exe: o.exe, pid: o.pid, minimized: unsafe { IsIconic(h).as_bool() }, monitor })
            })
            .collect();
        let live: std::collections::HashSet<isize> = out.iter().map(|w| w.hwnd).collect();
        owners.retain(|h, _| live.contains(h));
        out
    }
}

pub fn foreground() -> isize {
    unsafe { id(GetForegroundWindow()) }
}
/// The window itself, or the main one if it is a dialog of it.
pub fn root_owner(h: isize) -> isize {
    unsafe { id(GetAncestor(hwnd(h), GA_ROOTOWNER)) }
}
pub fn pid(h: HWND) -> u32 {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
    p
}
pub fn exists(h: isize) -> bool {
    unsafe { IsWindow(Some(hwnd(h))).as_bool() }
}
pub fn activate(h: isize) {
    unsafe {
        let w = hwnd(h);
        // Windows refuses this for programs that run as administrator, but lets us switch to them,
        // which brings them back as well.
        if IsIconic(w).as_bool() && !ShowWindowAsync(w, SW_RESTORE).as_bool() {
            crate::util::earn_foreground();
            SwitchToThisWindow(w, true);
        }
    }
    front(h);
}

#[link(name = "user32")]
extern "system" {
    fn PrintWindow(hwnd: *mut core::ffi::c_void, hdc: *mut core::ffi::c_void, flags: u32) -> i32;
}

#[derive(Clone)]
struct WindowSnap {
    w: i32,
    h: i32,
    rect: Rect,
    bgra: Vec<u8>,
    at: Instant,
}

fn recent_genie_min() -> &'static Mutex<HashMap<isize, Instant>> {
    static MAP: OnceLock<Mutex<HashMap<isize, Instant>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn mark_genie_min(h: isize) {
    if let Ok(mut m) = recent_genie_min().lock() {
        m.retain(|_, t| t.elapsed() < Duration::from_secs(2));
        m.insert(h, Instant::now());
    }
}

fn was_recent_genie_min(h: isize) -> bool {
    recent_genie_min()
        .lock()
        .ok()
        .is_some_and(|m| m.get(&h).is_some_and(|t| t.elapsed() < Duration::from_millis(600)))
}

const MAX_SNAP_DIM: i32 = 480;
const MAX_SNAP_CACHE: usize = 16;

/// Runtime toggle for Genie/Lamp minimize & restore animation (`[look] genie_animation`).
pub static GENIE_ENABLED: AtomicBool = AtomicBool::new(true);

pub fn genie_enabled() -> bool {
    GENIE_ENABLED.load(Relaxed)
}

pub fn set_genie_enabled(enabled: bool) {
    let was = GENIE_ENABLED.swap(enabled, Relaxed);
    if was && !enabled {
        if let Ok(mut cache) = snap_cache().lock() {
            cache.clear();
            cache.shrink_to_fit();
        }
    }
}

fn snap_cache() -> &'static Mutex<HashMap<isize, WindowSnap>> {
    static CACHE: OnceLock<Mutex<HashMap<isize, WindowSnap>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cache_insert(h: isize, snap: WindowSnap) {
    if !genie_enabled() {
        return;
    }
    if let Ok(mut cache) = snap_cache().lock() {
        cache.retain(|&k, _| unsafe { IsWindow(Some(hwnd(k))).as_bool() });
        while cache.len() >= MAX_SNAP_CACHE {
            let oldest = cache.iter().min_by_key(|(_, v)| v.at).map(|(&k, _)| k);
            match oldest {
                Some(k) => {
                    cache.remove(&k);
                }
                None => break,
            }
        }
        cache.insert(h, snap);
    }
}

unsafe fn set_dwm_u32(w: HWND, attr: DWMWINDOWATTRIBUTE, val: u32) {
    let _ = DwmSetWindowAttribute(w, attr, (&val as *const u32).cast(), std::mem::size_of::<u32>() as u32);
}

fn scaled_thumb_size(cw: i32, ch: i32) -> (i32, i32) {
    let cw = cw.max(1);
    let ch = ch.max(1);
    if cw <= MAX_SNAP_DIM && ch <= MAX_SNAP_DIM {
        return (cw, ch);
    }
    if cw >= ch {
        (MAX_SNAP_DIM, ((ch as i64 * MAX_SNAP_DIM as i64) / cw as i64).max(1) as i32)
    } else {
        (((cw as i64 * MAX_SNAP_DIM as i64) / ch as i64).max(1) as i32, MAX_SNAP_DIM)
    }
}

unsafe fn capture_window_bgra(w: HWND, width: i32, height: i32) -> Option<WindowSnap> {
    let cw = width.max(1);
    let ch = height.max(1);
    let (tw, th) = scaled_thumb_size(cw, ch);
    let screen = GetDC(None);
    let mem = CreateCompatibleDC(Some(screen));
    let bmp = CreateCompatibleBitmap(screen, cw, ch);
    if mem.is_invalid() || bmp.is_invalid() {
        let _ = ReleaseDC(None, screen);
        if !mem.is_invalid() {
            let _ = DeleteDC(mem);
        }
        if !bmp.is_invalid() {
            let _ = DeleteObject(bmp.into());
        }
        return None;
    }
    let old = SelectObject(mem, bmp.into());
    // PW_RENDERFULLCONTENT = 2 captures GPU-composited Win11/Electron/Chrome windows cleanly.
    let ok = PrintWindow(w.0, mem.0, 2) != 0 || PrintWindow(w.0, mem.0, 0) != 0;
    let mut bgra = vec![0u8; (tw as usize) * (th as usize) * 4];
    let mut got = false;
    if ok {
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: tw,
                biHeight: -th, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        if (tw, th) == (cw, ch) {
            got = GetDIBits(mem, bmp, 0, th as u32, Some(bgra.as_mut_ptr().cast()), &mut bmi, DIB_RGB_COLORS) != 0;
        } else {
            let small_dc = CreateCompatibleDC(Some(screen));
            let small_bmp = CreateCompatibleBitmap(screen, tw, th);
            if !small_dc.is_invalid() && !small_bmp.is_invalid() {
                let old_s = SelectObject(small_dc, small_bmp.into());
                let _ = SetStretchBltMode(small_dc, HALFTONE);
                let _ = StretchBlt(small_dc, 0, 0, tw, th, Some(mem), 0, 0, cw, ch, SRCCOPY);
                got = GetDIBits(small_dc, small_bmp, 0, th as u32, Some(bgra.as_mut_ptr().cast()), &mut bmi, DIB_RGB_COLORS) != 0;
                SelectObject(small_dc, old_s);
            }
            if !small_dc.is_invalid() {
                let _ = DeleteDC(small_dc);
            }
            if !small_bmp.is_invalid() {
                let _ = DeleteObject(small_bmp.into());
            }
        }
    }
    let _ = ReleaseDC(None, screen);
    SelectObject(mem, old);
    let _ = DeleteDC(mem);
    let _ = DeleteObject(bmp.into());
    if !got {
        return None;
    }
    // Ensure source pixels are opaque BGRA
    for px in bgra.chunks_exact_mut(4) {
        px[3] = 255;
    }
    let mut wr = RECT::default();
    let _ = GetWindowRect(w, &mut wr);
    Some(WindowSnap { w: tw, h: th, rect: from(wr), bgra, at: Instant::now() })
}

unsafe fn window_hicon(w: HWND) -> (HICON, bool) {
    let mut res = 0usize;
    for kind in [ICON_BIG, ICON_SMALL2, ICON_SMALL] {
        if SendMessageTimeoutW(w, WM_GETICON, WPARAM(kind as usize), LPARAM(0), SMTO_ABORTIFHUNG, 40, Some(&mut res)).0 != 0 && res != 0 {
            return (HICON(res as _), false);
        }
    }
    let class_icon = GetClassLongPtrW(w, GCLP_HICON);
    if class_icon != 0 {
        return (HICON(class_icon as _), false);
    }
    let mut pid = 0;
    GetWindowThreadProcessId(w, Some(&mut pid));
    if let Some(exe) = process_path(pid) {
        let mut sfi = SHFILEINFOW::default();
        if SHGetFileInfoW(&HSTRING::from(exe), windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL, Some(&mut sfi), size_of::<SHFILEINFOW>() as u32, SHGFI_ICON | SHGFI_LARGEICON) != 0 && !sfi.hIcon.is_invalid() {
            return (sfi.hIcon, true);
        }
    }
    (HICON::default(), false)
}

/// Synthesize a crisp frosted/dark-glass restore preview card with app icon + window title
/// when a window was already minimized before `blj-shell` started or missed `snap_cache`.
unsafe fn synthesize_restore_card(w: HWND, target: Rect) -> Option<WindowSnap> {
    let (cw, ch) = scaled_thumb_size(target.w.round().max(240.0) as i32, target.h.round().max(160.0) as i32);
    let cw = cw.max(220);
    let ch = ch.max(140);
    let screen = GetDC(None);
    let mem = CreateCompatibleDC(Some(screen));
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: cw,
            biHeight: -ch,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let Ok(dib) = CreateDIBSection(Some(screen), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
        let _ = ReleaseDC(None, screen);
        let _ = DeleteDC(mem);
        return None;
    };
    let _ = ReleaseDC(None, screen);
    if bits.is_null() {
        let _ = DeleteDC(mem);
        let _ = DeleteObject(dib.into());
        return None;
    }
    let old = SelectObject(mem, dib.into());
    let dark = crate::util::system_look().dark;

    // Paint frosted/dark-glass background gradient into DIB directly.
    let buf = std::slice::from_raw_parts_mut(bits as *mut [u8; 4], (cw as usize) * (ch as usize));
    for y in 0..ch {
        let t = y as f32 / (ch.max(1)) as f32;
        let (r, g, b) = if dark {
            ((28.0 - t * 10.0) as u8, (30.0 - t * 10.0) as u8, (40.0 - t * 12.0) as u8)
        } else {
            ((246.0 - t * 14.0) as u8, (247.0 - t * 14.0) as u8, (252.0 - t * 10.0) as u8)
        };
        let border = if dark { [72u8, 64, 60, 255] } else { [205u8, 200, 198, 255] };
        for x in 0..cw {
            let edge = x == 0 || y == 0 || x == cw - 1 || y == ch - 1;
            buf[(y as usize) * (cw as usize) + (x as usize)] = if edge { border } else { [b, g, r, 255] };
        }
    }

    // Draw app icon centered above title.
    let icon_sz = (ch / 4).clamp(32, 64);
    let (hicon, own_icon) = window_hicon(w);
    let icon_y = (ch / 2) - icon_sz / 2 - 14;
    if !hicon.is_invalid() {
        let _ = DrawIconEx(mem, (cw - icon_sz) / 2, icon_y, hicon, icon_sz, icon_sz, 0, None, DI_NORMAL);
        if own_icon {
            let _ = DestroyIcon(hicon);
        }
    }

    // Draw window title below icon.
    let win_title = {
        let t = title(id(w));
        if t.is_empty() { "Window".to_string() } else { t }
    };
    let font = CreateFontW(-15, 0, 0, 0, 500, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI"));
    let old_font = if !font.is_invalid() { SelectObject(mem, font.into()) } else { HGDIOBJ::default() };
    let _ = SetBkMode(mem, TRANSPARENT);
    let _ = SetTextColor(mem, if dark { COLORREF(0x00F4_F4F8) } else { COLORREF(0x001E_1818) });
    let mut text_rc = RECT { left: 16, top: icon_y + icon_sz + 8, right: cw - 16, bottom: (icon_y + icon_sz + 36).min(ch - 8) };
    let mut utf16: Vec<u16> = win_title.encode_utf16().collect();
    let _ = DrawTextW(mem, &mut utf16, &mut text_rc, DT_CENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
    if !old_font.is_invalid() {
        SelectObject(mem, old_font);
    }
    if !font.is_invalid() {
        let _ = DeleteObject(font.into());
    }

    let radius = 12.0f32;
    let mut bgra = vec![0u8; (cw as usize) * (ch as usize) * 4];
    for y in 0..ch {
        for x in 0..cw {
            let idx = (y as usize) * (cw as usize) + (x as usize);
            let mut px = buf[idx];
            let dx = if (x as f32) < radius { radius - x as f32 } else if (x as f32) >= cw as f32 - radius { x as f32 - (cw as f32 - 1.0 - radius) } else { 0.0 };
            let dy = if (y as f32) < radius { radius - y as f32 } else if (y as f32) >= ch as f32 - radius { y as f32 - (ch as f32 - 1.0 - radius) } else { 0.0 };
            let d = dx.hypot(dy);
            px[3] = if dx > 0.0 && dy > 0.0 && d > radius { 0 } else { 255 };
            let dst = idx * 4;
            bgra[dst..dst + 4].copy_from_slice(&px);
        }
    }

    SelectObject(mem, old);
    let _ = DeleteDC(mem);
    let _ = DeleteObject(dib.into());
    Some(WindowSnap { w: cw, h: ch, rect: target, bgra, at: Instant::now() })
}

/// Smooth macOS-style Lamp/Genie curve interpolation.
fn calculate_lamp_vertex_macos(tx: f32, ty: f32, p: f32, w: Rect, i: Rect) -> (f32, f32) {
    let split = 0.30_f32;
    let k = if p <= split { p / split } else { 1.0 };
    let j = if p > split { (p - split) / (1.0 - split) } else { 0.0 };

    let expand_h = i.y - w.y - w.h;
    let full_h = (i.y - w.y) - (expand_h * (1.0 - k));
    let height = (full_h - (j * full_h)).max(0.5);

    let y = ty * height;
    let x = tx * i.w
        + tx * (w.w - i.w) * (1.0 - j) * (1.0 - ty)
        + tx * (w.w - i.w) * (1.0 - k) * ty;

    let offset_x = (i.x - w.x) * (y / (full_h + 0.1)) * k + (i.x - w.x) * j;
    let offset_y = i.y - w.y - height - (expand_h * (1.0 - k));
    let effect_x = (((height - y) / full_h.max(0.5)) * 2.0 * std::f32::consts::PI + std::f32::consts::PI).sin()
        * (w.x + w.w * tx - (i.x + i.w * tx))
        / 7.0
        * k;

    (w.x + x + offset_x + effect_x, w.y + y + offset_y)
}

/// Evaluates `calculate_lamp_vertex_macos` for both bottom and top taskbars (mirroring vertically when above).
fn calculate_lamp_vertex(tx: f32, ty: f32, p: f32, w: Rect, i: Rect) -> (f32, f32) {
    if i.cy() >= w.cy() {
        return calculate_lamp_vertex_macos(tx, ty, p, w, i);
    }
    let wm = rect(w.x, -(w.y + w.h), w.w, w.h);
    let im = rect(i.x, -(i.y + i.h), i.w, i.h);
    let (ox, oy) = calculate_lamp_vertex_macos(tx, 1.0 - ty, p, wm, im);
    (ox, -oy)
}

/// True macOS-style Lamp/Genie Effect using `CalculateLampVertex` + `UpdateLayeredWindow`.
/// When `restore_hwnd` is `Some(hwnd)`, the real window remains minimized until the final frame
/// so there is NEVER a double-window flash!
fn animate_genie(snap: WindowSnap, win: Rect, icon: Rect, restore_hwnd: Option<isize>) {
    unsafe {
        let margin_x = (win.w * 0.18).max(40.0);
        let bounds_x = (win.x.min(icon.x) - margin_x).floor() as i32;
        let bounds_y = win.y.min(icon.y).floor() as i32;
        let bounds_r = (win.right().max(icon.right()) + margin_x).ceil() as i32;
        let bounds_b = win.bottom().max(icon.bottom()).ceil() as i32;
        let bw = (bounds_r - bounds_x).max(16);
        let bh = (bounds_b - bounds_y).max(16);

        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: bw,
                biHeight: -bh, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let Ok(dib) = CreateDIBSection(Some(screen), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = ReleaseDC(None, screen);
            let _ = DeleteDC(mem);
            return;
        };
        let _ = ReleaseDC(None, screen);
        if bits.is_null() {
            let _ = DeleteDC(mem);
            let _ = DeleteObject(dib.into());
            return;
        }
        let old = SelectObject(mem, dib.into());

        let Ok(ov) = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            w!("STATIC"),
            w!(""),
            WS_POPUP,
            bounds_x,
            bounds_y,
            bw,
            bh,
            None,
            None,
            None,
            None,
        ) else {
            SelectObject(mem, old);
            let _ = DeleteDC(mem);
            let _ = DeleteObject(dib.into());
            return;
        };
        set_dwm_u32(ov, DWMWA_TRANSITIONS_FORCEDISABLED, 1);
        let _ = ShowWindow(ov, SW_SHOWNOACTIVATE);

        let frames = 16u32;
        let out_slice = std::slice::from_raw_parts_mut(bits as *mut u32, (bw as usize) * (bh as usize));
        let src_w = snap.w as usize;
        let src_h = snap.h as usize;
        let src_u32 = std::slice::from_raw_parts(snap.bgra.as_ptr() as *const u32, src_w * src_h);
        let restore = restore_hwnd.is_some();

        for i in 0..=frames {
            let raw = i as f32 / frames as f32;
            let eased = raw * raw * (3.0 - 2.0 * raw);
            let p = if restore { 1.0 - eased } else { eased };

            let (lx_top, y_top_f) = calculate_lamp_vertex(0.0, 0.0, p, win, icon);
            let (lx_bot, y_bot_f) = calculate_lamp_vertex(0.0, 1.0, p, win, icon);
            let cur_top = y_top_f.min(y_bot_f);
            let cur_bot = y_top_f.max(y_bot_f);
            let _ = (lx_top, lx_bot);

            out_slice.fill(0);
            let y0 = (cur_top.floor() as i32 - bounds_y).clamp(0, bh - 1);
            let y1 = (cur_bot.ceil() as i32 - bounds_y).clamp(0, bh - 1);
            let span_h = (cur_bot - cur_top).max(1.0);
            let global_alpha = (255.0 * (1.0 - p * 0.18)).clamp(60.0, 255.0) as u32;

            for dy in y0..=y1 {
                let world_y = (bounds_y + dy) as f32;
                let v = ((world_y - cur_top) / span_h).clamp(0.0, 1.0);
                let ty = if y_bot_f >= y_top_f { v } else { 1.0 - v };
                let (lx, _) = calculate_lamp_vertex(0.0, ty, p, win, icon);
                let (rx, _) = calculate_lamp_vertex(1.0, ty, p, win, icon);
                let (lx, rx) = if rx >= lx { (lx, rx) } else { (rx, lx) };
                let span_w = (rx - lx).max(1.0);

                let x0 = (lx.floor() as i32 - bounds_x).clamp(0, bw - 1);
                let x1 = (rx.ceil() as i32 - bounds_x).clamp(0, bw - 1);
                if x1 <= x0 {
                    continue;
                }
                let sy = ((v * (src_h.saturating_sub(1)) as f32) as usize).min(src_h - 1);
                let src_row = &src_u32[sy * src_w..(sy + 1) * src_w];
                let dst_row = &mut out_slice[(dy as usize) * (bw as usize)..((dy as usize) + 1) * (bw as usize)];

                for dx in x0..=x1 {
                    let world_x = (bounds_x + dx) as f32;
                    let ux = ((world_x - lx) / span_w).clamp(0.0, 1.0);
                    let sx = ((ux * (src_w.saturating_sub(1)) as f32) as usize).min(src_w - 1);
                    let px = src_u32[sy * src_w + sx];
                    let src_a = (px >> 24) & 0xFF;
                    if src_a == 0 {
                        continue;
                    }
                    let _ = src_row;
                    let edge_a = ((world_x - lx + 1.0).min(rx - world_x + 1.0)).clamp(0.0, 1.0);
                    let a = (((global_alpha * src_a) as f32 / 255.0) * edge_a) as u32;
                    if a >= 254 {
                        dst_row[dx as usize] = px;
                    } else if a > 0 {
                        let b = ((px & 0xFF) * a) >> 8;
                        let g = (((px >> 8) & 0xFF) * a) >> 8;
                        let r = (((px >> 16) & 0xFF) * a) >> 8;
                        dst_row[dx as usize] = (a << 24) | (r << 16) | (g << 8) | b;
                    }
                }
            }

            let pt_dst = POINT { x: bounds_x, y: bounds_y };
            let sz = SIZE { cx: bw, cy: bh };
            let pt_src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(ov, None, Some(&pt_dst), Some(&sz), Some(mem), Some(&pt_src), COLORREF(0), Some(&blend), ULW_ALPHA);
            std::thread::sleep(Duration::from_millis(12));
        }

        if let Some(h) = restore_hwnd {
            let w = hwnd(h);
            set_dwm_u32(w, DWMWA_TRANSITIONS_FORCEDISABLED, 1);
            if !ShowWindowAsync(w, SW_RESTORE).as_bool() {
                crate::util::earn_foreground();
                SwitchToThisWindow(w, true);
            }
            front(h);
            std::thread::sleep(Duration::from_millis(28));
            set_dwm_u32(w, DWMWA_TRANSITIONS_FORCEDISABLED, 0);
        }

        let _ = DestroyWindow(ov);
        SelectObject(mem, old);
        let _ = DeleteDC(mem);
        let _ = DeleteObject(dib.into());
    }
}

fn target_restore_rect(w: HWND) -> Option<Rect> {
    unsafe {
        let mut wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        GetWindowPlacement(w, &mut wp).ok()?;
        let mon = MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(mon, &mut mi);
        if (wp.flags.0 & WPF_RESTORETOMAXIMIZED.0) != 0 {
            return Some(from(mi.rcWork));
        }
        // rcNormalPosition is in workspace coordinates; add work-area origin to get screen coordinates
        let dx = mi.rcWork.left - mi.rcMonitor.left;
        let dy = mi.rcWork.top - mi.rcMonitor.top;
        let r = wp.rcNormalPosition;
        Some(rect(
            (r.left + dx) as f32,
            (r.top + dy) as f32,
            (r.right - r.left).max(64) as f32,
            (r.bottom - r.top).max(64) as f32,
        ))
    }
}

pub fn activate_from_with(h: isize, icon: Rect, genie: bool) {
    unsafe {
        let w = hwnd(h);
        if !genie || !IsIconic(w).as_bool() || icon.w <= 0.0 || icon.h <= 0.0 {
            activate(h);
            return;
        }
        let cached = snap_cache().lock().ok().and_then(|mut m| m.remove(&h));
        if let Some(target) = target_restore_rect(w) {
            let snap = cached.or_else(|| synthesize_restore_card(w, target));
            if let Some(s) = snap {
                std::thread::spawn(move || {
                    animate_genie(s, target, icon, Some(h));
                });
                return;
            }
        }
        activate(h);
    }
}

pub fn activate_from(h: isize, icon: Rect) {
    activate_from_with(h, icon, genie_enabled());
}
/// Give it the keyboard, whatever state it is in.
pub fn front(h: isize) {
    crate::util::earn_foreground();
    unsafe {
        // Bring its open dialog, if there is one.
        let _ = SetForegroundWindow(GetLastActivePopup(hwnd(h)));
    }
}

/// Let whoever wants to come to the front, as far as this is ours to give.
pub fn let_forward() {
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
}

/// Where a window ends up when it is dropped somewhere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Landing {
    pub monitor: isize,
    /// What will be seen of it, on the desktop.
    pub seen: Rect,
    /// Its real place, which includes the invisible edges that are there to be grabbed.
    place: Rect,
    maximized: bool,
}
fn from(r: RECT) -> Rect {
    rect(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32)
}
/// Where window `h` goes when it is dropped at that point of the desktop. A maximised one stays
/// maximised and a full-screen one full-screen, so on the screen they are on they go nowhere.
/// Others keep their size.
pub fn landing(h: isize, x: i32, y: i32) -> Option<Landing> {
    unsafe {
        let w = hwnd(h);
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        GetWindowPlacement(w, &mut p).ok()?;
        let info = |m: HMONITOR| {
            let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            GetMonitorInfoW(m, &mut i).as_bool().then_some(i)
        };
        let dpi = |m: HMONITOR| {
            let (mut x, mut y) = (96, 96);
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            x as f32
        };
        let (was, to) = (MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST));
        let (old, new) = (info(was)?, info(to)?);
        let hidden = IsIconic(w).as_bool();
        let maximized = IsZoomed(w).as_bool() || hidden && p.flags.contains(WPF_RESTORETOMAXIMIZED);
        if maximized && !hidden && was == to {
            return None;
        }
        let mut place = from(p.rcNormalPosition);
        let mut edges = [0.0; 4];
        if !hidden && !maximized {
            let mut r = RECT::default();
            GetWindowRect(w, &mut r).ok()?;
            place = from(r);
            if r == old.rcMonitor {
                let all = from(new.rcMonitor);
                return (was != to).then_some(Landing { monitor: id_of(to), seen: all, place: all, maximized });
            }
            let mut q = RECT::default();
            if DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut q as *mut _ as _, size_of::<RECT>() as u32).is_ok() {
                edges = [q.left - r.left, q.top - r.top, r.right - q.right, r.bottom - q.bottom].map(|e| e.max(0) as f32);
            }
        }
        let k = dpi(to) / dpi(was);
        let [l, t, r, b] = edges;
        let seen = land(((place.w - l - r) * k, (place.h - t - b) * k), (x as f32, y as f32), from(new.rcWork));
        let place = rect(seen.x - l * k, seen.y - t * k, seen.w + (l + r) * k, seen.h + (t + b) * k);
        Some(Landing { monitor: id_of(to), seen: if maximized { from(new.rcWork) } else { seen }, place, maximized })
    }
}
/// Move it there. `false` when Windows does not allow it, because the program
/// runs as administrator. A program that hangs moves when it is back.
pub fn move_to(h: isize, l: &Landing) -> bool {
    unsafe {
        let (w, r) = (hwnd(h), l.place);
        if IsIconic(w).as_bool() || IsZoomed(w).as_bool() {
            let p = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                flags: WPF_ASYNCWINDOWPLACEMENT,
                showCmd: SW_SHOWNOACTIVATE.0 as u32,
                rcNormalPosition: RECT { left: r.x as i32, top: r.y as i32, right: r.right() as i32, bottom: r.bottom() as i32 },
                ..Default::default()
            };
            if SetWindowPlacement(w, &p).is_err() {
                return false;
            }
        }
        // On a screen with another scale it changes its size by itself, so it is told twice.
        for _ in 0..2 {
            if SetWindowPos(w, None, r.x as i32, r.y as i32, r.w as i32, r.h as i32, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS).is_err() {
                return false;
            }
        }
        if l.maximized {
            let _ = ShowWindowAsync(w, SW_MAXIMIZE);
        }
        true
    }
}
fn id_of(m: HMONITOR) -> isize {
    m.0 as isize
}
pub fn minimize(h: isize) {
    unsafe {
        // A program that runs as administrator does not take this from us, but it does take the command of its own menu.
        if !ShowWindowAsync(hwnd(h), SW_MINIMIZE).as_bool() {
            let _ = PostMessageW(Some(hwnd(h)), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0));
        }
    }
}

pub fn minimize_to_with(h: isize, icon: Rect, genie: bool) {
    unsafe {
        let w = hwnd(h);
        let mut wr = RECT::default();
        if !genie || icon.w <= 0.0 || icon.h <= 0.0 || GetWindowRect(w, &mut wr).is_err() {
            minimize(h);
            return;
        }
        let ww = (wr.right - wr.left).max(1);
        let wh = (wr.bottom - wr.top).max(1);
        let snap = capture_window_bgra(w, ww, wh);
        mark_genie_min(h);
        set_dwm_u32(w, DWMWA_TRANSITIONS_FORCEDISABLED, 1);
        minimize(h);
        if let Some(s) = snap {
            cache_insert(h, s.clone());
            let start = from(wr);
            std::thread::spawn(move || {
                animate_genie(s, start, icon, None);
                set_dwm_u32(hwnd(h), DWMWA_TRANSITIONS_FORCEDISABLED, 0);
            });
        } else {
            set_dwm_u32(w, DWMWA_TRANSITIONS_FORCEDISABLED, 0);
        }
    }
}

pub fn minimize_to(h: isize, icon: Rect) {
    minimize_to_with(h, icon, genie_enabled());
}

/// Plays the Genie minimize animation when a window was minimized externally (e.g. its title-bar `_` button).
pub fn minimize_external_to(h: isize, icon: Rect) {
    if !genie_enabled() || icon.w <= 0.0 || icon.h <= 0.0 {
        return;
    }
    let cached = snap_cache().lock().ok().and_then(|m| m.get(&h).cloned());
    let snap = cached.or_else(|| unsafe {
        let w = hwnd(h);
        let target = target_restore_rect(w)?;
        synthesize_restore_card(w, target)
    });
    if let Some(s) = snap {
        let start = s.rect;
        if start.w > 0.0 && start.h > 0.0 {
            std::thread::spawn(move || {
                animate_genie(s, start, icon, None);
            });
        }
    }
}
pub fn close(h: isize) {
    unsafe {
        let _ = PostMessageW(Some(hwnd(h)), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
    }
}
pub fn hung(h: isize) -> bool {
    unsafe { IsHungAppWindow(hwnd(h)).as_bool() }
}
/// The process that draws the desktop.
pub fn is_shell(pid: u32) -> bool {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(GetShellWindow(), Some(&mut p)) };
    pid == 0 || pid == p
}
/// End a program, but never the desktop.
pub fn end_task(pid: u32) -> bool {
    !is_shell(pid) && end(pid)
}
pub fn end(pid: u32) -> bool {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_TERMINATE, false, pid) else { return false };
        let r = TerminateProcess(p, 1).is_ok();
        let _ = CloseHandle(p);
        r
    }
}
pub fn elevated(pid: u32) -> bool {
    use windows::Win32::Security::*;
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return true };
        let mut t = HANDLE::default();
        let mut e = TOKEN_ELEVATION::default();
        let mut n = 0;
        let ok = OpenProcessToken(p, TOKEN_QUERY, &mut t).is_ok() && GetTokenInformation(t, TokenElevation, Some(&mut e as *mut _ as _), size_of::<TOKEN_ELEVATION>() as u32, &mut n).is_ok();
        let _ = CloseHandle(t);
        let _ = CloseHandle(p);
        !ok || e.TokenIsElevated != 0
    }
}

fn is_excluded_class(class: &str) -> bool {
    matches!(
        class,
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "XamlExplorerHostIslandWindow"
            | "IslandWindow"
            | "Windows.UI.Core.CoreWindow"
            | "ForegroundStaging"
            | "MultitaskingViewFrame"
            | "DesktopClockWidget"
            | "DesktopStatsWidget"
            | "LiveWallpaperHost"
    ) || class.starts_with("BLJGlass")
}

fn rect_covers_bounds(r: RECT, left: i32, top: i32, right: i32, bottom: i32, tol: i32) -> bool {
    r.left <= left + tol && r.top <= top + tol && r.right >= right - tol && r.bottom >= bottom - tol
}

fn is_fullscreen_window_with_tol(class: &str, style: WINDOW_STYLE, zoomed: bool, r: RECT, q: RECT, tol: i32, quns_fullscreen: bool) -> bool {
    if is_excluded_class(class) {
        return false;
    }
    if !rect_covers_bounds(r, q.left, q.top, q.right, q.bottom, tol) {
        return false;
    }
    if quns_fullscreen && !style.contains(WS_CAPTION) {
        return true;
    }
    let resizable = style.contains(WS_THICKFRAME);
    let maximised = zoomed || style.contains(WS_MAXIMIZE);
    if maximised && (resizable || style.contains(WS_CAPTION)) || resizable && !style.contains(WS_POPUP) {
        return false;
    }
    true
}

#[cfg(test)]
fn is_fullscreen_window(class: &str, style: WINDOW_STYLE, zoomed: bool, r: RECT, q: RECT) -> bool {
    is_fullscreen_window_with_tol(class, style, zoomed, r, q, 0, false)
}

/// Returns `true` ONLY when a visible, non-minimized, non-cloaked, non-shell, non-BLJ window
/// covers `mon` (`<= 2px` tolerance on all 4 edges) and has true fullscreen style
/// (corroborating with `SHQueryUserNotificationState` when `rcWork == rcMonitor`).
pub fn is_fullscreen_on(mon: &crate::util::Monitor) -> bool {
    unsafe {
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let has_mi = mon.id != 0 && GetMonitorInfoW(HMONITOR(mon.id as _), &mut mi).as_bool();
        let mon_rect = RECT { left: mon.x, top: mon.y, right: mon.x + mon.w, bottom: mon.y + mon.h };
        let work_eq_rect = has_mi && mi.rcWork == mi.rcMonitor;
        let quns_fullscreen = SHQueryUserNotificationState()
            .is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE);

        unsafe extern "system" fn collect(h: HWND, l: LPARAM) -> BOOL {
            unsafe { (*(l.0 as *mut Vec<HWND>)).push(h) };
            true.into()
        }
        let mut all: Vec<HWND> = Vec::with_capacity(128);
        let _ = EnumWindows(Some(collect), LPARAM(&mut all as *mut _ as isize));
        let self_pid = GetCurrentProcessId();

        for w in all {
            if !IsWindowVisible(w).as_bool() || IsIconic(w).as_bool() || cloaked(w) {
                continue;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(w, Some(&mut pid));
            if pid == self_pid {
                continue;
            }
            let ex = WINDOW_EX_STYLE(GetWindowLongW(w, GWL_EXSTYLE) as u32);
            if overlay_style(ex) {
                continue;
            }
            let cls = class(w);
            if is_excluded_class(&cls) {
                continue;
            }
            let mut r = RECT::default();
            if GetWindowRect(w, &mut r).is_err() || r.right - r.left < 64 || r.bottom - r.top < 64 {
                continue;
            }
            if mon.id != 0 && MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST).0 as isize != mon.id {
                continue;
            }
            // Topmost real window on this monitor decides; a floating or normal maximized window
            // on top means the monitor is NOT in fullscreen mode.
            if !rect_covers_bounds(r, mon_rect.left, mon_rect.top, mon_rect.right, mon_rect.bottom, 2) {
                return false;
            }
            let style = WINDOW_STYLE(GetWindowLongW(w, GWL_STYLE) as u32);
            let zoomed = IsZoomed(w).as_bool();
            let quns = work_eq_rect && quns_fullscreen;
            return is_fullscreen_window_with_tol(&cls, style, zoomed, r, mon_rect, 2, quns);
        }
        false
    }
}

/// Returns `true` when `h` is a visible, non-minimized, non-cloaked, non-excluded,
/// non-BLJ maximized (`IsZoomed`) window whose primary monitor is `mon_id`.
pub fn is_maximized_on(h: isize, mon_id: isize) -> bool {
    if h == 0 || mon_id == 0 {
        return false;
    }
    unsafe {
        let w = hwnd(h);
        if !IsWindowVisible(w).as_bool() || IsIconic(w).as_bool() || cloaked(w) {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(w, Some(&mut pid));
        if pid == GetCurrentProcessId() || is_excluded_class(&class(w)) {
            return false;
        }
        let ex = WINDOW_EX_STYLE(GetWindowLongW(w, GWL_EXSTYLE) as u32);
        if overlay_style(ex) {
            return false;
        }
        MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST).0 as isize == mon_id && IsZoomed(w).as_bool()
    }
}

/// Expands a maximized window to cover the full monitor bounds (`mon.x..mon.x+mon.w`, `mon.y..mon.y+mon.h`)
/// when `Hide::Covered` hides the bar, accounting for invisible DWM frame overhang and using `SWP_NOSENDCHANGING`
/// so `DefWindowProc` does not clamp a `WS_MAXIMIZE` window back to `rcWork`.
pub fn expand_maximized_to_monitor(h: isize, mon: &crate::util::Monitor) {
    if !is_maximized_on(h, mon.id) {
        return;
    }
    unsafe {
        let w = hwnd(h);
        let mut r = RECT::default();
        if GetWindowRect(w, &mut r).is_err() {
            return;
        }
        let mut frame = r;
        let _ = DwmGetWindowAttribute(
            w,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut frame as *mut _ as _,
            size_of::<RECT>() as u32,
        );
        let pad_left = (frame.left - r.left).max(0);
        let pad_top = (frame.top - r.top).max(0);
        let pad_right = (r.right - frame.right).max(0);
        let pad_bottom = (r.bottom - frame.bottom).max(0);
        let mon_right = mon.x + mon.w;
        let mon_bottom = mon.y + mon.h;
        if frame.top <= mon.y && frame.bottom >= mon_bottom && frame.left <= mon.x && frame.right >= mon_right {
            return;
        }
        let target_x = mon.x - pad_left;
        let target_y = mon.y - pad_top;
        let target_w = (mon_right + pad_right) - target_x;
        let target_h = (mon_bottom + pad_bottom) - target_y;
        let _ = SetWindowPos(
            w,
            None,
            target_x,
            target_y,
            target_w,
            target_h,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSENDCHANGING | SWP_ASYNCWINDOWPOS,
        );
    }
}

/// Clamps a non-fullscreen, non-minimized window out of the reserved bar strip so floating
/// windows cannot overlap or hide behind the bar when `reserve_space` is active.
pub fn clamp_out_of_bar(h: isize, mon: &crate::util::Monitor, top: bool, strip_px: i32) {
    if h == 0 || strip_px <= 0 {
        return;
    }
    unsafe {
        let w = hwnd(h);
        if !IsWindowVisible(w).as_bool() || IsIconic(w).as_bool() || cloaked(w) {
            return;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(w, Some(&mut pid));
        if pid == GetCurrentProcessId() || is_excluded_class(&class(w)) {
            return;
        }
        let ex = WINDOW_EX_STYLE(GetWindowLongW(w, GWL_EXSTYLE) as u32);
        if overlay_style(ex) || fullscreen(h).is_some() {
            return;
        }
        if MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST).0 as isize != mon.id {
            return;
        }
        let mut r = RECT::default();
        if GetWindowRect(w, &mut r).is_err() {
            return;
        }
        let ww = r.right - r.left;
        let wh = r.bottom - r.top;
        if ww <= 0 || wh <= 0 {
            return;
        }
        let (new_y, new_h) = if top {
            let min_y = mon.y + strip_px;
            if r.top >= min_y {
                return;
            }
            let max_h = (mon.y + mon.h - min_y).max(120);
            (min_y, wh.min(max_h))
        } else {
            let max_bottom = mon.y + mon.h - strip_px;
            if r.bottom <= max_bottom {
                return;
            }
            let max_h = (max_bottom - mon.y).max(120);
            let clamped_h = wh.min(max_h);
            ((max_bottom - clamped_h).max(mon.y), clamped_h)
        };
        let _ = SetWindowPos(
            w,
            None,
            r.left,
            new_y,
            ww,
            new_h,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        );
    }
}

/// The monitor a window covers completely, taskbar area included.
pub fn fullscreen(h: isize) -> Option<isize> {
    unsafe {
        let w = hwnd(h);
        if h == 0 || !IsWindowVisible(w).as_bool() || IsIconic(w).as_bool() || cloaked(w) {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(w, Some(&mut pid));
        if pid == GetCurrentProcessId() {
            return None;
        }
        let ex = WINDOW_EX_STYLE(GetWindowLongW(w, GWL_EXSTYLE) as u32);
        if overlay_style(ex) {
            return None;
        }
        let mut r = RECT::default();
        GetWindowRect(w, &mut r).ok()?;
        let m = MonitorFromWindow(w, MONITOR_DEFAULTTONULL);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(m, &mut i).as_bool() {
            return None;
        }
        let style = WINDOW_STYLE(GetWindowLongW(w, GWL_STYLE) as u32);
        let quns = i.rcWork == i.rcMonitor && SHQueryUserNotificationState().is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE);
        is_fullscreen_window_with_tol(&class(w), style, IsZoomed(w).as_bool(), r, i.rcMonitor, 2, quns).then_some(m.0 as isize)
    }
}
/// Does what is visible of a window reach into this part of a monitor (`left, top, right, bottom`)?
pub fn reaches(h: isize, monitor: isize, (l, t, r, b): (i32, i32, i32, i32)) -> bool {
    unsafe {
        let w = hwnd(h);
        if !IsWindowVisible(w).as_bool() || IsIconic(w).as_bool() || cloaked(w) {
            return false;
        }
        // A maximised window hangs a little over the edges, into the next monitor.
        if IsZoomed(w).as_bool() && MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST).0 as isize != monitor {
            return false;
        }
        let mut q = RECT::default();
        // Without the invisible edges that are there to be grabbed.
        if DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut q as *mut _ as _, size_of::<RECT>() as u32).is_err() && GetWindowRect(w, &mut q).is_err() {
            return false;
        }
        q.left < r && q.right > l && q.top < b && q.bottom > t
    }
}
/// Windows itself says a full-screen game is running.
pub fn game_running() -> bool {
    unsafe { SHQueryUserNotificationState().is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN) }
}
/// Windows keeps a list of the games it has seen, for its Game Bar and Game Mode. It knows those that come from no shop
/// and those that fill the screen with an ordinary window. `exe` is a full path in small letters.
pub fn listed_game(exe: &str) -> bool {
    const LIST: &str = r"System\GameConfigStore\Children";
    /// A game started for the first time may join the list a moment later, so a no is asked about again.
    const AGAIN: Duration = Duration::from_secs(5);
    thread_local!(static LAST: RefCell<(String, bool, Option<Instant>)> = const { RefCell::new((String::new(), false, None)) });
    if exe.is_empty() {
        return false;
    }
    LAST.with_borrow_mut(|last| {
        if last.0 != exe || !last.1 && last.2.is_none_or(|t| t.elapsed() > AGAIN) {
            let yes = reg_keys(HKEY_CURRENT_USER, LIST).iter().any(|k| reg_text(HKEY_CURRENT_USER, &format!("{LIST}\\{k}"), "MatchedExeFullPath").is_some_and(|p| p.to_lowercase() == exe));
            *last = (exe.into(), yes, Some(Instant::now()));
        }
        last.1
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    /// Something appeared, disappeared, moved between desktops, was dropped somewhere or minimised.
    List,
    /// A window finished moving or resizing.
    MovedWindow(isize),
    /// A window was minimized externally (e.g. via its title-bar minimize button).
    Minimized(isize),
    /// Another process took the foreground.
    Foreground,
    /// The window in front moved or changed size; only with `FOLLOW`.
    Moved,
    /// A taskbar window of Explorer was shown.
    Taskbar,
}

/// Report `Change::Moved` as well.
pub static FOLLOW: AtomicBool = AtomicBool::new(false);
/// While a window is dragged it moves with every step of the mouse; this often is enough.
const MOVES: Duration = Duration::from_millis(50);

thread_local! {
    static POST: RefCell<Option<Post<Change>>> = const { RefCell::new(None) };
    static FOLLOWED: Cell<Option<HWINEVENTHOOK>> = const { Cell::new(None) };
    static MOVED: Cell<Option<Instant>> = const { Cell::new(None) };
    static SHOWN: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn snap_worker() -> &'static Sender<isize> {
    static TX: OnceLock<Sender<isize>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = channel::<isize>();
        crate::util::thread("snap", move || {
            let capture_one = |h: isize, min_age: Duration| {
                if !genie_enabled() || h == 0 {
                    return;
                }
                let w = hwnd(h);
                unsafe {
                    if !IsWindow(Some(w)).as_bool() || IsIconic(w).as_bool() || IsHungAppWindow(w).as_bool() || !on_taskbar(w) {
                        return;
                    }
                    let fresh = snap_cache()
                        .lock()
                        .ok()
                        .is_some_and(|m| m.get(&h).is_some_and(|s| s.at.elapsed() < min_age));
                    if fresh {
                        return;
                    }
                    let mut wr = RECT::default();
                    if GetWindowRect(w, &mut wr).is_err() || wr.right - wr.left < 64 || wr.bottom - wr.top < 64 {
                        return;
                    }
                    if let Some(s) = capture_window_bgra(w, wr.right - wr.left, wr.bottom - wr.top) {
                        cache_insert(h, s);
                    }
                }
            };
            while let Ok(mut h) = rx.recv() {
                if !genie_enabled() {
                    while rx.try_recv().is_ok() {}
                    continue;
                }
                // Coalesce burst events.
                while let Ok(next) = rx.try_recv() {
                    if h == 0 {
                        h = next;
                    } else if next != 0 {
                        capture_one(h, Duration::from_secs(3));
                        h = next;
                    }
                }
                if h != 0 {
                    capture_one(h, Duration::from_secs(3));
                } else {
                    unsafe extern "system" fn collect(w: HWND, l: LPARAM) -> BOOL {
                        unsafe { (*(l.0 as *mut Vec<HWND>)).push(w) };
                        true.into()
                    }
                    let mut all = Vec::with_capacity(64);
                    unsafe {
                        let _ = EnumWindows(Some(collect), LPARAM(&mut all as *mut _ as isize));
                    }
                    let mut taken = 0usize;
                    for w in all {
                        if taken >= 2 || !genie_enabled() {
                            break;
                        }
                        let wh = id(w);
                        let need = unsafe {
                            IsWindowVisible(w).as_bool()
                                && !IsIconic(w).as_bool()
                                && !IsHungAppWindow(w).as_bool()
                                && on_taskbar(w)
                                && snap_cache().lock().ok().is_some_and(|m| m.get(&wh).is_none_or(|s| s.at.elapsed() >= Duration::from_secs(15)))
                        };
                        if need {
                            capture_one(wh, Duration::from_secs(15));
                            taken += 1;
                        }
                    }
                }
            }
        });
        tx
    })
}

/// Watch for what the shell hook does not report. Runs on its own thread; costs nothing while nothing happens.
pub fn watch(post: Post<Change>) {
    unsafe extern "system" fn hook(_: HWINEVENTHOOK, ev: u32, h: HWND, obj: i32, child: i32, _: u32, _: u32) {
        if obj != OBJID_WINDOW.0 || child != 0 || h.is_invalid() {
            return;
        }
        let what = match ev {
            EVENT_SYSTEM_FOREGROUND => {
                follow(h);
                if genie_enabled() {
                    let _ = snap_worker().send(id(h));
                }
                Change::Foreground
            }
            EVENT_SYSTEM_MINIMIZESTART => {
                let wh = id(h);
                let mut from_titlebar = false;
                unsafe {
                    let mut pt = POINT::default();
                    let mut r = RECT::default();
                    if GetCursorPos(&mut pt).is_ok() && GetWindowRect(h, &mut r).is_ok() {
                        from_titlebar = pt.x >= r.left && pt.x <= r.right && pt.y >= r.top - 8 && pt.y <= r.top + 64;
                    }
                }
                if genie_enabled() && from_titlebar && !was_recent_genie_min(wh) {
                    Change::Minimized(wh)
                } else {
                    Change::List
                }
            }
            // It may be on another screen now, which changes the list, and may need clamping out of the bar.
            EVENT_SYSTEM_MOVESIZEEND => Change::MovedWindow(id(h)),
            EVENT_OBJECT_LOCATIONCHANGE => {
                let now = Instant::now();
                if unsafe { GetAncestor(h, GA_ROOT) } != h || MOVED.get().is_some_and(|t| now - t < MOVES) {
                    return;
                }
                MOVED.set(Some(now));
                Change::Moved
            }
            EVENT_OBJECT_SHOW => {
                if !matches!(class(h).as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
                    return;
                }
                // Explorer may show it as often as we hide it. Whoever hears of it looks again a little later.
                let now = Instant::now();
                if SHOWN.get().is_some_and(|t| now - t < MOVES) {
                    return;
                }
                SHOWN.set(Some(now));
                Change::Taskbar
            }
            _ => Change::List,
        };
        POST.with_borrow(|p| {
            if let Some(p) = p {
                p(what)
            }
        });
    }
    /// Places are reported for everything that moves, the pointer included, so listen to one thread only.
    fn follow(h: HWND) {
        unsafe {
            if let Some(old) = FOLLOWED.take() {
                let _ = UnhookWinEvent(old);
            }
            if FOLLOW.load(Relaxed) {
                let thread = GetWindowThreadProcessId(h, None);
                if thread != 0 {
                    let e = EVENT_OBJECT_LOCATIONCHANGE;
                    FOLLOWED.set(Some(SetWinEventHook(e, e, None, Some(hook), 0, thread, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS)));
                }
            }
        }
    }
    crate::util::thread("windows", move || unsafe {
        POST.set(Some(post));
        for (a, b) in [
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW),
        ] {
            SetWinEventHook(a, b, None, Some(hook), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
        }
        follow(GetForegroundWindow());
        if genie_enabled() {
            let _ = snap_worker().send(0);
        }
        let mut m = MSG::default();
        SetTimer(None, 1, 10_000, None);
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            if m.message == WM_TIMER && genie_enabled() {
                let _ = snap_worker().send(0);
            }
            DispatchMessageW(&m);
        }
    });
}

/// A readable name for a program without one: its file description, else the file name.
pub fn describe(exe: &str) -> String {
    use windows::Win32::Storage::FileSystem::*;
    let read = || unsafe {
        let p = HSTRING::from(exe);
        let n = GetFileVersionInfoSizeW(&p, None);
        if n == 0 {
            return None;
        }
        let mut b = vec![0u8; n as usize];
        GetFileVersionInfoW(&p, None, n, b.as_mut_ptr() as _).ok()?;
        let (mut q, mut len) = (std::ptr::null_mut(), 0u32);
        if !VerQueryValueW(b.as_ptr() as _, w!(r"\VarFileInfo\Translation"), &mut q, &mut len).as_bool() || len < 4 {
            return None;
        }
        let t = std::slice::from_raw_parts(q as *const u16, 2);
        let key = HSTRING::from(format!(r"\StringFileInfo\{:04x}{:04x}\FileDescription", t[0], t[1]));
        if !VerQueryValueW(b.as_ptr() as _, &key, &mut q, &mut len).as_bool() || len < 2 {
            return None;
        }
        let s = text(std::slice::from_raw_parts(q as *const u16, len as usize));
        (!s.trim().is_empty()).then(|| s.trim().to_string())
    };
    read().unwrap_or_else(|| file_stem(exe))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_windows_never_saw_as_a_game_is_not_listed() {
        assert!(!listed_game(""));
        assert!(!listed_game(r"c:\windows\explorer.exe"));
    }
    #[test]
    #[ignore = "needs a computer that has played something"]
    fn games_windows_has_seen_are_listed() {
        let list = r"System\GameConfigStore\Children";
        let all: Vec<_> = reg_keys(HKEY_CURRENT_USER, list).iter().filter_map(|k| reg_text(HKEY_CURRENT_USER, &format!("{list}\\{k}"), "MatchedExeFullPath")).collect();
        assert!(!all.is_empty());
        for p in all {
            assert!(listed_game(&p.to_lowercase()), "{p}");
        }
    }
    #[test]
    fn borderless_maximised_windows_are_not_full_screen() {
        let screen = RECT { left: 0, top: 0, right: 2560, bottom: 1600 };
        let over = RECT { left: -7, top: -7, right: 2567, bottom: 1607 };
        assert!(is_fullscreen_window("Chrome_WidgetWin_1", WS_POPUP, false, screen, screen));
        assert!(is_fullscreen_window("UnityWndClass", WINDOW_STYLE(0), false, screen, screen));
        assert!(is_fullscreen_window("Chrome_WidgetWin_1", WS_MAXIMIZE | WS_SYSMENU, true, screen, screen), "a video in a browser that was maximised");
        assert!(!is_fullscreen_window("Chrome_WidgetWin_1", WS_CAPTION | WS_THICKFRAME | WS_MAXIMIZE, true, over, screen));
        assert!(!is_fullscreen_window("Chrome_WidgetWin_1", WS_POPUP | WS_THICKFRAME | WS_MAXIMIZE, true, screen, screen));
        assert!(!is_fullscreen_window("Chrome_WidgetWin_1", WS_THICKFRAME, false, screen, screen));
        assert!(!is_fullscreen_window("IslandWindow", WS_POPUP, false, screen, screen));
        assert!(!is_fullscreen_window("Windows.UI.Core.CoreWindow", WS_POPUP, false, screen, screen));
    }
    #[test]
    fn click_through_and_overlay_styles() {
        assert!(click_through(WS_EX_TRANSPARENT | WS_EX_LAYERED));
        assert!(click_through(WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOPMOST));
        assert!(!click_through(WS_EX_TRANSPARENT));
        assert!(!click_through(WS_EX_LAYERED));
        assert!(!click_through(WINDOW_EX_STYLE(0)));
        assert!(overlay_style(WS_EX_TRANSPARENT | WS_EX_LAYERED));
        assert!(overlay_style(WS_EX_NOACTIVATE));
        assert!(!overlay_style(WS_EX_TOOLWINDOW));
        assert!(!overlay_style(WS_EX_TOPMOST));
    }
    #[test]
    fn fullscreen_tolerance_and_exclusions() {
        let mon = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let within_2px = RECT { left: 2, top: 1, right: 1918, bottom: 1079 };
        let floating = RECT { left: 100, top: 80, right: 1200, bottom: 800 };
        let work_area = RECT { left: 0, top: 0, right: 1920, bottom: 1032 };
        assert!(is_fullscreen_window_with_tol("UnityWndClass", WS_POPUP, false, within_2px, mon, 2, false));
        assert!(!is_fullscreen_window_with_tol("UnityWndClass", WS_POPUP, false, floating, mon, 2, false));
        assert!(!is_fullscreen_window_with_tol("Chrome_WidgetWin_1", WS_CAPTION | WS_THICKFRAME | WS_MAXIMIZE, true, work_area, mon, 2, false));
        assert!(!is_fullscreen_window_with_tol("BLJGlassShell", WS_POPUP, false, mon, mon, 2, false));
        assert!(!is_fullscreen_window_with_tol("DesktopClockWidget", WS_POPUP, false, mon, mon, 2, false));
        assert!(!is_fullscreen_window_with_tol("DesktopStatsWidget", WS_POPUP, false, mon, mon, 2, false));
        assert!(!is_fullscreen_window_with_tol("Shell_SecondaryTrayWnd", WS_POPUP, false, mon, mon, 2, false));
        // QUNS corroboration when rcWork == rcMonitor
        assert!(is_fullscreen_window_with_tol("GameWindow", WS_THICKFRAME, false, mon, mon, 2, true));
        // Normal maximized window when reserve_space = false (rcWork == rcMonitor, no QUNS) must NOT hide bar.
        assert!(!is_fullscreen_window_with_tol("Notepad", WS_CAPTION | WS_THICKFRAME | WS_MAXIMIZE, true, mon, mon, 2, false));
        // Borderless window slightly smaller than 2px tolerance must NOT hide bar.
        let outside_tol = RECT { left: 3, top: 0, right: 1920, bottom: 1080 };
        assert!(!is_fullscreen_window_with_tol("UnityWndClass", WS_POPUP, false, outside_tol, mon, 2, false));
    }
    #[test]
    fn snap_thumbnails_are_bounded() {
        assert_eq!(scaled_thumb_size(1920, 1080), (480, 270));
        assert_eq!(scaled_thumb_size(320, 200), (320, 200));
        set_genie_enabled(false);
        assert!(!genie_enabled());
        set_genie_enabled(true);
        assert!(genie_enabled());
    }
}
