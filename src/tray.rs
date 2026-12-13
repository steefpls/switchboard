//! Notification-area icon: glyph of the current output (crossed out when muted),
//! tooltip with current output/input, and a menu for one-click switching.
//! Lives on the UI thread; Explorer restarts are handled by tray-icon (TaskbarCreated).

use crate::audio::{Device, Flow};
use crate::config::Config;
use crate::ctl::Ctl;
use crate::host::{Host, HostCmd};
use crate::{icons, resolve, sys};
use std::sync::Arc;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub struct Tray {
    icon: TrayIcon,
    key: String,
    menu_key: String,
}

fn glyph(form: &str, light: bool, size: u32) -> Option<Icon> {
    let rgba = icons::render(form, if light { "#1a1a1a" } else { "#ffffff" }, size)?;
    Icon::from_rgba(rgba, size, size).ok()
}

pub fn create(ctl: Arc<Ctl>, host: Host) -> Option<Tray> {
    let size = icons::tray_size();
    let light = sys::light_taskbar();
    let icon = TrayIconBuilder::new()
        .with_icon(glyph("speakers", light, size)?)
        .with_tooltip("Switchboard")
        .with_menu_on_left_click(false)
        .build()
        .map_err(|e| crate::logf!("tray: {e}"))
        .ok()?;

    let (c, h) = (ctl.clone(), host.clone());
    MenuEvent::set_event_handler(Some(Arc::new(move |ev: MenuEvent| {
        let id = ev.id().as_ref().to_string();
        match id.as_str() {
            "open" => h.send(HostCmd::ShowMain),
            "sound" => sys::open_sound_panel(false),
            "quit" => h.send(HostCmd::Exit),
            _ => {
                if let Some(dev) = id.strip_prefix("dev:") {
                    let (dev, c) = (dev.to_string(), c.clone());
                    std::thread::spawn(move || c.switch_by_id(&dev, None, false));
                }
            }
        }
    })));
    crate::wheel::start(ctl.clone());
    TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
        // the wheel hook lives only while the pointer is over the icon (any event that
        // carries the rect means it is; a right-click hands the pointer to the menu)
        match &ev {
            TrayIconEvent::Click { button: MouseButton::Right, .. } | TrayIconEvent::Leave { .. } => {
                crate::wheel::leave()
            }
            TrayIconEvent::Enter { rect, .. }
            | TrayIconEvent::Move { rect, .. }
            | TrayIconEvent::Click { rect, .. }
            | TrayIconEvent::DoubleClick { rect, .. } => crate::wheel::hover(rect),
            _ => {}
        }
        let TrayIconEvent::Click { button, button_state: MouseButtonState::Up, .. } = ev else { return };
        let (tray_click, middle) = {
            let st = ctl.st.lock();
            (st.cfg.settings.tray_click.clone(), st.cfg.settings.tray_middle_click)
        };
        match button {
            MouseButton::Left if tray_click == "cycle" => cycle_outputs(&ctl),
            MouseButton::Left => host.send(HostCmd::ShowMain),
            // the same action (and popup) as the "cycle outputs" hotkey
            MouseButton::Middle if middle => cycle_outputs(&ctl),
            _ => {}
        }
    }));
    Some(Tray { icon, key: String::new(), menu_key: String::new() })
}

fn cycle_outputs(ctl: &Arc<Ctl>) {
    let c = ctl.clone();
    std::thread::spawn(move || c.cycle(Flow::Playback, None, true));
}

/// Which devices the menu offers: favourites if any are connected, else all connected.
pub fn menu_devices<'a>(cfg: &Config, devs: &'a [Device], flow: Flow) -> Vec<&'a Device> {
    // Favourites, in the user's card order.
    let fav: std::collections::HashSet<&str> = cfg
        .favourites
        .iter()
        .filter(|f| f.flow == flow)
        .filter_map(|f| resolve::resolve(f, devs))
        .map(|d| d.id.as_str())
        .collect();
    if !fav.is_empty() {
        return devs.iter().filter(|d| fav.contains(d.id.as_str())).collect();
    }
    devs.iter().filter(|d| d.flow == flow && d.active()).collect()
}

fn trunc(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        s.chars().take(n - 1).collect::<String>() + "…"
    }
}

impl Tray {
    pub fn update(&mut self, cfg: &Config, devs: &[Device]) {
        crate::wheel::set_enabled(cfg.settings.tray_scroll_volume);
        let out = devs.iter().find(|d| d.flow == Flow::Playback && d.default && d.active());
        let inp = devs.iter().find(|d| d.flow == Flow::Recording && d.default && d.active());

        let light = sys::light_taskbar();
        let form = match out {
            Some(d) if d.muted => "muted",
            Some(d) => d.form,
            None => "none",
        };
        let size = icons::tray_size();
        let key = format!("{form}|{light}|{size}");
        if self.key != key {
            if let Some(img) = glyph(form, light, size) {
                let _ = self.icon.set_icon(Some(img));
                self.key = key;
            }
        }
        let tip = format!(
            "Switchboard\nOutput: {}\nInput: {}",
            out.map(|d| trunc(&d.name, 44)).unwrap_or_else(|| "none".into()),
            inp.map(|d| trunc(&d.name, 44)).unwrap_or_else(|| "none".into())
        );
        let _ = self.icon.set_tooltip(Some(trunc(&tip, 127)));

        // Rebuild the menu only when what it shows changed.
        let mut mk = String::new();
        for flow in [Flow::Playback, Flow::Recording] {
            for d in menu_devices(cfg, devs, flow) {
                mk.push_str(&format!("{}|{}|{};", d.id, d.name, d.default));
            }
            mk.push('#');
        }
        if mk != self.menu_key {
            if let Some(menu) = build_menu(cfg, devs) {
                self.icon.set_menu(Some(Box::new(menu)));
                self.menu_key = mk;
            }
        }
    }
}

fn build_menu(cfg: &Config, devs: &[Device]) -> Option<Menu> {
    let menu = Menu::new();
    for (flow, title) in [(Flow::Playback, "Output"), (Flow::Recording, "Input")] {
        menu.append(&MenuItem::with_id(format!("hdr:{title}"), title, false, None)).ok()?;
        let list = menu_devices(cfg, devs, flow);
        if list.is_empty() {
            menu.append(&MenuItem::with_id(format!("none:{title}"), "   No devices connected", false, None)).ok()?;
        }
        for d in list {
            let label = trunc(&d.name, 60).replace('&', "&&");
            menu.append(&CheckMenuItem::with_id(format!("dev:{}", d.id), label, true, d.default, None)).ok()?;
        }
        menu.append(&PredefinedMenuItem::separator()).ok()?;
    }
    menu.append(&MenuItem::with_id("open", "Open Switchboard", true, None)).ok()?;
    menu.append(&MenuItem::with_id("sound", "Windows sound settings", true, None)).ok()?;
    menu.append(&PredefinedMenuItem::separator()).ok()?;
    menu.append(&MenuItem::with_id("quit", "Quit", true, None)).ok()?;
    Some(menu)
}
