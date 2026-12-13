//! The bridge from worker threads to the UI thread: commands go into a channel and
//! a message to a hidden message-only window wakes the UI thread's message loop.

use crate::audio::Device;
use crate::config::Config;
use crate::ctl::Osd;
use crate::gui::app::Snap;
use crossbeam_channel::{Receiver, Sender};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Posted to the proxy window: drain the command queue.
pub const WM_WAKE: u32 = WM_APP + 1;
/// Posted by a second instance: show the main window.
pub const WM_SHOW: u32 = WM_APP + 2;

pub enum HostCmd {
    State(Box<Snap>),
    Levels(Vec<(String, f32, f32, bool)>),
    ShowMain,
    Osd(Osd),
    Tray(Box<(Config, Vec<Device>)>),
    Result(u64, Result<u32, String>),
    Exit,
}

#[derive(Clone)]
pub struct Host {
    tx: Sender<HostCmd>,
    hwnd: isize,
}

impl Host {
    pub fn new(hwnd: isize) -> (Host, Receiver<HostCmd>) {
        let (tx, rx) = crossbeam_channel::unbounded();
        (Host { tx, hwnd }, rx)
    }
    pub fn send(&self, c: HostCmd) {
        if self.tx.send(c).is_ok() {
            unsafe {
                let _ = PostMessageW(Some(HWND(self.hwnd as *mut _)), WM_WAKE, WPARAM(0), LPARAM(0));
            }
        }
    }
}
