//! Real Windows App Icon Extraction (`SHGetFileInfoW` + `GetIconInfo` + `GetDIBits`)
//! with zero GDI handle leaks, legacy alpha-mask recovery, and crisp procedural RGBA8 fallbacks.

use std::mem::size_of;
use std::path::{Path, PathBuf};

use windows::core::HSTRING;
use windows::Win32::Foundation::{HWND, SIZE};
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON,
    SHGFI_LARGEICON, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};

pub const ICON_SIZE: usize = 64;

/// Resolve bare executable names (`explorer.exe`, `wt.exe`, `taskmgr.exe`, etc.) to a full path
/// before calling `SHGetFileInfoW`.
pub fn resolve_executable_path(target: &str) -> Option<PathBuf> {
    let trimmed = target.trim().trim_matches('"');
    if trimmed.is_empty()
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("cmd:")
        || trimmed.starts_with("calc:")
    {
        return None;
    }

    let direct = PathBuf::from(trimmed);
    if direct.is_file() {
        return Some(direct);
    }

    // Search Windows system directories, WindowsApps, and PATH
    let mut search_dirs: Vec<PathBuf> = Vec::new();
    if let Ok(sysroot) = std::env::var("SystemRoot") {
        let root = PathBuf::from(&sysroot);
        search_dirs.push(root.join("System32"));
        search_dirs.push(root);
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        search_dirs.push(PathBuf::from(local).join("Microsoft\\WindowsApps"));
    }
    if let Ok(path_env) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_env) {
            search_dirs.push(dir);
        }
    }

    for dir in search_dirs {
        let candidate = dir.join(trimmed);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Extract a real Windows app icon as `64×64` RGBA8 bytes:
/// 1. First tries `IShellItemImageFactory::GetImage(64×64, SIIGBF_ICONONLY)` for crisp
///    high-res Windows icons without ugly shortcut arrows.
/// 2. Falls back to `SHGetFileInfoW` (`GetIconInfo` + `GetDIBits`).
/// 3. Falls back to a vibrant procedural squircle badge for URLs / commands / missing paths.
pub fn extract_icon_rgba64(action: &str) -> Vec<u8> {
    if let Some(full_path) = resolve_executable_path(action) {
        if let Some(rgba) = extract_shell_factory_icon_rgba64(&full_path) {
            return rgba;
        }
        if let Some(rgba) = extract_win32_icon_rgba64(&full_path) {
            return rgba;
        }
    }
    generate_procedural_icon_rgba64(action)
}

/// High-res 64×64 icon extraction via `IShellItemImageFactory` (no shortcut arrow).
fn extract_shell_factory_icon_rgba64(path: &Path) -> Option<Vec<u8>> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let hpath = HSTRING::from(path.as_os_str());
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(&hpath, None).ok()?;
        let hbmp: HBITMAP = factory
            .GetImage(
                SIZE {
                    cx: ICON_SIZE as i32,
                    cy: ICON_SIZE as i32,
                },
                SIIGBF_ICONONLY,
            )
            .ok()?;

        let mut bmp = BITMAP::default();
        if GetObjectW(hbmp, size_of::<BITMAP>() as i32, Some(&mut bmp as *mut _ as *mut _)) == 0 {
            let _ = DeleteObject(hbmp);
            return None;
        }
        let w = bmp.bmWidth.max(1) as usize;
        let h = bmp.bmHeight.unsigned_abs().max(1) as usize;
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let hdc = GetDC(HWND(std::ptr::null_mut()));
        let mut bgra = vec![0u8; w * h * 4];
        let ok = GetDIBits(
            hdc,
            hbmp,
            0,
            h as u32,
            Some(bgra.as_mut_ptr() as *mut _),
            &mut bi,
            DIB_RGB_COLORS,
        ) != 0;
        ReleaseDC(HWND(std::ptr::null_mut()), hdc);
        let _ = DeleteObject(hbmp);

        if !ok {
            return None;
        }
        let any_alpha = bgra.as_chunks::<4>().0.iter().any(|px| px[3] > 0);
        if !any_alpha {
            return None;
        }
        for px in bgra.as_chunks_mut::<4>().0 {
            px.swap(0, 2); // BGRA -> RGBA
        }
        if w == ICON_SIZE && h == ICON_SIZE {
            Some(bgra)
        } else {
            Some(resize_bilinear_rgba(&bgra, w, h, ICON_SIZE, ICON_SIZE))
        }
    }
}

fn extract_win32_icon_rgba64(path: &Path) -> Option<Vec<u8>> {
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let mut sfi = SHFILEINFOW::default();
        let res = SHGetFileInfoW(
            windows::core::PCWSTR(wide.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut sfi),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if res == 0 || sfi.hIcon.0.is_null() {
            return None;
        }

        let mut icon_info = ICONINFO::default();
        let got_info = GetIconInfo(sfi.hIcon, &mut icon_info).is_ok();
        // Immediately destroy HICON once we have its bitmaps
        let _ = DestroyIcon(sfi.hIcon);

        if !got_info {
            return None;
        }

        let extracted = (|| -> Option<Vec<u8>> {
            if icon_info.hbmColor.0.is_null() {
                return None;
            }
            let mut bmp = BITMAP::default();
            let got_obj = GetObjectW(
                icon_info.hbmColor,
                size_of::<BITMAP>() as i32,
                Some(&mut bmp as *mut BITMAP as *mut _),
            );
            if got_obj == 0 || bmp.bmWidth <= 0 || bmp.bmHeight <= 0 {
                return None;
            }

            let w = bmp.bmWidth as usize;
            let h = bmp.bmHeight as usize;
            let screen_dc = GetDC(HWND(std::ptr::null_mut()));
            if screen_dc.is_invalid() {
                return None;
            }

            let mut bi = BITMAPINFO::default();
            bi.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };

            let mut pixels = vec![0u8; w * h * 4];
            let lines = GetDIBits(
                screen_dc,
                icon_info.hbmColor,
                0,
                h as u32,
                Some(pixels.as_mut_ptr() as *mut _),
                &mut bi,
                DIB_RGB_COLORS,
            );

            if lines == 0 {
                ReleaseDC(HWND(std::ptr::null_mut()), screen_dc);
                return None;
            }

            // Convert BGRA -> RGBA and check whether alpha channel is populated
            let mut any_alpha = false;
            for px in pixels.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
                if px[3] > 0 {
                    any_alpha = true;
                }
            }

            // Handle legacy icons with all-zero alpha by reading hbmMask
            if !any_alpha {
                if !icon_info.hbmMask.0.is_null() {
                    let mut mask_pixels = vec![0u8; w * h * 4];
                    let mask_lines = GetDIBits(
                        screen_dc,
                        icon_info.hbmMask,
                        0,
                        h as u32,
                        Some(mask_pixels.as_mut_ptr() as *mut _),
                        &mut bi,
                        DIB_RGB_COLORS,
                    );
                    if mask_lines > 0 {
                        for (px, mp) in pixels
                            .as_chunks_mut::<4>().0.iter_mut()
                            .zip(mask_pixels.chunks_exact(4))
                        {
                            // In Win32 icon masks, 0 = opaque pixel, 255 = transparent
                            px[3] = if mp[0] < 128 { 255 } else { 0 };
                        }
                    } else {
                        for px in pixels.as_chunks_mut::<4>().0 {
                            px[3] = 255;
                        }
                    }
                } else {
                    for px in pixels.as_chunks_mut::<4>().0 {
                        px[3] = 255;
                    }
                }
            }

            ReleaseDC(HWND(std::ptr::null_mut()), screen_dc);

            // Verify icon isn't completely transparent
            let visible_count = pixels.as_chunks::<4>().0.iter().filter(|p| p[3] > 16).count();
            if visible_count < 8 {
                return None;
            }

            Some(resize_bilinear_rgba(&pixels, w, h, ICON_SIZE, ICON_SIZE))
        })();

        // Always clean up both GDI bitmaps — zero handle leaks
        if !icon_info.hbmColor.0.is_null() {
            let _ = DeleteObject(icon_info.hbmColor);
        }
        if !icon_info.hbmMask.0.is_null() {
            let _ = DeleteObject(icon_info.hbmMask);
        }

        extracted
    }
}

fn resize_bilinear_rgba(src: &[u8], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<u8> {
    if sw == dw && sh == dh {
        return src.to_vec();
    }
    let mut dst = vec![0u8; dw * dh * 4];
    for y in 0..dh {
        let fy = (y as f32 + 0.5) * (sh as f32 / dh as f32) - 0.5;
        let y0 = (fy.floor() as isize).clamp(0, sh as isize - 1) as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let ty = (fy - y0 as f32).clamp(0.0, 1.0);

        for x in 0..dw {
            let fx = (x as f32 + 0.5) * (sw as f32 / dw as f32) - 0.5;
            let x0 = (fx.floor() as isize).clamp(0, sw as isize - 1) as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let tx = (fx - x0 as f32).clamp(0.0, 1.0);

            let i00 = (y0 * sw + x0) * 4;
            let i10 = (y0 * sw + x1) * 4;
            let i01 = (y1 * sw + x0) * 4;
            let i11 = (y1 * sw + x1) * 4;
            let out = (y * dw + x) * 4;

            for c in 0..4 {
                let top = src[i00 + c] as f32 * (1.0 - tx) + src[i10 + c] as f32 * tx;
                let bot = src[i01 + c] as f32 * (1.0 - tx) + src[i11 + c] as f32 * tx;
                dst[out + c] = (top * (1.0 - ty) + bot * ty).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    dst
}

#[derive(Clone, Copy)]
enum FallbackKind {
    Browser,
    Calculator,
    Controls,
    Files,
    Terminal,
    TaskMgr,
    App,
}

fn classify_action(action: &str) -> FallbackKind {
    let lower = action.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        FallbackKind::Browser
    } else if lower.starts_with("calc:") {
        FallbackKind::Calculator
    } else if lower.starts_with("cmd:") {
        FallbackKind::Controls
    } else if lower.contains("explorer") || lower.contains("rustyfiles") {
        FallbackKind::Files
    } else if lower.contains("wt.exe") || lower.contains("terminal") || lower.contains("cmd.exe") {
        FallbackKind::Terminal
    } else if lower.contains("taskmgr") || lower.contains("argus") {
        FallbackKind::TaskMgr
    } else {
        FallbackKind::App
    }
}

/// Generate a crisp, vibrant Apple-style `64×64` RGBA8 gradient squircle icon with a geometric glyph.
pub fn generate_procedural_icon_rgba64(action: &str) -> Vec<u8> {
    let kind = classify_action(action);
    let (top_col, bot_col) = match kind {
        FallbackKind::Browser => ([38.0_f32, 168.0, 255.0], [22.0_f32, 86.0, 224.0]),
        FallbackKind::Calculator => ([255.0, 176.0, 42.0], [234.0, 96.0, 18.0]),
        FallbackKind::Controls => ([146.0, 102.0, 255.0], [82.0, 56.0, 214.0]),
        FallbackKind::Files => ([46.0, 206.0, 168.0], [18.0, 132.0, 146.0]),
        FallbackKind::Terminal => ([46.0, 56.0, 74.0], [20.0, 25.0, 36.0]),
        FallbackKind::TaskMgr => ([246.0, 78.0, 128.0], [176.0, 34.0, 98.0]),
        FallbackKind::App => ([68.0, 142.0, 248.0], [44.0, 78.0, 198.0]),
    };

    let mut buf = vec![0u8; ICON_SIZE * ICON_SIZE * 4];
    for y in 0..ICON_SIZE {
        let v = (y as f32 + 0.5) / ICON_SIZE as f32;
        for x in 0..ICON_SIZE {
            let u = (x as f32 + 0.5) / ICON_SIZE as f32;
            let grad_t = (v * 0.82 + u * 0.18).clamp(0.0, 1.0);
            let mut r = top_col[0] + (bot_col[0] - top_col[0]) * grad_t;
            let mut g = top_col[1] + (bot_col[1] - top_col[1]) * grad_t;
            let mut b = top_col[2] + (bot_col[2] - top_col[2]) * grad_t;

            // Subtle radial top-left sheen
            let dx = u - 0.35;
            let dy = v - 0.22;
            let sheen = (1.0 - (dx * dx + dy * dy).sqrt() * 1.5).clamp(0.0, 1.0).powf(2.2) * 34.0;
            r = (r + sheen).min(255.0);
            g = (g + sheen).min(255.0);
            b = (b + sheen).min(255.0);

            // Crisp geometric white glyph (normalized coordinates in [-1, 1])
            let gx = u * 2.0 - 1.0;
            let gy = v * 2.0 - 1.0;
            let glyph_alpha = sample_glyph(kind, gx, gy);

            let out_r = r * (1.0 - glyph_alpha) + 252.0 * glyph_alpha;
            let out_g = g * (1.0 - glyph_alpha) + 254.0 * glyph_alpha;
            let out_b = b * (1.0 - glyph_alpha) + 255.0 * glyph_alpha;

            let idx = (y * ICON_SIZE + x) * 4;
            buf[idx] = out_r.round().clamp(0.0, 255.0) as u8;
            buf[idx + 1] = out_g.round().clamp(0.0, 255.0) as u8;
            buf[idx + 2] = out_b.round().clamp(0.0, 255.0) as u8;
            buf[idx + 3] = 255;
        }
    }
    buf
}

fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay).max(1e-6)).clamp(0.0, 1.0);
    let dx = pax - bax * h;
    let dy = pay - bay * h;
    (dx * dx + dy * dy).sqrt()
}

fn aa_stroke(dist: f32, half_w: f32) -> f32 {
    let edge = dist - half_w;
    (1.0 - ((edge + 0.045) / 0.09).clamp(0.0, 1.0)).clamp(0.0, 1.0)
}

fn sample_glyph(kind: FallbackKind, x: f32, y: f32) -> f32 {
    match kind {
        FallbackKind::Browser => {
            // Crisp globe ring + meridian + equator
            let r = (x * x + y * y).sqrt();
            let outer = aa_stroke((r - 0.52).abs(), 0.055);
            let eq = if r <= 0.52 { aa_stroke(y.abs(), 0.04) } else { 0.0 };
            let mer = if r <= 0.52 {
                let ell = ((x / 0.28).powi(2) + (y / 0.52).powi(2)).sqrt();
                aa_stroke((ell - 1.0).abs() * 0.28, 0.04)
            } else {
                0.0
            };
            outer.max(eq).max(mer)
        }
        FallbackKind::Calculator => {
            // Crisp '=' and '+' geometric bars
            let top_bar = sd_segment(x, y, -0.38, -0.20, 0.38, -0.20);
            let bot_bar = sd_segment(x, y, -0.38, 0.20, 0.38, 0.20);
            aa_stroke(top_bar.min(bot_bar), 0.075)
        }
        FallbackKind::Controls => {
            // Three horizontal slider lines with knobs
            let l1 = sd_segment(x, y, -0.45, -0.32, 0.45, -0.32);
            let l2 = sd_segment(x, y, -0.45, 0.0, 0.45, 0.0);
            let l3 = sd_segment(x, y, -0.45, 0.32, 0.45, 0.32);
            let k1 = ((x + 0.14).powi(2) + (y + 0.32).powi(2)).sqrt() - 0.11;
            let k2 = ((x - 0.18).powi(2) + y.powi(2)).sqrt() - 0.11;
            let k3 = ((x + 0.04).powi(2) + (y - 0.32).powi(2)).sqrt() - 0.11;
            let lines = aa_stroke(l1.min(l2).min(l3), 0.045);
            let knobs = aa_stroke(k1.min(k2).min(k3), 0.02);
            lines.max(knobs)
        }
        FallbackKind::Files => {
            // Clean folder silhouette outline
            let body = (x.abs() - 0.48).max((y - 0.08).abs() - 0.34);
            let tab = ((x + 0.22).abs() - 0.22).max((y + 0.26).abs() - 0.12);
            aa_stroke(body.min(tab), 0.02)
        }
        FallbackKind::Terminal => {
            // Crisp `>_` prompt
            let c1 = sd_segment(x, y, -0.42, -0.24, -0.10, 0.0);
            let c2 = sd_segment(x, y, -0.10, 0.0, -0.42, 0.24);
            let under = sd_segment(x, y, 0.04, 0.24, 0.44, 0.24);
            aa_stroke(c1.min(c2).min(under), 0.065)
        }
        FallbackKind::TaskMgr => {
            // Crisp heartbeat pulse waveform
            let s1 = sd_segment(x, y, -0.52, 0.05, -0.22, 0.05);
            let s2 = sd_segment(x, y, -0.22, 0.05, -0.06, -0.38);
            let s3 = sd_segment(x, y, -0.06, -0.38, 0.12, 0.34);
            let s4 = sd_segment(x, y, 0.12, 0.34, 0.26, 0.05);
            let s5 = sd_segment(x, y, 0.26, 0.05, 0.52, 0.05);
            aa_stroke(s1.min(s2).min(s3).min(s4).min(s5), 0.058)
        }
        FallbackKind::App => {
            // Crisp rounded diamond / app emblem
            let d = (x.abs() + y.abs()) - 0.46;
            aa_stroke(d.abs(), 0.065)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn procedural_fallback_produces_valid_64x64_rgba() {
        for action in [
            "https://google.com",
            "cmd:toggle_controls",
            "calc:112",
            "explorer.exe",
            "wt.exe",
            "taskmgr.exe",
            "unknown_app",
        ] {
            let rgba = generate_procedural_icon_rgba64(action);
            assert_eq!(rgba.len(), ICON_SIZE * ICON_SIZE * 4);
            let opaque = rgba.as_chunks::<4>().0.iter().filter(|p| p[3] == 255).count();
            assert_eq!(opaque, ICON_SIZE * ICON_SIZE);
        }
    }

    #[test]
    fn extract_icon_always_returns_64x64_even_for_urls_and_commands() {
        let url_icon = extract_icon_rgba64("https://google.com");
        assert_eq!(url_icon.len(), ICON_SIZE * ICON_SIZE * 4);
        let cmd_icon = extract_icon_rgba64("cmd:toggle_controls");
        assert_eq!(cmd_icon.len(), ICON_SIZE * ICON_SIZE * 4);
    }
}
