//! A small retained-state, immediate-mode UI layer with CSS semantics where the web
//! version relied on them: flexbox/grid layout (taffy), `:hover`/`:active` chains,
//! transitions that retarget from the current value, FLIP on reorder, ghosts for
//! leaving elements, overflow scrolling with a classic scrollbar, ripples and tooltips.
//!
//! Each frame the app describes the whole UI as an `El` tree. Animation state lives
//! here, keyed by element id, so it survives the rebuild.

use super::anim::*;
use super::color::*;
use super::dl::*;
use super::text::{self, TextObj, TextStyle};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use taffy as tf;

pub type Id = u64;

pub fn hid<T: Hash>(t: T) -> Id {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    t.hash(&mut h);
    h.finish() | 1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Cursor {
    #[default]
    Default,
    Pointer,
    Grab,
    Grabbing,
}

/// One CSS box-shadow (no `inset` flag: outer and inner lists are kept apart).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Sh {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
}

pub const fn sh(x: f32, y: f32, blur: f32, spread: f32, color: Color) -> Sh {
    Sh { x, y, blur, spread, color }
}

impl Lerp for Sh {
    fn lerp(self, o: Sh, t: f32) -> Sh {
        Sh {
            x: self.x.lerp(o.x, t),
            y: self.y.lerp(o.y, t),
            blur: self.blur.lerp(o.blur, t),
            spread: self.spread.lerp(o.spread, t),
            color: self.color.lerp(o.color, t),
        }
    }
}

/// Up to three shadows, padded with `0 0 0 0 transparent` like CSS does when lists differ.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Shs(pub [Sh; 3]);

impl Shs {
    pub const NONE: Shs = Shs([Sh { x: 0.0, y: 0.0, blur: 0.0, spread: 0.0, color: TRANSPARENT }; 3]);
    pub fn of(list: &[Sh]) -> Shs {
        let mut s = Shs::NONE;
        for (i, x) in list.iter().take(3).enumerate() {
            s.0[i] = *x;
        }
        s
    }
}

impl Lerp for Shs {
    fn lerp(self, o: Shs, t: f32) -> Shs {
        Shs([self.0[0].lerp(o.0[0], t), self.0[1].lerp(o.0[1], t), self.0[2].lerp(o.0[2], t)])
    }
}

/// How a box paints itself (background and shadows).
#[derive(Clone, Copy, Debug, Default)]
pub struct Look {
    pub bg: Color,
    pub r: [f32; 4],
    /// outer shadows, first on top
    pub outer: Shs,
    /// inset shadows (never blurred in this UI), first on top
    pub inner: Shs,
}

pub type PaintFn = Box<dyn Fn(&mut Pt, Rect)>;

#[derive(Clone, Copy, Debug)]
pub struct Leave {
    pub dur: f32,
    pub ease: Ease,
    pub opacity: f32,
    pub scale: f32,
    pub tx: f32,
    pub ty: f32,
}

pub struct Act<M> {
    pub click: Option<M>,
    pub down: Option<M>,
    pub ctx: Option<M>,
    pub wheel: Option<M>,
    pub cursor: Cursor,
    pub tip: Option<String>,
    pub ripple: bool,
    /// Like `.no-hit`: clicks inside don't reach ancestors' click handlers, ripples or press styles.
    pub barrier: bool,
    pub focus: bool,
}

impl<M> Default for Act<M> {
    fn default() -> Self {
        Act {
            click: None,
            down: None,
            ctx: None,
            wheel: None,
            cursor: Cursor::Default,
            tip: None,
            ripple: false,
            barrier: false,
            focus: false,
        }
    }
}

impl<M: Clone> Clone for Act<M> {
    fn clone(&self) -> Self {
        Act {
            click: self.click.clone(),
            down: self.down.clone(),
            ctx: self.ctx.clone(),
            wheel: self.wheel.clone(),
            cursor: self.cursor,
            tip: self.tip.clone(),
            ripple: self.ripple,
            barrier: self.barrier,
            focus: self.focus,
        }
    }
}

pub struct Txt {
    pub s: String,
    pub st: TextStyle,
    pub color: Color,
}

pub struct El<M> {
    pub id: Id,
    pub s: tf::Style,
    pub text: Option<Txt>,
    pub look: Look,
    pub xf: Xf,
    pub opacity: f32,
    pub clip: bool,
    pub blur: f32,
    pub paint: Option<PaintFn>,
    pub over: Option<PaintFn>,
    pub act: Option<Box<Act<M>>>,
    pub kids: Vec<El<M>>,
    pub flip: Option<(f32, Ease)>,
    pub leave: Option<Leave>,
    pub scroll: bool,
    pub z: i32,
    pub nohit: bool,
    /// an inline SVG icon (name, filled): hit-tested as the browser does, see [`El::svg_hit`]
    pub svg: Option<(&'static str, bool)>,
    pub snap: bool,
    pub layer: bool,
    /// Draw this element over another picture (the old view during a view transition).
    pub plus: Option<Box<Group>>,
}

fn lpa(v: f32) -> tf::LengthPercentageAuto {
    tf::LengthPercentageAuto::length(v)
}
fn lp(v: f32) -> tf::LengthPercentage {
    tf::LengthPercentage::length(v)
}

#[allow(dead_code)] // the builder keeps its full CSS-like vocabulary
impl<M> El<M> {
    pub fn new() -> El<M> {
        El {
            id: 0,
            s: tf::Style { flex_shrink: 1.0, position: tf::Position::Relative, ..Default::default() },
            text: None,
            look: Look::default(),
            xf: Xf::default(),
            opacity: 1.0,
            clip: false,
            blur: 0.0,
            paint: None,
            over: None,
            act: None,
            kids: Vec::new(),
            flip: None,
            leave: None,
            scroll: false,
            z: 0,
            nohit: false,
            svg: None,
            snap: false,
            layer: false,
            plus: None,
        }
    }
    pub fn key(mut self, id: Id) -> Self {
        self.id = id;
        self
    }
    pub fn text(s: impl Into<String>, st: TextStyle, color: Color) -> El<M> {
        let mut e = El::new();
        let clip = st.ellipsis;
        e.text = Some(Txt { s: s.into(), st, color });
        if clip {
            e.s.overflow = tf::Point { x: tf::Overflow::Hidden, y: tf::Overflow::Visible };
            e.s.min_size.width = lpa(0.0);
        }
        e
    }
    /// A Lucide icon at `size` px (stroke 2 in the 24-unit viewBox).
    pub fn icon(name: &'static str, size: f32, color: Color) -> El<M> {
        El::new().wh(size, size).shrink(0.0).svg_hit(name, false).paint(move |p, r| {
            p.icon(name, 0.0, 0.0, r.w, color, 2.0);
        })
    }

    // ---- layout
    pub fn row(mut self) -> Self {
        self.s.display = tf::Display::Flex;
        self.s.flex_direction = tf::FlexDirection::Row;
        self
    }
    pub fn col(mut self) -> Self {
        self.s.display = tf::Display::Flex;
        self.s.flex_direction = tf::FlexDirection::Column;
        self
    }
    /// `display: block` children stacked; we model it as a stretched column.
    pub fn block(mut self) -> Self {
        self.s.display = tf::Display::Block;
        self
    }
    pub fn grid(mut self, cols: usize, gap_x: f32, gap_y: f32) -> Self {
        self.s.display = tf::Display::Grid;
        let col: tf::TrackSizingFunction =
            tf::style_helpers::minmax(tf::MinTrackSizingFunction::length(0.0), tf::style_helpers::fr(1.0));
        self.s.grid_template_columns = (0..cols.max(1)).map(|_| tf::GridTemplateComponent::Single(col)).collect();
        self.s.gap = tf::Size { width: lp(gap_x), height: lp(gap_y) };
        self
    }
    /// `grid-template-columns: repeat(auto-fill|auto-fit, minmax(min, 1fr))`
    pub fn grid_auto(mut self, min: f32, gap: f32, fit: bool) -> Self {
        self.s.display = tf::Display::Grid;
        let col: tf::TrackSizingFunction =
            tf::style_helpers::minmax(tf::MinTrackSizingFunction::length(min), tf::style_helpers::fr(1.0));
        let kind = if fit { tf::RepetitionCount::AutoFit } else { tf::RepetitionCount::AutoFill };
        self.s.grid_template_columns = vec![tf::style_helpers::repeat(kind, vec![col])];
        self.s.gap = tf::Size { width: lp(gap), height: lp(gap) };
        self
    }
    /// `flex-basis: 0`
    pub fn basis0(mut self) -> Self {
        self.s.flex_basis = tf::Dimension::length(0.0);
        self.s.min_size.height = lpa(0.0);
        self
    }
    pub fn over_old(mut self, g: Option<Group>) -> Self {
        self.plus = g.map(Box::new);
        self
    }
    pub fn gap(mut self, g: f32) -> Self {
        self.s.gap = tf::Size { width: lp(g), height: lp(g) };
        self
    }
    pub fn pad(mut self, t: f32, r: f32, b: f32, l: f32) -> Self {
        self.s.padding = tf::Rect { top: lp(t), right: lp(r), bottom: lp(b), left: lp(l) };
        self
    }
    pub fn pad2(self, v: f32, h: f32) -> Self {
        self.pad(v, h, v, h)
    }
    pub fn pad1(self, a: f32) -> Self {
        self.pad(a, a, a, a)
    }
    pub fn margin(mut self, t: f32, r: f32, b: f32, l: f32) -> Self {
        self.s.margin = tf::Rect { top: lpa(t), right: lpa(r), bottom: lpa(b), left: lpa(l) };
        self
    }
    pub fn mt(mut self, v: f32) -> Self {
        self.s.margin.top = lpa(v);
        self
    }
    pub fn mb(mut self, v: f32) -> Self {
        self.s.margin.bottom = lpa(v);
        self
    }
    pub fn ml(mut self, v: f32) -> Self {
        self.s.margin.left = lpa(v);
        self
    }
    pub fn mr(mut self, v: f32) -> Self {
        self.s.margin.right = lpa(v);
        self
    }
    pub fn ml_auto(mut self) -> Self {
        self.s.margin.left = tf::LengthPercentageAuto::auto();
        self
    }
    pub fn mx_auto(mut self) -> Self {
        self.s.margin.left = tf::LengthPercentageAuto::auto();
        self.s.margin.right = tf::LengthPercentageAuto::auto();
        self
    }
    pub fn w(mut self, v: f32) -> Self {
        self.s.size.width = tf::Dimension::length(v);
        self
    }
    pub fn h(mut self, v: f32) -> Self {
        self.s.size.height = tf::Dimension::length(v);
        self
    }
    pub fn wh(self, w: f32, h: f32) -> Self {
        self.w(w).h(h)
    }
    pub fn wpct(mut self, p: f32) -> Self {
        self.s.size.width = tf::Dimension::percent(p);
        self
    }
    pub fn hpct(mut self, p: f32) -> Self {
        self.s.size.height = tf::Dimension::percent(p);
        self
    }
    pub fn minw(mut self, v: f32) -> Self {
        self.s.min_size.width = lpa(v);
        self
    }
    pub fn minh(mut self, v: f32) -> Self {
        self.s.min_size.height = lpa(v);
        self
    }
    pub fn maxw(mut self, v: f32) -> Self {
        self.s.max_size.width = lpa(v);
        self
    }
    pub fn maxh(mut self, v: f32) -> Self {
        self.s.max_size.height = lpa(v);
        self
    }
    pub fn grow(mut self, g: f32) -> Self {
        self.s.flex_grow = g;
        self
    }
    pub fn shrink(mut self, g: f32) -> Self {
        self.s.flex_shrink = g;
        self
    }
    /// `flex: 1; min-width: 0`
    pub fn fill(mut self) -> Self {
        self.s.flex_grow = 1.0;
        self.s.flex_basis = tf::Dimension::length(0.0);
        self.s.min_size.width = lpa(0.0);
        self
    }
    pub fn wrap(mut self) -> Self {
        self.s.flex_wrap = tf::FlexWrap::Wrap;
        self
    }
    pub fn center(mut self) -> Self {
        self.s.align_items = tf::AlignItems::CENTER;
        self
    }
    pub fn items(mut self, a: tf::AlignItems) -> Self {
        self.s.align_items = a;
        self
    }
    pub fn self_align(mut self, a: tf::AlignSelf) -> Self {
        self.s.align_self = Some(a);
        self
    }
    pub fn justify(mut self, j: tf::JustifyContent) -> Self {
        self.s.justify_content = j;
        self
    }
    /// `display: grid; place-items: center` for a single child.
    pub fn place_center(mut self) -> Self {
        self.s.display = tf::Display::Flex;
        self.s.align_items = tf::AlignItems::CENTER;
        self.s.justify_content = tf::JustifyContent::CENTER;
        self
    }
    pub fn abs(mut self, l: Option<f32>, t: Option<f32>, r: Option<f32>, b: Option<f32>) -> Self {
        self.s.position = tf::Position::Absolute;
        let o = |v: Option<f32>| v.map(lpa).unwrap_or(tf::LengthPercentageAuto::auto());
        self.s.inset = tf::Rect { left: o(l), top: o(t), right: o(r), bottom: o(b) };
        self
    }
    pub fn hidden(mut self) -> Self {
        self.s.display = tf::Display::None;
        self
    }
    pub fn style(mut self, f: impl FnOnce(&mut tf::Style)) -> Self {
        f(&mut self.s);
        self
    }

    // ---- look
    pub fn bg(mut self, c: Color) -> Self {
        self.look.bg = c;
        self
    }
    pub fn radius(mut self, r: f32) -> Self {
        self.look.r = [r; 4];
        self
    }
    pub fn radii(mut self, r: [f32; 4]) -> Self {
        self.look.r = r;
        self
    }
    pub fn outer(mut self, s: Shs) -> Self {
        self.look.outer = s;
        self
    }
    pub fn inner(mut self, s: Shs) -> Self {
        self.look.inner = s;
        self
    }
    /// `box-shadow: inset 0 0 0 <w>px <c>`
    pub fn ring(mut self, c: Color, w: f32) -> Self {
        self.look.inner = Shs::of(&[sh(0.0, 0.0, 0.0, w, c)]);
        self
    }
    pub fn xf(mut self, x: Xf) -> Self {
        self.xf = x;
        self
    }
    pub fn op(mut self, o: f32) -> Self {
        self.opacity = o;
        self
    }
    pub fn clip(mut self) -> Self {
        self.clip = true;
        self.s.overflow = tf::Point { x: tf::Overflow::Hidden, y: tf::Overflow::Hidden };
        self
    }
    pub fn blur(mut self, b: f32) -> Self {
        self.blur = b;
        self
    }
    pub fn paint(mut self, f: impl Fn(&mut Pt, Rect) + 'static) -> Self {
        self.paint = Some(Box::new(f));
        self
    }
    pub fn over(mut self, f: impl Fn(&mut Pt, Rect) + 'static) -> Self {
        self.over = Some(Box::new(f));
        self
    }
    pub fn child(mut self, e: El<M>) -> Self {
        self.kids.push(e);
        self
    }
    pub fn kids(mut self, it: impl IntoIterator<Item = El<M>>) -> Self {
        self.kids.extend(it);
        self
    }
    pub fn opt(mut self, e: Option<El<M>>) -> Self {
        if let Some(e) = e {
            self.kids.push(e);
        }
        self
    }
    pub fn flip(mut self, dur: f32, ease: Ease) -> Self {
        self.flip = Some((dur, ease));
        self
    }
    pub fn leave(mut self, l: Leave) -> Self {
        self.leave = Some(l);
        self
    }
    pub fn scroll(mut self) -> Self {
        self.scroll = true;
        self.clip = true;
        self.s.overflow = tf::Point { x: tf::Overflow::Hidden, y: tf::Overflow::Scroll };
        self.s.scrollbar_width = 0.0;
        self.s.min_size.height = lpa(0.0);
        self
    }
    pub fn z(mut self, z: i32) -> Self {
        self.z = z;
        self
    }
    /// This box is an inline `<svg>` of the named icon drawn over its whole box. Like the
    /// browser, the box is an element of its own and the icon's shape (its fill if `filled`,
    /// and its stroke) is another inside it, so `pointerover` fires as the pointer crosses
    /// between them; a box without a key gets one from its nearest hit ancestor.
    pub fn svg_hit(mut self, name: &'static str, filled: bool) -> Self {
        self.svg = Some((name, filled));
        self
    }
    pub fn nohit(mut self) -> Self {
        self.nohit = true;
        self
    }
    pub fn nohit_if(mut self, b: bool) -> Self {
        self.nohit |= b;
        self
    }
    pub fn snap(mut self) -> Self {
        self.snap = true;
        self
    }
    /// The element is its own composited layer in the reference (it has a backdrop-filter).
    pub fn layer(mut self) -> Self {
        self.layer = true;
        self
    }
    fn act_mut(&mut self) -> &mut Act<M> {
        self.act.get_or_insert_with(|| Box::new(Act::default()))
    }
    pub fn on_click(mut self, m: M) -> Self {
        let a = self.act_mut();
        a.click = Some(m);
        if a.cursor == Cursor::Default {
            a.cursor = Cursor::Pointer;
        }
        self
    }
    pub fn on_down(mut self, m: M) -> Self {
        self.act_mut().down = Some(m);
        self
    }
    pub fn on_ctx(mut self, m: M) -> Self {
        self.act_mut().ctx = Some(m);
        self
    }
    pub fn on_wheel(mut self, m: M) -> Self {
        self.act_mut().wheel = Some(m);
        self
    }
    pub fn cursor(mut self, c: Cursor) -> Self {
        self.act_mut().cursor = c;
        self
    }
    pub fn tip(mut self, t: impl Into<String>) -> Self {
        self.act_mut().tip = Some(t.into());
        self
    }
    pub fn tip_opt(self, t: Option<String>) -> Self {
        match t {
            Some(t) => self.tip(t),
            None => self,
        }
    }
    pub fn ripple(mut self) -> Self {
        self.act_mut().ripple = true;
        self
    }
    pub fn barrier(mut self) -> Self {
        self.act_mut().barrier = true;
        self
    }
    pub fn focusable(mut self) -> Self {
        self.act_mut().focus = true;
        self
    }
    /// Hit-testable (for :hover) without any handler.
    pub fn hover(mut self) -> Self {
        self.act_mut();
        self
    }
}

impl<M> Default for El<M> {
    fn default() -> Self {
        El::new()
    }
}

// --------------------------------------------------------------------------- painter

/// Builds display-list commands in an element's local coordinates.
pub struct Pt {
    pub items: Vec<Cmd>,
}

impl Pt {
    pub fn new() -> Pt {
        Pt { items: Vec::new() }
    }
    pub fn fill(&mut self, rr: RRect, c: Color) {
        if !c.is_clear() {
            self.items.push(Cmd::Fill(rr, Paint::Solid(c)));
        }
    }
    pub fn fill_paint(&mut self, rr: RRect, p: Paint) {
        self.items.push(Cmd::Fill(rr, p));
    }
    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, c: Color) {
        if !c.is_clear() && r > 0.0 {
            self.items.push(Cmd::Ellipse { cx, cy, rx: r, ry: r, paint: Paint::Solid(c) });
        }
    }
    pub fn outer(&mut self, rr: RRect, s: &Shs) {
        for x in s.0.iter().rev() {
            if x.color.is_clear() {
                continue;
            }
            self.items.push(Cmd::Shadow {
                shape: rr.spread(x.spread).offset(x.x, x.y),
                blur: x.blur,
                color: x.color,
                clip_out: rr,
            });
        }
    }
    pub fn inner(&mut self, rr: RRect, s: &Shs) {
        for x in s.0.iter().rev() {
            if x.color.is_clear() || (x.spread <= 0.0 && x.x == 0.0 && x.y == 0.0) {
                continue;
            }
            self.items.push(Cmd::Inset { rr, hole: rr.spread(-x.spread).offset(x.x, x.y), color: x.color });
        }
    }
    pub fn look(&mut self, r: Rect, l: &Look) {
        let rr = RRect { rect: r, r: l.r };
        self.outer(rr, &l.outer);
        self.fill(rr, l.bg);
        self.inner(rr, &l.inner);
    }
    pub fn icon(&mut self, name: &'static str, x: f32, y: f32, size: f32, color: Color, stroke: f32) {
        self.items.push(Cmd::Icon { name, x, y, size, color, stroke, fill: None, dash: None });
    }
    #[allow(clippy::too_many_arguments)]
    pub fn icon_fill(&mut self, name: &'static str, x: f32, y: f32, size: f32, color: Color, stroke: f32, fill: Color) {
        self.items.push(Cmd::Icon { name, x, y, size, color, stroke, fill: Some(fill), dash: None });
    }
    #[allow(clippy::too_many_arguments)]
    pub fn icon_dash(
        &mut self,
        name: &'static str,
        x: f32,
        y: f32,
        size: f32,
        color: Color,
        stroke: f32,
        dash: (f32, f32),
    ) {
        self.items.push(Cmd::Icon { name, x, y, size, color, stroke, fill: None, dash: Some(dash) });
    }
    pub fn text(&mut self, t: Rc<TextObj>, x: f32, y: f32, color: Color) {
        self.items.push(Cmd::Text { text: t, x, y, color });
    }
    pub fn group(&mut self, tf: Affine, opacity: f32, clip: Option<RRect>, f: impl FnOnce(&mut Pt)) {
        let mut p = Pt::new();
        f(&mut p);
        if !p.items.is_empty() {
            self.items.push(Cmd::Group(Box::new(Group {
                tf,
                opacity,
                clip,
                blur: 0.0,
                items: p.items,
                layer: false,
                moving: false,
                origin: (0.0, 0.0),
            })));
        }
    }
    /// A group whose transform is animating (Chromium composites it: see `Group::moving`).
    /// A group whose transform may be animating; `origin` is the static part of `tf` (the
    /// box's position without its animation), where its contents snap. See [`Group::origin`].
    pub fn moving_group(
        &mut self,
        tf: Affine,
        origin: (f32, f32),
        opacity: f32,
        moving: bool,
        f: impl FnOnce(&mut Pt),
    ) {
        let mut p = Pt::new();
        f(&mut p);
        if !p.items.is_empty() {
            self.items.push(Cmd::Group(Box::new(Group {
                tf,
                opacity,
                items: p.items,
                moving,
                origin,
                ..Default::default()
            })));
        }
    }
    pub fn raw(&mut self, c: Cmd) {
        self.items.push(c);
    }
}

impl Default for Pt {
    fn default() -> Self {
        Pt::new()
    }
}

// --------------------------------------------------------------------------- state

#[derive(Clone, Copy, Debug, Default)]
pub struct Ev {
    /// pointer in window DIPs
    pub x: f32,
    pub y: f32,
    /// the handling element's layout box in window DIPs (untransformed)
    pub rect: Rect,
    pub wheel: f32,
    #[allow(dead_code)]
    pub button: u8,
}

struct HitEntry<M> {
    id: Id,
    parent: Option<usize>,
    inv: Affine,
    local: Rect,
    /// border-radius of the box, for hit-testing its rounded shape
    r: [f32; 4],
    /// an SVG icon's shape (name, filled), drawn over the whole box
    shape: Option<(&'static str, bool)>,
    clip: Rect,
    act: Option<Act<M>>,
    scroll: bool,
}

struct Flip {
    dx: f32,
    dy: f32,
    t0: f64,
    dur: f32,
    ease: Ease,
}

impl Flip {
    fn offset(&self, now: f64) -> Option<(f32, f32)> {
        let p = ((now - self.t0) as f32 / self.dur).clamp(0.0, 1.0);
        if p >= 1.0 {
            return None;
        }
        let k = 1.0 - self.ease.at(p);
        Some((self.dx * k, self.dy * k))
    }
}

struct Seen {
    first: f64,
    frame: u64,
    /// layout position (no transforms, no scroll), window DIPs
    pos: (f32, f32),
    rect: Rect,
    flip: Option<Flip>,
    /// the transform last frame, and the frame it last changed on
    xf: Xf,
    xf_frame: u64,
    /// when `xf` last changed
    xf_t: f64,
}

struct Ghost {
    parent: Id,
    group: Group,
    w: f32,
    h: f32,
    t0: f64,
    leave: Leave,
}

struct Snap {
    group: Group,
    parent: Id,
    w: f32,
    h: f32,
}

#[derive(Default)]
struct ScrollSt {
    y: f32,
    from: f32,
    to: f32,
    t0: f64,
    /// the running smooth scroll's length and curve (Chromium's wheel curve, see `scroll_to`)
    dur: f32,
    ease: Option<Ease>,
    max: f32,
    view_h: f32,
    content_h: f32,
    reserve: bool,
    /// window-space box of the scroll container, for the scrollbar
    rect: Rect,
    thumb_hover: bool,
}

struct Ripple {
    host: Id,
    x: f32,
    y: f32,
    t0: f64,
}

#[derive(Default)]
struct Tip {
    for_id: Id,
    text: String,
    since: f64,
    shown: bool,
    x: f32,
    y: f32,
    /// the box width, fixed when shown
    w: f32,
}

struct Slot<T: Lerp> {
    tw: Tween<T>,
    frame: u64,
}

pub struct Ui<M> {
    pub now: f64,
    pub frame: u64,
    pub w: f32,
    pub h: f32,
    pub th: super::theme::Theme,
    pub reduced: bool,
    /// a hash of every box's layout (before transforms, after scrolling) last frame
    layout_sig: u64,
    /// the innermost element under the pointer: a change is a `pointerover`
    over_inner: Id,
    f: HashMap<(Id, &'static str), Slot<f32>>,
    c: HashMap<(Id, &'static str), Slot<Color>>,
    s: HashMap<(Id, &'static str), Slot<Shs>>,
    trig: HashMap<(Id, &'static str), f64>,
    seen: HashMap<Id, Seen>,
    snaps: HashMap<Id, Snap>,
    leave_specs: HashMap<Id, Leave>,
    ghosts: Vec<Ghost>,
    hits: Vec<HitEntry<M>>,
    hover: Vec<Id>,
    pressed: Vec<Id>,
    press_barrier_at: usize,
    /// a right-button release clears `:active` on Chromium's next update, not at once
    release_at: Option<f64>,
    pub mouse: Option<(f32, f32)>,
    pub buttons: u8,
    scrolls: HashMap<Id, ScrollSt>,
    scroll_drag: Option<(Id, f32, f32)>,
    ripples: Vec<Ripple>,
    tip: Tip,
    tip_op: Tween<f32>,
    tip_ty: Tween<f32>,
    tip_sc: Tween<f32>,
    flip_armed: bool,
    pub msgs: Vec<(M, Ev)>,
    pub cursor: Cursor,
    pub cursor_override: Option<Cursor>,
    pub focus: Option<Id>,
    pub focus_visible: bool,
    focusables: Vec<Id>,
    busy: bool,
    /// suppress tooltips (while dragging)
    pub no_tips: bool,
}

pub struct Frame {
    pub root: Group,
    pub busy: bool,
}

impl<M: Clone + 'static> Ui<M> {
    pub fn new(th: super::theme::Theme) -> Ui<M> {
        Ui {
            now: 0.0,
            frame: 0,
            w: 0.0,
            h: 0.0,
            th,
            reduced: false,
            layout_sig: 0,
            over_inner: 0,
            f: HashMap::new(),
            c: HashMap::new(),
            s: HashMap::new(),
            trig: HashMap::new(),
            seen: HashMap::new(),
            snaps: HashMap::new(),
            leave_specs: HashMap::new(),
            ghosts: Vec::new(),
            hits: Vec::new(),
            hover: Vec::new(),
            pressed: Vec::new(),
            press_barrier_at: usize::MAX,
            release_at: None,
            mouse: None,
            buttons: 0,
            scrolls: HashMap::new(),
            scroll_drag: None,
            ripples: Vec::new(),
            tip: Tip::default(),
            tip_op: Tween::settled(0.0),
            tip_ty: Tween::settled(4.0),
            tip_sc: Tween::settled(0.96),
            flip_armed: false,
            msgs: Vec::new(),
            cursor: Cursor::Default,
            cursor_override: None,
            focus: None,
            focus_visible: false,
            focusables: Vec::new(),
            busy: false,
            no_tips: false,
        }
    }

    // ---------------------------------------------------------------- queries for the builder

    /// When a deferred `:active` release is due (needs a frame then).
    pub fn release_due(&self) -> Option<f64> {
        self.release_at
    }
    pub fn hov(&self, id: Id) -> bool {
        self.hover.contains(&id)
    }
    /// CSS `:active` (pressed somewhere inside, until release).
    pub fn down(&self, id: Id) -> bool {
        self.pressed.contains(&id)
    }
    /// `:active` without the press starting inside a `.no-hit` barrier below `id`.
    pub fn down_direct(&self, id: Id) -> bool {
        match self.pressed.iter().position(|x| *x == id) {
            Some(i) => i < self.press_barrier_at || self.press_barrier_at == usize::MAX,
            None => false,
        }
    }
    pub fn focused_visible(&self, id: Id) -> bool {
        self.focus_visible && self.focus == Some(id)
    }
    pub fn rect(&self, id: Id) -> Option<Rect> {
        self.seen.get(&id).map(|s| s.rect)
    }
    /// Seconds since this id was first laid out (0 for a new element).
    pub fn age(&self, id: Id) -> f32 {
        self.seen.get(&id).map_or(0.0, |s| (self.now - s.first) as f32)
    }
    pub fn is_new(&self, id: Id) -> bool {
        !self.seen.contains_key(&id)
    }
    pub fn mark_busy(&mut self) {
        self.busy = true;
    }
    /// Arm FLIP for the next layout: moved elements animate from where they were.
    pub fn arm_flip(&mut self) {
        self.flip_armed = true;
    }
    /// Start a one-shot keyframe animation.
    pub fn trigger(&mut self, id: Id, slot: &'static str) {
        self.trig.insert((id, slot), self.now);
        self.busy = true;
    }
    /// Seconds since `trigger`, while younger than `dur`.
    pub fn since(&mut self, id: Id, slot: &'static str, dur: f32) -> Option<f32> {
        let t = *self.trig.get(&(id, slot))?;
        let age = (self.now - t) as f32;
        if age < dur {
            self.busy = true;
            Some(age)
        } else {
            self.trig.remove(&(id, slot));
            None
        }
    }
    pub fn snapshot(&self, id: Id) -> Option<Group> {
        self.snaps.get(&id).map(|s| s.group.clone())
    }
    /// Keyframe animation progress for an element that animates on creation (fill: both).
    pub fn enter(&mut self, id: Id, dur: f32, delay: f32) -> f32 {
        let age = self.age(id);
        let p = anim_progress(age, dur, delay);
        if p < 1.0 {
            self.busy = true;
        }
        p
    }

    /// Entrance progress measured on a shared clock (`age` seconds since it started).
    pub fn enter_at(&mut self, age: f32, dur: f32, delay: f32) -> f32 {
        let p = anim_progress(age, dur, delay);
        if p < 1.0 {
            self.busy = true;
        }
        p
    }
    /// A transitioned number (CSS transition on one property).
    pub fn f(&mut self, id: Id, slot: &'static str, target: f32, dur: f32, ease: Ease) -> f32 {
        self.fd(id, slot, target, dur, 0.0, ease)
    }
    pub fn fd(&mut self, id: Id, slot: &'static str, target: f32, dur: f32, delay: f32, ease: Ease) -> f32 {
        let (now, frame, reduced) = (self.now, self.frame, self.reduced);
        let s = self.f.entry((id, slot)).or_insert_with(|| Slot { tw: Tween::settled(target), frame });
        s.frame = frame;
        s.tw.set(target, now, if reduced { 0.0 } else { dur }, delay, ease);
        if s.tw.running(now) {
            self.busy = true;
        }
        s.tw.value(now)
    }
    pub fn c(&mut self, id: Id, slot: &'static str, target: Color, dur: f32, ease: Ease) -> Color {
        let (now, frame, reduced) = (self.now, self.frame, self.reduced);
        let s = self.c.entry((id, slot)).or_insert_with(|| Slot { tw: Tween::settled(target), frame });
        s.frame = frame;
        s.tw.set(target, now, if reduced { 0.0 } else { dur }, 0.0, ease);
        if s.tw.running(now) {
            self.busy = true;
        }
        s.tw.value(now)
    }
    pub fn sh(&mut self, id: Id, slot: &'static str, target: Shs, dur: f32, ease: Ease) -> Shs {
        let (now, frame, reduced) = (self.now, self.frame, self.reduced);
        let s = self.s.entry((id, slot)).or_insert_with(|| Slot { tw: Tween::settled(target), frame });
        s.frame = frame;
        s.tw.set(target, now, if reduced { 0.0 } else { dur }, 0.0, ease);
        if s.tw.running(now) {
            self.busy = true;
        }
        s.tw.value(now)
    }
    /// Jump a transitioned value without animating (like setting `transition: none` first).
    #[allow(dead_code)]
    /// Like [`Ui::f`], but a slot seen for the first time starts at `initial`: an element whose
    /// first style is changed right after it is created, so that it transitions in.
    pub fn f_from(&mut self, id: Id, slot: &'static str, initial: f32, target: f32, dur: f32, ease: Ease) -> f32 {
        self.fd_from(id, slot, initial, target, dur, 0.0, ease)
    }
    /// [`Ui::f_from`] with a delay.
    #[allow(clippy::too_many_arguments)]
    pub fn fd_from(
        &mut self,
        id: Id,
        slot: &'static str,
        initial: f32,
        target: f32,
        dur: f32,
        delay: f32,
        ease: Ease,
    ) -> f32 {
        if !self.f.contains_key(&(id, slot)) {
            self.jump_f(id, slot, initial);
        }
        self.fd(id, slot, target, dur, delay, ease)
    }
    /// Seconds since `on` last became true (an animation that runs while a class is set),
    /// or None while it is false.
    pub fn held(&mut self, id: Id, slot: &'static str, on: bool) -> Option<f32> {
        if !on {
            self.trig.remove(&(id, slot));
            return None;
        }
        let t = *self.trig.entry((id, slot)).or_insert(self.now);
        Some((self.now - t) as f32)
    }
    pub fn jump_f(&mut self, id: Id, slot: &'static str, v: f32) {
        let frame = self.frame;
        self.f.insert((id, slot), Slot { tw: Tween::settled(v), frame });
    }
    pub fn scroll_y(&self, id: Id) -> f32 {
        self.scrolls.get(&id).map_or(0.0, |s| s.y)
    }
    pub fn scroll_to(&mut self, id: Id, y: f32, smooth: bool) {
        let now = self.now;
        let s = self.scrolls.entry(id).or_default();
        let y = y.clamp(0.0, s.max.max(0.0));
        if smooth {
            // Chromium's mouse-wheel ScrollOffsetAnimationCurve (cc/animation): kInverseDelta
            // duration, (14 - |d|/60) frames clamped to 6..12 at 60 Hz, eased (.42, 0, .58, 1).
            // A retarget mid-flight keeps the current velocity: the new curve starts at that
            // slope and lasts no longer than 2.5x the time the velocity needs for the distance.
            let seg = |d: f32| (14.0 - d.abs() / 60.0).clamp(6.0, 12.0) / 60.0;
            let d = y - s.y;
            let mut dur = seg(d);
            let mut ease = EASE_IN_OUT;
            if let Some(e) = s.ease.filter(|_| (s.y - s.to).abs() > 0.01 && s.dur > 0.0) {
                let p = ((now - s.t0) as f32 / s.dur).clamp(0.0, 1.0);
                let h = 1e-3;
                let slope = (e.at((p + h).min(1.0)) - e.at((p - h).max(0.0))) / ((p + h).min(1.0) - (p - h).max(0.0));
                let v = slope * (s.to - s.from).abs() / s.dur;
                if v > 0.0 && d.abs() > 0.01 && (s.to - s.from).signum() == d.signum() {
                    dur = dur.min(d.abs() / v * 2.5);
                    let k = (v * dur / d.abs()).clamp(-1000.0, 1000.0);
                    ease = Ease(EASE_IN_OUT.0, EASE_IN_OUT.0 * k, EASE_IN_OUT.2, EASE_IN_OUT.3);
                }
            }
            s.from = s.y;
            s.to = y;
            s.t0 = now;
            s.dur = dur;
            s.ease = Some(ease);
        } else {
            s.y = y;
            s.from = y;
            s.to = y;
        }
        self.busy = true;
    }
    pub fn scroll_view(&self, id: Id) -> Option<(Rect, f32, f32)> {
        self.scrolls.get(&id).map(|s| (s.rect, s.y, s.max))
    }

    // ---------------------------------------------------------------- input

    fn hit_chain(&self, x: f32, y: f32) -> Vec<usize> {
        for i in (0..self.hits.len()).rev() {
            let h = &self.hits[i];
            if !h.clip.contains(x, y) {
                continue;
            }
            let (lx, ly) = h.inv.apply(x, y);
            let on_shape = |(name, filled): (&'static str, bool)| {
                let k = 24.0 / h.local.w.max(1e-3);
                super::gfx::icon_contains(name, (lx - h.local.x) * k, (ly - h.local.y) * k, 2.0, filled)
            };
            if (RRect { rect: h.local, r: h.r }).contains(lx, ly) && h.shape.is_none_or(on_shape) {
                let mut chain = vec![i];
                let mut p = h.parent;
                while let Some(j) = p {
                    chain.push(j);
                    p = self.hits[j].parent;
                }
                return chain;
            }
        }
        Vec::new()
    }

    fn refresh_hover(&mut self) {
        let chain = match self.mouse {
            Some((x, y)) => self.hit_chain(x, y),
            None => Vec::new(),
        };
        self.hover = chain.iter().map(|i| self.hits[*i].id).collect();
        let mut cur = Cursor::Default;
        for i in &chain {
            if let Some(a) = &self.hits[*i].act {
                if a.cursor != Cursor::Default {
                    cur = a.cursor;
                    break;
                }
            }
        }
        // Scrollbar thumbs.
        for s in self.scrolls.values_mut() {
            s.thumb_hover = false;
        }
        if let Some((x, y)) = self.mouse {
            if let Some(id) = self.scrollbar_at(x, y) {
                if let Some(s) = self.scrolls.get_mut(&id) {
                    s.thumb_hover = Self::thumb(s).contains(x, y);
                }
                cur = Cursor::Default;
            }
        }
        self.cursor = self.cursor_override.unwrap_or(cur);
        // Tooltip target: closest [data-tip] in the hover chain.
        let target = chain.iter().find_map(|i| {
            let h = &self.hits[*i];
            h.act.as_ref().and_then(|a| a.tip.as_ref()).map(|t| (h.id, t.clone(), *i))
        });
        let tid = target.as_ref().map_or(0, |t| t.0);
        // The reference arms a tooltip on `pointerover`, which fires only when the innermost
        // element under the pointer changes: after a click dismisses one, it stays away until
        // the pointer crosses into another element, even if the page re-renders under it.
        let inner = chain.first().map_or(0, |i| self.hits[*i].id);
        let over = inner != self.over_inner;
        self.over_inner = inner;
        if self.no_tips {
            if self.tip.shown {
                self.hide_tip();
            }
            self.tip.for_id = 0;
            return;
        }
        if over && tid != self.tip.for_id {
            self.tip.for_id = tid;
            self.tip.since = self.now;
            if self.tip.shown {
                self.hide_tip();
            }
            if let Some((_, t, _)) = target {
                self.tip.text = t;
            }
        } else if let Some((_, t, _)) = target {
            // Text may change while hovered (e.g. Mute/Unmute); takes effect next show.
            if !self.tip.shown {
                self.tip.text = t;
            }
        }
    }

    fn hide_tip(&mut self) {
        self.tip.shown = false;
        let now = self.now;
        self.tip_op.set(0.0, now, 0.15, 0.0, EASE);
        self.tip_ty.set(4.0, now, 0.25, 0.0, SPRING);
        self.tip_sc.set(0.96, now, 0.25, 0.0, SPRING);
        self.busy = true;
    }

    pub fn dismiss_tip(&mut self) {
        if self.tip.shown {
            self.hide_tip();
        }
        self.tip.for_id = 0;
    }

    fn scrollbar_at(&self, x: f32, y: f32) -> Option<Id> {
        self.scrolls
            .iter()
            .find(|(_, s)| {
                s.reserve && s.max > 0.0 && Rect::new(s.rect.r() - 10.0, s.rect.y, 10.0, s.rect.h).contains(x, y)
            })
            .map(|(id, _)| *id)
    }

    fn thumb(s: &ScrollSt) -> Rect {
        let h = s.rect.h;
        let len = (h * h / s.content_h.max(1.0)).max(32.0).min(h);
        let pos = if s.max > 0.0 { s.y / s.max * (h - len) } else { 0.0 };
        Rect::new(s.rect.r() - 10.0, s.rect.y + pos, 10.0, len)
    }

    pub fn pointer_move(&mut self, x: f32, y: f32) {
        self.mouse = Some((x, y));
        if let Some((id, grab_y, start)) = self.scroll_drag {
            if let Some(s) = self.scrolls.get_mut(&id) {
                let len = Self::thumb(s).h;
                let track = (s.rect.h - len).max(1.0);
                let ny = (start + (y - grab_y) * s.max / track).clamp(0.0, s.max);
                s.y = ny;
                s.from = ny;
                s.to = ny;
            }
        }
        self.refresh_hover();
    }

    pub fn pointer_leave(&mut self) {
        self.mouse = None;
        self.refresh_hover();
    }

    pub fn pointer_down(&mut self, x: f32, y: f32, button: u8) {
        self.mouse = Some((x, y));
        self.buttons |= 1 << button;
        self.dismiss_tip();
        if button == 0 {
            if let Some(id) = self.scrollbar_at(x, y) {
                let s = &self.scrolls[&id];
                let th = Self::thumb(s);
                if th.contains(x, y) {
                    self.scroll_drag = Some((id, y, s.y));
                } else {
                    // Page towards the click.
                    let dir = if y < th.y { -1.0 } else { 1.0 };
                    let to = s.to + dir * s.rect.h * 0.875;
                    self.scroll_to(id, to, true);
                }
                return;
            }
        }
        let chain = self.hit_chain(x, y);
        if button == 0 || button == 2 {
            // any button makes the chain `:active`
            self.release_at = None;
            self.pressed = chain.iter().map(|i| self.hits[*i].id).collect();
            self.press_barrier_at = chain
                .iter()
                .position(|i| self.hits[*i].act.as_ref().is_some_and(|a| a.barrier))
                .map_or(usize::MAX, |p| p + 1);
        }
        if button == 0 {
            // Focus moves to the closest focusable (mouse focus is not "visible").
            let f =
                chain.iter().find(|i| self.hits[**i].act.as_ref().is_some_and(|a| a.focus)).map(|i| self.hits[*i].id);
            self.focus = f;
            self.focus_visible = false;
            // Ripple on the closest host, unless the press began inside a barrier below it.
            for (k, i) in chain.iter().enumerate() {
                let h = &self.hits[*i];
                if let Some(a) = &h.act {
                    if a.barrier {
                        break;
                    }
                    if a.ripple {
                        if !self.reduced {
                            let r = self.seen.get(&h.id).map(|s| s.rect).unwrap_or_default();
                            let _ = k;
                            self.ripples.push(Ripple { host: h.id, x: x - r.x, y: y - r.y, t0: self.now });
                        }
                        break;
                    }
                }
            }
        }
        // pointerdown handlers
        for i in &chain {
            let h = &self.hits[*i];
            if let Some(a) = &h.act {
                let m = if button == 0 { a.down.clone() } else { None };
                if let Some(m) = m {
                    let rect = self.seen.get(&h.id).map(|s| s.rect).unwrap_or_default();
                    self.msgs.push((m, Ev { x, y, rect, wheel: 0.0, button }));
                    break;
                }
            }
        }
        if button == 2 {
            for i in &chain {
                let h = &self.hits[*i];
                if let Some(m) = h.act.as_ref().and_then(|a| a.ctx.clone()) {
                    let rect = self.seen.get(&h.id).map(|s| s.rect).unwrap_or_default();
                    self.msgs.push((m, Ev { x, y, rect, wheel: 0.0, button }));
                    break;
                }
            }
        }
        self.busy = true;
    }

    pub fn pointer_up(&mut self, x: f32, y: f32, button: u8) {
        self.mouse = Some((x, y));
        self.buttons &= !(1 << button);
        if self.scroll_drag.take().is_some() {
            self.refresh_hover();
            return;
        }
        if button == 0 && !self.pressed.is_empty() {
            let up: Vec<Id> = self.hit_chain(x, y).iter().map(|i| self.hits[*i].id).collect();
            // click goes to the deepest common ancestor of the down and up targets
            let common = self.pressed.iter().find(|id| up.contains(id)).copied();
            if let Some(c) = common {
                let start = up.iter().position(|i| *i == c).unwrap();
                let chain_idx = self.hit_chain(x, y);
                for i in &chain_idx[start..] {
                    let h = &self.hits[*i];
                    if let Some(a) = &h.act {
                        if let Some(m) = a.click.clone() {
                            let rect = self.seen.get(&h.id).map(|s| s.rect).unwrap_or_default();
                            self.msgs.push((m, Ev { x, y, rect, wheel: 0.0, button }));
                            break;
                        }
                        if a.barrier {
                            break;
                        }
                    }
                }
            }
            self.pressed.clear();
            self.press_barrier_at = usize::MAX;
        }
        if button == 2 && !self.pressed.is_empty() {
            self.release_at = Some(self.now + 0.008);
        }
        self.refresh_hover();
        self.busy = true;
    }

    /// Mouse wheel (positive = towards the user = scroll down), in notches.
    pub fn wheel(&mut self, x: f32, y: f32, notches: f32) {
        self.dismiss_tip();
        let chain = self.hit_chain(x, y);
        for i in &chain {
            let h = &self.hits[*i];
            if let Some(m) = h.act.as_ref().and_then(|a| a.wheel.clone()) {
                let rect = self.seen.get(&h.id).map(|s| s.rect).unwrap_or_default();
                self.msgs.push((m, Ev { x, y, rect, wheel: notches, button: 0 }));
                return;
            }
            if h.scroll {
                let id = h.id;
                if let Some(s) = self.scrolls.get(&id) {
                    if s.max > 0.0 {
                        let to = (s.to + notches * 100.0).clamp(0.0, s.max);
                        if (to - s.to).abs() > 0.01 {
                            self.scroll_to(id, to, true);
                            return;
                        }
                    }
                }
            }
        }
    }

    /// Tab focus traversal.
    pub fn tab(&mut self, back: bool) {
        if self.focusables.is_empty() {
            return;
        }
        let n = self.focusables.len();
        let i = self.focus.and_then(|f| self.focusables.iter().position(|x| *x == f));
        let next = match (i, back) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        self.focus = Some(self.focusables[next]);
        self.focus_visible = true;
        self.busy = true;
    }

    /// Activate the focused element (Enter/Space).
    pub fn activate_focus(&mut self) -> bool {
        let Some(f) = self.focus else { return false };
        let Some(h) = self.hits.iter().find(|h| h.id == f) else { return false };
        if let Some(m) = h.act.as_ref().and_then(|a| a.click.clone()) {
            let rect = self.seen.get(&f).map(|s| s.rect).unwrap_or_default();
            self.msgs.push((m, Ev { x: rect.cx(), y: rect.cy(), rect, wheel: 0.0, button: 0 }));
            return true;
        }
        false
    }

    pub fn take_msgs(&mut self) -> Vec<(M, Ev)> {
        std::mem::take(&mut self.msgs)
    }

    // ---------------------------------------------------------------- frame

    pub fn frame(&mut self, root: El<M>, overlay: impl FnOnce(&mut Ui<M>, &mut Pt)) -> Frame {
        self.frame += 1;
        if let Some(t) = self.release_at {
            if self.now >= t - 1e-9 {
                self.release_at = None;
                self.pressed.clear();
                self.press_barrier_at = usize::MAX;
            } else {
                self.busy = true;
            }
        }
        self.busy = false;
        text::sweep();
        // Scroll animation (the curve `scroll_to` chose).
        let now = self.now;
        for s in self.scrolls.values_mut() {
            if (s.y - s.to).abs() > 0.01 {
                let p = if s.dur > 0.0 { ((now - s.t0) as f32 / s.dur).clamp(0.0, 1.0) } else { 1.0 };
                s.y = s.from + (s.to - s.from) * s.ease.unwrap_or(EASE_IN_OUT).at(p);
                if p >= 1.0 {
                    s.y = s.to;
                }
                self.busy = true;
            }
        }

        // ---- layout
        let mut tree: tf::TaffyTree<usize> = tf::TaffyTree::new();
        // Chromium lays out in 1/64 px LayoutUnits and snaps only when it paints (gfx `snap`);
        // taffy's whole-pixel layout rounding would move boxes by up to half a pixel
        tree.disable_rounding();
        let mut flat: Vec<*const El<M>> = Vec::new();
        let mut scroll_nodes: Vec<(tf::NodeId, Id)> = Vec::new();
        let root_node = build_tree(&mut tree, &root, &mut flat, &mut scroll_nodes, &self.scrolls);
        let avail =
            tf::Size { width: tf::AvailableSpace::Definite(self.w), height: tf::AvailableSpace::Definite(self.h) };
        for pass in 0..3 {
            compute(&mut tree, root_node, avail, &flat);
            // overflow:auto — reserve a 10px scrollbar only when the content overflows
            let mut changed = false;
            for (node, id) in &scroll_nodes {
                let l = *tree.layout(*node).unwrap();
                let ch = content_bottom(&tree, *node);
                let over = ch > l.size.height + 0.5;
                let st = self.scrolls.entry(*id).or_default();
                st.view_h = l.size.height;
                st.content_h = ch;
                st.max = (ch - l.size.height).max(0.0);
                if over != st.reserve && pass < 2 {
                    st.reserve = over;
                    let mut s = tree.style(*node).unwrap().clone();
                    s.scrollbar_width = if over { 10.0 } else { 0.0 };
                    tree.set_style(*node, s).unwrap();
                    changed = true;
                }
                if st.y > st.max {
                    st.y = st.max;
                    st.to = st.to.min(st.max);
                    st.from = st.from.min(st.max);
                }
            }
            if !changed {
                break;
            }
        }

        // ---- paint
        let mut hits = Vec::new();
        let mut focusables = Vec::new();
        let mut cx = PaintCx {
            ui: self,
            tree: &tree,
            hits: &mut hits,
            focusables: &mut focusables,
            painted: HashSet::new(),
            sig: 0,
        };
        let mut pt = Pt::new();
        cx.paint(
            &root,
            root_node,
            &mut pt,
            (0.0, 0.0),
            Affine::ID,
            Rect::new(-1e6, -1e6, 2e6, 2e6),
            None,
            (0.0, 0.0),
            0,
        );
        let painted = std::mem::take(&mut cx.painted);
        let sig = cx.sig;
        drop(cx);
        self.hits = hits;
        self.focusables = focusables;
        self.flip_armed = false;

        // ---- forget elements that disappeared; leaving ones become ghosts
        let frame = self.frame;
        let gone: Vec<Id> = self.seen.iter().filter(|(_, s)| s.frame != frame).map(|(id, _)| *id).collect();
        for id in gone {
            self.seen.remove(&id);
            if let Some(sn) = self.snaps.remove(&id) {
                if let Some(l) = self.leave_specs.remove(&id) {
                    if !self.reduced && sn.parent != 0 {
                        self.ghosts.push(Ghost {
                            parent: sn.parent,
                            group: sn.group,
                            w: sn.w,
                            h: sn.h,
                            t0: self.now,
                            leave: l,
                        });
                    }
                }
            }
        }
        self.leave_specs.retain(|id, _| painted.contains(id));
        self.snaps.retain(|id, _| painted.contains(id));
        self.ghosts.retain(|g| (now - g.t0) < g.leave.dur as f64 && painted.contains(&g.parent));
        if !self.ghosts.is_empty() {
            self.busy = true;
        }
        self.f.retain(|_, s| s.frame + 1 >= frame);
        self.c.retain(|_, s| s.frame + 1 >= frame);
        self.s.retain(|_, s| s.frame + 1 >= frame);
        self.scrolls.retain(|id, _| painted.contains(id));
        self.ripples.retain(|r| (now - r.t0) < 0.65 && painted.contains(&r.host));
        if !self.ripples.is_empty() {
            self.busy = true;
        }
        if self.focus.is_some_and(|f| !painted.contains(&f)) {
            self.focus = None;
        }

        // ---- overlays (menus, modals, toasts) drawn by the app, then the tooltip
        overlay(self, &mut pt);
        // Chromium recomputes :hover under a still pointer only after layout or scrolling
        // changes, never for a transform animation: a menu that opens scaled down under the
        // pointer leaves the card beneath it hovered until the pointer moves.
        if sig != self.layout_sig {
            self.layout_sig = sig;
            self.refresh_hover();
        }
        self.paint_tip(&mut pt);

        Frame { root: Group { items: pt.items, ..Default::default() }, busy: self.busy }
    }

    fn paint_tip(&mut self, pt: &mut Pt) {
        let now = self.now;
        if !self.tip.shown && self.tip.for_id != 0 && !self.no_tips && self.buttons == 0 {
            if now - self.tip.since >= 0.45 {
                // getBoundingClientRect(): the target's box through its transforms right now
                // (a hovered card's lift, a hovered button's scale)
                let fid = self.tip.for_id;
                let r = self
                    .hits
                    .iter()
                    .find(|h| h.id == fid)
                    .map(|h| h.inv.invert().bounds(&h.local))
                    .or_else(|| self.seen.get(&fid).map(|s| s.rect));
                if let Some(r) = r {
                    let st = TextStyle { wrap: true, ..TextStyle::new(12.0) };
                    let t = text::layout(&self.tip.text, &st, Some(240.0));
                    // `max-width: 260px` on a shrink-to-fit box: text that has to wrap makes it
                    // the full 260, not as wide as its longest line
                    let one_line = text::layout(&self.tip.text, &TextStyle::new(12.0), None);
                    let wraps = text::lu(one_line.w) > 240.0;
                    let (w, h) = (if wraps { 260.0 } else { text::lu(t.w) + 20.0 }, t.h + 12.0);
                    self.tip.w = w;
                    self.tip.x = (r.cx() - w / 2.0).min(self.w - w - 8.0).max(8.0);
                    let mut y = r.y - h - 8.0;
                    if y < 8.0 {
                        y = r.b() + 8.0;
                    }
                    self.tip.y = y;
                    self.tip.shown = true;
                    self.tip_op.set(1.0, now, 0.15, 0.0, EASE);
                    self.tip_ty.set(0.0, now, 0.25, 0.0, SPRING);
                    self.tip_sc.set(1.0, now, 0.25, 0.0, SPRING);
                }
            } else {
                self.busy = true;
            }
        }
        let op = self.tip_op.value(now);
        if self.tip_op.running(now) || self.tip_ty.running(now) {
            self.busy = true;
        }
        if op <= 0.001 || self.tip.text.is_empty() {
            return;
        }
        let th = self.th;
        let st = TextStyle { wrap: true, ..TextStyle::new(12.0) };
        let t = text::layout(&self.tip.text, &st, Some(240.0));
        let (w, h) = (self.tip.w, t.h + 12.0);
        let box_ = Rect::new(0.0, 0.0, w, h);
        let xf =
            Xf { ty: self.tip_ty.value(now), sx: self.tip_sc.value(now), sy: self.tip_sc.value(now), ..Xf::default() };
        let tfm = xf.matrix(w, h).then(&Affine::translate(self.tip.x, self.tip.y));
        let rr = RRect::new(box_, 7.0);
        pt.group(tfm, op, None, |p| {
            p.outer(rr, &th.shadow);
            p.raw(Cmd::Backdrop { rr, blur: 20.0, saturate: 1.0 });
            p.fill(rr, th.popover);
            p.inner(rr, &Shs::of(&[sh(0.0, 0.0, 0.0, 1.0, th.border2)]));
            p.text(t, 10.0, 6.0, th.text);
        });
    }
}

// --------------------------------------------------------------------------- layout

fn build_tree<M>(
    t: &mut tf::TaffyTree<usize>,
    e: &El<M>,
    flat: &mut Vec<*const El<M>>,
    scrolls: &mut Vec<(tf::NodeId, Id)>,
    st: &HashMap<Id, ScrollSt>,
) -> tf::NodeId {
    let idx = flat.len();
    flat.push(e as *const El<M>);
    let mut style = e.s.clone();
    if e.scroll {
        let reserve = st.get(&e.id).is_some_and(|s| s.reserve);
        style.scrollbar_width = if reserve { 10.0 } else { 0.0 };
    }
    let node = if e.text.is_some() || e.kids.is_empty() {
        t.new_leaf_with_context(style, idx).unwrap()
    } else {
        let kids: Vec<tf::NodeId> = e.kids.iter().map(|k| build_tree(t, k, flat, scrolls, st)).collect();
        let n = t.new_with_children(style, &kids).unwrap();
        t.set_node_context(n, Some(idx)).unwrap();
        n
    };
    if e.scroll {
        scrolls.push((node, e.id));
    }
    node
}

fn compute<M>(
    t: &mut tf::TaffyTree<usize>,
    root: tf::NodeId,
    avail: tf::Size<tf::AvailableSpace>,
    flat: &[*const El<M>],
) {
    t.compute_layout_with_measure(root, avail, |inputs, _node, ctx, style| {
        let el = ctx.map(|i| unsafe { &*flat[*i] });
        tf::compute_leaf_layout(
            inputs,
            style,
            |_, _| 0.0,
            |known, avail| {
                let Some(el) = el else { return tf::Size::ZERO };
                let Some(tx) = &el.text else { return tf::Size::ZERO };
                if let (Some(w), Some(h)) = (known.width, known.height) {
                    return tf::Size { width: w, height: h };
                }
                let maxw = known.width.or(match avail.width {
                    tf::AvailableSpace::Definite(w) => Some(w),
                    tf::AvailableSpace::MinContent => Some(0.0),
                    tf::AvailableSpace::MaxContent => None,
                });
                let (w, h) = if tx.st.wrap {
                    if let tf::AvailableSpace::MinContent = avail.width {
                        let mw = text::min_width(&tx.s, &tx.st);
                        let o = text::layout(&tx.s, &tx.st, Some(text::lu(mw) + 0.02));
                        (mw, o.h)
                    } else {
                        let o = text::layout(&tx.s, &tx.st, maxw);
                        (o.w, o.h)
                    }
                } else {
                    let o = text::layout(&tx.s, &tx.st, None);
                    (o.w, o.h)
                };
                tf::Size { width: known.width.unwrap_or(text::lu(w)), height: known.height.unwrap_or(h) }
            },
        )
    })
    .unwrap();
}

fn content_bottom(t: &tf::TaffyTree<usize>, node: tf::NodeId) -> f32 {
    let l = t.layout(node).unwrap();
    let mut b: f32 = 0.0;
    for c in t.children(node).unwrap() {
        let cl = t.layout(c).unwrap();
        b = b.max(cl.location.y + cl.size.height + cl.margin.bottom.max(0.0));
    }
    b + l.padding.bottom
}

// --------------------------------------------------------------------------- paint

struct PaintCx<'a, M> {
    ui: &'a mut Ui<M>,
    tree: &'a tf::TaffyTree<usize>,
    hits: &'a mut Vec<HitEntry<M>>,
    focusables: &'a mut Vec<Id>,
    painted: HashSet<Id>,
    sig: u64,
}

impl<M: Clone + 'static> PaintCx<'_, M> {
    /// `origin`: this element's parent content origin in window space (layout, no transforms).
    /// `parent_tf`: transform from the parent's local space to window space.
    #[allow(clippy::too_many_arguments)]
    fn paint(
        &mut self,
        e: &El<M>,
        node: tf::NodeId,
        out: &mut Pt,
        origin: (f32, f32),
        parent_tf: Affine,
        clip: Rect,
        hit_parent: Option<usize>,
        scroll_off: (f32, f32),
        parent_id: Id,
    ) {
        if e.s.display == tf::Display::None {
            return;
        }
        let l = *self.tree.layout(node).unwrap();
        let (x, y) = (l.location.x, l.location.y);
        let (w, h) = (l.size.width, l.size.height);
        let abs = (origin.0 + x, origin.1 + y);
        let now = self.ui.now;
        let frame = self.ui.frame;

        // FLIP and bookkeeping
        let mut xf = e.xf;
        // a transform that is animating: Chromium composites such a box as its own layer
        let mut moving = false;
        if e.id != 0 {
            let armed = self.ui.flip_armed && !self.ui.reduced;
            let entry = self.ui.seen.entry(e.id).or_insert(Seen {
                first: now,
                frame,
                pos: abs,
                rect: Rect::new(abs.0 + scroll_off.0, abs.1 + scroll_off.1, w, h),
                flip: None,
                xf: Xf::default(),
                xf_frame: 0,
                xf_t: f64::NEG_INFINITY,
            });
            if let Some((dur, ease)) = e.flip {
                let (ox, oy) = entry.flip.as_ref().and_then(|f| f.offset(now)).unwrap_or((0.0, 0.0));
                let (dx, dy) = (entry.pos.0 + ox - abs.0, entry.pos.1 + oy - abs.1);
                if armed && (dx.abs() > 0.5 || dy.abs() > 0.5) && entry.frame + 1 >= frame && entry.first < now {
                    entry.flip = Some(Flip { dx, dy, t0: now, dur, ease });
                } else if !armed && (entry.pos.0 != abs.0 || entry.pos.1 != abs.1) {
                    // Moved without a data change (resize): follow instantly, keep any running offset relative.
                }
                if let Some(off) = entry.flip.as_ref().and_then(|f| f.offset(now)) {
                    // A running FLIP animation replaces the element's own transform.
                    xf = Xf { tx: off.0, ty: off.1, ..Xf::default() };
                    self.ui.busy = true;
                } else {
                    entry.flip = None;
                }
            }
            if entry.xf != xf {
                entry.xf = xf;
                entry.xf_frame = frame;
                entry.xf_t = now;
            }
            // changed this frame or the one before at 60 Hz (by time, so re-rendering the same
            // instant, as a screenshot does, doesn't stop it)
            moving = entry.xf_frame > 0 && now - entry.xf_t <= 0.02;
            entry.frame = frame;
            entry.pos = abs;
            entry.rect = Rect::new(abs.0 - scroll_off.0, abs.1 - scroll_off.1, w, h);
            let mut hsh = self.sig ^ e.id;
            for v in [abs.0 - scroll_off.0, abs.1 - scroll_off.1, w, h] {
                hsh = (hsh ^ v.to_bits() as u64).wrapping_mul(0x100_0000_01b3);
            }
            self.sig = hsh;
            self.painted.insert(e.id);
        }

        let local_tf = xf.matrix(w, h).then(&Affine::translate(x, y));
        let my_tf = local_tf.then(&parent_tf);
        let mut pt = Pt::new();
        let r0 = Rect::new(0.0, 0.0, w, h);

        // overflow clips the content, never the element's own box-shadow
        let mut pre = Pt::new();
        if e.clip {
            pre.outer(RRect { rect: r0, r: e.look.r }, &e.look.outer);
            let mut lk = e.look;
            lk.outer = Shs::NONE;
            pt.look(r0, &lk);
        } else {
            pt.look(r0, &e.look);
        }
        if let Some(p) = &e.paint {
            p(&mut pt, r0);
        }
        if let Some(tx) = &e.text {
            // glyphs sit in the content box
            let (pl, pr, pt_) =
                (l.padding.left + l.border.left, l.padding.right + l.border.right, l.padding.top + l.border.top);
            let cw = w - pl - pr;
            let o = text::layout(
                &tx.s,
                &tx.st,
                Some(if tx.st.wrap || tx.st.ellipsis || tx.st.align != text::Align::Left {
                    cw + 0.02
                } else {
                    cw.max(1.0) + 0.02
                }),
            );
            pt.text(o, pl, pt_, tx.color);
        }

        // ghosts of children that left, beneath the live children
        if e.id != 0 {
            let ghosts: Vec<(Group, f64, Leave, f32, f32)> = self
                .ui
                .ghosts
                .iter()
                .filter(|g| g.parent == e.id)
                .map(|g| (g.group.clone(), g.t0, g.leave, g.w, g.h))
                .collect();
            for (g, t0, lv, gw, gh) in ghosts {
                let p = ((now - t0) as f32 / lv.dur).clamp(0.0, 1.0);
                let k = lv.ease.at(p);
                let mut g = g;
                // animate about the ghost's own box centre (its tf already places it)
                let anim = Xf {
                    tx: lv.tx * k,
                    ty: lv.ty * k,
                    sx: 1.0 + (lv.scale - 1.0) * k,
                    sy: 1.0 + (lv.scale - 1.0) * k,
                    ..Xf::default()
                }
                .matrix(gw, gh);
                g.tf = anim.then(&g.tf);
                g.opacity *= 1.0 + (lv.opacity - 1.0) * k;
                pt.items.push(Cmd::Group(Box::new(g)));
            }
        }

        // hit entry
        let mut my_hit = hit_parent;
        let my_clip = clip;
        let svg_id = match (e.svg, hit_parent) {
            (Some((name, _)), Some(p)) if e.id == 0 && !e.nohit => hid(("svg", self.hits[p].id, name)),
            _ => e.id,
        };
        if svg_id != 0 && !e.nohit {
            let idx = self.hits.len();
            self.hits.push(HitEntry {
                id: svg_id,
                parent: hit_parent,
                inv: my_tf.invert(),
                local: r0,
                r: e.look.r,
                shape: None,
                clip: my_clip,
                act: e.act.as_ref().map(|a| (**a).clone()),
                scroll: e.scroll,
            });
            if e.act.as_ref().is_some_and(|a| a.focus) {
                self.focusables.push(e.id);
            }
            my_hit = Some(idx);
            if let Some(shape) = e.svg {
                // a style change to what is hit-tested (the fill) re-runs the hover hit test
                // under a still pointer, as a layout change does
                self.sig = (self.sig ^ hid((svg_id, shape))).wrapping_mul(0x100_0000_01b3);
                // the icon's <path>: a child of the <svg> box, hit only on its painted shape
                self.hits.push(HitEntry {
                    id: hid(("path", svg_id)),
                    parent: Some(idx),
                    inv: my_tf.invert(),
                    local: r0,
                    r: [0.0; 4],
                    shape: Some(shape),
                    clip: my_clip,
                    act: None,
                    scroll: false,
                });
            }
        }

        // children
        let child_clip = if e.clip { my_tf.bounds(&r0).intersect(&clip) } else { clip };
        let sy = if e.scroll { self.ui.scrolls.get(&e.id).map_or(0.0, |s| s.y) } else { 0.0 };
        let kids: Vec<tf::NodeId> = self.tree.children(node).unwrap_or_default();
        let mut order: Vec<usize> = (0..e.kids.len()).collect();
        order.sort_by_key(|i| e.kids[*i].z);
        let child_parent_tf = if sy != 0.0 { Affine::translate(0.0, -sy).then(&my_tf) } else { my_tf };
        let mut inner = Pt::new();
        if !e.nohit {
            for i in order {
                if let Some(n) = kids.get(i) {
                    self.paint(
                        &e.kids[i],
                        *n,
                        &mut inner,
                        abs,
                        child_parent_tf,
                        child_clip,
                        my_hit,
                        (scroll_off.0, scroll_off.1 + sy),
                        e.id,
                    );
                }
            }
        } else {
            // nohit subtree: paint without hit entries
            let saved = self.hits.len();
            for i in order {
                if let Some(n) = kids.get(i) {
                    self.paint(
                        &e.kids[i],
                        *n,
                        &mut inner,
                        abs,
                        child_parent_tf,
                        child_clip,
                        my_hit,
                        (scroll_off.0, scroll_off.1 + sy),
                        e.id,
                    );
                }
            }
            self.hits.truncate(saved);
        }
        if sy != 0.0 {
            pt.items.push(Cmd::Group(Box::new(Group {
                tf: Affine::translate(0.0, -sy),
                items: inner.items,
                ..Default::default()
            })));
        } else {
            pt.items.extend(inner.items);
        }

        // ripples
        if e.id != 0 {
            let th = self.ui.th;
            for r in self.ui.ripples.iter().filter(|r| r.host == e.id) {
                let p = ((now - r.t0) as f32 / 0.65).clamp(0.0, 1.0);
                let k = OUT.at(p);
                let rad = 4.0 * (1.0 + 89.0 * k);
                let col = mix(th.accent, 0.35, TRANSPARENT).fade(1.0 - k);
                pt.circle(r.x, r.y, rad, col);
            }
        }
        if let Some(p) = &e.over {
            p(&mut pt, r0);
        }
        if e.scroll {
            if let Some(st) = self.ui.scrolls.get_mut(&e.id) {
                st.rect = Rect::new(abs.0 - scroll_off.0, abs.1 - scroll_off.1, w, h);
            }
            if let Some(st) = self.ui.scrolls.get(&e.id) {
                if st.reserve && st.max > 0.0 {
                    let t = Ui::<M>::thumb(st).offset(-st.rect.x, -st.rect.y).inset(3.0);
                    let col = if st.thumb_hover || self.ui.scroll_drag.is_some() {
                        self.ui.th.text3
                    } else {
                        self.ui.th.surface3
                    };
                    pt.fill(RRect::new(t, 2.0), col);
                }
            }
        }
        // focus ring (outline 2px accent, offset 2px)
        if e.id != 0 && self.ui.focused_visible(e.id) {
            let rr = RRect::new(r0.inset(-3.0), 8.0);
            pt.items.push(Cmd::Ring { rr, width: 2.0, color: self.ui.th.accent });
        }

        let clip_rr = if e.clip { Some(RRect { rect: r0, r: e.look.r }) } else { None };
        let g = if pre.items.is_empty() {
            Group {
                tf: local_tf,
                opacity: e.opacity,
                clip: clip_rr,
                blur: e.blur,
                items: pt.items,
                layer: e.layer,
                moving,
                origin: (x, y),
            }
        } else {
            pre.items.push(Cmd::Group(Box::new(Group { clip: clip_rr, items: pt.items, ..Default::default() })));
            Group {
                tf: local_tf,
                opacity: e.opacity,
                clip: None,
                blur: e.blur,
                items: pre.items,
                layer: e.layer,
                moving,
                origin: (x, y),
            }
        };
        if e.id != 0 && (e.snap || e.leave.is_some()) {
            // remember for ghosts / snapshots: in the parent's space
            self.ui.snaps.insert(e.id, Snap { group: g.clone(), parent: parent_id, w, h });
            if let Some(l) = e.leave {
                self.ui.leave_specs.insert(e.id, l);
            }
        }
        match &e.plus {
            Some(other) => out.items.push(Cmd::Under(Box::new(g), other.clone())),
            None => out.items.push(Cmd::Group(Box::new(g))),
        }
    }
}
