//! The switch popup, drawn natively. Mirrors ui/osd.html: the same box, glyph,
//! keyframes and timings (show → `in` for 1.5 s → `out`; the window hides at 1.9 s).

use crate::ctl::Osd;
use crate::gui::anim::*;
use crate::gui::color::*;
use crate::gui::dl::*;
use crate::gui::text::{self, Fam, TextStyle};
use crate::gui::ui::{sh, Pt, Shs};

pub const W: f32 = 420.0;
pub const H: f32 = 120.0;
/// `hideT` in osd.html: when `.in` becomes `.out`.
pub const OUT_AT: f32 = 1.5;
const OUT_DUR: f32 = 0.32;
/// The window is hidden this long after the latest show.
pub const HIDE_AT: f32 = 1.9;

fn glyph(icon: &str) -> &'static str {
    match icon {
        "headphones" => "headphones",
        "headset" | "handset" => "headset",
        "microphone" => "microphone",
        "display" => "display",
        "digital" | "line" | "network" => "digital",
        "muted" => "muted",
        "none" => "none",
        _ => "speakers",
    }
}

/// One frame of the popup, `t` seconds after it was (re)shown. Returns the scene
/// and whether it is still animating.
pub fn frame(o: &Osd, t: f32, accent: Color, reduced: bool) -> (Group, bool) {
    frame_at(o, t, t, accent, reduced)
}

/// As `frame`, with the entrance clock (`t`) apart from the lifetime clock (`tl`: the
/// countdown bar and the fade-out). They differ when a volume popup that is already on
/// screen is updated: it keeps its entrance, and only its time on screen starts over.
pub fn frame_at(o: &Osd, t: f32, tl: f32, accent: Color, reduced: bool) -> (Group, bool) {
    // prefers-reduced-motion: every animation lasts .01ms
    let tm = |d: f32| if reduced { 0.00001 } else { d };
    let on_accent = if accent.luminance() > 0.62 { hex("#111111") } else { WHITE };
    let out = tl >= OUT_AT;

    // ---- text and box size
    let ts = TextStyle { fam: Fam::Display, weight: 600.0, lh: None, ellipsis: true, ..TextStyle::new(15.0) };
    let ss = TextStyle { ellipsis: true, lh: Some(12.5 * 1.35), ..TextStyle::new(12.5) };
    let tw = text::min_width(&o.title, &ts);
    // volume variant: the subtitle row holds a level bar and "NN%" instead of text
    let val = o.level.map(|l| format!("{}%", (l * 100.0).round() as i32));
    let has_sub = val.is_some() || !o.subtitle.is_empty();
    let sub_text = val.as_deref().unwrap_or(&o.subtitle);
    let sw = if o.subtitle.is_empty() || val.is_some() { 0.0 } else { text::min_width(&o.subtitle, &ss) };
    let content_w = (46.0 + 14.0 + tw.max(sw).ceil()).clamp(260.0, 396.0);
    let text_w = content_w - 60.0;
    let tobj = text::layout(&o.title, &ts, Some(text_w));
    let sobj = text::layout(sub_text, &ss, Some(text_w));
    let text_h = tobj.h + if has_sub { sobj.h } else { 0.0 };
    let inner_h = text_h.max(46.0);
    let (bw, bh) = (content_w + 34.0, inner_h + 24.0);
    let (bx, by) = ((W - bw) / 2.0, (H - bh) / 2.0);

    // ---- the box: in (.55s spring) / out (.32s in)
    let (op, ty, sc) = if out {
        let p = ((tl - OUT_AT) / tm(OUT_DUR)).clamp(0.0, 1.0);
        let k = IN.at(p);
        (1.0 - k, 10.0 * k, 1.0 - 0.04 * k)
    } else {
        let k = SPRING.at((t / tm(0.55)).clamp(0.0, 1.0));
        (k.min(1.0), 18.0 * (1.0 - k), 0.92 + 0.08 * k)
    };
    let busy = tl < OUT_AT + tm(OUT_DUR);

    let rr = RRect::new(Rect::new(0.0, 0.0, bw, bh), 18.0);
    let mut p = Pt::new();
    p.outer(rr, &Shs::of(&[sh(0.0, 10.0, 30.0, 0.0, rgba(0, 0, 0, 0.45))]));
    let mut inner = Pt::new();
    inner.fill(rr, rgba(28, 28, 34, 0.94));

    // ---- icon tile: pop .6s spring, .06s delay (only while .in)
    let (ibg, ifg, ish) = if o.warn {
        (hex("#3a3a44"), hex("#fbbf24"), Shs::NONE)
    } else {
        (accent, on_accent, Shs::of(&[sh(0.0, 6.0, 18.0, 0.0, mix(accent, 0.5, TRANSPARENT))]))
    };
    let (iop, isc, irot) = if out {
        (1.0, 1.0, 0.0)
    } else {
        let pp = anim_progress(t, tm(0.6), 0.06);
        let k = SPRING.at(pp);
        ((k).clamp(0.0, 1.0), 0.4 + 0.6 * k, -20.0 * (1.0 - k))
    };
    let tile = RRect::new(Rect::new(0.0, 0.0, 46.0, 46.0), 14.0);
    let im = Xf { rot: irot, sx: isc, sy: isc, ..Xf::default() }
        .matrix(46.0, 46.0)
        .then(&Affine::translate(12.0, (bh - 46.0) / 2.0));
    let g = glyph(&o.icon);
    inner.moving_group(im, (12.0, (bh - 46.0) / 2.0), iop, !out && t < 0.66, |p| {
        p.outer(tile, &ish);
        p.fill(tile, ibg);
        p.icon(g, 12.0, 12.0, 22.0, ifg, 2.0);
    });
    // ring: .8s out, .12s delay, no fill (invisible before and after)
    if !out && !o.warn {
        let rt = t - 0.12;
        if rt >= 0.0 && rt < tm(0.8) {
            let k = OUT.at(rt / tm(0.8));
            let rop = 0.8 * (1.0 - k);
            let rsc = 0.85 + 0.4 * k;
            // ::after: inset -5px around the tile, a 2px border, scaled about its own centre
            let rm = Xf::default().s(rsc).matrix(56.0, 56.0).then(&Affine::translate(-5.0, -5.0));
            inner.group(im, iop, None, |p| {
                p.group(rm, rop, None, |p| {
                    let r = RRect::new(Rect::new(0.0, 0.0, 56.0, 56.0), 18.0);
                    p.raw(Cmd::Ring { rr: r.spread(-1.0), width: 2.0, color: accent });
                });
            });
        }
    }

    // ---- text: slide .5s out with .08s / .14s delays
    let slide = |delay: f32| -> (f32, f32) {
        if out {
            return (1.0, 0.0);
        }
        let k = OUT.at(anim_progress(t, tm(0.5), delay));
        (k, -8.0 * (1.0 - k))
    };
    let tx0 = 12.0 + 46.0 + 14.0;
    let ty0 = (bh - text_h) / 2.0;
    let (top, ttx) = slide(0.08);
    inner.moving_group(Affine::translate(tx0 + ttx, ty0), (tx0, ty0), top, !out && t < 0.58, |p| {
        p.text(tobj.clone(), 0.0, 0.0, hex("#f5f5f7"))
    });
    if let Some(level) = o.level {
        let (sop, stx) = slide(0.14);
        // the percentage is right-aligned in a column wide enough for "100%"
        let col = text::min_width("100%", &ss).ceil();
        let track_w = text_w - col - 10.0;
        let (th, ty) = (5.0, (sobj.h - 5.0) / 2.0);
        let fill = if o.warn { hex("#fbbf24") } else { accent };
        let vx = text_w - sobj.w;
        inner.moving_group(
            Affine::translate(tx0 + stx, ty0 + tobj.h),
            (tx0, ty0 + tobj.h),
            sop,
            !out && t < 0.64,
            |p| {
                p.fill(RRect::new(Rect::new(0.0, ty, track_w, th), th / 2.0), rgba(255, 255, 255, 0.14));
                if level > 0.0 {
                    // never narrower than the bar is tall, so a low level still reads as a pill
                    let fw = (track_w * level.clamp(0.0, 1.0)).max(th);
                    p.fill(RRect::new(Rect::new(0.0, ty, fw, th), th / 2.0), fill);
                }
                p.text(sobj.clone(), vx, 0.0, hex("#a8a8b3"))
            },
        );
    } else if !o.subtitle.is_empty() {
        let (sop, stx) = slide(0.14);
        inner.moving_group(
            Affine::translate(tx0 + stx, ty0 + tobj.h),
            (tx0, ty0 + tobj.h),
            sop,
            !out && t < 0.64,
            |p| p.text(sobj.clone(), 0.0, 0.0, hex("#a8a8b3")),
        );
    }

    // ---- countdown bar: drains over 1.5s (linear), stays empty while fading out
    let bar = if out { 0.0 } else { 1.0 - (tl / tm(OUT_AT)).clamp(0.0, 1.0) };
    if bar > 0.0 {
        inner
            .group(Affine::ID, 0.5, None, |p| p.fill(RRect::new(Rect::new(0.0, bh - 2.0, bw * bar, 2.0), 0.0), accent));
    }
    // inset ring last (box-shadow inset paints above the background, below content —
    // content never overlaps the 1px edge except the bar, which CSS also draws above)
    let ring_layer = Shs::of(&[sh(0.0, 0.0, 0.0, 1.0, rgba(255, 255, 255, 0.09))]);
    let mut items = std::mem::take(&mut inner.items);
    let mut edge = Pt::new();
    edge.inner(rr, &ring_layer);
    // CSS order: background, inset shadow, then children
    let bg = items.remove(0);
    let mut ordered = vec![bg];
    ordered.extend(edge.items);
    ordered.extend(items);
    p.items.push(Cmd::Group(Box::new(Group { clip: Some(rr), items: ordered, ..Default::default() })));

    let m = Xf { ty, sx: sc, sy: sc, ..Xf::default() }.matrix(bw, bh).then(&Affine::translate(bx, by));
    let root = Group {
        items: vec![Cmd::Group(Box::new(Group {
            tf: m,
            opacity: op,
            items: p.items,
            moving: busy && (out || t < 0.55),
            origin: (bx, by),
            ..Default::default()
        }))],
        ..Default::default()
    };
    // the window (body) clips anything wider than 420
    let root = Group {
        clip: Some(RRect::new(Rect::new(0.0, 0.0, W, H), 0.0)),
        items: vec![Cmd::Group(Box::new(root))],
        ..Default::default()
    };
    (root, busy)
}
