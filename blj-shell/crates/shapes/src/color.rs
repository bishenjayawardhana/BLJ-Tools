//! Colours: the accent taken from the wallpaper and the palettes built from it.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

pub const fn rgb(hex: u32) -> Color {
    Color { r: ((hex >> 16) & 255) as f32 / 255.0, g: ((hex >> 8) & 255) as f32 / 255.0, b: (hex & 255) as f32 / 255.0, a: 1.0 }
}

impl Color {
    pub const WHITE: Color = rgb(0xffffff);
    pub const BLACK: Color = rgb(0);
    pub const fn alpha(self, a: f32) -> Color {
        Color { a, ..self }
    }
    pub fn mix(self, o: Color, t: f32) -> Color {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Color { r: m(self.r, o.r), g: m(self.g, o.g), b: m(self.b, o.b), a: m(self.a, o.a) }
    }
    pub fn luminance(self) -> f32 {
        let f = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        0.2126 * f(self.r) + 0.7152 * f(self.g) + 0.0722 * f(self.b)
    }
    pub fn contrast(self, o: Color) -> f32 {
        let (a, b) = (self.luminance(), o.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
    pub fn hsl(self) -> (f32, f32, f32) {
        let (mx, mn) = (self.r.max(self.g).max(self.b), self.r.min(self.g).min(self.b));
        let (l, d) = ((mx + mn) / 2.0, mx - mn);
        if d < 1e-5 {
            return (0.0, 0.0, l);
        }
        let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-5);
        let h = if mx == self.r {
            ((self.g - self.b) / d).rem_euclid(6.0)
        } else if mx == self.g {
            (self.b - self.r) / d + 2.0
        } else {
            (self.r - self.g) / d + 4.0
        };
        (h * 60.0, s.min(1.0), l)
    }
    pub fn from_hsl(h: f32, s: f32, l: f32) -> Color {
        let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
        let hp = h.rem_euclid(360.0) / 60.0;
        let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
        let (r, g, b) = match hp as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = l - c / 2.0;
        Color { r: r + m, g: g + m, b: b + m, a: 1.0 }
    }
    pub fn hex(self) -> String {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{:02x}{:02x}{:02x}", q(self.r), q(self.g), q(self.b))
    }
    pub fn parse(s: &str) -> Option<Color> {
        let h = s.trim().trim_start_matches('#');
        (h.len() == 6).then(|| u32::from_str_radix(h, 16).ok()).flatten().map(rgb)
    }
}

/// Default vivid 3-color waveform palette fallback when album art is missing or monochrome.
pub const DEFAULT_WAVE_PALETTE: [Color; 3] = [rgb(0x3B82F6), rgb(0xF97316), rgb(0xFACC15)];

fn hue_distance(a: f32, b: f32) -> f32 {
    let d = (a - b).abs().rem_euclid(360.0);
    d.min(360.0 - d)
}

fn extract_palette_iter<'a>(iter: impl Iterator<Item = [u8; 4]>) -> [Color; 3] {
    let mut w = [0f32; 36];
    let mut sum = [(0f32, 0f32, 0f32); 36];
    let mut vivid_pixels = 0usize;
    for [r, g, b, a] in iter {
        if a <= 128 {
            continue;
        }
        // Ignore dark (< 25) and near-white (> 235) pixels.
        if r.max(g).max(b) < 25 || r.min(g).min(b) > 235 {
            continue;
        }
        let c = Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 };
        let (h, s, l) = c.hsl();
        if s < 0.18 || !(0.06..=0.94).contains(&l) {
            continue;
        }
        // Weight by vividness: saturation * balanced luminance.
        let lum_score = 1.0 - (2.0 * l - 1.0).abs();
        let k = s * lum_score.powf(0.5);
        if k < 0.08 {
            continue;
        }
        vivid_pixels += 1;
        let i = ((h / 10.0) as usize) % 36;
        w[i] += k;
        sum[i].0 += c.r * k;
        sum[i].1 += c.g * k;
        sum[i].2 += c.b * k;
    }
    if vivid_pixels == 0 {
        return DEFAULT_WAVE_PALETTE;
    }

    #[derive(Clone, Copy)]
    struct Bucket {
        col: Color,
        h: f32,
        s: f32,
        l: f32,
        w: f32,
    }
    let mut buckets = [Bucket { col: Color::BLACK, h: 0.0, s: 0.0, l: 0.0, w: 0.0 }; 36];
    let mut bucket_len = 0usize;
    for i in 0..36 {
        if w[i] > 0.0 {
            let avg = Color { r: sum[i].0 / w[i], g: sum[i].1 / w[i], b: sum[i].2 / w[i], a: 1.0 };
            let (h, s, l) = avg.hsl();
            let col = readable(Color::from_hsl(h, s.clamp(0.60, 0.92), l.clamp(0.48, 0.68)));
            let (vh, vs, vl) = col.hsl();
            buckets[bucket_len] = Bucket { col, h: vh, s: vs, l: vl, w: w[i] };
            bucket_len += 1;
        }
    }
    let buckets = &buckets[..bucket_len];
    if buckets.is_empty() {
        return DEFAULT_WAVE_PALETTE;
    }

    let first = *buckets
        .iter()
        .max_by(|a, b| (a.w * a.s * a.l).total_cmp(&(b.w * b.s * b.l)))
        .unwrap();

    let pick_next = |chosen: &[Bucket]| -> Option<Bucket> {
        buckets
            .iter()
            .filter(|b| chosen.iter().all(|c| hue_distance(b.h, c.h) >= 22.0))
            .max_by(|a, b| {
                let min_d = |x: &Bucket| chosen.iter().map(|c| hue_distance(x.h, c.h)).fold(180.0f32, f32::min);
                let score = |x: &Bucket| (min_d(x) / 180.0) * x.s * x.l.max(0.25) * x.w.sqrt();
                score(a).total_cmp(&score(b))
            })
            .copied()
    };

    let mut chosen = [first; 3];
    let mut count = 1usize;
    if let Some(second) = pick_next(&chosen[..count]) {
        chosen[count] = second;
        count += 1;
    }
    if count == 2 {
        if let Some(third) = pick_next(&chosen[..count]) {
            chosen[count] = third;
            count += 1;
        }
    }

    // If the artwork is monochromatic or dual-tone, synthesize harmonious vivid partners.
    match count {
        1 => {
            let (h, s, l) = (chosen[0].h, chosen[0].s.max(0.72), chosen[0].l.clamp(0.52, 0.66));
            [
                chosen[0].col,
                readable(Color::from_hsl((h + 45.0) % 360.0, s, l)),
                readable(Color::from_hsl((h + 315.0) % 360.0, s, l)),
            ]
        }
        2 => {
            let h_mid = (chosen[0].h + chosen[1].h) * 0.5 + 180.0;
            let s = ((chosen[0].s + chosen[1].s) * 0.5).max(0.72);
            let l = ((chosen[0].l + chosen[1].l) * 0.5).clamp(0.52, 0.66);
            [chosen[0].col, chosen[1].col, readable(Color::from_hsl(h_mid % 360.0, s, l))]
        }
        _ => [chosen[0].col, chosen[1].col, chosen[2].col],
    }
}

/// Extract 3 distinct vivid colors from RGBA pixel bytes (`[r, g, b, a]` per pixel) with zero heap allocations.
/// Ignores dark (`max < 25`), near-white (`min > 235`), and low-saturation grays,
/// maximizing hue distance * saturation * luminance with fallback `DEFAULT_WAVE_PALETTE`.
pub fn album_palette(rgba: &[u8]) -> [Color; 3] {
    let px_count = rgba.len() / 4;
    if px_count == 0 {
        return DEFAULT_WAVE_PALETTE;
    }
    let step = (px_count / 3000).max(1);
    extract_palette_iter(rgba.as_chunks::<4>().0.iter().step_by(step).copied())
}

/// Extract 3 distinct vivid colors directly from premultiplied BGRA pixel bytes (`[b, g, r, a]`)
/// with zero heap allocations and stride subsampling.
pub fn album_palette_bgra(bgra: &[u8]) -> [Color; 3] {
    let px_count = bgra.len() / 4;
    if px_count == 0 {
        return DEFAULT_WAVE_PALETTE;
    }
    let step = (px_count / 3000).max(1);
    extract_palette_iter(bgra.as_chunks::<4>().0.iter().step_by(step).map(|&[b, g, r, a]| {
        if a > 0 && a < 255 {
            let k = 255.0 / a as f32;
            [((r as f32 * k).min(255.0)) as u8, ((g as f32 * k).min(255.0)) as u8, ((b as f32 * k).min(255.0)) as u8, a]
        } else {
            [r, g, b, a]
        }
    }))
}

/// The hue covering the most of an image, weighted towards colours that read as colours.
/// `None` for a grey image.
pub fn accent(rgba: &[u8]) -> Option<Color> {
    let mut w = [0f32; 36];
    let mut sum = [(0f32, 0f32, 0f32); 36];
    let mut n = 0f32;
    for p in rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 128) {
        let c = Color { r: p[0] as f32 / 255.0, g: p[1] as f32 / 255.0, b: p[2] as f32 / 255.0, a: 1.0 };
        let (h, s, l) = c.hsl();
        n += 1.0;
        let k = s * (1.0 - (2.0 * l - 1.0).abs()).powf(0.7);
        if k < 0.06 {
            continue;
        }
        let i = (h / 10.0) as usize % 36;
        w[i] += k;
        sum[i].0 += c.r * k;
        sum[i].1 += c.g * k;
        sum[i].2 += c.b * k;
    }
    let smooth = |i: usize| w[i] + 0.6 * (w[(i + 1) % 36] + w[(i + 35) % 36]);
    let i = (0..36).max_by(|&a, &b| smooth(a).total_cmp(&smooth(b)))?;
    if w[i] < n * 0.004 || w[i] == 0.0 {
        return None;
    }
    let c = Color { r: sum[i].0 / w[i], g: sum[i].1 / w[i], b: sum[i].2 / w[i], a: 1.0 };
    Some(vivid(c))
}

/// Same hue, in the range where it works as an accent on dark and light glass.
pub fn vivid(c: Color) -> Color {
    let (h, s, l) = c.hsl();
    readable(Color::from_hsl(h, s.clamp(0.55, 0.85), l.clamp(0.58, 0.68)))
}
/// Same colour, only lighter where it would be lost on dark glass. A grey one stays grey.
pub fn readable(mut out: Color) -> Color {
    // Blues and violets look darker than their lightness says.
    for _ in 0..8 {
        if out.contrast(rgb(0x131318)) >= 5.0 {
            break;
        }
        out = out.mix(Color::WHITE, 0.08);
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub text: Color,
    pub dim: Color,
    pub faint: Color,
    pub card: Color,
    /// Buttons and the empty part of sliders, rings and switches.
    pub track: Color,
    /// What fields and pickers sit in, and what lies on top there: the chosen item.
    pub well: Color,
    pub raised: Color,
    /// Under the pointer.
    pub glow: Color,
    pub line: Color,
    pub accent: Color,
    pub on_accent: Color,
    /// Glass tint, top and bottom.
    pub tint: (Color, Color),
    /// The opaque fallback when Windows' transparency effects are off.
    pub solid: Color,
    pub rim: Color,
    pub good: Color,
    pub warn: Color,
    pub bad: Color,
}

impl Palette {
    pub fn new(dark: bool, accent: Color, strength: f32) -> Self {
        let (h, _, _) = accent.hsl();
        let strength = strength.clamp(0.3, 0.95);
        let on_accent = if accent.contrast(rgb(0x101014)) >= accent.contrast(Color::WHITE) { rgb(0x101014) } else { Color::WHITE };
        if dark {
            let base = Color::from_hsl(h, 0.16, 0.075);
            let deep = Color::from_hsl(h, 0.20, 0.055);
            Self {
                dark,
                text: rgb(0xf6f6f8),
                dim: Color::WHITE.alpha(0.66),
                faint: Color::WHITE.alpha(0.42),
                card: Color::WHITE.alpha(0.065),
                track: Color::WHITE.alpha(0.12),
                well: Color::WHITE.alpha(0.065),
                raised: Color::WHITE.alpha(0.17),
                glow: Color::WHITE.alpha(0.065),
                line: Color::WHITE.alpha(0.09),
                accent,
                on_accent,
                tint: (base.alpha(strength), deep.alpha((strength + 0.08).min(0.97))),
                solid: Color::from_hsl(h, 0.10, 0.09),
                rim: Color::WHITE.alpha(0.16),
                good: rgb(0x4ade80),
                warn: rgb(0xfbbf24),
                bad: rgb(0xf87171),
            }
        } else {
            // White glass needs more body than black, or a dark wallpaper makes it look dirty.
            let strength = 1.0 - (1.0 - strength) * 0.62;
            let base = Color::from_hsl(h, 0.30, 0.97);
            let mut accent = accent;
            while accent.contrast(Color::WHITE) < 4.5 {
                accent = accent.mix(Color::BLACK, 0.06);
            }
            Self {
                dark,
                text: rgb(0x16161a),
                dim: Color::BLACK.alpha(0.62),
                faint: Color::BLACK.alpha(0.44),
                card: Color::WHITE.alpha(0.46),
                track: Color::BLACK.alpha(0.08),
                well: Color::BLACK.alpha(0.055),
                raised: Color::WHITE.alpha(0.88),
                glow: Color::BLACK.alpha(0.045),
                line: Color::BLACK.alpha(0.08),
                accent,
                on_accent: Color::WHITE,
                tint: (base.alpha(strength), base.mix(Color::from_hsl(h, 0.35, 0.9), 0.6).alpha((strength + 0.06).min(0.97))),
                solid: Color::from_hsl(h, 0.16, 0.95),
                rim: Color::WHITE.alpha(0.7),
                good: rgb(0x16a34a),
                warn: rgb(0xb45309),
                bad: rgb(0xdc2626),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hsl_round_trip() {
        for c in [0x336699, 0xffcc00, 0x10ff80, 0x7f7f7f, 0xd76689] {
            let (h, s, l) = rgb(c).hsl();
            assert_eq!(Color::from_hsl(h, s, l).hex(), rgb(c).hex());
        }
    }
    #[test]
    fn a_dull_colour_becomes_readable_and_keeps_its_hue() {
        let c = readable(rgb(0x7b797d));
        assert!(c.contrast(rgb(0x131318)) >= 5.0);
        assert!(c.hsl().1 < 0.1, "grey stays grey");
        assert_eq!(readable(Color::WHITE), Color::WHITE);
    }
    #[test]
    fn accent_follows_the_image() {
        let img = |hex: u32, n: usize| [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8, 255].repeat(n);
        let mut px = img(0x808080, 600);
        px.extend(img(0xd05070, 300));
        px.extend(img(0x3060c0, 100));
        let (h, ..) = accent(&px).unwrap().hsl();
        assert!(!(20.0..=330.0).contains(&h), "{h}");
        assert_eq!(accent(&img(0x404040, 100)), None);
        assert_eq!(accent(&[]), None);
    }
    #[test]
    fn text_is_readable_on_every_accent() {
        for h in (0..360).step_by(15) {
            for dark in [true, false] {
                let p = Palette::new(dark, vivid(Color::from_hsl(h as f32, 0.9, 0.4)), 0.7);
                assert!(p.text.contrast(p.solid) > 7.0);
                assert!(p.on_accent.contrast(p.accent) > 3.0, "hue {h} dark {dark}: {}", p.on_accent.contrast(p.accent));
            }
        }
    }
    #[test]
    fn album_palette_extracts_three_vivid_colors_and_keeps_rgb_order() {
        // Pure monochrome / dark / near-white / empty falls back to DEFAULT_WAVE_PALETTE.
        assert_eq!(album_palette(&[]), DEFAULT_WAVE_PALETTE);
        assert_eq!(album_palette(&[10, 10, 10, 255].repeat(64)), DEFAULT_WAVE_PALETTE);
        assert_eq!(album_palette(&[245, 245, 245, 255].repeat(64)), DEFAULT_WAVE_PALETTE);
        assert_eq!(album_palette(&[128, 128, 128, 255].repeat(64)), DEFAULT_WAVE_PALETTE);

        // Red (#EF4444), Blue (#3B82F6), Green (#22C55E) in RGBA.
        let mut rgba = Vec::new();
        rgba.extend([0xEF, 0x44, 0x44, 255].repeat(120));
        rgba.extend([0x3B, 0x82, 0xF6, 255].repeat(100));
        rgba.extend([0x22, 0xC5, 0x5E, 255].repeat(80));
        let pal = album_palette(&rgba);
        // Dominant color must stay Red (r > b), NOT swapped to Blue!
        assert!(pal[0].r > pal[0].b, "expected red first, got {:?}", pal[0]);
        assert!(pal.iter().any(|c| c.b > c.r && c.b > c.g), "expected blue in {:?}", pal);
        assert!(pal.iter().any(|c| c.g > c.r && c.g > c.b), "expected green in {:?}", pal);

        // Same image encoded as premultiplied BGRA must match RGBA order (no R/B swap!).
        let mut bgra = Vec::new();
        bgra.extend([0x44, 0x44, 0xEF, 255].repeat(120));
        bgra.extend([0xF6, 0x82, 0x3B, 255].repeat(100));
        bgra.extend([0x5E, 0xC5, 0x22, 255].repeat(80));
        assert_eq!(album_palette_bgra(&bgra), pal);
    }
}
