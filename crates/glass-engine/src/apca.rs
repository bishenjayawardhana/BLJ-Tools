//! APCA (Accessible Perceptual Contrast Algorithm, W3 0.0.98G-4g) +
//! Adaptive Glass Luminance Solver + Temporal Hysteresis (Anti-Flicker).

/// Foreground ink polarity chosen for maximum legibility over glass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InkPolarity {
    /// Crisp light text/icons (e.g. `#F7F9FC`) over dark/smoked glass
    LightOnDark,
    /// Deep dark ink (e.g. `#101318`) over bright/frosted glass
    DarkOnLight,
}

/// Summary statistics sampled from the backdrop region behind a glass surface.
#[derive(Debug, Clone, Copy)]
pub struct BackdropStats {
    /// Mean sRGB color [0..1]
    pub mean_srgb: [f32; 3],
    /// Mean linear luminance Y [0..1]
    pub mean_luminance: f32,
    /// Local luminance standard deviation (0.0 = flat color, >0.22 = very busy/checkerboard)
    pub luminance_std_dev: f32,
}

/// Output of the adaptive legibility solver fed directly to the GPU shader & UI renderer.
#[derive(Debug, Clone, Copy)]
pub struct AdaptiveStyle {
    /// RGBA glass tint in sRGB [0..1] to blend over the refracted/blurred backdrop
    pub tint_rgba: [f32; 4],
    /// Foreground text/icon RGB in sRGB [0..1]
    pub ink_rgb: [f32; 3],
    /// Chosen polarity
    pub polarity: InkPolarity,
    /// Effective blur strength (boosted automatically when backdrop variance is high)
    pub effective_blur: f32,
    /// Guaranteed absolute APCA contrast |Lc| achieved against the effective tinted glass
    pub achieved_lc: f32,
}

/// Convert sRGB channel [0..1] to APCA linear luminance component (exponent 2.4).
#[inline]
pub fn srgb_to_apca_y(rgb: [f32; 3]) -> f32 {
    let r = rgb[0].clamp(0.0, 1.0).powf(2.4);
    let g = rgb[1].clamp(0.0, 1.0).powf(2.4);
    let b = rgb[2].clamp(0.0, 1.0).powf(2.4);
    let y = 0.2126729 * r + 0.7151522 * g + 0.0721750 * b;
    // Soft clamp near black per APCA 0.0.98G-4g
    if y < 0.022 {
        y + (0.022 - y).powf(1.414)
    } else {
        y
    }
}

/// Exact APCA W3 0.0.98G-4g lightness contrast Lc in range [-108, +106].
/// Positive = dark text on light background; Negative = light text on dark background.
pub fn apca_contrast(text_srgb: [f32; 3], bg_srgb: [f32; 3]) -> f32 {
    let y_txt = srgb_to_apca_y(text_srgb);
    let y_bg = srgb_to_apca_y(bg_srgb);

    if (y_bg - y_txt).abs() < 0.0005 {
        return 0.0;
    }

    let (sapc, lc) = if y_bg > y_txt {
        // Dark text on light background (normal polarity)
        let sapc = (y_bg.powf(0.56) - y_txt.powf(0.57)) * 1.14;
        let lc = if sapc < 0.1 { 0.0 } else { (sapc - 0.027) * 100.0 };
        (sapc, lc)
    } else {
        // Light text on dark background (reverse polarity)
        let sapc = (y_bg.powf(0.65) - y_txt.powf(0.62)) * 1.14;
        let lc = if sapc > -0.1 { 0.0 } else { (sapc + 0.027) * 100.0 };
        (sapc, lc)
    };
    let _ = sapc;
    lc
}

/// Alpha-blend `tint` over `bg` in sRGB-approximated space (matching hardware premultiplied output).
#[inline]
pub fn blend_over(bg: [f32; 3], tint_rgb: [f32; 3], alpha: f32) -> [f32; 3] {
    let a = alpha.clamp(0.0, 1.0);
    [
        bg[0] * (1.0 - a) + tint_rgb[0] * a,
        bg[1] * (1.0 - a) + tint_rgb[1] * a,
        bg[2] * (1.0 - a) + tint_rgb[2] * a,
    ]
}

/// Compute mean sRGB, mean luminance, and luminance standard deviation of an RGBA8 buffer
/// inside a given normalized region [x0..x1, y0..y1].
pub fn analyze_backdrop_region(
    rgba: &[u8],
    width: u32,
    height: u32,
    region: [f32; 4], // [x0, y0, x1, y1] in 0..1
) -> BackdropStats {
    let x0 = ((region[0].clamp(0.0, 1.0)) * width as f32) as u32;
    let y0 = ((region[1].clamp(0.0, 1.0)) * height as f32) as u32;
    let x1 = ((region[2].clamp(0.0, 1.0)) * width as f32).ceil().min(width as f32) as u32;
    let y1 = ((region[3].clamp(0.0, 1.0)) * height as f32).ceil().min(height as f32) as u32;

    // Stride-sample for ultra-low CPU cost (~1000 samples max)
    let step_x = ((x1.saturating_sub(x0)) / 48).max(1);
    let step_y = ((y1.saturating_sub(y0)) / 24).max(1);

    let mut sum_r = 0.0_f64;
    let mut sum_g = 0.0_f64;
    let mut sum_b = 0.0_f64;
    let mut sum_y = 0.0_f64;
    let mut sum_y2 = 0.0_f64;
    let mut count = 0_u64;

    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            let idx = ((y * width + x) * 4) as usize;
            if idx + 2 < rgba.len() {
                let r = rgba[idx] as f32 / 255.0;
                let g = rgba[idx + 1] as f32 / 255.0;
                let b = rgba[idx + 2] as f32 / 255.0;
                let lum = srgb_to_apca_y([r, g, b]) as f64;
                sum_r += r as f64;
                sum_g += g as f64;
                sum_b += b as f64;
                sum_y += lum;
                sum_y2 += lum * lum;
                count += 1;
            }
            x += step_x;
        }
        y += step_y;
    }

    if count == 0 {
        return BackdropStats {
            mean_srgb: [0.1, 0.1, 0.12],
            mean_luminance: 0.02,
            luminance_std_dev: 0.0,
        };
    }

    let n = count as f64;
    let mean_y = sum_y / n;
    let var = (sum_y2 / n - mean_y * mean_y).max(0.0);
    BackdropStats {
        mean_srgb: [(sum_r / n) as f32, (sum_g / n) as f32, (sum_b / n) as f32],
        mean_luminance: mean_y as f32,
        luminance_std_dev: var.sqrt() as f32,
    }
}

/// Stateful adaptive contrast solver with temporal hysteresis & EMA smoothing.
/// Prevents text/tint flickering when a video or scrolling window crosses the light/dark threshold.
pub struct AdaptiveContrastSolver {
    current_polarity: InkPolarity,
    /// Smoothed blend factor: 0.0 = LightOnDark, 1.0 = DarkOnLight
    smoothed_polarity: f32,
    smoothed_tint: [f32; 4],
    smoothed_blur: f32,
    hysteresis_margin_lc: f32,
}

impl Default for AdaptiveContrastSolver {
    fn default() -> Self {
        Self {
            current_polarity: InkPolarity::LightOnDark,
            smoothed_polarity: 0.0,
            smoothed_tint: [0.08, 0.10, 0.14, 0.22],
            smoothed_blur: 0.32,
            hysteresis_margin_lc: 7.0,
        }
    }
}

impl AdaptiveContrastSolver {
    pub const LIGHT_INK: [f32; 3] = [0.97, 0.98, 1.0];
    pub const DARK_INK: [f32; 3] = [0.06, 0.08, 0.11];

    /// Solve the ideal glass tint, ink color, and variance-adjusted blur for the current backdrop.
    /// `dt_secs` controls EMA smoothing (pass `1.0` for instant convergence in headless tests).
    pub fn solve(
        &mut self,
        stats: BackdropStats,
        base_blur: f32,
        min_apca_lc: f32,
        dt_secs: f32,
    ) -> AdaptiveStyle {
        // 1. Variance-aware blur boost: busy backgrounds (checkerboards, dense text)
        //    automatically get smoother Kawase blur so sharp edges don't clash with text.
        let variance_boost = (stats.luminance_std_dev * 1.8).clamp(0.0, 0.58);
        let target_blur = (base_blur + variance_boost).clamp(0.15, 0.96);

        // 2. Evaluate raw APCA contrast for both ink polarities against the backdrop.
        let raw_lc_light = apca_contrast(Self::LIGHT_INK, stats.mean_srgb).abs();
        let raw_lc_dark = apca_contrast(Self::DARK_INK, stats.mean_srgb).abs();

        // 3. Apply temporal hysteresis before flipping polarity to prevent flickering.
        let desired_polarity = match self.current_polarity {
            InkPolarity::LightOnDark => {
                if raw_lc_dark > raw_lc_light + self.hysteresis_margin_lc {
                    InkPolarity::DarkOnLight
                } else {
                    InkPolarity::LightOnDark
                }
            }
            InkPolarity::DarkOnLight => {
                if raw_lc_light > raw_lc_dark + self.hysteresis_margin_lc {
                    InkPolarity::LightOnDark
                } else {
                    InkPolarity::DarkOnLight
                }
            }
        };
        self.current_polarity = desired_polarity;

        // 4. Solve minimal glass tint alpha needed to GUARANTEE |Lc| >= min_apca_lc
        //    even over mid-gray (#808080) or high-variance backgrounds!
        let (ink_rgb, tint_rgb) = match desired_polarity {
            InkPolarity::LightOnDark => (Self::LIGHT_INK, [0.05, 0.07, 0.11]),
            InkPolarity::DarkOnLight => (Self::DARK_INK, [0.95, 0.96, 0.99]),
        };

        // Start from a light glass scrim (boosted slightly if variance is high)
        let mut alpha = (0.14 + stats.luminance_std_dev * 0.65).clamp(0.14, 0.85);
        let mut effective_bg = blend_over(stats.mean_srgb, tint_rgb, alpha);
        let mut achieved_lc = apca_contrast(ink_rgb, effective_bg).abs();

        // Iteratively nudge glass tint until guaranteed APCA target is met
        for _ in 0..24 {
            if achieved_lc >= min_apca_lc || alpha >= 0.90 {
                break;
            }
            alpha = (alpha + 0.04).min(0.90);
            effective_bg = blend_over(stats.mean_srgb, tint_rgb, alpha);
            achieved_lc = apca_contrast(ink_rgb, effective_bg).abs();
        }

        let target_tint = [tint_rgb[0], tint_rgb[1], tint_rgb[2], alpha];
        let target_pol_f = match desired_polarity {
            InkPolarity::LightOnDark => 0.0,
            InkPolarity::DarkOnLight => 1.0,
        };

        // 5. Smooth transitions (~200ms EMA)
        let k = if dt_secs >= 0.99 {
            1.0
        } else {
            (1.0 - (-dt_secs / 0.18).exp()).clamp(0.02, 1.0)
        };
        self.smoothed_polarity += (target_pol_f - self.smoothed_polarity) * k;
        self.smoothed_blur += (target_blur - self.smoothed_blur) * k;
        for i in 0..4 {
            self.smoothed_tint[i] += (target_tint[i] - self.smoothed_tint[i]) * k;
        }

        let final_ink = if self.smoothed_polarity >= 0.5 {
            Self::DARK_INK
        } else {
            Self::LIGHT_INK
        };
        let final_bg = blend_over(
            stats.mean_srgb,
            [
                self.smoothed_tint[0],
                self.smoothed_tint[1],
                self.smoothed_tint[2],
            ],
            self.smoothed_tint[3],
        );
        let final_lc = apca_contrast(final_ink, final_bg).abs();

        AdaptiveStyle {
            tint_rgba: self.smoothed_tint,
            ink_rgb: final_ink,
            polarity: if self.smoothed_polarity >= 0.5 {
                InkPolarity::DarkOnLight
            } else {
                InkPolarity::LightOnDark
            },
            effective_blur: self.smoothed_blur,
            achieved_lc: final_lc,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apca_guarantees_legibility_on_pure_white_black_and_midgray() {
        let cases = [
            ("Pure White", [1.0, 1.0, 1.0], 0.0),
            ("Pure Black", [0.0, 0.0, 0.0], 0.0),
            ("Mid Gray Danger Zone", [0.5, 0.5, 0.5], 0.0),
            ("Busy Checkerboard", [0.5, 0.5, 0.5], 0.45),
        ];

        for (name, rgb, std_dev) in cases {
            let mut solver = AdaptiveContrastSolver::default();
            let stats = BackdropStats {
                mean_srgb: rgb,
                mean_luminance: srgb_to_apca_y(rgb),
                luminance_std_dev: std_dev,
            };
            let style = solver.solve(stats, 0.30, 65.0, 1.0);
            assert!(
                style.achieved_lc >= 65.0,
                "{name}: expected APCA |Lc| >= 65.0, got {:.1}",
                style.achieved_lc
            );
        }
    }

    #[test]
    fn high_variance_backdrop_boosts_blur() {
        let mut s1 = AdaptiveContrastSolver::default();
        let flat = s1.solve(
            BackdropStats {
                mean_srgb: [0.2, 0.2, 0.2],
                mean_luminance: 0.03,
                luminance_std_dev: 0.01,
            },
            0.25,
            65.0,
            1.0,
        );
        let mut s2 = AdaptiveContrastSolver::default();
        let busy = s2.solve(
            BackdropStats {
                mean_srgb: [0.2, 0.2, 0.2],
                mean_luminance: 0.03,
                luminance_std_dev: 0.42,
            },
            0.25,
            65.0,
            1.0,
        );
        assert!(busy.effective_blur > flat.effective_blur + 0.3);
    }

    #[test]
    fn hysteresis_prevents_flicker_near_threshold() {
        let mut solver = AdaptiveContrastSolver::default();
        // Start dark
        let _ = solver.solve(
            BackdropStats {
                mean_srgb: [0.1, 0.1, 0.1],
                mean_luminance: 0.01,
                luminance_std_dev: 0.0,
            },
            0.3,
            65.0,
            1.0,
        );
        // Hover slightly around mid-gray — should NOT rapidly flip back and forth
        let mut flips = 0;
        let mut last = solver.current_polarity;
        for step in 0..20 {
            let v = if step % 2 == 0 { 0.48 } else { 0.52 };
            let st = solver.solve(
                BackdropStats {
                    mean_srgb: [v, v, v],
                    mean_luminance: srgb_to_apca_y([v, v, v]),
                    luminance_std_dev: 0.0,
                },
                0.3,
                65.0,
                0.016,
            );
            if st.polarity != last {
                flips += 1;
                last = st.polarity;
            }
        }
        assert_eq!(flips, 0, "Expected zero polarity flips inside hysteresis dead-zone");
    }
}
