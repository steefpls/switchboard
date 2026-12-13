//! Global hotkeys via RegisterHotKey on a dedicated message-loop thread.
//! Registration errors are reported per hotkey (e.g. another app owns the combo)
//! instead of being silently dropped.

use crossbeam_channel::{bounded, Sender};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, PeekMessageW, PostThreadMessageW, MSG, PM_NOREMOVE, WM_APP, WM_HOTKEY,
};

pub struct Binding {
    pub id: u32,
    pub mods: u32,
    pub vk: u32,
}

type Pending = Arc<Mutex<Option<(Vec<Binding>, Sender<HashMap<u32, String>>)>>>;

pub struct HotkeyHandle {
    tid: u32,
    pending: Pending,
}

impl HotkeyHandle {
    /// Replace all registrations. Returns an error message per hotkey id that failed.
    pub fn set(&self, binds: Vec<Binding>) -> HashMap<u32, String> {
        let (tx, rx) = bounded(1);
        *self.pending.lock() = Some((binds, tx));
        unsafe {
            let _ = PostThreadMessageW(self.tid, WM_APP, WPARAM(0), LPARAM(0));
        }
        rx.recv_timeout(Duration::from_secs(3)).unwrap_or_default()
    }
}

pub fn spawn(events: Sender<u32>) -> HotkeyHandle {
    let pending: Pending = Arc::new(Mutex::new(None));
    let p2 = pending.clone();
    let (tid_tx, tid_rx) = bounded(1);
    std::thread::Builder::new()
        .name("hotkeys".into())
        .spawn(move || unsafe {
            let mut msg = MSG::default();
            // Force creation of this thread's message queue before anyone posts to it.
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            let _ = tid_tx.send(GetCurrentThreadId());
            let mut registered: Vec<u32> = Vec::new();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                if msg.message == WM_HOTKEY {
                    let _ = events.send(msg.wParam.0 as u32);
                } else if msg.message == WM_APP {
                    let Some((binds, reply)) = p2.lock().take() else { continue };
                    for id in registered.drain(..) {
                        let _ = UnregisterHotKey(None, id as i32);
                    }
                    let mut errors = HashMap::new();
                    for b in binds {
                        match RegisterHotKey(None, b.id as i32, HOT_KEY_MODIFIERS(b.mods) | MOD_NOREPEAT, b.vk) {
                            Ok(()) => registered.push(b.id),
                            Err(e) => {
                                let msg = if e.code() == windows::core::HRESULT::from_win32(1409) {
                                    "Another app already uses this shortcut".to_string()
                                } else {
                                    format!("Windows refused this shortcut ({})", e.message())
                                };
                                crate::logf!("hotkey {} (mods {} vk {}) failed: {}", b.id, b.mods, b.vk, msg);
                                errors.insert(b.id, msg);
                            }
                        }
                    }
                    let _ = reply.send(errors);
                }
            }
        })
        .expect("spawn hotkey thread");
    HotkeyHandle { tid: tid_rx.recv().expect("hotkey thread id"), pending }
}
