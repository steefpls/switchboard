//! Hotkeys, Auto-switch and Settings pages, and the hotkey editor modal.

use super::anim::*;
use super::app::*;
use super::color::*;
use super::dl::*;
use super::text::{self, TextStyle};
use super::ui::*;
use super::w::*;
use crate::audio::{DevState, Flow};
use crate::config::{Action, RoleSel};
use taffy as tf;

fn rise(p: f32) -> (f32, f32, f32) {
    let k = OUT.at(p);
    (k, 14.0 * (1.0 - k), 0.985 + 0.015 * k)
}

pub const SETTINGS: &[(&str, &[SetDef])] = &[
    (
        "Startup",
        &[
            SetDef { k: "start_with_windows", icon: "rocket", t: "Start with Windows", d: "Runs quietly in the tray so your hotkeys always work.", seg: &[], dep: None },
            SetDef { k: "show_on_login", icon: "window", t: "Open the window at sign-in", d: "Otherwise it starts hidden in the tray.", seg: &[], dep: Some("start_with_windows") },
        ],
    ),
    (
        "Behaviour",
        &[
            SetDef {
                k: "dual_switch",
                icon: "phone",
                t: "Switch the calls device too",
                d: "Clicking a device also makes it the default for Discord, Teams, Zoom and other communication apps.",
                seg: &[],
                dep: None,
            },
            SetDef { k: "close_to_tray", icon: "tray", t: "Keep running when the window closes", d: "The close button sends Switchboard to the tray instead of quitting.", seg: &[], dep: None },
            SetDef {
                k: "tray_click",
                icon: "cycle",
                t: "Clicking the tray icon",
                d: "Right-click always opens the quick menu.",
                seg: &[("window", "Opens window"), ("cycle", "Next output")],
                dep: None,
            },
            SetDef {
                k: "tray_middle_click",
                icon: "cycle",
                t: "Middle-click the tray icon to switch output",
                d: "Steps through your favourite outputs, like the cycle hotkey.",
                seg: &[],
                dep: None,
            },
            SetDef {
                k: "tray_scroll_volume",
                icon: "speakers",
                t: "Scroll over the tray icon to change volume",
                d: "Adjusts the default output in 2% steps. Only while the pointer is over the icon.",
                seg: &[],
                dep: None,
            },
        ],
    ),
    (
        "On-screen display",
        &[
            SetDef {
                k: "osd",
                icon: "osd",
                t: "Show a popup when switching",
                d: "A small overlay when a hotkey or auto-switch changes devices. Stays hidden during fullscreen games.",
                seg: &[],
                dep: None,
            },
            SetDef {
                k: "osd_position",
                icon: "osd",
                t: "Popup position",
                d: "On the monitor your mouse is on.",
                seg: &[("bottom", "Bottom"), ("top", "Top")],
                dep: Some("osd"),
            },
        ],
    ),
    (
        "Appearance",
        &[
            SetDef {
                k: "theme",
                icon: "palette",
                t: "Theme",
                d: "Accent colour follows Windows.",
                seg: &[("system", "System"), ("dark", "Dark"), ("light", "Light")],
                dep: None,
            },
            SetDef {
                k: "window_mode",
                icon: "window",
                t: "Window",
                d: "Compact is a narrow list for switching devices quickly.",
                seg: &[("full", "Full"), ("compact", "Compact")],
                dep: None,
            },
        ],
    ),
];

pub struct SetDef {
    pub k: &'static str,
    pub icon: &'static str,
    pub t: &'static str,
    pub d: &'static str,
    pub seg: &'static [(&'static str, &'static str)],
    pub dep: Option<&'static str>,
}

pub fn setting_bool(s: &crate::config::Settings, k: &str) -> bool {
    match k {
        "start_with_windows" => s.start_with_windows,
        "show_on_login" => s.show_on_login,
        "close_to_tray" => s.close_to_tray,
        "dual_switch" => s.dual_switch,
        "tray_middle_click" => s.tray_middle_click,
        "tray_scroll_volume" => s.tray_scroll_volume,
        "osd" => s.osd,
        "show_disabled" => s.show_disabled,
        "show_unplugged" => s.show_unplugged,
        _ => false,
    }
}
pub fn setting_set_bool(s: &mut crate::config::Settings, k: &str, v: bool) {
    match k {
        "start_with_windows" => s.start_with_windows = v,
        "show_on_login" => s.show_on_login = v,
        "close_to_tray" => s.close_to_tray = v,
        "dual_switch" => s.dual_switch = v,
        "tray_middle_click" => s.tray_middle_click = v,
        "tray_scroll_volume" => s.tray_scroll_volume = v,
        "osd" => s.osd = v,
        "show_disabled" => s.show_disabled = v,
        "show_unplugged" => s.show_unplugged = v,
        _ => {}
    }
}
pub fn setting_str(s: &crate::config::Settings, k: &str) -> String {
    match k {
        "tray_click" => s.tray_click.clone(),
        "osd_position" => s.osd_position.clone(),
        "theme" => s.theme.clone(),
        "window_mode" => s.window_mode.clone(),
        _ => String::new(),
    }
}
pub fn setting_set_str(s: &mut crate::config::Settings, k: &str, v: &str) {
    match k {
        "tray_click" => s.tray_click = v.into(),
        "osd_position" => s.osd_position = v.into(),
        "theme" => s.theme = v.into(),
        "window_mode" => s.window_mode = v.into(),
        _ => {}
    }
}

impl App {
    fn fresh_rise(&self, ui: &mut Ui<Msg>, id: Id, delay: f32) -> (f32, f32, f32) {
        let page_age = (ui.now - self.page_t0) as f32;
        let p = if ui.age(id) + 0.03 >= page_age { ui.enter_at(page_age, 0.5, delay) } else { 1.0 };
        rise(p)
    }

    // -------------------------------------------------------------- hotkeys

    pub fn hotkeys_page(&mut self, ui: &mut Ui<Msg>) -> El<Msg> {
        let th = ui.th;
        let now = ui.now;
        let s = self.s.clone().unwrap();
        let add = btn(ui, hid("add-hk"), Btn::Primary, false, Some("plus"), "Add hotkey", false, Msg::AddHotkey);
        let head = self.page_head_pub(
            ui,
            hid(("head", "hotkeys")),
            "Hotkeys",
            Some("Shortcuts work everywhere, even with Switchboard closed to the tray. Devices are matched by name, so replugging or power-cycling never breaks them.".into()),
            Some(add),
        );
        let mut page = El::new().col().child(head);
        if s.cfg.hotkeys.is_empty() {
            let b = btn(
                ui,
                hid("add-hk2"),
                Btn::Primary,
                false,
                Some("plus"),
                "Add your first hotkey",
                false,
                Msg::AddHotkey,
            );
            page = page.child(self.empty_pub(
                ui,
                hid("hk-empty"),
                "keyboard",
                "No hotkeys yet",
                "Bind a key to jump straight to a device, cycle through your favourites, or mute your mic.",
                Some(b),
            ));
            return page;
        }
        let items: Vec<(String, crate::config::Hotkey)> =
            s.cfg.hotkeys.iter().map(|h| (h.id.to_string(), h.clone())).collect();
        let items = self.ordered(List::Hotkeys, items);
        let mut rows = Vec::new();
        for (i, (k, h)) in items.iter().enumerate() {
            let id = App::item_id(List::Hotkeys, k);
            let inf = s.hotkeys.iter().find(|x| x.id == h.id).cloned().unwrap_or_default();
            let (kind, label, tip) = if !h.enabled {
                (PillKind::Idle, "Off", None)
            } else if let Some(e) = &inf.error {
                (PillKind::Err, "Conflict", Some(e.clone()))
            } else if !inf.connected {
                (
                    PillKind::Idle,
                    "Not connected",
                    Some("Will work again as soon as this device is connected".to_string()),
                )
            } else {
                (PillKind::Ok, "Ready", None)
            };
            let hv = ui.hov(id);
            let any_drag = self.drag.is_some();
            let dragging = self.drag.as_ref().is_some_and(|d| d.list == List::Hotkeys && &d.key == k);
            let dropping = self.drop.as_ref().is_some_and(|d| &d.key == k);
            let hvx = hv && (!any_drag || dragging);
            let tr = |d: f32| if dragging || dropping { 0.0 } else { d };
            let bg = ui.c(
                id,
                "bg",
                if dragging {
                    th.lift
                } else if hvx {
                    th.surface2
                } else {
                    th.surface
                },
                tr(0.2),
                EASE,
            );
            let inner = ui.sh(
                id,
                "in",
                if dragging { Shs::NONE } else { ring(if hvx { th.border2 } else { th.border }, 1.0) },
                tr(0.2),
                EASE,
            );
            let outer_t = if dragging {
                let (a, b) = if th.dark { (0.45, 0.25) } else { (0.16, 0.08) };
                Shs::of(&[
                    sh(0.0, 0.0, 0.0, 1.5, th.accent),
                    sh(0.0, 18.0, 50.0, 0.0, rgba(0, 0, 0, a)),
                    sh(0.0, 4.0, 12.0, 0.0, rgba(0, 0, 0, b)),
                ])
            } else if hvx {
                Shs::of(&[sh(0.0, 0.0, 0.0, 0.0, TRANSPARENT), th.shadow.0[0], th.shadow.0[1]])
            } else {
                Shs::NONE
            };
            let outer = ui.sh(id, "out", outer_t, tr(0.2), EASE);
            // :hover's translateX(2px) stays on the dragged row until the first move sets its transform
            let tx = ui.f(id, "tx", if hvx && (!any_drag || dragging) { 2.0 } else { 0.0 }, tr(0.35), SPRING);
            let mut op = ui.f(id, "op", if h.enabled { 1.0 } else { 0.55 }, tr(0.3), EASE);
            let (rop, rty, rsc) = self.fresh_rise(ui, id, i as f32 * 0.04);
            op *= rop;
            let mut xf = Xf { tx, ty: rty, sx: rsc, sy: rsc, ..Xf::default() };
            if rop < 1.0 {
                xf.tx = tx;
            }
            // row-out when deleting
            if let Some(t) = self.hk_leaving.get(&h.id) {
                let k = IN.at((((now - t) / 0.32) as f32).clamp(0.0, 1.0));
                op *= 1.0 - k;
                xf.tx += 24.0 * k;
                ui.mark_busy();
            }
            if let Some(x) = self.drag_xf(ui, List::Hotkeys, k) {
                xf = x;
                op = if h.enabled { 1.0 } else { 0.55 };
            } else if let Some(x) = self.drop_xf(ui, k) {
                xf = x;
            }
            let grip = self.grip(ui, List::Hotkeys, k, hvx || dragging, false).mr(-6.0);
            let parts = combo_parts(h.mods, h.vk);
            let mut keys =
                El::new().row().center().gap(4.0).wrap().minw(150.0).shrink(0.0).kids(kbds(ui, id, 0, &parts));
            if h.mods == 0 {
                let wid = hid(("kwarn", h.id));
                let p = ui.enter(wid, 0.35, 0.0);
                let ty = keyframes(&[(0.0, 6.0), (1.0, 0.0)], p, SPRING);
                let sc = keyframes(&[(0.0, 0.7), (1.0, 1.0)], p, SPRING);
                keys = keys.child(
                    El::new()
                        .key(wid)
                        .wh(20.0, 20.0)
                        .ml(2.0)
                        .place_center()
                        .op(p.min(1.0))
                        .xf(Xf { ty, sx: sc, sy: sc, ..Xf::default() })
                        .tip(format!(
                            "No modifier key: while Switchboard runs, {} only switches audio and no longer reaches other apps",
                            vk_name(h.vk)
                        ))
                        .child(El::icon("alert", 15.0, th.warn)),
                );
            }
            let sub = hk_sub(&s, h);
            let rt = El::new()
                .col()
                .fill()
                .child(El::text(hk_title(h), ell(bodyw(13.5, 600.0)), th.text))
                .child(El::text(sub, ell(body(12.0)), th.text3));
            let pill_el = pill(&th, hid(("pill", h.id)), kind, label, tip).barrier();
            let tools_op = if hvx { 1.0 } else { 0.4 };
            let sw = switch(ui, hid(("hksw", h.id)), h.enabled, Msg::HkToggle(h.id)).tip("Enable or disable").mr(8.0);
            let edit = ibtn_icon(ui, hid(("hkedit", h.id)), "edit", false, "Edit", Msg::HkEdit(h.id));
            let del = ibtn_icon(ui, hid(("hkdel", h.id)), "trash", true, "Delete", Msg::HkDel(h.id));
            let eop = ui.f(hid(("hkedit", h.id)), "op", tools_op, 0.2, EASE);
            let dop = ui.f(hid(("hkdel", h.id)), "op", tools_op, 0.2, EASE);
            let tools = El::new()
                .key(hid(("tools", h.id)))
                .row()
                .center()
                .gap(2.0)
                .barrier()
                .child(sw)
                .child(edit.op(eop))
                .child(del.op(dop));
            let mut row = El::new()
                .key(id)
                .row()
                .center()
                .gap(14.0)
                .pad(12.0, 12.0, 12.0, 6.0)
                .radius(10.0)
                .bg(bg)
                .inner(inner)
                .outer(outer)
                .op(op)
                .xf(xf)
                .z(if dragging {
                    30
                } else if dropping {
                    29
                } else {
                    0
                })
                .on_click(Msg::HkRow(h.id))
                .cursor(Cursor::Default)
                .child(grip)
                .child(keys)
                .child(rt)
                .child(pill_el)
                .child(tools);
            if !dragging {
                row = row.flip(0.48, SPRING);
            }
            rows.push(row);
        }
        page.child(El::new().key(App::container_id(List::Hotkeys)).col().gap(8.0).kids(rows))
    }

    // -------------------------------------------------------------- auto-switch

    pub fn auto_page(&mut self, ui: &mut Ui<Msg>) -> El<Msg> {
        let head = self.page_head_pub(
            ui,
            hid(("head", "auto")),
            "Auto-switch",
            Some("Stop babysitting your audio. Rank your devices and Switchboard keeps the best connected one as the default, even when Windows picks something else.".into()),
            None,
        );
        let p1 = self.panel(ui, Flow::Playback, 0);
        let p2 = self.panel(ui, Flow::Recording, 1);
        El::new().col().child(head).child(El::new().grid_auto(320.0, 14.0, true).child(p1).child(p2))
    }

    fn panel(&mut self, ui: &mut Ui<Msg>, flow: Flow, i: usize) -> El<Msg> {
        let th = ui.th;
        let now = ui.now;
        let s = self.s.clone().unwrap();
        let p = s.cfg.priority(flow).clone();
        let id = hid(("panel", flow));
        let ring_c = ui.sh(id, "ring", ring(if p.enabled { th.accent_soft } else { th.border }, 1.0), 0.3, EASE);
        let (op, ty, sc) = self.fresh_rise(ui, id, (i + 1) as f32 * 0.04);
        let piid = hid(("panel-pi", flow));
        let pi_bg = ui.c(piid, "bg", if p.enabled { th.accent } else { th.surface2 }, 0.35, EASE);
        let pi_fg = ui.c(piid, "fg", if p.enabled { th.on_accent } else { th.text2 }, 0.35, EASE);
        let rec = flow == Flow::Recording;
        let head = El::new()
            .row()
            .center()
            .gap(12.0)
            .mb(6.0)
            .child(
                El::new().key(piid).wh(36.0, 36.0).shrink(0.0).radius(10.0).bg(pi_bg).place_center().child(El::icon(
                    if rec { "microphone" } else { "speakers" },
                    18.0,
                    pi_fg,
                )),
            )
            .child(El::text(format!("{} priority", flow_name(flow)), display(15.0, 600.0), th.text).fill())
            .child(
                switch(ui, hid(("prio-sw", flow)), p.enabled, Msg::PrioEnable(flow))
                    .tip("Turn auto-switching on or off"),
            );
        let list = List::Prio(flow);
        let items: Vec<(String, (usize, crate::config::DeviceRef))> =
            p.devices.iter().cloned().enumerate().map(|(k, r)| (r.id.clone(), (k, r))).collect();
        let items = self.ordered(list, items);
        let mut rows = Vec::new();
        for (rank, (key, (k, r))) in items.iter().enumerate() {
            let rid = App::item_id(list, key);
            let live = s.devices.iter().any(|d| d.id == r.id && d.state == DevState::Active);
            let hv = ui.hov(rid);
            let any_drag = self.drag.is_some();
            let dragging = self.drag.as_ref().is_some_and(|d| d.list == list && &d.key == key);
            let dropping = self.drop.as_ref().is_some_and(|d| &d.key == key);
            let hvx = hv && (!any_drag || dragging);
            let tr = |d: f32| if dragging || dropping { 0.0 } else { d };
            let bg = ui.c(
                rid,
                "bg",
                if dragging {
                    th.lift
                } else if hvx {
                    th.surface2
                } else {
                    th.surface
                },
                tr(0.2),
                EASE,
            );
            let outer = if dragging {
                let (a, b) = if th.dark { (0.45, 0.25) } else { (0.16, 0.08) };
                Shs::of(&[
                    sh(0.0, 0.0, 0.0, 1.5, th.accent),
                    sh(0.0, 18.0, 50.0, 0.0, rgba(0, 0, 0, a)),
                    sh(0.0, 4.0, 12.0, 0.0, rgba(0, 0, 0, b)),
                ])
            } else {
                Shs::NONE
            };
            let first = rank == 0;
            let rk = hid(("rank", flow, key));
            let rk_bg = ui.c(rk, "bg", if first { th.accent } else { th.surface2 }, 0.3, EASE);
            let rk_fg = ui.c(rk, "fg", if first { th.on_accent } else { th.text2 }, 0.3, EASE);
            let mut xf = Xf::default();
            if let Some(x) = self.drag_xf(ui, list, key) {
                xf = x;
            } else if let Some(x) = self.drop_xf(ui, key) {
                xf = x;
            }
            let leaving = self.prio_leaving.contains_key(&(flow, *k));
            let grip = self.grip(ui, list, key, hvx || dragging, false).mr(-4.0);
            let dot = if live { th.ok } else { th.text3 };
            let sub = format!("{} · {}", if live { "Connected" } else { "Not connected" }, r.iface);
            let subline = El::new()
                .row()
                .center()
                .child(El::new().wh(6.0, 6.0).shrink(0.0).mr(6.0).paint(move |p, rc| {
                    let rr = RRect::new(rc, 3.0);
                    if live {
                        p.outer(rr, &Shs::of(&[sh(0.0, 0.0, 6.0, 0.0, dot)]));
                    }
                    p.fill(rr, dot);
                }))
                .child(El::text(sub, ell(body(11.5)), th.text3).fill());
            let rm =
                ibtn(ui, hid(("prm", flow, key)), 28.0, 15.0, true, th.text3, None, |_, fg| El::icon("x", 15.0, fg))
                    .tip("Remove")
                    .on_click(Msg::PrioRm(flow, *k));
            let mut row = El::new()
                .key(rid)
                .row()
                .center()
                .gap(10.0)
                .pad(8.0, 8.0, 8.0, 4.0)
                .radius(9.0)
                .bg(bg)
                .inner(if dragging { Shs::NONE } else { ring(th.border, 1.0) })
                .outer(outer)
                .xf(xf)
                .nohit_if(leaving)
                .z(if dragging {
                    30
                } else if dropping {
                    29
                } else {
                    0
                })
                .child(grip)
                .child(
                    El::new().key(rk).wh(22.0, 22.0).shrink(0.0).radius(7.0).bg(rk_bg).place_center().child(El::text(
                        (rank + 1).to_string(),
                        bodyw(11.5, 700.0),
                        rk_fg,
                    )),
                )
                .child(
                    El::new()
                        .col()
                        .fill()
                        .child(El::text(ref_title(r), ell(bodyw(13.0, 600.0)), th.text))
                        .child(subline),
                )
                .child(rm);
            if !dragging {
                row = row.flip(0.48, SPRING);
            }
            rows.push(row);
        }
        let _ = now;
        let prio = if rows.is_empty() {
            El::new().key(App::container_id(list)).col().mb(10.0).child(
                El::text("No devices yet. Add the ones you care about, best first.", wrapped(body(12.0)), th.text3)
                    .mb(4.0),
            )
        } else {
            El::new().key(App::container_id(list)).col().gap(6.0).mb(10.0).kids(rows)
        };
        let add =
            btn(ui, hid(("prio-add", flow)), Btn::Normal, true, Some("plus"), "Add device", false, Msg::PrioAdd(flow));
        El::new()
            .key(id)
            .col()
            .pad1(18.0)
            .radius(14.0)
            .bg(th.surface)
            .inner(ring_c)
            .op(op)
            .xf(Xf { ty, sx: sc, sy: sc, ..Xf::default() })
            .child(head)
            .child(
                El::text(
                    "When a device higher on this list connects, Switchboard switches to it. When the current one disconnects, it falls back to the next one that's connected.",
                    wrapped(body(12.5)),
                    th.text3,
                )
                .mb(14.0),
            )
            .child(prio)
            .child(add.self_align(tf::AlignSelf::START))
    }

    // -------------------------------------------------------------- settings

    pub fn settings_page(&mut self, ui: &mut Ui<Msg>) -> El<Msg> {
        let th = ui.th;
        let s = self.s.clone().unwrap();
        let st = s.cfg.settings.clone();
        let head = self.page_head_pub(ui, hid(("head", "settings")), "Settings", None, None);
        let mut page = El::new().key(hid("settings-page")).col().child(head);
        let mut gi = 0usize;
        for (g, items) in SETTINGS {
            gi += 1;
            let gid = hid(("group", *g));
            let (op, ty, sc) = self.fresh_rise(ui, gid, gi as f32 * 0.04);
            let n = items.len();
            let mut group =
                El::new().key(gid).col().mb(22.0).op(op).xf(Xf { ty, sx: sc, sy: sc, ..Xf::default() }).child(
                    El::text(upper(g), TextStyle { ls: 0.5, ..bodyw(12.0, 600.0) }, th.text3)
                        .margin(0.0, 0.0, 8.0, 2.0),
                );
            for (k, it) in items.iter().enumerate() {
                let control = if !it.seg.is_empty() {
                    let v = setting_str(&st, it.k);
                    let key = it.k;
                    seg(ui, hid(("seg", it.k)), it.seg, &v, move |x| Msg::SetSeg(key, x))
                } else {
                    switch(ui, hid(("sw", it.k)), setting_bool(&st, it.k), Msg::SetSwitch(it.k))
                };
                let dep_off = it.dep.is_some_and(|d| !setting_bool(&st, d));
                group = group.child(self.set_row(
                    ui,
                    hid(("set", it.k)),
                    it.icon,
                    it.t,
                    it.d,
                    k,
                    n,
                    vec![control],
                    dep_off,
                ));
            }
            page = page.child(group);
        }
        gi += 1;
        let gid = hid(("group", "About"));
        let (op, ty, sc) = self.fresh_rise(ui, gid, gi as f32 * 0.04);
        let of = btn(ui, hid("open-folder"), Btn::Normal, true, Some("folder"), "Open folder", false, Msg::OpenFolder);
        let quit = btn(ui, hid("quit"), Btn::Danger, true, Some("power"), "Quit", false, Msg::Quit);
        let about = self.set_row(
            ui,
            hid("set-about"),
            "info",
            &format!("Switchboard {}", s.version),
            &format!("Settings: {}", s.config_path),
            0,
            1,
            vec![of, quit],
            false,
        );
        page.child(
            El::new()
                .key(gid)
                .col()
                .mb(22.0)
                .op(op)
                .xf(Xf { ty, sx: sc, sy: sc, ..Xf::default() })
                .child(
                    El::text("ABOUT", TextStyle { ls: 0.5, ..bodyw(12.0, 600.0) }, th.text3).margin(0.0, 0.0, 8.0, 2.0),
                )
                .child(about),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn set_row(
        &self,
        ui: &mut Ui<Msg>,
        id: Id,
        icon: &'static str,
        t: &str,
        d: &str,
        k: usize,
        n: usize,
        controls: Vec<El<Msg>>,
        dep_off: bool,
    ) -> El<Msg> {
        let th = ui.th;
        let hv = ui.hov(id) && !dep_off;
        let bg = ui.c(id, "bg", if hv { th.surface2 } else { th.surface }, 0.2, EASE);
        let siid = hid((id, "si"));
        let sc = ui.f(siid, "sc", if hv { 1.08 } else { 1.0 }, 0.4, SPRING);
        let rot = ui.f(siid, "rot", if hv { -4.0 } else { 0.0 }, 0.4, SPRING);
        let fg = ui.c(siid, "fg", if hv { th.accent_strong } else { th.text2 }, 0.2, EASE);
        let r = if n == 1 {
            [10.0; 4]
        } else if k == 0 {
            [10.0, 10.0, 0.0, 0.0]
        } else if k == n - 1 {
            [0.0, 0.0, 10.0, 10.0]
        } else {
            [0.0; 4]
        };
        El::new()
            .key(id)
            .row()
            .center()
            .gap(16.0)
            .pad(14.0, 16.0, 14.0, 16.0)
            .mt(if k > 0 { 2.0 } else { 0.0 })
            .radii(r)
            .bg(bg)
            .ring(th.border, 1.0)
            .op(if dep_off { 0.45 } else { 1.0 })
            .nohit_if(dep_off)
            .hover()
            .child(
                El::new()
                    .wh(34.0, 34.0)
                    .shrink(0.0)
                    .radius(9.0)
                    .bg(th.surface2)
                    .place_center()
                    .xf(Xf { rot, sx: sc, sy: sc, ..Xf::default() })
                    .child(El::icon(icon, 17.0, fg)),
            )
            .child(El::new().col().fill().child(El::text(t, bodyw(13.5, 500.0), th.text)).child(El::text(
                d,
                wrapped(body(12.0)),
                th.text3,
            )))
            .kids(controls)
    }

    // -------------------------------------------------------------- hotkey editor

    pub fn modal_el(&mut self, ui: &mut Ui<Msg>, live: bool) -> El<Msg> {
        let th = ui.th;
        let now = ui.now;
        let ed = if live { self.editor.as_ref() } else { self.old_editor.as_ref() };
        let Some(ed) = ed else { return El::new() };
        let (t0, closing) = (ed.t0, ed.closing);
        // backdrop fade .25s out; leaving: fade .2s in, reversed
        let (bop, mop, mty, msc) = match closing {
            Some(c) => {
                let p = (((now - c) / 0.2) as f32).clamp(0.0, 1.0);
                let b = IN.at(1.0 - p);
                let k = IN.at(p);
                (b, 1.0 - k, 10.0 * k, 1.0 - 0.03 * k)
            }
            None => {
                let pb = anim_progress((now - t0) as f32, 0.25, 0.0);
                let pm = anim_progress((now - t0) as f32, 0.5, 0.0);
                let k = SPRING_SOFT.at(pm);
                (OUT.at(pb), k, 18.0 * (1.0 - k), 0.94 + 0.06 * k)
            }
        };
        ui.mark_busy();
        let body_el = self.editor_body(ui, live);
        let (shl, b2, pop, scrim) = (th.shadow_lg, th.border2, th.popover, th.scrim);
        let mw = (ui.w - 48.0).min(560.0);
        let modal = El::new()
            .key(hid(("modal", live)))
            .col()
            .w(mw)
            .maxh(ui.h - 48.0)
            .pad(22.0, 22.0, 18.0, 22.0)
            // overflow: auto, so a tall editor (an error hint, a short window) scrolls and
            // reserves its scrollbar like the page does
            .scroll()
            .layer()
            .op(mop)
            .xf(Xf { ty: mty, sx: msc, sy: msc, ..Xf::default() })
            .radius(16.0)
            // on the look, so the scroll clip (the rounded box) never cuts it
            .outer(shl)
            .hover()
            .on_down(Msg::Nop)
            .paint(move |p, r| {
                let rr = RRect::new(r, 16.0);
                p.raw(Cmd::Backdrop { rr, blur: 40.0, saturate: 1.4 });
                p.fill(rr, pop);
                p.inner(rr, &ring(b2, 1.0));
            })
            .child(body_el);
        // a leaving backdrop stays in the page until its animation ends, so it still covers
        // what is under the pointer (no hover there yet); it just does nothing when clicked
        let backdrop = El::new().key(hid(("backdrop", live))).abs(Some(0.0), Some(0.0), None, None).wh(ui.w, ui.h);
        let backdrop = if live { backdrop.on_down(Msg::BackdropDown) } else { backdrop.hover() };
        backdrop
            .place_center()
            .pad1(24.0)
            // `.backdrop { animation: fade }` fades the whole element, the dialog included
            .op(bop)
            .paint(move |p, r| {
                let rr = RRect::new(r, 0.0);
                p.raw(Cmd::Backdrop { rr, blur: 6.0, saturate: 1.0 });
                p.fill(rr, scrim);
            })
            .child(modal)
    }

    fn editor_body(&mut self, ui: &mut Ui<Msg>, live: bool) -> El<Msg> {
        let th = ui.th;
        let now = ui.now;
        let conflict = live && self.editor_conflict();
        let s = self.s.clone().unwrap();
        let ed = if live { self.editor.as_ref().unwrap() } else { self.old_editor.as_ref().unwrap() };
        let (is_new, listening, mods, vk, live_mods, gen, listen_t0, listen_end) =
            (ed.is_new, ed.listening, ed.mods, ed.vk, ed.live, ed.keys_gen, ed.listen_t0, ed.listen_end);
        let (ty, flow, roles) = (ed.ty, ed.flow, ed.roles);
        let device = ed.device.clone();
        let (hint, hint_kind) = (ed.hint.clone(), ed.hint_kind);
        let scope = hid(("ed", live));

        // ---- recorder
        let rid = hid("recorder");
        let rhv = ui.hov(rid);
        let parts = match live_mods {
            Some(m) => combo_parts(m, 0),
            None => combo_parts(mods, vk),
        };
        let ph = if listening {
            if parts.is_empty() {
                "Press a key combination…"
            } else {
                ""
            }
        } else if parts.is_empty() {
            "Click here, then press keys"
        } else {
            ""
        };
        let rbg = ui.c(rid, "bg", if rhv { th.surface2 } else { th.surface }, 0.25, EASE);
        // While listening, the `listen` animation owns box-shadow (inset ring and glow), and an
        // animation overrides transitions: it shows at once, no .25s fade-in. When it stops,
        // Chromium starts no transition for a property an animation was driving (measured: idle
        // 20 ms after Escape), so the ring snaps back too. Zero-length tweens give both.
        let (inner_t, outer_t) = if listening {
            ui.mark_busy();
            // listen 1.6s ease-in-out infinite: 50% { 0 0 0 7px transparent }
            let p = loop_progress((ui.now - listen_t0) as f32, 1.6);
            let a = Shs::of(&[sh(0.0, 0.0, 0.0, 4.0, th.accent_faint)]);
            let b = Shs::of(&[sh(0.0, 0.0, 0.0, 7.0, TRANSPARENT)]);
            (ring(th.accent, 2.0), keyframes(&[(0.0, a), (0.5, b), (1.0, a)], p, EASE_IN_OUT))
        } else {
            (ring(th.border2, 1.0), Shs::NONE)
        };
        let d = if listening || ui.now - listen_end < 0.02 { 0.0 } else { 0.25 };
        let rin = ui.sh(rid, "in", inner_t, d, EASE);
        let rout = ui.sh(rid, "out", outer_t, d, EASE);
        let mut rec = El::new()
            .key(rid)
            .row()
            .center()
            .gap(6.0)
            .minh(48.0)
            .pad(8.0, 12.0, 8.0, 12.0)
            .radius(10.0)
            .bg(rbg)
            .inner(rin)
            .outer(rout)
            .focusable()
            .on_click(Msg::EdRecorder)
            .child(El::new().row().center().gap(4.0).wrap().kids(kbds(ui, scope, gen, &parts)));
        if !ph.is_empty() {
            rec = rec.child(El::text(ph, body(13.5), th.text3));
        }
        if listening {
            let p = loop_progress(ui.age(hid(("recdot", gen))), 1.0);
            let _ = ui.enter(hid(("recdot", gen)), 0.0, 0.0);
            let o = keyframes(&[(0.0, 1.0), (0.5, 0.25), (1.0, 1.0)], p, EASE);
            rec = rec.child(
                El::new().key(hid(("recdot", gen))).wh(8.0, 8.0).shrink(0.0).ml_auto().radius(4.0).bg(th.err).op(o),
            );
        }
        let win = chip(ui, hid(("edwin", live)), mods & 8 != 0, "Include Windows key", true, None, Msg::EdWin);
        let hint_el = if hint.is_empty() {
            None
        } else {
            let col = match hint_kind {
                HintKind::Err => th.err,
                HintKind::Warn => th.warn,
                HintKind::Plain => th.text3,
            };
            let sk = ui.since(hid("hk-hint"), "shake", 0.4).map(|a| a / 0.4);
            let tx = sk.map_or(0.0, |p| {
                keyframes(&[(0.0, 0.0), (0.2, -4.0), (0.4, 4.0), (0.6, -4.0), (0.8, 4.0), (1.0, 0.0)], p, EASE)
            });
            Some(El::text(hint, wrapped(body(12.0)), col).mt(7.0).xf(Xf { tx, ..Xf::default() }))
        };
        let label = |t: &str| El::text(t, TextStyle { ls: 0.2, ..bodyw(12.0, 600.0) }, th.text2).mb(7.0);
        let f1 = El::new()
            .col()
            .mb(14.0)
            .child(label("When I press"))
            .child(rec)
            .child(El::new().row().gap(6.0).mt(8.0).child(win))
            .opt(hint_el);
        let type_seg = seg(
            ui,
            hid(("seg-type", live)),
            &[("switch", "Switch to a device"), ("cycle", "Cycle devices"), ("toggle_mute", "Toggle mute")],
            ty,
            |v| Msg::EdSeg("type", v),
        );
        let f2 = El::new().col().mb(14.0).child(label("Do this")).child(type_seg.self_align(tf::AlignSelf::START));

        // ---- device picker
        let mut pk = Vec::new();
        for f in [Flow::Playback, Flow::Recording] {
            let ds: Vec<&crate::audio::Device> =
                s.devices.iter().filter(|d| d.flow == f && d.state == DevState::Active).collect();
            let missing = device.as_ref().filter(|r| r.flow == f && !ds.iter().any(|d| d.id == r.id));
            if ds.is_empty() && missing.is_none() {
                continue;
            }
            pk.push(
                El::text(
                    format!("{}S", flow_name(f).to_uppercase()),
                    TextStyle { ls: 0.6, ..bodyw(11.0, 600.0) },
                    th.text3,
                )
                .pad(8.0, 8.0, 4.0, 8.0),
            );
            let mut entries: Vec<(String, String, String, &'static str, bool)> = Vec::new();
            if let Some(r) = missing {
                entries.push((
                    r.id.clone(),
                    ref_title(r),
                    "Not connected right now".into(),
                    if f == Flow::Recording { "microphone" } else { "speakers" },
                    true,
                ));
            }
            for d in ds {
                entries.push((d.id.clone(), title(d), d.iface.clone(), form_icon(d.form), false));
            }
            for (did, t, sub, icon, _missing) in entries {
                let pid = hid(("pick", live, &did));
                let on = device.as_ref().is_some_and(|r| r.id == did);
                let hv = ui.hov(pid);
                let bg = ui.c(
                    pid,
                    "bg",
                    if on {
                        th.accent_faint
                    } else if hv {
                        th.surface2
                    } else {
                        TRANSPARENT
                    },
                    0.15,
                    EASE,
                );
                let sc = ui.f(pid, "sc", if ui.down(pid) { 0.98 } else { 1.0 }, 0.3, SPRING);
                let pib = ui.c(pid, "pib", if on { th.accent } else { th.surface2 }, 0.3, EASE);
                let pif = ui.c(pid, "pif", if on { th.on_accent } else { th.text2 }, 0.3, EASE);
                let pis = ui.f(pid, "pis", if on { 1.05 } else { 1.0 }, 0.4, SPRING);
                let rad = ui.sh(
                    pid,
                    "radio",
                    ring(if on { th.accent } else { th.text3 }, if on { 5.5 } else { 1.5 }),
                    0.3,
                    SPRING,
                );
                pk.push(
                    El::new()
                        .key(pid)
                        .row()
                        .center()
                        .gap(10.0)
                        .pad(7.0, 8.0, 7.0, 8.0)
                        .radius(7.0)
                        .bg(bg)
                        .clip()
                        .xf(Xf::default().s(sc))
                        .ripple()
                        .focusable()
                        .on_click(Msg::EdPick(did.clone()))
                        .child(
                            El::new()
                                .wh(30.0, 30.0)
                                .shrink(0.0)
                                .radius(9.0)
                                .bg(pib)
                                .place_center()
                                .xf(Xf::default().s(pis))
                                .child(El::icon(icon, 16.0, pif)),
                        )
                        .child(
                            El::new()
                                .col()
                                .fill()
                                .child(El::text(t, ell(bodyw(13.5, 600.0)), th.text))
                                .child(El::text(sub, ell(body(12.0)), th.text3)),
                        )
                        .child(El::new().wh(18.0, 18.0).shrink(0.0).radius(9.0).inner(rad)),
                );
            }
        }
        if pk.is_empty() {
            pk.push(El::text("No devices connected.", body(12.0), th.text3).pad1(8.0));
        }
        let picker = El::new()
            .key(hid(("picker", live)))
            .block()
            .maxh(172.0)
            .pad1(4.0)
            .radius(10.0)
            .bg(th.surface)
            .ring(th.border, 1.0)
            .scroll()
            .kids(pk);

        let favs = s.cfg.favourites.iter().filter(|f| f.flow == flow).count();
        let flow_hint = if ty == "cycle" {
            if favs > 0 {
                format!(
                    "Cycles through your {favs} favourite {}{} (★ on a device).",
                    if flow == Flow::Recording { "input" } else { "output" },
                    if favs > 1 { "s" } else { "" }
                )
            } else {
                "No favourites yet, so it cycles through every connected device. Star devices to narrow it down.".into()
            }
        } else {
            "Mutes or unmutes whatever device is the default at that moment.".into()
        };
        let flow_seg = seg(
            ui,
            hid(("seg-flow", live)),
            &[("playback", "Outputs"), ("recording", "Inputs")],
            if flow == Flow::Recording { "recording" } else { "playback" },
            |v| Msg::EdSeg("flow", v),
        );
        let roles_v = match roles {
            RoleSel::Both => "both",
            RoleSel::Default => "default",
            RoleSel::Comms => "comms",
        };
        let roles_seg = seg(
            ui,
            hid(("seg-roles", live)),
            &[("both", "Default + calls"), ("default", "Default only"), ("comms", "Calls only")],
            roles_v,
            |v| Msg::EdSeg("roles", v),
        );
        let c1 = self.collapse(
            ui,
            hid(("col-dev", live)),
            ty == "switch",
            El::new().col().child(label("Device")).child(picker),
        );
        let c2 = self.collapse(
            ui,
            hid(("col-flow", live)),
            ty == "cycle" || ty == "toggle_mute",
            El::new()
                .col()
                .child(label("Which devices"))
                .child(flow_seg.self_align(tf::AlignSelf::START))
                .child(El::text(flow_hint, wrapped(body(12.0)), th.text3).mt(7.0)),
        );
        let c3 = self.collapse(
            ui,
            hid(("col-roles", live)),
            ty == "switch" || ty == "cycle",
            El::new().col().child(label("Make it the")).child(roles_seg.self_align(tf::AlignSelf::START)),
        );

        let test = btn(ui, hid(("hk-test", live)), Btn::Ghost, false, Some("play"), "Test", false, Msg::EdTest)
            .tip("Run this action once, right now");
        let cancel = btn(ui, hid(("hk-cancel", live)), Btn::Normal, false, None, "Cancel", false, Msg::EdCancel);
        let save = btn(
            ui,
            hid(("hk-save", live)),
            Btn::Primary,
            false,
            None,
            if is_new { "Add hotkey" } else { "Save" },
            conflict,
            Msg::EdSave,
        );
        let foot =
            El::new().row().center().gap(8.0).mt(18.0).child(test).child(El::new().grow(1.0)).child(cancel).child(save);
        let _ = now;
        // .modal is a block container: the last field's margin collapses into the footer's
        El::new()
            .block()
            .child(El::text(if is_new { "New hotkey" } else { "Edit hotkey" }, display(18.0, 600.0), th.text).mb(14.0))
            .child(f1)
            .child(f2)
            .child(c1)
            .child(c2)
            .child(c3)
            .child(foot)
    }

    /// `.field.collapse`: grid-template-rows 1fr → 0fr (.4s out), opacity (.3s), margin (.4s out).
    fn collapse(&self, ui: &mut Ui<Msg>, id: Id, open: bool, inner: El<Msg>) -> El<Msg> {
        let k = ui.f(id, "k", if open { 1.0 } else { 0.0 }, 0.4, OUT);
        let op = ui.f(id, "op", if open { 1.0 } else { 0.0 }, 0.3, EASE);
        let mb = ui.f(id, "mb", if open { 14.0 } else { 0.0 }, 0.4, OUT);
        let iid = hid((id, "inner"));
        let mut e = El::new().key(id).col().mb(mb).op(op).nohit_if(!open).clip().child(inner.key(iid).shrink(0.0));
        if k < 0.999 {
            // grid-template-rows: k·1fr: the row is k × the content's own height
            let natural = ui.rect(iid).map_or(0.0, |r| r.h);
            e = e.h(natural * k).shrink(0.0);
        }
        e
    }
}

fn hk_sub(s: &Snap, h: &crate::config::Hotkey) -> String {
    match &h.action {
        Action::Switch { device, roles } => [device.iface.clone(), roles_label(*roles, device.flow)]
            .into_iter()
            .filter(|x| !x.is_empty())
            .collect::<Vec<_>>()
            .join(" · "),
        Action::Cycle { flow, roles } => {
            let favs = s.cfg.favourites.iter().filter(|f| f.flow == *flow).count();
            let a = if favs > 0 {
                format!("Through your {favs} favourite{}", if favs > 1 { "s" } else { "" })
            } else {
                "Through all connected devices".to_string()
            };
            format!("{a} · {}", roles_label(*roles, *flow))
        }
        Action::ToggleMute { .. } => "Toggles mute on whatever is default right now".into(),
    }
}

pub fn _unused(_: &text::TextObj) {}
