//! Ultra-fast directory reader + integrated Filee-style batch converter engine.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use search_index::{
    auto_detect_companion, convert_image_local, format_bytes, is_convertible_image, ConvertFormat,
};

#[derive(Debug, Clone)]
pub struct FileRow {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub size_label: String,
    pub ext_upper: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortMode {
    NameAsc,
    SizeDesc,
}

impl SortMode {
    pub fn toggle(self) -> Self {
        match self {
            Self::NameAsc => Self::SizeDesc,
            Self::SizeDesc => Self::NameAsc,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::NameAsc => "Name ↑",
            Self::SizeDesc => "Size ↓",
        }
    }
}

#[derive(Debug, Clone)]
pub struct QuickPlace {
    pub label: String,
    pub path: PathBuf,
}

pub fn default_quick_places() -> Vec<QuickPlace> {
    let mut places = Vec::new();
    if let Ok(home) = std::env::var("USERPROFILE") {
        let h = PathBuf::from(&home);
        for (label, sub) in [
            ("Desktop", "Desktop"),
            ("Downloads", "Downloads"),
            ("Documents", "Documents"),
            ("Pictures", "Pictures"),
        ] {
            let p = h.join(sub);
            if p.is_dir() {
                places.push(QuickPlace {
                    label: label.into(),
                    path: p,
                });
            }
        }
    }
    for drive in ["C:\\", "D:\\", "E:\\"] {
        let p = PathBuf::from(drive);
        if p.is_dir() {
            places.push(QuickPlace {
                label: format!("Drive {}", &drive[..2]),
                path: p,
            });
        }
    }
    places
}

/// Read directory entries cleanly, folders first, sorted by `sort_mode` and filtered by `filter`.
pub fn list_directory(dir: &Path, filter: &str, sort_mode: SortMode) -> Vec<FileRow> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let q = filter.trim().to_ascii_lowercase();
    let mut rows = Vec::with_capacity(128);

    for entry in rd.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !q.is_empty() && !name.to_ascii_lowercase().contains(&q) {
            continue;
        }
        let is_dir = path.is_dir();
        let size_bytes = if is_dir {
            0
        } else {
            entry.metadata().map(|m| m.len()).unwrap_or(0)
        };
        let size_label = if is_dir {
            "Folder".into()
        } else {
            format_bytes(size_bytes)
        };
        let ext_upper = if is_dir {
            "DIR".into()
        } else {
            path.extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_uppercase())
                .unwrap_or_else(|| "FILE".into())
        };
        rows.push(FileRow {
            name: name.to_string(),
            path,
            is_dir,
            size_bytes,
            size_label,
            ext_upper,
        });
    }

    rows.sort_by(|a, b| {
        b.is_dir.cmp(&a.is_dir).then_with(|| match sort_mode {
            SortMode::NameAsc => a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()),
            SortMode::SizeDesc => b
                .size_bytes
                .cmp(&a.size_bytes)
                .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())),
        })
    });
    rows
}

/// Available conversion target pill shown in the integrated Filee Convert Bar.
#[derive(Debug, Clone)]
pub struct ConvertTarget {
    pub label: String,
    pub target_ext: String,
    pub uses_ffmpeg: bool,
}

pub fn is_media_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "mp4" | "mkv" | "mov" | "avi" | "webm" | "mp3" | "wav" | "flac" | "m4a" | "ogg"
            )
        })
        .unwrap_or(false)
}

/// Determine context-aware conversion targets for the currently selected files (Filee-style).
pub fn available_convert_targets(selected: &[PathBuf]) -> Vec<ConvertTarget> {
    if selected.is_empty() {
        return Vec::new();
    }
    let any_image = selected.iter().any(|p| is_convertible_image(p));
    let any_media = selected.iter().any(|p| is_media_file(p));
    let has_ffmpeg = auto_detect_companion("ffmpeg.exe").is_some();

    let mut targets = Vec::new();
    if any_image {
        for fmt in [
            ConvertFormat::Png,
            ConvertFormat::Jpeg,
            ConvertFormat::Webp,
            ConvertFormat::Bmp,
        ] {
            targets.push(ConvertTarget {
                label: format!("→ {}", fmt.label()),
                target_ext: fmt.ext().into(),
                uses_ffmpeg: false,
            });
        }
    }
    if any_media && has_ffmpeg {
        for (label, ext) in [("→ MP4", "mp4"), ("→ MP3", "mp3"), ("→ WAV", "wav")] {
            targets.push(ConvertTarget {
                label: label.into(),
                target_ext: ext.into(),
                uses_ffmpeg: true,
            });
        }
    }
    // Always offer instant local ZIP compression for any selected file(s) or folder(s)!
    targets.push(ConvertTarget {
        label: "→ ZIP".into(),
        target_ext: "zip".into(),
        uses_ffmpeg: false,
    });
    targets
}

/// Batch-convert all selected files to `target` locally (zero cloud).
/// Returns `(converted_count, first_error_if_any)`.
pub fn batch_convert(selected: &[PathBuf], target: &ConvertTarget) -> (usize, Option<String>) {
    if target.target_ext == "zip" {
        return match compress_to_zip(selected) {
            Ok(_) => (selected.len(), None),
            Err(e) => (0, Some(e)),
        };
    }

    let mut ok_count = 0_usize;
    let mut first_err: Option<String> = None;

    for path in selected {
        if !path.is_file() {
            continue;
        }
        let res = if !target.uses_ffmpeg {
            if let Some(fmt) = ConvertFormat::from_ext(&target.target_ext) {
                convert_image_local(path, fmt).map(|_| ())
            } else {
                Err(format!("Unsupported format: {}", target.target_ext))
            }
        } else {
            convert_via_ffmpeg(path, &target.target_ext)
        };

        match res {
            Ok(()) => ok_count += 1,
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
    }
    (ok_count, first_err)
}

fn convert_via_ffmpeg(src: &Path, target_ext: &str) -> Result<(), String> {
    let ffmpeg = auto_detect_companion("ffmpeg.exe")
        .ok_or_else(|| "ffmpeg.exe not found on PATH".to_string())?;
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("converted");
    let parent = src.parent().unwrap_or_else(|| Path::new("."));
    let out = parent.join(format!("{stem}_converted.{target_ext}"));
    let status = Command::new(ffmpeg)
        .args(["-y", "-i"])
        .arg(src)
        .arg(&out)
        .status()
        .map_err(|e| format!("Failed launching ffmpeg: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("ffmpeg exited with {status}"))
    }
}

/// Compress selected files/folders into a local `.zip` archive beside the first item.
pub fn compress_to_zip(selected: &[PathBuf]) -> Result<PathBuf, String> {
    let first = selected
        .first()
        .ok_or_else(|| "Nothing selected to zip".to_string())?;
    let parent = first.parent().unwrap_or_else(|| Path::new("."));
    let stem = if selected.len() == 1 {
        first
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("archive")
            .to_string()
    } else {
        format!("BLJ_Archive_{}_items", selected.len())
    };
    let out_zip = parent.join(format!("{stem}.zip"));
    let paths_arg = selected
        .iter()
        .map(|p| format!("'{}'", p.display().to_string().replace('\'', "''")))
        .collect::<Vec<_>>()
        .join(",");
    let script = format!(
        "Compress-Archive -Path @({paths_arg}) -DestinationPath '{}' -Force",
        out_zip.display().to_string().replace('\'', "''")
    );
    let status = Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
        .status()
        .map_err(|e| format!("Failed launching Compress-Archive: {e}"))?;
    if status.success() {
        Ok(out_zip)
    } else {
        Err("ZIP compression failed".into())
    }
}

/// Create a new non-colliding folder (`New Folder`, `New Folder (2)`, ...) inside `dir`.
pub fn create_new_folder(dir: &Path) -> Result<PathBuf, String> {
    for n in 1..1000 {
        let name = if n == 1 {
            "New Folder".to_string()
        } else {
            format!("New Folder ({n})")
        };
        let candidate = dir.join(name);
        if !candidate.exists() {
            std::fs::create_dir(&candidate)
                .map_err(|e| format!("Failed creating folder: {e}"))?;
            return Ok(candidate);
        }
    }
    Err("Could not allocate New Folder name".into())
}

/// Copy `sources` into `dest_dir` with automatic collision renaming (`file_copy.ext`).
pub fn copy_files_into(sources: &[PathBuf], dest_dir: &Path) -> (usize, Option<String>) {
    let mut copied = 0_usize;
    let mut first_err = None;
    for src in sources {
        if !src.is_file() {
            continue;
        }
        let Some(name) = src.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let mut target = dest_dir.join(name);
        if target.exists() {
            let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
            let ext = src.extension().and_then(|e| e.to_str());
            for n in 1..1000 {
                let candidate_name = match ext {
                    Some(e) => format!("{stem}_copy{n}.{e}"),
                    None => format!("{stem}_copy{n}"),
                };
                let c = dest_dir.join(candidate_name);
                if !c.exists() {
                    target = c;
                    break;
                }
            }
        }
        match std::fs::copy(src, &target) {
            Ok(_) => copied += 1,
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(format!("Copy failed: {e}"));
                }
            }
        }
    }
    (copied, first_err)
}

/// Build a quick one-line preview summary for Spacebar Quick-Look / Inspector bar.
pub fn quick_preview_summary(path: &Path) -> String {
    if path.is_dir() {
        let count = std::fs::read_dir(path).map(|rd| rd.count()).unwrap_or(0);
        return format!("Folder · {count} items · {}", path.display());
    }
    if is_convertible_image(path) {
        if let Ok((w, h)) = image::image_dimensions(path) {
            let sz = std::fs::metadata(path)
                .map(|m| format_bytes(m.len()))
                .unwrap_or_default();
            return format!("Image · {w}×{h} px · {sz} · Ready for instant conversion below");
        }
    }
    let sz = std::fs::metadata(path)
        .map(|m| format_bytes(m.len()))
        .unwrap_or_default();
    format!("File · {sz} · {}", path.display())
}

/// Collect selected paths from multi-select set + focused index.
pub fn collect_selected_paths(
    rows: &[FileRow],
    multi_selected: &HashSet<usize>,
    cursor_idx: usize,
) -> Vec<PathBuf> {
    if !multi_selected.is_empty() {
        let mut indices: Vec<usize> = multi_selected.iter().copied().collect();
        indices.sort_unstable();
        indices
            .into_iter()
            .filter_map(|i| rows.get(i).map(|r| r.path.clone()))
            .collect()
    } else if let Some(row) = rows.get(cursor_idx) {
        vec![row.path.clone()]
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_windows_directory_folders_first() {
        let rows = list_directory(Path::new("C:\\Windows"), "", SortMode::NameAsc);
        assert!(!rows.is_empty());
        assert!(rows[0].is_dir, "Folders should sort before files");
    }

    #[test]
    fn batch_convert_converts_multiple_images_in_place() {
        let dir = std::env::temp_dir().join("blj_files_batch_test");
        let _ = std::fs::create_dir_all(&dir);
        let p1 = dir.join("sample_a.png");
        let p2 = dir.join("sample_b.png");
        let img = image::RgbaImage::from_pixel(16, 16, image::Rgba([90, 160, 255, 255]));
        img.save(&p1).unwrap();
        img.save(&p2).unwrap();

        let selected = vec![p1.clone(), p2.clone()];
        let targets = available_convert_targets(&selected);
        let jpg_target = targets.iter().find(|t| t.target_ext == "jpg").unwrap();
        let (ok, err) = batch_convert(&selected, jpg_target);
        assert_eq!(ok, 2);
        assert!(err.is_none());
        assert!(dir.join("sample_a_converted.jpg").is_file());
        assert!(dir.join("sample_b_converted.jpg").is_file());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
