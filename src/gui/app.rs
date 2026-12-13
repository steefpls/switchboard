//! The main window, ported from ui/app.js: state, messages, chrome (titlebar,
//! sidebar, notice), overlays (menus, modal, toasts) and the shared behaviours
//! (drag to reorder, optimistic updates, timers).

use super::anim::*;
use super::color::*;
use super::dl::*;
use super::theme::Theme;
use super::ui::*;
use super::w::*;
use crate::audio::{DevState, Device, Flow};
use crate::config::{Action, Config, DeviceRef, Hotkey, RoleSel, Settings};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

// ------------------------------------------------------------------ model

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HkInfo {
    pub id: u32,
    pub error: Option<String>,
    pub connected: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snap {
    pub devices: Vec<Device>,
    pub cfg: Config,
    pub hotkeys: Vec<HkInfo>,
    pub notice: Option<String>,
    pub accent: String,
    pub version: String,
    pub config_path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Call {
    SetDefault { id: String, roles: Option<RoleSel> },
    SetVolume { id: String, volume: f32 },
    SetMute { id: String, muted: bool },
    SetEnabled { id: String, enabled: bool },
    SaveSettings(Settings),
    SaveHotkey(Hotkey),
    DeleteHotkey(u32),
    SuspendHotkeys(bool),
    TestHotkey(Hotkey),
    ReorderHotkeys(Vec<u32>),
    SetDeviceOrder { flow: Flow, ids: Vec<String> },
    ToggleFavourite(String),
    SetPriority { flow: Flow, enabled: bool, devices: Vec<DeviceRef> },
    DismissNotice,
    OpenSoundPanel(bool),
    OpenDataFolder,
    Quit,
}

/// What the UI talks to: the real controller, or the recording mock.
pub trait Backend {
    /// Run a call; the result comes back through `App::result(ticket, ..)`.
    fn call(&self, ticket: u64, c: Call);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Page {
    Playback,
    Recording,
    Hotkeys,
    Auto,
    Settings,
}

pub const ORDER: [Page; 5] = [Page::Playback, Page::Recording, Page::Hotkeys, Page::Auto, Page::Settings];

impl Page {
    pub fn index(self) -> usize {
        ORDER.iter().position(|p| *p == self).unwrap()
    }
    pub fn from_hash(h: &str) -> Option<Page> {
        let p = h.split('-').next().unwrap_or("");
        Some(match p {
            "playback" => Page::Playback,
            "recording" => Page::Recording,
            "hotkeys" => Page::Hotkeys,
            "auto" => Page::Auto,
            "settings" => Page::Settings,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum List {
    Cards(Flow),
    Hotkeys,
    Prio(Flow),
}

#[derive(Clone, Debug)]
pub enum MenuAct {
    MakeDefault(String, Option<RoleSel>),
    AddHotkeyFor(String),
    AddToPrio(String),
    Enable(String, bool),
    SoundPanel(bool),
    PrioAdd(Flow, String),
    Nothing,
}

#[derive(Clone, Debug)]
pub enum MenuItem {
    Header(String),
    Sep,
    Item { label: String, icon: &'static str, hint: Option<String>, danger: bool, disabled: bool, act: MenuAct },
}

#[derive(Clone, Debug)]
pub enum Msg {
    Nop,
    Go(Page),
    Minimize,
    Close,
    SoundPanel,
    DismissNotice,
    Filter(&'static str),
    CardClick(String),
    CardMenu(String),
    MoreMenu(String),
    Star(String),
    Enable(String),
    Mute(String),
    VolDown(String),
    VolWheel(String),
    GripDown(List, String),
    MenuPick(usize),
    AddHotkey,
    HkRow(u32),
    HkToggle(u32),
    HkEdit(u32),
    HkDel(u32),
    EdRecorder,
    EdWin,
    EdSeg(&'static str, &'static str),
    EdPick(String),
    EdTest,
    EdCancel,
    EdSave,
    BackdropDown,
    PrioEnable(Flow),
    PrioRm(Flow, usize),
    PrioAdd(Flow),
    SetSwitch(&'static str),
    SetSeg(&'static str, &'static str),
    OpenFolder,
    Quit,
    ToastClick(u64),
}

/// Requests for the window host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostReq {
    Minimize,
    Close,
}

pub struct Level {
    pub peak: f32,
    pub vol: f32,
    pub muted: bool,
    pub shown: f32,
}

pub struct Drag {
    pub list: List,
    pub key: String,
    pub sx: f32,
    pub sy: f32,
    pub px: f32,
    pub py: f32,
    /// layout slots (container-relative) captured at the start, by index
    pub slots: Vec<Rect>,
    pub cont0: (f32, f32),
    pub st0: f32,
    pub start_idx: usize,
    pub before: Vec<String>,
    pub order: Vec<String>,
    /// the transform is first set by a pointer move (app.js `place()`), not by the press
    pub moved: bool,
}

pub struct Dropping {
    pub key: String,
    pub from: Xf,
    pub t0: f64,
}

pub struct MenuSt {
    pub id: u64,
    pub items: Vec<MenuItem>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub ox: f32,
    pub oy: f32,
    pub t0: f64,
    pub closing: Option<f64>,
}

pub struct Toast {
    pub id: u64,
    pub msg: String,
    pub err: bool,
    pub t0: f64,
    pub dur: f32,
    pub closing: Option<f64>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HintKind {
    Plain,
    Warn,
    Err,
}

pub struct Editor {
    pub id: u32,
    pub is_new: bool,
    pub enabled: bool,
    pub mods: u32,
    pub vk: u32,
    pub ty: &'static str,
    pub device: Option<DeviceRef>,
    pub flow: Flow,
    pub roles: RoleSel,
    pub listening: bool,
    /// modifiers held while listening (renderKeys(mods, 0))
    pub live: Option<u32>,
    pub keys_gen: u64,
    pub hint: String,
    pub hint_kind: HintKind,
    pub t0: f64,
    pub closing: Option<f64>,
    pub focus_at: Option<f64>,
    /// when listening began: the `listen` pulse's clock
    pub listen_t0: f64,
    /// when listening last stopped
    pub listen_end: f64,
}

pub struct NoticeSt {
    pub text: String,
    pub t0: f64,
    pub leaving: Option<f64>,
    pub then_dismiss: bool,
}

pub enum After {
    None,
    OkToast(String),
    ErrToast,
    Silent,
    DefaultFailed(String),
    SavedHotkey { combo: String, close: bool, added_elsewhere: bool },
}

pub enum Timer {
    RemoveToast(u64),
    DeleteHotkey(u32),
    PrioRemoved(Flow, usize),
    DragStateFlush,
    CheckHotkeyErr(u32, String),
    FocusRecorder,
    MenuGone,
    ModalGone,
}

pub struct App {
    pub be: Box<dyn Backend>,
    pub s: Option<Snap>,
    pub sys_dark: bool,
    pub page: Page,
    pub page_t0: f64,
    pub fresh: bool,
    pub vt: Option<(Group, f64, f32)>,
    pub nav_t: f64,
    pub prev_counts: [Option<String>; 3],
    pub levels: HashMap<String, Level>,
    pub touched: HashMap<String, f64>,
    pub star_local: HashMap<String, bool>,
    pub vol_local: HashMap<String, f32>,
    pub mute_local: HashMap<String, bool>,
    pub opt_default: Option<(Flow, String, bool, bool)>,
    pub pending: HashSet<String>,
    pub rendered_default: HashMap<String, bool>,
    pub spot: HashMap<String, (f32, f32)>,
    pub vol_drag: Option<(String, Rect)>,
    pub drag: Option<Drag>,
    pub drop: Option<Dropping>,
    pub deferred: Option<Snap>,
    pub menu: Option<MenuSt>,
    pub old_menus: Vec<MenuSt>,
    pub editor: Option<Editor>,
    pub old_editor: Option<Editor>,
    pub toasts: Vec<Toast>,
    pub notice: Option<NoticeSt>,
    pub hk_leaving: HashMap<u32, f64>,
    pub prio_leaving: HashMap<(Flow, usize), f64>,
    pub timers: Vec<(f64, Timer)>,
    pub ticket: u64,
    pub after: HashMap<u64, After>,
    pub app_t0: Option<f64>,
    pub reqs: Vec<HostReq>,
    pub hash: String,
    pub uid: u64,
    pub last_frame: f64,
    pub badge_state: HashMap<String, String>,
}

pub const VIEW: &str = "view";

pub fn view_id(p: Page) -> Id {
    hid((VIEW, p))
}

impl App {
    pub fn new(be: Box<dyn Backend>, hash: &str) -> App {
        App {
            be,
            s: None,
            sys_dark: true,
            page: Page::from_hash(hash).unwrap_or(Page::Playback),
            page_t0: 0.0,
            fresh: true,
            vt: None,
            nav_t: -10.0,
            prev_counts: [None, None, None],
            levels: HashMap::new(),
            touched: HashMap::new(),
            star_local: HashMap::new(),
            vol_local: HashMap::new(),
            mute_local: HashMap::new(),
            opt_default: None,
            pending: HashSet::new(),
            rendered_default: HashMap::new(),
            spot: HashMap::new(),
            vol_drag: None,
            drag: None,
            drop: None,
            deferred: None,
            menu: None,
            old_menus: Vec::new(),
            editor: None,
            old_editor: None,
            toasts: Vec::new(),
            notice: None,
            hk_leaving: HashMap::new(),
            prio_leaving: HashMap::new(),
            timers: Vec::new(),
            ticket: 0,
            after: HashMap::new(),
            app_t0: None,
            reqs: Vec::new(),
            hash: hash.to_string(),
            uid: 0,
            last_frame: 0.0,
            badge_state: HashMap::new(),
        }
    }

    pub fn theme(&self) -> Theme {
        let t = self.s.as_ref().map_or("system", |s| s.cfg.settings.theme.as_str());
        let dark = t == "dark" || (t == "system" && self.sys_dark);
        let accent = self.s.as_ref().map_or_else(|| hex(crate::sys::BRAND_ACCENT), |s| hex(&s.accent));
        Theme::new(dark, accent)
    }

    pub fn settings(&self) -> &Settings {
        &self.s.as_ref().unwrap().cfg.settings
    }

    fn next_uid(&mut self) -> u64 {
        self.uid += 1;
        self.uid
    }

    pub fn call(&mut self, c: Call, after: After) {
        self.ticket += 1;
        self.after.insert(self.ticket, after);
        self.be.call(self.ticket, c);
    }

    pub fn touch(&mut self, k: &str, now: f64) {
        self.touched.insert(k.to_string(), now);
    }
    pub fn recently(&self, k: &str, ms: f64, now: f64) -> bool {
        self.touched.get(k).is_some_and(|t| (now - t) * 1000.0 < ms)
    }

    pub fn timer(&mut self, at: f64, t: Timer) {
        self.timers.push((at, t));
    }

    /// When the host should wake us for the next timer (None = no timers).
    pub fn next_timer(&self) -> Option<f64> {
        self.timers.iter().map(|t| t.0).fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.min(b))))
    }

    // -------------------------------------------------------------- backend events

    pub fn set_state(&mut self, ui: &mut Ui<Msg>, s: Snap) {
        if self.drag.is_some() {
            self.deferred = Some(s);
            return;
        }
        self.apply_state(ui, s);
    }

    fn apply_state(&mut self, ui: &mut Ui<Msg>, s: Snap) {
        let now = ui.now;
        let first = self.s.is_none();
        // levels: seed new devices, follow volume/mute unless recently touched locally
        for d in &s.devices {
            let lv = self.levels.entry(d.id.clone()).or_insert(Level {
                peak: 0.0,
                vol: d.volume,
                muted: d.muted,
                shown: 0.0,
            });
            if !self.touched.get(&format!("mute:{}", d.id)).is_some_and(|t| (now - t) < 0.7) {
                lv.muted = d.muted;
            }
            if !self.touched.get(&format!("vol:{}", d.id)).is_some_and(|t| (now - t) < 0.7) {
                lv.vol = d.volume;
            }
        }
        self.opt_default = None;
        self.pending.clear();
        self.s = Some(s);
        // notice
        let notice = self.s.as_ref().unwrap().notice.clone();
        match (&notice, &mut self.notice) {
            (Some(t), None) => {
                self.notice = Some(NoticeSt { text: t.clone(), t0: now, leaving: None, then_dismiss: false })
            }
            (None, Some(n)) if n.leaving.is_none() => n.leaving = Some(now),
            _ => {}
        }
        // count badges bump when they change
        let s = self.s.as_ref().unwrap();
        let active = |f: Flow| s.devices.iter().filter(|d| d.flow == f && d.state == DevState::Active).count();
        let counts = [
            Some(active(Flow::Playback).to_string()),
            Some(active(Flow::Recording).to_string()),
            Some(if s.cfg.hotkeys.is_empty() { String::new() } else { s.cfg.hotkeys.len().to_string() }),
        ];
        for (i, c) in counts.into_iter().enumerate() {
            if self.prev_counts[i] != c {
                if self.prev_counts[i].is_some() {
                    ui.trigger(hid(("count", i)), "bump");
                }
                self.prev_counts[i] = c;
            }
        }
        if self.compact() || matches!(self.page, Page::Playback | Page::Recording) {
            ui.arm_flip();
        }
        if first {
            // the page renders now; app-in starts two frames later, when ui_ready reveals
            // the window (requestAnimationFrame × 2 in app.js): 32 ms after the state in the
            // reference, whose frames land on its 4 ms clock
            self.app_t0 = Some(now + 0.032);
            self.page_t0 = now;
            self.fresh = true;
            if self.hash == "hotkeys-new" {
                self.open_editor(ui, None);
            }
        }
    }

    pub fn levels(&mut self, ui: &mut Ui<Msg>, l: Vec<(String, f32, f32, bool)>) {
        let now = ui.now;
        for (id, peak, vol, muted) in l {
            let rv = self.recently(&format!("vol:{id}"), 700.0, now);
            let rm = self.recently(&format!("mute:{id}"), 700.0, now);
            let lv = self.levels.entry(id).or_insert(Level { peak: 0.0, vol, muted, shown: 0.0 });
            lv.peak = peak;
            if !rv {
                lv.vol = vol;
            }
            if !rm {
                lv.muted = muted;
            }
        }
        ui.mark_busy();
    }

    pub fn result(&mut self, ui: &mut Ui<Msg>, ticket: u64, r: Result<u32, String>) {
        let after = self.after.remove(&ticket).unwrap_or(After::None);
        let now = ui.now;
        match (after, r) {
            (After::OkToast(m), Ok(_)) => self.toast(now, &m, false),
            (After::SavedHotkey { combo, close, added_elsewhere }, Ok(id)) => {
                if close {
                    self.close_editor(ui);
                }
                if added_elsewhere {
                    self.toast(now, &format!("Hotkey {combo} added"), false);
                }
                self.timer(now + 0.3, Timer::CheckHotkeyErr(id, combo));
            }
            (After::DefaultFailed(name), Err(e)) => {
                self.toast(now, &format!("Couldn't switch to {name}: {e}"), true);
                self.opt_default = None;
                self.pending.clear();
            }
            (After::Silent, _) => {}
            (_, Err(e)) => self.toast(now, &e, true),
            _ => {}
        }
    }

    // -------------------------------------------------------------- toasts, menus, modal

    pub fn toast(&mut self, now: f64, msg: &str, err: bool) {
        let dur = if err { 5.0 } else { 2.8 };
        let id = self.next_uid();
        self.toasts.push(Toast { id, msg: msg.to_string(), err, t0: now, dur, closing: None });
        self.timer(now + dur as f64, Timer::RemoveToast(id));
        // at most three on screen; the oldest goes without animation
        let live: Vec<u64> = self.toasts.iter().map(|t| t.id).collect();
        if live.len() > 3 {
            let drop = live.len() - 3;
            let gone: Vec<u64> = live[..drop].to_vec();
            self.toasts.retain(|t| !gone.contains(&t.id));
        }
    }

    pub fn close_menu(&mut self, now: f64) {
        if let Some(mut m) = self.menu.take() {
            m.closing = Some(now);
            self.old_menus.push(m);
            self.timer(now + 0.14, Timer::MenuGone);
        }
    }

    /// `anchor`: an element's box (menu below its right edge), or a point (context menu).
    pub fn open_menu(&mut self, ui: &mut Ui<Msg>, anchor: Result<Rect, (f32, f32)>, items: Vec<MenuItem>) {
        let now = ui.now;
        self.close_menu(now);
        let (w, h) = menu_size(&items);
        let (vw, vh) = (ui.w, ui.h);
        let (mut x, mut y, mut ox, mut oy);
        match anchor {
            Ok(r) => {
                x = r.r() - w;
                y = r.b() + 6.0;
                ox = 1.0;
                oy = 0.0;
                if x < 8.0 {
                    x = r.x;
                    ox = 0.0;
                }
                if y + h > vh - 8.0 {
                    y = r.y - h - 6.0;
                    oy = 1.0;
                }
            }
            Err((px, py)) => {
                x = px;
                y = py;
                ox = 0.0;
                oy = 0.0;
                if x + w > vw - 8.0 {
                    x = px - w;
                    ox = 1.0;
                }
                if y + h > vh - 8.0 {
                    y = py - h;
                    oy = 1.0;
                }
            }
        }
        let id = self.next_uid();
        self.menu = Some(MenuSt { id, items, x: x.max(8.0), y: y.max(8.0), w, h, ox, oy, t0: now, closing: None });
    }

    pub fn open_editor(&mut self, ui: &mut Ui<Msg>, h: Option<&Hotkey>) {
        let now = ui.now;
        self.close_menu(now);
        let dual = self.settings().dual_switch;
        let (ty, device, flow, roles) = match h.map(|h| &h.action) {
            Some(Action::Switch { device, roles }) => ("switch", Some(device.clone()), device.flow, *roles),
            Some(Action::Cycle { flow, roles }) => ("cycle", None, *flow, *roles),
            Some(Action::ToggleMute { flow }) => {
                ("toggle_mute", None, *flow, if dual { RoleSel::Both } else { RoleSel::Default })
            }
            None => ("switch", None, Flow::Playback, if dual { RoleSel::Both } else { RoleSel::Default }),
        };
        let is_new = h.is_none_or(|h| h.id == 0);
        let mut ed = Editor {
            id: h.map_or(0, |h| h.id),
            is_new,
            enabled: h.is_none_or(|h| h.enabled),
            mods: h.map_or(0, |h| h.mods),
            vk: h.map_or(0, |h| h.vk),
            ty,
            device,
            flow,
            roles,
            listening: false,
            live: None,
            keys_gen: 0,
            hint: String::new(),
            hint_kind: HintKind::Plain,
            t0: now,
            closing: None,
            focus_at: None,
            listen_t0: now,
            listen_end: f64::NEG_INFINITY,
        };
        self.validate(&mut ed);
        if is_new {
            ed.focus_at = Some(now + 0.35);
            self.timer(now + 0.35, Timer::FocusRecorder);
        }
        self.editor = Some(ed);
    }

    /// Prefill from a device ("Add hotkey…" in the device menu).
    pub fn open_editor_for(&mut self, ui: &mut Ui<Msg>, d: &Device) {
        let dual = self.settings().dual_switch;
        let h = Hotkey {
            id: 0,
            mods: 0,
            vk: 0,
            enabled: true,
            action: Action::Switch {
                device: DeviceRef::of(d),
                roles: if dual { RoleSel::Both } else { RoleSel::Default },
            },
        };
        self.open_editor(ui, Some(&h));
    }

    pub fn close_editor(&mut self, ui: &mut Ui<Msg>) {
        let now = ui.now;
        if let Some(mut e) = self.editor.take() {
            if e.listening {
                self.call(Call::SuspendHotkeys(false), After::Silent);
            }
            e.closing = Some(now);
            e.listening = false;
            self.old_editor = Some(e);
            self.timer(now + 0.25, Timer::ModalGone);
        }
    }

    pub fn validate(&self, ed: &mut Editor) {
        let s = self.s.as_ref().unwrap();
        let conflict = s.cfg.hotkeys.iter().find(|x| x.id != ed.id && x.vk == ed.vk && x.mods == ed.mods && ed.vk != 0);
        if let Some(c) = conflict {
            ed.hint_kind = HintKind::Err;
            ed.hint = format!("Already used by \"{}\".", hk_title(c));
        } else if ed.vk != 0 && ed.mods == 0 {
            ed.hint_kind = HintKind::Warn;
            ed.hint = format!(
                "No modifier key: {} will be taken over everywhere and stop doing its normal job in other apps.",
                vk_name(ed.vk)
            );
        } else {
            ed.hint_kind = HintKind::Plain;
            ed.hint.clear();
        }
    }

    pub fn editor_conflict(&self) -> bool {
        let (Some(s), Some(ed)) = (&self.s, &self.editor) else { return false };
        s.cfg.hotkeys.iter().any(|x| x.id != ed.id && x.vk == ed.vk && x.mods == ed.mods && ed.vk != 0)
    }

    // -------------------------------------------------------------- navigation

    pub fn go(&mut self, ui: &mut Ui<Msg>, p: Page) {
        if p == self.page {
            return;
        }
        let now = ui.now;
        let dir = if p.index() > self.page.index() { 1.0 } else { -1.0 };
        self.close_menu(now);
        ui.dismiss_tip();
        self.nav_t = now;
        if let Some(g) = ui.snapshot(view_id(self.page)) {
            if !ui.reduced {
                // Chromium captures the old view on the next frame, then starts both
                // animations: the old page stays frozen and fully visible for that frame
                self.vt = Some((g, now + 1.0 / 60.0, dir));
            }
        }
        self.page = p;
        // the new page renders inside the transition's update callback, a frame later
        self.page_t0 = if self.vt.is_some() { now + 1.0 / 60.0 } else { now };
        self.fresh = true;
        ui.scroll_to(view_id(p), 0.0, false);
    }

    /// The window mode was switched: the new view rises in like a fresh page.
    pub fn mode_changed(&mut self, ui: &mut Ui<Msg>) {
        let now = ui.now;
        self.close_menu(now);
        ui.dismiss_tip();
        self.vt = None;
        self.page_t0 = now;
        self.fresh = true;
        ui.arm_flip();
    }

    // -------------------------------------------------------------- per-frame

    pub fn tick(&mut self, ui: &mut Ui<Msg>) {
        let now = ui.now;
        let dt = (now - self.last_frame).clamp(0.0, 0.25);
        self.last_frame = now;
        // timers
        let mut fired = Vec::new();
        let mut keep = Vec::new();
        for (t, x) in self.timers.drain(..) {
            if t <= now + 1e-6 {
                fired.push(x);
            } else {
                keep.push((t, x));
            }
        }
        self.timers = keep;
        for t in fired {
            self.fire(ui, t);
        }
        // meters: peak decay (0.82 per 60 Hz frame, as the web's rAF loop did)
        let k = 0.82f32.powf((dt * 60.0) as f32);
        let mut falling = false;
        for lv in self.levels.values_mut() {
            lv.shown = lv.peak.max(lv.shown * k);
            if lv.shown < 0.002 {
                lv.shown = 0.0;
            }
            if lv.shown > lv.peak {
                falling = true;
            }
        }
        if falling && (self.compact() || matches!(self.page, Page::Playback | Page::Recording)) {
            ui.mark_busy();
        }
        // drag: auto-scroll near the edges of the page
        if let Some(d) = &self.drag {
            if let Some((vr, y, max)) = ui.scroll_view(view_id(self.page)) {
                let edge = 56.0;
                let mut v = 0.0;
                if d.py < vr.y + edge {
                    v = -((vr.y + edge - d.py) / 4.0).ceil();
                } else if d.py > vr.b() - edge {
                    v = ((d.py - vr.b() + edge) / 4.0).ceil();
                }
                let ny = (y + v * (dt as f32 * 60.0)).clamp(0.0, max);
                if v != 0.0 && (ny - y).abs() > 0.01 {
                    ui.scroll_to(view_id(self.page), ny, false);
                    self.drag_hit(ui);
                }
            }
        }
        if self.nav_t + 0.26 > now {
            ui.mark_busy();
        }
        if self.vt.as_ref().is_some_and(|v| now - v.1 > 0.42) {
            self.vt = None;
        }
        if self.drop.as_ref().is_some_and(|d| now - d.t0 > 0.46) {
            self.drop = None;
        }
        self.notice_tick(now);
    }

    fn notice_tick(&mut self, now: f64) {
        if let Some(n) = &self.notice {
            if let Some(t) = n.leaving {
                if now - t >= 0.25 {
                    let dismiss = n.then_dismiss;
                    self.notice = None;
                    if dismiss {
                        self.call(Call::DismissNotice, After::Silent);
                    }
                }
            }
        }
    }

    fn fire(&mut self, ui: &mut Ui<Msg>, t: Timer) {
        let now = ui.now;
        match t {
            Timer::RemoveToast(id) => {
                if let Some(t) = self.toasts.iter_mut().find(|t| t.id == id) {
                    if t.closing.is_none() {
                        t.closing = Some(now);
                        self.timer(now + 0.25, Timer::RemoveToast(id));
                    } else {
                        self.toasts.retain(|t| t.id != id);
                    }
                }
            }
            Timer::DeleteHotkey(id) => {
                self.hk_leaving.remove(&id);
                if let Some(s) = &mut self.s {
                    s.cfg.hotkeys.retain(|h| h.id != id);
                }
                self.call(Call::DeleteHotkey(id), After::OkToast("Hotkey deleted".into()));
            }
            Timer::PrioRemoved(flow, k) => {
                self.prio_leaving.remove(&(flow, k));
                let (enabled, mut list) = {
                    let p = self.s.as_ref().unwrap().cfg.priority(flow);
                    (p.enabled, p.devices.clone())
                };
                if k < list.len() {
                    list.remove(k);
                }
                self.save_prio(ui, flow, enabled, list);
                ui.arm_flip();
            }
            Timer::DragStateFlush => {
                if let Some(s) = self.deferred.take() {
                    self.apply_state(ui, s);
                }
            }
            Timer::CheckHotkeyErr(id, combo) => {
                let err =
                    self.s.as_ref().and_then(|s| s.hotkeys.iter().find(|h| h.id == id).and_then(|h| h.error.clone()));
                if let Some(e) = err {
                    self.toast(now, &format!("{combo}: {e}"), true);
                }
            }
            Timer::FocusRecorder => {
                if let Some(ed) = &mut self.editor {
                    if ed.focus_at.is_some() && !ed.listening {
                        ed.focus_at = None;
                        self.start_listen(ui);
                    }
                }
            }
            Timer::MenuGone => self.old_menus.retain(|m| m.closing.is_some_and(|t| now - t < 0.14)),
            Timer::ModalGone => {
                if self.old_editor.as_ref().is_some_and(|e| e.closing.is_some_and(|t| now - t >= 0.2)) {
                    self.old_editor = None;
                }
            }
        }
    }

    pub fn save_prio(&mut self, _ui: &mut Ui<Msg>, flow: Flow, enabled: bool, devices: Vec<DeviceRef>) {
        let now = _ui.now;
        self.touch("prio", now);
        if let Some(s) = &mut self.s {
            let p = s.cfg.priority_mut(flow);
            p.enabled = enabled;
            p.devices = devices.clone();
        }
        self.call(Call::SetPriority { flow, enabled, devices }, After::ErrToast);
    }

    pub fn save_settings(&mut self, now: f64) {
        self.touch("set", now);
        let st = self.settings().clone();
        self.call(Call::SaveSettings(st), After::Silent);
    }

    // -------------------------------------------------------------- recorder

    pub fn start_listen(&mut self, ui: &mut Ui<Msg>) {
        let Some(ed) = &mut self.editor else { return };
        if ed.listening {
            return;
        }
        ed.listening = true;
        ed.listen_t0 = ui.now;
        ed.live = Some(0);
        ed.keys_gen += 1;
        ed.focus_at = None;
        self.call(Call::SuspendHotkeys(true), After::Silent);
        ui.mark_busy();
    }

    pub fn stop_listen(&mut self, ui: &mut Ui<Msg>) {
        let Some(ed) = &mut self.editor else { return };
        if !ed.listening {
            return;
        }
        ed.listening = false;
        ed.listen_end = ui.now;
        ed.live = None;
        ed.keys_gen += 1;
        // every way the reference stops listening goes through `rec.blur()`
        if ui.focus == Some(hid("recorder")) {
            ui.focus = None;
        }
        self.call(Call::SuspendHotkeys(false), After::Silent);
        let mut ed = self.editor.take().unwrap();
        self.validate(&mut ed);
        self.editor = Some(ed);
        ui.mark_busy();
    }

    /// A key press. Returns true if it was consumed.
    pub fn key(&mut self, ui: &mut Ui<Msg>, vk: u32, down: bool, mods_now: u32) -> bool {
        let now = ui.now;
        // the recorder swallows everything while listening
        if self.editor.as_ref().is_some_and(|e| e.listening) {
            let is_mod = matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5);
            let ed = self.editor.as_mut().unwrap();
            let mods = mods_now | (ed.mods & 8);
            if is_mod {
                ed.live = Some(mods);
                ed.keys_gen += 1;
                ui.mark_busy();
                return true;
            }
            if !down {
                if vk == 0x2C {
                    // Print Screen arrives only on key-up
                    ed.vk = vk;
                    ed.mods = mods;
                    self.stop_listen(ui);
                }
                return true;
            }
            if vk == 0x1B && mods_now == 0 {
                self.stop_listen(ui);
                return true;
            }
            if vk == 0x2C || vk == 0xE5 {
                return true;
            }
            ed.vk = vk;
            ed.mods = mods;
            self.stop_listen(ui);
            return true;
        }
        if !down {
            return false;
        }
        // :focus-visible: a keypress (not a modifier, not a Ctrl/Alt/Win shortcut) shows the
        // ring on whatever has focus, even if a click focused it
        let is_mod = matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5);
        if !is_mod && mods_now & (1 | 2 | 8) == 0 && ui.focus.is_some() {
            ui.focus_visible = true;
            ui.mark_busy();
        }
        // reorder with the arrow keys on a focused grip
        if let Some(f) = ui.focus {
            let dir = match vk {
                0x25 | 0x26 => -1i32,
                0x27 | 0x28 => 1,
                _ => 0,
            };
            if dir != 0 {
                if let Some((list, key)) = self.grip_of(f) {
                    self.keyboard_move(ui, list, &key, dir);
                    return true;
                }
            }
        }
        match vk {
            0x1B => {
                if self.drag.is_some() {
                    self.finish_drag(ui, true);
                } else if self.menu.is_some() {
                    self.close_menu(now);
                } else if self.editor.is_some() {
                    self.close_editor(ui);
                }
                true
            }
            0x09 => {
                ui.tab(mods_now & 4 != 0);
                true
            }
            0x0D | 0x20 => ui.activate_focus(),
            0x31..=0x35 if mods_now == 2 && self.editor.is_none() && !self.compact() => {
                self.go(ui, ORDER[(vk - 0x31) as usize]);
                true
            }
            _ => false,
        }
    }

    pub fn grip_of(&self, f: Id) -> Option<(List, String)> {
        let s = self.s.as_ref()?;
        for flow in [Flow::Playback, Flow::Recording] {
            for d in s.devices.iter().filter(|d| d.flow == flow) {
                if hid(("grip", List::Cards(flow), &d.id)) == f {
                    return Some((List::Cards(flow), d.id.clone()));
                }
            }
            for r in &s.cfg.priority(flow).devices {
                if hid(("grip", List::Prio(flow), &r.id)) == f {
                    return Some((List::Prio(flow), r.id.clone()));
                }
            }
        }
        for h in &s.cfg.hotkeys {
            let k = h.id.to_string();
            if hid(("grip", List::Hotkeys, &k)) == f {
                return Some((List::Hotkeys, k));
            }
        }
        None
    }

    // -------------------------------------------------------------- drag to reorder

    /// Keys of a list, in display order.
    pub fn list_keys(&self, list: List) -> Vec<String> {
        let Some(s) = &self.s else { return Vec::new() };
        match list {
            List::Cards(flow) => self.visible_devices(flow).iter().map(|d| d.id.clone()).collect(),
            List::Hotkeys => s.cfg.hotkeys.iter().map(|h| h.id.to_string()).collect(),
            List::Prio(flow) => s.cfg.priority(flow).devices.iter().map(|r| r.id.clone()).collect(),
        }
    }

    pub fn item_id(list: List, key: &str) -> Id {
        match list {
            List::Cards(_) => hid(("card", key)),
            List::Hotkeys => hid(("hkrow", key)),
            List::Prio(f) => hid(("prow", f, key)),
        }
    }

    pub fn container_id(list: List) -> Id {
        hid(("list", list))
    }

    pub fn ordered<'a, T>(&self, list: List, items: Vec<(String, T)>) -> Vec<(String, T)>
    where
        T: 'a,
    {
        match &self.drag {
            Some(d) if d.list == list => {
                let mut items = items;
                let mut out = Vec::new();
                for k in &d.order {
                    if let Some(i) = items.iter().position(|x| &x.0 == k) {
                        out.push(items.remove(i));
                    }
                }
                out.extend(items);
                out
            }
            _ => items,
        }
    }

    pub fn start_drag(&mut self, ui: &mut Ui<Msg>, list: List, key: String, ev: &Ev) {
        if self.drag.is_some() {
            return;
        }
        let now = ui.now;
        ui.dismiss_tip();
        self.close_menu(now);
        let keys = self.list_keys(list);
        let Some(cont) = ui.rect(Self::container_id(list)) else { return };
        let slots: Vec<Rect> =
            keys.iter().map(|k| ui.rect(Self::item_id(list, k)).unwrap_or_default().offset(-cont.x, -cont.y)).collect();
        let Some(start_idx) = keys.iter().position(|k| *k == key) else { return };
        let st0 = ui.scroll_y(view_id(self.page));
        self.drop = None;
        self.drag = Some(Drag {
            list,
            key,
            sx: ev.x,
            sy: ev.y,
            px: ev.x,
            py: ev.y,
            slots,
            cont0: (cont.x, cont.y),
            st0,
            start_idx,
            before: keys.clone(),
            order: keys,
            moved: false,
        });
        ui.no_tips = true;
        ui.cursor_override = Some(Cursor::Grabbing);
        ui.mark_busy();
    }

    pub fn drag_move(&mut self, ui: &mut Ui<Msg>, x: f32, y: f32) {
        if let Some(d) = &mut self.drag {
            d.px = x;
            d.py = y;
            d.moved = true;
        } else {
            return;
        }
        self.drag_hit(ui);
        ui.mark_busy();
    }

    fn drag_hit(&mut self, ui: &mut Ui<Msg>) {
        let sy = ui.scroll_y(view_id(self.page));
        let Some(d) = &mut self.drag else { return };
        let (cx, cy) = (d.cont0.0, d.cont0.1 - (sy - d.st0));
        let (x, y) = (d.px - cx, d.py - cy);
        let cur = d.order.iter().position(|k| *k == d.key).unwrap();
        let hit =
            d.slots.iter().enumerate().find(|(i, r)| *i != cur && x >= r.x && x <= r.r() && y >= r.y && y <= r.b());
        if let Some((t, _)) = hit {
            let k = d.order.remove(cur);
            d.order.insert(t, k);
            ui.arm_flip();
        }
    }

    /// The dragged element's transform (translate to follow the pointer, scale 1.025).
    pub fn drag_xf(&self, ui: &Ui<Msg>, list: List, key: &str) -> Option<Xf> {
        let d = self.drag.as_ref().filter(|d| d.list == list && d.key == key && d.moved)?;
        let cur = d.order.iter().position(|k| k == key)?;
        let (s0, s1) = (d.slots[d.start_idx], d.slots[cur]);
        let sy = ui.scroll_y(view_id(self.page));
        Some(Xf {
            tx: d.px - d.sx - (s1.x - s0.x),
            ty: d.py - d.sy - (s1.y - s0.y) + (sy - d.st0),
            sx: 1.025,
            sy: 1.025,
            ..Xf::default()
        })
    }

    /// Transform while springing back after a drop.
    pub fn drop_xf(&self, ui: &Ui<Msg>, key: &str) -> Option<Xf> {
        let d = self.drop.as_ref().filter(|d| d.key == key)?;
        let p = (((ui.now - d.t0) / 0.46) as f32).clamp(0.0, 1.0);
        let k = SPRING.at(p);
        let f = d.from;
        Some(Xf {
            tx: f.tx * (1.0 - k),
            ty: f.ty * (1.0 - k),
            sx: f.sx + (1.0 - f.sx) * k,
            sy: f.sy + (1.0 - f.sy) * k,
            ..Xf::default()
        })
    }

    pub fn finish_drag(&mut self, ui: &mut Ui<Msg>, cancel: bool) {
        let Some(mut d) = self.drag.take() else { return };
        let now = ui.now;
        if cancel {
            d.order = d.before.clone();
            ui.arm_flip();
        }
        // spring back from where it is now
        self.drag = Some(Drag { order: d.order.clone(), ..d });
        let from = self.drag_xf(ui, self.drag.as_ref().unwrap().list, &self.drag.as_ref().unwrap().key);
        let d = self.drag.take().unwrap();
        if let Some(from) = from {
            if !ui.reduced {
                self.drop = Some(Dropping { key: d.key.clone(), from, t0: now });
            }
        }
        ui.no_tips = false;
        ui.cursor_override = None;
        if !cancel && d.order != d.before {
            self.commit_order(ui, d.list, d.order.clone());
        }
        if self.deferred.is_some() {
            self.timer(now + 0.48, Timer::DragStateFlush);
        }
        ui.mark_busy();
    }

    fn commit_order(&mut self, ui: &mut Ui<Msg>, list: List, keys: Vec<String>) {
        let now = ui.now;
        let Some(s) = &mut self.s else { return };
        match list {
            List::Cards(flow) => {
                // reorder locally so the grid doesn't snap back before the echo
                let mut mine: Vec<Device> =
                    keys.iter().filter_map(|k| s.devices.iter().find(|d| &d.id == k).cloned()).collect();
                let rest: Vec<Device> = s.devices.iter().filter(|d| !keys.contains(&d.id)).cloned().collect();
                let mut all: Vec<Device> = rest.iter().filter(|d| d.flow != flow).cloned().collect();
                let others: Vec<Device> = rest.iter().filter(|d| d.flow == flow).cloned().collect();
                mine.extend(others);
                let (pb, rc): (Vec<Device>, Vec<Device>) = if flow == Flow::Playback {
                    (mine, std::mem::take(&mut all))
                } else {
                    (std::mem::take(&mut all), mine)
                };
                s.devices = pb.into_iter().chain(rc).collect();
                self.call(Call::SetDeviceOrder { flow, ids: keys }, After::ErrToast);
            }
            List::Hotkeys => {
                s.cfg.hotkeys.sort_by_key(|h| keys.iter().position(|k| *k == h.id.to_string()).unwrap_or(usize::MAX));
                let ids = keys.iter().filter_map(|k| k.parse().ok()).collect();
                self.call(Call::ReorderHotkeys(ids), After::ErrToast);
            }
            List::Prio(flow) => {
                let p = s.cfg.priority(flow);
                let cur = p.devices.clone();
                let enabled = p.enabled;
                let devs: Vec<DeviceRef> =
                    keys.iter().filter_map(|k| cur.iter().find(|r| &r.id == k).cloned()).collect();
                self.save_prio(ui, flow, enabled, devs);
            }
        }
        let _ = now;
    }

    fn keyboard_move(&mut self, ui: &mut Ui<Msg>, list: List, key: &str, dir: i32) {
        let mut keys = self.list_keys(list);
        let Some(i) = keys.iter().position(|k| k == key) else { return };
        let to = i as i32 + dir;
        if to < 0 || to as usize >= keys.len() {
            return;
        }
        let k = keys.remove(i);
        keys.insert(to as usize, k);
        ui.arm_flip();
        self.commit_order(ui, list, keys);
    }

    pub fn pointer_up(&mut self, ui: &mut Ui<Msg>) {
        if self.drag.is_some() {
            self.finish_drag(ui, false);
        }
        self.vol_drag = None;
    }

    pub fn pointer_move(&mut self, ui: &mut Ui<Msg>, x: f32, y: f32) {
        if self.drag.is_some() {
            self.drag_move(ui, x, y);
        }
        if let Some((id, r)) = self.vol_drag.clone() {
            let v = slider_value(&r, x);
            self.set_volume(ui, &id, v);
        }
    }

    /// Called on any pointer down before the element handlers run (capture phase).
    pub fn pointer_down_capture(&mut self, ui: &mut Ui<Msg>, x: f32, y: f32) {
        let now = ui.now;
        if let Some(m) = &self.menu {
            let r = Rect::new(m.x, m.y, m.w, m.h);
            if !r.contains(x, y) {
                self.close_menu(now);
            }
        }
        // clicking anywhere but the recorder blurs it
        if self.editor.as_ref().is_some_and(|e| e.listening) && !ui.hov(hid("recorder")) {
            self.stop_listen(ui);
        }
    }

    pub fn set_volume(&mut self, ui: &mut Ui<Msg>, id: &str, v: f32) {
        let now = ui.now;
        let v = v.round().clamp(0.0, 100.0);
        self.touch(&format!("vol:{id}"), now);
        self.vol_local.insert(id.to_string(), v);
        if let Some(lv) = self.levels.get_mut(id) {
            lv.vol = v / 100.0;
        }
        self.call(Call::SetVolume { id: id.to_string(), volume: v / 100.0 }, After::Silent);
        ui.mark_busy();
    }

    // -------------------------------------------------------------- devices helpers

    pub fn visible_devices(&self, flow: Flow) -> Vec<&Device> {
        let Some(s) = &self.s else { return Vec::new() };
        let st = &s.cfg.settings;
        s.devices
            .iter()
            .filter(|d| {
                d.flow == flow
                    && (d.state == DevState::Active
                        || (d.state == DevState::Disabled && st.show_disabled)
                        || (d.state == DevState::Unplugged && st.show_unplugged))
            })
            .collect()
    }

    pub fn dev(&self, id: &str) -> Option<&Device> {
        self.s.as_ref()?.devices.iter().find(|d| d.id == id)
    }

    pub fn is_fav(&self, d: &Device) -> bool {
        self.s.as_ref().is_some_and(|s| s.cfg.favourites.iter().any(|f| f.id == d.id))
    }

    pub fn make_default(&mut self, ui: &mut Ui<Msg>, id: &str, roles: Option<RoleSel>) {
        let Some(d) = self.dev(id).cloned() else { return };
        let both = roles == Some(RoleSel::Both) || (roles.is_none() && self.settings().dual_switch);
        let set_def = roles != Some(RoleSel::Comms);
        let set_comms = both || roles == Some(RoleSel::Comms);
        // Optimistic: light the card up immediately, the backend event confirms.
        if set_def && !self.rendered_default.get(id).copied().unwrap_or(false) {
            self.pending.insert(id.to_string());
            ui.trigger(hid(("card", id)), "pulse");
            ui.trigger(hid(("crow", id)), "pulse");
            self.rendered_default.insert(id.to_string(), true);
        }
        let (pd, pc) = match &self.opt_default {
            Some((f, i, a, b)) if *f == d.flow && i == id => (*a, *b),
            _ => (false, false),
        };
        self.opt_default = Some((d.flow, id.to_string(), set_def || pd, set_comms || pc));
        self.call(Call::SetDefault { id: id.to_string(), roles }, After::DefaultFailed(title(&d)));
    }
}

// ------------------------------------------------------------------ text helpers (from app.js)

pub fn title(d: &Device) -> String {
    if d.desc.is_empty() {
        d.name.clone()
    } else {
        d.desc.clone()
    }
}
pub fn sub(d: &Device) -> String {
    if d.iface.is_empty() {
        d.name.clone()
    } else {
        d.iface.clone()
    }
}
pub fn ref_title(r: &DeviceRef) -> String {
    if r.desc.is_empty() {
        r.name.clone()
    } else {
        r.desc.clone()
    }
}
pub fn form_icon(f: &str) -> &'static str {
    match f {
        "line" | "network" | "digital" => "digital",
        "headphones" => "headphones",
        "headset" => "headset",
        "microphone" => "microphone",
        "display" => "display",
        "handset" => "handset",
        _ => "speakers",
    }
}
pub fn flow_name(f: Flow) -> &'static str {
    if f == Flow::Recording {
        "Input"
    } else {
        "Output"
    }
}
pub fn roles_label(r: RoleSel, f: Flow) -> String {
    let w = if f == Flow::Recording { "input" } else { "output" };
    match r {
        RoleSel::Both => format!("Default {w} + communications"),
        RoleSel::Default => format!("Default {w}"),
        RoleSel::Comms => format!("Communications {w}"),
    }
}

pub fn vk_name(vk: u32) -> String {
    let n = match vk {
        8 => "Backspace",
        9 => "Tab",
        13 => "Enter",
        19 => "Pause",
        20 => "Caps Lock",
        27 => "Esc",
        32 => "Space",
        33 => "Page Up",
        34 => "Page Down",
        35 => "End",
        36 => "Home",
        37 => "←",
        38 => "↑",
        39 => "→",
        40 => "↓",
        44 => "Print Screen",
        45 => "Insert",
        46 => "Delete",
        93 => "Menu",
        106 => "Num *",
        107 => "Num +",
        109 => "Num −",
        110 => "Num .",
        111 => "Num /",
        144 => "Num Lock",
        145 => "Scroll Lock",
        186 => ";",
        187 => "=",
        188 => ",",
        189 => "-",
        190 => ".",
        191 => "/",
        192 => "`",
        219 => "[",
        220 => "\\",
        221 => "]",
        222 => "'",
        226 => "\\",
        173 => "Mute",
        174 => "Volume −",
        175 => "Volume +",
        176 => "Next track",
        177 => "Prev track",
        178 => "Stop",
        179 => "Play/Pause",
        180 => "Mail",
        182 => "App 1",
        183 => "App 2",
        _ => "",
    };
    if !n.is_empty() {
        return n.to_string();
    }
    match vk {
        65..=90 | 48..=57 => char::from_u32(vk).unwrap().to_string(),
        96..=105 => format!("Num {}", vk - 96),
        112..=135 => format!("F{}", vk - 111),
        _ => format!("Key {vk}"),
    }
}

pub fn combo_parts(mods: u32, vk: u32) -> Vec<String> {
    let mut p = Vec::new();
    if mods & 2 != 0 {
        p.push("Ctrl".to_string());
    }
    if mods & 1 != 0 {
        p.push("Alt".to_string());
    }
    if mods & 4 != 0 {
        p.push("Shift".to_string());
    }
    if mods & 8 != 0 {
        p.push("Win".to_string());
    }
    if vk != 0 {
        p.push(vk_name(vk));
    }
    p
}

pub fn hk_title(h: &Hotkey) -> String {
    match &h.action {
        Action::Switch { device, .. } => format!("Switch to {}", ref_title(device)),
        Action::Cycle { flow, .. } => format!("Cycle {}", if *flow == Flow::Recording { "inputs" } else { "outputs" }),
        Action::ToggleMute { flow } => {
            format!("Mute / unmute default {}", if *flow == Flow::Recording { "input" } else { "output" })
        }
    }
}

pub fn slider_value(r: &Rect, x: f32) -> f32 {
    ((x - r.x - 9.0) / (r.w - 18.0).max(1.0) * 100.0).clamp(0.0, 100.0)
}

/// Menu box size, measured like the browser would lay it out.
pub fn menu_size(items: &[MenuItem]) -> (f32, f32) {
    let mut w: f32 = 0.0;
    let mut h = 10.0;
    for it in items {
        match it {
            MenuItem::Header(t) => {
                let tw = super::text::layout(&upper(t), &TextStyle { ls: 0.6, ..bodyw(11.0, 600.0) }, None).w;
                w = w.max(tw + 20.0);
                h += 12.0 + (11.0f32 * 1.45);
            }
            MenuItem::Sep => h += 9.0,
            MenuItem::Item { label, hint, .. } => {
                let lw = super::text::layout(label, &body(13.0), None).w;
                let hw = hint.as_ref().map_or(0.0, |s| super::text::layout(s, &body(11.5), None).w + 10.0);
                w = w.max(10.0 + 16.0 + 10.0 + lw + hw + 10.0);
                h += 34.0;
            }
        }
    }
    ((super::text::lu(w) + 10.0).max(230.0), h)
}

use super::text::TextStyle;
