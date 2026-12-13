//! CSS timing, reproduced exactly: cubic-bezier easing (same solver as Blink),
//! transitions with "reversing shortening", and keyframe interpolation with
//! per-segment easing.

use super::color::Color;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ease(pub f32, pub f32, pub f32, pub f32);

pub const LINEAR: Ease = Ease(0.0, 0.0, 1.0, 1.0);
pub const EASE: Ease = Ease(0.25, 0.1, 0.25, 1.0);
pub const EASE_IN_OUT: Ease = Ease(0.42, 0.0, 0.58, 1.0);
/// --spring
pub const SPRING: Ease = Ease(0.34, 1.56, 0.64, 1.0);
/// --spring-soft
pub const SPRING_SOFT: Ease = Ease(0.22, 1.2, 0.36, 1.0);
/// --out
pub const OUT: Ease = Ease(0.16, 1.0, 0.3, 1.0);
/// --in
pub const IN: Ease = Ease(0.7, 0.0, 0.84, 0.0);

impl Ease {
    pub fn at(&self, t: f32) -> f32 {
        if *self == LINEAR {
            return t;
        }
        let t = t.clamp(0.0, 1.0) as f64;
        let (x1, y1, x2, y2) = (self.0 as f64, self.1 as f64, self.2 as f64, self.3 as f64);
        let cx = 3.0 * x1;
        let bx = 3.0 * (x2 - x1) - cx;
        let ax = 1.0 - cx - bx;
        let cy = 3.0 * y1;
        let by = 3.0 * (y2 - y1) - cy;
        let ay = 1.0 - cy - by;
        let sx = |u: f64| ((ax * u + bx) * u + cx) * u;
        let dx = |u: f64| (3.0 * ax * u + 2.0 * bx) * u + cx;
        // Newton, then bisection (as in Blink's UnitBezier).
        let mut u = t;
        let mut ok = false;
        for _ in 0..8 {
            let e = sx(u) - t;
            if e.abs() < 1e-7 {
                ok = true;
                break;
            }
            let d = dx(u);
            if d.abs() < 1e-6 {
                break;
            }
            u -= e / d;
        }
        if !ok {
            let (mut lo, mut hi) = (0.0, 1.0);
            u = t;
            for _ in 0..40 {
                let x = sx(u);
                if (x - t).abs() < 1e-7 {
                    break;
                }
                if t > x {
                    lo = u
                } else {
                    hi = u
                }
                u = (lo + hi) / 2.0;
            }
        }
        (((ay * u + by) * u + cy) * u) as f32
    }
}

pub trait Lerp: Copy + PartialEq {
    fn lerp(self, o: Self, t: f32) -> Self;
}
impl Lerp for f32 {
    fn lerp(self, o: f32, t: f32) -> f32 {
        self + (o - self) * t
    }
}
impl Lerp for Color {
    fn lerp(self, o: Color, t: f32) -> Color {
        Color::lerp(self, o, t)
    }
}

/// One CSS transition on one property.
#[derive(Clone, Copy, Debug)]
pub struct Tween<T: Lerp> {
    pub from: T,
    pub to: T,
    pub start: f64,
    pub dur: f32,
    pub delay: f32,
    pub ease: Ease,
    /// For reversing-shortening: where the previous transition started from, and its factor.
    rev_start: T,
    rev_factor: f32,
}

impl<T: Lerp> Tween<T> {
    pub fn settled(v: T) -> Self {
        Tween { from: v, to: v, start: f64::MIN, dur: 0.0, delay: 0.0, ease: LINEAR, rev_start: v, rev_factor: 1.0 }
    }
    fn progress(&self, now: f64) -> f32 {
        if self.dur <= 0.0 {
            return if now >= self.start + self.delay as f64 { 1.0 } else { 0.0 };
        }
        (((now - self.start) as f32 - self.delay) / self.dur).clamp(0.0, 1.0)
    }
    pub fn value(&self, now: f64) -> T {
        let p = self.progress(now);
        if p >= 1.0 {
            return self.to;
        }
        self.from.lerp(self.to, self.ease.at(p))
    }
    pub fn running(&self, now: f64) -> bool {
        self.progress(now) < 1.0
    }
    /// Retarget like a CSS transition would when the computed value changes.
    pub fn set(&mut self, to: T, now: f64, dur: f32, delay: f32, ease: Ease) {
        if to == self.to {
            return;
        }
        let cur = self.value(now);
        let running = self.running(now);
        let mut factor = 1.0;
        let mut d = dur;
        let mut dl = delay;
        if running && to == self.rev_start {
            // Interrupting and heading back: shorten proportionally (css-transitions-1 §3).
            let p = self.ease.at(self.progress(now));
            factor = (p * self.rev_factor + (1.0 - self.rev_factor)).clamp(0.0, 1.0);
            d = dur * factor;
            if dl < 0.0 {
                dl *= factor;
            }
        }
        self.rev_start = if running && to == self.rev_start { self.to } else { cur };
        self.rev_factor = factor;
        self.from = cur;
        self.to = to;
        self.start = now;
        self.dur = d;
        self.delay = dl;
        self.ease = ease;
        if dur <= 0.0 {
            self.from = to;
        }
    }
    #[allow(dead_code)]
    pub fn jump(&mut self, to: T) {
        *self = Tween::settled(to);
    }
}

/// Interpolate keyframes `[(offset, value)]` at progress `p` with `ease` applied per segment.
/// Offsets must cover 0 and 1.
pub fn keyframes<T: Lerp>(frames: &[(f32, T)], p: f32, ease: Ease) -> T {
    let p = p.clamp(0.0, 1.0);
    for w in frames.windows(2) {
        let (o0, v0) = w[0];
        let (o1, v1) = w[1];
        if p <= o1 || o1 >= 1.0 {
            let local = if o1 > o0 { (p - o0) / (o1 - o0) } else { 1.0 };
            return v0.lerp(v1, ease.at(local.clamp(0.0, 1.0)));
        }
    }
    frames.last().map(|f| f.1).unwrap()
}

/// Progress of a CSS animation with `animation-fill-mode: both`.
pub fn anim_progress(age: f32, dur: f32, delay: f32) -> f32 {
    if dur <= 0.0 {
        return 1.0;
    }
    ((age - delay) / dur).clamp(0.0, 1.0)
}

/// Progress through an infinitely repeating animation.
pub fn loop_progress(age: f32, dur: f32) -> f32 {
    if dur <= 0.0 {
        return 0.0;
    }
    (age / dur).rem_euclid(1.0)
}
