//! Colours as CSS sees them: straight-alpha sRGB, interpolated premultiplied, mixed in
//! oklab for `color-mix(in oklab, ...)`.

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

pub const TRANSPARENT: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
pub const WHITE: Color = Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
pub const BLACK: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };

pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}
pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
    rgba(r, g, b, 1.0)
}
pub fn hex(s: &str) -> Color {
    let s = s.trim_start_matches('#');
    let v = u32::from_str_radix(s, 16).unwrap_or(0x7c6cff);
    rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

impl Color {
    pub fn with_alpha(self, a: f32) -> Color {
        Color { a, ..self }
    }
    pub fn fade(self, k: f32) -> Color {
        Color { a: self.a * k, ..self }
    }
    pub fn is_clear(&self) -> bool {
        self.a <= 0.0005
    }
    /// CSS interpolation: premultiplied, then un-premultiplied.
    pub fn lerp(self, o: Color, t: f32) -> Color {
        let a = self.a + (o.a - self.a) * t;
        if a <= 1e-6 {
            return Color { a: 0.0, ..o };
        }
        let p = |x: f32, y: f32| (x * self.a + (y * o.a - x * self.a) * t) / a;
        Color { r: p(self.r, o.r), g: p(self.g, o.g), b: p(self.b, o.b), a }
    }
    pub fn luminance(&self) -> f32 {
        0.299 * self.r + 0.587 * self.g + 0.114 * self.b
    }
}

fn to_lin(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}
fn to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn oklab(c: Color) -> [f32; 3] {
    let (r, g, b) = (to_lin(c.r), to_lin(c.g), to_lin(c.b));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}
fn from_oklab([l, a, b]: [f32; 3], alpha: f32) -> Color {
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    Color {
        r: to_srgb(4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_),
        g: to_srgb(-1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_38 * s_),
        b: to_srgb(-0.004_196_086_3 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_),
        a: alpha,
    }
}

/// `color-mix(in oklab, a p%, b)`: p is the weight of `a` (0..1). Premultiplied in oklab,
/// so mixing with `transparent` keeps the hue and scales alpha.
pub fn mix(a: Color, p: f32, b: Color) -> Color {
    let q = 1.0 - p;
    let alpha = a.a * p + b.a * q;
    if alpha <= 1e-6 {
        return TRANSPARENT;
    }
    let (la, lb) = (oklab(a), oklab(b));
    let c = |i: usize| (la[i] * a.a * p + lb[i] * b.a * q) / alpha;
    from_oklab([c(0), c(1), c(2)], alpha)
}

/// Screen blend of `src` (with coverage `k`) over an opaque `dst`.
pub fn screen_over(dst: Color, src: Color, k: f32) -> Color {
    let s = |d: f32, s: f32| d + (1.0 - d) * s;
    let full = Color { r: s(dst.r, src.r), g: s(dst.g, src.g), b: s(dst.b, src.b), a: 1.0 };
    dst.lerp(full, (k * src.a).clamp(0.0, 1.0))
}
