//! Windows 10/11 safe Taskbar Hide & Restore.
//! Uses `ABM_SETSTATE(ABS_AUTOHIDE)` + ghosting (`WS_EX_LAYERED | WS_EX_TRANSPARENT`, alpha=0)
//! on `Shell_TrayWnd` and `Shell_SecondaryTrayWnd`, persisting the user's original auto-hide
//! preference in `%LOCALAPPDATA%\BLJ_Win\taskbar-original` so `--restore` or exit always restores it cleanly.

use std::fs;
use std::mem::size_of;
use std::path::PathBuf;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{BOOL, COLORREF, HWND};
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::UI::Shell::{
    SHAppBarMessage, ABM_GETSTATE, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetWindowLongPtrW, SetLayeredWindowAttributes, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, GWL_EXSTYLE, LWA_ALPHA, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SW_SHOW, WS_EX_LAYERED, WS_EX_TRANSPARENT,
};

const PRIMARY: PCWSTR = w!("Shell_TrayWnd");
const SECONDARY: PCWSTR = w!("Shell_SecondaryTrayWnd");
const GHOST_MASK: isize = (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as isize;

fn state_file() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    base.join("BLJ_Win").join("taskbar-original")
}

fn find_taskbars() -> Vec<HWND> {
    let mut bars = Vec::new();
    unsafe {
        if let Ok(primary) = FindWindowW(PRIMARY, PCWSTR::null()) {
            if !primary.0.is_null() {
                bars.push(primary);
            }
        }
        let mut after = HWND(std::ptr::null_mut());
        while let Ok(sec) = FindWindowExW(HWND(std::ptr::null_mut()), after, SECONDARY, PCWSTR::null()) {
            if sec.0.is_null() {
                break;
            }
            bars.push(sec);
            after = sec;
        }
    }
    bars
}

fn get_autohide() -> Option<bool> {
    unsafe {
        let mut abd = APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            ..Default::default()
        };
        let state = SHAppBarMessage(ABM_GETSTATE, &mut abd);
        Some((state & ABS_AUTOHIDE as usize) != 0)
    }
}

fn set_autohide(enable: bool) {
    unsafe {
        let primary = FindWindowW(PRIMARY, PCWSTR::null()).unwrap_or(HWND(std::ptr::null_mut()));
        let mut abd = APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: primary,
            lParam: windows::Win32::Foundation::LPARAM(if enable { ABS_AUTOHIDE as isize } else { 0 }),
            ..Default::default()
        };
        let _ = SHAppBarMessage(ABM_SETSTATE, &mut abd);
    }
}

fn ghost_bar(hwnd: HWND) {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | GHOST_MASK);
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA);
    }
}

fn unghost_bar(hwnd: HWND) {
    unsafe {
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex & !GHOST_MASK);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetWindowPos(
            hwnd,
            HWND(std::ptr::null_mut()),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
        );
    }
}

/// Hide all Windows taskbars safely (backing up the user's original auto-hide setting first).
pub fn hide_windows_taskbar() -> Result<(), String> {
    let bars = find_taskbars();
    if bars.is_empty() {
        return Err("No Windows taskbar found".into());
    }
    let file = state_file();
    if !file.exists() {
        if let Some(orig) = get_autohide() {
            if let Some(parent) = file.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(&file, if orig { "1" } else { "0" });
        }
    }
    set_autohide(true);
    for bar in bars {
        ghost_bar(bar);
    }
    Ok(())
}

/// Install a Win32 Console Ctrl Handler (`Ctrl+C`, `Ctrl+Break`, Terminal Close, Shutdown)
/// so the Windows taskbar is ALWAYS restored even if the user terminates the process from a terminal.
pub fn install_taskbar_restore_ctrl_handler() {
    unsafe extern "system" fn handler(_ctrl_type: u32) -> BOOL {
        restore_windows_taskbar();
        BOOL(0) // Let default termination proceed after restoring taskbar
    }
    unsafe {
        let _ = SetConsoleCtrlHandler(Some(handler), true);
    }
}

/// Restore all Windows taskbars and the user's original auto-hide preference.
pub fn restore_windows_taskbar() {
    let file = state_file();
    let orig_autohide = fs::read_to_string(&file)
        .ok()
        .map(|s| s.trim() == "1")
        .unwrap_or(false);
    for bar in find_taskbars() {
        unghost_bar(bar);
    }
    set_autohide(orig_autohide);
    let _ = fs::remove_file(&file);
}
