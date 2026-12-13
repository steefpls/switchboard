//! `--dev-record <scene.txt> <out-dir>`: run the real UI against a mock backend on a
//! virtual clock and write PNG frames. The same scene scripts drive the old web UI
//! (tools/record/compare.py), so the two can be compared frame by frame.
//! Nothing here touches the real audio devices, the mouse or the keyboard.

use crate::audio::{DevState, Device, Flow};
use crate::config::{Action, Config, DeviceRef, Hotkey, Priority, RoleSel, Settings};
use crate::gui::app::{App, Backend, Call, HkInfo, Snap};
use crate::gui::driver::Driver;
use crate::gui::gfx::Gfx;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

// ------------------------------------------------------------------ mock (tools/record/mock.js)

fn guid(n: u64) -> String {
    format!(
        "{{0.0.{}.00000000}}.{{{:x}-6c1e-4f6a-9d3b-{:012x}}}",
        if n < 100 { 0 } else { 1 },
        0x3f2a6b10u64 + n * 7919,
        0x5e7a00000000u64 + n * 104729
    )
}

fn dev(n: u64, flow: Flow, desc: &str, iface: &str, form: &'static str, f: impl FnOnce(&mut Device)) -> Device {
    let mut d = Device {
        id: guid(n),
        flow,
        name: format!("{desc} ({iface})"),
        desc: desc.into(),
        iface: iface.into(),
        state: DevState::Active,
        form,
        default: false,
        comms: false,
        volume: 0.72,
        muted: false,
    };
    f(&mut d);
    d
}

pub struct Mock {
    pub devices: Vec<Device>,
    pub cfg: Config,
    pub notice: Option<String>,
    pub accent: String,
    /// virtual time of the next state push (debounced 35 ms, as mock.js)
    push_at: Option<f64>,
    results: Vec<(f64, u64, Result<u32, String>)>,
}

fn reff(d: &Device) -> DeviceRef {
    DeviceRef::of(d)
}

impl Mock {
    pub fn new() -> Mock {
        use Flow::*;
        let devices = vec![
            dev(1, Playback, "Headphones", "Scarlett 2i2 USB", "headphones", |d| {
                d.default = true;
                d.volume = 0.64
            }),
            dev(2, Playback, "Speakers", "Realtek(R) Audio", "speakers", |d| d.volume = 0.38),
            dev(3, Playback, "Headset Earphone", "Arctis Nova 7", "headset", |d| {
                d.comms = true;
                d.volume = 0.81
            }),
            dev(4, Playback, "LG ULTRAGEAR", "NVIDIA High Definition Audio", "display", |d| d.volume = 1.0),
            dev(5, Playback, "Digital Output", "Realtek(R) Audio", "digital", |d| {
                d.state = DevState::Disabled;
                d.volume = 1.0
            }),
            dev(6, Playback, "Line Out", "Realtek(R) Audio", "line", |d| {
                d.state = DevState::Unplugged;
                d.volume = 0.5
            }),
            dev(11, Recording, "Microphone", "Scarlett 2i2 USB", "microphone", |d| {
                d.default = true;
                d.volume = 0.7
            }),
            dev(12, Recording, "Headset Microphone", "Arctis Nova 7", "headset", |d| {
                d.comms = true;
                d.volume = 0.9
            }),
            dev(13, Recording, "Microphone Array", "Realtek(R) Audio", "microphone", |d| d.volume = 0.55),
            dev(14, Recording, "Stereo Mix", "Realtek(R) Audio", "line", |d| {
                d.state = DevState::Disabled;
                d.volume = 0.5
            }),
        ];
        let find = |desc: &str, iface: &str| reff(devices.iter().find(|d| d.desc == desc && d.iface == iface).unwrap());
        let cfg = Config {
            version: 1,
            settings: Settings {
                start_with_windows: true,
                show_on_login: false,
                close_to_tray: true,
                dual_switch: true,
                osd: true,
                osd_position: "bottom".into(),
                tray_click: "window".into(),
                tray_middle_click: true,
                tray_scroll_volume: true,
                show_disabled: false,
                show_unplugged: false,
                theme: "dark".into(),
                window_mode: "full".into(),
            },
            hotkeys: vec![
                Hotkey {
                    id: 1,
                    mods: 3,
                    vk: 0x31,
                    enabled: true,
                    action: Action::Switch { device: find("Headphones", "Scarlett 2i2 USB"), roles: RoleSel::Both },
                },
                Hotkey {
                    id: 2,
                    mods: 3,
                    vk: 0x32,
                    enabled: true,
                    action: Action::Switch { device: find("Speakers", "Realtek(R) Audio"), roles: RoleSel::Both },
                },
                Hotkey { id: 3, mods: 3, vk: 0x4d, enabled: true, action: Action::ToggleMute { flow: Recording } },
                Hotkey {
                    id: 4,
                    mods: 3,
                    vk: 0xc0,
                    enabled: true,
                    action: Action::Cycle { flow: Playback, roles: RoleSel::Both },
                },
            ],
            favourites: vec![
                find("Headphones", "Scarlett 2i2 USB"),
                find("Speakers", "Realtek(R) Audio"),
                find("Headset Earphone", "Arctis Nova 7"),
            ],
            device_order: vec![],
            priority_playback: Priority {
                enabled: true,
                devices: vec![
                    find("Headset Earphone", "Arctis Nova 7"),
                    find("Headphones", "Scarlett 2i2 USB"),
                    find("Speakers", "Realtek(R) Audio"),
                ],
            },
            priority_recording: Priority {
                enabled: false,
                devices: vec![find("Microphone", "Scarlett 2i2 USB"), find("Headset Microphone", "Arctis Nova 7")],
            },
            window: Default::default(),
        };
        Mock { devices, cfg, notice: None, accent: "#7c6cff".into(), push_at: None, results: Vec::new() }
    }

    pub fn snap(&self) -> Snap {
        let hotkeys = self
            .cfg
            .hotkeys
            .iter()
            .map(|h| {
                let connected = match &h.action {
                    Action::Switch { device, .. } => {
                        self.devices.iter().any(|d| d.id == device.id && d.state == DevState::Active)
                    }
                    _ => true,
                };
                HkInfo { id: h.id, error: None, connected }
            })
            .collect();
        Snap {
            devices: self.devices.clone(),
            cfg: self.cfg.clone(),
            hotkeys,
            notice: self.notice.clone(),
            accent: self.accent.clone(),
            version: "1.0.0".into(),
            config_path: "C:\\Users\\you\\AppData\\Roaming\\Switchboard\\config.json".into(),
        }
    }

    fn call(&mut self, now: f64, ticket: u64, c: Call) {
        let mut push = true;
        let mut r: Result<u32, String> = Ok(0);
        match c {
            Call::SetDefault { id, roles } => {
                let r2 = roles.unwrap_or(if self.cfg.settings.dual_switch { RoleSel::Both } else { RoleSel::Default });
                if let Some(flow) = self.devices.iter().find(|d| d.id == id).map(|d| d.flow) {
                    for x in self.devices.iter_mut().filter(|x| x.flow == flow) {
                        if r2 != RoleSel::Comms {
                            x.default = x.id == id;
                        }
                        if r2 != RoleSel::Default {
                            x.comms = x.id == id;
                        }
                    }
                }
            }
            Call::SetVolume { id, volume } => {
                if let Some(d) = self.devices.iter_mut().find(|d| d.id == id) {
                    d.volume = volume;
                }
                push = false;
            }
            Call::SetMute { id, muted } => {
                if let Some(d) = self.devices.iter_mut().find(|d| d.id == id) {
                    d.muted = muted;
                }
            }
            Call::SetEnabled { id, enabled } => {
                if let Some(d) = self.devices.iter_mut().find(|d| d.id == id) {
                    d.state = if enabled { DevState::Active } else { DevState::Disabled };
                }
            }
            Call::SaveSettings(s) => self.cfg.settings = s,
            Call::SaveHotkey(mut h) => {
                if h.id == 0 {
                    h.id = self.cfg.hotkeys.iter().map(|x| x.id).max().unwrap_or(0) + 1;
                    r = Ok(h.id);
                    self.cfg.hotkeys.push(h);
                } else {
                    r = Ok(h.id);
                    if let Some(x) = self.cfg.hotkeys.iter_mut().find(|x| x.id == h.id) {
                        *x = h;
                    }
                }
            }
            Call::DeleteHotkey(id) => self.cfg.hotkeys.retain(|h| h.id != id),
            Call::ReorderHotkeys(ids) => {
                self.cfg.hotkeys.sort_by_key(|h| ids.iter().position(|i| *i == h.id).unwrap_or(usize::MAX));
            }
            Call::SetDeviceOrder { flow, ids } => {
                let mine: Vec<Device> = ids
                    .iter()
                    .filter_map(|id| self.devices.iter().find(|d| &d.id == id && d.flow == flow).cloned())
                    .collect();
                let others: Vec<Device> = self
                    .devices
                    .iter()
                    .filter(|d| d.flow == flow && !mine.iter().any(|m| m.id == d.id))
                    .cloned()
                    .collect();
                let by = |f: Flow| -> Vec<Device> {
                    if f == flow {
                        mine.iter().chain(others.iter()).cloned().collect()
                    } else {
                        self.devices.iter().filter(|d| d.flow == f).cloned().collect()
                    }
                };
                let mut all = by(Flow::Playback);
                all.extend(by(Flow::Recording));
                self.devices = all;
            }
            Call::ToggleFavourite(id) => {
                if let Some(i) = self.cfg.favourites.iter().position(|f| f.id == id) {
                    self.cfg.favourites.remove(i);
                } else if let Some(d) = self.devices.iter().find(|d| d.id == id) {
                    self.cfg.favourites.push(reff(d));
                }
            }
            Call::SetPriority { flow, enabled, devices } => {
                *self.cfg.priority_mut(flow) = Priority { enabled, devices }
            }
            Call::SuspendHotkeys(_) | Call::TestHotkey(_) | Call::DismissNotice => push = false,
            Call::OpenSoundPanel(_) | Call::OpenDataFolder | Call::Quit => push = false,
        }
        // invoke() resolves after 8 ms; pushes are debounced by 35 ms
        self.results.push((now + 0.008, ticket, r));
        if push {
            self.push_at = Some(now + 0.008 + 0.035);
        }
    }
}

struct MockBackend {
    mock: Rc<RefCell<Mock>>,
    clock: Rc<Cell<f64>>,
}

impl Backend for MockBackend {
    fn call(&self, ticket: u64, c: Call) {
        self.mock.borrow_mut().call(self.clock.get(), ticket, c);
    }
}

// ------------------------------------------------------------------ scenes

struct Run {
    gfx: Gfx,
    drv: Option<Driver>,
    mock: Rc<RefCell<Mock>>,
    clock: Rc<Cell<f64>>,
    w: f32,
    h: f32,
    scale: f32,
    out: PathBuf,
    page: String,
    reduced: bool,
    osd: Option<(crate::ctl::Osd, f64)>,
    /// when the first state arrives after `start` (get_state resolves 8 ms later)
    boot_at: Option<f64>,
    was_compact: bool,
    /// `SB_BENCH=1`: draw every stepped frame too and total (layout, draw) time and frames
    bench: Option<(std::time::Duration, std::time::Duration, u32)>,
}

const STEP: f64 = 1.0 / 60.0;

impl Run {
    fn now(&self) -> f64 {
        self.clock.get()
    }

    /// What the window host does on a mode switch: a fixed-width window that fits its list
    /// (compact), or the usual full-size one.
    fn host_sync(&mut self) {
        use crate::gui::compact::*;
        let Some(d) = &mut self.drv else { return };
        let compact = d.app.compact();
        if compact {
            self.w = COMPACT_W;
            self.h = d.app.compact_height().clamp(COMPACT_MIN_H, COMPACT_MAX_H);
        } else if self.was_compact {
            self.w = 940.0;
            self.h = 640.0;
        }
        self.was_compact = compact;
        d.resize(self.w, self.h);
    }

    /// Advance virtual time, delivering mock events and laying out a frame every 1/60 s.
    fn advance(&mut self, dt: f64) {
        let end = self.now() + dt;
        loop {
            // the last step absorbs float drift instead of leaving a near-zero extra frame
            let mut t = if self.now() + STEP > end - 1e-6 { end } else { self.now() + STEP };
            // the first state arrives between frames: step to it
            if let Some(b) = self.boot_at.filter(|&b| b < t - 1e-9) {
                t = b;
            }
            if let Some(r) =
                self.drv.as_ref().and_then(|d| d.release_due()).filter(|&r| r > self.now() + 1e-9 && r < t - 1e-9)
            {
                t = r;
            }
            self.clock.set(t);
            if self.boot_at.is_some_and(|b| b <= t + 1e-9) {
                self.boot_at = None;
                let s = self.mock.borrow().snap();
                if let Some(d) = &mut self.drv {
                    d.state(t, s);
                }
            }
            self.deliver(t);
            self.host_sync();
            if let Some(d) = &mut self.drv {
                let t0 = std::time::Instant::now();
                let f = d.frame(t);
                if let Some(b) = &mut self.bench {
                    let t1 = std::time::Instant::now();
                    let (w, h) = ((self.w * self.scale).round() as u32, (self.h * self.scale).round() as u32);
                    let _ = self.gfx.bench_draw(w, h, 96.0 * self.scale, &f.root, d.ui.th.bg);
                    b.0 += t1 - t0;
                    b.1 += t1.elapsed();
                    b.2 += 1;
                }
            }
            if t >= end - 1e-9 {
                break;
            }
        }
    }

    fn deliver(&mut self, t: f64) {
        let Some(d) = &mut self.drv else { return };
        let (results, push) = {
            let mut m = self.mock.borrow_mut();
            let due: Vec<_> = m.results.iter().filter(|r| r.0 <= t + 1e-9).cloned().collect();
            m.results.retain(|r| r.0 > t + 1e-9);
            let push = if m.push_at.is_some_and(|p| p <= t + 1e-9) {
                m.push_at = None;
                Some(m.snap())
            } else {
                None
            };
            (due, push)
        };
        for (_, ticket, r) in results {
            d.result(t, ticket, r);
        }
        if let Some(s) = push {
            d.state(t, s);
        }
    }

    fn shot(&mut self, name: &str) -> Result<(), String> {
        self.host_sync();
        let t = self.now();
        let (w, h) = ((self.w * self.scale).round() as u32, (self.h * self.scale).round() as u32);
        let (root, clear) = if let Some((o, t0)) = &self.osd {
            let accent = crate::gui::color::hex(&self.mock.borrow().accent);
            (crate::osd::frame(o, (t - t0) as f32, accent, self.reduced).0, crate::gui::color::Color::default())
        } else {
            let d = self.drv.as_mut().ok_or("shot before start")?;
            let f = d.frame(t);
            (f.root, d.ui.th.bg)
        };
        let px = self.gfx.render_rgba(w, h, 96.0 * self.scale, &root, clear).map_err(|e| e.to_string())?;
        write_png(&self.out.join(format!("{name}.png")), w, h, &px)
    }

    fn drv(&mut self) -> Result<&mut Driver, String> {
        self.drv.as_mut().ok_or_else(|| "input before start".to_string())
    }

    fn exec(&mut self, line: &str) -> Result<(), String> {
        let a: Vec<&str> = line.split_whitespace().collect();
        let f = |i: usize| -> Result<f32, String> {
            a.get(i).ok_or(format!("missing arg in '{line}'"))?.parse::<f32>().map_err(|e| format!("{e} in '{line}'"))
        };
        let t = self.now();
        match a[0] {
            "size" => {
                self.w = f(1)?;
                self.h = f(2)?;
                if let Some(d) = &mut self.drv {
                    d.resize(self.w, self.h);
                }
            }
            "scale" => self.scale = f(1)?,
            "theme" => self.mock.borrow_mut().cfg.settings.theme = a[1].into(),
            "accent" => self.mock.borrow_mut().accent = a[1].into(),
            "reduced" => self.reduced = true,
            "notice" => self.mock.borrow_mut().notice = Some(a[1..].join(" ")),
            "set" => {
                let mut m = self.mock.borrow_mut();
                let v = a[2] == "true";
                crate::gui::pages2::setting_set_bool(&mut m.cfg.settings, a[1], v);
                if a[2] != "true" && a[2] != "false" {
                    crate::gui::pages2::setting_set_str(&mut m.cfg.settings, a[1], a[2]);
                }
            }
            "page" => self.page = a[1].into(),
            "start" => {
                let be = Box::new(MockBackend { mock: self.mock.clone(), clock: self.clock.clone() });
                let mut app = App::new(be, &self.page);
                app.sys_dark = true;
                let mut d = Driver::new(app, self.w, self.h, self.reduced);
                // get_state resolves after 8 ms, then the first render; like the reference's
                // clock, the scene's own time keeps running from here
                d.frame(t);
                self.drv = Some(d);
                self.boot_at = Some(t + 0.008);
            }
            "osd" => {
                // osd <warn 0|1> <icon> <title> | <subtitle>
                let rest = a[3..].join(" ");
                let (title, sub) =
                    rest.split_once('|').map(|(x, y)| (x.trim(), y.trim())).unwrap_or((rest.as_str(), ""));
                let o = crate::ctl::Osd {
                    icon: a[2].into(),
                    title: title.into(),
                    subtitle: sub.into(),
                    warn: a[1] == "1",
                    level: None,
                };
                self.osd = Some((o, t));
            }
            "osdvol" => {
                // osdvol <warn 0|1> <icon> <level 0..100> <title>
                let o = crate::ctl::Osd {
                    icon: a[2].into(),
                    title: a[4..].join(" "),
                    subtitle: String::new(),
                    warn: a[1] == "1",
                    level: Some(f(3)? / 100.0),
                };
                self.osd = Some((o, t));
            }
            "wait" => self.advance(f(1)? as f64),
            "move" => {
                let (x, y) = (f(1)?, f(2)?);
                self.drv()?.pointer_move(t, x, y);
            }
            "down" => {
                let (x, y) = (f(1)?, f(2)?);
                self.drv()?.pointer_move(t, x, y);
                self.drv()?.pointer_down(t, x, y, 0);
            }
            "up" => {
                let (x, y) = (f(1)?, f(2)?);
                self.drv()?.pointer_move(t, x, y);
                self.drv()?.pointer_up(t, x, y, 0);
            }
            "click" => {
                let (x, y) = (f(1)?, f(2)?);
                let d = self.drv()?;
                d.pointer_move(t, x, y);
                d.pointer_down(t, x, y, 0);
                d.pointer_up(t, x, y, 0);
            }
            "rclick" => {
                let (x, y) = (f(1)?, f(2)?);
                let d = self.drv()?;
                d.pointer_move(t, x, y);
                d.pointer_down(t, x, y, 2);
                d.pointer_up(t, x, y, 2);
            }
            "wheel" => {
                let (x, y, n) = (f(1)?, f(2)?, f(3)?);
                // the pointer moves there first, as compare.py's does
                let d = self.drv()?;
                d.pointer_move(t, x, y);
                d.wheel(t, x, y, n);
            }
            "key" => {
                let (vk, mods) = parse_key(a[1])?;
                let d = self.drv()?;
                d.key(t, vk, true, mods);
                d.key(t, vk, false, mods);
            }
            // keydown|keyup <key> [<modifiers held after the event>|none]: one half of a press;
            // a lone modifier name is that modifier's own key
            "keydown" | "keyup" => {
                let (mut vk, mut mods) = parse_key(a[1])?;
                if vk == 0 {
                    vk = match mods {
                        1 => 0x12,
                        2 => 0x11,
                        4 => 0x10,
                        8 => 0x5B,
                        _ => return Err(format!("{} needs one key", a[0])),
                    };
                }
                if let Some(m) = a.get(2) {
                    mods = if *m == "none" { 0 } else { parse_key(m)?.1 };
                }
                self.drv()?.key(t, vk, a[0] == "keydown", mods);
            }
            "shot" => self.shot(a[1])?,
            "rect2" => {
                let key = if a[2].starts_with('#') { guid(a[2][1..].parse().unwrap_or(1)) } else { a[2].to_string() };
                let id = crate::gui::ui::hid((a[1], key.as_str()));
                let r = self.drv()?.ui.rect(id);
                eprintln!("rect {} {} = {:?}", a[1], a[2], r);
            }
            "rect" => {
                let id = crate::gui::ui::hid(a[1]);
                let r = self.drv()?.ui.rect(id);
                eprintln!("rect {} = {:?}", a[1], r);
            }
            other => return Err(format!("unknown command '{other}'")),
        }
        Ok(())
    }
}

fn parse_key(s: &str) -> Result<(u32, u32), String> {
    let mut mods = 0;
    let mut vk = 0;
    for p in s.split('+') {
        match p.to_ascii_lowercase().as_str() {
            "alt" => mods |= 1,
            "ctrl" => mods |= 2,
            "shift" => mods |= 4,
            "win" => mods |= 8,
            "escape" | "esc" => vk = 0x1B,
            "tab" => vk = 0x09,
            "enter" => vk = 0x0D,
            "space" => vk = 0x20,
            "up" => vk = 0x26,
            "down" => vk = 0x28,
            "left" => vk = 0x25,
            "right" => vk = 0x27,
            k if k.len() == 1 => vk = k.to_ascii_uppercase().as_bytes()[0] as u32,
            k if k.starts_with('f') => vk = 0x6F + k[1..].parse::<u32>().map_err(|e| e.to_string())?,
            k => return Err(format!("unknown key {k}")),
        }
    }
    Ok((vk, mods))
}

fn write_png(path: &Path, w: u32, h: u32, rgba: &[u8]) -> Result<(), String> {
    use resvg::tiny_skia::{IntSize, Pixmap};
    // tiny-skia stores premultiplied pixels
    let mut pre = Vec::with_capacity(rgba.len());
    for p in rgba.chunks(4) {
        let a = p[3] as u32;
        let m = |c: u8| ((c as u32 * a + 127) / 255) as u8;
        pre.extend_from_slice(&[m(p[0]), m(p[1]), m(p[2]), p[3]]);
    }
    let pm = Pixmap::from_vec(pre, IntSize::from_wh(w, h).ok_or("size")?).ok_or("pixmap")?;
    pm.save_png(path).map_err(|e| e.to_string())
}

pub fn main(scene: &str, out: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(scene).map_err(|e| format!("{scene}: {e}"))?;
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let mut r = Run {
        gfx: Gfx::new().map_err(|e| e.to_string())?,
        drv: None,
        mock: Rc::new(RefCell::new(Mock::new())),
        clock: Rc::new(Cell::new(0.0)),
        w: 940.0,
        h: 640.0,
        scale: 1.0,
        out,
        page: String::new(),
        reduced: false,
        osd: None,
        boot_at: None,
        was_compact: false,
        bench: std::env::var_os("SB_BENCH").map(|_| Default::default()),
    };
    for (i, line) in text.lines().enumerate() {
        let line = line.split("//").next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        r.exec(line).map_err(|e| format!("line {}: {e}", i + 1))?;
        // like the real host: a frame is laid out right after input is handled
        let cmd = line.split_whitespace().next().unwrap_or("");
        if matches!(cmd, "move" | "down" | "up" | "click" | "rclick" | "wheel" | "key") {
            let t = r.now();
            if let Some(d) = &mut r.drv {
                let _ = d.frame(t);
            }
        }
    }
    if let Some((layout, draw, n)) = r.bench {
        let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0 / n.max(1) as f64;
        eprintln!("bench frames={n} layout={:.3} ms/frame draw={:.3} ms/frame", ms(layout), ms(draw));
    }
    Ok(())
}
