//! Safe, 100% Reversible Windows 10/11 System Tweaks (CTM工具-style Optimization Hub).
//! Every tweak operates strictly in `HKEY_CURRENT_USER` (zero UAC admin prompt required!)
//! and can be toggled on/off or reset to Windows defaults with 1 click.

use std::mem::size_of;
use std::process::Command;

use windows::core::PCWSTR;
use windows::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegGetValueW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
    RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TweakId {
    ClassicContextMenu,
    DisableBingSearch,
    ShowFileExtensions,
    ShowHiddenFiles,
    DarkMode,
    TransparencyEffects,
    HideTaskbarWidgets,
    DisableLockscreenAds,
    HideSettingsHome,
    ShowClockSeconds,
    HideTaskbarSearch,
    StartMorePins,
}

impl TweakId {
    pub const ALL: [Self; 12] = [
        Self::ClassicContextMenu,
        Self::DisableBingSearch,
        Self::ShowFileExtensions,
        Self::ShowHiddenFiles,
        Self::DarkMode,
        Self::TransparencyEffects,
        Self::HideTaskbarWidgets,
        Self::DisableLockscreenAds,
        Self::HideSettingsHome,
        Self::ShowClockSeconds,
        Self::HideTaskbarSearch,
        Self::StartMorePins,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::ClassicContextMenu => "Classic Win10 Right-Click Menu",
            Self::DisableBingSearch => "Disable Bing Web Search & Ads",
            Self::ShowFileExtensions => "Show File Name Extensions",
            Self::ShowHiddenFiles => "Show Hidden Files & Folders",
            Self::DarkMode => "Windows System Dark Mode",
            Self::TransparencyEffects => "Windows DWM Transparency Effects",
            Self::HideTaskbarWidgets => "Hide Taskbar Widgets Button",
            Self::DisableLockscreenAds => "Disable Lock Screen Tips & Ads",
            Self::HideSettingsHome => "Hide Windows Settings Home Page",
            Self::ShowClockSeconds => "Show Seconds in Taskbar Clock",
            Self::HideTaskbarSearch => "Hide Taskbar Search Box",
            Self::StartMorePins => "Start Menu: More Pins (Shrink Recommended)",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::ClassicContextMenu => "Restore full right-click menu on Win11 (Restart Explorer to apply)",
            Self::DisableBingSearch => "Remove Bing web suggestions & ads from Start Menu search",
            Self::ShowFileExtensions => "Always show .exe, .png, .zip extensions in File Explorer",
            Self::ShowHiddenFiles => "Display hidden files and system folders in Explorer",
            Self::DarkMode => "Switch Windows Apps and System chrome between Dark and Light",
            Self::TransparencyEffects => "Enable/disable Windows native Acrylic & Mica glass effects",
            Self::HideTaskbarWidgets => "Remove the News & Weather Widgets icon from the taskbar",
            Self::DisableLockscreenAds => "Stop Windows Spotlight fun facts and tips on Lock Screen",
            Self::HideSettingsHome => "Skip the cluttered Win11 Settings Home page and open System directly",
            Self::ShowClockSeconds => "Display live HH:MM:SS seconds in the Windows 11 system tray clock",
            Self::HideTaskbarSearch => "Hide the Search pill/box on the Windows taskbar for a cleaner bar",
            Self::StartMorePins => "Switch Win11 Start Menu layout to More Pins (fewer Recommended rows)",
        }
    }
}

/// Prevent Windows from auto-sleeping or turning off the screen while BLJ Tools is running
/// (zero admin rights required — cleanly resets when disabled or on app exit!).
pub fn set_keep_awake(enable: bool) {
    unsafe {
        if enable {
            let _ = SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED);
        } else {
            let _ = SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn read_hkcu_dword(subkey: &str, name: &str) -> Option<u32> {
    unsafe {
        let sk = wide(subkey);
        let nm = wide(name);
        let mut data: u32 = 0;
        let mut size: u32 = size_of::<u32>() as u32;
        let status = RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sk.as_ptr()),
            PCWSTR(nm.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut _),
            Some(&mut size),
        );
        if status.is_ok() {
            Some(data)
        } else {
            None
        }
    }
}

fn write_hkcu_dword(subkey: &str, name: &str, val: u32) -> Result<(), String> {
    unsafe {
        let sk = wide(subkey);
        let nm = wide(name);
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
        .map_err(|e| format!("RegCreateKeyExW({subkey}) failed: {e}"))?;

        let bytes = val.to_le_bytes();
        let res = RegSetValueExW(hkey, PCWSTR(nm.as_ptr()), 0, REG_DWORD, Some(&bytes));
        let _ = RegCloseKey(hkey);
        res.ok()
            .map_err(|e| format!("RegSetValueExW({name}) failed: {e}"))
    }
}

fn key_exists_hkcu_sz(subkey: &str) -> bool {
    unsafe {
        let sk = wide(subkey);
        let mut buf = [0u16; 16];
        let mut size = (buf.len() * 2) as u32;
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sk.as_ptr()),
            PCWSTR::null(),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
        .is_ok()
    }
}

const CLASSIC_MENU_CLSID: &str =
    "Software\\Classes\\CLSID\\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}";
const CLASSIC_MENU_INPROC: &str =
    "Software\\Classes\\CLSID\\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\\InprocServer32";
const EXPLORER_ADV: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced";
const EXPLORER_POL: &str = "Software\\Policies\\Microsoft\\Windows\\Explorer";
const PERSONALIZE: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
const CONTENT_DELIVERY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\ContentDeliveryManager";

/// Read the current enabled state of a Windows tweak directly from HKCU.
pub fn read_tweak_state(id: TweakId) -> bool {
    match id {
        TweakId::ClassicContextMenu => key_exists_hkcu_sz(CLASSIC_MENU_INPROC),
        TweakId::DisableBingSearch => {
            read_hkcu_dword(EXPLORER_POL, "DisableSearchBoxSuggestions").unwrap_or(0) == 1
        }
        TweakId::ShowFileExtensions => {
            read_hkcu_dword(EXPLORER_ADV, "HideFileExt").unwrap_or(1) == 0
        }
        TweakId::ShowHiddenFiles => read_hkcu_dword(EXPLORER_ADV, "Hidden").unwrap_or(2) == 1,
        TweakId::DarkMode => {
            read_hkcu_dword(PERSONALIZE, "AppsUseLightTheme").unwrap_or(1) == 0
        }
        TweakId::TransparencyEffects => {
            read_hkcu_dword(PERSONALIZE, "EnableTransparency").unwrap_or(1) == 1
        }
        TweakId::HideTaskbarWidgets => {
            read_hkcu_dword(EXPLORER_ADV, "TaskbarDa").unwrap_or(1) == 0
        }
        TweakId::DisableLockscreenAds => {
            read_hkcu_dword(CONTENT_DELIVERY, "SubscribedContent-338387Enabled").unwrap_or(1) == 0
        }
        TweakId::HideSettingsHome => unsafe {
            let sk = wide(EXPLORER_POL);
            let nm = wide("SettingsPageVisibility");
            let mut buf = [0u16; 64];
            let mut size = (buf.len() * 2) as u32;
            if RegGetValueW(
                HKEY_CURRENT_USER,
                PCWSTR(sk.as_ptr()),
                PCWSTR(nm.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr() as *mut _),
                Some(&mut size),
            )
            .is_ok()
            {
                let len = (size as usize / 2).saturating_sub(1);
                String::from_utf16_lossy(&buf[..len])
                    .to_ascii_lowercase()
                    .contains("hide:home")
            } else {
                false
            }
        },
        TweakId::ShowClockSeconds => {
            read_hkcu_dword(EXPLORER_ADV, "ShowSecondsInSystemClock").unwrap_or(0) == 1
        }
        TweakId::HideTaskbarSearch => {
            read_hkcu_dword("Software\\Microsoft\\Windows\\CurrentVersion\\Search", "SearchboxTaskbarMode")
                .unwrap_or(1)
                == 0
        }
        TweakId::StartMorePins => {
            read_hkcu_dword(EXPLORER_ADV, "Start_Layout").unwrap_or(0) == 1
        }
    }
}

/// Apply a Windows tweak cleanly in HKCU (no admin rights needed).
pub fn set_tweak_state(id: TweakId, enable: bool) -> Result<(), String> {
    match id {
        TweakId::ClassicContextMenu => unsafe {
            if enable {
                let sk = wide(CLASSIC_MENU_INPROC);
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
                .map_err(|e| format!("Failed enabling Classic Context Menu: {e}"))?;
                let empty: [u8; 2] = [0, 0];
                let res = RegSetValueExW(hkey, PCWSTR::null(), 0, REG_SZ, Some(&empty));
                let _ = RegCloseKey(hkey);
                res.ok()
                    .map_err(|e| format!("Failed writing Classic Context Menu default: {e}"))
            } else {
                let sk = wide(CLASSIC_MENU_CLSID);
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(sk.as_ptr()));
                Ok(())
            }
        },
        TweakId::DisableBingSearch => {
            write_hkcu_dword(EXPLORER_POL, "DisableSearchBoxSuggestions", if enable { 1 } else { 0 })
        }
        TweakId::ShowFileExtensions => {
            write_hkcu_dword(EXPLORER_ADV, "HideFileExt", if enable { 0 } else { 1 })
        }
        TweakId::ShowHiddenFiles => {
            write_hkcu_dword(EXPLORER_ADV, "Hidden", if enable { 1 } else { 2 })
        }
        TweakId::DarkMode => {
            let v = if enable { 0 } else { 1 };
            write_hkcu_dword(PERSONALIZE, "AppsUseLightTheme", v)?;
            write_hkcu_dword(PERSONALIZE, "SystemUsesLightTheme", v)
        }
        TweakId::TransparencyEffects => {
            write_hkcu_dword(PERSONALIZE, "EnableTransparency", if enable { 1 } else { 0 })
        }
        TweakId::HideTaskbarWidgets => {
            write_hkcu_dword(EXPLORER_ADV, "TaskbarDa", if enable { 0 } else { 1 })
        }
        TweakId::DisableLockscreenAds => {
            let v = if enable { 0 } else { 1 };
            write_hkcu_dword(CONTENT_DELIVERY, "SubscribedContent-338387Enabled", v)?;
            write_hkcu_dword(CONTENT_DELIVERY, "RotatingLockScreenOverlayEnabled", v)
        }
        TweakId::HideSettingsHome => unsafe {
            let sk = wide(EXPLORER_POL);
            let nm = wide("SettingsPageVisibility");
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
            .map_err(|e| format!("Failed opening Explorer policy key: {e}"))?;
            let res = if enable {
                let v = wide("hide:home");
                let bytes = std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2);
                RegSetValueExW(hkey, PCWSTR(nm.as_ptr()), 0, REG_SZ, Some(bytes))
                    .ok()
                    .map_err(|e| format!("Failed setting SettingsPageVisibility: {e}"))
            } else {
                let _ = RegDeleteValueW(hkey, PCWSTR(nm.as_ptr()));
                Ok(())
            };
            let _ = RegCloseKey(hkey);
            res
        },
        TweakId::ShowClockSeconds => {
            write_hkcu_dword(EXPLORER_ADV, "ShowSecondsInSystemClock", if enable { 1 } else { 0 })
        }
        TweakId::HideTaskbarSearch => write_hkcu_dword(
            "Software\\Microsoft\\Windows\\CurrentVersion\\Search",
            "SearchboxTaskbarMode",
            if enable { 0 } else { 1 },
        ),
        TweakId::StartMorePins => {
            write_hkcu_dword(EXPLORER_ADV, "Start_Layout", if enable { 1 } else { 0 })
        }
    }
}

/// Restart Windows Explorer cleanly so shell/context-menu/extension tweaks apply immediately.
pub fn restart_explorer() -> Result<(), String> {
    let _ = Command::new("taskkill")
        .args(["/F", "/IM", "explorer.exe"])
        .output();
    Command::new("explorer.exe")
        .spawn()
        .map_err(|e| format!("Failed restarting explorer.exe: {e}"))?;
    Ok(())
}

/// Restore all managed tweaks back to Windows defaults.
pub fn restore_default_tweaks() -> Result<(), String> {
    set_tweak_state(TweakId::ClassicContextMenu, false)?;
    set_tweak_state(TweakId::DisableBingSearch, false)?;
    set_tweak_state(TweakId::ShowFileExtensions, false)?;
    set_tweak_state(TweakId::ShowHiddenFiles, false)?;
    set_tweak_state(TweakId::TransparencyEffects, true)?;
    set_tweak_state(TweakId::HideTaskbarWidgets, false)?;
    set_tweak_state(TweakId::DisableLockscreenAds, false)?;
    set_tweak_state(TweakId::HideSettingsHome, false)?;
    set_tweak_state(TweakId::ShowClockSeconds, false)?;
    set_tweak_state(TweakId::HideTaskbarSearch, false)?;
    set_tweak_state(TweakId::StartMorePins, false)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tweak_metadata_is_non_empty() {
        for t in TweakId::ALL {
            assert!(!t.title().is_empty());
            assert!(!t.description().is_empty());
            let _ = read_tweak_state(t);
        }
    }
}
