#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod config;
mod ctl;
mod gui;
mod host;
mod hotkeys;
mod icons;
mod ipc;
mod log;
mod osd;
mod record;
mod resolve;
mod sys;
mod tray;
mod uiproc;
mod wheel;
mod win;

use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, FindWindowW, PostMessageW, ASFW_ANY};

fn main() {
    log::install_panic_hook();
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--dev-record") {
        let (scene, out) =
            (args.get(i + 1).cloned().unwrap_or_default(), args.get(i + 2).cloned().unwrap_or("frames".into()));
        if let Err(e) = record::main(&scene, &out) {
            eprintln!("record: {e}");
            std::process::exit(1);
        }
        return;
    }
    if args.iter().any(|a| a == "--ui") {
        // the window's own process, started by the core with piped stdin/stdout
        log::trace("ui process start");
        uiproc::main();
        return;
    }
    let autostart = std::env::args().any(|a| a == "--autostart");

    // One instance: a second launch (e.g. from the Start menu while we sit in the
    // tray) asks the running one to open its window, then leaves.
    unsafe {
        let _mutex = CreateMutexW(None, false, w!("Local\\Switchboard.SingleInstance"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(h) = FindWindowW(w!("Switchboard.Proxy"), None) {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let _ = PostMessageW(Some(h), host::WM_SHOW, WPARAM(0), LPARAM(0));
            }
            return;
        }
        std::mem::forget(_mutex);
    }
    logf!("start v{} autostart={autostart}", env!("CARGO_PKG_VERSION"));

    let proxy: HWND = match win::proxy() {
        Ok(h) => h,
        Err(e) => {
            logf!("proxy window: {e}");
            return;
        }
    };
    let (host, rx) = host::Host::new_core(proxy.0 as isize);
    let (ctl, show) = match ctl::start(host.clone(), autostart) {
        Ok(x) => x,
        Err(e) => {
            logf!("start: {e}");
            return;
        }
    };
    // `--osd-preview`: pop the switch OSD once at start (checks the OSD window without
    // changing any device)
    if std::env::args().any(|a| a == "--osd-preview") {
        host.send(host::HostCmd::Osd(ctl::Osd {
            icon: "headphones".into(),
            title: "Switchboard".into(),
            subtitle: "OSD preview".into(),
            warn: false,
            level: None,
        }));
    }
    win::run(ctl, host, rx, show);
    logf!("exit");
}
