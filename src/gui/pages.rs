//! The view: one function per part of ui/index.html + app.js renderers.

use super::anim::*;
use super::app::*;
use super::color::*;
use super::dl::*;
use super::text::{self, TextStyle};
use super::theme::Theme;
use super::ui::*;
use super::w::*;
use crate::audio::{DevState, Device, Flow};
use crate::config::{Action, RoleSel};
use taffy as tf;

const RISE: (f32, f32) = (0.5, 0.04);

/// `@keyframes rise { from { opacity: 0; transform: translateY(14px) scale(.985) } }`, out, fill both.
pub fn rise(p: f32) -> (f32, f32, f32) {
    let k = OUT.at(p);
    (k, 14.0 * (1.0 - k), 0.985 + 0.015 * k)
}

impl App {
    /// Progress of a `.rise` that was rendered with the page (fresh), else 1.
    pub fn page_rise(&self, ui: &mut Ui<Msg>, id: Id, i: f32, dur: f32, step: f32) -> f32 {
        let page_age = (ui.now - self.page_t0) as f32;
        let age = ui.age(id);
        if age + 0.03 >= page_age {
            ui.enter_at(page_age, dur, i * step)
        } else {
            1.0
        }
    }

    pub fn view(&mut self, ui: &mut Ui<Msg>) -> El<Msg> {
        let th = ui.th;
        let now = ui.now;
        // `html.ready` (app-in) is set two animation frames after the first render, which
        // already started the page's own rise animations
        let t0 = *self.app_t0.get_or_insert(now + 0.032);
        let p = anim_progress((now - t0) as f32, 0.55, 0.0);
        if p < 1.0 {
            ui.mark_busy();
        }
        let k = OUT.at(p);
        let (w, h) = (ui.w, ui.h);
        let thc = th;
        let mut root = El::new().key(hid("root")).wh(w, h).paint(move |pt, r| page_bg(pt, r, &thc));
        let mut app = El::new()
            .key(hid("app"))
            .abs(Some(0.0), Some(0.0), None, None)
            .wh(w, h)
            .col()
            .op(k)
            .xf(Xf::default().s(0.985 + 0.015 * k));
        if self.s.is_some() {
            let compact = self.compact();
            let content = if compact { self.compact_content(ui) } else { self.content(ui) };
            let bar = self.titlebar(ui, compact);
            let mut main = El::new().row().fill().style(|s| s.min_size.height = tf::LengthPercentageAuto::length(0.0));
            if !compact {
                main = main.child(self.sidebar(ui));
            }
            app = app.child(bar).child(main.child(content));
        }
        root = root.child(app);
        root = root.child(self.layer(ui));
        root.child(self.toasts_el(ui))
    }

    // -------------------------------------------------------------- titlebar

    fn titlebar(&mut self, ui: &mut Ui<Msg>, compact: bool) -> El<Msg> {
        let th = ui.th;
        let brand = hid("brand");
        let bh = ui.hov(brand);
        let rot = ui.f(brand, "rot", if bh { -8.0 } else { 0.0 }, 0.6, SPRING);
        let sc = ui.f(brand, "sc", if bh { 1.08 } else { 1.0 }, 0.6, SPRING);
        let logo =
            El::new().wh(20.0, 20.0).shrink(0.0).xf(Xf { rot, sx: sc, sy: sc, ..Xf::default() }).paint(|p, _| {
                let k = 20.0 / 24.0;
                let g = Paint::Linear {
                    x0: k,
                    y0: k,
                    x1: 23.0 * k,
                    y1: 23.0 * k,
                    stops: vec![(0.0, hex("#6366f1")), (1.0, hex("#a855f7"))],
                };
                p.fill_paint(RRect::new(Rect::new(k, k, 22.0 * k, 22.0 * k), 6.0 * k), g);
                p.group(Affine::ID, 0.55, None, |p| p.icon("logo_lines", 0.0, 0.0, 20.0, WHITE, 1.6));
                p.icon_fill("logo_dots", 0.0, 0.0, 20.0, TRANSPARENT, 0.0, WHITE);
            });
        let brand_el = El::new().key(brand).row().center().gap(10.0).hover().child(logo).child(El::text(
            if compact { "Quick switch" } else { "Switchboard" },
            TextStyle { ls: 0.2, ..display(13.0, 600.0) },
            th.text2,
        ));
        let winbtn = |ui: &mut Ui<Msg>, name: &'static str, close: bool, msg: Msg| {
            let id = hid(("winbtn", name));
            let hv = ui.hov(id);
            let bg_t = if hv {
                if close {
                    hex("#c42b1c")
                } else {
                    th.surface2
                }
            } else {
                TRANSPARENT
            };
            let fg_t = if hv {
                if close {
                    WHITE
                } else {
                    th.text
                }
            } else {
                th.text2
            };
            let bg = ui.c(id, "bg", bg_t, 0.15, EASE);
            // black until the first state sets the theme (see nav_item)
            let boot = ui.f_from(id, "boot", 0.0, 1.0, 0.15, EASE);
            let fg = BLACK.lerp(ui.c(id, "fg", fg_t, 0.15, EASE), boot);
            let op = if ui.down(id) { 0.75 } else { 1.0 };
            El::new()
                .key(id)
                .w(46.0)
                .hpct(1.0)
                .place_center()
                .bg(bg)
                .op(op)
                .on_click(msg)
                .cursor(Cursor::Default)
                .child(El::new().wh(11.0, 11.0).paint(move |p, _| p.icon(name, 0.0, 0.0, 11.0, fg, 2.2)))
        };
        let min = winbtn(ui, "wmin", false, Msg::Minimize);
        let close = winbtn(ui, "wclose", true, Msg::Close);
        El::new()
            .key(hid("titlebar"))
            .row()
            .center()
            .justify(tf::JustifyContent::SPACE_BETWEEN)
            .h(44.0)
            .shrink(0.0)
            .pad(0.0, 0.0, 0.0, 16.0)
            .hover()
            .child(brand_el)
            .child(
                El::new()
                    .row()
                    .hpct(1.0)
                    .center()
                    .opt(compact.then(|| {
                        ibtn_icon(
                            ui,
                            hid("expand"),
                            "expand",
                            false,
                            "Open the full window",
                            Msg::SetSeg("window_mode", "full"),
                        )
                        .mr(4.0)
                    }))
                    .child(min)
                    .child(close),
            )
    }

    // -------------------------------------------------------------- sidebar

    fn sidebar(&mut self, ui: &mut Ui<Msg>) -> El<Msg> {
        let th = ui.th;
        let now = ui.now;
        let s = self.s.as_ref().unwrap();
        let auto_on = s.cfg.priority_playback.enabled || s.cfg.priority_recording.enabled;
        let counts = self.prev_counts.clone();
        let items: [(Page, &'static str, &'static str); 5] = [
            (Page::Playback, "speakers", "Output"),
            (Page::Recording, "microphone", "Input"),
            (Page::Hotkeys, "keyboard", "Hotkeys"),
            (Page::Auto, "auto", "Auto-switch"),
            (Page::Settings, "settings", "Settings"),
        ];
        let mut kids = Vec::new();
        // indicator (behind the items)
        let idx = self.page.index() as f32;
        let ity = ui.f(hid("navind"), "ty", 6.0 + idx * 40.0, 0.5, SPRING_SOFT);
        let ih = ui.f(hid("navind"), "h", 38.0, 0.3, OUT);
        let stretch = ui.f(hid("navind"), "st", if now - self.nav_t < 0.26 { 1.6 } else { 1.0 }, 0.35, SPRING);
        let (s2, bd, acc) = (th.surface2, th.border, th.accent);
        kids.push(
            El::new()
                .key(hid("navind"))
                .abs(Some(10.0), Some(0.0), Some(10.0), None)
                .h(ih)
                .xf(Xf { ty: ity, ..Xf::default() })
                .radius(6.0)
                .bg(s2)
                .ring(bd, 1.0)
                .paint(move |p, r| {
                    let m = Xf { sy: stretch, ..Xf::default() }
                        .matrix(3.0, 16.0)
                        .then(&Affine::translate(0.0, r.h / 2.0 - 8.0));
                    p.group(m, 1.0, None, |p| p.fill(RRect::new(Rect::new(0.0, 0.0, 3.0, 16.0), 3.0), acc));
                }),
        );
        for (i, (pg, icon, label)) in items.iter().enumerate() {
            let extra = match pg {
                Page::Playback | Page::Recording | Page::Hotkeys => {
                    let c = counts[i].clone().unwrap_or_default();
                    if c.is_empty() {
                        None
                    } else {
                        let cid = hid(("count", i));
                        let bump = ui.since(cid, "bump", 0.5).map(|a| a / 0.5);
                        let (sc, bg) = match bump {
                            Some(p) => (
                                keyframes(&[(0.0, 1.0), (0.4, 1.35), (1.0, 1.0)], p, SPRING),
                                keyframes(&[(0.0, th.surface2), (0.4, th.accent_soft), (1.0, th.surface2)], p, SPRING),
                            ),
                            None => (1.0, th.surface2),
                        };
                        Some(
                            El::new()
                                .key(cid)
                                .minw(20.0)
                                .h(18.0)
                                .pad(0.0, 6.0, 0.0, 6.0)
                                .shrink(0.0)
                                .radius(9.0)
                                .place_center()
                                .bg(bg)
                                .xf(Xf::default().s(sc))
                                .child(El::text(c, bodyw(11.0, 600.0), th.text2)),
                        )
                    }
                }
                Page::Auto => {
                    let did = hid("auto-dot");
                    // 1.0's dot is in the page's HTML without `.on`, which the first render adds:
                    // it springs in from scale(0) at startup
                    let sc = ui.f_from(did, "sc", 0.0, if auto_on { 1.0 } else { 0.0 }, 0.35, SPRING);
                    let ok = th.ok;
                    // `breathe` runs from the moment `.on` is set
                    let breathe = match ui.held(did, "on", auto_on) {
                        Some(age) => {
                            ui.mark_busy();
                            let p = loop_progress(age, 2.6);
                            keyframes(&[(0.0, 0.0), (0.5, 4.0), (1.0, 0.0)], p, EASE_IN_OUT)
                        }
                        None => 0.0,
                    };
                    let halo = mix(ok, 0.25, TRANSPARENT);
                    Some(El::new().key(did).wh(7.0, 7.0).shrink(0.0).xf(Xf::default().s(sc)).paint(move |p, r| {
                        let rr = RRect::new(r, 3.5);
                        let k = breathe / 4.0;
                        p.outer(rr, &Shs::of(&[sh(0.0, 0.0, 0.0, breathe, ok.lerp(halo, k))]));
                        p.fill(rr, ok);
                    }))
                }
                _ => None,
            };
            kids.push(self.nav_item(
                ui,
                hid(("nav", *pg)),
                icon,
                label,
                *pg == self.page,
                false,
                Msg::Go(*pg),
                extra,
                None,
            ));
        }
        kids.push(El::new().grow(1.0));
        kids.push(self.nav_item(
            ui,
            hid("open-sound"),
            "external",
            "Sound panel",
            false,
            true,
            Msg::SoundPanel,
            None,
            Some("Open the classic Windows Sound panel"),
        ));
        El::new().key(hid("nav")).col().gap(2.0).w(212.0).shrink(0.0).pad(6.0, 10.0, 12.0, 10.0).kids(kids)
    }

    #[allow(clippy::too_many_arguments)]
    fn nav_item(
        &self,
        ui: &mut Ui<Msg>,
        id: Id,
        icon: &'static str,
        label: &str,
        active: bool,
        subtle: bool,
        msg: Msg,
        extra: Option<El<Msg>>,
        tip: Option<&str>,
    ) -> El<Msg> {
        let th = ui.th;
        let hv = ui.hov(id);
        let dn = ui.down(id);
        let base = if subtle { th.text3 } else { th.text2 };
        let fg_t = if hv || active { th.text } else { base };
        // 1.0 styles the sidebar before its first state sets the theme, so every colour starts
        // black and transitions in (color .2s); the active icon's accent arrives a frame later,
        // and an oklab colour transitions in oklab
        let boot = ui.f_from(id, "boot", 0.0, 1.0, 0.2, EASE);
        let fg = BLACK.lerp(ui.c(id, "fg", fg_t, 0.2, EASE), boot);
        let bg = ui.c(id, "bg", if hv { th.surface } else { TRANSPARENT }, 0.2, EASE);
        // .ni has its own colour transition (accent when active, else the item's colour)
        let ic = ui.c(id, "ic", if active { th.accent_strong } else { fg_t }, 0.2, EASE);
        let ic = if active {
            let k = ui.fd_from(id, "boot-ni", 0.0, 1.0, 0.2, 0.008, EASE);
            mix(ic, k, BLACK)
        } else {
            BLACK.lerp(ic, boot)
        };
        let (tx, sc) = if dn {
            (0.0, 0.88)
        } else if hv {
            (1.0, 1.06)
        } else {
            (0.0, 1.0)
        };
        let tx = ui.f(id, "tx", tx, 0.35, SPRING);
        let sc = ui.f(id, "sc", sc, 0.35, SPRING);
        let fs = if subtle { 12.5 } else { 13.5 };
        let mut e = El::new()
            .key(id)
            .row()
            .center()
            .gap(12.0)
            .h(38.0)
            .shrink(0.0)
            .pad(0.0, 12.0, 0.0, 12.0)
            .radius(6.0)
            .bg(bg)
            .clip()
            .z(1)
            .ripple()
            .focusable()
            .on_click(msg)
            .child(El::icon(icon, 18.0, ic).xf(Xf { tx, sx: sc, sy: sc, ..Xf::default() }))
            .child(El::text(label, bodyw(fs, 500.0), fg).fill())
            .opt(extra);
        if let Some(t) = tip {
            e = e.tip(t);
        }
        e
    }

    // -------------------------------------------------------------- content

    fn content(&mut self, ui: &mut Ui<Msg>) -> El<Msg> {
        let th = ui.th;
        let now = ui.now;
        let mut kids = Vec::new();
        if let Some(n) = &self.notice {
            kids.push(self.notice_el(ui, n.text.clone(), n.t0, n.leaving));
        }
        let page = self.page;
        let vid = view_id(page);
        let body = match page {
            Page::Playback => self.devices_page(ui, Flow::Playback),
            Page::Recording => self.devices_page(ui, Flow::Recording),
            Page::Hotkeys => self.hotkeys_page(ui),
            Page::Auto => self.auto_page(ui),
            Page::Settings => self.settings_page(ui),
        };
        // view-in: the new page rises from 18px with --out
        let (op, ty) = match &self.vt {
            Some((_, t, dir)) => {
                let p = (((now - t) / 0.42) as f32).clamp(0.0, 1.0);
                let k = OUT.at(p);
                (k, 18.0 * dir * (1.0 - k))
            }
            None => (1.0, 0.0),
        };
        // Chromium composites both snapshots at whole pixels, flooring the animated
        // translation (measured: 10.54 draws at 10, -0.013 at -1)
        let ty = ty.floor();
        // the old page (::view-transition-old) fades up and away underneath the new one
        let old = self.vt.clone().and_then(|(g, t, dir)| {
            let p = (((now - t) / 0.16) as f32).clamp(0.0, 1.0);
            if p >= 1.0 {
                return None;
            }
            ui.mark_busy();
            let k = IN.at(p);
            let mut g = g;
            g.tf = g.tf.then(&Affine::translate(0.0, (-10.0 * dir * k).floor()));
            g.opacity = 1.0 - k;
            g.blur = 2.0 * k;
            Some(g)
        });
        kids.push(
            El::new()
                .key(vid)
                .over_old(old)
                .col()
                .grow(1.0)
                .basis0()
                .pad(26.0, 30.0, 40.0, 30.0)
                .scroll()
                .snap()
                .op(op)
                .xf(Xf { ty, ..Xf::default() })
                .child(body),
        );
        let (side, border) = (th.side, th.border);
        El::new()
            .key(hid("content"))
            .col()
            .fill()
            .radii([12.0, 0.0, 0.0, 0.0])
            .bg(side)
            .inner(Shs::of(&[sh(1.0, 1.0, 0.0, 0.0, border)]))
            .clip()
            .kids(kids)
    }

    fn notice_el(&self, ui: &mut Ui<Msg>, text: String, t0: f64, leaving: Option<f64>) -> El<Msg> {
        let th = ui.th;
        let now = ui.now;
        // drop .5s spring-soft from translateY(-12); lift .25s in to height 0
        let (mut op, mut ty, mut k_size) = {
            let p = anim_progress((now - t0) as f32, 0.5, 0.0);
            let k = SPRING_SOFT.at(p);
            if p < 1.0 {
                ui.mark_busy();
            }
            (k, -12.0 * (1.0 - k), 1.0)
        };
        if let Some(l) = leaving {
            let p = (((now - l) / 0.25) as f32).clamp(0.0, 1.0);
            let k = IN.at(p);
            op = 1.0 - k;
            ty = -10.0 * k;
            k_size = 1.0 - k;
            ui.mark_busy();
        }
        let x = ibtn_icon(ui, hid("notice-x"), "x", false, "Dismiss", Msg::DismissNotice);
        let inner = El::new()
            .row()
            .center()
            .gap(12.0)
            .pad(10.0 * k_size, 10.0 * k_size, 10.0 * k_size, 14.0 * k_size)
            .child(El::icon("info", 18.0, th.accent_strong))
            .child(El::text(text, wrapped(body(13.5)), th.text).fill())
            .child(x);
        let mut e = El::new()
            .key(hid("notice"))
            .margin(14.0 * k_size, 30.0, 0.0, 30.0)
            .shrink(0.0)
            .radius(10.0)
            .bg(th.accent_faint)
            .ring(th.accent_soft, 1.0)
            .op(op)
            .xf(Xf { ty, ..Xf::default() })
            .col()
            .child(inner.shrink(0.0));
        // `lift` animates height auto → 0, which CSS cannot interpolate: it flips at the
        // halfway point of the eased progress (margin and padding do shrink smoothly). The
        // box is not clipped, so its contents stay visible, fading, until it is removed.
        // With border-box sizing, height 0 cannot go below the padding (10 + 10, shrinking).
        // The flex row is centred in it, so the overflowing contents spill up and down evenly.
        if leaving.is_some() && k_size <= 0.5 {
            e = e.h(20.0 * k_size).justify(tf::JustifyContent::CENTER);
        }
        e
    }

    // -------------------------------------------------------------- page head

    pub fn page_head_pub(
        &self,
        ui: &mut Ui<Msg>,
        id: Id,
        title: &str,
        lead: Option<String>,
        right: Option<El<Msg>>,
    ) -> El<Msg> {
        let th = ui.th;
        let p = self.page_rise(ui, id, 0.0, RISE.0, RISE.1);
        let (op, ty, sc) = rise(p);
        let mut left = El::new().col().shrink(1.0).child(El::text(
            title,
            TextStyle { lh: Some(26.0 * 1.15), ls: -0.3, ..display(26.0, 600.0) },
            th.text,
        ));
        if let Some(l) = lead {
            left = left.child(El::text(l, wrapped(body(13.5)), th.text2).mt(6.0).maxw(560.0));
        }
        El::new()
            .key(id)
            .row()
            .items(tf::AlignItems::FLEX_END)
            .justify(tf::JustifyContent::SPACE_BETWEEN)
            .gap(16.0)
            .mb(20.0)
            .shrink(0.0)
            .op(op)
            .xf(Xf { ty, sx: sc, sy: sc, ..Xf::default() })
            .child(left)
            .opt(right)
    }

    pub fn empty_pub(
        &self,
        ui: &mut Ui<Msg>,
        id: Id,
        icon: &'static str,
        h3: &str,
        p: &str,
        action: Option<El<Msg>>,
    ) -> El<Msg> {
        let th = ui.th;
        let pr = ui.enter(id, 0.6, 0.0);
        let (op, ty, sc) = rise(pr);
        ui.mark_busy();
        let fl = loop_progress(ui.age(id), 4.0);
        let fy = keyframes(&[(0.0, 0.0), (0.5, -6.0), (1.0, 0.0)], fl, EASE_IN_OUT);
        let fr = keyframes(&[(0.0, 0.0), (0.5, 2.0), (1.0, 0.0)], fl, EASE_IN_OUT);
        let art = El::new()
            .wh(72.0, 72.0)
            .shrink(0.0)
            .radius(22.0)
            .place_center()
            .bg(th.surface2)
            .mb(16.0)
            .self_align(tf::AlignSelf::CENTER)
            .xf(Xf { ty: fy, rot: fr, ..Xf::default() })
            .child(El::icon(icon, 32.0, th.text3));
        El::new()
            .key(id)
            .col()
            .center()
            .pad(60.0, 20.0, 60.0, 20.0)
            .op(op)
            .xf(Xf { ty, sx: sc, sy: sc, ..Xf::default() })
            .child(
                El::new()
                    .col()
                    .center()
                    .child(art)
                    .child(El::text(h3, display(16.0, 600.0), th.text).mb(4.0))
                    .child(El::text(p, centered(wrapped(body(13.5))), th.text2).maxw(360.0).mb(18.0))
                    .opt(action),
            )
    }

    // -------------------------------------------------------------- devices

    fn devices_page(&mut self, ui: &mut Ui<Msg>, flow: Flow) -> El<Msg> {
        let s = self.settings().clone();
        let lead = if s.dual_switch {
            "Click a device to make it the default for apps and calls."
        } else {
            "Click a device to make it the default. Use ⋯ for the communications device."
        };
        let c1 = chip(
            ui,
            hid(("chip", flow, "show_disabled")),
            s.show_disabled,
            "Disabled",
            false,
            Some("Show devices that are switched off in Windows"),
            Msg::Filter("show_disabled"),
        );
        let c2 = chip(
            ui,
            hid(("chip", flow, "show_unplugged")),
            s.show_unplugged,
            "Unplugged",
            false,
            Some("Show devices with nothing plugged into their jack"),
            Msg::Filter("show_unplugged"),
        );
        let head = self.page_head_pub(
            ui,
            hid(("head", flow)),
            flow_name(flow),
            Some(lead.to_string()),
            Some(El::new().row().gap(6.0).shrink(0.0).child(c1).child(c2)),
        );
        let list: Vec<(String, Device)> =
            self.visible_devices(flow).into_iter().map(|d| (d.id.clone(), d.clone())).collect();
        let list = self.ordered(List::Cards(flow), list);
        let n = list.len();
        let mut cards = Vec::new();
        for (i, (_, d)) in list.iter().enumerate() {
            cards.push(self.card(ui, d, i));
        }
        let grid = El::new().key(App::container_id(List::Cards(flow))).grid_auto(290.0, 12.0, false).kids(cards);
        let mut page = El::new().col().child(head).child(grid);
        if n == 0 {
            let rec = flow == Flow::Recording;
            page = page.child(self.empty_pub(
                ui,
                hid(("empty", flow)),
                if rec { "microphone" } else { "speakers" },
                if rec { "No inputs connected" } else { "No outputs connected" },
                "Plug something in and it will show up here instantly.",
                None,
            ));
        }
        page
    }

    /// (default, communications default), with a click that has not been confirmed yet applied.
    pub fn role_state(&self, d: &Device) -> (bool, bool) {
        match &self.opt_default {
            Some((f, oid, sd, sc)) if *f == d.flow => {
                (if *sd { *oid == d.id } else { d.default }, if *sc { *oid == d.id } else { d.comms })
            }
            _ => (d.default, d.comms),
        }
    }

    fn card(&mut self, ui: &mut Ui<Msg>, d: &Device, i: usize) -> El<Msg> {
        let th = ui.th;
        let now = ui.now;
        let id = hid(("card", &d.id));
        let list = List::Cards(d.flow);
        let active = d.state == DevState::Active;
        let inactive = !active;
        let (is_def, comms) = self.role_state(d);
        // pulse when it becomes the default (not while entering)
        let was = self.rendered_default.insert(d.id.clone(), is_def).unwrap_or(is_def);
        if is_def && !was && !ui.is_new(id) && ui.age(id) > 0.5 {
            ui.trigger(id, "pulse");
        }
        let pending = self.pending.contains(&d.id);
        let any_drag = self.drag.is_some();
        let dragging = self.drag.as_ref().is_some_and(|x| x.list == list && x.key == d.id);
        let dropping = self.drop.as_ref().is_some_and(|x| x.key == d.id);
        let hv = ui.hov(id) && (!any_drag || dragging);
        let pressed = ui.down_direct(id) && active;
        let no_tr = dragging || dropping;
        let tr = |d: f32| if no_tr { 0.0 } else { d };

        // ----- box
        let bg_t = if dragging {
            th.lift
        } else if is_def {
            mix(th.accent, 0.07, th.surface)
        } else if hv {
            th.surface2
        } else {
            th.surface
        };
        let bg = ui.c(id, "bg", bg_t, tr(0.25), EASE);
        let inner_t = if dragging { Shs::NONE } else { ring(if hv { th.border2 } else { th.border }, 1.0) };
        let outer_t = if dragging {
            let (a, b) = if th.dark { (0.45, 0.25) } else { (0.16, 0.08) };
            Shs::of(&[
                sh(0.0, 0.0, 0.0, 1.5, th.accent),
                sh(0.0, 18.0, 50.0, 0.0, rgba(0, 0, 0, a)),
                sh(0.0, 4.0, 12.0, 0.0, rgba(0, 0, 0, b)),
            ])
        } else if hv {
            Shs::of(&[sh(0.0, 0.0, 0.0, 0.0, TRANSPARENT), th.shadow.0[0], th.shadow.0[1]])
        } else {
            Shs::NONE
        };
        let inner = ui.sh(id, "in", inner_t, tr(0.25), EASE);
        let outer = ui.sh(id, "out", outer_t, tr(0.25), EASE);
        let (ty_t, sc_t) = if pressed {
            (0.0, 0.985)
        } else if hv && !inactive && !(any_drag && !dragging) {
            (-2.0, 1.0)
        } else {
            (0.0, 1.0)
        };
        let td = tr(if pressed { 0.1 } else { 0.35 });
        let mut ty = ui.f(id, "ty", ty_t, td, SPRING);
        let mut sc = ui.f(id, "sc", sc_t, td, SPRING);
        let op_t = if inactive {
            if hv {
                0.85
            } else {
                0.62
            }
        } else {
            1.0
        };
        let mut op = ui.f(id, "op", op_t, tr(0.3), EASE);
        // entering: rise .5s, 45 ms stagger on a fresh page
        let page_age = (now - self.page_t0) as f32;
        let pe = if ui.age(id) + 0.03 >= page_age {
            ui.enter_at(page_age, 0.5, i as f32 * 0.045)
        } else {
            ui.enter(id, 0.5, 0.0)
        };
        if pe < 1.0 && !dragging {
            let k = OUT.at(pe);
            op *= k;
            ty = 14.0 + (ty - 14.0) * k;
            sc = 0.985 + (sc - 0.985) * k;
        }
        let mut xf = Xf { ty, sx: sc, sy: sc, ..Xf::default() };
        if let Some(x) = self.drag_xf(ui, list, &d.id) {
            xf = x;
            op = 1.0;
        } else if let Some(x) = self.drop_xf(ui, &d.id) {
            xf = x;
            ui.mark_busy();
        }

        // spotlight follows the mouse
        if ui.hov(id) {
            if let (Some((mx, my)), Some(r)) = (ui.mouse, ui.rect(id)) {
                self.spot.insert(d.id.clone(), (mx - r.x, my - r.y));
            }
        }
        let spot = self.spot.get(&d.id).copied();
        let spot_op = ui.f(id, "spot", if hv && !dragging { 1.0 } else { 0.0 }, tr(0.3), EASE);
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
            tr(0.35),
            EASE,
        );
        let faint = th.accent_faint;
        let acc = th.accent;

        // ----- grip
        let grip = self.grip(ui, list, &d.id, hv || dragging, true);

        // ----- card-top
        let di = hid(("devicon", &d.id));
        let ic_bg = ui.c(di, "bg", if is_def { th.accent } else { th.surface2 }, 0.4, OUT);
        let ic_fg = ui.c(di, "fg", if is_def { th.on_accent } else { th.text2 }, 0.3, EASE);
        let ic_sh = ui.sh(
            di,
            "sh",
            if is_def { Shs::of(&[sh(0.0, 6.0, 18.0, 0.0, mix(th.accent, 0.45, TRANSPARENT))]) } else { Shs::NONE },
            0.4,
            EASE,
        );
        let ihv = hv && !dragging;
        let isc = ui.f(di, "sc", if ihv { 1.05 } else { 1.0 }, 0.45, SPRING);
        let irot = ui.f(di, "rot", if ihv { -3.0 } else { 0.0 }, 0.45, SPRING);
        let gsc = ui.f(di, "gsc", if ihv { 1.06 } else { 1.0 }, 0.45, SPRING);
        let spin_op = ui.f(di, "spin", if pending { 1.0 } else { 0.0 }, 0.2, EASE);
        let spin_rot = if spin_op > 0.0 {
            ui.mark_busy();
            loop_progress(ui.age(di), 0.8) * 360.0
        } else {
            0.0
        };
        let halo = ui.since(id, "pulse", 0.9).map(|a| OUT.at(a / 0.9));
        let halo_c = mix(th.accent, 0.6, TRANSPARENT);
        let form = form_icon(d.form);
        let dev_icon = El::new()
            .key(di)
            .wh(42.0, 42.0)
            .shrink(0.0)
            .radius(12.0)
            .bg(ic_bg)
            .outer(ic_sh)
            .place_center()
            .xf(Xf { rot: irot, sx: isc, sy: isc, ..Xf::default() })
            .paint(move |p, r| {
                if let Some(k) = halo {
                    let rr = RRect::new(r, 12.0);
                    p.outer(rr, &Shs::of(&[sh(0.0, 0.0, 0.0, 16.0 * k, halo_c.lerp(TRANSPARENT, k))]));
                }
            })
            .over(move |p, _| {
                if spin_op > 0.001 {
                    let m =
                        Xf { rot: spin_rot, ..Xf::default() }.matrix(50.0, 50.0).then(&Affine::translate(-4.0, -4.0));
                    p.group(m, spin_op, None, |p| {
                        p.raw(Cmd::TopBorder {
                            rr: RRect::new(Rect::new(0.0, 0.0, 50.0, 50.0), 15.0),
                            width: 2.0,
                            color: acc,
                        })
                    });
                }
            })
            .child(El::icon(form, 21.0, ic_fg).xf(Xf::default().s(gsc)));
        let dev_text = El::new()
            .key(hid(("devtext", &d.id)))
            .col()
            .fill()
            .tip(d.name.clone())
            .child(El::text(title(d), ell(display(14.5, 600.0)), th.text))
            .child(El::text(sub(d), ell(body(12.5)), th.text3));
        let star_on = if self.recently(&format!("fav:{}", d.id), 1500.0, now) {
            self.star_local.get(&d.id).copied().unwrap_or(false)
        } else {
            self.is_fav(d)
        };
        let sid = hid(("star", &d.id));
        let pop = ui.since(sid, "pop", 0.55).map(|a| a / 0.55);
        let star_col = hex("#fbbf24");
        let star = ibtn(
            ui,
            sid,
            32.0,
            17.0,
            false,
            if star_on { star_col } else { th.text3 },
            if star_on { Some(star_col) } else { None },
            |_, fg| {
                let (psc, prot) = match pop {
                    Some(p) => (
                        keyframes(&[(0.0, 1.0), (0.3, 1.5), (1.0, 1.0)], p, SPRING),
                        keyframes(&[(0.0, 0.0), (0.3, -12.0), (1.0, 0.0)], p, SPRING),
                    ),
                    None => (1.0, 0.0),
                };
                El::new()
                    .wh(17.0, 17.0)
                    .xf(Xf { rot: prot, sx: psc, sy: psc, ..Xf::default() })
                    .svg_hit("star", star_on)
                    .paint(move |p, _| {
                        if star_on {
                            p.icon_fill("star", 0.0, 0.0, 17.0, fg, 2.0, star_col);
                        } else {
                            p.icon("star", 0.0, 0.0, 17.0, fg, 2.0);
                        }
                    })
            },
        )
        .tip("Favourite: pinned in the tray menu and used by cycle hotkeys")
        .on_click(Msg::Star(d.id.clone()));
        let more = ibtn_icon(ui, hid(("more", &d.id)), "more", false, "More options", Msg::MoreMenu(d.id.clone()));
        let aop = ui.f(hid(("actions", &d.id)), "op", if hv { 1.0 } else { 0.55 }, 0.2, EASE);
        let actions =
            El::new().key(hid(("actions", &d.id))).row().gap(2.0).shrink(0.0).op(aop).barrier().child(star).child(more);
        let top = El::new().row().center().gap(12.0).child(dev_icon).child(dev_text).child(actions);

        // ----- badges
        let state_txt = match d.state {
            DevState::Disabled => "Disabled",
            DevState::Unplugged => "Unplugged",
            _ => "",
        };
        let b1 = badge(ui, hid(("b-def", &d.id)), Some("check"), "Default", th.accent_soft, th.badge_text, is_def);
        let b2 = badge(ui, hid(("b-comms", &d.id)), Some("phone"), "Communications", th.surface2, th.text2, comms);
        let last = self.badge_state.entry(d.id.clone()).or_default();
        if !state_txt.is_empty() {
            *last = state_txt.to_string();
        }
        let st_label = last.clone();
        let b3 = badge(ui, hid(("b-state", &d.id)), None, &st_label, th.surface2, th.text3, !state_txt.is_empty());
        let badges = El::new().row().wrap().gap(6.0).margin(10.0, 0.0, 2.0, 0.0).child(b1).child(b2).child(b3);

        // .card is display:block: the badges' bottom margin collapses into the volume row's top margin
        let mut card = El::new()
            .key(id)
            .block()
            .pad(14.0, 14.0, 12.0, 14.0)
            .radius(14.0)
            .bg(bg)
            .inner(inner)
            .outer(outer)
            .clip()
            .op(op)
            .xf(xf)
            .z(if dragging {
                30
            } else if dropping {
                29
            } else {
                0
            })
            .leave(Leave { dur: 0.3, ease: IN, opacity: 0.0, scale: 0.94, tx: 0.0, ty: 0.0 })
            .on_ctx(Msg::CardMenu(d.id.clone()))
            .paint(move |p, r| {
                if spot_op > 0.001 {
                    let (mx, my) = spot.unwrap_or((r.w / 2.0, r.h / 2.0));
                    let paint = Paint::Radial {
                        cx: mx,
                        cy: my,
                        rx: 360.0,
                        ry: 360.0,
                        stops: vec![(0.0, faint), (0.45, faint.with_alpha(0.0))],
                    };
                    p.group(Affine::ID, spot_op, None, |p| p.fill_paint(RRect::new(r, 14.0), paint));
                }
            })
            .over(move |p, r| {
                if edge_op > 0.001 {
                    p.group(Affine::ID, edge_op, None, |p| p.inner(RRect::new(r, 14.0), &ring(acc, 1.5)));
                }
            })
            .child(grip)
            .child(top)
            .child(badges);
        if !dragging {
            card = card.flip(0.48, SPRING);
        }
        if active {
            card = card.ripple().on_click(Msg::CardClick(d.id.clone()));
            card = card.child(self.vol_row(ui, d));
        } else {
            card = card.cursor(Cursor::Default).hover();
            let txt = if d.state == DevState::Disabled { "Turned off in Windows" } else { "Nothing plugged in" };
            let mut row = El::new()
                .row()
                .center()
                .justify(tf::JustifyContent::SPACE_BETWEEN)
                .gap(8.0)
                .mt(8.0)
                .h(30.0)
                .key(hid(("inactive", &d.id)))
                .barrier()
                .child(El::text(txt, body(12.5), th.text3));
            if d.state == DevState::Disabled {
                row = row.child(btn(
                    ui,
                    hid(("enable", &d.id)),
                    Btn::Quiet,
                    true,
                    Some("power"),
                    "Enable",
                    false,
                    Msg::Enable(d.id.clone()),
                ));
            }
            card = card.child(row);
        }
        card
    }

    pub fn vol_state(&self, d: &Device, now: f64) -> VolState {
        let lv = self.levels.get(&d.id);
        let (lvol, lmuted, shown) = lv.map_or((d.volume, d.muted, 0.0), |l| (l.vol, l.muted, l.shown));
        let muted = if self.recently(&format!("mute:{}", d.id), 700.0, now) {
            self.mute_local.get(&d.id).copied().unwrap_or(lmuted)
        } else {
            lmuted
        };
        let val = if self.recently(&format!("vol:{}", d.id), 700.0, now) {
            self.vol_local.get(&d.id).copied().unwrap_or((lvol * 100.0).round())
        } else {
            (lvol * 100.0).round()
        };
        VolState { muted, val, shown }
    }

    /// `.mute`: the speaker / microphone button that crossfades to its struck-through twin.
    pub fn mute_btn(&mut self, ui: &mut Ui<Msg>, d: &Device, muted: bool, size: f32, icon_px: f32) -> El<Msg> {
        let th = ui.th;
        let mid = hid(("mute", &d.id));
        let rec = d.flow == Flow::Recording;
        let (on_icon, off_icon) = if rec { ("microphone", "micoff") } else { ("speakers", "muted") };
        let on_op = ui.f(mid, "onop", if muted { 0.0 } else { 1.0 }, 0.2, EASE);
        let on_sc = ui.f(mid, "onsc", if muted { 0.4 } else { 1.0 }, 0.4, SPRING);
        let on_rot = ui.f(mid, "onrot", if muted { 45.0 } else { 0.0 }, 0.4, SPRING);
        let off_op = ui.f(mid, "offop", if muted { 1.0 } else { 0.0 }, 0.2, EASE);
        let off_sc = ui.f(mid, "offsc", if muted { 1.0 } else { 0.4 }, 0.4, SPRING);
        let off_rot = ui.f(mid, "offrot", if muted { 0.0 } else { -45.0 }, 0.4, SPRING);
        ibtn(
            ui,
            mid,
            size,
            icon_px,
            false,
            if muted { th.err } else { th.text3 },
            if muted { Some(th.err) } else { None },
            move |_, fg| {
                El::new().wh(icon_px, icon_px).paint(move |p, _| {
                    let m1 = Xf { rot: on_rot, sx: on_sc, sy: on_sc, ..Xf::default() }.matrix(icon_px, icon_px);
                    p.group(m1, on_op, None, |p| p.icon(on_icon, 0.0, 0.0, icon_px, fg, 2.0));
                    let m2 = Xf { rot: off_rot, sx: off_sc, sy: off_sc, ..Xf::default() }.matrix(icon_px, icon_px);
                    p.group(m2, off_op, None, |p| p.icon(off_icon, 0.0, 0.0, icon_px, fg, 2.0));
                })
            },
        )
        .tip(if muted { "Unmute" } else { "Mute" })
        .on_click(Msg::Mute(d.id.clone()))
    }

    /// `.slider`: the volume track with its live level meter and thumb. `track` is the
    /// (rest, hover) thickness; the thumb is always 18px.
    pub fn vol_slider(&mut self, ui: &mut Ui<Msg>, d: &Device, v: &VolState, h: f32, track: (f32, f32)) -> El<Msg> {
        let th = ui.th;
        let VolState { muted, val, shown } = *v;
        let slid = hid(("slider", &d.id));
        let drag = self.vol_drag.as_ref().is_some_and(|v| v.0 == d.id);
        let shv = ui.hov(slid) || drag;
        let sdn = ui.down(slid);
        let track_h = ui.f(slid, "th", if shv { track.1 } else { track.0 }, 0.25, SPRING);
        let lvl = if muted { 0.0 } else { shown.sqrt() * val };
        let lvl = ui.f(slid, "lvl", lvl, 0.07, LINEAR);
        let thumb_ring = if muted { th.text3 } else { th.accent };
        let th_t = if sdn {
            (
                Shs::of(&[sh(0.0, 0.0, 0.0, 6.0, th.accent_faint), sh(0.0, 2.0, 8.0, 0.0, rgba(0, 0, 0, 0.4))]),
                Shs::of(&[sh(0.0, 0.0, 0.0, 6.0, thumb_ring)]),
                0.95,
            )
        } else if shv {
            (
                Shs::of(&[sh(0.0, 0.0, 0.0, 1.0, th.border2), sh(0.0, 2.0, 8.0, 0.0, rgba(0, 0, 0, 0.4))]),
                Shs::of(&[sh(0.0, 0.0, 0.0, 4.0, thumb_ring)]),
                1.12,
            )
        } else {
            (
                Shs::of(&[sh(0.0, 0.0, 0.0, 1.0, th.border2), sh(0.0, 2.0, 6.0, 0.0, rgba(0, 0, 0, 0.35))]),
                Shs::of(&[sh(0.0, 0.0, 0.0, 5.0, thumb_ring)]),
                1.0,
            )
        };
        let t_out = ui.sh(slid, "tout", th_t.0, 0.25, SPRING);
        let t_in = ui.sh(slid, "tin", th_t.1, 0.25, SPRING);
        let t_sc = ui.f(slid, "tsc", th_t.2, 0.3, SPRING);
        let (track_c, fill, thumb_bg) = (th.track, if muted { th.text3 } else { th.accent }, th.thumb);
        let dark = th.dark;
        let meter_end = if dark { mix(WHITE, 0.75, th.accent) } else { mix(BLACK, 0.3, th.accent) };
        let acc = th.accent;
        El::new()
            .key(slid)
            .fill()
            .h(h)
            .on_down(Msg::VolDown(d.id.clone()))
            .on_wheel(Msg::VolWheel(d.id.clone()))
            .cursor(Cursor::Pointer)
            .paint(move |p, r| {
                let ty = (r.h - track_h) / 2.0;
                let tr = Rect::new(0.0, ty, r.w, track_h);
                p.group(Affine::ID, 1.0, Some(RRect::new(tr, 2.0)), |p| {
                    p.fill(RRect::new(tr, 2.0), track_c);
                    p.fill(RRect::new(Rect::new(0.0, ty, r.w * val / 100.0, track_h), 2.0), fill);
                    let mw = r.w * lvl / 100.0;
                    if mw > 0.5 {
                        let mr = Rect::new(0.0, ty, mw, track_h);
                        if dark {
                            // mix-blend-mode: screen over the fill and the track, at 85%
                            let fill_w = r.w * val / 100.0;
                            let over_fill = screen_over(fill, meter_end, 1.0);
                            let _ = over_fill;
                            let stops = vec![(0.0, meter_end.with_alpha(0.0)), (1.0, meter_end)];
                            let g = Paint::Linear { x0: 0.0, y0: 0.0, x1: mw, y1: 0.0, stops };
                            p.group(Affine::ID, 0.85, None, |p| p.raw(Cmd::Fill(RRect::new(mr, 2.0), g)));
                            let _ = (fill_w, acc);
                        } else {
                            let stops = vec![(0.0, meter_end.with_alpha(0.0)), (1.0, meter_end)];
                            let g = Paint::Linear { x0: 0.0, y0: 0.0, x1: mw, y1: 0.0, stops };
                            p.group(Affine::ID, 0.6, None, |p| p.raw(Cmd::Fill(RRect::new(mr, 2.0), g)));
                        }
                    }
                });
                // thumb
                let x = (r.w - 18.0) * val / 100.0;
                let m = Xf::default().s(t_sc).matrix(18.0, 18.0).then(&Affine::translate(x, (r.h - 18.0) / 2.0));
                p.group(m, 1.0, None, |p| {
                    let rr = RRect::new(Rect::new(0.0, 0.0, 18.0, 18.0), 9.0);
                    p.outer(rr, &t_out);
                    p.fill(rr, thumb_bg);
                    p.inner(rr, &t_in);
                });
            })
    }

    fn vol_row(&mut self, ui: &mut Ui<Msg>, d: &Device) -> El<Msg> {
        let th = ui.th;
        let v = self.vol_state(d, ui.now);
        let mute = self.mute_btn(ui, d, v.muted, 30.0, 17.0);
        let slider = self.vol_slider(ui, d, &v, 30.0, (4.0, 6.0));
        let (drag, val) = (self.vol_drag.as_ref().is_some_and(|x| x.0 == d.id), v.val);
        let num_c = ui.c(hid(("volnum", &d.id)), "c", if drag { th.accent_strong } else { th.text2 }, 0.2, EASE);
        let num = El::text(
            format!("{}", val as i32),
            TextStyle { tnum: true, align: text::Align::Right, ..bodyw(12.5, 600.0) },
            num_c,
        )
        .w(30.0)
        .shrink(0.0);
        El::new()
            .key(hid(("vol", &d.id)))
            .row()
            .center()
            .gap(8.0)
            .mt(8.0)
            .barrier()
            .child(mute)
            .child(slider)
            .child(num)
    }

    pub fn grip(&self, ui: &mut Ui<Msg>, list: List, key: &str, parent_hover: bool, card: bool) -> El<Msg> {
        let th = ui.th;
        let id = hid(("grip", list, key));
        let hv = ui.hov(id);
        let dn = ui.down(id);
        let dragging = self.drag.as_ref().is_some_and(|d| d.list == list && d.key == key);
        let op_t = if hv && !dragging {
            1.0
        } else if parent_hover || dragging || ui.focused_visible(id) {
            0.7
        } else {
            0.0
        };
        let op = ui.f(id, "op", op_t, 0.2, EASE);
        let fg = ui.c(id, "fg", if hv { th.text } else { th.text3 }, 0.15, EASE);
        let bg = ui.c(id, "bg", if hv { th.surface3 } else { TRANSPARENT }, 0.15, EASE);
        let sc = ui.f(
            id,
            "sc",
            if dn {
                0.95
            } else if hv {
                1.1
            } else {
                1.0
            },
            0.3,
            SPRING,
        );
        let mut e = El::new()
            .key(id)
            .h(28.0)
            .shrink(0.0)
            .place_center()
            .bg(bg)
            .op(op)
            .xf(Xf::default().s(sc))
            .barrier()
            .focusable()
            .cursor(if dragging { Cursor::Grabbing } else { Cursor::Grab })
            .tip("Drag to reorder")
            .on_down(Msg::GripDown(list, key.to_string()))
            .child(
                El::new().wh(15.0, 15.0).paint(move |p, _| p.icon_fill("grip", 0.0, 0.0, 15.0, TRANSPARENT, 0.0, fg)),
            );
        if card {
            e = e.abs(Some(0.0), Some(21.0), None, None).w(14.0).radii([0.0, 5.0, 5.0, 0.0]).z(2);
        } else {
            e = e.w(18.0).radius(5.0);
        }
        e
    }

    // -------------------------------------------------------------- overlays

    fn layer(&mut self, ui: &mut Ui<Msg>) -> El<Msg> {
        let mut kids = Vec::new();
        let menus: Vec<(u64, bool)> =
            self.old_menus.iter().map(|m| (m.id, false)).chain(self.menu.iter().map(|m| (m.id, true))).collect();
        for (mid, live) in menus {
            let m = if live { self.menu.as_ref() } else { self.old_menus.iter().find(|m| m.id == mid) };
            if let Some(m) = m {
                let m = MenuSnap {
                    id: m.id,
                    items: m.items.clone(),
                    x: m.x,
                    y: m.y,
                    w: m.w,
                    ox: m.ox,
                    oy: m.oy,
                    t0: m.t0,
                    closing: m.closing,
                };
                kids.push(self.menu_el(ui, m, live));
            }
        }
        if self.old_editor.is_some() {
            kids.push(self.modal_el(ui, false));
        }
        if self.editor.is_some() {
            kids.push(self.modal_el(ui, true));
        }
        El::new().abs(Some(0.0), Some(0.0), None, None).wh(ui.w, ui.h).nohit_if(kids.is_empty()).kids(kids)
    }

    fn menu_el(&mut self, ui: &mut Ui<Msg>, m: MenuSnap, live: bool) -> El<Msg> {
        let th = ui.th;
        let now = ui.now;
        let id = hid(("menu", m.id));
        let (op, sc, ty) = match m.closing {
            Some(t) => {
                let p = (((now - t) / 0.14) as f32).clamp(0.0, 1.0);
                let k = IN.at(p);
                (1.0 - k, 1.0 - 0.04 * k, 0.0)
            }
            None => {
                let p = anim_progress((now - m.t0) as f32, 0.28, 0.0);
                let k = SPRING_SOFT.at(p);
                (k, 0.92 + 0.08 * k, -4.0 * (1.0 - k))
            }
        };
        ui.mark_busy();
        let mut kids = Vec::new();
        let mut i = 0usize;
        for (k, it) in m.items.iter().enumerate() {
            match it {
                MenuItem::Header(t) => kids.push(
                    El::text(upper(t), TextStyle { ls: 0.6, ..bodyw(11.0, 600.0) }, th.text3).pad(8.0, 10.0, 4.0, 10.0),
                ),
                MenuItem::Sep => kids.push(El::new().h(1.0).bg(th.border).margin(4.0, 6.0, 4.0, 6.0).shrink(0.0)),
                MenuItem::Item { label, icon, hint, danger, disabled, .. } => {
                    let iid = hid(("mi", m.id, k));
                    let hv = ui.hov(iid) && live && !disabled;
                    let pr = anim_progress((now - m.t0) as f32, 0.3, i as f32 * 0.018);
                    let (rop, rty, rsc) = rise(pr);
                    i += 1;
                    let bg = ui.c(iid, "bg", if hv { th.surface2 } else { TRANSPARENT }, 0.12, EASE);
                    let pl = ui.f(iid, "pl", if hv { 13.0 } else { 10.0 }, 0.2, OUT);
                    let fg = if *danger { th.err } else { th.text };
                    let ic = ui.c(
                        iid,
                        "ic",
                        if *danger {
                            th.err
                        } else if hv {
                            th.accent_strong
                        } else {
                            th.text2
                        },
                        0.15,
                        EASE,
                    );
                    let isc = ui.f(iid, "isc", if hv { 1.12 } else { 1.0 }, 0.3, SPRING);
                    let mut row = El::new()
                        .key(iid)
                        .row()
                        .center()
                        .gap(10.0)
                        .h(34.0)
                        .shrink(0.0)
                        .pad(0.0, 10.0, 0.0, pl)
                        .radius(6.0)
                        .bg(bg)
                        .clip()
                        .op(rop * if *disabled { 0.4 } else { 1.0 })
                        .xf(Xf { ty: rty, sx: rsc, sy: rsc, ..Xf::default() })
                        .nohit_if(*disabled || !live)
                        .ripple()
                        .on_click(Msg::MenuPick(k))
                        .child(El::icon(icon, 16.0, ic).xf(Xf::default().s(isc)))
                        .child(El::text(label.clone(), body(13.0), fg));
                    if let Some(h) = hint {
                        row = row.child(El::text(h.clone(), body(11.5), th.text3).ml_auto());
                    }
                    kids.push(row);
                }
            }
        }
        let (ox, oy) = (m.ox, m.oy);
        let rr_sh = th.shadow_lg;
        let b2 = th.border2;
        let pop = th.popover;
        El::new()
            .key(id)
            .abs(Some(m.x), Some(m.y), None, None)
            .w(m.w)
            .col()
            .pad1(5.0)
            .op(op)
            .xf(Xf { ty, sx: sc, sy: sc, ox, oy, ..Xf::default() })
            .radius(10.0)
            .layer()
            .nohit_if(!live)
            .hover()
            .on_down(Msg::Nop)
            .paint(move |p, r| {
                let rr = RRect::new(r, 10.0);
                p.outer(rr, &rr_sh);
                p.raw(Cmd::Backdrop { rr, blur: 30.0, saturate: 1.4 });
                p.fill(rr, pop);
                p.inner(rr, &ring(b2, 1.0));
            })
            .kids(kids)
    }

    fn toasts_el(&mut self, ui: &mut Ui<Msg>) -> El<Msg> {
        let th = ui.th;
        let now = ui.now;
        let mut kids = Vec::new();
        for t in &self.toasts {
            let id = hid(("toast", t.id));
            let (op, ty, sc) = match t.closing {
                Some(c) => {
                    let k = IN.at((((now - c) / 0.25) as f32).clamp(0.0, 1.0));
                    (1.0 - k, 10.0 * k, 1.0 - 0.05 * k)
                }
                None => {
                    let k = SPRING_SOFT.at(anim_progress((now - t.t0) as f32, 0.5, 0.0));
                    (k, 20.0 * (1.0 - k), 0.9 + 0.1 * k)
                }
            };
            let bar = (1.0 - ((now - t.t0) as f32 / t.dur)).clamp(0.0, 1.0);
            let col = if t.err { th.err } else { th.ok };
            let bar_c = if t.err { th.err } else { th.text };
            let (shl, b2, pop) = (th.shadow_lg, th.border2, th.popover);
            kids.push(
                El::new()
                    .key(id)
                    .row()
                    .center()
                    .gap(10.0)
                    .minw(260.0)
                    .maxw(520.0)
                    .pad(11.0, 14.0, 11.0, 14.0)
                    .shrink(0.0)
                    .op(op)
                    .xf(Xf { ty, sx: sc, sy: sc, ..Xf::default() })
                    .radius(10.0)
                    .layer()
                    .on_click(Msg::ToastClick(t.id))
                    .paint(move |p, r| {
                        let rr = RRect::new(r, 10.0);
                        p.outer(rr, &shl);
                        p.raw(Cmd::Backdrop { rr, blur: 30.0, saturate: 1.0 });
                        p.fill(rr, pop);
                        p.inner(rr, &ring(b2, 1.0));
                    })
                    .over(move |p, r| {
                        p.group(Affine::ID, 1.0, Some(RRect::new(r, 10.0)), |p| {
                            p.fill(RRect::new(Rect::new(0.0, r.h - 2.0, r.w * bar, 2.0), 0.0), bar_c.fade(0.35));
                        });
                    })
                    .child(El::icon(if t.err { "alert" } else { "check" }, 18.0, col))
                    .child(El::text(t.msg.clone(), wrapped(body(13.5)), th.text).shrink(1.0)),
            );
        }
        if !kids.is_empty() {
            ui.mark_busy();
        }
        El::new()
            .abs(Some(0.0), None, Some(0.0), Some(20.0))
            .col()
            .style(|s| s.flex_direction = tf::FlexDirection::ColumnReverse)
            .center()
            .gap(8.0)
            .nohit_if(kids.is_empty())
            .kids(kids)
    }
}

pub struct MenuSnap {
    pub id: u64,
    pub items: Vec<MenuItem>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub ox: f32,
    pub oy: f32,
    pub t0: f64,
    pub closing: Option<f64>,
}

/// `.badge` with its hide/show transition (scale, opacity, max-width, padding, margin).
fn badge(
    ui: &mut Ui<Msg>,
    id: Id,
    icon: Option<&'static str>,
    label: &str,
    bg: Color,
    fg: Color,
    show: bool,
) -> El<Msg> {
    let sc = ui.f(id, "sc", if show { 1.0 } else { 0.5 }, 0.45, SPRING);
    let op = ui.f(id, "op", if show { 1.0 } else { 0.0 }, 0.25, EASE);
    let maxw = ui.f(id, "mw", if show { 200.0 } else { 0.0 }, 0.4, OUT);
    let pad = ui.f(id, "pad", if show { 8.0 } else { 0.0 }, 0.4, OUT);
    let mr = ui.f(id, "mr", if show { 0.0 } else { -6.0 }, 0.4, OUT);
    let tw = text::lu(text::layout(label, &bodyw(11.5, 600.0), None).w);
    let content = tw + if icon.is_some() { 12.0 + 5.0 } else { 0.0 };
    let w = (content + 2.0 * pad).min(maxw).max(0.0);
    let mut row = El::new().row().center().gap(5.0).shrink(0.0);
    if let Some(i) = icon {
        row = row.child(El::icon(i, 12.0, fg));
    }
    row = row.child(El::text(label, bodyw(11.5, 600.0), fg));
    El::new()
        .key(id)
        .row()
        .center()
        .h(21.0)
        .w(w)
        .shrink(0.0)
        .pad(0.0, 0.0, 0.0, pad)
        .mr(mr)
        .radius(11.0)
        .bg(bg)
        .op(op)
        .xf(Xf { sx: sc, sy: sc, ox: 0.0, oy: 0.5, ..Xf::default() })
        .child(row)
}

#[derive(Clone, Copy)]
pub struct VolState {
    pub muted: bool,
    pub val: f32,
    pub shown: f32,
}

pub fn _theme_unused(_t: &Theme, _r: RoleSel, _a: &Action) {}
