//! The window runs in its own process, so the long-lived tray process never loads
//! the window's graphics and closing the window gives all of its memory back.
//!
//! * Core process: [`open`] starts `switchboard.exe --ui` with stdin/stdout piped and
//!   serves it (calls in, snapshots / levels / results out).
//! * UI process: [`main`] hosts the window and talks to the core through
//!   [`IpcBackend`]. It exits when the window closes or the pipe does.
//!
//! The pipes are anonymous and inherited, so nothing else on the machine can attach.

use crate::ctl::{Ctl, RealBackend};
use crate::gui::app::{Backend, Call};
use crate::host::{Host, HostCmd, Link};
use crate::ipc::{read_frame, Outbox, ToCore, ToUi};
use crate::{logf, win};
use std::io;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicU32;
use std::sync::Arc;
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

// ------------------------------------------------------------------ core side

/// Start a UI process and attach it. The first snapshot is queued before the child
/// has even finished loading, so it is waiting in the pipe when the window needs it.
pub fn open(ctl: &Arc<Ctl>, host: &Host) -> io::Result<Arc<Link>> {
    let slot = host.slot().ok_or_else(|| io::Error::other("not the core process"))?;
    let mut child = Command::new(std::env::current_exe()?)
        .arg("--ui")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    let pid = child.id();
    unsafe {
        // the new window may take the foreground (we hold the right: we were just clicked or messaged)
        let _ = AllowSetForegroundWindow(pid);
    }
    let (stdin, mut stdout) = match (child.stdin.take(), child.stdout.take()) {
        (Some(i), Some(o)) => (i, o),
        _ => {
            let _ = child.kill();
            return Err(io::Error::other("no pipes"));
        }
    };
    let h = host.clone();
    let out: Arc<Outbox<ToUi>> = Outbox::spawn("ui-out", stdin, move || h.send(HostCmd::UiClosed(pid)));
    let backend = RealBackend::new(ctl.clone(), out.clone());
    let link = Arc::new(Link { pid, out: out.clone(), pending_shows: AtomicU32::new(0) });
    out.push(ToUi::State(Box::new(ctl.snap())));
    slot.set(Some(link.clone()));
    ctl.audio.metering(true);

    let (h, l, c) = (host.clone(), link.clone(), ctl.clone());
    let spawned = std::thread::Builder::new().name("ui-in".into()).spawn(move || {
        loop {
            match read_frame::<_, ToCore>(&mut stdout) {
                Ok(Some(ToCore::Call { ticket, call })) => backend.call(ticket, call),
                Ok(Some(ToCore::Metering(on))) => c.audio.metering(on),
                Ok(Some(ToCore::Window { compact, geom })) => c.save_window(compact, geom),
                Ok(Some(ToCore::Quit)) => h.send(HostCmd::Exit),
                Ok(Some(ToCore::ShowAck)) => l.ack_show(),
                Ok(Some(ToCore::Closing)) => h.send(HostCmd::UiClosed(pid)),
                Ok(None) => break,
                Err(e) => {
                    logf!("ui pipe: {e}");
                    let _ = child.kill();
                    break;
                }
            }
        }
        l.out.close();
        h.send(HostCmd::UiClosed(pid));
        let _ = child.wait();
    });
    if let Err(e) = spawned {
        slot.set(None);
        return Err(e);
    }
    Ok(link)
}

// ------------------------------------------------------------------- UI side

/// The window's backend: calls go to the core, results come back as `HostCmd::Result`.
pub struct IpcBackend(pub Arc<Outbox<ToCore>>);

impl Backend for IpcBackend {
    fn call(&self, ticket: u64, call: Call) {
        self.0.push(ToCore::Call { ticket, call });
    }
}

/// Entry point of `--ui`.
pub fn main() {
    let proxy = match win::ui_proxy() {
        Ok(h) => h,
        Err(e) => return logf!("ui proxy window: {e}"),
    };
    let (host, rx) = Host::new(proxy.0 as isize);
    let h = host.clone();
    let out: Arc<Outbox<ToCore>> = Outbox::spawn("core-out", io::stdout(), move || h.send(HostCmd::Exit));
    let h = host.clone();
    let _ = std::thread::Builder::new().name("core-in".into()).spawn(move || {
        let mut stdin = io::stdin().lock();
        loop {
            match read_frame::<_, ToUi>(&mut stdin) {
                Ok(Some(ToUi::State(s))) => h.send(HostCmd::State(s)),
                Ok(Some(ToUi::Levels(l))) => h.send(HostCmd::Levels(l)),
                Ok(Some(ToUi::Result { ticket, r })) => h.send(HostCmd::Result(ticket, r)),
                Ok(Some(ToUi::Show)) => h.send(HostCmd::ShowMain),
                Ok(Some(ToUi::Exit)) | Ok(None) => break,
                Err(e) => {
                    logf!("core pipe: {e}");
                    break;
                }
            }
        }
        // the core is gone (or told us to go): leave
        h.send(HostCmd::Exit);
    });
    win::run_ui(host, rx, out.clone());
    out.close_and_wait(std::time::Duration::from_millis(300));
    logf!("ui exit");
}
