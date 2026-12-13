//! Widgets: each mirrors one CSS component of the web UI, with the same metrics,
//! colours, transitions and keyframes.

use super::anim::*;
use super::color::*;
use super::dl::*;
use super::text::{Align, Fam, TextStyle};
use super::theme::Theme;
use super::ui::*;

// ------------------------------------------------------------------ type scale

/// body: 13.5px/1.45 Segoe UI Variable Text
pub fn body(size: f32) -> TextStyle {
    TextStyle::new(size)
}
pub fn bodyw(size: f32, weight: f32) -> TextStyle {
    TextStyle { weight, ..TextStyle::new(size) }
}
/// `font: <weight> <size> var(--font-d)` (line-height: normal)
pub fn display(size: f32, weight: f32) -> TextStyle {
    TextStyle { fam: Fam::Display, weight, lh: None, ..TextStyle::new(size) }
}
pub fn ell(mut t: TextStyle) -> TextStyle {
    t.ellipsis = true;
    t
}
pub fn wrapped(mut t: TextStyle) -> TextStyle {
    t.wrap = true;
    t
}
pub fn centered(mut t: TextStyle) -> TextStyle {
    t.align = Align::Center;
    t
}
pub fn upper(s: &str) -> String {
    s.to_uppercase()
}

pub fn ring(c: Color, w: f32) -> Shs {
    Shs::of(&[sh(0.0, 0.0, 0.0, w, c)])
}

/// Transition helper: CSS duration that switches to `active_dur` while pressed.
pub fn press_dur(pressed: bool, normal: f32, active: f32) -> f32 {
    if pressed {
        active
    } else {
        normal
    }
}

// ------------------------------------------------------------------ buttons

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Btn {
    Normal,
    Primary,
    Ghost,
    Danger,
    /// a plain `.btn` in a `--text-3` context: `.btn` sets no colour, so its text inherits
    Quiet,
}

/// `.btn` (+ `.primary` / `.ghost` / `.danger`, `.small`).
#[allow(clippy::too_many_arguments)]
pub fn btn<M: Clone + 'static>(
    ui: &mut Ui<M>,
    id: Id,
    kind: Btn,
    small: bool,
    icon: Option<&'static str>,
    label: &str,
    disabled: bool,
    msg: M,
) -> El<M> {
    let th = ui.th;
    let hov = ui.hov(id) && !disabled;
    let act = ui.down(id) && !disabled;
    let (bg, fg, inner, outer) = match kind {
        Btn::Normal | Btn::Danger | Btn::Quiet => {
            let mut bg = if hov { th.surface3 } else { th.surface2 };
            if kind == Btn::Danger && hov {
                bg = mix(th.err, 0.14, TRANSPARENT);
            }
            let fg = match kind {
                Btn::Danger => th.err,
                Btn::Quiet => th.text3,
                _ => th.text,
            };
            (bg, fg, ring(if hov { th.border2 } else { th.border }, 1.0), Shs::NONE)
        }
        Btn::Primary => {
            if hov {
                (
                    mix(th.accent, 0.88, WHITE),
                    th.on_accent,
                    Shs::of(&[sh(0.0, 1.0, 0.0, 0.0, rgba(255, 255, 255, 0.2))]),
                    Shs::of(&[
                        sh(0.0, 0.0, 0.0, 0.0, TRANSPARENT),
                        sh(0.0, 6.0, 22.0, 0.0, mix(th.accent, 0.4, TRANSPARENT)),
                    ]),
                )
            } else {
                (
                    th.accent,
                    th.on_accent,
                    Shs::of(&[sh(0.0, 1.0, 0.0, 0.0, rgba(255, 255, 255, 0.18))]),
                    Shs::of(&[sh(0.0, 0.0, 0.0, 0.0, TRANSPARENT), sh(0.0, 4.0, 14.0, 0.0, th.accent_soft)]),
                )
            }
        }
        Btn::Ghost => (if hov { th.surface2 } else { TRANSPARENT }, th.text, Shs::NONE, Shs::NONE),
    };
    let d = press_dur(act, 0.18, 0.08);
    let bg = ui.c(id, "bg", bg, d, EASE);
    let fg = ui.c(id, "fg", fg, d, EASE);
    let inner = ui.sh(id, "in", inner, d, EASE);
    let outer = ui.sh(id, "out", outer, d, EASE);
    let (ty_t, s_t) = if act {
        (0.0, 0.97)
    } else if hov {
        (-1.0, 1.0)
    } else {
        (0.0, 1.0)
    };
    let td = press_dur(act, 0.25, 0.08);
    let ty = ui.f(id, "ty", ty_t, td, SPRING);
    let sc = ui.f(id, "sc", s_t, td, SPRING);
    let (h, px, fs) = if small { (28.0, 10.0, 12.5) } else { (34.0, 14.0, 13.5) };
    let mut e = El::new()
        .key(id)
        .row()
        .center()
        .justify(taffy::JustifyContent::CENTER)
        .gap(8.0)
        .h(h)
        .pad(0.0, px, 0.0, px)
        .shrink(0.0)
        .radius(6.0)
        .bg(bg)
        .inner(inner)
        .outer(outer)
        .clip()
        .xf(Xf { ty, sx: sc, sy: sc, ..Xf::default() })
        .op(if disabled { 0.45 } else { 1.0 })
        .nohit_if(disabled)
        .ripple()
        .focusable()
        .on_click(msg);
    if let Some(i) = icon {
        e = e.child(El::icon(i, 16.0, fg));
    }
    e.child(El::text(label, bodyw(fs, 500.0), fg))
}

/// `.ibtn`: 32px icon button (`size`/`icon_px` vary for `.mute` and `.prow .ibtn`).
#[allow(clippy::too_many_arguments)]
pub fn ibtn<M: Clone + 'static>(
    ui: &mut Ui<M>,
    id: Id,
    size: f32,
    icon_px: f32,
    danger: bool,
    base_color: Color,
    hover_color: Option<Color>,
    content: impl FnOnce(&mut Ui<M>, Color) -> El<M>,
) -> El<M> {
    let th = ui.th;
    let hov = ui.hov(id);
    let act = ui.down(id);
    let bg_t = if hov {
        if danger {
            mix(th.err, 0.12, TRANSPARENT)
        } else {
            th.surface2
        }
    } else {
        TRANSPARENT
    };
    let fg_t = if hov { hover_color.unwrap_or(if danger { th.err } else { th.text }) } else { base_color };
    let d = press_dur(act, 0.18, 0.08);
    let bg = ui.c(id, "bg", bg_t, d, EASE);
    let fg = ui.c(id, "fg", fg_t, d, EASE);
    let s_t = if act {
        0.9
    } else if hov {
        1.08
    } else {
        1.0
    };
    let sc = ui.f(id, "sc", s_t, press_dur(act, 0.3, 0.08), SPRING);
    let _ = icon_px;
    let inner = content(ui, fg);
    El::new()
        .key(id)
        .wh(size, size)
        .shrink(0.0)
        .place_center()
        .radius(6.0)
        .bg(bg)
        .xf(Xf::default().s(sc))
        .focusable()
        .child(inner)
}

/// The common case: icon button with one Lucide icon.
pub fn ibtn_icon<M: Clone + 'static>(
    ui: &mut Ui<M>,
    id: Id,
    icon: &'static str,
    danger: bool,
    tip: &str,
    msg: M,
) -> El<M> {
    let th = ui.th;
    ibtn(ui, id, 32.0, 17.0, danger, th.text3, None, |_, fg| El::icon(icon, 17.0, fg)).tip(tip).on_click(msg)
}

// ------------------------------------------------------------------ switch

/// `.switch` (Win11 toggle with a stretchy knob).
pub fn switch<M: Clone + 'static>(ui: &mut Ui<M>, id: Id, on: bool, msg: M) -> El<M> {
    let th = ui.th;
    let hov = ui.hov(id);
    let act = ui.down(id);
    let bg = ui.c(id, "bg", if on { th.accent } else { TRANSPARENT }, 0.25, EASE);
    let rc = ui.c(id, "ring", if on { th.accent } else { th.text3 }, 0.25, EASE);
    let kbg = ui.c(id, "kbg", if on { th.on_accent } else { th.text2 }, 0.2, EASE);
    let kw = ui.f(id, "kw", if act { 16.0 } else { 12.0 }, 0.2, OUT);
    let kl = ui.f(id, "kl", if on && act { 1.0 } else { 5.0 }, 0.2, EASE);
    let ktx = ui.f(id, "ktx", if on { 20.0 } else { 0.0 }, 0.4, SPRING);
    let ks = ui.f(id, "ks", if hov { 1.15 } else { 1.0 }, 0.4, SPRING);
    El::new().key(id).wh(42.0, 22.0).shrink(0.0).radius(11.0).bg(bg).ring(rc, 1.5).focusable().on_click(msg).paint(
        move |p, _r| {
            // ::after knob: transform translateX() scale() about its own centre
            let k = Rect::new(kl, 5.0, kw, 12.0);
            let m = Xf { tx: ktx, sx: ks, sy: ks, ..Xf::default() }.matrix(kw, 12.0).then(&Affine::translate(k.x, k.y));
            p.group(m, 1.0, None, |p| p.fill(RRect::new(Rect::new(0.0, 0.0, kw, 12.0), 6.0), kbg));
        },
    )
}

// ------------------------------------------------------------------ segmented control

/// Width of a `.seg button` with this label.
pub fn seg_btn_w(label: &str) -> f32 {
    super::text::layout(label, &bodyw(12.5, 500.0), None).w + 24.0
}

/// `.seg` with its sliding `.seg-ind`.
pub fn seg<M: Clone + 'static>(
    ui: &mut Ui<M>,
    id: Id,
    opts: &[(&'static str, &str)],
    value: &str,
    msg: impl Fn(&'static str) -> M,
) -> El<M> {
    let th = ui.th;
    let mut x = 3.0;
    let mut ind = (3.0, 0.0);
    let mut kids = Vec::new();
    for (v, label) in opts {
        let bid = hid((id, *v));
        let w = seg_btn_w(label);
        let on = *v == value;
        if on || (ind.1 == 0.0 && !opts.iter().any(|o| o.0 == value)) {
            ind = (x, w);
        }
        x += w;
        let fg = ui.c(bid, "fg", if on || ui.hov(bid) { th.text } else { th.text2 }, 0.2, EASE);
        kids.push(
            El::new()
                .key(bid)
                .h(28.0)
                .w(w)
                .shrink(0.0)
                .place_center()
                .radius(6.0)
                .focusable()
                .on_click(msg(v))
                .z(1)
                .child(El::text(*label, bodyw(12.5, 500.0), fg)),
        );
    }
    let tx = ui.f(id, "itx", ind.0, 0.45, SPRING_SOFT);
    let iw = ui.f(id, "iw", ind.1, 0.35, OUT);
    let shadow = th.shadow;
    let border = th.border;
    let s3 = th.surface3;
    El::new()
        .key(id)
        .row()
        .pad1(3.0)
        .radius(9.0)
        .bg(th.surface)
        .ring(th.border, 1.0)
        .self_align(taffy::AlignSelf::START)
        .shrink(0.0)
        .paint(move |p, r| {
            let rr = RRect::new(Rect::new(tx, 3.0, iw, r.h - 6.0), 6.0);
            p.outer(rr, &shadow);
            p.fill(rr, s3);
            p.inner(rr, &ring(border, 1.0));
        })
        .kids(kids)
}

// ------------------------------------------------------------------ chip

/// `.chip` with its animated check box.
pub fn chip<M: Clone + 'static>(
    ui: &mut Ui<M>,
    id: Id,
    on: bool,
    label: &str,
    small: bool,
    tip: Option<&str>,
    msg: M,
) -> El<M> {
    let th = ui.th;
    let hov = ui.hov(id);
    let act = ui.down(id);
    let fg = ui.c(id, "fg", if on || hov { th.text } else { th.text2 }, 0.2, EASE);
    let bg = ui.c(
        id,
        "bg",
        if on {
            th.accent_faint
        } else if hov {
            th.surface2
        } else {
            th.surface
        },
        0.2,
        EASE,
    );
    let rg = ui.sh(id, "ring", ring(if on { th.accent_soft } else { th.border }, 1.0), 0.2, EASE);
    let (ty_t, s_t) = if act {
        (0.0, 0.95)
    } else if hov {
        (-1.0, 1.0)
    } else {
        (0.0, 1.0)
    };
    let ty = ui.f(id, "ty", ty_t, 0.3, SPRING);
    let sc = ui.f(id, "sc", s_t, 0.3, SPRING);
    let ck_bg = ui.c(id, "ckbg", if on { th.accent } else { TRANSPARENT }, 0.2, EASE);
    let ck_rg = ui.sh(id, "ckr", if on { Shs::NONE } else { ring(th.text3, 1.5) }, 0.2, EASE);
    let dash = ui.fd(id, "dash", if on { 0.0 } else { 20.0 }, 0.3, 0.05, OUT);
    let on_acc = th.on_accent;
    let (h, fs) = if small { (26.0, 12.0) } else { (30.0, 12.5) };
    let ck = El::new().wh(14.0, 14.0).shrink(0.0).radius(4.0).bg(ck_bg).inner(ck_rg).paint(move |p, _| {
        // svg 10x10 centred, viewBox 12 (drawn in 24-unit space at 2x)
        if dash < 19.99 {
            p.icon_dash("check12", 2.0, 2.0, 10.0, on_acc, 6.0, (40.0, dash * 2.0));
        }
    });
    El::new()
        .key(id)
        .row()
        .center()
        .gap(6.0)
        .h(h)
        .pad(0.0, 12.0, 0.0, 12.0)
        .shrink(0.0)
        .radius(15.0)
        .bg(bg)
        .inner(rg)
        .clip()
        .xf(Xf { ty, sx: sc, sy: sc, ..Xf::default() })
        .ripple()
        .focusable()
        .tip_opt(tip.map(String::from))
        .on_click(msg)
        .child(ck)
        .child(El::text(label, bodyw(fs, 500.0), fg))
}

// ------------------------------------------------------------------ kbd, pill, badge

/// `kbd` with the key-in entrance (`gen` restarts it, like re-rendering the HTML).
pub fn kbd<M: Clone + 'static>(ui: &mut Ui<M>, scope: Id, gen: u64, i: usize, label: &str) -> El<M> {
    let th = ui.th;
    let id = hid((scope, gen, i, "kbd"));
    let p = ui.enter(id, 0.35, i as f32 * 0.04);
    let ty = keyframes(&[(0.0, 6.0), (1.0, 0.0)], p, SPRING);
    let sc = keyframes(&[(0.0, 0.7), (1.0, 1.0)], p, SPRING);
    let op = keyframes(&[(0.0, 0.0), (1.0, 1.0)], p, SPRING);
    El::new()
        .key(id)
        .row()
        .place_center()
        .minw(28.0)
        .h(28.0)
        .pad(0.0, 9.0, 0.0, 9.0)
        .shrink(0.0)
        .radius(7.0)
        .bg(th.surface3)
        .inner(ring(th.border2, 1.0))
        .outer(Shs::of(&[sh(0.0, 2.0, 0.0, 0.0, th.border2)]))
        .xf(Xf { ty, sx: sc, sy: sc, ..Xf::default() })
        .op(op.clamp(0.0, 1.0))
        .child(El::text(label, TextStyle { lh: None, ..bodyw(12.5, 600.0) }, th.text))
}

pub fn kbds<M: Clone + 'static>(ui: &mut Ui<M>, scope: Id, gen: u64, parts: &[String]) -> Vec<El<M>> {
    let th = ui.th;
    let mut out = Vec::new();
    for (i, k) in parts.iter().enumerate() {
        if i > 0 {
            out.push(El::text("+", body(11.0), th.text3));
        }
        out.push(kbd(ui, scope, gen, i, k));
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PillKind {
    Ok,
    #[allow(dead_code)]
    Warn,
    Err,
    Idle,
}

pub fn pill<M: Clone + 'static>(th: &Theme, id: Id, kind: PillKind, label: &str, tip: Option<String>) -> El<M> {
    let (fg, bg) = match kind {
        PillKind::Ok => (th.ok, mix(th.ok, 0.12, TRANSPARENT)),
        PillKind::Warn => (th.warn, mix(th.warn, 0.12, TRANSPARENT)),
        PillKind::Err => (th.err, mix(th.err, 0.12, TRANSPARENT)),
        PillKind::Idle => (th.text3, th.surface2),
    };
    let mut e = El::new()
        .key(id)
        .row()
        .center()
        .gap(6.0)
        .h(24.0)
        .pad(0.0, 10.0, 0.0, 10.0)
        .shrink(0.0)
        .radius(12.0)
        .bg(bg)
        .hover()
        .child(El::new().wh(6.0, 6.0).shrink(0.0).radius(3.0).bg(fg))
        .child(El::text(label, bodyw(11.5, 600.0), fg));
    if let Some(t) = tip {
        e = e.tip(t);
    }
    e
}

/// Theme-aware background for the page (two radial glows over the base colour).
pub fn page_bg(p: &mut Pt, r: Rect, th: &Theme) {
    p.fill(RRect::new(r, 0.0), th.bg);
    let g = |cx: f32, cy: f32, rx: f32, ry: f32, c: Color| Paint::Radial {
        cx,
        cy,
        rx,
        ry,
        stops: vec![(0.0, c), (0.7, c.with_alpha(0.0))],
    };
    p.fill_paint(RRect::new(r, 0.0), g(-0.1 * r.w, -0.2 * r.h, 900.0, 520.0, th.glow_a));
    p.fill_paint(RRect::new(r, 0.0), g(1.1 * r.w, 1.2 * r.h, 700.0, 480.0, th.glow_b));
}
