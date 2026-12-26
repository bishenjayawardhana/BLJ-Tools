//! Instant local filesystem path browser for Spotlight (RustyFiles-inspired).
//! Typing `D:\Work`, `C:\Users`, or `~\Downloads` lists folders & files instantaneously.

use std::path::{Path, PathBuf};

use crate::apps::{EntryKind, SearchEntry};

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Detect whether `query` looks like a Windows filesystem path (`C:\...`, `D:/...`, `~...`).
pub fn is_path_query(query: &str) -> bool {
    let q = query.trim();
    if q.starts_with('~') {
        return true;
    }
    let bytes = q.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn expand_tilde(query: &str) -> String {
    let q = query.trim();
    if let Some(rest) = q.strip_prefix('~') {
        if let Ok(home) = std::env::var("USERPROFILE") {
            return format!("{home}{rest}");
        }
    }
    q.to_string()
}

/// List matching directories & files for a path query (up to `limit` items, directories first).
pub fn browse_path(query: &str, limit: usize) -> Vec<SearchEntry> {
    let expanded = expand_tilde(query);
    let normalized = expanded.replace('/', "\\");
    let raw_path = PathBuf::from(&normalized);

    let (dir, prefix): (PathBuf, String) = if raw_path.is_dir() && normalized.ends_with('\\') {
        (raw_path, String::new())
    } else if raw_path.is_dir() && normalized.len() == 2 {
        (PathBuf::from(format!("{normalized}\\")), String::new())
    } else if raw_path.is_dir() {
        (raw_path, String::new())
    } else {
        let parent = raw_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("C:\\"));
        let stem = raw_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        (parent, stem)
    };

    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };

    let mut dirs = Vec::new();
    let mut files = Vec::new();

    for entry in rd.flatten().take(256) {
        let p = entry.path();
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !prefix.is_empty() && !name.to_ascii_lowercase().contains(&prefix) {
            continue;
        }
        let is_dir = p.is_dir();
        let subtitle = if is_dir {
            format!("Folder · {}", p.display())
        } else {
            let sz = entry.metadata().map(|m| format_bytes(m.len())).unwrap_or_default();
            format!("File ({sz}) · {}", p.display())
        };
        let item = SearchEntry {
            title: name.to_string(),
            subtitle,
            kind: EntryKind::Companion,
            action: p.to_string_lossy().into_owned(),
        };
        if is_dir {
            dirs.push(item);
        } else {
            files.push(item);
        }
    }

    dirs.sort_by_key(|a| a.title.to_ascii_lowercase());
    files.sort_by_key(|a| a.title.to_ascii_lowercase());
    dirs.into_iter().chain(files).take(limit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_sizes_and_detects_paths() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
        assert!(is_path_query("C:\\Windows"));
        assert!(is_path_query("~\\Desktop"));
        assert!(!is_path_query("chrome"));
    }

    #[test]
    fn browses_windows_directory() {
        let items = browse_path("C:\\Windows\\", 5);
        assert!(!items.is_empty(), "Expected entries in C:\\Windows\\");
    }
}
