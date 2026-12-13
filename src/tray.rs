//! Notification-area icon: glyph of the current output (crossed out when muted),
//! tooltip with current output/input, and a menu for one-click switching.
//! Explorer restarts are handled by the tray-icon crate (TaskbarCreated).

use crate::audio::{Device, Flow};
use crate::config::Config;
use crate::ctl::Ctl;
use crate::{icons, resolve, sys, ui};
use std::sync::Arc;
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

const TRAY_ID: &str = "main";

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let icon = icons::render("speakers", if sys::light_taskbar() { "#1a1a1a" } else { "#ffffff" }, icons::tray_size())
        .or_else(|| app.default_window_icon().cloned())
        .expect("tray icon");
    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip("Switchboard")
        .show_menu_on_left_click(false)
        .on_menu_event(|app, ev| {
            let id = ev.id().as_ref().to_string();
            let ctl = app.state::<Arc<Ctl>>().inner().clone();
            match id.as_str() {
                "open" => ui::show_main(app),
                "sound" => sys::open_sound_panel(false),
                "quit" => app.exit(0),
                _ => {
                    if let Some(dev) = id.strip_prefix("dev:") {
                        let dev = dev.to_string();
                        std::thread::spawn(move || ctl.switch_by_id(&dev, None, false));
                    }
                }
            }
        })
        .on_tray_icon_event(|tray, ev| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                let app = tray.app_handle().clone();
                let ctl = app.state::<Arc<Ctl>>().inner().clone();
                if ctl.st.lock().cfg.settings.tray_click == "cycle" {
                    std::thread::spawn(move || ctl.cycle(Flow::Playback, None, true));
                } else {
                    ui::show_main(&app);
                }
            }
        })
        .build(app)?;
    Ok(())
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

pub fn update(app: &AppHandle, cfg: &Config, devs: &[Device], cache_key: &mut String) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else { return };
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
    if *cache_key != key {
        if let Some(img) = icons::render(form, if light { "#1a1a1a" } else { "#ffffff" }, size) {
            let _ = tray.set_icon(Some(img));
            *cache_key = key;
        }
    }
    let tip = format!(
        "Switchboard\nOutput: {}\nInput: {}",
        out.map(|d| trunc(&d.name, 44)).unwrap_or_else(|| "none".into()),
        inp.map(|d| trunc(&d.name, 44)).unwrap_or_else(|| "none".into())
    );
    let _ = tray.set_tooltip(Some(trunc(&tip, 127)));

    if let Ok(menu) = build_menu(app, cfg, devs) {
        let _ = tray.set_menu(Some(menu));
    }
}

fn build_menu(app: &AppHandle, cfg: &Config, devs: &[Device]) -> tauri::Result<Menu<Wry>> {
    let mut items: Vec<Box<dyn IsMenuItem<Wry>>> = Vec::new();
    for (flow, title) in [(Flow::Playback, "Output"), (Flow::Recording, "Input")] {
        items.push(Box::new(MenuItem::with_id(app, format!("hdr:{title}"), title, false, None::<&str>)?));
        let list = menu_devices(cfg, devs, flow);
        if list.is_empty() {
            items.push(Box::new(MenuItem::with_id(
                app,
                format!("none:{title}"),
                "   No devices connected",
                false,
                None::<&str>,
            )?));
        }
        for d in list {
            let label = trunc(&d.name, 60).replace('&', "&&");
            items.push(Box::new(CheckMenuItem::with_id(
                app,
                format!("dev:{}", d.id),
                label,
                true,
                d.default,
                None::<&str>,
            )?));
        }
        items.push(Box::new(PredefinedMenuItem::separator(app)?));
    }
    items.push(Box::new(MenuItem::with_id(app, "open", "Open Switchboard", true, None::<&str>)?));
    items.push(Box::new(MenuItem::with_id(app, "sound", "Windows sound settings", true, None::<&str>)?));
    items.push(Box::new(PredefinedMenuItem::separator(app)?));
    items.push(Box::new(MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?));
    let refs: Vec<&dyn IsMenuItem<Wry>> = items.iter().map(|b| b.as_ref()).collect();
    Menu::with_items(app, &refs)
}
