//! Display list: what a frame draws, independent of how. Groups carry transform,
//! opacity, clip and filter blur, like a CSS stacking context. Snapshots of groups are
//! kept for "leaving" ghosts and page transitions.

use super::color::Color;
use super::text::TextObj;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn r(&self) -> f32 {
        self.x + self.w
    }
    pub fn b(&self) -> f32 {
        self.y + self.h
    }
    pub fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.r() && y >= self.y && y < self.b()
    }
    pub fn inset(&self, d: f32) -> Rect {
        Rect { x: self.x + d, y: self.y + d, w: (self.w - 2.0 * d).max(0.0), h: (self.h - 2.0 * d).max(0.0) }
    }
    pub fn offset(&self, dx: f32, dy: f32) -> Rect {
        Rect { x: self.x + dx, y: self.y + dy, ..*self }
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        Rect { x, y, w: (self.r().min(o.r()) - x).max(0.0), h: (self.b().min(o.b()) - y).max(0.0) }
    }
}

/// 2D affine, D2D layout: x' = a x + c y + e, y' = b x + d y + f.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl Affine {
    pub const ID: Affine = Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };
    pub fn translate(x: f32, y: f32) -> Affine {
        Affine { e: x, f: y, ..Affine::ID }
    }
    pub fn scale(sx: f32, sy: f32) -> Affine {
        Affine { a: sx, d: sy, ..Affine::ID }
    }
    pub fn rotate(deg: f32) -> Affine {
        let (s, c) = deg.to_radians().sin_cos();
        Affine { a: c, b: s, c: -s, d: c, e: 0.0, f: 0.0 }
    }
    /// `self` applied first, then `o`.
    pub fn then(&self, o: &Affine) -> Affine {
        Affine {
            a: self.a * o.a + self.b * o.c,
            b: self.a * o.b + self.b * o.d,
            c: self.c * o.a + self.d * o.c,
            d: self.c * o.b + self.d * o.d,
            e: self.e * o.a + self.f * o.c + o.e,
            f: self.e * o.b + self.f * o.d + o.f,
        }
    }
    pub fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }
    pub fn invert(&self) -> Affine {
        let det = self.a * self.d - self.b * self.c;
        if det.abs() < 1e-9 {
            return Affine::ID;
        }
        let i = 1.0 / det;
        Affine {
            a: self.d * i,
            b: -self.b * i,
            c: -self.c * i,
            d: self.a * i,
            e: (self.c * self.f - self.d * self.e) * i,
            f: (self.b * self.e - self.a * self.f) * i,
        }
    }
    /// No scale or rotation (to within float noise: a spring that has come to rest).
    pub fn is_translate(&self) -> bool {
        const E: f32 = 1e-4;
        (self.a - 1.0).abs() < E && self.b.abs() < E && self.c.abs() < E && (self.d - 1.0).abs() < E
    }
    pub fn bounds(&self, r: &Rect) -> Rect {
        let pts = [self.apply(r.x, r.y), self.apply(r.r(), r.y), self.apply(r.x, r.b()), self.apply(r.r(), r.b())];
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (x, y) in pts {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }
}

/// CSS-style transform about an origin (fractions of the box), applied to box `r`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Xf {
    pub tx: f32,
    pub ty: f32,
    pub sx: f32,
    pub sy: f32,
    pub rot: f32,
    pub ox: f32,
    pub oy: f32,
}

impl Default for Xf {
    fn default() -> Self {
        Xf { tx: 0.0, ty: 0.0, sx: 1.0, sy: 1.0, rot: 0.0, ox: 0.5, oy: 0.5 }
    }
}

impl Xf {
    pub fn is_id(&self) -> bool {
        self.tx == 0.0 && self.ty == 0.0 && self.sx == 1.0 && self.sy == 1.0 && self.rot == 0.0
    }
    /// `transform: translate() scale() rotate()` in that order, about the origin.
    pub fn matrix(&self, w: f32, h: f32) -> Affine {
        if self.is_id() {
            return Affine::ID;
        }
        let (ox, oy) = (self.ox * w, self.oy * h);
        Affine::translate(-ox, -oy)
            .then(&Affine::rotate(self.rot))
            .then(&Affine::scale(self.sx, self.sy))
            .then(&Affine::translate(self.tx + ox, self.ty + oy))
    }
    pub fn s(mut self, s: f32) -> Xf {
        self.sx *= s;
        self.sy *= s;
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RRect {
    pub rect: Rect,
    /// top-left, top-right, bottom-right, bottom-left
    pub r: [f32; 4],
}

impl RRect {
    /// Inside the rounded shape (Chromium hit-tests border-radius: a corner's cut-out misses).
    pub fn contains(&self, x: f32, y: f32) -> bool {
        let r = &self.rect;
        if !r.contains(x, y) {
            return false;
        }
        let corners = [
            (r.x + self.r[0], r.y + self.r[0], self.r[0], x < r.x + self.r[0] && y < r.y + self.r[0]),
            (r.r() - self.r[1], r.y + self.r[1], self.r[1], x > r.r() - self.r[1] && y < r.y + self.r[1]),
            (r.r() - self.r[2], r.b() - self.r[2], self.r[2], x > r.r() - self.r[2] && y > r.b() - self.r[2]),
            (r.x + self.r[3], r.b() - self.r[3], self.r[3], x < r.x + self.r[3] && y > r.b() - self.r[3]),
        ];
        corners
            .iter()
            .all(|&(cx, cy, rad, inside)| !inside || rad <= 0.0 || (x - cx).powi(2) + (y - cy).powi(2) <= rad * rad)
    }

    pub fn new(rect: Rect, r: f32) -> RRect {
        RRect { rect, r: [r; 4] }
    }
    pub fn uniform(&self) -> Option<f32> {
        (self.r[0] == self.r[1] && self.r[1] == self.r[2] && self.r[2] == self.r[3]).then_some(self.r[0])
    }
    /// Grow (or shrink, negative) like a CSS spread: radii grow with it.
    pub fn spread(&self, s: f32) -> RRect {
        let g = |r: f32| if r > 0.0 { (r + s).max(0.0) } else { r };
        RRect {
            rect: Rect::new(self.rect.x - s, self.rect.y - s, self.rect.w + 2.0 * s, self.rect.h + 2.0 * s),
            r: self.r.map(g),
        }
    }
    pub fn offset(&self, dx: f32, dy: f32) -> RRect {
        RRect { rect: self.rect.offset(dx, dy), ..*self }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    Solid(Color),
    Linear { x0: f32, y0: f32, x1: f32, y1: f32, stops: Vec<(f32, Color)> },
    Radial { cx: f32, cy: f32, rx: f32, ry: f32, stops: Vec<(f32, Color)> },
}

impl Paint {
    pub fn invisible(&self) -> bool {
        match self {
            Paint::Solid(c) => c.is_clear(),
            Paint::Linear { stops, .. } | Paint::Radial { stops, .. } => stops.iter().all(|s| s.1.is_clear()),
        }
    }
}

#[derive(Clone)]
pub enum Cmd {
    Group(Box<Group>),
    /// A view-transition image pair: the first group drawn over the second. (The app's own
    /// `animation:` on ::view-transition-old/new replaces the UA plus-lighter blend.)
    Under(Box<Group>, Box<Group>),
    Fill(RRect, Paint),
    Ellipse {
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        paint: Paint,
    },
    /// Stroke centred on the outline of `rr`.
    Ring {
        rr: RRect,
        width: f32,
        color: Color,
    },
    /// Outer box-shadow of `rr` (offset/spread already applied to `shape`), never drawn inside `clip_out`.
    Shadow {
        shape: RRect,
        blur: f32,
        color: Color,
        clip_out: RRect,
    },
    /// Inset box-shadow without blur: paints inside `rr`, outside `hole`.
    Inset {
        rr: RRect,
        hole: RRect,
        color: Color,
    },
    Text {
        text: Rc<TextObj>,
        x: f32,
        y: f32,
        color: Color,
    },
    Icon {
        name: &'static str,
        x: f32,
        y: f32,
        size: f32,
        color: Color,
        stroke: f32,
        fill: Option<Color>,
        dash: Option<(f32, f32)>,
    },
    /// Blur (and saturate) whatever is already drawn behind `rr`.
    Backdrop {
        rr: RRect,
        blur: f32,
        saturate: f32,
    },
    /// The top border of a rounded box (CSS `border-top-color` only): spinner ring.
    TopBorder {
        rr: RRect,
        width: f32,
        color: Color,
    },
}

#[derive(Clone)]
pub struct Group {
    pub tf: Affine,
    pub opacity: f32,
    pub clip: Option<RRect>,
    pub blur: f32,
    pub items: Vec<Cmd>,
    /// a composited layer (backdrop-filter): its origin lands on whole device pixels and its
    /// contents snap relative to it, as Chromium rasterises such a layer
    pub layer: bool,
    /// its transform is animating: also a composited layer, rasterised once and drawn
    /// through the transform (bilinear), never pixel-snapped as a whole
    pub moving: bool,
    /// the box's layout position inside its parent: the part of `tf` that is not its own
    /// transform. A moving layer's contents snap at this static position; only the animated
    /// part of the transform is applied fractionally.
    pub origin: (f32, f32),
}

impl Group {
    /// The group's settings without its items.
    pub fn clone_shallow(&self) -> Group {
        Group {
            tf: self.tf,
            opacity: self.opacity,
            clip: self.clip,
            blur: self.blur,
            items: Vec::new(),
            layer: self.layer,
            moving: self.moving,
            origin: self.origin,
        }
    }
}

impl Default for Group {
    fn default() -> Self {
        Group {
            tf: Affine::ID,
            opacity: 1.0,
            clip: None,
            blur: 0.0,
            items: Vec::new(),
            layer: false,
            moving: false,
            origin: (0.0, 0.0),
        }
    }
}
