#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod config;
mod ctl;
mod hotkeys;
mod icons;
mod log;
mod resolve;
mod sys;
mod tray;
mod ui;

use audio::Flow;
use config::{DeviceRef, Hotkey, RoleSel, Settings};
use ctl::Ctl;
use serde_json::Value;
use std::sync::Arc;
use tauri::{Manager, State};

type Ctx<'a> = State<'a, Arc<Ctl>>;
type R<T> = Result<T, String>;

// All commands are async so they run off the main thread: audio calls may block
// briefly and window operations from a sync command can deadlock on Windows.

#[tauri::command]
async fn get_state(ctl: Ctx<'_>) -> R<Value> {
    Ok(ctl.ui_state())
}

#[tauri::command]
async fn ui_ready(app: tauri::AppHandle) -> R<()> {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.set_focus();
    }
    Ok(())
}

#[tauri::command]
async fn set_metering(ctl: Ctx<'_>, on: bool) -> R<()> {
    ctl.audio.metering(on);
    Ok(())
}

#[tauri::command]
async fn set_default(ctl: Ctx<'_>, id: String, roles: Option<RoleSel>) -> R<()> {
    let r = match roles {
        Some(RoleSel::Both) => audio::Roles { default: true, comms: true },
        Some(RoleSel::Default) => audio::Roles { default: true, comms: false },
        Some(RoleSel::Comms) => audio::Roles { default: false, comms: true },
        None => audio::Roles { default: true, comms: ctl.st.lock().cfg.settings.dual_switch },
    };
    let res = ctl.audio.set_default(&id, r);
    if res.is_err() {
        ctl.audio.rescan();
    }
    res
}

#[tauri::command]
async fn set_volume(ctl: Ctx<'_>, id: String, volume: f32) -> R<()> {
    ctl.audio.set_volume(&id, volume)
}

#[tauri::command]
async fn set_mute(ctl: Ctx<'_>, id: String, muted: bool) -> R<()> {
    ctl.audio.set_mute(&id, muted)
}

#[tauri::command]
async fn set_enabled(ctl: Ctx<'_>, id: String, enabled: bool) -> R<()> {
    ctl.audio.set_enabled(&id, enabled)
}

#[tauri::command]
async fn save_settings(ctl: Ctx<'_>, settings: Settings) -> R<()> {
    ctl.save_settings(settings);
    Ok(())
}

#[tauri::command]
async fn save_hotkey(ctl: Ctx<'_>, hotkey: Hotkey) -> R<u32> {
    if hotkey.vk == 0 {
        return Err("Press a key for the shortcut".into());
    }
    Ok(ctl.save_hotkey(hotkey))
}

#[tauri::command]
async fn delete_hotkey(ctl: Ctx<'_>, id: u32) -> R<()> {
    ctl.delete_hotkey(id);
    Ok(())
}

#[tauri::command]
async fn suspend_hotkeys(ctl: Ctx<'_>, on: bool) -> R<()> {
    ctl.suspend_hotkeys(on);
    Ok(())
}

#[tauri::command]
async fn test_hotkey(ctl: Ctx<'_>, hotkey: Hotkey) -> R<()> {
    let ctl = ctl.inner().clone();
    std::thread::spawn(move || ctl.run_action(hotkey.action));
    Ok(())
}

#[tauri::command]
async fn reorder_hotkeys(ctl: Ctx<'_>, ids: Vec<u32>) -> R<()> {
    ctl.reorder_hotkeys(ids);
    Ok(())
}

#[tauri::command]
async fn set_device_order(ctl: Ctx<'_>, flow: Flow, ids: Vec<String>) -> R<()> {
    ctl.set_device_order(flow, ids);
    Ok(())
}

#[tauri::command]
async fn toggle_favourite(ctl: Ctx<'_>, id: String) -> R<()> {
    ctl.toggle_favourite(&id);
    Ok(())
}

#[tauri::command]
async fn set_priority(ctl: Ctx<'_>, flow: Flow, enabled: bool, devices: Vec<DeviceRef>) -> R<()> {
    let ctl = ctl.inner().clone();
    std::thread::spawn(move || ctl.set_priority(flow, enabled, devices));
    Ok(())
}

#[tauri::command]
async fn dismiss_notice(ctl: Ctx<'_>) -> R<()> {
    ctl.dismiss_notice();
    Ok(())
}

#[tauri::command]
async fn open_sound_panel(recording: bool) -> R<()> {
    sys::open_sound_panel(recording);
    Ok(())
}

#[tauri::command]
async fn open_data_folder() -> R<()> {
    sys::open_folder(&log::data_dir());
    Ok(())
}

#[tauri::command]
async fn osd_payload(ctl: Ctx<'_>) -> R<Option<ctl::Osd>> {
    Ok(ctl.st.lock().osd.clone())
}

#[tauri::command]
async fn window_minimize(app: tauri::AppHandle) -> R<()> {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.minimize();
    }
    Ok(())
}

#[tauri::command]
async fn window_close(app: tauri::AppHandle) -> R<()> {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.close();
    }
    Ok(())
}

#[tauri::command]
async fn quit(app: tauri::AppHandle) -> R<()> {
    app.exit(0);
    Ok(())
}

fn main() {
    log::install_panic_hook();
    let autostart = std::env::args().any(|a| a == "--autostart");
    logf!("start v{} autostart={autostart}", env!("CARGO_PKG_VERSION"));

    tauri::Builder::default()
        // Second launch (e.g. from the Start menu while already in the tray) opens the window.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| ui::show_main(app)))
        .invoke_handler(tauri::generate_handler![
            get_state,
            ui_ready,
            set_metering,
            set_default,
            set_volume,
            set_mute,
            set_enabled,
            save_settings,
            save_hotkey,
            delete_hotkey,
            suspend_hotkeys,
            test_hotkey,
            toggle_favourite,
            reorder_hotkeys,
            set_device_order,
            set_priority,
            dismiss_notice,
            open_sound_panel,
            open_data_folder,
            osd_payload,
            window_minimize,
            window_close,
            quit,
        ])
        .on_window_event(ui::on_window_event)
        .setup(move |app| {
            ctl::start(app.handle(), autostart)?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to start Switchboard")
        .run(|_app, ev| {
            // Closing the last window keeps us in the tray; only an explicit exit(code) quits.
            if let tauri::RunEvent::ExitRequested { code: None, api, .. } = ev {
                api.prevent_exit();
            }
        });
}
