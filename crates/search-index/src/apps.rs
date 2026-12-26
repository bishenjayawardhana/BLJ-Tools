//! Windows Start Menu & Built-In Command Indexer.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::calc::{eval_expression, eval_unit_conversion, format_number};
use crate::fuzzy::fuzzy_score;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryKind {
    App,
    Calculator,
    Command,
    Companion,
}

#[derive(Debug, Clone)]
pub struct SearchEntry {
    pub title: String,
    pub subtitle: String,
    pub kind: EntryKind,
    /// File path, URL, or internal command ID (`cmd:toggle_mode`, `cmd:cycle_backdrop`, etc.)
    pub action: String,
}

pub struct SearchIndex {
    entries: Vec<SearchEntry>,
    /// Frecency launch counts keyed by `action` (persisted across sessions).
    launch_counts: HashMap<String, u32>,
}

impl SearchIndex {
    /// Scan Windows Start Menu folders + register built-in BLJ_Win commands and companion shortcuts.
    pub fn build(
        rustyfiles_path: Option<&str>,
        argus_path: Option<&str>,
        filee_path: Option<&str>,
    ) -> Self {
        let mut entries = Vec::with_capacity(256);
        let mut seen = HashSet::new();

        // 1. Companion Suite Integrations (RustyFiles / Argus / Filee)
        entries.push(SearchEntry {
            title: "Files (RustyFiles / Explorer)".into(),
            subtitle: rustyfiles_path
                .map(|p| format!("Companion: {p}"))
                .unwrap_or_else(|| "Opens File Explorer (set rustyfiles_path in config.json)".into()),
            kind: EntryKind::Companion,
            action: rustyfiles_path
                .map(|s| s.to_string())
                .unwrap_or_else(|| "explorer.exe".into()),
        });
        entries.push(SearchEntry {
            title: "Task Manager (Argus / TaskMgr)".into(),
            subtitle: argus_path
                .map(|p| format!("Companion: {p}"))
                .unwrap_or_else(|| "Opens Task Manager (set argus_path in config.json)".into()),
            kind: EntryKind::Companion,
            action: argus_path
                .map(|s| s.to_string())
                .unwrap_or_else(|| "taskmgr.exe".into()),
        });
        if let Some(fp) = filee_path {
            entries.push(SearchEntry {
                title: "Filee Converter".into(),
                subtitle: format!("Companion: {fp}"),
                kind: EntryKind::Companion,
                action: fp.to_string(),
            });
        }

        // 2. Built-in Windows Core Apps (always searchable even if stored as UWP/WindowsApps)
        for (title, subtitle, action) in [
            ("Windows Terminal", "Application · Modern command-line shell", "wt.exe"),
            ("Notepad", "Application · Fast text editor", "notepad.exe"),
            ("Windows Settings", "Application · System preferences", "ms-settings:"),
        ] {
            if seen.insert(title.to_ascii_lowercase()) {
                entries.push(SearchEntry {
                    title: title.into(),
                    subtitle: subtitle.into(),
                    kind: EntryKind::App,
                    action: action.into(),
                });
            }
        }

        // 3. Built-in BLJ_Win In-App Controls
        for (title, subtitle, cmd) in [
            ("BLJ: Switch Layout Mode", "Toggle Spotlight / Floating Dock / Both (F2)", "cmd:toggle_mode"),
            ("BLJ: Cycle Backdrop Mode", "Switch between Live Desktop and 7 APCA test backdrops (F3)", "cmd:cycle_backdrop"),
            ("BLJ: Toggle Top Status Pill", "Show/hide Liquid Glass telemetry status pill (F4)", "cmd:toggle_top_bar"),
            ("BLJ: Toggle Controls Panel", "Open/close live Liquid Glass optical sliders (F1)", "cmd:toggle_controls"),
            ("BLJ: Toggle Screenshot Visibility", "Allow Snipping Tool / OBS to capture BLJ_Win (F6)", "cmd:toggle_screenshot_mode"),
            ("BLJ: Save Instant Screenshot", "Render live Liquid Glass frame to screenshots/ PNG (F9)", "cmd:save_screenshot"),
            ("BLJ: Toggle Windows Taskbar", "Hide/restore native Windows taskbar safely (F8)", "cmd:toggle_taskbar"),
            ("BLJ: Toggle Windows Startup", "Enable/disable BLJ_Win auto-start on login", "cmd:toggle_autostart"),
            ("BLJ: Lock PC", "Lock Windows workstation immediately (Win+L)", "cmd:lock_pc"),
            ("BLJ: Save Config", "Save current optical & layout settings to config.json (Ctrl+S)", "cmd:save_config"),
            ("BLJ: Quit Launcher", "Exit BLJ_Win cleanly (Esc)", "cmd:quit"),
        ] {
            entries.push(SearchEntry {
                title: title.into(),
                subtitle: subtitle.into(),
                kind: EntryKind::Command,
                action: cmd.into(),
            });
        }

        // 3. Scan Windows Start Menu (User + All Users)
        let mut roots = Vec::new();
        if let Ok(appdata) = std::env::var("APPDATA") {
            roots.push(PathBuf::from(appdata).join("Microsoft\\Windows\\Start Menu\\Programs"));
        }
        if let Ok(progdata) = std::env::var("ProgramData") {
            roots.push(PathBuf::from(progdata).join("Microsoft\\Windows\\Start Menu\\Programs"));
        }

        for root in roots {
            scan_dir(&root, &mut entries, &mut seen, 0);
        }

        let launch_counts = Self::load_history();
        Self {
            entries,
            launch_counts,
        }
    }

    fn history_path() -> PathBuf {
        let base = std::env::var("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        base.join("BLJ_Win").join("history.txt")
    }

    fn load_history() -> HashMap<String, u32> {
        let mut map = HashMap::new();
        if let Ok(text) = std::fs::read_to_string(Self::history_path()) {
            for line in text.lines() {
                if let Some((count_s, action)) = line.split_once('\t') {
                    if let Ok(c) = count_s.parse::<u32>() {
                        map.insert(action.to_string(), c);
                    }
                }
            }
        }
        map
    }

    /// Record a launch so frequently used apps rise to #1 automatically (Raycast-style frecency).
    pub fn record_launch(&mut self, action: &str) {
        *self.launch_counts.entry(action.to_string()).or_insert(0) += 1;
        let path = Self::history_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut out = String::new();
        for (act, cnt) in &self.launch_counts {
            out.push_str(&format!("{cnt}\t{act}\n"));
        }
        let _ = std::fs::write(path, out);
    }

    pub fn app_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| e.kind == EntryKind::App)
            .count()
    }

    /// Query the index and return up to `limit` ranked results (instant path browser, calculator, fuzzy apps/commands).
    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchEntry> {
        // 0. Instant Web Search Shortcuts (`g <query>`, `yt <query>`, `gh <query>`) & Direct URLs
        let trimmed = query.trim();
        if let Some(rest) = trimmed.strip_prefix("g ").filter(|s| !s.trim().is_empty()) {
            let encoded = rest.trim().replace(' ', "+");
            return vec![SearchEntry {
                title: format!("Search Google for \"{}\"", rest.trim()),
                subtitle: "Web Search · Opens in default browser".into(),
                kind: EntryKind::Command,
                action: format!("https://www.google.com/search?q={encoded}"),
            }];
        }
        if let Some(rest) = trimmed.strip_prefix("yt ").filter(|s| !s.trim().is_empty()) {
            let encoded = rest.trim().replace(' ', "+");
            return vec![SearchEntry {
                title: format!("Search YouTube for \"{}\"", rest.trim()),
                subtitle: "Web Search · Opens in default browser".into(),
                kind: EntryKind::Command,
                action: format!("https://www.youtube.com/results?search_query={encoded}"),
            }];
        }
        if let Some(rest) = trimmed.strip_prefix("gh ").filter(|s| !s.trim().is_empty()) {
            let encoded = rest.trim().replace(' ', "+");
            return vec![SearchEntry {
                title: format!("Search GitHub for \"{}\"", rest.trim()),
                subtitle: "Web Search · Opens in default browser".into(),
                kind: EntryKind::Command,
                action: format!("https://github.com/search?q={encoded}"),
            }];
        }
        if (trimmed.starts_with("http://") || trimmed.starts_with("https://"))
            && !trimmed.contains(' ')
        {
            return vec![SearchEntry {
                title: format!("Open {trimmed}"),
                subtitle: "Direct URL · Opens in default browser".into(),
                kind: EntryKind::Command,
                action: trimmed.to_string(),
            }];
        }

        if crate::path_browser::is_path_query(query) {
            let browsed = crate::path_browser::browse_path(query, limit);
            if !browsed.is_empty() {
                return browsed;
            }
        }
        let mut results = Vec::new();

        // Instant unit conversion (e.g. `100 km to mi`, `72 f to c`, `4 gb to mb`)
        if let Some((formatted, sub)) = eval_unit_conversion(query) {
            results.push(SearchEntry {
                title: format!("= {formatted}"),
                subtitle: sub,
                kind: EntryKind::Calculator,
                action: format!("calc:{formatted}"),
            });
        }

        // Instant calculator result at top if expression is valid
        if let Some(val) = eval_expression(query) {
            let formatted = format_number(val);
            results.push(SearchEntry {
                title: format!("= {formatted}"),
                subtitle: format!("Calculator · {}", query.trim()),
                kind: EntryKind::Calculator,
                action: format!("calc:{formatted}"),
            });
        }

        let mut scored: Vec<(i32, &SearchEntry)> = self
            .entries
            .iter()
            .filter_map(|e| {
                let s_title = fuzzy_score(query, &e.title);
                let s_sub = fuzzy_score(query, &e.subtitle).map(|s| s / 2);
                let base = match (s_title, s_sub) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (Some(a), None) => Some(a),
                    (None, Some(b)) => Some(b),
                    (None, None) => None,
                }?;
                let freq_boost = self
                    .launch_counts
                    .get(&e.action)
                    .copied()
                    .unwrap_or(0)
                    .min(8) as i32
                    * 30;
                Some((base + freq_boost, e))
            })
            .collect();

        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));

        for (_, entry) in scored.into_iter().take(limit.saturating_sub(results.len())) {
            results.push(entry.clone());
        }
        results
    }
}

fn scan_dir(dir: &Path, out: &mut Vec<SearchEntry>, seen: &mut HashSet<String>, depth: usize) {
    if depth > 4 {
        return;
    }
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read_dir.flatten() {
        let path = entry.path();
        if path.is_dir() {
            scan_dir(&path, out, seen, depth + 1);
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !matches!(ext.to_ascii_lowercase().as_str(), "lnk" | "url" | "exe") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let lower = stem.to_ascii_lowercase();
        if lower.contains("uninstall") || lower.contains("readme") || lower.contains("help") {
            continue;
        }
        if seen.insert(lower) {
            out.push(SearchEntry {
                title: stem.to_string(),
                subtitle: "Application".into(),
                kind: EntryKind::App,
                action: path.to_string_lossy().into_owned(),
            });
        }
    }
}
