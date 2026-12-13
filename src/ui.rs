//! Windows: the main window is destroyed (not hidden) when closed to the tray, so
//! the idle app holds no WebView renderer. The OSD window is created on demand,
//! shown without taking focus, and destroyed after a minute of not being used.

use crate::ctl::{Ctl, Osd};
use crate::sys;
use std::sync::Arc;
use std::time::Duration;
use tauri::window::{Effect, EffectsBuilder};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, Theme, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Window,
    WindowEvent,
};

pub fn theme_of(setting: &str) -> Option<Theme> {
    match setting {
        "dark" => Some(Theme::Dark),
        "light" => Some(Theme::Light),
        _ => None,
    }
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    let app = app.clone();
    // Never build a window on the main thread from inside an event callback; use a worker.
    std::thread::spawn(move || {
        let ctl = app.state::<Arc<Ctl>>().inner().clone();
        let theme = theme_of(&ctl.st.lock().cfg.settings.theme);
        // SWITCHBOARD_PAGE=hotkeys etc. opens a specific page (handy for docs/screenshots).
        let url = match std::env::var("SWITCHBOARD_PAGE") {
            Ok(p) if p.chars().all(|c| c.is_ascii_lowercase() || c == '-') => format!("index.html#{p}"),
            _ => "index.html".into(),
        };
        let mut b = WebviewWindowBuilder::new(&app, "main", WebviewUrl::App(url.into()))
            .title("Switchboard")
            .inner_size(940.0, 640.0)
            .min_inner_size(700.0, 480.0)
            .decorations(false)
            .shadow(true)
            .visible(false)
            .center()
            .theme(theme)
            .background_color(tauri::window::Color(19, 19, 24, 255));
        if ctl.mica {
            b = b.transparent(true).effects(EffectsBuilder::new().effect(Effect::Mica).build());
        }
        match b.build() {
            Ok(w) => {
                // Shown by the page once it has painted (ui_ready); fallback in case it never does.
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(2500));
                    if !w.is_visible().unwrap_or(true) {
                        let _ = w.show();
                        let _ = w.set_focus();
                    }
                });
            }
            Err(e) => crate::logf!("main window: {e}"),
        }
    });
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != "main" {
        return;
    }
    let app = window.app_handle();
    let Some(ctl) = app.try_state::<Arc<Ctl>>().map(|s| s.inner().clone()) else { return };
    match event {
        WindowEvent::CloseRequested { .. } => {
            if !ctl.st.lock().cfg.settings.close_to_tray {
                app.exit(0);
            }
            // else: let it close; RunEvent::ExitRequested keeps the app alive in the tray
        }
        WindowEvent::Destroyed => {
            std::thread::spawn(move || ctl.on_main_closed());
        }
        _ => {}
    }
}

fn osd_window(app: &AppHandle) -> Option<WebviewWindow> {
    if let Some(w) = app.get_webview_window("osd") {
        return Some(w);
    }
    let w = WebviewWindowBuilder::new(app, "osd", WebviewUrl::App("osd.html".into()))
        .title("Switchboard OSD")
        .inner_size(420.0, 120.0)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .visible(false)
        .build()
        .map_err(|e| crate::logf!("osd window: {e}"))
        .ok()?;
    let _ = w.set_ignore_cursor_events(true);
    Some(w)
}

/// Must not run on the main thread (window creation would deadlock).
pub fn show_osd(ctl: &Arc<Ctl>, osd: Osd) {
    let (enabled, top) = {
        let st = ctl.st.lock();
        (st.cfg.settings.osd, st.cfg.settings.osd_position == "top")
    };
    if !enabled || sys::fullscreen_app_running() {
        return;
    }
    let gen = {
        let mut st = ctl.st.lock();
        st.osd = Some(osd.clone());
        st.osd_gen += 1;
        st.osd_gen
    };
    let app = ctl.app.clone();
    let Some(w) = osd_window(&app) else { return };

    // Centre on the monitor the mouse is on.
    let mon = app
        .cursor_position()
        .ok()
        .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten());
    if let (Some(m), Ok(size)) = (mon, w.outer_size()) {
        let wa = m.work_area();
        let x = wa.position.x + (wa.size.width as i32 - size.width as i32) / 2;
        let margin = (40.0 * m.scale_factor()) as i32;
        let y = if top {
            wa.position.y + margin
        } else {
            wa.position.y + wa.size.height as i32 - size.height as i32 - margin
        };
        let _ = w.set_position(PhysicalPosition::new(x, y));
    }
    if let Ok(h) = w.hwnd() {
        sys::show_passive(h.0 as isize);
    }
    let _ = w.emit_to("osd", "osd", &osd);

    let ctl = ctl.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1900));
        if ctl.st.lock().osd_gen != gen {
            return;
        }
        if let Some(w) = ctl.app.get_webview_window("osd") {
            let _ = w.hide();
        }
        std::thread::sleep(Duration::from_secs(60));
        if ctl.st.lock().osd_gen == gen {
            if let Some(w) = ctl.app.get_webview_window("osd") {
                let _ = w.destroy();
            }
        }
    });
}
