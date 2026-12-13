//! Controller: owns the config + latest device list and ties audio, hotkeys,
//! tray, OSD and UI together. All audio calls happen outside the state lock.

use crate::audio::{self, AudioEvent, AudioHandle, Device, Flow, Roles};
use crate::config::{self, Action, Config, DeviceRef, Hotkey, Loaded, RoleSel, Settings};
use crate::gui::app::{Backend, Call, HkInfo, Snap};
use crate::host::{Host, HostCmd};
use crate::hotkeys::{self, Binding, HotkeyHandle};
use crate::ipc::{Outbox, ToUi};
use crate::resolve::{apply_order, heal, resolve};
use crate::{logf, sys, tray};
use crossbeam_channel::{select, unbounded, Receiver, Sender};
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Osd {
    pub icon: String,
    pub title: String,
    pub subtitle: String,
    pub warn: bool,
    /// Volume 0..=1: draws the level bar and percentage in place of the subtitle.
    pub level: Option<f32>,
}

pub struct St {
    pub cfg: Config,
    pub devs: Vec<Device>,
    pub hk_err: HashMap<u32, String>,
    pub suspended: bool,
    pub notice: Option<String>,
    prev_active: HashSet<String>,
    prev_default: HashMap<Flow, Option<String>>,
    seen_first: bool,
    light: bool,
}

pub struct Ctl {
    pub host: Host,
    pub audio: AudioHandle,
    hk: HotkeyHandle,
    pub st: Mutex<St>,
    pub accent: String,
    /// Serialises hotkey/tray actions so two quick presses can't race each other.
    act: Mutex<()>,
}

fn roles(r: RoleSel) -> Roles {
    Roles { default: r != RoleSel::Comms, comms: r != RoleSel::Default }
}

/// Start the controller. Returns it and whether the window should open now.
pub fn start(host: Host, autostart: bool) -> Result<(Arc<Ctl>, bool), Box<dyn std::error::Error>> {
    let (aev_tx, aev_rx) = unbounded();
    let audio = audio::spawn(aev_tx);
    let (hk_tx, hk_rx) = unbounded();
    let hk = hotkeys::spawn(hk_tx);

    let (cfg, notice) = match config::load() {
        Loaded::Ok(c) => (*c, None),
        Loaded::Corrupt(p) => (
            Config::default(),
            Some(format!(
                "Your settings file was damaged, so settings were reset. The old file was kept as {}.",
                p.display()
            )),
        ),
        Loaded::Missing => {
            let all = audio.list(true).unwrap_or_default();
            match config::import_audio_switcher(&all) {
                Some((c, n)) => {
                    logf!("imported {n} hotkeys from Audio Switcher");
                    (c, Some(format!("Imported {n} hotkey(s) from Audio Switcher. Close Audio Switcher so the shortcuts are free.")))
                }
                None => (Config::default(), None),
            }
        }
    };
    config::save(&cfg);
    sys::sync_autostart(cfg.settings.start_with_windows);
    let show = !autostart || cfg.settings.show_on_login;

    let ctl = Arc::new(Ctl {
        host,
        audio,
        hk,
        accent: sys::accent_color(),
        act: Mutex::new(()),
        st: Mutex::new(St {
            cfg,
            devs: Vec::new(),
            hk_err: HashMap::new(),
            suspended: false,
            notice,
            prev_active: HashSet::new(),
            prev_default: HashMap::new(),
            seen_first: false,
            light: sys::light_taskbar(),
        }),
    });
    ctl.apply_hotkeys();

    let c = ctl.clone();
    std::thread::Builder::new().name("controller".into()).spawn(move || c.event_loop(aev_rx, hk_rx))?;
    Ok((ctl, show))
}

impl Ctl {
    fn event_loop(self: Arc<Self>, audio_rx: Receiver<AudioEvent>, hk_rx: Receiver<u32>) {
        loop {
            select! {
                recv(audio_rx) -> ev => match ev {
                    Ok(AudioEvent::Devices(d)) => self.on_devices(d),
                    Ok(AudioEvent::Levels(l)) => self.host.send(HostCmd::Levels(l)),
                    Err(_) => break,
                },
                recv(hk_rx) -> id => match id {
                    Ok(id) => { let me = self.clone(); std::thread::spawn(move || me.on_hotkey(id)); }
                    Err(_) => break,
                },
                default(Duration::from_secs(20)) => self.check_theme(),
            }
        }
    }

    /// Taskbar theme can flip at runtime (and with it, the right tray glyph colour).
    fn check_theme(&self) {
        let light = sys::light_taskbar();
        let changed = {
            let mut st = self.st.lock();
            std::mem::replace(&mut st.light, light) != light
        };
        if changed {
            self.refresh_tray();
        }
    }

    pub fn on_devices(self: &Arc<Self>, mut devs: Vec<Device>) {
        let mut switches: Vec<(String, String, Flow, Roles)> = Vec::new();
        {
            let mut guard = self.st.lock();
            let st = &mut *guard;
            let healed = heal(&mut st.cfg, &devs);
            apply_order(&mut devs, &st.cfg.device_order);
            let active: HashSet<String> = devs.iter().filter(|d| d.active()).map(|d| d.id.clone()).collect();
            let dual = st.cfg.settings.dual_switch;

            for flow in [Flow::Playback, Flow::Recording] {
                let pr = st.cfg.priority(flow);
                if !pr.enabled {
                    continue;
                }
                let ranked: Vec<&Device> = pr.devices.iter().filter_map(|r| resolve(r, &devs)).collect();
                let Some(best) = ranked.first() else { continue };
                let cur = devs.iter().find(|d| d.flow == flow && d.default && d.active());
                let prev_def = st.prev_default.get(&flow).cloned().flatten();
                let came_back = ranked.iter().any(|d| !st.prev_active.contains(&d.id));
                let lost_default = prev_def.as_ref().is_some_and(|id| !active.contains(id));
                if !(came_back || lost_default || cur.is_none() || !st.seen_first) {
                    continue;
                }
                let cur_rank = cur.and_then(|c| ranked.iter().position(|d| d.id == c.id)).unwrap_or(usize::MAX);
                if cur_rank > 0 {
                    let r = Roles { default: true, comms: dual };
                    switches.push((best.id.clone(), best.name.clone(), flow, r));
                }
            }

            st.prev_default = [Flow::Playback, Flow::Recording]
                .into_iter()
                .map(|f| (f, devs.iter().find(|d| d.flow == f && d.default && d.active()).map(|d| d.id.clone())))
                .collect();
            st.prev_active = active;
            st.seen_first = true;
            st.devs = devs;
            if healed {
                config::save(&st.cfg);
            }
        }
        for (id, name, flow, r) in switches {
            logf!("auto-switch {:?} -> {}", flow, name);
            match self.audio.set_default(&id, r) {
                Ok(()) => self.osd_async(Osd {
                    icon: self.form_of(&id),
                    title: name,
                    subtitle: format!("Auto-switched {}", if flow == Flow::Playback { "output" } else { "input" }),
                    warn: false,
                    level: None,
                }),
                Err(e) => logf!("auto-switch failed: {e}"),
            }
        }
        self.refresh_tray();
        self.emit_state();
    }

    fn form_of(&self, id: &str) -> String {
        self.st.lock().devs.iter().find(|d| d.id == id).map(|d| d.form.to_string()).unwrap_or_else(|| "speakers".into())
    }

    /// The tray lives on the UI thread; send it a snapshot.
    pub fn refresh_tray(&self) {
        let (cfg, devs) = {
            let st = self.st.lock();
            (st.cfg.clone(), st.devs.clone())
        };
        self.host.send(HostCmd::Tray(Box::new((cfg, devs))));
    }

    pub fn emit_state(&self) {
        if !self.host.ui_open() {
            return; // nobody to tell; the window gets a fresh snapshot when it opens
        }
        self.host.send(HostCmd::State(Box::new(self.snap())));
    }

    pub fn snap(&self) -> Snap {
        let st = self.st.lock();
        let hotkeys = st
            .cfg
            .hotkeys
            .iter()
            .map(|h| HkInfo {
                id: h.id,
                error: if st.suspended { None } else { st.hk_err.get(&h.id).cloned() },
                connected: match &h.action {
                    Action::Switch { device, .. } => resolve(device, &st.devs).is_some(),
                    _ => true,
                },
            })
            .collect();
        Snap {
            devices: st.devs.clone(),
            cfg: st.cfg.clone(),
            hotkeys,
            notice: st.notice.clone(),
            accent: self.accent.clone(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            config_path: config::path().display().to_string(),
        }
    }

    // ------------------------------------------------------------ hotkeys

    pub fn apply_hotkeys(&self) {
        let mut st = self.st.lock();
        let mut binds = Vec::new();
        let mut errors = HashMap::new();
        if !st.suspended {
            let mut seen: HashMap<(u32, u32), u32> = HashMap::new();
            for h in st.cfg.hotkeys.iter().filter(|h| h.enabled && h.vk != 0) {
                if seen.insert((h.mods, h.vk), h.id).is_some() {
                    errors.insert(h.id, "Same shortcut as another hotkey above".to_string());
                    continue;
                }
                binds.push(Binding { id: h.id, mods: h.mods, vk: h.vk });
            }
        }
        errors.extend(self.hk.set(binds));
        st.hk_err = errors;
    }

    pub fn suspend_hotkeys(&self, on: bool) {
        {
            let mut st = self.st.lock();
            if st.suspended == on {
                return;
            }
            st.suspended = on;
        }
        self.apply_hotkeys();
        if !on {
            self.emit_state();
        }
    }

    fn on_hotkey(self: &Arc<Self>, id: u32) {
        let _serial = self.act.lock();
        let action = {
            let st = self.st.lock();
            if st.suspended {
                return;
            }
            st.cfg.hotkeys.iter().find(|h| h.id == id && h.enabled).map(|h| h.action.clone())
        };
        if let Some(a) = action {
            self.run_action(a);
        }
    }

    pub fn run_action(self: &Arc<Self>, action: Action) {
        match Some(action) {
            Some(Action::Switch { device, roles: r }) => self.switch_ref(&device, roles(r), true),
            Some(Action::Cycle { flow, roles: r }) => self.cycle(flow, Some(roles(r)), true),
            Some(Action::ToggleMute { flow }) => match self.audio.toggle_mute_default(flow) {
                Ok((name, muted)) => self.osd(Osd {
                    icon: if muted {
                        "muted".into()
                    } else if flow == Flow::Recording {
                        "microphone".into()
                    } else {
                        "speakers".into()
                    },
                    title: if muted { "Muted".into() } else { "Unmuted".into() },
                    subtitle: name,
                    warn: muted,
                    level: None,
                }),
                Err(e) => self.osd(Osd {
                    icon: "none".into(),
                    title: "Can't toggle mute".into(),
                    subtitle: e,
                    warn: true,
                    level: None,
                }),
            },
            None => {}
        }
    }

    fn default_roles(&self) -> Roles {
        Roles { default: true, comms: self.st.lock().cfg.settings.dual_switch }
    }

    /// Resolve a remembered device and make it default. If our device list was stale
    /// (missed notification), re-scan once and try again before giving up.
    pub fn switch_ref(self: &Arc<Self>, r: &DeviceRef, roles: Roles, osd: bool) {
        for attempt in 0..2 {
            let target = {
                let st = self.st.lock();
                resolve(r, &st.devs).map(|d| (d.id.clone(), d.name.clone(), d.form))
            };
            let res = match &target {
                Some((id, _, _)) => self.audio.set_default(id, roles),
                None => Err("not connected".into()),
            };
            match (res, target) {
                (Ok(()), Some((_, name, form))) => {
                    if osd {
                        self.osd(Osd {
                            icon: form.into(),
                            title: name,
                            subtitle: subtitle(r.flow, roles),
                            warn: false,
                            level: None,
                        });
                    }
                    return;
                }
                _ if attempt == 0 => {
                    if let Ok(devs) = self.audio.list(false) {
                        self.on_devices(devs);
                    }
                }
                (res, _) => {
                    let why = res.err().unwrap_or_default();
                    logf!("switch to '{}' failed: {why}", r.name);
                    if osd {
                        self.osd(Osd {
                            icon: "none".into(),
                            title: r.name.clone(),
                            subtitle: "Not connected".into(),
                            warn: true,
                            level: None,
                        });
                    }
                    self.refresh_tray();
                }
            }
        }
    }

    pub fn switch_by_id(self: &Arc<Self>, id: &str, r: Option<Roles>, osd: bool) {
        let dref = self.st.lock().devs.iter().find(|d| d.id == id).map(DeviceRef::of);
        match dref {
            Some(d) => self.switch_ref(&d, r.unwrap_or_else(|| self.default_roles()), osd),
            None => self.refresh_tray(),
        }
    }

    /// Next device in the favourites (or, without favourites, all connected devices).
    pub fn cycle(self: &Arc<Self>, flow: Flow, r: Option<Roles>, osd: bool) {
        let _serial = self.act.try_lock(); // tray-triggered; hotkey path already holds it
        let next = {
            let st = self.st.lock();
            let list = tray::menu_devices(&st.cfg, &st.devs, flow);
            if list.is_empty() {
                None
            } else {
                let cur = list.iter().position(|d| d.default);
                let i = cur.map_or(0, |i| (i + 1) % list.len());
                Some(DeviceRef::of(list[i]))
            }
        };
        match next {
            Some(d) => self.switch_ref(&d, r.unwrap_or_else(|| self.default_roles()), osd),
            None if osd => self.osd(Osd {
                icon: "none".into(),
                title: "No devices to cycle".into(),
                subtitle: String::new(),
                warn: true,
                level: None,
            }),
            None => {}
        }
    }

    /// Wheel over the tray icon: move the default output's volume by `delta` (a fraction
    /// of full scale) and show the new level. Mute is left as it is, as in Windows' own
    /// endpoint-volume API; the popup shows the muted icon so it is not a silent surprise.
    pub fn step_volume(self: &Arc<Self>, delta: f32) -> Result<(), String> {
        let v = self.audio.step_volume(Flow::Playback, delta).inspect_err(|_| self.audio.rescan())?;
        self.osd(Osd {
            icon: if v.muted { "muted".into() } else { self.form_of(&v.id) },
            title: v.name,
            subtitle: String::new(),
            warn: v.muted,
            level: Some(v.level),
        });
        Ok(())
    }

    pub fn osd(self: &Arc<Self>, o: Osd) {
        let enabled = self.st.lock().cfg.settings.osd;
        if enabled && !sys::fullscreen_app_running() {
            self.host.send(HostCmd::Osd(o));
        }
    }

    fn osd_async(self: &Arc<Self>, o: Osd) {
        let me = self.clone();
        std::thread::spawn(move || me.osd(o));
    }

    /// The window's process is gone: stop metering, and make sure hotkeys are live again
    /// (it may have died while the editor was listening).
    pub fn on_main_closed(&self) {
        self.audio.metering(false);
        self.suspend_hotkeys(false);
    }

    // ------------------------------------------------------------ mutations from the UI

    /// Remember where the window was left in a mode.
    pub fn save_window(&self, compact: bool, g: config::Geom) {
        let mut st = self.st.lock();
        let slot = if compact { &mut st.cfg.window.compact } else { &mut st.cfg.window.full };
        if *slot != Some(g) {
            *slot = Some(g);
            config::save(&st.cfg);
        }
    }

    pub fn save_settings(&self, s: Settings) {
        {
            let mut st = self.st.lock();
            if st.cfg.settings.start_with_windows != s.start_with_windows {
                sys::sync_autostart(s.start_with_windows);
            }
            st.cfg.settings = s;
            config::save(&st.cfg);
        }
        self.refresh_tray();
        self.emit_state();
    }

    pub fn save_hotkey(&self, mut h: Hotkey) -> u32 {
        {
            let mut st = self.st.lock();
            if h.id == 0 || !st.cfg.hotkeys.iter().any(|x| x.id == h.id) {
                h.id = st.cfg.hotkeys.iter().map(|x| x.id).max().unwrap_or(0) + 1;
                st.cfg.hotkeys.push(h.clone());
            } else if let Some(x) = st.cfg.hotkeys.iter_mut().find(|x| x.id == h.id) {
                *x = h.clone();
            }
            config::save(&st.cfg);
        }
        self.apply_hotkeys();
        self.emit_state();
        h.id
    }

    pub fn delete_hotkey(&self, id: u32) {
        {
            let mut st = self.st.lock();
            st.cfg.hotkeys.retain(|h| h.id != id);
            config::save(&st.cfg);
        }
        self.apply_hotkeys();
        self.emit_state();
    }

    pub fn reorder_hotkeys(&self, ids: Vec<u32>) {
        {
            let mut st = self.st.lock();
            st.cfg.hotkeys.sort_by_key(|h| ids.iter().position(|i| *i == h.id).unwrap_or(usize::MAX));
            config::save(&st.cfg);
        }
        self.emit_state();
    }

    /// Save the card order for one direction. Devices not shown right now (e.g. unplugged)
    /// keep their saved place after the visible ones.
    pub fn set_device_order(&self, flow: Flow, ids: Vec<String>) {
        {
            let mut guard = self.st.lock();
            let st = &mut *guard;
            let shown: Vec<DeviceRef> = ids
                .iter()
                .filter_map(|id| st.devs.iter().find(|d| &d.id == id && d.flow == flow))
                .map(DeviceRef::of)
                .collect();
            let mut order: Vec<DeviceRef> = st.cfg.device_order.iter().filter(|r| r.flow != flow).cloned().collect();
            let rest: Vec<DeviceRef> = st
                .cfg
                .device_order
                .iter()
                .filter(|r| r.flow == flow && !shown.iter().any(|s| s.id == r.id))
                .cloned()
                .collect();
            order.extend(shown);
            order.extend(rest);
            st.cfg.device_order = order;
            apply_order(&mut st.devs, &st.cfg.device_order);
            config::save(&st.cfg);
        }
        self.refresh_tray();
        self.emit_state();
    }

    pub fn toggle_favourite(&self, id: &str) {
        {
            let mut st = self.st.lock();
            let Some(d) = st.devs.iter().find(|d| d.id == id).cloned() else { return };
            let pos =
                st.cfg.favourites.iter().position(|f| resolve(f, std::slice::from_ref(&d)).is_some() || f.id == d.id);
            match pos {
                Some(i) => {
                    st.cfg.favourites.remove(i);
                }
                None => st.cfg.favourites.push(DeviceRef::of(&d)),
            }
            config::save(&st.cfg);
        }
        self.refresh_tray();
        self.emit_state();
    }

    pub fn set_priority(self: &Arc<Self>, flow: Flow, enabled: bool, devices: Vec<DeviceRef>) {
        let devs = {
            let mut st = self.st.lock();
            let p = st.cfg.priority_mut(flow);
            p.enabled = enabled;
            p.devices = devices;
            config::save(&st.cfg);
            st.seen_first = false; // re-evaluate now, as on startup
            st.devs.clone()
        };
        self.on_devices(devs);
    }

    pub fn dismiss_notice(&self) {
        self.st.lock().notice = None;
        self.emit_state();
    }
}

fn subtitle(flow: Flow, r: Roles) -> String {
    let what = if flow == Flow::Playback { "output" } else { "input" };
    match (r.default, r.comms) {
        (true, true) => format!("Default {what} + communications"),
        (true, false) => format!("Default {what}"),
        _ => format!("Communications {what}"),
    }
}

// ------------------------------------------------------------ the UI's backend

/// Runs the window's calls in order on one worker thread and sends each result back
/// to that window's process. The thread ends when the backend is dropped.
pub struct RealBackend {
    tx: Sender<(u64, Call)>,
}

impl RealBackend {
    pub fn new(ctl: Arc<Ctl>, out: Arc<Outbox<ToUi>>) -> RealBackend {
        let (tx, rx) = unbounded::<(u64, Call)>();
        let c = ctl.clone();
        let _ = std::thread::Builder::new().name("ui-calls".into()).spawn(move || {
            for (ticket, call) in rx {
                let r = c.ui_call(call);
                out.push(ToUi::Result { ticket, r });
            }
        });
        RealBackend { tx }
    }
}

impl Backend for RealBackend {
    fn call(&self, ticket: u64, c: Call) {
        let _ = self.tx.send((ticket, c));
    }
}

impl Ctl {
    fn ui_call(self: &Arc<Self>, c: Call) -> Result<u32, String> {
        match c {
            Call::SetDefault { id, roles: r } => {
                let r = match r {
                    Some(x) => roles(x),
                    None => self.default_roles(),
                };
                let res = self.audio.set_default(&id, r);
                if res.is_err() {
                    self.audio.rescan();
                }
                res.map(|_| 0)
            }
            Call::SetVolume { id, volume } => self.audio.set_volume(&id, volume).map(|_| 0),
            Call::SetMute { id, muted } => self.audio.set_mute(&id, muted).map(|_| 0),
            Call::SetEnabled { id, enabled } => self.audio.set_enabled(&id, enabled).map(|_| 0),
            Call::SaveSettings(s) => {
                self.save_settings(s);
                Ok(0)
            }
            Call::SaveHotkey(h) => {
                if h.vk == 0 {
                    return Err("Press a key for the shortcut".into());
                }
                Ok(self.save_hotkey(h))
            }
            Call::DeleteHotkey(id) => {
                self.delete_hotkey(id);
                Ok(0)
            }
            Call::SuspendHotkeys(on) => {
                self.suspend_hotkeys(on);
                Ok(0)
            }
            Call::TestHotkey(h) => {
                let me = self.clone();
                std::thread::spawn(move || me.run_action(h.action));
                Ok(0)
            }
            Call::ReorderHotkeys(ids) => {
                self.reorder_hotkeys(ids);
                Ok(0)
            }
            Call::SetDeviceOrder { flow, ids } => {
                self.set_device_order(flow, ids);
                Ok(0)
            }
            Call::ToggleFavourite(id) => {
                self.toggle_favourite(&id);
                Ok(0)
            }
            Call::SetPriority { flow, enabled, devices } => {
                let me = self.clone();
                std::thread::spawn(move || me.set_priority(flow, enabled, devices));
                Ok(0)
            }
            Call::DismissNotice => {
                self.dismiss_notice();
                Ok(0)
            }
            Call::OpenSoundPanel(rec) => {
                sys::open_sound_panel(rec);
                Ok(0)
            }
            Call::OpenDataFolder => {
                sys::open_folder(&crate::log::data_dir());
                Ok(0)
            }
            Call::Quit => {
                self.host.send(HostCmd::Exit);
                Ok(0)
            }
        }
    }
}
