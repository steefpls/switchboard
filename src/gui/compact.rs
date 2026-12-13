//! The compact window: a narrow quick-switch list (Output, Input) instead of the sidebar and
//! pages. It reuses the full UI's widgets, tweens and rise animation; only the layout is new.

use super::anim::*;
use super::app::*;
use super::color::*;
use super::dl::*;
use super::pages::rise;
use super::text::TextStyle;
use super::ui::*;
use super::w::*;
use crate::audio::{DevState, Device, Flow};
use crate::config::RoleSel;
use taffy as tf;

/// Client width of the compact window, in DIPs.
pub const COMPACT_W: f32 = 360.0;
/// The window stops growing here; longer lists scroll.
pub const COMPACT_MAX_H: f32 = 640.0;
pub const COMPACT_MIN_H: f32 = 160.0;

const TITLEBAR_H: f32 = 44.0;
const PAD_T: f32 = 6.0;
const PAD_B: f32 = 14.0;
const PAD_X: f32 = 12.0;
const HDR_H: f32 = 26.0;
const ROW_H: f32 = 60.0;
const GAP: f32 = 6.0;
const EMPTY_H: f32 = 44.0;
const SECTION_GAP: f32 = 14.0;
const FLOWS: [Flow; 2] = [Flow::Playback, Flow::Recording];

impl App {
    pub fn compact(&self) -> bool {
        self.s.as_ref().is_some_and(|s| s.cfg.settings.compact())
    }

    /// Height of the whole window when nothing scrolls (the host clamps it).
    pub fn compact_height(&self) -> f32 {
        let mut h = TITLEBAR_H + PAD_T + PAD_B + SECTION_GAP * (FLOWS.len() - 1) as f32;
        for flow in FLOWS {
            let n = self.visible_devices(flow).len();
            h += HDR_H + if n == 0 { GAP + EMPTY_H } else { n as f32 * (ROW_H + GAP) };
        }
        h
    }

    pub fn compact_content(&mut self, ui: &mut Ui<Msg>) -> El<Msg> {
        let th = ui.th;
        let mut idx = 0usize;
        let mut body = El::new().col();
        for (k, flow) in FLOWS.into_iter().enumerate() {
            let sec = self.compact_section(ui, flow, &mut idx);
            body = body.child(if k + 1 < FLOWS.len() { sec.mb(SECTION_GAP) } else { sec });
        }
        let scroll = El::new()
            .key(hid("cview"))
            .col()
            .grow(1.0)
            .basis0()
            .pad(PAD_T, PAD_X, PAD_B, PAD_X)
            .scroll()
            .snap()
            .child(body);
        let (side, border) = (th.side, th.border);
        El::new()
            .key(hid("ccontent"))
            .col()
            .fill()
            .radii([12.0, 12.0, 0.0, 0.0])
            .bg(side)
            .inner(Shs::of(&[sh(0.0, 1.0, 0.0, 0.0, border)]))
            .clip()
            .child(scroll)
    }

    fn compact_section(&mut self, ui: &mut Ui<Msg>, flow: Flow, idx: &mut usize) -> El<Msg> {
        let th = ui.th;
        let hid_ = hid(("chead", flow));
        let p = self.page_rise(ui, hid_, *idx as f32, 0.5, 0.045);
        *idx += 1;
        let (op, ty, sc) = rise(p);
        let list: Vec<Device> = self.visible_devices(flow).into_iter().cloned().collect();
        let head = El::new()
            .key(hid_)
            .row()
            .center()
            .h(HDR_H)
            .shrink(0.0)
            .pad(0.0, 2.0, 0.0, 2.0)
            .op(op)
            .xf(Xf { ty, sx: sc, sy: sc, ..Xf::default() })
            .child(El::text(upper(flow_name(flow)), TextStyle { ls: 0.5, ..bodyw(12.0, 600.0) }, th.text3));
        let mut sec = El::new().key(hid(("csec", flow))).col().gap(GAP).child(head);
        if list.is_empty() {
            let rec = flow == Flow::Recording;
            let eid = hid(("cempty", flow));
            let pr = ui.enter(eid, 0.5, 0.0);
            let (op, ty, sc) = rise(pr);
            sec = sec.child(
                El::new()
                    .key(eid)
                    .h(EMPTY_H)
                    .shrink(0.0)
                    .place_center()
                    .radius(10.0)
                    .ring(th.border, 1.0)
                    .op(op)
                    .xf(Xf { ty, sx: sc, sy: sc, ..Xf::default() })
                    .child(El::text(
                        if rec { "No inputs connected" } else { "No outputs connected" },
                        body(12.5),
                        th.text3,
                    )),
            );
        }
        let list = self.ordered(List::Cards(flow), list.into_iter().map(|d| (d.id.clone(), d)).collect());
        for (_, d) in &list {
            sec = sec.child(self.compact_row(ui, d, *idx));
            *idx += 1;
        }
        sec
    }

    fn compact_row(&mut self, ui: &mut Ui<Msg>, d: &Device, i: usize) -> El<Msg> {
        let th = ui.th;
        let now = ui.now;
        let id = hid(("crow", &d.id));
        let active = d.state == DevState::Active;
        let (is_def, comms) = self.role_state(d);
        // pulse when it becomes the default (not while entering)
        let was = self.rendered_default.insert(d.id.clone(), is_def).unwrap_or(is_def);
        if is_def && !was && !ui.is_new(id) && ui.age(id) > 0.5 {
            ui.trigger(id, "pulse");
        }
        let pending = self.pending.contains(&d.id);
        let hv = ui.hov(id);
        let pressed = ui.down_direct(id) && active;

        // ----- box
        let bg_t = if is_def {
            mix(th.accent, 0.07, th.surface)
        } else if hv {
            th.surface2
        } else {
            th.surface
        };
        let bg = ui.c(id, "bg", bg_t, 0.25, EASE);
        let inner = ui.sh(id, "in", ring(if hv { th.border2 } else { th.border }, 1.0), 0.25, EASE);
        let outer_t = if hv {
            Shs::of(&[sh(0.0, 0.0, 0.0, 0.0, TRANSPARENT), th.shadow.0[0], th.shadow.0[1]])
        } else {
            Shs::NONE
        };
        let outer = ui.sh(id, "out", outer_t, 0.25, EASE);
        let (ty_t, sc_t) = if pressed {
            (0.0, 0.985)
        } else if hv && active {
            (-1.0, 1.0)
        } else {
            (0.0, 1.0)
        };
        let td = if pressed { 0.1 } else { 0.35 };
        let mut ty = ui.f(id, "ty", ty_t, td, SPRING);
        let mut sc = ui.f(id, "sc", sc_t, td, SPRING);
        let op_t = if active {
            1.0
        } else if hv {
            0.85
        } else {
            0.62
        };
        let mut op = ui.f(id, "op", op_t, 0.3, EASE);
        // entering: rise .5s, staggered on a fresh view
        let page_age = (now - self.page_t0) as f32;
        let pe = if ui.age(id) + 0.03 >= page_age {
            ui.enter_at(page_age, 0.5, i as f32 * 0.045)
        } else {
            ui.enter(id, 0.5, 0.0)
        };
        if pe < 1.0 {
            let k = OUT.at(pe);
            op *= k;
            ty = 14.0 + (ty - 14.0) * k;
            sc = 0.985 + (sc - 0.985) * k;
        }
        // spotlight follows the mouse
        if ui.hov(id) {
            if let (Some((mx, my)), Some(r)) = (ui.mouse, ui.rect(id)) {
                self.spot.insert(d.id.clone(), (mx - r.x, my - r.y));
            }
        }
        let spot = self.spot.get(&d.id).copied();
        let spot_op = ui.f(id, "spot", if hv { 1.0 } else { 0.0 }, 0.3, EASE);
        let edge_op = ui.f(
            id,
            "edge",
            if is_def {
                if hv {
                    0.85
                } else {
                    0.55
                }
            } else {
                0.0
            },
            0.35,
            EASE,
        );
        let (faint, acc) = (th.accent_faint, th.accent);

        // ----- device icon
        let di = hid(("cdevicon", &d.id));
        let ic_bg = ui.c(di, "bg", if is_def { th.accent } else { th.surface2 }, 0.4, OUT);
        let ic_fg = ui.c(di, "fg", if is_def { th.on_accent } else { th.text2 }, 0.3, EASE);
        let ic_sh = ui.sh(
            di,
            "sh",
            if is_def { Shs::of(&[sh(0.0, 4.0, 12.0, 0.0, mix(th.accent, 0.45, TRANSPARENT))]) } else { Shs::NONE },
            0.4,
            EASE,
        );
        let isc = ui.f(di, "sc", if hv { 1.05 } else { 1.0 }, 0.45, SPRING);
        let irot = ui.f(di, "rot", if hv { -3.0 } else { 0.0 }, 0.45, SPRING);
        let gsc = ui.f(di, "gsc", if hv { 1.06 } else { 1.0 }, 0.45, SPRING);
        let spin_op = ui.f(di, "spin", if pending { 1.0 } else { 0.0 }, 0.2, EASE);
        let spin_rot = if spin_op > 0.0 {
            ui.mark_busy();
            loop_progress(ui.age(di), 0.8) * 360.0
        } else {
            0.0
        };
        let halo = ui.since(id, "pulse", 0.9).map(|a| OUT.at(a / 0.9));
        let halo_c = mix(th.accent, 0.6, TRANSPARENT);
        let dev_icon = El::new()
            .key(di)
            .wh(36.0, 36.0)
            .shrink(0.0)
            .radius(10.0)
            .bg(ic_bg)
            .outer(ic_sh)
            .place_center()
            .xf(Xf { rot: irot, sx: isc, sy: isc, ..Xf::default() })
            .paint(move |p, r| {
                if let Some(k) = halo {
                    let rr = RRect::new(r, 10.0);
                    p.outer(rr, &Shs::of(&[sh(0.0, 0.0, 0.0, 14.0 * k, halo_c.lerp(TRANSPARENT, k))]));
                }
            })
            .over(move |p, _| {
                if spin_op > 0.001 {
                    let m =
                        Xf { rot: spin_rot, ..Xf::default() }.matrix(22.0, 22.0).then(&Affine::translate(-4.0, -4.0));
                    p.group(m, spin_op, None, |p| {
                        p.raw(Cmd::TopBorder {
                            rr: RRect::new(Rect::new(0.0, 0.0, 44.0, 44.0), 13.0),
                            width: 2.0,
                            color: acc,
                        })
                    });
                }
            })
            .child(El::icon(form_icon(d.form), 18.0, ic_fg).xf(Xf::default().s(gsc)));

        // ----- name + markers
        let m1 = marker(
            ui,
            hid(("c-def", &d.id)),
            "check",
            th.accent_soft,
            th.badge_text,
            is_def,
            roles_label(RoleSel::Default, d.flow),
        );
        let m2 = marker(
            ui,
            hid(("c-comms", &d.id)),
            "phone",
            th.surface2,
            th.text2,
            comms,
            roles_label(RoleSel::Comms, d.flow),
        );
        let line1 = El::new()
            .row()
            .center()
            .gap(6.0)
            .h(20.0)
            .shrink(0.0)
            .child(El::text(title(d), ell(display(13.5, 600.0)), th.text).fill().tip(d.name.clone()))
            .child(m1)
            .child(m2);

        // ----- volume line
        let line2 = if active {
            let v = self.vol_state(d, now);
            let mute = self.mute_btn(ui, d, v.muted, 24.0, 15.0);
            let slider = self.vol_slider(ui, d, &v, 24.0, (3.0, 5.0));
            El::new()
                .key(hid(("vol", &d.id)))
                .row()
                .center()
                .gap(6.0)
                .h(24.0)
                .shrink(0.0)
                .barrier()
                .child(mute)
                .child(slider)
        } else {
            let txt = if d.state == DevState::Disabled { "Turned off in Windows" } else { "Nothing plugged in" };
            El::new().row().center().h(24.0).shrink(0.0).child(El::text(txt, body(12.0), th.text3))
        };

        let mut row = El::new()
            .key(id)
            .row()
            .center()
            .gap(12.0)
            .h(ROW_H)
            .shrink(0.0)
            .pad(8.0, 12.0, 8.0, 12.0)
            .radius(12.0)
            .bg(bg)
            .inner(inner)
            .outer(outer)
            .clip()
            .op(op)
            .xf(Xf { ty, sx: sc, sy: sc, ..Xf::default() })
            .leave(Leave { dur: 0.3, ease: IN, opacity: 0.0, scale: 0.94, tx: 0.0, ty: 0.0 })
            .flip(0.48, SPRING)
            .paint(move |p, r| {
                if spot_op > 0.001 {
                    let (mx, my) = spot.unwrap_or((r.w / 2.0, r.h / 2.0));
                    let paint = Paint::Radial {
                        cx: mx,
                        cy: my,
                        rx: 280.0,
                        ry: 280.0,
                        stops: vec![(0.0, faint), (0.45, faint.with_alpha(0.0))],
                    };
                    p.group(Affine::ID, spot_op, None, |p| p.fill_paint(RRect::new(r, 12.0), paint));
                }
            })
            .over(move |p, r| {
                if edge_op > 0.001 {
                    p.group(Affine::ID, edge_op, None, |p| p.inner(RRect::new(r, 12.0), &ring(acc, 1.5)));
                }
            })
            .child(dev_icon)
            .child(El::new().col().fill().child(line1).child(line2));
        if active {
            row = row.ripple().focusable().on_click(Msg::CardClick(d.id.clone()));
        } else {
            row = row.cursor(Cursor::Default).hover();
        }
        row
    }
}

/// A small round badge (the full cards' "Default" / "Communications" pills, icon only).
fn marker(ui: &mut Ui<Msg>, id: Id, icon: &'static str, bg: Color, fg: Color, show: bool, tip: String) -> El<Msg> {
    let sc = ui.f(id, "sc", if show { 1.0 } else { 0.5 }, 0.45, SPRING);
    let op = ui.f(id, "op", if show { 1.0 } else { 0.0 }, 0.25, EASE);
    let w = ui.f(id, "w", if show { 20.0 } else { 0.0 }, 0.4, OUT);
    let mr = ui.f(id, "mr", if show { 0.0 } else { -6.0 }, 0.4, OUT);
    let mut e = El::new()
        .key(id)
        .row()
        .place_center()
        .h(20.0)
        .w(w)
        .shrink(0.0)
        .mr(mr)
        .radius(10.0)
        .bg(bg)
        .op(op)
        .xf(Xf { sx: sc, sy: sc, ..Xf::default() })
        .child(El::icon(icon, 11.0, fg).shrink(0.0));
    if show {
        e = e.tip(tip);
    }
    let _ = tf::AlignItems::CENTER;
    e
}
