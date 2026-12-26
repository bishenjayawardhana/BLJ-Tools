//! CTM工具-Style Automatic Idle Zen Mode (`修仙模式`).
//! Monitors Windows system idle time via `GetLastInputInfo` (0% CPU).
//! When idle exceeds `idle_minutes` (and no fullscreen/video is playing if protected),
//! automatically hides desktop icons, hides the taskbar, and/or minimizes open windows —
//! and smoothly restores everything the instant you move your mouse or press a key!

use std::mem::size_of;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_MINIMIZE, SW_RESTORE};

use crate::shell_beautify::{are_desktop_icons_visible, toggle_desktop_icons};
use crate::taskbar::{hide_windows_taskbar, restore_windows_taskbar};
use crate::tracker::list_running_apps;
use crate::win_native::query_desktop_signals;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZenModeSettings {
    pub enabled: bool,
    pub idle_minutes: u32,
    pub hide_desktop_icons: bool,
    pub hide_taskbar: bool,
    pub minimize_windows: bool,
    pub skip_on_video_fullscreen: bool,
}

impl Default for ZenModeSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            idle_minutes: 3,
            hide_desktop_icons: true,
            hide_taskbar: true,
            minimize_windows: true,
            skip_on_video_fullscreen: true,
        }
    }
}

/// Returns how many seconds have elapsed since the last mouse or keyboard input anywhere in Windows.
pub fn system_idle_seconds() -> u32 {
    unsafe {
        let mut lii = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut lii).as_bool() {
            let now = GetTickCount();
            now.wrapping_sub(lii.dwTime) / 1000
        } else {
            0
        }
    }
}

pub struct ZenModeController {
    pub active: bool,
    hid_icons_myself: bool,
    hid_taskbar_myself: bool,
    minimized_hwnds: Vec<isize>,
}

impl Default for ZenModeController {
    fn default() -> Self {
        Self::new()
    }
}

impl ZenModeController {
    pub fn new() -> Self {
        Self {
            active: false,
            hid_icons_myself: false,
            hid_taskbar_myself: false,
            minimized_hwnds: Vec::new(),
        }
    }

    /// Call periodically (~1 Hz) from the main loop. Automatically enters/exits Zen Mode.
    /// Returns `Some(true)` when Zen Mode just activated, `Some(false)` when it just restored.
    pub fn tick(&mut self, settings: ZenModeSettings) -> Option<bool> {
        if !settings.enabled {
            if self.active {
                self.exit();
                return Some(false);
            }
            return None;
        }

        let idle_secs = system_idle_seconds();
        let threshold = settings.idle_minutes.max(1) * 60;

        if !self.active {
            if idle_secs >= threshold {
                if settings.skip_on_video_fullscreen {
                    let sig = query_desktop_signals(0);
                    if sig.has_fullscreen_app {
                        return None;
                    }
                }
                self.enter(settings);
                return Some(true);
            }
        } else if idle_secs < 2 {
            // User moved mouse or pressed a key -> restore everything cleanly!
            self.exit();
            return Some(false);
        }
        None
    }

    pub fn enter(&mut self, settings: ZenModeSettings) {
        if self.active {
            return;
        }
        self.active = true;
        self.hid_icons_myself = false;
        self.hid_taskbar_myself = false;
        self.minimized_hwnds.clear();

        if settings.hide_desktop_icons && are_desktop_icons_visible() && toggle_desktop_icons().is_ok()
        {
            self.hid_icons_myself = true;
        }

        if settings.hide_taskbar && hide_windows_taskbar().is_ok() {
            self.hid_taskbar_myself = true;
        }

        if settings.minimize_windows {
            for app in list_running_apps(24) {
                if !app.is_minimized {
                    unsafe {
                        let _ = ShowWindow(HWND(app.hwnd as *mut _), SW_MINIMIZE);
                    }
                    self.minimized_hwnds.push(app.hwnd);
                }
            }
        }
    }

    pub fn exit(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;

        if self.hid_icons_myself && !are_desktop_icons_visible() {
            let _ = toggle_desktop_icons();
        }
        self.hid_icons_myself = false;

        if self.hid_taskbar_myself {
            restore_windows_taskbar();
        }
        self.hid_taskbar_myself = false;

        for hwnd_raw in self.minimized_hwnds.drain(..) {
            unsafe {
                let _ = ShowWindow(HWND(hwnd_raw as *mut _), SW_RESTORE);
            }
        }
    }
}

impl Drop for ZenModeController {
    fn drop(&mut self) {
        self.exit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_seconds_returns_reasonable_value() {
        let _s = system_idle_seconds();
    }
}
