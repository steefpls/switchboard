//! The bridge from worker threads to the thread that owns the windows: commands go
//! into a channel and a message to a hidden window wakes that thread's message loop.
//!
//! In the core process `Host` also knows the UI process, if one is open: state
//! snapshots and level updates go straight to its outbox (they never touch the
//! window thread, and never block).

use crate::audio::Device;
use crate::config::Config;
use crate::ctl::Osd;
use crate::gui::app::Snap;
use crate::ipc::{Outbox, ToUi};
use crossbeam_channel::{Receiver, Sender};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Posted to the proxy window: drain the command queue.
pub const WM_WAKE: u32 = WM_APP + 1;
/// Posted by a second instance: show the main window.
pub const WM_SHOW: u32 = WM_APP + 2;

pub enum HostCmd {
    /// UI process: a snapshot from the core.
    State(Box<Snap>),
    /// UI process: level meter update from the core.
    Levels(Vec<(String, f32, f32, bool)>),
    /// UI process: the result of a call.
    Result(u64, Result<u32, String>),
    /// Core: open the window (or bring it forward). UI process: bring it forward.
    ShowMain,
    Osd(Osd),
    Tray(Box<(Config, Vec<Device>)>),
    /// Core: the UI process with this pid is gone (or about to be).
    UiClosed(u32),
    Exit,
}

/// The core's connection to a running UI process.
pub struct Link {
    pub pid: u32,
    pub out: Arc<Outbox<ToUi>>,
    /// `Show`s sent that the UI has not acknowledged: if it closes first, reopen.
    pub pending_shows: AtomicU32,
}

impl Link {
    pub fn show(&self) {
        self.pending_shows.fetch_add(1, Ordering::SeqCst);
        self.out.push(ToUi::Show);
    }
    pub fn ack_show(&self) {
        let _ = self.pending_shows.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| Some(n.saturating_sub(1)));
    }
}

#[derive(Default)]
pub struct UiSlot(Mutex<Option<Arc<Link>>>);

impl UiSlot {
    pub fn get(&self) -> Option<Arc<Link>> {
        self.0.lock().clone()
    }
    pub fn set(&self, l: Option<Arc<Link>>) {
        *self.0.lock() = l;
    }
}

#[derive(Clone)]
pub struct Host {
    tx: Sender<HostCmd>,
    hwnd: isize,
    /// Core process only.
    ui: Option<Arc<UiSlot>>,
}

impl Host {
    /// A host whose commands all go to this process's own window thread (UI process).
    pub fn new(hwnd: isize) -> (Host, Receiver<HostCmd>) {
        let (tx, rx) = crossbeam_channel::unbounded();
        (Host { tx, hwnd, ui: None }, rx)
    }
    /// The core's host: also forwards snapshots and levels to the UI process.
    pub fn new_core(hwnd: isize) -> (Host, Receiver<HostCmd>) {
        let (tx, rx) = crossbeam_channel::unbounded();
        (Host { tx, hwnd, ui: Some(Arc::new(UiSlot::default())) }, rx)
    }
    pub fn slot(&self) -> Option<&Arc<UiSlot>> {
        self.ui.as_ref()
    }
    /// Core: is a UI process attached?
    pub fn ui_open(&self) -> bool {
        self.ui.as_ref().is_some_and(|s| s.get().is_some())
    }
    pub fn send(&self, c: HostCmd) {
        if let Some(slot) = &self.ui {
            match c {
                HostCmd::State(s) => {
                    if let Some(l) = slot.get() {
                        l.out.push(ToUi::State(s));
                    }
                    return;
                }
                HostCmd::Levels(v) => {
                    if let Some(l) = slot.get() {
                        l.out.push(ToUi::Levels(v));
                    }
                    return;
                }
                c => return self.post(c),
            }
        }
        self.post(c);
    }
    fn post(&self, c: HostCmd) {
        if self.tx.send(c).is_ok() {
            unsafe {
                let _ = PostMessageW(Some(HWND(self.hwnd as *mut _)), WM_WAKE, WPARAM(0), LPARAM(0));
            }
        }
    }
}
