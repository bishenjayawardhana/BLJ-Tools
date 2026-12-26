//! Native Win32 helpers:
//! - WDA_EXCLUDEFROMCAPTURE (prevents recursive glass mirror feedback loops)
//! - Active window / maximized / fullscreen / Reduce Transparency / Battery Saver detection
//! - Process Private Working Set RAM telemetry (for live < 20 MB verification)
//! - Desktop region capture (safe fallback GDI BitBlt over excluded HWND; upgradable to DXGI DD)

use std::mem::size_of;

use windows::core::Interface;
use windows::Win32::Foundation::{BOOL, HANDLE, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmGetWindowAttribute, DwmSetWindowAttribute,
    DWMWA_BORDER_COLOR, DWMWA_CLOAKED,
};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    GetMonitorInfoW, MonitorFromWindow, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, MONITORINFO, MONITOR_DEFAULTTOPRIMARY, SRCCOPY,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::ProcessStatus::{
    EmptyWorkingSet, GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_SET_VALUE, REG_BINARY, REG_OPTION_NON_VOLATILE, REG_SZ,
    RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, MOD_ALT, MOD_NOREPEAT, VK_SPACE};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Shell::{
    SHFileOperationW, ShellExecuteW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
    FO_DELETE, SHFILEOPSTRUCTW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetCursorPos, GetForegroundWindow, GetMessageW, GetWindowLongW,
    GetWindowRect, IsIconic, IsWindowVisible, SetWindowDisplayAffinity, GWL_EXSTYLE, GWL_STYLE,
    MSG, SW_SHOWNORMAL, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_HOTKEY, WS_EX_TOOLWINDOW, WS_MAXIMIZE,
};

use crate::state_machine::DesktopSignals;

/// Exclude our glass window from screen capture APIs so it can capture everything BEHIND it
/// with zero recursive mirror feedback loop.
pub fn exclude_window_from_capture(hwnd_raw: isize) -> Result<(), String> {
    set_capture_exclusion(hwnd_raw, true)
}

/// Toggle `WDA_EXCLUDEFROMCAPTURE` (hidden from Snipping Tool/OBS, live backdrop capture safe)
/// vs `WDA_NONE` (visible to Snipping Tool/OBS for screenshots & screen recording).
pub fn set_capture_exclusion(hwnd_raw: isize, exclude: bool) -> Result<(), String> {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let affinity = if exclude {
            WDA_EXCLUDEFROMCAPTURE
        } else {
            WDA_NONE
        };
        SetWindowDisplayAffinity(hwnd, affinity)
            .map_err(|e| format!("SetWindowDisplayAffinity({affinity:?}) failed: {e}"))
    }
}

/// Extend DWM glass sheet into the entire client area (`MARGINS = -1`) so DirectComposition
/// transparent surfaces composite cleanly without a white GDI redirection background.
pub fn extend_dwm_glass_sheet(hwnd_raw: isize) -> Result<(), String> {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        // Strip Windows 11's default 1px outer window border (DWMWA_COLOR_NONE = 0xFFFFFFFE)
        // so ONLY our floating Liquid Glass pills appear over the desktop!
        let border_none: u32 = 0xFFFF_FFFE;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &border_none as *const u32 as *const _,
            size_of::<u32>() as u32,
        );
        DwmExtendFrameIntoClientArea(hwnd, &margins)
            .map_err(|e| format!("DwmExtendFrameIntoClientArea failed: {e}"))
    }
}

/// Returns current global screen cursor position `(x, y)` in physical pixels.
/// Works even when the mouse is over another maximized window or click-through region.
pub fn cursor_screen_pos() -> Option<(i32, i32)> {
    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_ok() {
            Some((pt.x, pt.y))
        } else {
            None
        }
    }
}

/// Returns current process Working Set RAM in megabytes (MB).
pub fn current_ram_mb() -> f64 {
    unsafe {
        let mut pmc = PROCESS_MEMORY_COUNTERS::default();
        pmc.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        if GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb).is_ok() {
            pmc.WorkingSetSize as f64 / (1024.0 * 1024.0)
        } else {
            0.0
        }
    }
}

/// Check Windows Personalization "Transparency effects" registry toggle.
pub fn is_reduce_transparency_enabled() -> bool {
    unsafe {
        let subkey: Vec<u16> =
            "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
                .encode_utf16()
                .collect();
        let value: Vec<u16> = "EnableTransparency\0".encode_utf16().collect();
        let mut data: u32 = 1;
        let mut size: u32 = size_of::<u32>() as u32;
        let status = RegGetValueW(
            HKEY_CURRENT_USER,
            windows::core::PCWSTR(subkey.as_ptr()),
            windows::core::PCWSTR(value.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut _),
            Some(&mut size),
        );
        if status.is_ok() {
            data == 0
        } else {
            false
        }
    }
}

/// Check if Windows Battery Saver is currently ON.
pub fn is_battery_saver_active() -> bool {
    unsafe {
        let mut sps = SYSTEM_POWER_STATUS::default();
        if GetSystemPowerStatus(&mut sps).is_ok() {
            sps.SystemStatusFlag != 0
        } else {
            false
        }
    }
}

struct EnumState {
    self_hwnd: isize,
    has_visible: bool,
    has_maximized: bool,
}

unsafe fn is_desktop_or_shell_window(hwnd: HWND) -> bool {
    let mut buf = [0u16; 64];
    let len = GetClassNameW(hwnd, &mut buf);
    if len <= 0 {
        return false;
    }
    let class = String::from_utf16_lossy(&buf[..len as usize]);
    matches!(
        class.as_str(),
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Windows.UI.Core.CoreWindow"
            | "ApplicationManager_DesktopShellWindow"
    )
}

unsafe fn is_cloaked_window(hwnd: HWND) -> bool {
    let mut cloaked: u32 = 0;
    DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        &mut cloaked as *mut u32 as *mut _,
        size_of::<u32>() as u32,
    )
    .is_ok()
        && cloaked != 0
}

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let state = &mut *(lparam.0 as *mut EnumState);
    if hwnd.0 as isize == state.self_hwnd {
        return BOOL(1);
    }
    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() || is_cloaked_window(hwnd) {
        return BOOL(1);
    }
    if is_desktop_or_shell_window(hwnd) {
        return BOOL(1);
    }
    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    if (ex & WS_EX_TOOLWINDOW.0) != 0 {
        return BOOL(1);
    }
    let mut rect = RECT::default();
    if GetWindowRect(hwnd, &mut rect).is_ok() {
        let w = rect.right - rect.left;
        let h = rect.bottom - rect.top;
        if w > 120 && h > 80 {
            state.has_visible = true;
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            if (style & WS_MAXIMIZE.0) != 0 {
                state.has_maximized = true;
            }
        }
    }
    BOOL(1)
}

/// Poll current Windows desktop signals (visible, maximized, fullscreen, accessibility, power).
pub fn query_desktop_signals(self_hwnd: isize) -> DesktopSignals {
    let mut enum_state = EnumState {
        self_hwnd,
        has_visible: false,
        has_maximized: false,
    };
    unsafe {
        let _ = EnumWindows(
            Some(enum_windows_proc),
            LPARAM(&mut enum_state as *mut EnumState as isize),
        );
    }

    // Check if foreground window covers the entire monitor (borderless/exclusive fullscreen)
    // CRITICAL: Ignore Windows Desktop (`Progman`/`WorkerW`) and shell windows!
    let has_fullscreen_app = unsafe {
        let fg = GetForegroundWindow();
        if !fg.0.is_null()
            && fg.0 as isize != self_hwnd
            && !is_desktop_or_shell_window(fg)
            && !is_cloaked_window(fg)
        {
            let mut wrect = RECT::default();
            let mon = MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY);
            let mut minfo = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetWindowRect(fg, &mut wrect).is_ok() && GetMonitorInfoW(mon, &mut minfo).as_bool() {
                let m = minfo.rcMonitor;
                let style = GetWindowLongW(fg, GWL_STYLE) as u32;
                let is_borderless = (style & 0x00C00000) == 0; // no WS_CAPTION
                is_borderless
                    && wrect.left <= m.left
                    && wrect.top <= m.top
                    && wrect.right >= m.right
                    && wrect.bottom >= m.bottom
            } else {
                false
            }
        } else {
            false
        }
    };

    DesktopSignals {
        has_visible_window: enum_state.has_visible,
        has_maximized_window: enum_state.has_maximized,
        has_fullscreen_app,
        reduce_transparency: is_reduce_transparency_enabled(),
        battery_saver: is_battery_saver_active(),
    }
}

/// Capture the desktop rectangle `(x, y, width, height)` in RGBA8 format.
/// Because our overlay HWND has `WDA_EXCLUDEFROMCAPTURE`, the captured pixels are the clean
/// desktop & windows strictly behind our glass!
pub fn capture_desktop_region_rgba(x: i32, y: i32, width: u32, height: u32) -> Option<Vec<u8>> {
    if width == 0 || height == 0 {
        return None;
    }
    unsafe {
        let screen_dc = GetDC(HWND(std::ptr::null_mut()));
        if screen_dc.is_invalid() {
            return None;
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        let bmp = CreateCompatibleBitmap(screen_dc, width as i32, height as i32);
        let old = SelectObject(mem_dc, bmp);

        let ok = BitBlt(
            mem_dc,
            0,
            0,
            width as i32,
            height as i32,
            screen_dc,
            x,
            y,
            SRCCOPY,
        )
        .is_ok();

        let mut rgba = vec![0u8; (width * height * 4) as usize];
        if ok {
            let mut bi = BITMAPINFO::default();
            bi.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32), // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            GetDIBits(
                mem_dc,
                bmp,
                0,
                height,
                Some(rgba.as_mut_ptr() as *mut _),
                &mut bi,
                DIB_RGB_COLORS,
            );
            // Convert BGRA -> RGBA in place
            for px in rgba.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
                px[3] = 255;
            }
        }

        SelectObject(mem_dc, old);
        let _ = DeleteObject(bmp);
        let _ = DeleteDC(mem_dc);
        ReleaseDC(HWND(std::ptr::null_mut()), screen_dc);

        if ok {
            Some(rgba)
        } else {
            None
        }
    }
}

/// Launch any Windows application, `.lnk` shortcut, folder, or URL cleanly via `ShellExecuteW`.
pub fn launch_target(target: &str) -> Result<(), String> {
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let file: Vec<u16> = format!("{target}\0").encode_utf16().collect();
    unsafe {
        let res = ShellExecuteW(
            HWND(std::ptr::null_mut()),
            windows::core::PCWSTR(verb.as_ptr()),
            windows::core::PCWSTR(file.as_ptr()),
            windows::core::PCWSTR::null(),
            windows::core::PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        if (res.0 as isize) <= 32 {
            Err(format!("ShellExecuteW failed for '{target}' (code {})", res.0 as isize))
        } else {
            Ok(())
        }
    }
}

/// Spawn a zero-CPU blocking Win32 message thread that listens for global `Alt+Space`
/// and invokes `on_trigger` whenever pressed from any Windows application.
pub fn spawn_alt_space_hotkey<F>(on_trigger: F)
where
    F: Fn() + Send + 'static,
{
    std::thread::spawn(move || unsafe {
        const HOTKEY_ID: i32 = 0xB110;
        if RegisterHotKey(
            HWND(std::ptr::null_mut()),
            HOTKEY_ID,
            MOD_ALT | MOD_NOREPEAT,
            VK_SPACE.0 as u32,
        )
        .is_err()
        {
            eprintln!("Warning: Could not register global Alt+Space hotkey (may already be in use)");
            return;
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND(std::ptr::null_mut()), 0, 0).as_bool() {
            if msg.message == WM_HOTKEY && msg.wParam.0 as i32 == HOTKEY_ID {
                on_trigger();
            }
        }
    });
}

/// Copy UTF-8 text to the Windows clipboard (used for instant Calculator results).
pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    const CF_UNICODETEXT: u32 = 13;
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = wide.len() * std::mem::size_of::<u16>();

    unsafe {
        OpenClipboard(HWND(std::ptr::null_mut()))
            .map_err(|e| format!("OpenClipboard failed: {e}"))?;
        let _ = EmptyClipboard();

        let hmem = match GlobalAlloc(GMEM_MOVEABLE, byte_len) {
            Ok(h) => h,
            Err(e) => {
                let _ = CloseClipboard();
                return Err(format!("GlobalAlloc failed: {e}"));
            }
        };
        let ptr = GlobalLock(hmem);
        if !ptr.is_null() {
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr as *mut u16, wide.len());
            let _ = GlobalUnlock(hmem);
        }
        let res = SetClipboardData(CF_UNICODETEXT, HANDLE(hmem.0));
        let _ = CloseClipboard();
        res.map(|_| ())
            .map_err(|e| format!("SetClipboardData failed: {e}"))
    }
}

const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run\0";
const STARTUP_APPROVED_SUBKEY: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run\0";
const STARTUP_VALUE_NAME: &str = "BLJ_Tools\0";
const LEGACY_STARTUP_VALUE_NAME: &str = "BLJ_Win\0";

/// Format the HKCU Run startup command `"\"<exe>\" --startup"`.
pub fn format_startup_command(exe_path: &str) -> String {
    let trimmed = exe_path.trim().trim_matches('"');
    format!("\"{trimmed}\" --startup")
}

/// Interpret Windows `StartupApproved\Run` binary value: byte 0 `0x02` (even) = enabled,
/// `0x03` (odd) = disabled by Task Manager / Windows Settings.
#[inline]
pub fn is_startup_approved_enabled(bytes: &[u8]) -> bool {
    bytes.first().map(|&b| (b & 0x01) == 0).unwrap_or(true)
}

unsafe fn reg_has_sz_value(subkey: &str, name: &str) -> bool {
    let subkey_w: Vec<u16> = subkey.encode_utf16().collect();
    let value_w: Vec<u16> = name.encode_utf16().collect();
    let mut size: u32 = 0;
    RegGetValueW(
        HKEY_CURRENT_USER,
        windows::core::PCWSTR(subkey_w.as_ptr()),
        windows::core::PCWSTR(value_w.as_ptr()),
        RRF_RT_REG_SZ,
        None,
        None,
        Some(&mut size),
    )
    .is_ok()
}

unsafe fn reg_is_approved(name: &str) -> bool {
    let subkey_w: Vec<u16> = STARTUP_APPROVED_SUBKEY.encode_utf16().collect();
    let value_w: Vec<u16> = name.encode_utf16().collect();
    let mut buf = [0u8; 32];
    let mut size = buf.len() as u32;
    let status = RegGetValueW(
        HKEY_CURRENT_USER,
        windows::core::PCWSTR(subkey_w.as_ptr()),
        windows::core::PCWSTR(value_w.as_ptr()),
        RRF_RT_REG_BINARY,
        None,
        Some(buf.as_mut_ptr() as *mut _),
        Some(&mut size),
    );
    if status.is_ok() && size > 0 {
        is_startup_approved_enabled(&buf[..size as usize])
    } else {
        true
    }
}

/// Check whether BLJ Tools is registered and enabled to launch on Windows Startup
/// (`HKCU\...\Run\BLJ_Tools` reconciled with `Explorer\StartupApproved\Run`).
pub fn is_startup_enabled() -> bool {
    unsafe {
        if reg_has_sz_value(RUN_SUBKEY, STARTUP_VALUE_NAME) {
            return reg_is_approved(STARTUP_VALUE_NAME);
        }
        if reg_has_sz_value(RUN_SUBKEY, LEGACY_STARTUP_VALUE_NAME) {
            return reg_is_approved(LEGACY_STARTUP_VALUE_NAME);
        }
        false
    }
}

/// Backwards-compatible alias for `is_startup_enabled`.
pub fn is_auto_start_enabled() -> bool {
    is_startup_enabled()
}

/// Migrate legacy `"BLJ_Win"` Run entry (if present) to `"BLJ_Tools"` with `"\"<exe>\" --startup"`,
/// preserving Task Manager disabled state if `"BLJ_Win"` was disabled.
pub fn migrate_legacy_startup_entry(exe_path: &str) -> Result<bool, String> {
    unsafe {
        let has_legacy = reg_has_sz_value(RUN_SUBKEY, LEGACY_STARTUP_VALUE_NAME);
        if !has_legacy {
            return Ok(false);
        }
        let legacy_approved = reg_is_approved(LEGACY_STARTUP_VALUE_NAME);
        let has_new = reg_has_sz_value(RUN_SUBKEY, STARTUP_VALUE_NAME);
        if !has_new && !exe_path.trim().is_empty() {
            set_startup_enabled(true, exe_path)?;
            if !legacy_approved {
                // Preserve disabled state in StartupApproved\Run
                let approved_w: Vec<u16> = STARTUP_APPROVED_SUBKEY.encode_utf16().collect();
                let val_w: Vec<u16> = STARTUP_VALUE_NAME.encode_utf16().collect();
                let mut hkey = HKEY::default();
                if RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    windows::core::PCWSTR(approved_w.as_ptr()),
                    0,
                    None,
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE,
                    None,
                    &mut hkey,
                    None,
                )
                .is_ok()
                {
                    let disabled = [0x03u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
                    let _ = RegSetValueExW(
                        hkey,
                        windows::core::PCWSTR(val_w.as_ptr()),
                        0,
                        REG_BINARY,
                        Some(&disabled),
                    );
                    let _ = RegCloseKey(hkey);
                }
            }
        } else {
            // Just delete legacy BLJ_Win keys
            let run_w: Vec<u16> = RUN_SUBKEY.encode_utf16().collect();
            let leg_w: Vec<u16> = LEGACY_STARTUP_VALUE_NAME.encode_utf16().collect();
            let mut hkey = HKEY::default();
            if RegCreateKeyExW(
                HKEY_CURRENT_USER,
                windows::core::PCWSTR(run_w.as_ptr()),
                0,
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            )
            .is_ok()
            {
                let _ = RegDeleteValueW(hkey, windows::core::PCWSTR(leg_w.as_ptr()));
                let _ = RegCloseKey(hkey);
            }
            let app_w: Vec<u16> = STARTUP_APPROVED_SUBKEY.encode_utf16().collect();
            let mut h_app = HKEY::default();
            if RegCreateKeyExW(
                HKEY_CURRENT_USER,
                windows::core::PCWSTR(app_w.as_ptr()),
                0,
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut h_app,
                None,
            )
            .is_ok()
            {
                let _ = RegDeleteValueW(h_app, windows::core::PCWSTR(leg_w.as_ptr()));
                let _ = RegCloseKey(h_app);
            }
        }
        Ok(true)
    }
}

/// Owns a Win32 DirectComposition device, HWND target, and root visual so `wgpu` DX12 can
/// present via `SurfaceTargetUnsafe::CompositionVisual` (`CreateSwapChainForComposition`)
/// with genuine per-pixel `CompositeAlphaMode::PreMultiplied` transparency (zero white box!).
pub struct DirectCompositionHost {
    device: IDCompositionDevice,
    _target: IDCompositionTarget,
    visual: IDCompositionVisual,
}

impl DirectCompositionHost {
    pub fn new(hwnd_raw: isize) -> Result<Self, String> {
        unsafe {
            let device: IDCompositionDevice = DCompositionCreateDevice(None)
                .map_err(|e| format!("DCompositionCreateDevice failed: {e}"))?;
            let hwnd = HWND(hwnd_raw as *mut _);
            let target = device
                .CreateTargetForHwnd(hwnd, true)
                .map_err(|e| format!("CreateTargetForHwnd failed: {e}"))?;
            let visual = device
                .CreateVisual()
                .map_err(|e| format!("CreateVisual failed: {e}"))?;
            target
                .SetRoot(&visual)
                .map_err(|e| format!("IDCompositionTarget::SetRoot failed: {e}"))?;
            device
                .Commit()
                .map_err(|e| format!("IDCompositionDevice::Commit failed: {e}"))?;
            Ok(Self {
                device,
                _target: target,
                visual,
            })
        }
    }

    /// Raw `IDCompositionVisual*` pointer for `wgpu::SurfaceTargetUnsafe::CompositionVisual`.
    pub fn visual_ptr(&self) -> *mut std::ffi::c_void {
        self.visual.as_raw()
    }

    pub fn commit(&self) {
        unsafe {
            let _ = self.device.Commit();
        }
    }
}

/// Safely move a file or folder to the Windows Recycle Bin (`FO_DELETE` + `FOF_ALLOWUNDO`).
pub fn move_to_recycle_bin(path: &str) -> Result<(), String> {
    // SHFileOperationW requires a double-null-terminated UTF-16 path list
    let mut wide: Vec<u16> = path.encode_utf16().collect();
    wide.push(0);
    wide.push(0);
    let mut op = SHFILEOPSTRUCTW {
        hwnd: HWND(std::ptr::null_mut()),
        wFunc: FO_DELETE,
        pFrom: windows::core::PCWSTR(wide.as_ptr()),
        pTo: windows::core::PCWSTR::null(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT).0 as u16,
        ..Default::default()
    };
    unsafe {
        let code = SHFileOperationW(&mut op);
        if code == 0 && !op.fAnyOperationsAborted.as_bool() {
            Ok(())
        } else {
            Err(format!("SHFileOperationW(RecycleBin) failed (code {code})"))
        }
    }
}

/// Release one-time startup/shader-compilation scratch pages back to Windows immediately.
/// Keeps idle Working Set RAM minimal after initialization and whenever hidden behind `Alt+Space`.
pub fn trim_working_set() {
    unsafe {
        let _ = EmptyWorkingSet(GetCurrentProcess());
    }
}

/// Lock the Windows workstation immediately (`Win+L` equivalent).
pub fn lock_workstation() -> Result<(), String> {
    unsafe {
        LockWorkStation().map_err(|e| format!("LockWorkStation failed: {e}"))
    }
}

/// Enable or disable BLJ Tools auto-start on Windows login (no admin rights required).
/// Registers `"BLJ_Tools"` = `"\"<exe_path>\" --startup"`, removes legacy `"BLJ_Win"`,
/// and reconciles `Explorer\StartupApproved\Run` (`0x02` enabled).
pub fn set_startup_enabled(enable: bool, exe_path: &str) -> Result<(), String> {
    unsafe {
        let subkey: Vec<u16> = RUN_SUBKEY.encode_utf16().collect();
        let value: Vec<u16> = STARTUP_VALUE_NAME.encode_utf16().collect();
        let legacy: Vec<u16> = LEGACY_STARTUP_VALUE_NAME.encode_utf16().collect();
        let mut hkey = HKEY::default();
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            windows::core::PCWSTR(subkey.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .ok()
        .map_err(|e| format!("RegCreateKeyExW failed: {e}"))?;

        // Always clean up legacy "BLJ_Win" entry
        let _ = RegDeleteValueW(hkey, windows::core::PCWSTR(legacy.as_ptr()));

        let result = if enable {
            let cmd = format!("{}\0", format_startup_command(exe_path));
            let wide: Vec<u16> = cmd.encode_utf16().collect();
            let bytes =
                std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
            RegSetValueExW(
                hkey,
                windows::core::PCWSTR(value.as_ptr()),
                0,
                REG_SZ,
                Some(bytes),
            )
            .ok()
            .map_err(|e| format!("RegSetValueExW failed: {e}"))
        } else {
            let _ = RegDeleteValueW(hkey, windows::core::PCWSTR(value.as_ptr()));
            Ok(())
        };
        let _ = RegCloseKey(hkey);

        // Reconcile Explorer\StartupApproved\Run
        let approved_subkey: Vec<u16> = STARTUP_APPROVED_SUBKEY.encode_utf16().collect();
        let mut h_approved = HKEY::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            windows::core::PCWSTR(approved_subkey.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut h_approved,
            None,
        )
        .is_ok()
        {
            let _ = RegDeleteValueW(h_approved, windows::core::PCWSTR(legacy.as_ptr()));
            if enable {
                let enabled_bytes = [0x02u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
                let _ = RegSetValueExW(
                    h_approved,
                    windows::core::PCWSTR(value.as_ptr()),
                    0,
                    REG_BINARY,
                    Some(&enabled_bytes),
                );
            } else {
                let _ = RegDeleteValueW(h_approved, windows::core::PCWSTR(value.as_ptr()));
            }
            let _ = RegCloseKey(h_approved);
        }

        result
    }
}

/// Backwards-compatible alias for `set_startup_enabled`.
pub fn set_auto_start(enable: bool, exe_path: &str) -> Result<(), String> {
    set_startup_enabled(enable, exe_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_command_quotes_and_appends_flag() {
        assert_eq!(
            format_startup_command(r"C:\Users\Test\AppData\Local\BLJ_Tools\blj-toolbox.exe"),
            r#""C:\Users\Test\AppData\Local\BLJ_Tools\blj-toolbox.exe" --startup"#
        );
        assert_eq!(
            format_startup_command(r#"  "C:\Program Files\BLJ\blj-toolbox.exe"  "#),
            r#""C:\Program Files\BLJ\blj-toolbox.exe" --startup"#
        );
    }

    #[test]
    fn startup_approved_byte_detection() {
        assert!(is_startup_approved_enabled(&[0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        assert!(is_startup_approved_enabled(&[0x06, 0, 0, 0]));
        assert!(!is_startup_approved_enabled(&[0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        assert!(!is_startup_approved_enabled(&[0x01]));
        assert!(is_startup_approved_enabled(&[]));
        // Short-slice and additional odd/even byte edge cases
        assert!(is_startup_approved_enabled(&[0x00]));
        assert!(is_startup_approved_enabled(&[0x02]));
        assert!(!is_startup_approved_enabled(&[0x03]));
        assert!(!is_startup_approved_enabled(&[0x07, 0x00]));
        assert!(!is_startup_approved_enabled(&[0xFF]));
        assert!(is_startup_approved_enabled(&[0x02, 0xFF, 0xFF]));
    }
}
