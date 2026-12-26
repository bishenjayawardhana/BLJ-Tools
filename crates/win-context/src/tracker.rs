//! Live Windows running-app tracker & window focus/minimize switcher.
//! Filters out cloaked UWP background windows (`DWMWA_CLOAKED`), tool windows, and own process.

use std::collections::HashSet;
use std::mem::size_of;
use std::path::Path;

use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, GetWindow, GetWindowLongW, GetWindowTextLengthW,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow,
    ShowWindow, GWL_EXSTYLE, GW_OWNER, SW_MINIMIZE, SW_RESTORE, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};

#[derive(Debug, Clone)]
pub struct RunningApp {
    pub hwnd: isize,
    pub label: String,
    pub exe_path: String,
    pub is_minimized: bool,
    pub is_foreground: bool,
}

#[derive(Debug, Clone)]
pub struct PinnedTaskbarApp {
    pub label: String,
    pub shortcut_path: String,
}

/// Read the user's real Windows pinned taskbar shortcuts from
/// `%APPDATA%\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar`.
pub fn list_pinned_taskbar_apps(max_apps: usize) -> Vec<PinnedTaskbarApp> {
    let Ok(appdata) = std::env::var("APPDATA") else {
        return Vec::new();
    };
    let dir = Path::new(&appdata)
        .join("Microsoft")
        .join("Internet Explorer")
        .join("Quick Launch")
        .join("User Pinned")
        .join("TaskBar");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };

    let mut items: Vec<(String, PinnedTaskbarApp)> = Vec::new();
    let mut seen = HashSet::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_lnk = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("lnk"))
            .unwrap_or(false);
        if !is_lnk {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let key = stem.to_ascii_lowercase();
        if !seen.insert(key.clone()) {
            continue;
        }
        items.push((
            key,
            PinnedTaskbarApp {
                label: stem.to_string(),
                shortcut_path: path.to_string_lossy().into_owned(),
            },
        ));
    }
    items.sort_by(|a, b| a.0.cmp(&b.0));
    items
        .into_iter()
        .take(max_apps)
        .map(|(_, app)| app)
        .collect()
}

struct TrackerCtx {
    self_pid: u32,
    fg_hwnd: isize,
    seen_exes: HashSet<String>,
    apps: Vec<RunningApp>,
    max_apps: usize,
}

unsafe fn query_process_exe(pid: u32) -> Option<String> {
    let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut buf = [0u16; 512];
    let mut len = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
    let _ = CloseHandle(handle);
    if ok && len > 0 {
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    } else {
        None
    }
}

unsafe fn is_cloaked(hwnd: HWND) -> bool {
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

unsafe extern "system" fn enum_running_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut TrackerCtx);
    if ctx.apps.len() >= ctx.max_apps {
        return BOOL(0);
    }
    if !IsWindowVisible(hwnd).as_bool() || is_cloaked(hwnd) {
        return BOOL(1);
    }

    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    if (ex & WS_EX_TOOLWINDOW.0) != 0 {
        return BOOL(1);
    }
    // Skip owned secondary windows unless explicitly marked WS_EX_APPWINDOW
    if let Ok(owner) = GetWindow(hwnd, GW_OWNER) {
        if !owner.0.is_null() && (ex & WS_EX_APPWINDOW.0) == 0 {
            return BOOL(1);
        }
    }

    let title_len = GetWindowTextLengthW(hwnd);
    if title_len <= 0 {
        return BOOL(1);
    }

    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 || pid == ctx.self_pid {
        return BOOL(1);
    }

    let Some(exe_path) = query_process_exe(pid) else {
        return BOOL(1);
    };
    let exe_lower = exe_path.to_ascii_lowercase();
    // Skip Windows shell host internals
    if exe_lower.ends_with("\\applicationframehost.exe")
        || exe_lower.ends_with("\\textinputhost.exe")
        || exe_lower.ends_with("\\shellexperiencehost.exe")
        || exe_lower.ends_with("\\searchhost.exe")
    {
        return BOOL(1);
    }
    if !ctx.seen_exes.insert(exe_lower) {
        return BOOL(1);
    }

    let mut tbuf = vec![0u16; (title_len + 1) as usize];
    let n = GetWindowTextW(hwnd, &mut tbuf);
    let _title = String::from_utf16_lossy(&tbuf[..n.max(0) as usize]);

    let label = Path::new(&exe_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(pretty_exe_name)
        .unwrap_or_else(|| "App".into());

    ctx.apps.push(RunningApp {
        hwnd: hwnd.0 as isize,
        label,
        exe_path,
        is_minimized: IsIconic(hwnd).as_bool(),
        is_foreground: hwnd.0 as isize == ctx.fg_hwnd,
    });
    BOOL(1)
}

fn pretty_exe_name(stem: &str) -> String {
    match stem.to_ascii_lowercase().as_str() {
        "code" => "VS Code".into(),
        "chrome" => "Chrome".into(),
        "msedge" => "Edge".into(),
        "firefox" => "Firefox".into(),
        "explorer" => "Files".into(),
        "windowsterminal" | "wt" => "Terminal".into(),
        "spotify" => "Spotify".into(),
        "discord" => "Discord".into(),
        "antigravity" => "Antigravity".into(),
        "taskmgr" => "TaskMgr".into(),
        "argus" => "Argus".into(),
        "rustyfiles" => "RustyFiles".into(),
        _ => {
            let mut chars = stem.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => "App".into(),
            }
        }
    }
}

/// Enumerate up to `max_apps` deduplicated running top-level Windows applications.
pub fn list_running_apps(max_apps: usize) -> Vec<RunningApp> {
    unsafe {
        let fg = GetForegroundWindow().0 as isize;
        let mut ctx = TrackerCtx {
            self_pid: GetCurrentProcessId(),
            fg_hwnd: fg,
            seen_exes: HashSet::new(),
            apps: Vec::with_capacity(max_apps),
            max_apps,
        };
        let _ = EnumWindows(
            Some(enum_running_proc),
            LPARAM(&mut ctx as *mut TrackerCtx as isize),
        );
        ctx.apps
    }
}

/// Bring a running window to the foreground (restoring if minimized), or minimize if already active.
pub fn focus_or_toggle_window(hwnd_raw: isize) {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let fg = GetForegroundWindow();
        if fg == hwnd && !IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
        } else {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pretty_names_map_common_apps_cleanly() {
        assert_eq!(pretty_exe_name("WindowsTerminal"), "Terminal");
        assert_eq!(pretty_exe_name("chrome"), "Chrome");
        assert_eq!(pretty_exe_name("rustyfiles"), "RustyFiles");
        assert_eq!(pretty_exe_name("argus"), "Argus");
        assert_eq!(pretty_exe_name("notepad"), "Notepad");
    }
}
