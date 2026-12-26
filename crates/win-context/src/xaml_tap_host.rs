//! Windows 11 Native XAML TAP Host & 8-Scenario Dynamic Taskbar Controller.
//! Connects `blj-toolbox.exe` to `blj_xaml_tap.dll` inside `explorer.exe` via Microsoft's
//! official `InitializeXamlDiagnosticsEx` API and shared memory `Local\BLJ_Tools_XamlTapState_v1`.

use std::ffi::c_void;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use windows::core::{s, w, GUID, HRESULT, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, BOOL, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_ALL_ACCESS, PAGE_READWRITE,
};
use windows::Win32::UI::Shell::{IAppVisibility, AppVisibility};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, GetClassNameW, GetWindowRect,
    GetWindowThreadProcessId, IsWindowVisible, PostMessageW, HWND_MESSAGE,
};

use crate::shell_beautify::{
    apply_native_taskbar_style, exe_name_for_hwnd_pub, NativeTaskbarStyle,
};
use crate::win_native::{is_battery_saver_active, query_desktop_signals};

pub const SHM_MAGIC: u32 = 0x424C_4A58;
pub const SHM_VERSION: u32 = 1;
pub const WM_BLJ_TAP_SYNC: u32 = 0x8000 + 0x42;

const CLSID_BLJ_XAML_TAP: GUID = GUID::from_u128(0xd7a4e2c1_8b59_4e3f_9a12_6c4f08e5b921);

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct XamlTapSharedState {
    pub magic: u32,
    pub version: u32,
    pub seq: u32,
    pub owner_pid: u32,

    pub tb_enabled: u8,
    pub tb_mode: u8, // 0=Normal, 1=Clear, 2=Blur, 3=Acrylic, 4=Opaque
    pub tb_show_border: u8,
    pub tb_autohide_tucked: u8,
    pub tb_color_argb: u32,

    pub tray_overflow_enabled: u8,
    pub tray_overflow_mode: u8,
    pub _pad0: [u8; 2],
    pub tray_overflow_argb: u32,

    pub taskview_bar_enabled: u8,
    pub taskview_bar_mode: u8,
    pub _pad1: [u8; 2],
    pub taskview_bar_argb: u32,

    pub hover_enabled: u8,
    pub hover_mode: u8,
    pub _pad2: [u8; 2],
    pub hover_lift_px: f32,
    pub hover_scale: f32,
    pub hover_speed: f32,

    pub restore_and_detach: u8,
    pub _pad3: [u8; 3],

    pub tap_attached: u32,
    pub tracked_taskbars: u32,
    pub tracked_overflows: u32,
    pub tracked_taskview_bars: u32,
    pub tracked_buttons: u32,
}

/// All 8 dynamic taskbar scenarios (in ascending priority order).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarScenario {
    Desktop = 0,
    VisibleWindow = 1,
    MaximizedWindow = 2,
    FullscreenApp = 3,
    StartOpened = 4,
    SearchOpened = 5,
    TaskViewOpened = 6,
    BatterySaver = 7,
}

impl TaskbarScenario {
    pub const ALL: [Self; 8] = [
        Self::Desktop,
        Self::VisibleWindow,
        Self::MaximizedWindow,
        Self::FullscreenApp,
        Self::StartOpened,
        Self::SearchOpened,
        Self::TaskViewOpened,
        Self::BatterySaver,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Desktop => "Desktop (Default Base State)",
            Self::VisibleWindow => "Visible Floating Window",
            Self::MaximizedWindow => "Maximized Window",
            Self::FullscreenApp => "Fullscreen App / Game / Video",
            Self::StartOpened => "Start Menu Opened",
            Self::SearchOpened => "Search Opened",
            Self::TaskViewOpened => "Task View / 3-Finger Desktops Opened",
            Self::BatterySaver => "Battery Saver Active",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::Desktop => "Taskbar appearance when viewing your clean desktop wallpaper",
            Self::VisibleWindow => "Overrides Desktop when any floating window is open on screen",
            Self::MaximizedWindow => "Overrides when any window is maximized (e.g. Acrylic/Opaque for readability)",
            Self::FullscreenApp => "Overrides when a borderless fullscreen game or video is active",
            Self::StartOpened => "Overrides immediately while the Windows Start Menu is open",
            Self::SearchOpened => "Overrides immediately while Windows Search is open",
            Self::TaskViewOpened => "Overrides when 3-finger swipe up / Win+Tab Task View is open",
            Self::BatterySaver => "Highest-priority override when Windows Energy Saver is active",
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            Self::Desktop => "Desktop",
            Self::VisibleWindow => "Visible Window",
            Self::MaximizedWindow => "Maximized",
            Self::FullscreenApp => "Fullscreen",
            Self::StartOpened => "Start Opened",
            Self::SearchOpened => "Search Opened",
            Self::TaskViewOpened => "Task View",
            Self::BatterySaver => "Battery Saver",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ScenarioRule {
    pub enabled: bool,
    pub style: u8,          // 0=Normal, 1=Clear, 2=Blur, 3=Acrylic, 4=Opaque
    pub tint_aabbggrr: u32, // Win32 0xAABBGGRR
    pub show_border: bool,  // 1px top border line
}

impl ScenarioRule {
    pub fn default_rules() -> [Self; 8] {
        [
            // 0: Desktop -> 100% True Clear, no top line!
            Self {
                enabled: true,
                style: 1,
                tint_aabbggrr: 0x8818_1412,
                show_border: false,
            },
            // 1: Visible Window -> disabled by default (falls back to Desktop Clear, user can enable!)
            Self {
                enabled: false,
                style: 1,
                tint_aabbggrr: 0x8818_1412,
                show_border: false,
            },
            // 2: Maximized Window -> disabled by default so Clear works out-of-the-box even with maximized apps unless user enables!
            Self {
                enabled: false,
                style: 3,
                tint_aabbggrr: 0xCC18_1412,
                show_border: true,
            },
            // 3: Fullscreen App
            Self {
                enabled: false,
                style: 4,
                tint_aabbggrr: 0xFF14_1418,
                show_border: false,
            },
            // 4: Start Opened
            Self {
                enabled: false,
                style: 3,
                tint_aabbggrr: 0xAA18_1412,
                show_border: false,
            },
            // 5: Search Opened
            Self {
                enabled: false,
                style: 3,
                tint_aabbggrr: 0xAA18_1412,
                show_border: false,
            },
            // 6: Task View Opened (3-finger swipe up -> Clear by default!)
            Self {
                enabled: false,
                style: 1,
                tint_aabbggrr: 0x8818_1412,
                show_border: false,
            },
            // 7: Battery Saver
            Self {
                enabled: false,
                style: 4,
                tint_aabbggrr: 0xFF14_1418,
                show_border: false,
            },
        ]
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct HoverAnimConfig {
    pub enabled: bool,
    pub mode: u8,       // 0=Float Up, 1=Float + Magnify, 2=Dock Wave (Neighbors Lift)
    pub lift_px: u8,    // 4..14 px (default 7)
    pub scale_pct: u16, // 100..135 % (default 118)
    pub speed_pct: u16, // 60..200 % (default 100)
}

impl Default for HoverAnimConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: 1,
            lift_px: 7,
            scale_pct: 118,
            speed_pct: 100,
        }
    }
}

impl HoverAnimConfig {
    pub fn mode_label(mode: u8) -> &'static str {
        match mode {
            0 => "Float Up",
            1 => "Float + Magnify",
            _ => "Dock Wave",
        }
    }
}

/// Convert Win32 `0xAABBGGRR` to XAML `0xAARRGGBB`.
pub fn aabbggrr_to_argb(c: u32) -> u32 {
    let a = (c >> 24) & 0xFF;
    let b = (c >> 16) & 0xFF;
    let g = (c >> 8) & 0xFF;
    let r = c & 0xFF;
    (a << 24) | (r << 16) | (g << 8) | b
}

/// Detect if `TranslucentTB.exe` is currently running (which conflicts on `explorer.exe`'s XAML tree).
pub fn is_translucent_tb_running() -> bool {
    #[cfg(windows)]
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = Command::new("tasklist");
    cmd.args(["/FI", "IMAGENAME eq TranslucentTB.exe", "/NH"]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.output()
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .to_ascii_lowercase()
                .contains("translucenttb.exe")
        })
        .unwrap_or(false)
}

/// Cleanly exit `TranslucentTB.exe` so BLJ Tools has exclusive control of the Win11 XAML taskbar.
pub fn stop_translucent_tb() -> bool {
    #[cfg(windows)]
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = Command::new("taskkill");
    cmd.args(["/IM", "TranslucentTB.exe", "/F"]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.status().map(|s| s.success()).unwrap_or(false)
}

/// Live detection of Start Menu open state via Microsoft's `IAppVisibility::IsLauncherVisible`.
pub fn is_start_menu_open() -> bool {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if let Ok(app_vis) = CoCreateInstance::<_, IAppVisibility>(&AppVisibility, None, CLSCTX_INPROC_SERVER)
        {
            if let Ok(vis) = app_vis.IsLauncherVisible() {
                return vis.as_bool();
            }
        }
        false
    }
}

/// Live detection of Search Opened & Task View Opened (`Win+Tab` / 3-finger swipe up).
pub fn query_shell_flyout_states() -> (bool, bool) {
    struct Ctx {
        search_open: bool,
        task_view_open: bool,
    }
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut cloaked: u32 = 0;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut _,
            size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
        {
            return BOOL(1);
        }
        let mut cbuf = [0u16; 96];
        let clen = GetClassNameW(hwnd, &mut cbuf);
        if clen <= 0 {
            return BOOL(1);
        }
        let class = String::from_utf16_lossy(&cbuf[..clen as usize]);
        let ctx = &mut *(lparam.0 as *mut Ctx);

        if class == "Windows.UI.Core.CoreWindow" {
            if exe_name_for_hwnd_pub(hwnd).as_deref() == Some("searchhost.exe") {
                ctx.search_open = true;
            }
        } else if (class == "XamlExplorerHostIslandWindow" || class == "MultitaskingViewFrame")
            && exe_name_for_hwnd_pub(hwnd).as_deref() == Some("explorer.exe")
        {
            let mut rc = RECT::default();
            if GetWindowRect(hwnd, &mut rc).is_ok() && (rc.right - rc.left) > 400 && (rc.bottom - rc.top) > 300 {
                ctx.task_view_open = true;
            }
        }
        BOOL(1)
    }

    let mut ctx = Ctx {
        search_open: false,
        task_view_open: false,
    };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut Ctx as isize));
    }
    (ctx.search_open, ctx.task_view_open)
}

/// Returns `true` when the primary taskbar is currently tucked off-screen in Windows Auto-Hide mode
/// (where Windows leaves only a 2px hover trigger strip at the edge of the monitor).
pub fn is_primary_taskbar_autohide_tucked() -> bool {
    unsafe {
        let Ok(tb) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) else {
            return false;
        };
        if tb.0.is_null() {
            return false;
        }
        let mut rc = RECT::default();
        if GetWindowRect(tb, &mut rc).is_err() {
            return false;
        }
        let mon = MonitorFromWindow(tb, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return false;
        }
        let m = mi.rcMonitor;
        let vis_w = (rc.right.min(m.right) - rc.left.max(m.left)).max(0);
        let vis_h = (rc.bottom.min(m.bottom) - rc.top.max(m.top)).max(0);
        vis_h <= 6 || vis_w <= 6
    }
}

/// Resolve which of the 8 dynamic taskbar scenarios is currently winning!
pub fn evaluate_active_scenario(
    self_hwnd: isize,
    rules: &[ScenarioRule; 8],
) -> (TaskbarScenario, ScenarioRule) {
    let sig = query_desktop_signals(self_hwnd);
    let start_open = if rules[TaskbarScenario::StartOpened as usize].enabled {
        is_start_menu_open()
    } else {
        false
    };
    let (search_open, taskview_open) = if rules[TaskbarScenario::SearchOpened as usize].enabled
        || rules[TaskbarScenario::TaskViewOpened as usize].enabled
    {
        query_shell_flyout_states()
    } else {
        (false, false)
    };
    let batt_saver = if rules[TaskbarScenario::BatterySaver as usize].enabled {
        is_battery_saver_active()
    } else {
        false
    };

    let active_flags: [(TaskbarScenario, bool); 7] = [
        (TaskbarScenario::BatterySaver, batt_saver),
        (TaskbarScenario::TaskViewOpened, taskview_open),
        (TaskbarScenario::SearchOpened, search_open),
        (TaskbarScenario::StartOpened, start_open),
        (TaskbarScenario::FullscreenApp, sig.has_fullscreen_app),
        (TaskbarScenario::MaximizedWindow, sig.has_maximized_window),
        (TaskbarScenario::VisibleWindow, sig.has_visible_window),
    ];

    for (scen, is_active) in active_flags {
        let r = rules[scen as usize];
        if r.enabled && is_active {
            return (scen, r);
        }
    }
    (TaskbarScenario::Desktop, rules[TaskbarScenario::Desktop as usize])
}

type InitializeXamlDiagnosticsExFn = unsafe extern "system" fn(
    end_point_name: PCWSTR,
    pid: u32,
    wsz_dll_xaml_diagnostics: PCWSTR,
    wsz_tap_dll_name: PCWSTR,
    tap_clsid: GUID,
    wsz_initialization_data: PCWSTR,
) -> HRESULT;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct SyncKey {
    tb_en: u8,
    tb_mode: u8,
    tb_bdr: u8,
    tucked: u8,
    tb_argb: u32,
    ov_en: u8,
    ov_style: u8,
    ov_argb: u32,
    tv_en: u8,
    tv_style: u8,
    tv_argb: u32,
    hv_en: u8,
    hv_mode: u8,
    hv_lift: u8,
    hv_scale: u16,
    hv_speed: u16,
}

pub struct XamlTapHost {
    shm_handle: HANDLE,
    shm_ptr: *mut XamlTapSharedState,
    tap_dll_path: Option<PathBuf>,
    attached_explorer_pid: u32,
    seq: u32,
    last_key: SyncKey,
}

impl XamlTapHost {
    pub fn new(embedded_dll_bytes: Option<&[u8]>) -> Self {
        let tap_dll_path = prepare_tap_dll_on_disk(embedded_dll_bytes);
        let (shm_handle, shm_ptr) = unsafe {
            let name = w!("Local\\BLJ_Tools_XamlTapState_v1");
            let h = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                size_of::<XamlTapSharedState>() as u32,
                name,
            )
            .unwrap_or_default();
            let ptr = if !h.is_invalid() && !h.0.is_null() {
                MapViewOfFile(h, FILE_MAP_ALL_ACCESS, 0, 0, size_of::<XamlTapSharedState>()).Value
                    as *mut XamlTapSharedState
            } else {
                std::ptr::null_mut()
            };
            if !ptr.is_null() {
                (*ptr).magic = SHM_MAGIC;
                (*ptr).version = SHM_VERSION;
                (*ptr).owner_pid = std::process::id();
                (*ptr).restore_and_detach = 0;
            }
            (h, ptr)
        };

        Self {
            shm_handle,
            shm_ptr,
            tap_dll_path,
            attached_explorer_pid: 0,
            seq: 1,
            last_key: SyncKey::default(),
        }
    }

    pub fn is_tap_attached(&self) -> bool {
        unsafe { !self.shm_ptr.is_null() && (*self.shm_ptr).tap_attached != 0 }
    }

    fn current_explorer_pid() -> Option<u32> {
        unsafe {
            let tb = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).ok()?;
            if tb.0.is_null() {
                return None;
            }
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(tb, Some(&mut pid));
            if pid != 0 {
                Some(pid)
            } else {
                None
            }
        }
    }

    fn tap_msg_windows_for_pid(exp_pid: u32) -> Vec<HWND> {
        let mut out = Vec::new();
        unsafe {
            let mut after = HWND(std::ptr::null_mut());
            while let Ok(w) =
                FindWindowExW(HWND_MESSAGE, after, w!("BLJ_XamlTapMsgWnd"), PCWSTR::null())
            {
                if w.0.is_null() {
                    break;
                }
                let mut pid = 0u32;
                GetWindowThreadProcessId(w, Some(&mut pid));
                if pid == exp_pid {
                    out.push(w);
                }
                after = w;
            }
        }
        out
    }

    pub fn ensure_injected(&mut self) -> bool {
        let Some(exp_pid) = Self::current_explorer_pid() else {
            return false;
        };
        if self.attached_explorer_pid == exp_pid && !Self::tap_msg_windows_for_pid(exp_pid).is_empty()
        {
            return true;
        }
        let Some(ref dll_path) = self.tap_dll_path else {
            return false;
        };
        if !dll_path.is_file() {
            return false;
        }

        unsafe {
            let Ok(wux) = LoadLibraryW(w!("Windows.UI.Xaml.dll")) else {
                return false;
            };
            let Some(proc) = GetProcAddress(wux, s!("InitializeXamlDiagnosticsEx")) else {
                return false;
            };
            let init_fn: InitializeXamlDiagnosticsExFn = std::mem::transmute(proc);
            let dll_str = format!("{}\0", dll_path.display());

            // Connect to ALL active XAML Island diagnostic endpoints in explorer.exe
            // (Win11 hosts Taskbar+Overflow on one endpoint and Win+Tab Task View Desktops Bar on another!).
            let mut any_ok = false;
            for idx in 1..=12 {
                let dll_w: Vec<u16> = dll_str.encode_utf16().collect();
                let ep: Vec<u16> = format!("VisualDiagConnection{idx}\0")
                    .encode_utf16()
                    .collect();
                let fn_addr = init_fn as usize;
                let hr = std::thread::spawn(move || {
                    let f: InitializeXamlDiagnosticsExFn = std::mem::transmute(fn_addr);
                    f(
                        PCWSTR(ep.as_ptr()),
                        exp_pid,
                        PCWSTR::null(),
                        PCWSTR(dll_w.as_ptr()),
                        CLSID_BLJ_XAML_TAP,
                        PCWSTR::null(),
                    )
                })
                .join()
                .unwrap_or(HRESULT(-1));

                if hr.is_ok() {
                    any_ok = true;
                } else if any_ok {
                    // Hit first non-existent endpoint (E_NOTFOUND) after attaching active islands -> done!
                    break;
                }
            }
            if any_ok {
                self.attached_explorer_pid = exp_pid;
                return true;
            }
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sync_state(
        &mut self,
        tb_master_on: bool,
        active_rule: ScenarioRule,
        autohide_tucked: bool,
        tray_overflow_on: bool,
        tray_overflow_style: u8,
        tray_overflow_tint: u32,
        taskview_bar_on: bool,
        taskview_bar_style: u8,
        taskview_bar_tint: u32,
        hover: HoverAnimConfig,
    ) {
        let any_needed = tb_master_on || tray_overflow_on || taskview_bar_on || hover.enabled;
        if any_needed {
            self.ensure_injected();
        }

        let tb_en = u8::from(tb_master_on && active_rule.enabled);
        let tb_mode = if tb_en != 0 { active_rule.style } else { 0 };
        let tb_bdr = u8::from(active_rule.show_border);
        let tucked = u8::from(autohide_tucked);
        let tb_argb = aabbggrr_to_argb(active_rule.tint_aabbggrr);

        let ov_en = u8::from(tray_overflow_on);
        let ov_argb = aabbggrr_to_argb(tray_overflow_tint);

        let tv_en = u8::from(taskview_bar_on);
        let tv_argb = aabbggrr_to_argb(taskview_bar_tint);

        let hv_en = u8::from(hover.enabled);

        let key = SyncKey {
            tb_en,
            tb_mode,
            tb_bdr,
            tucked,
            tb_argb,
            ov_en,
            ov_style: tray_overflow_style,
            ov_argb,
            tv_en,
            tv_style: taskview_bar_style,
            tv_argb,
            hv_en,
            hv_mode: hover.mode,
            hv_lift: hover.lift_px,
            hv_scale: hover.scale_pct,
            hv_speed: hover.speed_pct,
        };
        if key == self.last_key {
            return;
        }
        self.last_key = key;

        // Layer 2 (underneath XAML): Win32 `Shell_TrayWnd` accent policy
        if tb_en == 0 || tb_mode == 0 {
            let _ = apply_native_taskbar_style(NativeTaskbarStyle::Normal, 0);
        } else if tucked != 0 {
            // Auto-hidden tucked -> 100% alpha-zero transparent so NO colored 2px line peeks at bottom edge!
            let _ = apply_native_taskbar_style(NativeTaskbarStyle::Clear, 0x0000_0000);
        } else if tb_mode == 2 {
            // DWM Frosted Blur underneath clear XAML fill
            let _ = apply_native_taskbar_style(NativeTaskbarStyle::Blur, active_rule.tint_aabbggrr);
        } else {
            // Clear / XAML Acrylic / XAML Solid -> clear Win32 HWND beneath XAML!
            let _ = apply_native_taskbar_style(NativeTaskbarStyle::Clear, 0x0000_0000);
        }

        if self.shm_ptr.is_null() {
            return;
        }
        self.seq = self.seq.wrapping_add(1).max(1);
        unsafe {
            let s = &mut *self.shm_ptr;
            s.magic = SHM_MAGIC;
            s.version = SHM_VERSION;
            s.owner_pid = std::process::id();
            s.restore_and_detach = 0;

            s.tb_enabled = tb_en;
            s.tb_mode = tb_mode;
            s.tb_show_border = tb_bdr;
            s.tb_autohide_tucked = tucked;
            s.tb_color_argb = tb_argb;

            s.tray_overflow_enabled = ov_en;
            s.tray_overflow_mode = tray_overflow_style;
            s.tray_overflow_argb = ov_argb;

            s.taskview_bar_enabled = tv_en;
            s.taskview_bar_mode = taskview_bar_style;
            s.taskview_bar_argb = tv_argb;

            s.hover_enabled = hv_en;
            s.hover_mode = hover.mode;
            s.hover_lift_px = hover.lift_px as f32;
            s.hover_scale = hover.scale_pct as f32 / 100.0;
            s.hover_speed = hover.speed_pct as f32 / 100.0;

            std::sync::atomic::fence(std::sync::atomic::Ordering::Release);
            s.seq = self.seq;

            if let Some(pid) = Self::current_explorer_pid() {
                for msg_w in Self::tap_msg_windows_for_pid(pid) {
                    let _ = PostMessageW(msg_w, WM_BLJ_TAP_SYNC, WPARAM(0), LPARAM(0));
                }
            }
        }
    }

    pub fn restore_all_now(&mut self) {
        self.last_key = SyncKey::default();
        let _ = apply_native_taskbar_style(NativeTaskbarStyle::Normal, 0);
        if !self.shm_ptr.is_null() {
            self.seq = self.seq.wrapping_add(1).max(1);
            unsafe {
                let s = &mut *self.shm_ptr;
                s.tb_enabled = 0;
                s.tray_overflow_enabled = 0;
                s.taskview_bar_enabled = 0;
                s.hover_enabled = 0;
                s.restore_and_detach = 1;
                s.seq = self.seq;
                if let Some(pid) = Self::current_explorer_pid() {
                    for msg_w in Self::tap_msg_windows_for_pid(pid) {
                        let _ = PostMessageW(msg_w, WM_BLJ_TAP_SYNC, WPARAM(0), LPARAM(0));
                    }
                }
            }
        }
    }
}

impl Drop for XamlTapHost {
    fn drop(&mut self) {
        self.restore_all_now();
        unsafe {
            if !self.shm_ptr.is_null() {
                let _ = UnmapViewOfFile(windows::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS {
                    Value: self.shm_ptr as *mut c_void,
                });
                self.shm_ptr = std::ptr::null_mut();
            }
            if !self.shm_handle.is_invalid() && !self.shm_handle.0.is_null() {
                let _ = CloseHandle(self.shm_handle);
            }
        }
    }
}

fn fnv1a_32(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in bytes {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

fn prepare_tap_dll_on_disk(embedded_bytes: Option<&[u8]>) -> Option<PathBuf> {
    // 1. If embedded bytes provided, deploy content-hashed DLL to `%LOCALAPPDATA%\BLJ_Tools\`
    // so updates load cleanly even if an older DLL is still mapped in explorer.exe!
    if let Some(bytes) = embedded_bytes {
        if !bytes.is_empty() {
            let base = std::env::var("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|_| std::env::temp_dir());
            let dir = base.join("BLJ_Tools");
            let _ = std::fs::create_dir_all(&dir);
            let hash = fnv1a_32(bytes);
            let target_name = format!("blj_xaml_tap_{hash:08x}.dll");
            let target = dir.join(&target_name);

            // Opportunistically clean up any unlocked older `blj_xaml_tap*.dll` files
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for ent in entries.flatten() {
                    let fname = ent.file_name().to_string_lossy().into_owned();
                    if fname.starts_with("blj_xaml_tap")
                        && fname.ends_with(".dll")
                        && fname != target_name
                    {
                        let _ = std::fs::remove_file(ent.path());
                    }
                }
            }

            let already_same = std::fs::read(&target)
                .map(|existing| existing == bytes)
                .unwrap_or(false);
            if already_same || std::fs::write(&target, bytes).is_ok() {
                return Some(target);
            }
        }
    }

    // 2. Fallback: look adjacent to current executable (`target/.../release/blj_xaml_tap.dll`)
    if let Ok(exe) = std::env::current_exe() {
        let dir = exe.parent().unwrap_or_else(|| Path::new("."));
        let adj = dir.join("blj_xaml_tap.dll");
        if adj.is_file() {
            return Some(adj);
        }
    }
    None
}
