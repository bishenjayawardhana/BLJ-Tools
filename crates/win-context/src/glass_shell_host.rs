//! BLJ Glass Shell Host (`blj-shell.exe`) integrated into BLJ Tools.
//! Lets BLJ Tools launch, configure, run side-by-side (`--try`), or cleanly stop & restore
//! the floating glass island taskbar, Home Pill, Start/Search, Quick Settings, Win+V Clipboard,
//! and Alt+Tab switcher.

use std::path::PathBuf;
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Locate the bundled `blj-shell.exe` binary across installed, adjacent, or dev paths.
pub fn locate_glass_shell_exe() -> Option<PathBuf> {
    if let Ok(cur) = std::env::current_exe() {
        if let Some(dir) = cur.parent() {
            let adj = dir.join("blj-shell.exe");
            if adj.is_file() {
                return Some(adj);
            }
        }
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let blj_path = PathBuf::from(&local).join("BLJ_Tools").join("blj-shell.exe");
        if blj_path.is_file() {
            return Some(blj_path);
        }
        let shell_prog = PathBuf::from(&local)
            .join("Programs")
            .join("BLJ Glass Shell")
            .join("blj-shell.exe");
        if shell_prog.is_file() {
            return Some(shell_prog);
        }
    }
    for dev in [
        "blj-shell/target/x86_64-pc-windows-gnullvm/release/blj-shell.exe",
        "blj-shell/target/release/blj-shell.exe",
    ] {
        let p = PathBuf::from(dev);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// Returns true if `blj-shell.exe` is currently running.
pub fn is_glass_shell_running() -> bool {
    let mut cmd = Command::new("tasklist");
    cmd.args(["/FI", "IMAGENAME eq blj-shell.exe", "/NH"]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.output()
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .to_ascii_lowercase()
                .contains("blj-shell.exe")
        })
        .unwrap_or(false)
}

/// Launch `blj-shell.exe` in Full Shell Mode (`try_mode = false`) or beside the Windows taskbar (`try_mode = true`).
pub fn launch_glass_shell(try_mode: bool) -> Result<(), String> {
    let exe = locate_glass_shell_exe().ok_or_else(|| {
        "blj-shell.exe not found — run scripts/build-release.ps1 or BLJ-Tools-Setup.exe".to_string()
    })?;
    if is_glass_shell_running() {
        stop_glass_shell();
        std::thread::sleep(std::time::Duration::from_millis(350));
    }
    let mut cmd = Command::new(&exe);
    if try_mode {
        cmd.arg("--try");
    }
    cmd.spawn()
        .map_err(|e| format!("Failed launching {}: {e}", exe.display()))?;
    Ok(())
}

/// Acquire the single-instance host mutex (`Local\BLJ_Tools_Host_Mutex`).
/// Returns `true` if this process is the first/primary host instance, `false` if already running.
pub fn acquire_host_mutex() -> bool {
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    unsafe {
        let name: Vec<u16> = "Local\\BLJ_Tools_Host_Mutex\0".encode_utf16().collect();
        match CreateMutexW(None, false, windows::core::PCWSTR(name.as_ptr())) {
            Ok(h) => {
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    false
                } else {
                    std::mem::forget(h);
                    true
                }
            }
            Err(_) => true,
        }
    }
}

/// Open BLJ Glass Shell's native Settings window (if already running, opens its settings; otherwise starts it directly into Settings).
pub fn open_glass_shell_settings() -> Result<(), String> {
    let exe = locate_glass_shell_exe().ok_or_else(|| "blj-shell.exe not found".to_string())?;
    Command::new(&exe)
        .arg("--settings")
        .spawn()
        .map_err(|e| format!("Failed opening BLJ Glass Shell settings: {e}"))?;
    Ok(())
}

/// Cleanly quit BLJ Glass Shell and restore the native Windows taskbar.
pub fn stop_glass_shell() {
    if let Some(exe) = locate_glass_shell_exe() {
        let mut q = Command::new(&exe);
        q.arg("--quit");
        #[cfg(windows)]
        q.creation_flags(CREATE_NO_WINDOW);
        let _ = q.output();

        let mut r = Command::new(&exe);
        r.arg("--restore");
        #[cfg(windows)]
        r.creation_flags(CREATE_NO_WINDOW);
        let _ = r.output();
    } else {
        let mut cmd = Command::new("taskkill");
        cmd.args(["/IM", "blj-shell.exe", "/F"]);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.output();
    }
}
