//! Synthetic worst-case backdrop generators for testing Liquid Glass optics & APCA legibility.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyntheticBackdrop {
    /// Straight neon cyan/magenta grid lines over deep obsidian — ideal for proving curved-edge refraction bending!
    NeonRefractionGrid,
    /// Pure #FFFFFF white (simulates bright browser/Word)
    PureWhite,
    /// Pure #000000 black (simulates OLED dark terminal)
    PureBlack,
    /// Mid-gray #808080 (the classic contrast danger zone)
    MidGray,
    /// High-frequency black & white checkerboard (worst-case local variance)
    Checkerboard,
    /// Sweeping dark-to-light gradient (tests hysteresis & smooth adaptation)
    SweepingGradient,
    /// Simulated dense document text stripes (tests blur + legibility isolation)
    DenseTextLines,
}

impl SyntheticBackdrop {
    pub const ALL: [Self; 7] = [
        Self::NeonRefractionGrid,
        Self::PureWhite,
        Self::PureBlack,
        Self::MidGray,
        Self::Checkerboard,
        Self::SweepingGradient,
        Self::DenseTextLines,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            Self::NeonRefractionGrid => "01_neon_refraction_grid",
            Self::PureWhite => "02_pure_white",
            Self::PureBlack => "03_pure_black",
            Self::MidGray => "04_mid_gray",
            Self::Checkerboard => "05_checkerboard",
            Self::SweepingGradient => "06_sweeping_gradient",
            Self::DenseTextLines => "07_dense_text_lines",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::NeonRefractionGrid => "Neon Refraction Grid",
            Self::PureWhite => "Pure White (#FFFFFF)",
            Self::PureBlack => "Pure Black (#000000)",
            Self::MidGray => "Mid-Gray Danger Zone (#808080)",
            Self::Checkerboard => "High-Variance Checkerboard",
            Self::SweepingGradient => "Sweeping Gradient",
            Self::DenseTextLines => "Dense Text Lines",
        }
    }

    /// Generate an RGBA8 texture of `width x height` for this backdrop.
    pub fn generate(self, width: u32, height: u32, phase: f32) -> Vec<u8> {
        let mut buf = vec![0u8; (width * height * 4) as usize];
        let wf = width.max(1) as f32;
        let hf = height.max(1) as f32;

        for y in 0..height {
            let v = y as f32 / hf;
            for x in 0..width {
                let u = x as f32 / wf;
                let (r, g, b) = match self {
                    Self::NeonRefractionGrid => {
                        // Deep obsidian-blue ambient gradient
                        let mut r = 10.0 + 28.0 * (1.0 - v);
                        let mut g = 14.0 + 18.0 * u;
                        let mut b = 28.0 + 46.0 * v;

                        // Luminous concentric rings (to test curved lensing like a real wallpaper)
                        let cx = u - 0.5;
                        let cy = (v - 0.5) * (hf / wf);
                        let dist = (cx * cx + cy * cy).sqrt();
                        let ring = ((dist - 0.24).abs() * 32.0).clamp(0.0, 1.0);
                        let ring_glow = (1.0 - ring).powf(2.4);
                        r += ring_glow * 180.0;
                        g += ring_glow * 70.0;
                        b += ring_glow * 255.0;

                        // Crisp straight grid lines every 36px — any refraction visibly bends these!
                        let gx = (x + (phase * 24.0) as u32) % 36;
                        let gy = y % 36;
                        if gx < 2 {
                            r = 40.0;
                            g = 235.0;
                            b = 255.0;
                        } else if gy < 2 {
                            r = 255.0;
                            g = 65.0;
                            b = 200.0;
                        }
                        (r as u8, g as u8, b as u8)
                    }
                    Self::PureWhite => (255, 255, 255),
                    Self::PureBlack => (0, 0, 0),
                    Self::MidGray => (128, 128, 128),
                    Self::Checkerboard => {
                        let cell = ((x / 16) + (y / 16)) % 2;
                        if cell == 0 {
                            (245, 245, 248)
                        } else {
                            (15, 15, 20)
                        }
                    }
                    Self::SweepingGradient => {
                        let t = ((u + phase * 0.15).fract() * std::f32::consts::TAU).cos() * 0.5 + 0.5;
                        let c = (t * 255.0) as u8;
                        (c, (t * 240.0) as u8, (t * 255.0) as u8)
                    }
                    Self::DenseTextLines => {
                        // Simulates white document page with dense dark horizontal text lines
                        let row = y % 14;
                        let word_gap = ((x + y * 3) / 18) % 5 != 0;
                        if row < 6 && word_gap && x > 40 && x + 40 < width {
                            (30, 34, 42)
                        } else {
                            (246, 247, 250)
                        }
                    }
                };

                let idx = ((y * width + x) * 4) as usize;
                buf[idx] = r;
                buf[idx + 1] = g;
                buf[idx + 2] = b;
                buf[idx + 3] = 255;
            }
        }
        buf
    }
}
