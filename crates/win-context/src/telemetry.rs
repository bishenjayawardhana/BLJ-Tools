//! Live Windows System Telemetry for the Liquid Glass Top Status Pill (`F4`):
//! - Local Date & Time (`GetLocalTime`)
//! - Live CPU % (`GetSystemTimes` delta)
//! - Live RAM % (`GlobalMemoryStatusEx`)
//! - Live Battery % (`GetSystemPowerStatus`)

use std::mem::size_of;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::{
    GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::Win32::System::Threading::GetSystemTimes;

#[derive(Debug, Clone)]
pub struct SystemTelemetry {
    pub date_time: String,
    pub cpu_percent: u8,
    pub ram_percent: u8,
    pub battery_percent: Option<u8>,
    pub on_ac_power: bool,
}

impl SystemTelemetry {
    /// Deterministic realistic values for headless `--snapshot` rendering.
    pub fn snapshot_default() -> Self {
        Self {
            date_time: "Tue Dec 22  09:41".into(),
            cpu_percent: 18,
            ram_percent: 42,
            battery_percent: Some(94),
            on_ac_power: true,
        }
    }

    /// Format cleanly for the Liquid Glass Top Status Pill.
    pub fn format_pill(&self) -> String {
        match self.battery_percent {
            Some(bat) => format!(
                "{}   |   CPU {:>2}%  ·  RAM {:>2}%  ·  BAT {:>2}%",
                self.date_time, self.cpu_percent, self.ram_percent, bat
            ),
            None => format!(
                "{}   |   CPU {:>2}%  ·  RAM {:>2}%  ·  AC",
                self.date_time, self.cpu_percent, self.ram_percent
            ),
        }
    }
}

pub struct TelemetrySampler {
    prev_times: Option<(u64, u64, u64)>,
    last_sample: Option<Instant>,
    cached: SystemTelemetry,
}

impl Default for TelemetrySampler {
    fn default() -> Self {
        Self::new()
    }
}

impl TelemetrySampler {
    pub fn new() -> Self {
        let mut sampler = Self {
            prev_times: read_system_times(),
            last_sample: None,
            cached: SystemTelemetry::snapshot_default(),
        };
        sampler.refresh_now();
        sampler
    }

    /// Sample live Windows telemetry at most once per second (0% overhead between polls).
    pub fn sample(&mut self) -> &SystemTelemetry {
        let should_poll = self
            .last_sample
            .map(|t| t.elapsed() >= Duration::from_secs(1))
            .unwrap_or(true);
        if should_poll {
            self.refresh_now();
        }
        &self.cached
    }

    fn refresh_now(&mut self) {
        self.last_sample = Some(Instant::now());

        // 1. Local Date & Time
        let date_time = format_local_time();

        // 2. CPU % via GetSystemTimes delta
        let mut cpu_percent = self.cached.cpu_percent;
        if let Some(curr) = read_system_times() {
            if let Some(prev) = self.prev_times {
                let d_idle = curr.0.saturating_sub(prev.0);
                let d_kernel = curr.1.saturating_sub(prev.1);
                let d_user = curr.2.saturating_sub(prev.2);
                let total = d_kernel.saturating_add(d_user);
                if total > 0 {
                    let busy = total.saturating_sub(d_idle);
                    cpu_percent = ((busy * 100) / total).min(100) as u8;
                }
            }
            self.prev_times = Some(curr);
        }

        // 3. RAM % via GlobalMemoryStatusEx
        let ram_percent = unsafe {
            let mut ms = MEMORYSTATUSEX {
                dwLength: size_of::<MEMORYSTATUSEX>() as u32,
                ..Default::default()
            };
            if GlobalMemoryStatusEx(&mut ms).is_ok() {
                ms.dwMemoryLoad.min(100) as u8
            } else {
                0
            }
        };

        // 4. Battery % via GetSystemPowerStatus
        let (battery_percent, on_ac_power) = unsafe {
            let mut sps = SYSTEM_POWER_STATUS::default();
            if GetSystemPowerStatus(&mut sps).is_ok() {
                let bat = if sps.BatteryLifePercent <= 100 && (sps.BatteryFlag & 128) == 0 {
                    Some(sps.BatteryLifePercent)
                } else {
                    None
                };
                (bat, sps.ACLineStatus == 1)
            } else {
                (None, true)
            }
        };

        self.cached = SystemTelemetry {
            date_time,
            cpu_percent,
            ram_percent,
            battery_percent,
            on_ac_power,
        };
    }
}

fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn read_system_times() -> Option<(u64, u64, u64)> {
    unsafe {
        let mut idle = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_ok() {
            Some((
                filetime_to_u64(idle),
                filetime_to_u64(kernel),
                filetime_to_u64(user),
            ))
        } else {
            None
        }
    }
}

fn format_local_time() -> String {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    unsafe {
        let st = GetLocalTime();
        let dow = DAYS.get(st.wDayOfWeek as usize).copied().unwrap_or("Day");
        let mon = MONTHS
            .get((st.wMonth as usize).saturating_sub(1))
            .copied()
            .unwrap_or("Mon");
        format!(
            "{dow} {mon} {:02}  {:02}:{:02}",
            st.wDay, st.wHour, st.wMinute
        )
    }
}

/// Filename-safe local timestamp (`YYYYMMDD_HHMMSS`) for `F9` instant screenshots.
pub fn local_timestamp_filename() -> String {
    unsafe {
        let st = GetLocalTime();
        format!(
            "{:04}{:02}{:02}_{:02}{:02}{:02}",
            st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telemetry_formats_with_and_without_battery() {
        let with_bat = SystemTelemetry::snapshot_default();
        let s1 = with_bat.format_pill();
        assert!(s1.contains("CPU 18%"));
        assert!(s1.contains("RAM 42%"));
        assert!(s1.contains("BAT 94%"));

        let desktop = SystemTelemetry {
            date_time: "Tue Dec 22  09:41".into(),
            cpu_percent: 7,
            ram_percent: 31,
            battery_percent: None,
            on_ac_power: true,
        };
        let s2 = desktop.format_pill();
        assert!(s2.contains("CPU  7%"));
        assert!(s2.contains("RAM 31%"));
        assert!(s2.ends_with("AC"));
    }
}
