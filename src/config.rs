//! Persistent settings in %APPDATA%\Switchboard\config.json.
//! Writes are atomic (temp file + rename) and the previous file is kept as .bak.
//! A file that fails to parse is moved aside, never silently overwritten.

use crate::audio::{Device, Flow};
use crate::logf;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// A remembered device. The id is only a hint: Windows hands out new ids when a
/// device is reinstalled or moved to another port, so name + hardware name are
/// kept too and used to find it again (see resolve.rs).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DeviceRef {
    pub id: String,
    pub flow: Flow,
    pub name: String,
    #[serde(default)]
    pub desc: String,
    #[serde(default)]
    pub iface: String,
}

impl DeviceRef {
    pub fn of(d: &Device) -> Self {
        DeviceRef { id: d.id.clone(), flow: d.flow, name: d.name.clone(), desc: d.desc.clone(), iface: d.iface.clone() }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RoleSel {
    Both,
    Default,
    Comms,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    Switch { device: DeviceRef, roles: RoleSel },
    Cycle { flow: Flow, roles: RoleSel },
    ToggleMute { flow: Flow },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Hotkey {
    #[serde(default)]
    pub id: u32,
    pub mods: u32,
    pub vk: u32,
    pub action: Action,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub start_with_windows: bool,
    pub show_on_login: bool,
    pub close_to_tray: bool,
    pub dual_switch: bool,
    pub osd: bool,
    pub osd_position: String,
    pub tray_click: String,
    /// Middle-click on our tray icon cycles outputs.
    pub tray_middle_click: bool,
    /// Mouse wheel over our tray icon changes the default output's volume.
    pub tray_scroll_volume: bool,
    pub show_disabled: bool,
    pub show_unplugged: bool,
    pub theme: String,
    /// "full" (sidebar and pages) or "compact" (a narrow quick-switch list)
    pub window_mode: String,
}

impl Settings {
    pub fn compact(&self) -> bool {
        self.window_mode == "compact"
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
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
            theme: "system".into(),
            window_mode: "full".into(),
        }
    }
}

/// Where a window mode was last placed: position in pixels, size in DIPs.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Geom {
    pub x: i32,
    pub y: i32,
    pub w: f32,
    pub h: f32,
}

/// The main window's remembered placement, one per mode.
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct WindowGeom {
    pub full: Option<Geom>,
    pub compact: Option<Geom>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct Priority {
    pub enabled: bool,
    pub devices: Vec<DeviceRef>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub settings: Settings,
    pub hotkeys: Vec<Hotkey>,
    pub favourites: Vec<DeviceRef>,
    /// User's drag-and-drop order for device cards (also used by the tray menu and cycling).
    pub device_order: Vec<DeviceRef>,
    pub priority_playback: Priority,
    pub priority_recording: Priority,
    pub window: WindowGeom,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            version: 1,
            settings: Settings::default(),
            hotkeys: Vec::new(),
            favourites: Vec::new(),
            device_order: Vec::new(),
            priority_playback: Priority::default(),
            priority_recording: Priority::default(),
            window: WindowGeom::default(),
        }
    }
}

impl Config {
    pub fn priority(&self, f: Flow) -> &Priority {
        match f {
            Flow::Playback => &self.priority_playback,
            Flow::Recording => &self.priority_recording,
        }
    }
    pub fn priority_mut(&mut self, f: Flow) -> &mut Priority {
        match f {
            Flow::Playback => &mut self.priority_playback,
            Flow::Recording => &mut self.priority_recording,
        }
    }
    /// Make hotkey ids unique and non-zero (hand-edited files, old versions).
    pub fn normalize(&mut self) {
        let mut seen = std::collections::HashSet::new();
        let mut next = self.hotkeys.iter().map(|h| h.id).max().unwrap_or(0) + 1;
        for h in &mut self.hotkeys {
            if h.id == 0 || h.id > 0xBFFF || !seen.insert(h.id) {
                h.id = next;
                next += 1;
                seen.insert(h.id);
            }
        }
    }
}

pub fn path() -> PathBuf {
    crate::log::data_dir().join("config.json")
}

pub enum Loaded {
    Ok(Box<Config>),
    Missing,
    Corrupt(PathBuf),
}

pub fn load() -> Loaded {
    let p = path();
    let text = match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Loaded::Missing,
        Err(e) => {
            logf!("config: read failed: {e}");
            return Loaded::Missing;
        }
    };
    match serde_json::from_str::<Config>(&text) {
        Ok(mut c) => {
            c.normalize();
            Loaded::Ok(Box::new(c))
        }
        Err(e) => {
            let aside = p.with_extension(format!("broken-{}.json", std::process::id()));
            logf!("config: parse failed ({e}); moved to {}", aside.display());
            let _ = std::fs::rename(&p, &aside);
            Loaded::Corrupt(aside)
        }
    }
}

pub fn save(c: &Config) {
    let p = path();
    let tmp = p.with_extension("json.tmp");
    let json = match serde_json::to_string_pretty(c) {
        Ok(j) => j,
        Err(e) => return logf!("config: serialize failed: {e}"),
    };
    if let Err(e) = std::fs::write(&tmp, json) {
        return logf!("config: write failed: {e}");
    }
    if p.exists() {
        let _ = std::fs::copy(&p, p.with_extension("json.bak"));
    }
    if let Err(e) = std::fs::rename(&tmp, &p) {
        logf!("config: replace failed: {e}");
    }
}

/// First run: bring over Audio Switcher's hotkeys and favourites.
/// Its hotkey string looks like "[33,0,<guid>][34,2,<guid>]" where the numbers are
/// a Windows virtual-key code and modifier flags (same bit values as RegisterHotKey).
pub fn import_audio_switcher(all: &[Device]) -> Option<(Config, usize)> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    let p = PathBuf::from(local).join("AudioSwitcher").join("AudioSwitcher.json");
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()?;
    let get = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let find = |guid: &str| {
        let g = guid.trim().trim_matches(['{', '}']).to_lowercase();
        if g.is_empty() {
            return None;
        }
        all.iter().find(|d| d.id.to_lowercase().contains(&g)).map(DeviceRef::of)
    };
    let mut cfg = Config::default();
    let dual = get("DualSwitchMode").eq_ignore_ascii_case("true");
    cfg.settings.dual_switch = dual;
    cfg.settings.start_with_windows = !get("AutoStartWithWindows").eq_ignore_ascii_case("false");
    let roles = if dual { RoleSel::Both } else { RoleSel::Default };

    for entry in get("HotKeys").split(']') {
        let parts: Vec<&str> = entry.trim_start_matches('[').split(',').collect();
        if parts.len() != 3 {
            continue;
        }
        let (Ok(vk), Ok(mods)) = (parts[0].trim().parse::<u32>(), parts[1].trim().parse::<u32>()) else { continue };
        if let Some(device) = find(parts[2]) {
            let id = cfg.hotkeys.len() as u32 + 1;
            cfg.hotkeys.push(Hotkey {
                id,
                mods: mods & 0xF,
                vk,
                action: Action::Switch { device, roles },
                enabled: true,
            });
        }
    }
    for g in get("FavouriteDevices").split(['[', ']', ',']) {
        if let Some(d) = find(g) {
            if !cfg.favourites.iter().any(|f| f.id == d.id) {
                cfg.favourites.push(d);
            }
        }
    }
    if cfg.hotkeys.is_empty() && cfg.favourites.is_empty() {
        return None;
    }
    let n = cfg.hotkeys.len();
    Some((cfg, n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_config_loads_as_full_window() {
        let c: Config = serde_json::from_str(r#"{"version":1,"settings":{"theme":"dark"}}"#).unwrap();
        assert_eq!(c.settings.window_mode, "full");
        assert!(!c.settings.compact());
        assert_eq!(c.window, WindowGeom::default());
    }

    #[test]
    fn window_geometry_round_trips() {
        let mut c = Config::default();
        c.settings.window_mode = "compact".into();
        c.window.compact = Some(Geom { x: 10, y: -20, w: 360.0, h: 480.0 });
        let back: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back, c);
    }
}
