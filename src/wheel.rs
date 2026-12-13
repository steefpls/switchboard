//! Mouse wheel over our own tray icon changes the default output's volume.
//!
//! Notification icons never get WM_MOUSEWHEEL through the Shell_NotifyIcon callback, so a
//! low-level mouse hook (WH_MOUSE_LL, in this process, no DLL) is installed only while the
//! pointer is over the icon: tray-icon's Enter/Move events install it and carry the icon's
//! rect (from Shell_NotifyIconGetRect, so overflow areas, monitors and DPI are the shell's
//! problem), and it is removed again as soon as the pointer is outside that rect. Three
//! things end it, so it can't outlive the hover: the hook checks every mouse event, a 50 ms
//! timer checks while the mouse is still, and tray-icon's own Leave event (which re-queries
//! the live rect) uninstalls it too.
//!
//! The hook and the timer run on the UI thread (the one that installed them) and must be
//! quick, so they only forward the wheel delta; a worker thread does the audio call.

use crate::ctl::{Ctl, Osd};
use crate::logf;
use crossbeam_channel::{unbounded, Sender};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

/// One wheel notch, as Windows reports it.
const WHEEL_DELTA: f32 = 120.0;
/// Windows' tray volume moves 2% a notch.
const STEP: f32 = 0.02;

/// The "scroll over the tray icon" setting, mirrored here so the hook never takes a lock.
static ENABLED: AtomicBool = AtomicBool::new(false);
static SINK: OnceLock<Sender<i32>> = OnceLock::new();

thread_local! {
    static HOOK: Cell<Option<HHOOK>> = const { Cell::new(None) };
    static TIMER: Cell<usize> = const { Cell::new(0) };
    /// Screen rect of the icon, as of the latest tray event.
    static ICON: Cell<RECT> = const { Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }) };
}

/// Start the worker that turns wheel deltas into volume changes.
pub fn start(ctl: Arc<Ctl>) {
    let (tx, rx) = unbounded::<i32>();
    if SINK.set(tx).is_err() {
        return;
    }
    let _ = std::thread::Builder::new().name("tray-volume".into()).spawn(move || {
        let mut failing = false;
        while let Ok(first) = rx.recv() {
            // notches that arrived during the last audio call are applied as one step
            let units = first + rx.try_iter().sum::<i32>();
            if units == 0 {
                continue;
            }
            match ctl.step_volume(units as f32 / WHEEL_DELTA * STEP) {
                Ok(()) => failing = false,
                Err(e) if !failing => {
                    // e.g. the device vanished mid-scroll: say so once, not on every notch
                    failing = true;
                    logf!("tray volume: {e}");
                    ctl.osd(Osd {
                        icon: "none".into(),
                        title: "Can't change volume".into(),
                        subtitle: e,
                        warn: true,
                        level: None,
                    });
                }
                Err(_) => {}
            }
        }
    });
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
    if !on {
        uninstall();
    }
}

/// The pointer is over the icon (`rect` in physical screen pixels).
pub fn hover(rect: &tray_icon::Rect) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let (l, t) = (rect.position.x as i32, rect.position.y as i32);
    let rc = RECT { left: l, top: t, right: l + rect.size.width as i32, bottom: t + rect.size.height as i32 };
    if rc.right <= rc.left || rc.bottom <= rc.top {
        // no usable rect (icon hidden in a closed overflow flyout): never hook blind
        uninstall();
        return;
    }
    ICON.with(|i| i.set(rc));
    install();
}

/// The pointer left the icon, or the user clicked it.
pub fn leave() {
    uninstall();
}

fn inside(p: POINT) -> bool {
    let r = ICON.with(|i| i.get());
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

fn install() {
    if HOOK.with(|h| h.get()).is_some() {
        return;
    }
    unsafe {
        let Ok(inst) = GetModuleHandleW(None) else { return };
        match SetWindowsHookExW(WH_MOUSE_LL, Some(hook_proc), Some(inst.into()), 0) {
            Ok(h) => {
                HOOK.with(|c| c.set(Some(h)));
                TIMER.with(|t| t.set(SetTimer(None, 0, 50, Some(timer_proc))));
            }
            Err(e) => logf!("tray wheel hook: {e}"),
        }
    }
}

fn uninstall() {
    if let Some(h) = HOOK.with(|c| c.take()) {
        unsafe {
            let _ = UnhookWindowsHookEx(h);
        }
    }
    let t = TIMER.with(|t| t.replace(0));
    if t != 0 {
        unsafe {
            let _ = KillTimer(None, t);
        }
    }
}

unsafe extern "system" fn timer_proc(_: HWND, _: u32, _: usize, _: u32) {
    let mut p = POINT::default();
    if unsafe { GetCursorPos(&mut p) }.is_err() || !inside(p) {
        uninstall();
    }
}

unsafe extern "system" fn hook_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // HC_ACTION == 0; anything else must be passed on untouched
    if code == 0 {
        let ms = unsafe { &*(lp.0 as *const MSLLHOOKSTRUCT) };
        if !ENABLED.load(Ordering::Relaxed) || !inside(ms.pt) {
            uninstall();
        } else if wp.0 as u32 == WM_MOUSEWHEEL {
            let delta = (ms.mouseData >> 16) as u16 as i16 as i32;
            if let Some(tx) = SINK.get() {
                let _ = tx.send(delta);
            }
            // swallow it: the window under the icon (the taskbar) must not also scroll
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}
