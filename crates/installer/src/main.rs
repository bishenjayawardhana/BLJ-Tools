//! BLJ_Win Native User-Space Windows Installer (`BLJ_Win-Setup.exe`)
//! - Zero admin / UAC prompts required (installs to `%LOCALAPPDATA%\BLJ_Win`)
//! - Creates Start Menu shortcut (`BLJ_Win.lnk`)
//! - Registers in Windows Settings -> Installed Apps ("Add or Remove Programs")
//! - Supports `--uninstall`, `--quiet`, `--no-autostart`, `--no-launch`, and `--dry-run`

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use win_context::launch_target;
use win_context::win_native::set_startup_enabled;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK};

#[cfg(feature = "embed-payload")]
const TOOLBOX_EXE: &[u8] = include_bytes!(
    "../../../target/x86_64-pc-windows-gnullvm/release/blj-toolbox.exe"
);

#[cfg(feature = "embed-payload")]
const BLJ_SHELL_EXE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/blj-shell.exe"));

#[cfg(not(feature = "embed-payload"))]
const TOOLBOX_EXE: &[u8] = &[];

#[cfg(not(feature = "embed-payload"))]
const BLJ_SHELL_EXE: &[u8] = &[];

struct SetupOptions {
    uninstall: bool,
    quiet: bool,
    no_autostart: bool,
    no_launch: bool,
    dry_run: bool,
}

impl SetupOptions {
    fn parse() -> Self {
        let args: Vec<String> = std::env::args().collect();
        Self {
            uninstall: args.iter().any(|a| a == "--uninstall"),
            quiet: args.iter().any(|a| a == "--quiet" || a == "/S"),
            no_autostart: args.iter().any(|a| a == "--no-autostart"),
            no_launch: args.iter().any(|a| a == "--no-launch"),
            dry_run: args.iter().any(|a| a == "--dry-run"),
        }
    }
}

fn install_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    base.join("BLJ_Tools")
}

fn start_menu_shortcut_path() -> PathBuf {
    let appdata = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    appdata
        .join("Microsoft\\Windows\\Start Menu\\Programs")
        .join("BLJ_Win.lnk")
}

fn show_msg(title: &str, body: &str, is_error: bool, quiet: bool) {
    println!("[BLJ_Win Setup] {title}: {body}");
    if quiet {
        return;
    }
    let t: Vec<u16> = format!("{title}\0").encode_utf16().collect();
    let b: Vec<u16> = format!("{body}\0").encode_utf16().collect();
    let flags = MB_OK | if is_error { MB_ICONERROR } else { MB_ICONINFORMATION };
    unsafe {
        MessageBoxW(
            HWND(std::ptr::null_mut()),
            windows::core::PCWSTR(b.as_ptr()),
            windows::core::PCWSTR(t.as_ptr()),
            flags,
        );
    }
}

fn stop_running_launcher() {
    let _ = Command::new("taskkill")
        .args(["/IM", "blj-shell.exe", "/F"])
        .output();
    let _ = Command::new("taskkill")
        .args(["/IM", "blj-launcher.exe", "/F"])
        .output();
    let _ = Command::new("taskkill")
        .args(["/IM", "blj-files.exe", "/F"])
        .output();
    let _ = Command::new("taskkill")
        .args(["/IM", "blj-toolbox.exe", "/F"])
        .output();
}

fn create_shortcut(lnk_path: &Path, target_exe: &Path, working_dir: &Path) -> Result<(), String> {
    // Use Windows WScript.Shell COM via PowerShell for clean, dependency-free .lnk creation
    let script = format!(
        "$ws = New-Object -ComObject WScript.Shell; \
         $sc = $ws.CreateShortcut('{}'); \
         $sc.TargetPath = '{}'; \
         $sc.WorkingDirectory = '{}'; \
         $sc.Description = 'BLJ_Win Liquid Glass Launcher'; \
         $sc.Save()",
        lnk_path.display().to_string().replace('\'', "''"),
        target_exe.display().to_string().replace('\'', "''"),
        working_dir.display().to_string().replace('\'', "''"),
    );
    let status = Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
        .status()
        .map_err(|e| format!("Failed invoking PowerShell for shortcut: {e}"))?;
    if !status.success() {
        return Err("Shortcut creation returned non-zero status".into());
    }
    Ok(())
}

fn reg_set_sz(hkey: HKEY, name: &str, value: &str) -> Result<(), String> {
    let n: Vec<u16> = format!("{name}\0").encode_utf16().collect();
    let v: Vec<u16> = format!("{value}\0").encode_utf16().collect();
    unsafe {
        let bytes = std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2);
        RegSetValueExW(
            hkey,
            windows::core::PCWSTR(n.as_ptr()),
            0,
            REG_SZ,
            Some(bytes),
        )
        .ok()
        .map_err(|e| format!("RegSetValueExW({name}) failed: {e}"))
    }
}

fn reg_set_dword(hkey: HKEY, name: &str, value: u32) -> Result<(), String> {
    let n: Vec<u16> = format!("{name}\0").encode_utf16().collect();
    unsafe {
        let bytes = value.to_le_bytes();
        RegSetValueExW(
            hkey,
            windows::core::PCWSTR(n.as_ptr()),
            0,
            REG_DWORD,
            Some(&bytes),
        )
        .ok()
        .map_err(|e| format!("RegSetValueExW({name}) failed: {e}"))
    }
}

fn register_uninstall_entry(
    dir: &Path,
    launcher_exe: &Path,
    uninstaller_exe: &Path,
    size_kb: u32,
) -> Result<(), String> {
    let subkey: Vec<u16> =
        "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\BLJ_Win\0"
            .encode_utf16()
            .collect();
    unsafe {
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
        .map_err(|e| format!("Failed creating Uninstall registry key: {e}"))?;

        let uninstall_cmd = format!("\"{}\" --uninstall", uninstaller_exe.display());
        let res = reg_set_sz(hkey, "DisplayName", "BLJ Tools")
            .and_then(|_| reg_set_sz(hkey, "DisplayVersion", env!("CARGO_PKG_VERSION")))
            .and_then(|_| reg_set_sz(hkey, "Publisher", "BLJ Tools"))
            .and_then(|_| reg_set_sz(hkey, "InstallLocation", &dir.display().to_string()))
            .and_then(|_| reg_set_sz(hkey, "DisplayIcon", &launcher_exe.display().to_string()))
            .and_then(|_| reg_set_sz(hkey, "UninstallString", &uninstall_cmd))
            .and_then(|_| reg_set_dword(hkey, "EstimatedSize", size_kb))
            .and_then(|_| reg_set_dword(hkey, "NoModify", 1))
            .and_then(|_| reg_set_dword(hkey, "NoRepair", 1));
        let _ = RegCloseKey(hkey);
        res
    }
}

fn remove_uninstall_entry() {
    let subkey: Vec<u16> =
        "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\BLJ_Win\0"
            .encode_utf16()
            .collect();
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, windows::core::PCWSTR(subkey.as_ptr()));
    }
}

fn run_install(opts: &SetupOptions) -> Result<(), String> {
    let dir = install_dir();
    let target_toolbox_exe = dir.join("blj-toolbox.exe");
    let target_shell_exe = dir.join("blj-shell.exe");
    let uninstaller_exe = dir.join("BLJ-Tools-Setup.exe");
    let toolbox_shortcut = start_menu_shortcut_path().with_file_name("BLJ Tools.lnk");

    if opts.dry_run {
        println!("[Dry-Run] Embedded payload: blj-toolbox={} B", TOOLBOX_EXE.len());
        println!("[Dry-Run] Install dir: {}", dir.display());
        println!("[Dry-Run] Start Menu shortcut: {}", toolbox_shortcut.display());
        return Ok(());
    }

    stop_running_launcher();
    fs::create_dir_all(&dir).map_err(|e| format!("Failed creating {}: {e}", dir.display()))?;

    let payload_size_bytes = if !TOOLBOX_EXE.is_empty() {
        fs::write(&target_toolbox_exe, TOOLBOX_EXE)
            .map_err(|e| format!("Failed writing {}: {e}", target_toolbox_exe.display()))?;
        if !BLJ_SHELL_EXE.is_empty() {
            let _ = fs::write(&target_shell_exe, BLJ_SHELL_EXE);
        }
        (TOOLBOX_EXE.len() + BLJ_SHELL_EXE.len()) as u64
    } else {
        let current = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
        let adjacent = current
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("blj-toolbox.exe");
        if !adjacent.exists() {
            return Err(format!(
                "No embedded payload and {} not found. Build via scripts/build-release.ps1.",
                adjacent.display()
            ));
        }
        fs::copy(&adjacent, &target_toolbox_exe)
            .map_err(|e| format!("Failed copying {}: {e}", adjacent.display()))?
    };

    if let Ok(self_exe) = std::env::current_exe() {
        if self_exe != uninstaller_exe {
            let _ = fs::copy(&self_exe, &uninstaller_exe);
        }
    }

    create_shortcut(&toolbox_shortcut, &target_toolbox_exe, &dir)?;
    // Keep the Desktop clean — remove any old Desktop shortcut if present (Start Menu shortcut remains).
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let desktop_lnk = PathBuf::from(profile).join("Desktop").join("BLJ Tools.lnk");
        let _ = fs::remove_file(&desktop_lnk);
    }
    let size_kb = (payload_size_bytes / 1024).max(1) as u32;
    register_uninstall_entry(&dir, &target_toolbox_exe, &uninstaller_exe, size_kb)?;

    if !opts.no_autostart {
        // Registers HKCU\...\Run\BLJ_Tools = "\"<target_toolbox_exe>\" --startup"
        let _ = set_startup_enabled(true, &target_toolbox_exe.display().to_string());
    }

    if !opts.no_launch {
        let _ = launch_target(&target_toolbox_exe.display().to_string());
    }

    show_msg(
        "BLJ Tools Installed",
        &format!(
            "BLJ Tools v{} was installed to:\n{}\n\nOpen BLJ Tools from the Start Menu to customize your Taskbar, Hardware Monitor, Live Wallpaper & Win11 Tweaks!",
            env!("CARGO_PKG_VERSION"),
            dir.display()
        ),
        false,
        opts.quiet,
    );
    Ok(())
}

fn run_uninstall(opts: &SetupOptions) -> Result<(), String> {
    let dir = install_dir();
    let shortcut = start_menu_shortcut_path();

    if opts.dry_run {
        println!("[Dry-Run] Would uninstall {}", dir.display());
        return Ok(());
    }

    stop_running_launcher();
    let _ = set_startup_enabled(false, "");
    let _ = fs::remove_file(&shortcut);
    let _ = fs::remove_file(shortcut.with_file_name("BLJ_Files.lnk"));
    let _ = fs::remove_file(shortcut.with_file_name("BLJ Tools.lnk"));
    let _ = fs::remove_file(shortcut.with_file_name("BLJ_Win Toolbox.lnk"));
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let _ = fs::remove_file(PathBuf::from(profile).join("Desktop").join("BLJ Tools.lnk"));
    }
    remove_uninstall_entry();
    let _ = fs::remove_file(dir.join("blj-launcher.exe"));
    let _ = fs::remove_file(dir.join("blj-files.exe"));
    let _ = fs::remove_file(dir.join("blj-toolbox.exe"));
    let _ = fs::remove_file(dir.join("blj-shell.exe"));

    show_msg(
        "BLJ_Win Uninstalled",
        "BLJ_Win has been cleanly removed from your Start Menu, Startup, and Installed Apps.",
        false,
        opts.quiet,
    );
    Ok(())
}

fn main() {
    let opts = SetupOptions::parse();
    let res = if opts.uninstall {
        run_uninstall(&opts)
    } else {
        run_install(&opts)
    };

    if let Err(e) = res {
        show_msg("BLJ_Win Setup Error", &e, true, opts.quiet);
        std::process::exit(1);
    }
}
