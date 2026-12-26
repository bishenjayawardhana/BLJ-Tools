//! Bridge to `%APPDATA%\BLJ_Tools\config.json` and live suite RAM breakdown.
use serde_json::{Map, Value};
use std::path::PathBuf;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

#[derive(Clone, Debug)]
pub struct ToolboxState {
    pub app_brand_name: String,
    pub cursive_brand_monogram: bool,
    pub clock_widget_enabled: bool,
    pub clock_widget_style: u8,
    pub stats_widget_enabled: bool,
    pub wallpaper_auto_pause: bool,
    pub live_wallpaper_path: Option<String>,
    pub taskview_bar_glass: bool,
    pub tray_overflow_glass: bool,
    pub double_click_desktop_hide: bool,
}

impl Default for ToolboxState {
    fn default() -> Self {
        Self {
            app_brand_name: "BLJ Tools".into(),
            cursive_brand_monogram: true,
            clock_widget_enabled: false,
            clock_widget_style: 0,
            stats_widget_enabled: false,
            wallpaper_auto_pause: true,
            live_wallpaper_path: None,
            taskview_bar_glass: true,
            tray_overflow_glass: false,
            double_click_desktop_hide: false,
        }
    }
}

impl ToolboxState {
    pub fn config_path() -> PathBuf {
        let base = std::env::var("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        base.join("BLJ_Tools").join("config.json")
    }

    pub fn load() -> Self {
        let mut s = Self::default();
        let Ok(raw) = std::fs::read_to_string(Self::config_path()) else {
            return s;
        };
        let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) else {
            return s;
        };
        if let Some(v) = map.get("app_brand_name").and_then(|v| v.as_str()) {
            if !v.trim().is_empty() {
                s.app_brand_name = v.to_string();
            }
        }
        if let Some(v) = map.get("cursive_brand_monogram").and_then(|v| v.as_bool()) {
            s.cursive_brand_monogram = v;
        }
        if let Some(v) = map.get("clock_widget_enabled").and_then(|v| v.as_bool()) {
            s.clock_widget_enabled = v;
        }
        if let Some(v) = map.get("clock_widget_style").and_then(|v| v.as_u64()) {
            s.clock_widget_style = (v as u8).min(2);
        }
        if let Some(v) = map.get("stats_widget_enabled").and_then(|v| v.as_bool()) {
            s.stats_widget_enabled = v;
        }
        if let Some(v) = map.get("wallpaper_auto_pause").and_then(|v| v.as_bool()) {
            s.wallpaper_auto_pause = v;
        }
        s.live_wallpaper_path = map
            .get("live_wallpaper_path")
            .and_then(|v| v.as_str())
            .filter(|p| !p.is_empty())
            .map(str::to_string);
        if let Some(v) = map.get("taskview_bar_glass").and_then(|v| v.as_bool()) {
            s.taskview_bar_glass = v;
        }
        if let Some(v) = map.get("tray_overflow_glass").and_then(|v| v.as_bool()) {
            s.tray_overflow_glass = v;
        }
        if let Some(v) = map.get("double_click_desktop_hide").and_then(|v| v.as_bool()) {
            s.double_click_desktop_hide = v;
        }
        s
    }

    /// Saves updated fields into `%APPDATA%\BLJ_Tools\config.json` while preserving all other keys.
    pub fn save(&self) {
        let path = Self::config_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut map = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_else(Map::new);

        let brand = if self.app_brand_name.trim().is_empty() {
            "BLJ Tools".to_string()
        } else {
            self.app_brand_name.trim().to_string()
        };
        map.insert("app_brand_name".into(), Value::String(brand));
        map.insert("cursive_brand_monogram".into(), Value::Bool(self.cursive_brand_monogram));
        map.insert("clock_widget_enabled".into(), Value::Bool(self.clock_widget_enabled));
        map.insert("clock_widget_style".into(), Value::Number(self.clock_widget_style.into()));
        map.insert("stats_widget_enabled".into(), Value::Bool(self.stats_widget_enabled));
        map.insert("wallpaper_auto_pause".into(), Value::Bool(self.wallpaper_auto_pause));
        map.insert(
            "live_wallpaper_path".into(),
            self.live_wallpaper_path
                .as_ref()
                .map(|p| Value::String(p.clone()))
                .unwrap_or(Value::Null),
        );
        map.insert("taskview_bar_glass".into(), Value::Bool(self.taskview_bar_glass));
        map.insert("tray_overflow_glass".into(), Value::Bool(self.tray_overflow_glass));
        map.insert(
            "double_click_desktop_hide".into(),
            Value::Bool(self.double_click_desktop_hide),
        );

        if let Ok(txt) = serde_json::to_string_pretty(&Value::Object(map)) {
            let _ = std::fs::write(path, txt);
        }
    }

    pub fn display_brand(&self) -> &str {
        let t = self.app_brand_name.trim();
        if t.is_empty() {
            blj_shell_core::APP
        } else {
            t
        }
    }

    pub fn initials(&self) -> String {
        let base = self.display_brand();
        let mut parts = base.split_whitespace();
        if let Some(first) = parts.next() {
            let rest: Vec<&str> = parts.collect();
            if !rest.is_empty()
                && (2..=4).contains(&first.chars().count())
                && first.chars().all(|c| c.is_ascii_uppercase())
            {
                return first.to_string();
            }
        }
        let initials: String = base
            .split_whitespace()
            .filter_map(|w| w.chars().next())
            .take(3)
            .map(|c| c.to_ascii_uppercase())
            .collect();
        if initials.is_empty() {
            "BLJ".into()
        } else {
            initials
        }
    }
}

/// Returns live working-set RAM (in MB) for `blj-shell.exe` and `blj-toolbox.exe`.
pub fn ram_breakdown() -> (f64, f64) {
    let mut shell_mb = 0.0;
    let mut host_mb = 0.0;
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return (0.0, 0.0);
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let exe = String::from_utf16_lossy(&entry.szExeFile[..len]).to_ascii_lowercase();
                if exe == "blj-shell.exe" || exe == "blj-toolbox.exe" {
                    if let Ok(proc_h) =
                        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, entry.th32ProcessID)
                    {
                        let mut pmc = PROCESS_MEMORY_COUNTERS {
                            cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
                            ..Default::default()
                        };
                        if K32GetProcessMemoryInfo(
                            proc_h,
                            &mut pmc,
                            size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
                        )
                        .as_bool()
                        {
                            let mb = pmc.WorkingSetSize as f64 / (1024.0 * 1024.0);
                            if exe == "blj-shell.exe" {
                                shell_mb += mb;
                            } else {
                                host_mb += mb;
                            }
                        }
                        let _ = CloseHandle(proc_h);
                    }
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    (shell_mb, host_mb)
}
