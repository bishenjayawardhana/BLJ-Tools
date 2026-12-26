//! Filee-inspired zero-cloud offline quick file converter & companion suite auto-detector.
//! Supports instant local conversion of dropped images (PNG / JPEG / WebP / BMP) with zero external runtime.

use std::path::{Path, PathBuf};

/// Supported instant local image conversion targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConvertFormat {
    Png,
    Jpeg,
    Webp,
    Bmp,
}

impl ConvertFormat {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
            Self::Bmp => "bmp",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Webp => "WebP",
            Self::Bmp => "BMP",
        }
    }

    pub fn from_ext(ext: &str) -> Option<Self> {
        match ext.to_ascii_lowercase().as_str() {
            "png" => Some(Self::Png),
            "jpg" | "jpeg" => Some(Self::Jpeg),
            "webp" => Some(Self::Webp),
            "bmp" => Some(Self::Bmp),
            _ => None,
        }
    }
}

pub fn is_convertible_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif"
            )
        })
        .unwrap_or(false)
}

/// Convert `src` image locally to `target_fmt`, writing `<stem>_converted.<ext>` beside it.
pub fn convert_image_local(src: &Path, target_fmt: ConvertFormat) -> Result<PathBuf, String> {
    let img = image::open(src).map_err(|e| format!("Failed opening {}: {e}", src.display()))?;
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("converted");
    let parent = src.parent().unwrap_or_else(|| Path::new("."));
    let out_path = parent.join(format!("{stem}_converted.{}", target_fmt.ext()));

    match target_fmt {
        ConvertFormat::Png => img.save_with_format(&out_path, image::ImageFormat::Png),
        ConvertFormat::Jpeg => img
            .to_rgb8()
            .save_with_format(&out_path, image::ImageFormat::Jpeg),
        ConvertFormat::Webp => img.save_with_format(&out_path, image::ImageFormat::WebP),
        ConvertFormat::Bmp => img.save_with_format(&out_path, image::ImageFormat::Bmp),
    }
    .map_err(|e| format!("Failed saving {}: {e}", out_path.display()))?;

    Ok(out_path)
}

/// Auto-detect installed companion executables (`rustyfiles.exe`, `argus.exe`, `filee.exe`)
/// in `%LOCALAPPDATA%`, `Program Files`, and `PATH`.
pub fn auto_detect_companion(exe_name: &str) -> Option<String> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let l = PathBuf::from(&local);
        let stem = exe_name.trim_end_matches(".exe");
        dirs.push(l.join(stem));
        dirs.push(l.join("Programs").join(stem));
    }
    if let Ok(pf) = std::env::var("ProgramFiles") {
        let stem = exe_name.trim_end_matches(".exe");
        dirs.push(PathBuf::from(pf).join(stem));
    }
    if let Ok(path_env) = std::env::var("PATH") {
        for d in std::env::split_paths(&path_env) {
            dirs.push(d);
        }
    }

    for dir in dirs {
        let candidate = dir.join(exe_name);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_image_conversion_roundtrips_png_to_jpeg_and_bmp() {
        let tmp = std::env::temp_dir().join("blj_win_convert_test.png");
        let img = image::RgbaImage::from_pixel(16, 16, image::Rgba([40, 180, 255, 255]));
        img.save(&tmp).expect("write test png");

        let jpg = convert_image_local(&tmp, ConvertFormat::Jpeg).expect("convert to jpg");
        assert!(jpg.is_file());
        let bmp = convert_image_local(&tmp, ConvertFormat::Bmp).expect("convert to bmp");
        assert!(bmp.is_file());

        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::remove_file(&jpg);
        let _ = std::fs::remove_file(&bmp);
    }
}
