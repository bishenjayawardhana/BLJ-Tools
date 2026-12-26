//! Native Windows 10/11 Multi-Surface Shell Beautifier (CTM工具-style).
//! Applies real Win32 `SetWindowCompositionAttribute(WCA_ACCENT_POLICY)` (Clear / Blur / Acrylic / Opaque)
//! to Microsoft's native Windows 11/10 shell surfaces:
//!   - Taskbar (`Shell_TrayWnd`, `Shell_SecondaryTrayWnd`)
//!   - Start Menu (`StartMenuExperienceHost.exe`)
//!   - Search Window (`SearchHost.exe`)
//!   - Quick Settings / Notification Center (`ShellExperienceHost.exe`)
//!   - System Tray Overflow Flyout (`TopLevelWindowForOverflowXamlIsland`)
//! Plus 1-click Desktop Icon visibility toggle (`SHELLDLL_DefView`).

use std::ffi::c_void;
use std::mem::size_of;
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use windows::core::{s, w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM, POINT};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegGetValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, RRF_RT_REG_DWORD,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, GetClassNameW, GetCursorPos, GetWindowThreadProcessId,
    IsWindowVisible, ShowWindow, WindowFromPoint, SW_HIDE, SW_SHOW,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeTaskbarStyle {
    Normal,
    Clear,
    Blur,
    Acrylic,
    Opaque,
}

impl NativeTaskbarStyle {
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal (Default)",
            Self::Clear => "Clear (Transparent)",
            Self::Blur => "Blur (Frosted)",
            Self::Acrylic => "Acrylic (Glass)",
            Self::Opaque => "Opaque (Dark)",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Normal => Self::Clear,
            Self::Clear => Self::Blur,
            Self::Blur => Self::Acrylic,
            Self::Acrylic => Self::Opaque,
            Self::Opaque => Self::Normal,
        }
    }
}

/// Individual Windows 10/11 shell surfaces that can each have their own style & tint!
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellSurface {
    Taskbar = 0,
    StartMenu = 1,
    SearchCenter = 2,
    ControlCenter = 3,
    NotificationCenter = 4,
    SettingsApp = 5,
    MicrosoftIme = 6,
    FileExplorer = 7,
}

/// Apply independent (Style, Tint) rules to each enabled Windows 11 surface simultaneously!
pub fn apply_per_surface_beautify(rules: &[(ShellSurface, bool, NativeTaskbarStyle, u32)]) -> Result<(), String> {
    let set_wca = get_set_wca()?;
    let lookup = |s: ShellSurface| -> Option<(NativeTaskbarStyle, u32)> {
        rules
            .iter()
            .find(|&&(surf, on, _, _)| surf == s && on)
            .map(|&(_, _, st, tint)| (st, tint))
    };

    if let Some((st, tint)) = lookup(ShellSurface::Taskbar) {
        for hwnd in find_all_taskbars() {
            unsafe {
                apply_accent_to_hwnd(set_wca, hwnd, st, tint);
            }
        }
    }

    struct PerSurfCtx<'a> {
        set_wca: SetWindowCompositionAttributeFn,
        rules: &'a [(ShellSurface, bool, NativeTaskbarStyle, u32)],
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let ctx = &*(lparam.0 as *const PerSurfCtx<'_>);
        let find_rule = |target: ShellSurface| -> Option<(NativeTaskbarStyle, u32)> {
            ctx.rules
                .iter()
                .find(|&&(s, on, _, _)| s == target && on)
                .map(|&(_, _, st, tint)| (st, tint))
        };

        let mut cbuf = [0u16; 96];
        let clen = GetClassNameW(hwnd, &mut cbuf);
        if clen <= 0 {
            return BOOL(1);
        }
        let class = String::from_utf16_lossy(&cbuf[..clen as usize]);

        if class == "CabinetWClass" {
            if let Some((st, tint)) = find_rule(ShellSurface::FileExplorer) {
                apply_accent_to_hwnd(ctx.set_wca, hwnd, st, tint);
            } else {
                apply_accent_to_hwnd(ctx.set_wca, hwnd, NativeTaskbarStyle::Normal, 0);
            }
            return BOOL(1);
        }
        if class == "ApplicationFrameWindow" {
            if exe_name_for_hwnd(hwnd).as_deref() == Some("applicationframehost.exe") {
                if let Some((st, tint)) = find_rule(ShellSurface::SettingsApp) {
                    apply_accent_to_hwnd(ctx.set_wca, hwnd, st, tint);
                } else {
                    apply_accent_to_hwnd(ctx.set_wca, hwnd, NativeTaskbarStyle::Normal, 0);
                }
            }
            return BOOL(1);
        }
        if class == "Microsoft.IME.UIManager.CandidateWindow.Host" {
            if let Some((st, tint)) = find_rule(ShellSurface::MicrosoftIme) {
                apply_accent_to_hwnd(ctx.set_wca, hwnd, st, tint);
            }
            return BOOL(1);
        }
        // CRITICAL (Issues #3 & #5):
        // NEVER apply `WCA_ACCENT_POLICY` to `TopLevelWindowForOverflowXamlIsland` (paints ugly sharp
        // rectangular drop-shadow margin outside rounded Tray popup) or `explorer.exe`'s
        // `XamlExplorerHostIslandWindow` (3-Finger Touchpad Switcher / Alt+Tab — caused brown tint!).
        BOOL(1)
    }

    let ctx = PerSurfCtx { set_wca, rules };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&ctx as *const PerSurfCtx<'_> as isize));
    }
    Ok(())
}

/// Which Windows 10/11 native shell surfaces to beautify (all 7 CTM工具 Personalization surfaces!).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShellBeautifyTargets {
    pub taskbar: bool,
    pub start_menu: bool,
    pub search_window: bool,
    pub control_and_notify: bool,
    pub tray_overflow: bool,
    pub settings_app: bool,
    pub file_explorer: bool,
}

impl Default for ShellBeautifyTargets {
    fn default() -> Self {
        Self {
            taskbar: true,
            start_menu: true,
            search_window: true,
            control_and_notify: true,
            tray_overflow: true,
            settings_app: false,
            file_explorer: false,
        }
    }
}

#[repr(C)]
struct AccentPolicy {
    accent_state: u32,
    accent_flags: u32,
    gradient_color: u32, // 0xAABBGGRR
    animation_id: u32,
}

#[repr(C)]
struct WindowCompositionAttribData {
    attrib: u32,
    pv_data: *mut c_void,
    cb_data: usize,
}

type SetWindowCompositionAttributeFn =
    unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> BOOL;

const WCA_ACCENT_POLICY: u32 = 19;
const ACCENT_DISABLED: u32 = 0;
const ACCENT_ENABLE_GRADIENT: u32 = 1;
const ACCENT_ENABLE_TRANSPARENTGRADIENT: u32 = 2;
const ACCENT_ENABLE_BLURBEHIND: u32 = 3;
const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;

fn get_set_wca() -> Result<SetWindowCompositionAttributeFn, String> {
    unsafe {
        let user32 = GetModuleHandleW(w!("user32.dll"))
            .map_err(|e| format!("GetModuleHandleW(user32.dll) failed: {e}"))?;
        let proc = GetProcAddress(user32, s!("SetWindowCompositionAttribute"))
            .ok_or_else(|| "SetWindowCompositionAttribute not exported".to_string())?;
        Ok(std::mem::transmute(proc))
    }
}

unsafe fn apply_accent_to_hwnd(
    set_wca: SetWindowCompositionAttributeFn,
    hwnd: HWND,
    style: NativeTaskbarStyle,
    tint_aabbggrr: u32,
) {
    let (accent_state, accent_flags, gradient_color) = match style {
        NativeTaskbarStyle::Normal => (ACCENT_DISABLED, 0, 0),
        NativeTaskbarStyle::Clear => (ACCENT_ENABLE_TRANSPARENTGRADIENT, 2, tint_aabbggrr),
        NativeTaskbarStyle::Blur => (ACCENT_ENABLE_BLURBEHIND, 2, tint_aabbggrr),
        NativeTaskbarStyle::Acrylic => {
            let col = if (tint_aabbggrr >> 24) == 0 {
                0x8812_1620
            } else {
                tint_aabbggrr
            };
            (ACCENT_ENABLE_ACRYLICBLURBEHIND, 2, col)
        }
        NativeTaskbarStyle::Opaque => (ACCENT_ENABLE_GRADIENT, 2, 0xFF14_1822),
    };
    let mut policy = AccentPolicy {
        accent_state,
        accent_flags,
        gradient_color,
        animation_id: 0,
    };
    let mut data = WindowCompositionAttribData {
        attrib: WCA_ACCENT_POLICY,
        pv_data: &mut policy as *mut AccentPolicy as *mut c_void,
        cb_data: size_of::<AccentPolicy>(),
    };
    let _ = set_wca(hwnd, &mut data);
}

fn find_all_taskbars() -> Vec<HWND> {
    let mut bars = Vec::new();
    unsafe {
        if let Ok(primary) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) {
            if !primary.0.is_null() {
                bars.push(primary);
            }
        }
        let mut after = HWND(std::ptr::null_mut());
        while let Ok(sec) = FindWindowExW(
            HWND(std::ptr::null_mut()),
            after,
            w!("Shell_SecondaryTrayWnd"),
            PCWSTR::null(),
        ) {
            if sec.0.is_null() {
                break;
            }
            bars.push(sec);
            after = sec;
        }
    }
    bars
}

pub unsafe fn exe_name_for_hwnd_pub(hwnd: HWND) -> Option<String> {
    exe_name_for_hwnd(hwnd)
}

/// Clean up any stuck `WCA_ACCENT_POLICY` left on Windows 11's 3-Finger Touchpad Switcher
/// (`XamlExplorerHostIslandWindow` / `MultitaskingViewFrame`), System Tray Overflow
/// (`TopLevelWindowForOverflowXamlIsland`), or `CoreWindow` flyouts without restarting Explorer!
pub fn reset_stuck_shell_accents() {
    let Ok(set_wca) = get_set_wca() else {
        return;
    };
    unsafe extern "system" fn clean_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let set_wca: SetWindowCompositionAttributeFn = std::mem::transmute(lparam.0);
        let mut cbuf = [0u16; 96];
        let clen = GetClassNameW(hwnd, &mut cbuf);
        if clen <= 0 {
            return BOOL(1);
        }
        let class = String::from_utf16_lossy(&cbuf[..clen as usize]);
        if matches!(
            class.as_str(),
            "XamlExplorerHostIslandWindow"
                | "MultitaskingViewFrame"
                | "TopLevelWindowForOverflowXamlIsland"
                | "ControlCenterWindow"
                | "Windows.UI.Core.CoreWindow"
        ) {
            apply_accent_to_hwnd(set_wca, hwnd, NativeTaskbarStyle::Normal, 0);
        }
        BOOL(1)
    }
    unsafe {
        let _ = EnumWindows(Some(clean_proc), LPARAM(set_wca as usize as isize));
    }
}

unsafe fn exe_name_for_hwnd(hwnd: HWND) -> Option<String> {
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 {
        return None;
    }
    let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut buf = [0u16; 260];
    let mut len = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
    let _ = CloseHandle(handle);
    if !ok || len == 0 {
        return None;
    }
    let full = String::from_utf16_lossy(&buf[..len as usize]);
    Path::new(&full)
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_ascii_lowercase())
}

/// Apply Clear / Blur / Acrylic / Opaque / Normal directly to the native Windows taskbar(s).
pub fn apply_native_taskbar_style(style: NativeTaskbarStyle, tint_aabbggrr: u32) -> Result<(), String> {
    apply_shell_beautify(
        style,
        tint_aabbggrr,
        ShellBeautifyTargets {
            taskbar: true,
            start_menu: false,
            search_window: false,
            control_and_notify: false,
            tray_overflow: false,
            settings_app: false,
            file_explorer: false,
        },
    )
}

/// CTM工具-grade multi-surface beautifier: applies Clear / Blur / Acrylic / Normal to
/// Taskbar, Start Menu, Search, Quick Settings / Notifications, and System Tray Overflow!
pub fn apply_shell_beautify(
    style: NativeTaskbarStyle,
    tint_aabbggrr: u32,
    targets: ShellBeautifyTargets,
) -> Result<(), String> {
    let set_wca = get_set_wca()?;

    if targets.taskbar {
        for hwnd in find_all_taskbars() {
            unsafe {
                apply_accent_to_hwnd(set_wca, hwnd, style, tint_aabbggrr);
            }
        }
    }

    if targets.start_menu
        || targets.search_window
        || targets.control_and_notify
        || targets.tray_overflow
        || targets.settings_app
        || targets.file_explorer
    {
        struct FlyoutCtx {
            set_wca: SetWindowCompositionAttributeFn,
            style: NativeTaskbarStyle,
            tint: u32,
            targets: ShellBeautifyTargets,
        }
        unsafe extern "system" fn enum_flyouts(hwnd: HWND, lparam: LPARAM) -> BOOL {
            if !IsWindowVisible(hwnd).as_bool() {
                return BOOL(1);
            }
            let ctx = &*(lparam.0 as *const FlyoutCtx);
            let mut cbuf = [0u16; 96];
            let clen = GetClassNameW(hwnd, &mut cbuf);
            if clen <= 0 {
                return BOOL(1);
            }
            let class = String::from_utf16_lossy(&cbuf[..clen as usize]);

            // File Explorer (`CabinetWClass`)
            if ctx.targets.file_explorer && class == "CabinetWClass" {
                apply_accent_to_hwnd(ctx.set_wca, hwnd, ctx.style, ctx.tint);
                return BOOL(1);
            }

            // Windows Settings App (`ApplicationFrameWindow`)
            if ctx.targets.settings_app && class == "ApplicationFrameWindow" {
                if let Some(exe) = exe_name_for_hwnd(hwnd) {
                    if exe == "applicationframehost.exe" {
                        apply_accent_to_hwnd(ctx.set_wca, hwnd, ctx.style, ctx.tint);
                        return BOOL(1);
                    }
                }
            }

            // System Tray Overflow Flyout (Win11) + Microsoft IME Candidate Window
            if ctx.targets.tray_overflow
                && (class == "TopLevelWindowForOverflowXamlIsland"
                    || class == "Microsoft.IME.UIManager.CandidateWindow.Host")
            {
                apply_accent_to_hwnd(ctx.set_wca, hwnd, ctx.style, ctx.tint);
                return BOOL(1);
            }

            // Win11 XAML / CoreWindow shell flyouts (Start, Search, Quick Settings, Notifications)
            if class == "Windows.UI.Core.CoreWindow"
                || class == "XamlExplorerHostIslandWindow"
                || class == "ControlCenterWindow"
            {
                if let Some(exe) = exe_name_for_hwnd(hwnd) {
                    let matched = (ctx.targets.start_menu
                        && exe == "startmenuexperiencehost.exe")
                        || (ctx.targets.search_window && exe == "searchhost.exe")
                        || (ctx.targets.control_and_notify
                            && (exe == "shellexperiencehost.exe" || exe == "explorer.exe"));
                    if matched {
                        apply_accent_to_hwnd(ctx.set_wca, hwnd, ctx.style, ctx.tint);
                    }
                }
            }
            BOOL(1)
        }

        let ctx = FlyoutCtx {
            set_wca,
            style,
            tint: tint_aabbggrr,
            targets,
        };
        unsafe {
            let _ = EnumWindows(Some(enum_flyouts), LPARAM(&ctx as *const FlyoutCtx as isize));
        }
    }

    Ok(())
}

/// Locate the Windows Desktop `SysListView32` (desktop icons container) inside `Progman` or `WorkerW`.
unsafe fn find_desktop_listview() -> Option<HWND> {
    if let Ok(progman) = FindWindowW(w!("Progman"), PCWSTR::null()) {
        if !progman.0.is_null() {
            if let Ok(def_view) = FindWindowExW(
                progman,
                HWND(std::ptr::null_mut()),
                w!("SHELLDLL_DefView"),
                PCWSTR::null(),
            ) {
                if !def_view.0.is_null() {
                    if let Ok(lv) = FindWindowExW(
                        def_view,
                        HWND(std::ptr::null_mut()),
                        w!("SysListView32"),
                        PCWSTR::null(),
                    ) {
                        if !lv.0.is_null() {
                            return Some(lv);
                        }
                    }
                }
            }
        }
    }

    let mut found = HWND(std::ptr::null_mut());
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if let Ok(def_view) = FindWindowExW(
            hwnd,
            HWND(std::ptr::null_mut()),
            w!("SHELLDLL_DefView"),
            PCWSTR::null(),
        ) {
            if !def_view.0.is_null() {
                if let Ok(lv) = FindWindowExW(
                    def_view,
                    HWND(std::ptr::null_mut()),
                    w!("SysListView32"),
                    PCWSTR::null(),
                ) {
                    if !lv.0.is_null() {
                        *(lparam.0 as *mut HWND) = lv;
                        return BOOL(0);
                    }
                }
            }
        }
        BOOL(1)
    }
    let _ = EnumWindows(Some(enum_proc), LPARAM(&mut found as *mut HWND as isize));
    if !found.0.is_null() {
        Some(found)
    } else {
        None
    }
}

/// Returns true if Windows desktop icons are currently visible.
pub fn are_desktop_icons_visible() -> bool {
    unsafe {
        find_desktop_listview()
            .map(|lv| IsWindowVisible(lv).as_bool())
            .unwrap_or(true)
    }
}

/// Toggle Windows desktop icons visibility (CTM工具's signature instant desktop hide/show!).
pub fn toggle_desktop_icons() -> Result<bool, String> {
    unsafe {
        let lv = find_desktop_listview()
            .ok_or_else(|| "Could not locate Windows Desktop icon list".to_string())?;
        let currently_visible = IsWindowVisible(lv).as_bool();
        let _ = ShowWindow(lv, if currently_visible { SW_HIDE } else { SW_SHOW });
        Ok(!currently_visible)
    }
}

/// Read Win11 Taskbar Alignment (`true` = Left, `false` = Center).
pub fn is_taskbar_aligned_left() -> bool {
    unsafe {
        let sk: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced\0"
            .encode_utf16()
            .collect();
        let nm: Vec<u16> = "TaskbarAl\0".encode_utf16().collect();
        let mut data: u32 = 1;
        let mut size: u32 = size_of::<u32>() as u32;
        if RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sk.as_ptr()),
            PCWSTR(nm.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut _),
            Some(&mut size),
        )
        .is_ok()
        {
            data == 0
        } else {
            false
        }
    }
}

/// Set Win11 Taskbar Alignment (`true` = Left, `false` = Center). Applies immediately!
pub fn set_taskbar_aligned_left(left: bool) -> Result<(), String> {
    unsafe {
        let sk: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced\0"
            .encode_utf16()
            .collect();
        let nm: Vec<u16> = "TaskbarAl\0".encode_utf16().collect();
        let mut hkey = HKEY::default();
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sk.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .ok()
        .map_err(|e| format!("Failed opening Explorer\\Advanced: {e}"))?;
        let val: u32 = if left { 0 } else { 1 };
        let bytes = val.to_le_bytes();
        let res = RegSetValueExW(hkey, PCWSTR(nm.as_ptr()), 0, REG_DWORD, Some(&bytes));
        let _ = RegCloseKey(hkey);
        res.ok()
            .map_err(|e| format!("Failed setting TaskbarAl: {e}"))
    }
}

/// Background watcher for CTM工具's signature **Double-Click Empty Desktop to Hide/Show Icons**!
pub struct DesktopDoubleClickWatcher {
    running: Arc<AtomicBool>,
}

impl Default for DesktopDoubleClickWatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopDoubleClickWatcher {
    pub fn new() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    pub fn start(&self) {
        if self.running.swap(true, Ordering::SeqCst) {
            return;
        }
        let running = self.running.clone();
        std::thread::spawn(move || {
            let mut prev_down = false;
            let mut last_click: Option<(Instant, i32, i32)> = None;
            while running.load(Ordering::Relaxed) {
                let down = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
                if down && !prev_down {
                    let mut pt = POINT::default();
                    if unsafe { GetCursorPos(&mut pt).is_ok() } && is_point_on_desktop(pt) {
                        let now = Instant::now();
                        if let Some((t, lx, ly)) = last_click {
                            if now.duration_since(t) <= Duration::from_millis(420)
                                && (pt.x - lx).abs() <= 8
                                && (pt.y - ly).abs() <= 8
                            {
                                let _ = toggle_desktop_icons();
                                last_click = None;
                            } else {
                                last_click = Some((now, pt.x, pt.y));
                            }
                        } else {
                            last_click = Some((now, pt.x, pt.y));
                        }
                    } else {
                        last_click = None;
                    }
                }
                prev_down = down;
                std::thread::sleep(Duration::from_millis(20));
            }
        });
    }

    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
    }
}

impl Drop for DesktopDoubleClickWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

fn is_point_on_desktop(pt: POINT) -> bool {
    unsafe {
        let hwnd = WindowFromPoint(pt);
        if hwnd.0.is_null() {
            return false;
        }
        let mut buf = [0u16; 64];
        let len = GetClassNameW(hwnd, &mut buf);
        if len <= 0 {
            return false;
        }
        let class = String::from_utf16_lossy(&buf[..len as usize]);
        matches!(class.as_str(), "SysListView32" | "SHELLDLL_DefView" | "WorkerW" | "Progman")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taskbar_style_cycles_cleanly() {
        let s = NativeTaskbarStyle::Normal.next();
        assert_eq!(s, NativeTaskbarStyle::Clear);
        assert_eq!(s.next().next().next().next(), NativeTaskbarStyle::Normal);
    }
}
