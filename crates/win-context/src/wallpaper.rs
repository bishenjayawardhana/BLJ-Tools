//! Dynamic Live Video Wallpaper Engine (`Progman` `0x052C` -> `WorkerW` host).
//! Hosts a borderless looping video player (ffplay / mpv) cleanly BEHIND desktop icons,
//! and restores your normal Windows static wallpaper immediately on stop.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

/// Open a native Windows File Picker dialog to select any `.mp4` or `.webm` video file.
pub fn pick_video_file_dialog() -> Option<PathBuf> {
    #[cfg(windows)]
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let script = "Add-Type -AssemblyName System.Windows.Forms; \
                  $d = New-Object System.Windows.Forms.OpenFileDialog; \
                  $d.Title = 'Select Live Wallpaper Video (MP4 / WebM)'; \
                  $d.Filter = 'Video Files (*.mp4;*.webm)|*.mp4;*.webm|All Files (*.*)|*.*'; \
                  if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { Write-Output $d.FileName }";
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-STA", "-Command", script]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().ok()?;
    let path_str = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if path_str.is_empty() {
        None
    } else {
        Some(PathBuf::from(path_str))
    }
}

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, GetSystemMetrics, GetWindowLongPtrW,
    GetWindowThreadProcessId, SendMessageTimeoutW, SetParent, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, SystemParametersInfoW, GWL_STYLE, SMTO_NORMAL, SM_CXSCREEN, SM_CYSCREEN,
    SPIF_SENDCHANGE, SPI_SETDESKWALLPAPER, SWP_NOZORDER, SWP_SHOWWINDOW, SW_SHOW, WS_BORDER,
    WS_CAPTION, WS_CHILD, WS_POPUP, WS_THICKFRAME,
};

pub struct LiveWallpaperHost {
    child: Option<Child>,
    pub active_path: Option<String>,
}

impl Default for LiveWallpaperHost {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveWallpaperHost {
    pub fn new() -> Self {
        Self {
            child: None,
            active_path: None,
        }
    }

    pub fn is_running(&mut self) -> bool {
        if let Some(ref mut c) = self.child {
            match c.try_wait() {
                Ok(None) => return true,
                _ => {
                    self.child = None;
                    self.active_path = None;
                }
            }
        }
        false
    }

    /// Start a looping muted video wallpaper (`MP4`/`WebM`) behind the Windows desktop icons.
    pub fn start_video(&mut self, video_path: &Path) -> Result<(), String> {
        if !video_path.is_file() {
            return Err(format!("Video file not found: {}", video_path.display()));
        }
        self.stop();

        let worker_w = find_or_spawn_worker_w()
            .ok_or_else(|| "Could not create Windows WorkerW wallpaper layer".to_string())?;

        // Try `ffplay` first, then `mpv` (both support borderless looping muted hardware playback)
        let mut child = spawn_video_backend(video_path)?;
        let pid = child.id();

        // Wait up to 2.5s for the player window to appear, then parent it cleanly inside WorkerW
        let deadline = Instant::now() + Duration::from_millis(2500);
        let mut player_hwnd = None;
        while Instant::now() < deadline {
            if let Some(h) = find_window_by_pid(pid) {
                player_hwnd = Some(h);
                break;
            }
            std::thread::sleep(Duration::from_millis(60));
        }

        if let Some(hwnd) = player_hwnd {
            unsafe {
                let sw = GetSystemMetrics(SM_CXSCREEN);
                let sh = GetSystemMetrics(SM_CYSCREEN);
                let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
                let clean = (style & !((WS_CAPTION.0 | WS_THICKFRAME.0 | WS_BORDER.0 | WS_POPUP.0) as isize))
                    | (WS_CHILD.0 as isize);
                let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, clean);
                let _ = SetParent(hwnd, worker_w);
                let _ = SetWindowPos(
                    hwnd,
                    HWND(std::ptr::null_mut()),
                    0,
                    0,
                    sw,
                    sh,
                    SWP_NOZORDER | SWP_SHOWWINDOW,
                );
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
            self.child = Some(child);
            self.active_path = Some(video_path.to_string_lossy().into_owned());
            Ok(())
        } else {
            let _ = child.kill();
            Err("Video player window did not appear in time".into())
        }
    }

    /// Stop the live video wallpaper and refresh the normal static Windows wallpaper.
    pub fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.active_path = None;
        // Refresh desktop wallpaper cleanly
        unsafe {
            let _ = SystemParametersInfoW(
                SPI_SETDESKWALLPAPER,
                0,
                None,
                SPIF_SENDCHANGE,
            );
        }
    }
}

impl Drop for LiveWallpaperHost {
    fn drop(&mut self) {
        self.stop();
    }
}

fn spawn_video_backend(video_path: &Path) -> Result<Child, String> {
    let p_str = video_path.to_string_lossy().into_owned();
    // 1. Try mpv
    if let Ok(c) = Command::new("mpv")
        .args([
            "--no-border",
            "--loop=inf",
            "--mute=yes",
            "--no-osc",
            "--no-osd-bar",
            "--hwdec=auto",
            &p_str,
        ])
        .spawn()
    {
        return Ok(c);
    }
    // 2. Try ffplay (bundled with FFmpeg)
    if let Ok(c) = Command::new("ffplay")
        .args([
            "-noborder",
            "-an",
            "-loop",
            "0",
            "-loglevel",
            "quiet",
            &p_str,
        ])
        .spawn()
    {
        return Ok(c);
    }
    Err("Install FFmpeg (ffplay) or mpv (`winget install Gyan.FFmpeg`) to play MP4/WebM live wallpapers".into())
}

/// Classic Windows `Progman` `0x052C` trick: spawns a `WorkerW` window right behind desktop icons.
fn find_or_spawn_worker_w() -> Option<HWND> {
    unsafe {
        let progman = FindWindowW(w!("Progman"), PCWSTR::null()).ok()?;
        let mut _result: usize = 0;
        let _ = SendMessageTimeoutW(
            progman,
            0x052C,
            WPARAM(0),
            LPARAM(0),
            SMTO_NORMAL,
            1000,
            Some(&mut _result),
        );

        let mut worker_w = HWND(std::ptr::null_mut());
        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            if let Ok(def_view) = FindWindowExW(
                hwnd,
                HWND(std::ptr::null_mut()),
                w!("SHELLDLL_DefView"),
                PCWSTR::null(),
            ) {
                if !def_view.0.is_null() {
                    if let Ok(next_w) =
                        FindWindowExW(HWND(std::ptr::null_mut()), hwnd, w!("WorkerW"), PCWSTR::null())
                    {
                        if !next_w.0.is_null() {
                            *(lparam.0 as *mut HWND) = next_w;
                            return BOOL(0);
                        }
                    }
                }
            }
            BOOL(1)
        }
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut worker_w as *mut HWND as isize));
        if !worker_w.0.is_null() {
            Some(worker_w)
        } else {
            Some(progman)
        }
    }
}

fn find_window_by_pid(target_pid: u32) -> Option<HWND> {
    struct Ctx {
        pid: u32,
        hwnd: HWND,
    }
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut Ctx);
        let mut p: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut p));
        if p == ctx.pid {
            ctx.hwnd = hwnd;
            return BOOL(0);
        }
        BOOL(1)
    }
    unsafe {
        let mut ctx = Ctx {
            pid: target_pid,
            hwnd: HWND(std::ptr::null_mut()),
        };
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut Ctx as isize));
        if !ctx.hwnd.0.is_null() {
            Some(ctx.hwnd)
        } else {
            None
        }
    }
}
