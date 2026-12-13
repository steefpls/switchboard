//! Message handling: what each click, drag and key does (app.js event handlers).

use super::app::*;
use super::pages2::*;
use super::ui::*;
use crate::audio::{DevState, Flow};
use crate::config::{Action, DeviceRef, Hotkey, RoleSel};

impl App {
    pub fn handle(&mut self, ui: &mut Ui<Msg>, msg: Msg, ev: Ev) {
        let now = ui.now;
        if self.s.is_none() {
            return;
        }
        match msg {
            Msg::Nop => {}
            Msg::Go(p) => self.go(ui, p),
            Msg::Minimize => self.reqs.push(HostReq::Minimize),
            Msg::Close => self.reqs.push(HostReq::Close),
            Msg::SoundPanel => {
                let rec = self.page == Page::Recording;
                self.call(Call::OpenSoundPanel(rec), After::Silent);
            }
            Msg::DismissNotice => {
                if let Some(n) = &mut self.notice {
                    if n.leaving.is_none() {
                        n.leaving = Some(now);
                        n.then_dismiss = true;
                    }
                }
            }
            Msg::Filter(k) => {
                let s = &mut self.s.as_mut().unwrap().cfg.settings;
                let v = !setting_bool(s, k);
                setting_set_bool(s, k, v);
                self.touch("filter", now);
                self.save_settings(now);
                ui.arm_flip();
            }
            Msg::CardClick(id) => {
                if self.dev(&id).is_some_and(|d| d.state == DevState::Active) {
                    self.make_default(ui, &id, None);
                }
            }
            Msg::CardMenu(id) => {
                if let Some(items) = self.device_menu(&id) {
                    self.open_menu(ui, Err((ev.x, ev.y)), items);
                }
            }
            Msg::MoreMenu(id) => {
                if let Some(items) = self.device_menu(&id) {
                    self.open_menu(ui, Ok(ev.rect), items);
                }
            }
            Msg::Star(id) => {
                let cur = if self.recently(&format!("fav:{id}"), 1500.0, now) {
                    self.star_local.get(&id).copied().unwrap_or(false)
                } else {
                    self.dev(&id).is_some_and(|d| self.is_fav(d))
                };
                self.star_local.insert(id.clone(), !cur);
                self.touch(&format!("fav:{id}"), now);
                ui.trigger(hid(("star", &id)), "pop");
                self.call(Call::ToggleFavourite(id), After::ErrToast);
            }
            Msg::Enable(id) => {
                self.call(Call::SetEnabled { id, enabled: true }, After::OkToast("Device enabled".into()))
            }
            Msg::Mute(id) => {
                let cur = if self.recently(&format!("mute:{id}"), 700.0, now) {
                    self.mute_local.get(&id).copied().unwrap_or(false)
                } else {
                    self.levels.get(&id).is_some_and(|l| l.muted)
                };
                let m = !cur;
                self.mute_local.insert(id.clone(), m);
                self.touch(&format!("mute:{id}"), now);
                if let Some(l) = self.levels.get_mut(&id) {
                    l.muted = m;
                }
                self.call(Call::SetMute { id, muted: m }, After::ErrToast);
            }
            Msg::VolDown(id) => {
                let v = slider_value(&ev.rect, ev.x);
                self.vol_drag = Some((id.clone(), ev.rect));
                self.set_volume(ui, &id, v);
            }
            Msg::VolWheel(id) => {
                let cur = if self.recently(&format!("vol:{id}"), 700.0, now) {
                    self.vol_local.get(&id).copied().unwrap_or(0.0)
                } else {
                    self.levels.get(&id).map_or(0.0, |l| (l.vol * 100.0).round())
                };
                let v = cur + if ev.wheel < 0.0 { 2.0 } else { -2.0 };
                self.set_volume(ui, &id, v);
            }
            Msg::GripDown(list, key) => self.start_drag(ui, list, key, &ev),
            Msg::MenuPick(k) => {
                let Some(m) = &self.menu else { return };
                let act = match m.items.get(k) {
                    Some(MenuItem::Item { act, disabled: false, .. }) => act.clone(),
                    _ => return,
                };
                self.close_menu(now);
                self.run_menu(ui, act);
            }
            Msg::AddHotkey => self.open_editor(ui, None),
            Msg::HkRow(id) | Msg::HkEdit(id) => {
                let h = self.s.as_ref().unwrap().cfg.hotkeys.iter().find(|h| h.id == id).cloned();
                if let Some(h) = h {
                    self.open_editor(ui, Some(&h));
                }
            }
            Msg::HkToggle(id) => {
                let s = self.s.as_mut().unwrap();
                if let Some(h) = s.cfg.hotkeys.iter_mut().find(|h| h.id == id) {
                    h.enabled = !h.enabled;
                    let h = h.clone();
                    self.touch("hk", now);
                    self.call(Call::SaveHotkey(h), After::ErrToast);
                }
            }
            Msg::HkDel(id) => {
                self.touch("hk", now);
                if !ui.reduced {
                    self.hk_leaving.insert(id, now);
                    self.timer(now + 0.32, Timer::DeleteHotkey(id));
                } else {
                    self.timer(now, Timer::DeleteHotkey(id));
                }
            }
            Msg::EdRecorder => self.start_listen(ui),
            Msg::EdWin => {
                if let Some(mut ed) = self.editor.take() {
                    ed.mods ^= 8;
                    ed.keys_gen += 1;
                    self.validate(&mut ed);
                    self.editor = Some(ed);
                }
            }
            Msg::EdSeg(kind, v) => {
                self.touch("seg", now);
                if let Some(ed) = &mut self.editor {
                    match kind {
                        "type" => ed.ty = v,
                        "flow" => ed.flow = if v == "recording" { Flow::Recording } else { Flow::Playback },
                        _ => {
                            ed.roles = match v {
                                "both" => RoleSel::Both,
                                "comms" => RoleSel::Comms,
                                _ => RoleSel::Default,
                            }
                        }
                    }
                }
            }
            Msg::EdPick(id) => {
                let r = self.dev(&id).map(DeviceRef::of);
                if let (Some(ed), Some(r)) = (&mut self.editor, r) {
                    ed.device = Some(r);
                }
            }
            Msg::EdTest => {
                let Some(ed) = &mut self.editor else { return };
                if ed.ty == "switch" && ed.device.is_none() {
                    ed.hint_kind = HintKind::Err;
                    ed.hint = "Pick a device first.".into();
                    ui.trigger(hid("hk-hint"), "shake");
                    return;
                }
                let h = build_hotkey(ed);
                self.call(Call::TestHotkey(h), After::Silent);
            }
            Msg::EdCancel => self.close_editor(ui),
            Msg::EdSave => {
                let Some(ed) = &mut self.editor else { return };
                if ed.vk == 0 {
                    ed.hint_kind = HintKind::Err;
                    ed.hint = "Click the box above and press the keys you want.".into();
                    ui.trigger(hid("hk-hint"), "shake");
                    self.start_listen(ui);
                    return;
                }
                if ed.ty == "switch" && ed.device.is_none() {
                    ed.hint_kind = HintKind::Err;
                    ed.hint = "Pick a device to switch to.".into();
                    ui.trigger(hid("hk-hint"), "shake");
                    return;
                }
                let h = build_hotkey(ed);
                let combo = combo_parts(h.mods, h.vk).join(" + ");
                let elsewhere = self.page != Page::Hotkeys;
                self.call(Call::SaveHotkey(h), After::SavedHotkey { combo, close: true, added_elsewhere: elsewhere });
            }
            Msg::BackdropDown => self.close_editor(ui),
            Msg::PrioEnable(flow) => {
                let p = self.s.as_ref().unwrap().cfg.priority(flow).clone();
                let on = !p.enabled;
                self.save_prio(ui, flow, on, p.devices.clone());
                if on && p.devices.is_empty() {
                    self.toast(now, "Add a device to the list to start auto-switching", false);
                }
            }
            Msg::PrioRm(flow, k) => {
                // `.prow` has no leaving animation: leave() waits out its 600 ms fallback
                self.prio_leaving.insert((flow, k), now);
                self.timer(now + if ui.reduced { 0.0 } else { 0.6 }, Timer::PrioRemoved(flow, k));
            }
            Msg::PrioAdd(flow) => {
                let s = self.s.as_ref().unwrap();
                let list = &s.cfg.priority(flow).devices;
                let avail: Vec<MenuItem> = s
                    .devices
                    .iter()
                    .filter(|d| d.flow == flow && d.state == DevState::Active && !list.iter().any(|r| r.id == d.id))
                    .map(|d| MenuItem::Item {
                        label: title(d),
                        icon: form_icon(d.form),
                        hint: Some(d.iface.clone()),
                        danger: false,
                        disabled: false,
                        act: MenuAct::PrioAdd(flow, d.id.clone()),
                    })
                    .collect();
                let items = if avail.is_empty() {
                    vec![MenuItem::Item {
                        label: "Every connected device is already listed".into(),
                        icon: "check",
                        hint: None,
                        danger: false,
                        disabled: true,
                        act: MenuAct::Nothing,
                    }]
                } else {
                    let mut v = vec![MenuItem::Header(format!("Connected {}s", flow_name(flow).to_lowercase()))];
                    v.extend(avail);
                    v
                };
                self.open_menu(ui, Ok(ev.rect), items);
            }
            Msg::SetSwitch(k) => {
                let s = &mut self.s.as_mut().unwrap().cfg.settings;
                let v = !setting_bool(s, k);
                setting_set_bool(s, k, v);
                self.save_settings(now);
            }
            Msg::SetSeg(k, v) => {
                let s = &mut self.s.as_mut().unwrap().cfg.settings;
                if setting_str(s, k) == v {
                    return;
                }
                setting_set_str(s, k, v);
                self.touch("seg", now);
                self.save_settings(now);
                if k == "window_mode" {
                    self.mode_changed(ui);
                }
            }
            Msg::OpenFolder => self.call(Call::OpenDataFolder, After::Silent),
            Msg::Quit => self.call(Call::Quit, After::Silent),
            Msg::ToastClick(id) => {
                if let Some(t) = self.toasts.iter_mut().find(|t| t.id == id) {
                    if t.closing.is_none() {
                        t.closing = Some(now);
                        self.timer(now + 0.25, Timer::RemoveToast(id));
                    }
                }
            }
        }
    }

    fn device_menu(&self, id: &str) -> Option<Vec<MenuItem>> {
        let d = self.dev(id)?.clone();
        let s = self.s.as_ref()?;
        let active = d.state == DevState::Active;
        let in_prio = s.cfg.priority(d.flow).devices.iter().any(|r| r.id == d.id);
        let it = |label: &str, icon: &'static str, disabled: bool, danger: bool, act: MenuAct| MenuItem::Item {
            label: label.into(),
            icon,
            hint: None,
            danger,
            disabled,
            act,
        };
        let mut v = vec![
            MenuItem::Header(title(&d)),
            it("Make default", "check", !active, false, MenuAct::MakeDefault(d.id.clone(), Some(RoleSel::Default))),
            it(
                "Make default for calls",
                "phone",
                !active,
                false,
                MenuAct::MakeDefault(d.id.clone(), Some(RoleSel::Comms)),
            ),
            it(
                "Make default for both",
                "sparkle",
                !active,
                false,
                MenuAct::MakeDefault(d.id.clone(), Some(RoleSel::Both)),
            ),
            MenuItem::Sep,
            it("Add hotkey…", "keyboard", false, false, MenuAct::AddHotkeyFor(d.id.clone())),
            it(
                if in_prio { "In auto-switch list" } else { "Add to auto-switch list" },
                "auto",
                in_prio,
                false,
                MenuAct::AddToPrio(d.id.clone()),
            ),
            MenuItem::Sep,
        ];
        if d.state == DevState::Disabled {
            v.push(it("Enable device", "power", false, false, MenuAct::Enable(d.id.clone(), true)));
        } else {
            v.push(it("Disable device", "power", false, true, MenuAct::Enable(d.id.clone(), false)));
        }
        v.push(it("Windows sound panel", "external", false, false, MenuAct::SoundPanel(d.flow == Flow::Recording)));
        Some(v)
    }

    fn run_menu(&mut self, ui: &mut Ui<Msg>, act: MenuAct) {
        match act {
            MenuAct::MakeDefault(id, roles) => self.make_default(ui, &id, roles),
            MenuAct::AddHotkeyFor(id) => {
                if let Some(d) = self.dev(&id).cloned() {
                    self.open_editor_for(ui, &d);
                }
            }
            MenuAct::AddToPrio(id) => {
                let Some(d) = self.dev(&id).cloned() else { return };
                let p = self.s.as_ref().unwrap().cfg.priority(d.flow).clone();
                let mut list = p.devices.clone();
                list.push(DeviceRef::of(&d));
                self.call(
                    Call::SetPriority { flow: d.flow, enabled: p.enabled, devices: list },
                    After::OkToast(format!("Added to {} auto-switch", flow_name(d.flow).to_lowercase())),
                );
            }
            MenuAct::Enable(id, on) => {
                let name = self.dev(&id).map(title).unwrap_or_default();
                let ok = if on { "Device enabled".to_string() } else { format!("{name} disabled") };
                self.call(Call::SetEnabled { id, enabled: on }, After::OkToast(ok));
            }
            MenuAct::SoundPanel(rec) => self.call(Call::OpenSoundPanel(rec), After::Silent),
            MenuAct::PrioAdd(flow, id) => {
                let Some(d) = self.dev(&id).cloned() else { return };
                let p = self.s.as_ref().unwrap().cfg.priority(flow).clone();
                let mut list = p.devices.clone();
                list.push(DeviceRef::of(&d));
                self.save_prio(ui, flow, p.enabled, list);
            }
            MenuAct::Nothing => {}
        }
    }
}

pub fn build_hotkey(ed: &Editor) -> Hotkey {
    let action = match ed.ty {
        "switch" => Action::Switch {
            device: ed.device.clone().unwrap_or(DeviceRef {
                id: String::new(),
                flow: Flow::Playback,
                name: String::new(),
                desc: String::new(),
                iface: String::new(),
            }),
            roles: ed.roles,
        },
        "cycle" => Action::Cycle { flow: ed.flow, roles: ed.roles },
        _ => Action::ToggleMute { flow: ed.flow },
    };
    Hotkey { id: ed.id, mods: ed.mods, vk: ed.vk, enabled: ed.enabled, action }
}
