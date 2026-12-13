//! Text through DirectWrite (what Chromium uses on Windows), with CSS line boxes:
//! `line-height` as a uniform line pitch with half-leading, `normal` from the font's
//! own metrics, ellipsis trimming, letter-spacing and tabular numbers.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use windows::core::{Interface, HSTRING};
use windows::Win32::Graphics::DirectWrite::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fam {
    /// "Segoe UI Variable Text"
    Text,
    /// "Segoe UI Variable Display"
    Display,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    pub fam: Fam,
    pub size: f32,
    pub weight: f32,
    /// CSS line-height in px; None = `normal`.
    pub lh: Option<f32>,
    pub wrap: bool,
    pub ellipsis: bool,
    pub ls: f32,
    pub tnum: bool,
    pub align: Align,
}

impl TextStyle {
    pub fn new(size: f32) -> TextStyle {
        TextStyle {
            fam: Fam::Text,
            size,
            weight: 400.0,
            lh: Some(size * 1.45),
            wrap: false,
            ellipsis: false,
            ls: 0.0,
            tnum: false,
            align: Align::Left,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    text: String,
    fam: Fam,
    size: u32,
    weight: u32,
    lh: u32,
    wrap: bool,
    ellipsis: bool,
    ls: i32,
    tnum: bool,
    align: Align,
    max_w: u32,
}

pub struct TextObj {
    pub layout: IDWriteTextLayout,
    /// Advance width of the widest line (no trailing spaces), CSS px.
    pub w: f32,
    /// Height of all line boxes.
    pub h: f32,
    #[allow(dead_code)]
    pub lines: u32,
}

struct FontInfo {
    ascent: f32,
    descent: f32,
    gap: f32,
}

struct Ctx {
    f: IDWriteFactory6,
    /// The typographic-model system fonts: the only model that knows "Segoe UI Variable"
    /// and its weight axis (the default WWS collection silently falls back to Segoe UI).
    typo: Option<IDWriteFontCollection2>,
    ellipsis: HashMap<(Fam, u32, u32), IDWriteInlineObject>,
    formats: HashMap<(Fam, u32, u32), IDWriteTextFormat>,
    cache: HashMap<Key, (Rc<TextObj>, u64)>,
    metrics: HashMap<Fam, FontInfo>,
    gen: u64,
}

thread_local! {
    static CTX: RefCell<Option<Ctx>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_none() {
            let fac: IDWriteFactory6 = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.expect("DirectWrite");
            let typo = unsafe { fac.GetSystemFontCollection(false, DWRITE_FONT_FAMILY_MODEL_TYPOGRAPHIC).ok() };
            *c = Some(Ctx {
                typo,
                f: fac,
                ellipsis: HashMap::new(),
                formats: HashMap::new(),
                cache: HashMap::new(),
                metrics: HashMap::new(),
                gen: 0,
            });
        }
        f(c.as_mut().unwrap())
    })
}

fn family_name(f: Fam) -> &'static str {
    match f {
        Fam::Text => "Segoe UI Variable Text",
        Fam::Display => "Segoe UI Variable Display",
    }
}

fn font_info(c: &mut Ctx, fam: Fam) -> (f32, f32, f32) {
    if let Some(m) = c.metrics.get(&fam) {
        return (m.ascent, m.descent, m.gap);
    }
    let info = unsafe {
        (|| -> windows::core::Result<FontInfo> {
            let mut coll = None;
            c.f.cast::<IDWriteFactory>()?.GetSystemFontCollection(&mut coll, false)?;
            let coll = coll.unwrap();
            let (mut idx, mut exists) = (0u32, windows::core::BOOL(0));
            coll.FindFamilyName(&HSTRING::from(family_name(fam)), &mut idx, &mut exists)?;
            if !exists.as_bool() {
                coll.FindFamilyName(&HSTRING::from("Segoe UI"), &mut idx, &mut exists)?;
            }
            let font = coll.GetFontFamily(idx)?.GetFirstMatchingFont(
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
            )?;
            let mut m = DWRITE_FONT_METRICS::default();
            font.GetMetrics(&mut m);
            let u = m.designUnitsPerEm as f32;
            Ok(FontInfo { ascent: m.ascent as f32 / u, descent: m.descent as f32 / u, gap: m.lineGap as f32 / u })
        })()
    }
    .unwrap_or(FontInfo { ascent: 0.93, descent: 0.25, gap: 0.0 });
    let r = (info.ascent, info.descent, info.gap);
    c.metrics.insert(fam, info);
    r
}

fn format(c: &mut Ctx, fam: Fam, size: f32, weight: f32) -> IDWriteTextFormat {
    let k = (fam, (size * 100.0) as u32, weight as u32);
    if let Some(f) = c.formats.get(&k) {
        return f.clone();
    }
    // Chromium does not interpolate the weight axis: it picks one of the family's named
    // instances (CSS.getPlatformFontsForNode reports 500 as "Segoe-UI-Variable-Text-Semibold").
    let opsz = match fam {
        Fam::Text => 10.5,
        Fam::Display => 36.0,
    };
    let axes = [
        DWRITE_FONT_AXIS_VALUE { axisTag: DWRITE_FONT_AXIS_TAG_WEIGHT, value: named_weight(weight) },
        DWRITE_FONT_AXIS_VALUE { axisTag: DWRITE_FONT_AXIS_TAG_OPTICAL_SIZE, value: opsz },
    ];
    let tf: IDWriteTextFormat = unsafe {
        let coll: Option<IDWriteFontCollection> = c.typo.as_ref().and_then(|t| t.cast().ok());
        c.f.CreateTextFormat(&HSTRING::from("Segoe UI Variable"), coll.as_ref(), &axes, size, &HSTRING::from("en-us"))
            .map(|f| f.cast().unwrap())
            .or_else(|_| {
                c.f.cast::<IDWriteFactory>().unwrap().CreateTextFormat(
                    &HSTRING::from("Segoe UI"),
                    None,
                    DWRITE_FONT_WEIGHT(weight as i32),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    &HSTRING::from("en-us"),
                )
            })
            .expect("text format")
    };
    c.formats.insert(k, tf.clone());
    tf
}

/// The Segoe UI Variable named instance Chromium (via DirectWrite matching) uses for a CSS weight.
fn named_weight(w: f32) -> f32 {
    const NAMED: [f32; 5] = [300.0, 350.0, 400.0, 600.0, 700.0];
    // nearest; a tie goes to the heavier face (500 → Semibold)
    NAMED.iter().copied().fold(NAMED[0], |best, n| if (n - w).abs() <= (best - w).abs() { n } else { best })
}

/// Lay out `text`. `max_w`: wrap / ellipsis width (None = unbounded).
pub fn layout(text: &str, st: &TextStyle, max_w: Option<f32>) -> Rc<TextObj> {
    with(|c| {
        let key = Key {
            text: text.to_string(),
            fam: st.fam,
            size: (st.size * 100.0) as u32,
            weight: st.weight as u32,
            lh: st.lh.map_or(0, |l| (l * 100.0) as u32),
            wrap: st.wrap,
            ellipsis: st.ellipsis,
            ls: (st.ls * 100.0) as i32,
            tnum: st.tnum,
            align: st.align,
            max_w: max_w.map_or(u32::MAX, |w| (w * 10.0).round() as u32),
        };
        let gen = c.gen;
        if let Some((o, g)) = c.cache.get_mut(&key) {
            *g = gen;
            return o.clone();
        }
        let o = Rc::new(build(c, text, st, max_w));
        c.cache.insert(key, (o.clone(), gen));
        o
    })
}

fn build(c: &mut Ctx, text: &str, st: &TextStyle, max_w: Option<f32>) -> TextObj {
    let tf = format(c, st.fam, st.size, st.weight);
    let (asc, desc, gap) = font_info(c, st.fam);
    let w16: Vec<u16> = text.encode_utf16().collect();
    let range = DWRITE_TEXT_RANGE { startPosition: 0, length: w16.len() as u32 };
    unsafe {
        let lw = max_w.unwrap_or(100_000.0).max(0.0);
        let layout = c.f.CreateTextLayout(&w16, &tf, lw, 100_000.0).expect("text layout");
        let _ = layout.SetWordWrapping(if st.wrap { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP });
        let _ = layout.SetTextAlignment(match st.align {
            Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
            Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
        });
        // CSS line box as Chromium builds it: ascent/descent rounded to whole pixels, half the
        // leading (floored) above, `normal` = ascent + descent + line gap.
        let (a, d) = ((asc * st.size).round(), (desc * st.size).round());
        let (pitch, baseline) = match st.lh {
            Some(lh) => {
                // Chromium keeps line-height as a LayoutUnit (1/64 px, truncated)
                let lh = (lh * 64.0).floor() / 64.0;
                (lh, a + ((lh - (a + d)) / 2.0).floor())
            }
            None => (a + d + (gap * st.size).round(), a),
        };
        let _ = layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, pitch, baseline);
        if st.ellipsis && max_w.is_some() {
            let ek = (st.fam, (st.size * 100.0) as u32, st.weight as u32);
            let sign = match c.ellipsis.get(&ek) {
                Some(s) => s.clone(),
                None => {
                    let s = c.f.CreateEllipsisTrimmingSign(&tf).expect("ellipsis");
                    c.ellipsis.insert(ek, s.clone());
                    s
                }
            };
            let trim =
                DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
            let _ = layout.SetTrimming(&trim, &sign);
        }
        if st.ls != 0.0 {
            if let Ok(l1) = layout.cast::<IDWriteTextLayout1>() {
                let _ = l1.SetCharacterSpacing(0.0, st.ls, 0.0, range);
            }
        }
        if st.tnum {
            if let Ok(t) = c.f.CreateTypography() {
                let _ = t.AddFontFeature(DWRITE_FONT_FEATURE {
                    nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                    parameter: 1,
                });
                let _ = layout.SetTypography(&t, range);
            }
        }
        let mut m = DWRITE_TEXT_METRICS::default();
        let _ = layout.GetMetrics(&mut m);
        let lines = m.lineCount.max(1);
        TextObj { w: m.width, h: pitch * lines as f32, lines, layout }
    }
}

/// Narrowest width the text can wrap to (longest word).
pub fn min_width(text: &str, st: &TextStyle) -> f32 {
    let o = layout(text, st, None);
    unsafe { o.layout.DetermineMinWidth().unwrap_or(o.w) }
}

/// Drop every cached layout, text format, font collection and the DirectWrite factory itself
/// (the window closed). The next `layout` call builds them again.
pub fn clear() {
    CTX.with(|c| *c.borrow_mut() = None);
}

/// Drop layouts not used for a while (call once per frame).
pub fn sweep() {
    with(|c| {
        c.gen += 1;
        if c.cache.len() > 1500 {
            let g = c.gen;
            c.cache.retain(|_, v| g - v.1 < 120);
        }
    })
}

/// Round a length up to Chromium's layout precision (1/64 px).
pub fn lu(v: f32) -> f32 {
    (v * 64.0 - 1e-3).ceil() / 64.0
}
