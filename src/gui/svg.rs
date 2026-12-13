//! Tiny SVG subset for the icon set: <path d>, <circle>, <rect rx>, <polygon>.
//! Produces figures that map 1:1 onto Direct2D geometry sinks (SVG endpoint arcs
//! are exactly D2D arc segments).

#[derive(Clone, Copy, Debug)]
pub enum Seg {
    Line(f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
    Quad(f32, f32, f32, f32),
    Arc { x: f32, y: f32, rx: f32, ry: f32, rot: f32, large: bool, sweep: bool },
}

#[derive(Clone, Debug)]
pub struct Figure {
    pub start: (f32, f32),
    pub segs: Vec<Seg>,
    pub closed: bool,
}

struct Lex<'a> {
    s: &'a [u8],
    i: usize,
}
impl Lex<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && (self.s[self.i].is_ascii_whitespace() || self.s[self.i] == b',') {
            self.i += 1;
        }
    }
    fn cmd(&mut self) -> Option<u8> {
        self.ws();
        let c = *self.s.get(self.i)?;
        if c.is_ascii_alphabetic() {
            self.i += 1;
            Some(c)
        } else {
            None
        }
    }
    fn more(&mut self) -> bool {
        self.ws();
        self.i < self.s.len() && !self.s[self.i].is_ascii_alphabetic()
    }
    fn flag(&mut self) -> bool {
        self.ws();
        let c = self.s[self.i];
        self.i += 1;
        c == b'1'
    }
    fn num(&mut self) -> f32 {
        self.ws();
        let st = self.i;
        let mut seen_dot = false;
        let mut seen_e = false;
        if self.i < self.s.len() && (self.s[self.i] == b'-' || self.s[self.i] == b'+') {
            self.i += 1;
        }
        while self.i < self.s.len() {
            let c = self.s[self.i];
            if c.is_ascii_digit() {
                self.i += 1;
            } else if c == b'.' && !seen_dot && !seen_e {
                seen_dot = true;
                self.i += 1;
            } else if (c == b'e' || c == b'E') && !seen_e {
                seen_e = true;
                self.i += 1;
                if self.i < self.s.len() && (self.s[self.i] == b'-' || self.s[self.i] == b'+') {
                    self.i += 1;
                }
            } else {
                break;
            }
        }
        std::str::from_utf8(&self.s[st..self.i]).ok().and_then(|t| t.parse().ok()).unwrap_or(0.0)
    }
}

pub fn parse_path(d: &str, out: &mut Vec<Figure>) {
    let mut lx = Lex { s: d.as_bytes(), i: 0 };
    let (mut cx, mut cy) = (0.0f32, 0.0f32);
    let (mut sx, mut sy) = (0.0f32, 0.0f32);
    let mut last_ctrl: Option<(f32, f32)> = None;
    let mut last_q: Option<(f32, f32)> = None;
    let mut cur: Option<Figure> = None;
    let mut cmd = b'M';
    loop {
        if let Some(c) = lx.cmd() {
            cmd = c;
        } else if !lx.more() {
            break;
        }
        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { (cx, cy) } else { (0.0, 0.0) };
        let ensure = |cur: &mut Option<Figure>, x: f32, y: f32| {
            if cur.is_none() {
                *cur = Some(Figure { start: (x, y), segs: vec![], closed: false });
            }
        };
        match cmd.to_ascii_uppercase() {
            b'M' => {
                let (x, y) = (lx.num() + ox, lx.num() + oy);
                if let Some(f) = cur.take() {
                    out.push(f);
                }
                cur = Some(Figure { start: (x, y), segs: vec![], closed: false });
                cx = x;
                cy = y;
                sx = x;
                sy = y;
                cmd = if rel { b'l' } else { b'L' };
                last_ctrl = None;
                last_q = None;
                continue;
            }
            b'L' => {
                let (x, y) = (lx.num() + ox, lx.num() + oy);
                ensure(&mut cur, cx, cy);
                cur.as_mut().unwrap().segs.push(Seg::Line(x, y));
                cx = x;
                cy = y;
                last_ctrl = None;
                last_q = None;
            }
            b'H' => {
                let x = lx.num() + ox;
                ensure(&mut cur, cx, cy);
                cur.as_mut().unwrap().segs.push(Seg::Line(x, cy));
                cx = x;
                last_ctrl = None;
                last_q = None;
            }
            b'V' => {
                let y = lx.num() + oy;
                ensure(&mut cur, cx, cy);
                cur.as_mut().unwrap().segs.push(Seg::Line(cx, y));
                cy = y;
                last_ctrl = None;
                last_q = None;
            }
            b'C' => {
                let (x1, y1, x2, y2, x, y) =
                    (lx.num() + ox, lx.num() + oy, lx.num() + ox, lx.num() + oy, lx.num() + ox, lx.num() + oy);
                ensure(&mut cur, cx, cy);
                cur.as_mut().unwrap().segs.push(Seg::Cubic(x1, y1, x2, y2, x, y));
                last_ctrl = Some((x2, y2));
                last_q = None;
                cx = x;
                cy = y;
            }
            b'S' => {
                let (x1, y1) = match last_ctrl {
                    Some((px, py)) => (2.0 * cx - px, 2.0 * cy - py),
                    None => (cx, cy),
                };
                let (x2, y2, x, y) = (lx.num() + ox, lx.num() + oy, lx.num() + ox, lx.num() + oy);
                ensure(&mut cur, cx, cy);
                cur.as_mut().unwrap().segs.push(Seg::Cubic(x1, y1, x2, y2, x, y));
                last_ctrl = Some((x2, y2));
                last_q = None;
                cx = x;
                cy = y;
            }
            b'Q' => {
                let (x1, y1, x, y) = (lx.num() + ox, lx.num() + oy, lx.num() + ox, lx.num() + oy);
                ensure(&mut cur, cx, cy);
                cur.as_mut().unwrap().segs.push(Seg::Quad(x1, y1, x, y));
                last_q = Some((x1, y1));
                last_ctrl = None;
                cx = x;
                cy = y;
            }
            b'T' => {
                let (x1, y1) = match last_q {
                    Some((px, py)) => (2.0 * cx - px, 2.0 * cy - py),
                    None => (cx, cy),
                };
                let (x, y) = (lx.num() + ox, lx.num() + oy);
                ensure(&mut cur, cx, cy);
                cur.as_mut().unwrap().segs.push(Seg::Quad(x1, y1, x, y));
                last_q = Some((x1, y1));
                last_ctrl = None;
                cx = x;
                cy = y;
            }
            b'A' => {
                let (rx, ry, rot) = (lx.num(), lx.num(), lx.num());
                let (large, sweep) = (lx.flag(), lx.flag());
                let (x, y) = (lx.num() + ox, lx.num() + oy);
                ensure(&mut cur, cx, cy);
                cur.as_mut().unwrap().segs.push(Seg::Arc { x, y, rx, ry, rot, large, sweep });
                cx = x;
                cy = y;
                last_ctrl = None;
                last_q = None;
            }
            b'Z' => {
                if let Some(mut f) = cur.take() {
                    f.closed = true;
                    out.push(f);
                }
                cx = sx;
                cy = sy;
                last_ctrl = None;
                last_q = None;
                // A command after Z without M starts from the subpath start.
                if !lx.more() {
                    continue;
                }
            }
            _ => break,
        }
    }
    if let Some(f) = cur {
        out.push(f);
    }
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let key = format!(" {name}=\"");
    let i = tag.find(&key)? + key.len();
    let j = tag[i..].find('"')? + i;
    Some(tag[i..j].to_string())
}
fn attr_f(tag: &str, name: &str) -> f32 {
    attr(tag, name).and_then(|v| v.parse().ok()).unwrap_or(0.0)
}

/// Parse an icon's SVG fragment into figures.
pub fn parse_icon(svg: &str) -> Vec<Figure> {
    let mut out = Vec::new();
    for raw in svg.split('<').skip(1) {
        let tag = format!(" {}", raw.trim_end_matches(['/', '>', ' ']));
        if raw.starts_with("path") {
            if let Some(d) = attr(&tag, "d") {
                parse_path(&d, &mut out);
            }
        } else if raw.starts_with("circle") {
            let (x, y, r) = (attr_f(&tag, "cx"), attr_f(&tag, "cy"), attr_f(&tag, "r"));
            out.push(Figure {
                start: (x + r, y),
                segs: vec![
                    Seg::Arc { x: x - r, y, rx: r, ry: r, rot: 0.0, large: false, sweep: true },
                    Seg::Arc { x: x + r, y, rx: r, ry: r, rot: 0.0, large: false, sweep: true },
                ],
                closed: true,
            });
        } else if raw.starts_with("rect") {
            let (x, y, w, h) = (attr_f(&tag, "x"), attr_f(&tag, "y"), attr_f(&tag, "width"), attr_f(&tag, "height"));
            let r = attr_f(&tag, "rx").min(w / 2.0).min(h / 2.0);
            let a = |x, y| Seg::Arc { x, y, rx: r, ry: r, rot: 0.0, large: false, sweep: true };
            out.push(Figure {
                start: (x + r, y),
                segs: vec![
                    Seg::Line(x + w - r, y),
                    a(x + w, y + r),
                    Seg::Line(x + w, y + h - r),
                    a(x + w - r, y + h),
                    Seg::Line(x + r, y + h),
                    a(x, y + h - r),
                    Seg::Line(x, y + r),
                    a(x + r, y),
                ],
                closed: true,
            });
        } else if raw.starts_with("polygon") {
            let pts: Vec<f32> =
                attr(&tag, "points").unwrap_or_default().split([' ', ',']).filter_map(|t| t.parse().ok()).collect();
            if pts.len() >= 4 {
                out.push(Figure {
                    start: (pts[0], pts[1]),
                    segs: pts[2..].chunks(2).map(|c| Seg::Line(c[0], c[1])).collect(),
                    closed: true,
                });
            }
        }
    }
    out
}
