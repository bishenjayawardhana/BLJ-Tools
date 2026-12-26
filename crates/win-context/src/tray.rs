//! Native Windows System Tray Icon & Context Menu for BLJ Tools (CTM工具-style).
//! Runs on a dedicated lightweight Win32 message-only window thread so closing the
//! Control Panel keeps your transparent taskbar, hardware strip, and desktop watcher alive!

use std::mem::size_of;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, LoadIconW, PeekMessageW, RegisterClassW, SetForegroundWindow,
    TrackPopupMenu, TranslateMessage, IDI_APPLICATION, MF_SEPARATOR, MF_STRING, MSG, PM_REMOVE,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP,
    WM_USER, WNDCLASSW,
};

const WM_TRAY_ICON: u32 = WM_USER + 42;
const CMD_OPEN: u32 = 1001;
const CMD_TOGGLE_HUD: u32 = 1002;
const CMD_TOGGLE_ICONS: u32 = 1003;
const CMD_RESTORE_TASKBAR: u32 = 1004;
const CMD_EXIT: u32 = 1005;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    OpenWindow,
    ToggleHud,
    ToggleDesktopIcons,
    RestoreTaskbar,
    ExitApp,
}

pub struct SystemTrayHost {
    running: Arc<AtomicBool>,
}

impl SystemTrayHost {
    pub fn start<F>(callback: F) -> Self
    where
        F: Fn(TrayCommand) + Send + Sync + 'static,
    {
        let running = Arc::new(AtomicBool::new(true));
        let r_clone = running.clone();
        let cb: Arc<dyn Fn(TrayCommand) + Send + Sync> = Arc::new(callback);

        std::thread::spawn(move || {
            run_tray_loop(r_clone, cb);
        });

        Self { running }
    }

    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
    }
}

impl Drop for SystemTrayHost {
    fn drop(&mut self) {
        self.stop();
    }
}

thread_local! {
    static TRAY_CB: std::cell::RefCell<Option<Arc<dyn Fn(TrayCommand) + Send + Sync>>> = const { std::cell::RefCell::new(None) };
}

fn emit_cmd(cmd: TrayCommand) {
    TRAY_CB.with(|c| {
        if let Some(ref f) = *c.borrow() {
            f(cmd);
        }
    });
}

unsafe extern "system" fn tray_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_TRAY_ICON {
        let ev = (lparam.0 & 0xFFFF) as u32;
        if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
            emit_cmd(TrayCommand::OpenWindow);
            return LRESULT(0);
        }
        if ev == WM_RBUTTONUP {
            if let Ok(menu) = CreatePopupMenu() {
                let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN as usize, w!("Open BLJ Tools"));
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                let _ = AppendMenuW(
                    menu,
                    MF_STRING,
                    CMD_TOGGLE_HUD as usize,
                    w!("Toggle Taskbar Monitor Strip"),
                );
                let _ = AppendMenuW(
                    menu,
                    MF_STRING,
                    CMD_TOGGLE_ICONS as usize,
                    w!("Hide / Show Desktop Icons"),
                );
                let _ = AppendMenuW(
                    menu,
                    MF_STRING,
                    CMD_RESTORE_TASKBAR as usize,
                    w!("Restore Default Taskbar"),
                );
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                let _ = AppendMenuW(menu, MF_STRING, CMD_EXIT as usize, w!("Exit BLJ Tools"));

                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let _ = SetForegroundWindow(hwnd);
                let sel = TrackPopupMenu(
                    menu,
                    TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD,
                    pt.x,
                    pt.y,
                    0,
                    hwnd,
                    None,
                )
                .0 as u32;
                let _ = DestroyMenu(menu);

                match sel {
                    CMD_OPEN => emit_cmd(TrayCommand::OpenWindow),
                    CMD_TOGGLE_HUD => emit_cmd(TrayCommand::ToggleHud),
                    CMD_TOGGLE_ICONS => emit_cmd(TrayCommand::ToggleDesktopIcons),
                    CMD_RESTORE_TASKBAR => emit_cmd(TrayCommand::RestoreTaskbar),
                    CMD_EXIT => emit_cmd(TrayCommand::ExitApp),
                    _ => {}
                }
            }
            return LRESULT(0);
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn run_tray_loop(
    running: Arc<AtomicBool>,
    callback: Arc<dyn Fn(TrayCommand) + Send + Sync>,
) {
    TRAY_CB.with(|c| *c.borrow_mut() = Some(callback));
    unsafe {
        let hinst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
        let class_name = w!("BLJ_Tools_SystemTrayHost");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(tray_wndproc),
            hInstance: hinst.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let Ok(hwnd) = CreateWindowExW(
            Default::default(),
            class_name,
            w!("BLJ Tools Tray"),
            Default::default(),
            0,
            0,
            0,
            0,
            HWND(std::ptr::null_mut()),
            None,
            hinst,
            None,
        ) else {
            return;
        };

        // Load our embedded custom icon (Resource ID 1), falling back to standard app icon
        let hicon = LoadIconW(hinst, PCWSTR(1 as *const u16))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default();

        let mut nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY_ICON,
            hIcon: hicon,
            ..Default::default()
        };
        let tip: Vec<u16> = "BLJ Tools — Click to Open".encode_utf16().collect();
        let copy_len = tip.len().min(nid.szTip.len() - 1);
        nid.szTip[..copy_len].copy_from_slice(&tip[..copy_len]);

        let _ = Shell_NotifyIconW(NIM_ADD, &nid);

        let mut msg = MSG::default();
        while running.load(Ordering::Relaxed) {
            while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }

        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        let _ = DestroyWindow(hwnd);
    }
    TRAY_CB.with(|c| *c.borrow_mut() = None);
}
