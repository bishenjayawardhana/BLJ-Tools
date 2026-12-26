//! Real-Time Windows Hardware Monitor Engine (CTM工具-style).
//! Polls CPU %, RAM GB/%, Network Down/Up speed (via Win32 `GetIfTable2`),
//! Disk C: free/total GB, Battery %, System Uptime, and optional NVIDIA GPU % & Temp
//! (polled asynchronously in a background thread so the UI never stalls).

use std::mem::size_of;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::SystemInformation::{
    GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::Win32::System::Threading::{
    GetSystemTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

#[derive(Debug, Clone, Default)]
pub struct HardwareSnapshot {
    pub cpu_percent: f32,
    pub ram_percent: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub gpu_percent: Option<f32>,
    pub gpu_temp_c: Option<f32>,
    pub gpu_name: String,
    pub net_down_kbps: f32,
    pub net_up_kbps: f32,
    pub disk_c_used_gb: f32,
    pub disk_c_total_gb: f32,
    pub battery_percent: Option<u8>,
    pub on_ac_power: bool,
    pub uptime_mins: u64,
}

impl HardwareSnapshot {
    pub fn format_speed(kbps: f32) -> String {
        if kbps >= 1024.0 {
            format!("{:.1} MB/s", kbps / 1024.0)
        } else {
            format!("{:.0} KB/s", kbps)
        }
    }

    pub fn format_uptime(&self) -> String {
        let h = self.uptime_mins / 60;
        let m = self.uptime_mins % 60;
        format!("{h}h {m:02}m")
    }
}

pub struct HardwareMonitor {
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
    prev_rx: u64,
    prev_tx: u64,
    last_sample: Instant,
    snapshot: HardwareSnapshot,
    gpu_shared: Arc<Mutex<(Option<f32>, Option<f32>, String)>>,
}

impl Default for HardwareMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl HardwareMonitor {
    pub fn new() -> Self {
        let (idle, kernel, user) = read_cpu_times();
        let (rx, tx) = read_net_bytes();
        let gpu_shared = Arc::new(Mutex::new((None, None, String::new())));

        // Spawn ultra-light background GPU poller (runs nvidia-smi every 2.5s if installed; exits if not)
        let gpu_clone = gpu_shared.clone();
        std::thread::spawn(move || {
            #[cfg(windows)]
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            loop {
                let mut cmd = Command::new("nvidia-smi");
                cmd.args([
                    "--query-gpu=utilization.gpu,temperature.gpu,name",
                    "--format=csv,noheader,nounits",
                ]);
                #[cfg(windows)]
                cmd.creation_flags(CREATE_NO_WINDOW);
                match cmd.output() {
                    Ok(out) if out.status.success() => {
                        let text = String::from_utf8_lossy(&out.stdout);
                        if let Some(line) = text.lines().next() {
                            let parts: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
                            if parts.len() >= 3 {
                                let util = parts[0].parse::<f32>().ok();
                                let temp = parts[1].parse::<f32>().ok();
                                let name = parts[2].to_string();
                                if let Ok(mut g) = gpu_clone.lock() {
                                    *g = (util, temp, name);
                                }
                            }
                        }
                    }
                    _ => break, // nvidia-smi not available -> stop thread (0% CPU)
                }
                std::thread::sleep(Duration::from_millis(2500));
            }
        });

        let mut mon = Self {
            prev_idle: idle,
            prev_kernel: kernel,
            prev_user: user,
            prev_rx: rx,
            prev_tx: tx,
            last_sample: Instant::now() - Duration::from_secs(2),
            snapshot: HardwareSnapshot::default(),
            gpu_shared,
        };
        mon.sample();
        mon
    }

    pub fn sample(&mut self) -> &HardwareSnapshot {
        let elapsed = self.last_sample.elapsed().as_secs_f32();
        if elapsed < 0.8 {
            return &self.snapshot;
        }
        self.last_sample = Instant::now();

        // CPU %
        let (idle, kernel, user) = read_cpu_times();
        let d_idle = idle.saturating_sub(self.prev_idle);
        let d_total = kernel
            .saturating_sub(self.prev_kernel)
            .saturating_add(user.saturating_sub(self.prev_user));
        self.prev_idle = idle;
        self.prev_kernel = kernel;
        self.prev_user = user;
        if d_total > 0 {
            let busy = d_total.saturating_sub(d_idle) as f64;
            self.snapshot.cpu_percent = ((busy / d_total as f64) * 100.0).clamp(0.0, 100.0) as f32;
        }

        // RAM
        unsafe {
            let mut mem = MEMORYSTATUSEX {
                dwLength: size_of::<MEMORYSTATUSEX>() as u32,
                ..Default::default()
            };
            if GlobalMemoryStatusEx(&mut mem).is_ok() {
                let total_gb = mem.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0);
                let avail_gb = mem.ullAvailPhys as f64 / (1024.0 * 1024.0 * 1024.0);
                self.snapshot.ram_total_gb = total_gb as f32;
                self.snapshot.ram_used_gb = (total_gb - avail_gb).max(0.0) as f32;
                self.snapshot.ram_percent = mem.dwMemoryLoad as f32;
            }
        }

        // Network Down/Up speed
        let (rx, tx) = read_net_bytes();
        let dt = elapsed.max(0.2);
        self.snapshot.net_down_kbps =
            (rx.saturating_sub(self.prev_rx) as f32 / 1024.0) / dt;
        self.snapshot.net_up_kbps =
            (tx.saturating_sub(self.prev_tx) as f32 / 1024.0) / dt;
        self.prev_rx = rx;
        self.prev_tx = tx;

        // Disk C:
        let (used_gb, total_gb) = read_disk_c_gb();
        self.snapshot.disk_c_used_gb = used_gb;
        self.snapshot.disk_c_total_gb = total_gb;

        // Battery
        unsafe {
            let mut sps = SYSTEM_POWER_STATUS::default();
            if GetSystemPowerStatus(&mut sps).is_ok() {
                self.snapshot.battery_percent = if sps.BatteryLifePercent <= 100 {
                    Some(sps.BatteryLifePercent)
                } else {
                    None
                };
                self.snapshot.on_ac_power = sps.ACLineStatus == 1;
            }
        }

        // Uptime
        unsafe {
            self.snapshot.uptime_mins = GetTickCount64() / 60_000;
        }

        // GPU (from background thread)
        if let Ok(g) = self.gpu_shared.lock() {
            self.snapshot.gpu_percent = g.0;
            self.snapshot.gpu_temp_c = g.1;
            self.snapshot.gpu_name = g.2.clone();
        }

        &self.snapshot
    }
}

fn ft_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn read_cpu_times() -> (u64, u64, u64) {
    unsafe {
        let mut idle = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_ok() {
            (ft_to_u64(idle), ft_to_u64(kernel), ft_to_u64(user))
        } else {
            (0, 0, 0)
        }
    }
}

fn read_net_bytes() -> (u64, u64) {
    unsafe {
        let mut table_ptr: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if GetIfTable2(&mut table_ptr).is_err() || table_ptr.is_null() {
            return (0, 0);
        }
        let count = (*table_ptr).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*table_ptr).Table.as_ptr(), count);
        let mut rx: u64 = 0;
        let mut tx: u64 = 0;
        for row in rows {
            // Skip loopback (type 24) and virtual non-hardware interfaces
            if row.Type == 24 {
                continue;
            }
            rx = rx.saturating_add(row.InOctets);
            tx = tx.saturating_add(row.OutOctets);
        }
        FreeMibTable(table_ptr as *const _);
        (rx, tx)
    }
}

fn read_disk_c_gb() -> (f32, f32) {
    unsafe {
        let root: Vec<u16> = "C:\\\0".encode_utf16().collect();
        let mut free_avail: u64 = 0;
        let mut total: u64 = 0;
        let mut total_free: u64 = 0;
        if GetDiskFreeSpaceExW(
            PCWSTR(root.as_ptr()),
            Some(&mut free_avail),
            Some(&mut total),
            Some(&mut total_free),
        )
        .is_ok()
            && total > 0
        {
            let gb = 1024.0 * 1024.0 * 1024.0;
            let t = total as f64 / gb;
            let u = total.saturating_sub(total_free) as f64 / gb;
            (u as f32, t as f32)
        } else {
            (0.0, 0.0)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeatureRamKind {
    Process,
    InProcess,
}

impl FeatureRamKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Process => "Process",
            Self::InProcess => "In-Process",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FeatureRamEntry {
    pub name: String,
    pub process_name: String,
    pub kind: FeatureRamKind,
    pub active: bool,
    pub ram_mb: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InProcessFeatureFlags {
    pub clock_widget: bool,
    pub stats_widget: bool,
    pub live_wallpaper: bool,
    pub search_index: bool,
}

#[inline]
fn utf16_eq_ascii_ignore_case(wide: &[u16], ascii: &[u8]) -> bool {
    if wide.len() != ascii.len() {
        return false;
    }
    wide.iter().zip(ascii.iter()).all(|(&w, &a)| {
        w <= 0x7F && (w as u8).to_ascii_lowercase() == a.to_ascii_lowercase()
    })
}

/// Query OS Working Set RAM (MB) for `[blj-toolbox.exe, blj-shell.exe, blj-launcher.exe]`
/// via ToolHelp32 + `GetProcessMemoryInfo` with zero per-process heap allocations.
fn query_blj_process_working_sets() -> [f64; 3] {
    let mut totals = [0.0_f64; 3];
    const TARGETS: [&[u8]; 3] = [
        b"blj-toolbox.exe",
        b"blj-shell.exe",
        b"blj-launcher.exe",
    ];

    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return totals;
        };
        if snap.is_invalid() {
            return totals;
        }
        let mut pe = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                let nul = pe
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(pe.szExeFile.len());
                let exe_slice = &pe.szExeFile[..nul];
                for (idx, &target) in TARGETS.iter().enumerate() {
                    if utf16_eq_ascii_ignore_case(exe_slice, target) {
                        if let Ok(proc_h) =
                            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pe.th32ProcessID)
                        {
                            let mut pmc = PROCESS_MEMORY_COUNTERS {
                                cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
                                ..Default::default()
                            };
                            if GetProcessMemoryInfo(proc_h, &mut pmc, pmc.cb).is_ok() {
                                totals[idx] += pmc.WorkingSetSize as f64 / (1024.0 * 1024.0);
                            }
                            let _ = CloseHandle(proc_h);
                        }
                        break;
                    }
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    totals
}

pub(crate) fn build_feature_ram_entries(
    proc_mb: [f64; 3],
    flags: &InProcessFeatureFlags,
) -> Vec<FeatureRamEntry> {
    let [toolbox_mb, shell_mb, launcher_mb] = proc_mb;

    vec![
        FeatureRamEntry {
            name: "BLJ Tools UI".into(),
            process_name: "blj-toolbox.exe".into(),
            kind: FeatureRamKind::Process,
            active: toolbox_mb > 0.0,
            ram_mb: toolbox_mb,
        },
        FeatureRamEntry {
            name: "BLJ Glass Shell".into(),
            process_name: "blj-shell.exe".into(),
            kind: FeatureRamKind::Process,
            active: shell_mb > 0.0,
            ram_mb: shell_mb,
        },
        FeatureRamEntry {
            name: "Search / Launcher".into(),
            process_name: "blj-launcher.exe".into(),
            kind: FeatureRamKind::Process,
            active: launcher_mb > 0.0,
            ram_mb: launcher_mb,
        },
        FeatureRamEntry {
            name: "Clock Widget".into(),
            process_name: "GDI+ surface".into(),
            kind: FeatureRamKind::InProcess,
            active: flags.clock_widget,
            ram_mb: if flags.clock_widget { 1.5 } else { 0.0 },
        },
        FeatureRamEntry {
            name: "System HUD Widget".into(),
            process_name: "GDI+ surface".into(),
            kind: FeatureRamKind::InProcess,
            active: flags.stats_widget,
            ram_mb: if flags.stats_widget { 2.0 } else { 0.0 },
        },
        FeatureRamEntry {
            name: "Live Wallpaper".into(),
            process_name: "WorkerW host".into(),
            kind: FeatureRamKind::InProcess,
            active: flags.live_wallpaper,
            ram_mb: if flags.live_wallpaper { 1.2 } else { 0.0 },
        },
        FeatureRamEntry {
            name: "Search Index".into(),
            process_name: "Index cache".into(),
            kind: FeatureRamKind::InProcess,
            active: flags.search_index,
            ram_mb: if flags.search_index { 4.0 } else { 0.0 },
        },
    ]
}

/// Collect live OS process Working Set breakdown for BLJ ecosystem executables
/// plus active in-process feature buffer/cache estimates.
pub fn collect_feature_ram_usage(flags: &InProcessFeatureFlags) -> Vec<FeatureRamEntry> {
    let proc_mb = query_blj_process_working_sets();
    build_feature_ram_entries(proc_mb, flags)
}

/// Total Ecosystem Working Set RAM (MB), summing ONLY `FeatureRamKind::Process` entries
/// so shared process memory is never double-counted with `InProcess` buffer estimates.
pub fn total_ecosystem_ram_mb(entries: &[FeatureRamEntry]) -> f64 {
    entries
        .iter()
        .filter(|e| e.kind == FeatureRamKind::Process)
        .map(|e| e.ram_mb)
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_monitor_reads_valid_ram_and_disk() {
        let mut mon = HardwareMonitor::new();
        let s = mon.sample();
        assert!(s.ram_total_gb > 1.0, "RAM total should be > 1 GB");
        assert!(s.disk_c_total_gb > 10.0, "C: drive total should be > 10 GB");
    }

    #[test]
    fn feature_ram_breakdown_avoids_double_counting() {
        let flags = InProcessFeatureFlags {
            clock_widget: true,
            stats_widget: true,
            live_wallpaper: false,
            search_index: false,
        };
        let entries = build_feature_ram_entries([18.5, 22.0, 0.0], &flags);
        assert_eq!(entries.len(), 7);
        assert_eq!(entries[0].name, "BLJ Tools UI");
        assert!(entries[0].active);
        assert!(!entries[2].active);
        assert!(entries[3].active);
        assert_eq!(entries[3].kind, FeatureRamKind::InProcess);
        assert!(!entries[5].active);
        // Total Ecosystem sums only Process entries (18.5 + 22.0 = 40.5), NOT InProcess estimates
        assert!((total_ecosystem_ram_mb(&entries) - 40.5).abs() < 1e-6);
    }

    #[test]
    fn collect_feature_ram_usage_queries_os_cleanly() {
        let entries = collect_feature_ram_usage(&InProcessFeatureFlags::default());
        assert_eq!(entries.len(), 7);
        assert!(total_ecosystem_ram_mb(&entries) >= 0.0);
    }

    #[test]
    fn feature_ram_all_flag_combinations_never_double_count_or_nan() {
        let proc_mb = [14.25, 29.75, 8.5];
        let expected_total: f64 = proc_mb.iter().sum();

        for mask in 0u8..16 {
            let flags = InProcessFeatureFlags {
                clock_widget: (mask & 1) != 0,
                stats_widget: (mask & 2) != 0,
                live_wallpaper: (mask & 4) != 0,
                search_index: (mask & 8) != 0,
            };
            let entries = build_feature_ram_entries(proc_mb, &flags);
            assert_eq!(entries.len(), 7);
            for e in &entries {
                assert!(e.ram_mb.is_finite() && e.ram_mb >= 0.0);
            }
            assert_eq!(entries[3].active, flags.clock_widget);
            assert_eq!(entries[4].active, flags.stats_widget);
            assert_eq!(entries[5].active, flags.live_wallpaper);
            assert_eq!(entries[6].active, flags.search_index);
            assert!((total_ecosystem_ram_mb(&entries) - expected_total).abs() < 1e-9);
        }

        // Also test all-false and all-true against live OS query (current runner PID safety)
        for all_on in [false, true] {
            let flags = InProcessFeatureFlags {
                clock_widget: all_on,
                stats_widget: all_on,
                live_wallpaper: all_on,
                search_index: all_on,
            };
            let live = collect_feature_ram_usage(&flags);
            assert_eq!(live.len(), 7);
            for e in &live {
                assert!(e.ram_mb.is_finite() && e.ram_mb >= 0.0);
            }
            let total = total_ecosystem_ram_mb(&live);
            let proc_sum: f64 = live
                .iter()
                .filter(|e| e.kind == FeatureRamKind::Process)
                .map(|e| e.ram_mb)
                .sum();
            assert!((total - proc_sum).abs() < 1e-9);
        }
    }

    #[test]
    fn utf16_ascii_case_insensitive_match_edges() {
        let exe: Vec<u16> = "BLJ-Toolbox.EXE".encode_utf16().collect();
        assert!(utf16_eq_ascii_ignore_case(&exe, b"blj-toolbox.exe"));
        assert!(!utf16_eq_ascii_ignore_case(&exe, b"blj-toolbox.ex"));
        let non_ascii: Vec<u16> = "blj-\u{00E9}".encode_utf16().collect();
        assert!(!utf16_eq_ascii_ignore_case(&non_ascii, b"blj-e"));
    }
}
