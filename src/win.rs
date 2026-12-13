//! Win32 host: the main window, the OSD window, the tray icon and the message loop.
//!
//! Everything UI lives on this one thread. Window procedures do their work through
//! `with_shell`; if the shell is already borrowed (a Win32 call made while handling
//! another message re-entered us) the message is queued and handled right after.

use crate::config::{Geom, WindowGeom};
use crate::ctl::{Ctl, Osd};
use crate::gui::app::{App, Snap};
use crate::gui::color::Color;
use crate::gui::compact::{COMPACT_MAX_H, COMPACT_MIN_H, COMPACT_W};
use crate::gui::driver::Driver;
use crate::gui::gfx::{Gfx, Surface};
use crate::gui::ui::Cursor;
use crate::host::*;
use crate::ipc::{Outbox, ToCore, ToUi};
use crate::tray::{self, Tray};
use crate::uiproc::IpcBackend;
use crate::{logf, osd, sys};
use crossbeam_channel::Receiver;
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::INFINITE;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const MAIN_W: f32 = 940.0;
const MAIN_H: f32 = 640.0;
const MIN_W: f32 = 700.0;
const MIN_H: f32 = 480.0;
const TITLEBAR: f32 = 44.0;
const WINBTNS: f32 = 92.0;
/// the compact titlebar has one more button (back to the full window)
const WINBTNS_COMPACT: f32 = 132.0;
const COMPACT_H0: f32 = 420.0;
const RESIZE: f32 = 6.0;
const TIMER_SIZEMOVE: usize = 1;
/// A window that has drawn nothing for this long hands its bitmap pools back.
const IDLE_TRIM: f64 = 2.0;
/// The popup's graphics are released this long after it hides.
const OSD_LINGER: f64 = 4.0;
/// Seconds between releasing the graphics and compacting the heap.
const RELEASE_SETTLE: f64 = 1.5;
const WM_MOUSELEAVE: u32 = 0x02A3;

// ------------------------------------------------------------------ clock

thread_local! {
    static SHELL: RefCell<Option<Shell>> = const { RefCell::new(None) };
    static QUEUE: RefCell<Vec<(HWND, u32, WPARAM, LPARAM)>> = const { RefCell::new(Vec::new()) };
    /// (scale, client width in DIPs, caption enabled) for WM_NCHITTEST, which must answer synchronously.
    static CAPTION: Cell<(f32, f32, bool)> = const { Cell::new((1.0, 0.0, true)) };
    /// the main window is in compact mode: fixed width, no resize borders, no maximise
    static COMPACT: Cell<bool> = const { Cell::new(false) };
    static CURSOR: Cell<Cursor> = const { Cell::new(Cursor::Default) };
    static CLOCK: Cell<(i64, f64)> = const { Cell::new((0, 0.0)) };
    static CURSORS: RefCell<Option<[HCURSOR; 4]>> = const { RefCell::new(None) };
}

pub fn now() -> f64 {
    CLOCK.with(|c| {
        let (t0, f) = c.get();
        let mut t = 0i64;
        unsafe {
            let _ = QueryPerformanceCounter(&mut t);
        }
        if f == 0.0 {
            let mut fr = 0i64;
            unsafe {
                let _ = QueryPerformanceFrequency(&mut fr);
            }
            c.set((t, fr as f64));
            return 0.0;
        }
        (t - t0) as f64 / f
    })
}

fn reduced_motion() -> bool {
    let mut on = BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut on as *mut _ as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    !on.as_bool()
}

fn lo(l: LPARAM) -> i32 {
    (l.0 & 0xFFFF) as u16 as i16 as i32
}
fn hi(l: LPARAM) -> i32 {
    ((l.0 >> 16) & 0xFFFF) as u16 as i16 as i32
}

/// The work area (and DPI scale) of the monitor nearest to a window rectangle.
fn work_area(r: &RECT) -> (RECT, f32) {
    unsafe {
        let mon = MonitorFromRect(r, MONITOR_DEFAULTTONEAREST);
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        (mi.rcWork, dx as f32 / 96.0)
    }
}

/// Shrink and move a window rectangle (x, y, w, h in pixels) so it lies inside a work area.
fn fit_in(wa: &RECT, x: i32, y: i32, w: i32, h: i32) -> (i32, i32, i32, i32) {
    let w = w.min(wa.right - wa.left);
    let h = h.min(wa.bottom - wa.top);
    (x.clamp(wa.left, wa.right - w), y.clamp(wa.top, wa.bottom - h), w, h)
}

fn mods_now() -> u32 {
    let down = |vk: VIRTUAL_KEY| unsafe { GetKeyState(vk.0 as i32) } < 0;
    let mut m = 0;
    if down(VK_MENU) {
        m |= 1;
    }
    if down(VK_CONTROL) {
        m |= 2;
    }
    if down(VK_SHIFT) {
        m |= 4;
    }
    if down(VK_LWIN) || down(VK_RWIN) {
        m |= 8;
    }
    m
}

// ------------------------------------------------------------------ the shell

struct MainWin {
    hwnd: HWND,
    surf: Surface,
    drv: Driver,
    scale: f32,
    minimized: bool,
    tracking: bool,
    busy: bool,
    dirty: bool,
    shown: bool,
    traced: bool,
    compact: bool,
    /// inside the modal move/size loop: leave the window's size alone
    sizing: bool,
    /// when the window last drew a frame (the pools are handed back after a quiet spell)
    drawn_at: f64,
    trimmed: bool,
    /// the remembered placement of each mode, as this process last knew it (the core owns the file)
    geoms: WindowGeom,
}

struct OsdWin {
    hwnd: HWND,
    surf: Surface,
    osd: Option<Osd>,
    /// When the popup was (re)shown: the countdown and fade-out run from here.
    t0: f64,
    /// When its entrance animation started; later than `t0` never, earlier only when a
    /// volume popup was updated in place.
    tin0: f64,
    shown: bool,
    hidden_at: f64,
}

/// One per process, on the thread that owns the windows. The core process has a
/// `ctl`, the tray and the OSD; the UI process has `ui_out` and the main window.
struct Shell {
    ctl: Option<Arc<Ctl>>,
    host: Host,
    ui_out: Option<Arc<Outbox<ToCore>>>,
    rx: Receiver<HostCmd>,
    tray: Option<Tray>,
    gfx: Option<Gfx>,
    main: Option<MainWin>,
    osd: Option<OsdWin>,
    exit: bool,
    hash: String,
    sys_dark: bool,
    /// when to compact the heap and trim the working set after the graphics were released
    trim_at: Option<f64>,
}

fn with_shell<R>(f: impl FnOnce(&mut Shell) -> R) -> Option<R> {
    SHELL.with(|s| match s.try_borrow_mut() {
        Ok(mut b) => b.as_mut().map(f),
        Err(_) => None,
    })
}

fn drain_queue() {
    loop {
        let q: Vec<_> = QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()));
        if q.is_empty() {
            break;
        }
        for (h, m, w, l) in q {
            with_shell(|s| s.on_msg(h, m, w, l));
        }
    }
}

impl Shell {
    fn gfx(&mut self) -> Option<&Gfx> {
        if self.gfx.is_none() {
            match Gfx::new() {
                Ok(g) => self.gfx = Some(g),
                Err(e) => {
                    logf!("graphics: {e}");
                    return None;
                }
            }
        }
        self.gfx.as_ref()
    }

    /// Without a window or popup there is nothing to draw: let the GPU device go.
    fn release_gfx_if_idle(&mut self) {
        if self.main.is_none() && self.osd.is_none() {
            self.gfx = None;
            crate::gui::text::clear();
            crate::gui::gfx::clear_icon_hit();
            // D3D and DWM free lazily: compact once they have let go
            self.trim_at = Some(now() + RELEASE_SETTLE);
        }
    }

    fn clear(&self) -> Color {
        self.main.as_ref().map_or(Color::default(), |m| m.drv.ui.th.bg)
    }

    fn drain(&mut self) {
        let mut cmds = Vec::new();
        while let Ok(c) = self.rx.try_recv() {
            cmds.push(c);
        }
        // a newer snapshot / level update makes older ones in the same batch pointless
        let last = |f: fn(&HostCmd) -> bool| cmds.iter().rposition(f);
        let (ls, ll) = (last(|c| matches!(c, HostCmd::State(_))), last(|c| matches!(c, HostCmd::Levels(_))));
        for (i, c) in cmds.into_iter().enumerate() {
            let t = now();
            match c {
                HostCmd::State(_) if Some(i) != ls => {}
                HostCmd::Levels(_) if Some(i) != ll => {}
                HostCmd::State(s) => {
                    if let Some(m) = &mut self.main {
                        m.drv.state(t, *s);
                        m.dirty = true;
                    }
                }
                HostCmd::Levels(l) => {
                    if let Some(m) = &mut self.main {
                        m.drv.levels(t, l);
                        m.dirty = true;
                    }
                }
                HostCmd::Result(ticket, r) => {
                    if let Some(m) = &mut self.main {
                        m.drv.result(t, ticket, r);
                        m.dirty = true;
                    }
                }
                HostCmd::ShowMain if self.ctl.is_some() => self.open_ui(),
                HostCmd::ShowMain if self.exit => {}
                HostCmd::ShowMain => {
                    self.show_main();
                    if let Some(o) = &self.ui_out {
                        o.push(ToCore::ShowAck);
                    }
                }
                HostCmd::UiClosed(pid) => self.ui_closed(pid),
                HostCmd::Osd(o) => self.show_osd(o),
                HostCmd::Tray(b) => {
                    if let Some(tr) = &mut self.tray {
                        tr.update(&b.0, &b.1);
                    }
                }
                HostCmd::Exit => self.exit(),
            }
        }
    }

    fn exit(&mut self) {
        if self.exit {
            return;
        }
        self.exit = true;
        self.save_geom();
        if let Some(m) = self.main.take() {
            let hwnd = m.hwnd;
            drop(m);
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
        // the core takes the window's process down with it
        if let Some(l) = self.host.slot().and_then(|s| s.get()) {
            l.out.push(ToUi::Exit);
            l.out.close_and_wait(std::time::Duration::from_millis(200));
        }
        if let Some(o) = self.osd.take() {
            unsafe {
                let _ = DestroyWindow(o.hwnd);
            }
        }
        self.tray = None;
        unsafe { PostQuitMessage(0) };
    }

    // -------------------------------------------------------------- main window

    // -------------------------------------------------------------- core: the UI process

    /// Open the window: bring the running UI process forward, or start one.
    fn open_ui(&mut self) {
        let Some(ctl) = self.ctl.clone() else { return };
        crate::log::trace("show requested");
        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
        }
        let Some(slot) = self.host.slot() else { return };
        if let Some(l) = slot.get() {
            unsafe {
                let _ = AllowSetForegroundWindow(l.pid);
            }
            l.show();
            return;
        }
        match crate::uiproc::open(&ctl, &self.host) {
            Ok(l) => logf!("ui process {} started", l.pid),
            Err(e) => logf!("ui process: {e}"),
        }
    }

    /// The UI process with `pid` has closed or died.
    fn ui_closed(&mut self, pid: u32) {
        let (Some(ctl), Some(slot)) = (self.ctl.clone(), self.host.slot()) else { return };
        let Some(l) = slot.get().filter(|l| l.pid == pid) else { return };
        slot.set(None);
        l.out.close();
        ctl.audio.metering(false);
        std::thread::spawn(move || {
            ctl.on_main_closed();
            // the snapshots and pipe buffers of that session
            sys::trim_memory();
        });
        // a "show" it never got to answer: the user still wants a window
        if l.pending_shows.load(std::sync::atomic::Ordering::SeqCst) > 0 {
            self.open_ui();
        }
    }

    // -------------------------------------------------------------- UI process: main window

    /// The first snapshot from the core (queued in the pipe before this process started).
    fn first_state(&self) -> Option<Snap> {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            match self.rx.recv_timeout(end.saturating_duration_since(std::time::Instant::now())) {
                Ok(HostCmd::State(s)) => return Some(*s),
                Ok(HostCmd::Exit) | Err(_) => return None,
                Ok(_) => {}
            }
        }
    }

    fn show_main(&mut self) {
        if let Some(m) = &self.main {
            unsafe {
                if IsIconic(m.hwnd).as_bool() {
                    let _ = ShowWindow(m.hwnd, SW_RESTORE);
                }
                let _ = ShowWindow(m.hwnd, SW_SHOW);
                let _ = SetForegroundWindow(m.hwnd);
            }
            return;
        }
        if let Err(e) = self.create_main() {
            logf!("main window: {e}");
        }
    }

    fn create_main(&mut self) -> windows::core::Result<()> {
        // start the graphics device while the first snapshot (and with it the window's saved
        // placement) is still on its way from the core
        let _ = self.gfx();
        let Some(snap) = self.first_state() else {
            logf!("no snapshot from the core");
            self.exit();
            return Ok(());
        };
        unsafe {
            let inst = GetModuleHandleW(None)?;
            // open on the monitor the mouse is on, centred in its work area
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            let (mut dx, mut dy) = (96u32, 96u32);
            let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            let scale = dx as f32 / 96.0;
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(mon, &mut mi);
            let wa = mi.rcWork;
            let compact = snap.cfg.settings.compact();
            let geoms = snap.cfg.window.clone();
            let saved = if compact { geoms.compact } else { None };
            let (w, h) = if compact {
                ((COMPACT_W * scale).round() as i32, (saved.map_or(COMPACT_H0, |g| g.h) * scale).round() as i32)
            } else {
                ((MAIN_W * scale).round() as i32, (MAIN_H * scale).round() as i32)
            };
            // the compact window comes back where it was left; the full one opens by the mouse
            let (x, y) = match saved {
                Some(g) => (g.x, g.y),
                None => (wa.left + ((wa.right - wa.left) - w) / 2, wa.top + ((wa.bottom - wa.top) - h) / 2),
            };
            let (x, y, w, h) = if compact {
                fit_in(&work_area(&RECT { left: x, top: y, right: x + w, bottom: y + h }).0, x, y, w, h)
            } else {
                (x, y, w, h)
            };
            COMPACT.with(|c| c.set(compact));
            let hwnd = CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW,
                w!("Switchboard.Main"),
                w!("Switchboard"),
                WS_OVERLAPPEDWINDOW,
                x,
                y,
                w,
                h,
                None,
                None,
                Some(inst.into()),
                None,
            )?;
            let corner = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner as *const _ as *const _,
                std::mem::size_of_val(&corner) as u32,
            );
            let margins = MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: 0, cyBottomHeight: 1 };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let (cw, ch) = ((rc.right - rc.left).max(1) as u32, (rc.bottom - rc.top).max(1) as u32);
            let dpi = GetDpiForWindow(hwnd) as f32;
            let scale = if dpi > 0.0 { dpi / 96.0 } else { scale };
            let surf = match self.gfx() {
                Some(gfx) => gfx.surface(hwnd, cw, ch, scale * 96.0)?,
                None => {
                    let _ = DestroyWindow(hwnd);
                    return Ok(());
                }
            };
            let Some(out) = self.ui_out.clone() else {
                let _ = DestroyWindow(hwnd);
                return Ok(());
            };
            let be = Box::new(IpcBackend(out));
            let mut app = App::new(be, &self.hash);
            app.sys_dark = self.sys_dark;
            let mut drv = Driver::new(app, cw as f32 / scale, ch as f32 / scale, reduced_motion());
            drv.state(now(), snap);
            self.main = Some(MainWin {
                hwnd,
                surf,
                drv,
                scale,
                minimized: false,
                tracking: false,
                busy: true,
                dirty: true,
                shown: false,
                traced: false,
                compact,
                geoms,
                sizing: false,
                drawn_at: now(),
                trimmed: false,
            });
            self.apply_dark();
            // the window is revealed when app-in starts (render_main), as ui_ready did
            self.render_main();
            self.sync_window_mode();
        }
        Ok(())
    }

    fn apply_dark(&self) {
        if let Some(m) = &self.main {
            let dark = BOOL(m.drv.ui.th.dark as i32);
            unsafe {
                let _ = DwmSetWindowAttribute(
                    m.hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    &dark as *const _ as *const _,
                    std::mem::size_of::<BOOL>() as u32,
                );
            }
        }
    }

    /// The window was closed. This process ends with it (so every byte it used goes back
    /// to Windows); the core stays unless "keep running when the window closes" is off.
    fn close_requested(&mut self) {
        let to_tray =
            self.main.as_ref().and_then(|m| m.drv.app.s.as_ref()).is_none_or(|s| s.cfg.settings.close_to_tray);
        self.save_geom();
        if let Some(o) = &self.ui_out {
            o.push(if to_tray { ToCore::Closing } else { ToCore::Quit });
        }
        self.exit();
    }

    fn render_main(&mut self) {
        let clear = self.clear();
        let Some(m) = &mut self.main else { return };
        if m.minimized {
            return;
        }
        let t = now();
        let f = m.drv.frame(t);
        m.busy = f.busy;
        m.dirty = false;
        for r in std::mem::take(&mut m.drv.app.reqs) {
            match r {
                crate::gui::app::HostReq::Minimize => unsafe {
                    let _ = ShowWindow(m.hwnd, SW_MINIMIZE);
                },
                crate::gui::app::HostReq::Close => unsafe {
                    let _ = PostMessageW(Some(m.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                },
            }
        }
        CAPTION.with(|c| c.set((m.scale, m.drv.ui.w, m.drv.caption_open())));
        let cur = m.drv.cursor();
        if CURSOR.with(|c| c.replace(cur)) != cur {
            // update the pointer now if it is over our client area
            let mut pt = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut pt);
                if WindowFromPoint(pt) == m.hwnd {
                    let _ = ScreenToClient(m.hwnd, &mut pt);
                    if pt.y >= 0 {
                        set_cursor(cur);
                    }
                }
            }
        }
        m.drawn_at = t;
        m.trimmed = false;
        let Some(g) = self.gfx.as_ref() else { return };
        if let Err(e) = g.present(&mut m.surf, &f.root, clear) {
            logf!("present: {e}");
            self.device_lost();
            return;
        }
        if !std::mem::replace(&mut m.traced, true) {
            crate::log::trace("first frame presented");
        }
        if !m.shown {
            if m.drv.app.app_t0.is_some_and(|a| t >= a - 0.001) {
                m.shown = true;
                unsafe {
                    let _ = ShowWindow(m.hwnd, SW_SHOW);
                    let _ = SetForegroundWindow(m.hwnd);
                }
            } else {
                // keep rendering until app-in starts and the window is revealed
                m.busy = true;
            }
        }
    }

    /// The GPU went away (driver update, TDR): rebuild the device and the swapchains.
    fn device_lost(&mut self) {
        self.gfx = None;
        let osd = self.osd.take();
        if let Some(o) = osd {
            unsafe {
                let _ = DestroyWindow(o.hwnd);
            }
        }
        if self.gfx().is_none() {
            return;
        }
        let g = self.gfx.take().unwrap();
        if let Some(m) = &mut self.main {
            let (w, h, dpi) = (m.surf.w, m.surf.h, m.surf.dpi);
            match g.surface(m.hwnd, w, h, dpi) {
                Ok(s) => m.surf = s,
                Err(e) => logf!("recreate surface: {e}"),
            }
            m.dirty = true;
        }
        self.gfx = Some(g);
    }

    /// Remember where the window is, for the mode it is in now.
    fn save_geom(&mut self) {
        let Some(m) = &mut self.main else { return };
        unsafe {
            if m.minimized || IsIconic(m.hwnd).as_bool() || IsZoomed(m.hwnd).as_bool() {
                return;
            }
            let mut r = RECT::default();
            if GetWindowRect(m.hwnd, &mut r).is_err() {
                return;
            }
            let g = Geom {
                x: r.left,
                y: r.top,
                w: (r.right - r.left) as f32 / m.scale,
                h: (r.bottom - r.top) as f32 / m.scale,
            };
            let slot = if m.compact { &mut m.geoms.compact } else { &mut m.geoms.full };
            if *slot != Some(g) {
                *slot = Some(g);
                // the core owns the config file
                if let Some(o) = &self.ui_out {
                    o.push(ToCore::Window { compact: m.compact, geom: g });
                }
            }
        }
    }

    /// Height the compact list wants, in pixels.
    fn compact_px(m: &MainWin) -> i32 {
        (m.drv.app.compact_height().clamp(COMPACT_MIN_H, COMPACT_MAX_H) * m.scale).round() as i32
    }

    /// Follow the Window setting: swap size and position when it changes, and keep the compact
    /// window exactly as tall as its list (up to a maximum, then the list scrolls).
    fn sync_window_mode(&mut self) {
        let Some(m) = &self.main else { return };
        if m.minimized || m.sizing {
            return;
        }
        if m.drv.app.compact() != m.compact {
            self.switch_mode();
        } else if m.compact {
            let (hwnd, want_h, want_w) = (m.hwnd, Self::compact_px(m), (COMPACT_W * m.scale).round() as i32);
            unsafe {
                let mut r = RECT::default();
                if GetWindowRect(hwnd, &mut r).is_err() || IsZoomed(hwnd).as_bool() {
                    return;
                }
                if r.right - r.left == want_w && r.bottom - r.top == want_h {
                    return;
                }
                let (wa, _) = work_area(&r);
                let (x, y, w, h) = fit_in(&wa, r.left, r.top, want_w, want_h);
                let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
    }

    fn switch_mode(&mut self) {
        self.save_geom();
        let Some(m) = &mut self.main else { return };
        let saved = (m.geoms.full, m.geoms.compact);
        let compact = !m.compact;
        unsafe {
            if IsZoomed(m.hwnd).as_bool() {
                let _ = ShowWindow(m.hwnd, SW_RESTORE);
            }
            let mut cur = RECT::default();
            let _ = GetWindowRect(m.hwnd, &mut cur);
            let (wa, scale) = work_area(&cur);
            let g = if compact { saved.1 } else { saved.0 };
            let (w, h) = if compact {
                ((COMPACT_W * scale).round() as i32, (Self::compact_px(m) as f32 * scale / m.scale).round() as i32)
            } else {
                let (w, h) = g.map_or((MAIN_W, MAIN_H), |g| (g.w, g.h));
                ((w * scale).round() as i32, (h * scale).round() as i32)
            };
            let (x, y) = match g {
                Some(g) => (g.x, g.y),
                None => {
                    // stay centred on the old window; the compact one keeps its top edge
                    let cx = (cur.left + cur.right) / 2;
                    let cy = if compact { cur.top + h / 2 } else { (cur.top + cur.bottom) / 2 };
                    (cx - w / 2, cy - h / 2)
                }
            };
            let (x, y, w, h) = fit_in(&wa, x, y, w, h);
            m.compact = compact;
            COMPACT.with(|c| c.set(compact));
            let _ = SetWindowPos(m.hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        m.dirty = true;
    }

    fn resize_main(&mut self) {
        let Some(m) = &mut self.main else { return };
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(m.hwnd, &mut rc);
        }
        let (w, h) = ((rc.right - rc.left).max(1) as u32, (rc.bottom - rc.top).max(1) as u32);
        m.scale = unsafe { GetDpiForWindow(m.hwnd) } as f32 / 96.0;
        if let Some(g) = &self.gfx {
            if let Err(e) = g.resize(&mut m.surf, w, h, m.scale * 96.0) {
                logf!("resize: {e}");
            }
        }
        m.drv.resize(w as f32 / m.scale, h as f32 / m.scale);
        m.dirty = true;
    }

    fn on_main_msg(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let m = self.main.as_mut().filter(|m| m.hwnd == hwnd)?;
        let s = m.scale;
        let t = now();
        let pt = |l: LPARAM| (lo(l) as f32 / s, hi(l) as f32 / s);
        match msg {
            WM_MOUSEMOVE => {
                if !m.tracking {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut tme);
                    }
                    m.tracking = true;
                }
                let (x, y) = pt(lp);
                m.drv.pointer_move(t, x, y);
                m.dirty = true;
            }
            WM_NCMOUSEMOVE => {
                // hover still works over the draggable titlebar
                let mut p = POINT { x: lo(lp), y: hi(lp) };
                unsafe {
                    let _ = ScreenToClient(hwnd, &mut p);
                }
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut tme);
                }
                m.drv.pointer_move(t, p.x as f32 / s, p.y as f32 / s);
                m.dirty = true;
                return None;
            }
            WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
                if msg == WM_MOUSELEAVE {
                    m.tracking = false;
                }
                let mut p = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut p);
                    if WindowFromPoint(p) != hwnd {
                        m.drv.pointer_leave(t);
                        m.dirty = true;
                    }
                }
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
                unsafe {
                    SetCapture(hwnd);
                }
                let (x, y) = pt(lp);
                m.drv.pointer_down(t, x, y, if msg == WM_LBUTTONDOWN { 0 } else { 2 });
                m.dirty = true;
            }
            WM_LBUTTONUP | WM_RBUTTONUP => {
                let (x, y) = pt(lp);
                m.drv.pointer_up(t, x, y, if msg == WM_LBUTTONUP { 0 } else { 2 });
                m.dirty = true;
                if m.drv.ui.buttons == 0 {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
            }
            WM_CAPTURECHANGED => {
                if m.drv.ui.buttons & 1 != 0 && lp.0 != hwnd.0 as isize {
                    let (x, y) = m.drv.ui.mouse.unwrap_or((-1.0, -1.0));
                    m.drv.pointer_up(t, x, y, 0);
                    m.dirty = true;
                }
            }
            WM_MOUSEWHEEL => {
                let mut p = POINT { x: lo(lp), y: hi(lp) };
                unsafe {
                    let _ = ScreenToClient(hwnd, &mut p);
                }
                let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16 as f32;
                m.drv.wheel(t, p.x as f32 / s, p.y as f32 / s, -delta / 120.0);
                m.dirty = true;
            }
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP => {
                let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
                let vk = wp.0 as u32;
                let used = m.drv.key(t, vk, down, mods_now());
                m.dirty = true;
                if used || !(msg == WM_SYSKEYDOWN || msg == WM_SYSKEYUP) {
                    return Some(LRESULT(0));
                }
                return None;
            }
            WM_SYSCHAR => return Some(LRESULT(0)),
            WM_SYSCOMMAND => {
                // a lone Alt must not put the window into menu mode (there is no menu)
                if (wp.0 & 0xFFF0) as u32 == SC_KEYMENU && lp.0 == 0 {
                    return Some(LRESULT(0));
                }
                if (wp.0 & 0xFFF0) as u32 == SC_MAXIMIZE && m.compact {
                    return Some(LRESULT(0));
                }
                return None;
            }
            WM_SIZE => {
                let was = m.minimized;
                m.minimized = wp.0 as u32 == SIZE_MINIMIZED;
                if m.minimized != was {
                    // as the page did on visibilitychange
                    if let Some(o) = &self.ui_out {
                        o.push(ToCore::Metering(!m.minimized));
                    }
                }
                if !m.minimized {
                    self.resize_main();
                    self.render_main();
                }
            }
            WM_DPICHANGED => {
                let r = unsafe { &*(lp.0 as *const RECT) };
                unsafe {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                self.resize_main();
            }
            WM_ENTERSIZEMOVE => unsafe {
                // the modal move/size loop starves our loop: keep animating from a timer
                m.sizing = true;
                SetTimer(Some(hwnd), TIMER_SIZEMOVE, 15, None);
            },
            WM_EXITSIZEMOVE => {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_SIZEMOVE);
                }
                m.sizing = false;
                self.save_geom();
            }
            WM_TIMER => {
                self.drain();
                self.render_all();
            }
            WM_PAINT => {
                unsafe {
                    let _ = ValidateRect(Some(hwnd), None);
                }
                m.dirty = true;
                self.render_main();
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED => {
                self.sys_dark = !sys::apps_light();
                m.drv.app.sys_dark = self.sys_dark;
                m.drv.ui.reduced = reduced_motion();
                m.dirty = true;
                self.apply_dark();
                return None;
            }
            WM_CLOSE => {
                self.close_requested();
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    // -------------------------------------------------------------- OSD

    fn show_osd(&mut self, o: Osd) {
        if self.osd.is_none() {
            match self.create_osd() {
                Ok(w) => self.osd = Some(w),
                Err(e) => {
                    logf!("osd window: {e}");
                    return;
                }
            }
        }
        let Some(ctl) = &self.ctl else { return };
        let top = ctl.st.lock().cfg.settings.osd_position == "top";
        let Some(w) = &mut self.osd else { return };
        // centred on the monitor the mouse is on, 40px in from the chosen edge
        unsafe {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            let (mut dx, mut dy) = (96u32, 96u32);
            let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            let scale = dx as f32 / 96.0;
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(mon, &mut mi);
            let wa = mi.rcWork;
            let (pw, ph) = ((osd::W * scale).round() as i32, (osd::H * scale).round() as i32);
            let x = wa.left + ((wa.right - wa.left) - pw) / 2;
            let margin = (40.0 * scale) as i32;
            let y = if top { wa.top + margin } else { wa.bottom - ph - margin };
            let _ = SetWindowPos(w.hwnd, Some(HWND_TOPMOST), x, y, pw, ph, SWP_NOACTIVATE);
            if let Some(g) = &self.gfx {
                let _ = g.resize(&mut w.surf, pw as u32, ph as u32, scale * 96.0);
            }
        }
        // Rapid wheel notches update the popup that is already up: its entrance has played,
        // so only the time-on-screen restarts (unless it is already fading out).
        let t = now();
        let live = w.shown && w.osd.as_ref().is_some_and(|p| p.level.is_some()) && ((t - w.t0) as f32) < osd::OUT_AT;
        if !(live && o.level.is_some()) {
            w.tin0 = t;
        }
        w.osd = Some(o);
        w.t0 = t;
        self.render_osd();
        let Some(w) = &mut self.osd else { return };
        if !w.shown {
            unsafe {
                let _ = ShowWindow(w.hwnd, SW_SHOWNOACTIVATE);
                let _ = SetWindowPos(w.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
            }
            w.shown = true;
        }
    }

    fn create_osd(&mut self) -> windows::core::Result<OsdWin> {
        unsafe {
            let inst = GetModuleHandleW(None)?;
            let hwnd = CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP
                    | WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT,
                w!("Switchboard.Osd"),
                w!("Switchboard OSD"),
                WS_POPUP,
                0,
                0,
                osd::W as i32,
                osd::H as i32,
                None,
                None,
                Some(inst.into()),
                None,
            )?;
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            let Some(g) = self.gfx() else {
                let _ = DestroyWindow(hwnd);
                return Err(windows::core::Error::from(E_FAIL));
            };
            let surf = g.surface(hwnd, osd::W as u32, osd::H as u32, 96.0)?;
            Ok(OsdWin { hwnd, surf, osd: None, t0: 0.0, tin0: 0.0, shown: false, hidden_at: 0.0 })
        }
    }

    /// Returns whether the popup still animates.
    fn render_osd(&mut self) -> bool {
        let accent = crate::gui::color::hex(self.ctl.as_ref().map_or(sys::BRAND_ACCENT, |c| c.accent.as_str()));
        let reduced = reduced_motion();
        let Some(w) = &mut self.osd else { return false };
        let t = now();
        if !w.shown && w.osd.is_none() {
            return false;
        }
        let Some(o) = &w.osd else { return false };
        let el = (t - w.t0) as f32;
        if el >= osd::HIDE_AT {
            if w.shown {
                unsafe {
                    let _ = ShowWindow(w.hwnd, SW_HIDE);
                }
                w.shown = false;
                w.hidden_at = t;
                w.osd = None;
            }
            return false;
        }
        let (g, busy) = osd::frame_at(o, (t - w.tin0) as f32, el, accent, reduced);
        if let Some(gfx) = &self.gfx {
            if let Err(e) = gfx.present(&mut w.surf, &g, Color::default()) {
                logf!("osd present: {e}");
            }
        }
        // keep frames coming until the hide, even when idle in between
        busy || el < osd::HIDE_AT
    }

    // -------------------------------------------------------------- frame pacing

    /// Draw whatever needs drawing. Returns (animating, next wake-up time).
    fn render_all(&mut self) -> (bool, Option<f64>) {
        let t = now();
        let mut anim = false;
        let mut wake: Option<f64> = None;
        if let Some(m) = &self.main {
            let due = m.drv.next_wake().is_some_and(|w| w <= t);
            if !m.minimized && (m.dirty || m.busy || due) {
                self.render_main();
                self.sync_window_mode();
            }
            if let Some(m) = &mut self.main {
                anim |= m.busy && !m.minimized;
                wake = m.drv.next_wake();
                // nothing drawn for a while: let the pools and D2D's caches go
                if (m.minimized || (!m.busy && !m.dirty)) && !m.trimmed {
                    let at = m.drawn_at + IDLE_TRIM;
                    if t >= at {
                        if let Some(g) = &self.gfx {
                            g.trim_surface(&mut m.surf);
                        }
                        m.trimmed = true;
                    } else {
                        wake = Some(wake.map_or(at, |w| w.min(at)));
                    }
                }
            }
        }
        if self.osd.is_some() {
            anim |= self.render_osd();
            if let Some(o) = &self.osd {
                if !o.shown {
                    let gone = o.hidden_at + OSD_LINGER;
                    if t >= gone {
                        let o = self.osd.take().unwrap();
                        unsafe {
                            let _ = DestroyWindow(o.hwnd);
                        }
                        // the swapchain goes before the device it belongs to
                        drop(o);
                        self.release_gfx_if_idle();
                    } else {
                        wake = Some(wake.map_or(gone, |w| w.min(gone)));
                    }
                }
            }
        }
        if let Some(at) = self.trim_at {
            if self.main.is_some() || self.osd.is_some() {
                self.trim_at = None;
            } else if t >= at {
                self.trim_at = None;
                sys::trim_memory();
            } else {
                wake = Some(wake.map_or(at, |w| w.min(at)));
            }
        }
        (anim, wake)
    }

    fn on_msg(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if self.main.as_ref().is_some_and(|m| m.hwnd == hwnd) {
            return self.on_main_msg(hwnd, msg, wp, lp);
        }
        match msg {
            WM_WAKE => {
                self.drain();
                Some(LRESULT(0))
            }
            WM_SHOW => {
                self.open_ui();
                Some(LRESULT(0))
            }
            // broadcasts reach the proxy even while the window is closed: the taskbar's
            // light/dark switch recolours the tray icon
            WM_SETTINGCHANGE | WM_THEMECHANGED => {
                if let Some(c) = &self.ctl {
                    c.refresh_tray();
                }
                None
            }
            _ => None,
        }
    }
}

// ------------------------------------------------------------------ window procedures

/// Messages that need an answer right now, without the shell.
fn sync_answer(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_NCCALCSIZE if wp.0 != 0 => {
            // the whole window is client area; when maximised, keep it on the monitor
            unsafe {
                if IsZoomed(hwnd).as_bool() {
                    let p = &mut *(lp.0 as *mut NCCALCSIZE_PARAMS);
                    let dpi = GetDpiForWindow(hwnd);
                    let fx = GetSystemMetricsForDpi(SM_CXFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                    let fy = GetSystemMetricsForDpi(SM_CYFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                    p.rgrc[0].left += fx;
                    p.rgrc[0].right -= fx;
                    p.rgrc[0].top += fy;
                    p.rgrc[0].bottom -= fy;
                }
            }
            Some(LRESULT(0))
        }
        WM_NCHITTEST => {
            let (scale, wdip, cap) = CAPTION.with(|c| c.get());
            let mut p = POINT { x: lo(lp), y: hi(lp) };
            let mut rc = RECT::default();
            unsafe {
                let _ = ScreenToClient(hwnd, &mut p);
                let _ = GetClientRect(hwnd, &mut rc);
            }
            let (x, y) = (p.x as f32 / scale, p.y as f32 / scale);
            let (w, h) = (rc.right as f32 / scale, rc.bottom as f32 / scale);
            let compact = COMPACT.with(|c| c.get());
            if !compact && !unsafe { IsZoomed(hwnd) }.as_bool() {
                let (l, r, t, b) = (x < RESIZE, x >= w - RESIZE, y < RESIZE, y >= h - RESIZE);
                let ht = match (l, r, t, b) {
                    (true, _, true, _) => HTTOPLEFT,
                    (_, true, true, _) => HTTOPRIGHT,
                    (true, _, _, true) => HTBOTTOMLEFT,
                    (_, true, _, true) => HTBOTTOMRIGHT,
                    (true, ..) => HTLEFT,
                    (_, true, ..) => HTRIGHT,
                    (_, _, true, _) => HTTOP,
                    (.., true) => HTBOTTOM,
                    _ => HTNOWHERE,
                };
                if ht != HTNOWHERE {
                    return Some(LRESULT(ht as isize));
                }
            }
            let _ = wdip;
            if cap && y < TITLEBAR && x < w - if compact { WINBTNS_COMPACT } else { WINBTNS } {
                return Some(LRESULT(HTCAPTION as isize));
            }
            Some(LRESULT(HTCLIENT as isize))
        }
        WM_GETMINMAXINFO => {
            let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;
            let mm = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
            if COMPACT.with(|c| c.get()) {
                let w = (COMPACT_W * dpi).round() as i32;
                mm.ptMinTrackSize = POINT { x: w, y: (COMPACT_MIN_H * dpi) as i32 };
                mm.ptMaxTrackSize.x = w;
            } else {
                mm.ptMinTrackSize = POINT { x: (MIN_W * dpi) as i32, y: (MIN_H * dpi) as i32 };
            }
            Some(LRESULT(0))
        }
        WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
            set_cursor(CURSOR.with(|c| c.get()));
            Some(LRESULT(1))
        }
        // no maximising by double-clicking the compact window's titlebar
        WM_NCLBUTTONDBLCLK if COMPACT.with(|c| c.get()) => Some(LRESULT(0)),
        WM_ERASEBKGND => Some(LRESULT(1)),
        _ => None,
    }
}

const QUEUED: &[u32] = &[
    WM_MOUSEMOVE,
    WM_NCMOUSEMOVE,
    WM_MOUSELEAVE,
    WM_NCMOUSELEAVE,
    WM_LBUTTONDOWN,
    WM_LBUTTONUP,
    WM_RBUTTONDOWN,
    WM_RBUTTONUP,
    WM_MOUSEWHEEL,
    WM_SIZE,
    WM_DPICHANGED,
    WM_CLOSE,
    WM_WAKE,
    WM_SHOW,
    WM_CAPTURECHANGED,
    WM_KEYDOWN,
    WM_KEYUP,
];

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = sync_answer(hwnd, msg, wp, lp) {
        return r;
    }
    match with_shell(|s| s.on_msg(hwnd, msg, wp, lp)) {
        Some(Some(r)) => {
            drain_queue();
            r
        }
        Some(None) => {
            drain_queue();
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        None => {
            // re-entered while the shell was busy: handle it right after
            if QUEUED.contains(&msg) {
                QUEUE.with(|q| q.borrow_mut().push((hwnd, msg, wp, lp)));
                if msg == WM_CLOSE {
                    return LRESULT(0);
                }
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
    }
}

unsafe extern "system" fn osd_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

// ------------------------------------------------------------------ cursors

fn set_cursor(c: Cursor) {
    CURSORS.with(|cs| {
        let mut cs = cs.borrow_mut();
        let set = cs.get_or_insert_with(|| unsafe {
            let arrow = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
            let hand = LoadCursorW(None, IDC_HAND).unwrap_or_default();
            [arrow, hand, hand_cursor(false).unwrap_or(hand), hand_cursor(true).unwrap_or(hand)]
        });
        let h = match c {
            Cursor::Default => set[0],
            Cursor::Pointer => set[1],
            Cursor::Grab => set[2],
            Cursor::Grabbing => set[3],
        };
        unsafe {
            SetCursor(Some(h));
        }
    });
}

/// Open/closed hand cursors (CSS `grab` / `grabbing`), as Chromium draws them:
/// black outline, white fill, sized for the system cursor size.
fn hand_cursor(closed: bool) -> Option<HCURSOR> {
    let size = unsafe { GetSystemMetrics(SM_CXCURSOR) }.max(32) as u32;
    let path = if closed {
        r#"<path d="M18 11.5V9a2 2 0 0 0-4 0v1.4"/><path d="M14 10V8a2 2 0 0 0-4 0v2"/><path d="M10 9.9V9a2 2 0 0 0-4 0v5"/><path d="M6 14a2 2 0 0 0-4 0"/><path d="M18 11a2 2 0 1 1 4 0v3a8 8 0 0 1-8 8h-4a8 8 0 0 1-8-8 2 2 0 1 1 4 0"/>"#
    } else {
        r#"<path d="M18 11V6a2 2 0 0 0-4 0"/><path d="M14 10V4a2 2 0 0 0-4 0v2"/><path d="M10 10.5V6a2 2 0 0 0-4 0v8"/><path d="M18 8a2 2 0 1 1 4 0v6a8 8 0 0 1-8 8h-2c-2.8 0-4.5-.86-6-2.34l-3.6-3.6a2 2 0 0 1 2.83-2.82L7 15"/>"#
    };
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="{size}" height="{size}" fill="none" stroke-linecap="round" stroke-linejoin="round"><g transform="translate(3 2) scale(.62)"><g stroke="#fff" stroke-width="5">{path}</g><g stroke="#000" stroke-width="2">{path}</g></g></svg>"##
    );
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).ok()?;
    let mut pm = resvg::tiny_skia::Pixmap::new(size, size)?;
    resvg::render(&tree, resvg::tiny_skia::Transform::default(), &mut pm.as_mut());
    unsafe {
        let bi = BITMAPV5HEADER {
            bV5Size: std::mem::size_of::<BITMAPV5HEADER>() as u32,
            bV5Width: size as i32,
            bV5Height: -(size as i32),
            bV5Planes: 1,
            bV5BitCount: 32,
            bV5Compression: BI_BITFIELDS,
            bV5RedMask: 0x00FF0000,
            bV5GreenMask: 0x0000FF00,
            bV5BlueMask: 0x000000FF,
            bV5AlphaMask: 0xFF000000,
            ..Default::default()
        };
        let dc = GetDC(None);
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let color =
            CreateDIBSection(Some(dc), &bi as *const _ as *const BITMAPINFO, DIB_RGB_COLORS, &mut bits, None, 0)
                .ok()?;
        ReleaseDC(None, dc);
        let px = std::slice::from_raw_parts_mut(bits as *mut u8, (size * size * 4) as usize);
        for (i, p) in pm.pixels().iter().enumerate() {
            // premultiplied BGRA
            px[i * 4] = p.blue();
            px[i * 4 + 1] = p.green();
            px[i * 4 + 2] = p.red();
            px[i * 4 + 3] = p.alpha();
        }
        let mask = CreateBitmap(size as i32, size as i32, 1, 1, None);
        let hot = (size as f32 * 0.42) as u32;
        let ii = ICONINFO { fIcon: FALSE, xHotspot: hot, yHotspot: hot, hbmMask: mask, hbmColor: color };
        let ic = CreateIconIndirect(&ii).ok();
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        ic.map(|i| HCURSOR(i.0))
    }
}

// ------------------------------------------------------------------ entry

fn register(name: PCWSTR, proc_: WNDPROC) -> windows::core::Result<()> {
    unsafe {
        let inst = GetModuleHandleW(None)?;
        let icon = LoadIconW(Some(inst.into()), PCWSTR(1 as _)).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: proc_,
            hInstance: inst.into(),
            hIcon: icon,
            hIconSm: icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: name,
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            return Err(windows::core::Error::from_thread());
        }
    }
    Ok(())
}

/// Create the proxy window that worker threads wake us through.
pub fn proxy() -> windows::core::Result<HWND> {
    register(w!("Switchboard.Proxy"), Some(wndproc))?;
    register(w!("Switchboard.Main"), Some(wndproc))?;
    register(w!("Switchboard.Osd"), Some(osd_wndproc))?;
    unsafe {
        let inst = GetModuleHandleW(None)?;
        // A hidden top-level window rather than a message-only one: those never get
        // broadcasts such as WM_SETTINGCHANGE.
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("Switchboard.Proxy"),
            w!("Switchboard"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(inst.into()),
            None,
        )
    }
}

/// The hidden window the UI process's reader thread wakes it through.
pub fn ui_proxy() -> windows::core::Result<HWND> {
    register(w!("Switchboard.UiProxy"), Some(wndproc))?;
    register(w!("Switchboard.Main"), Some(wndproc))?;
    unsafe {
        let inst = GetModuleHandleW(None)?;
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("Switchboard.UiProxy"),
            w!("Switchboard"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(inst.into()),
            None,
        )
    }
}

fn shell(ctl: Option<Arc<Ctl>>, host: Host, rx: Receiver<HostCmd>, ui_out: Option<Arc<Outbox<ToCore>>>) -> Shell {
    Shell {
        ctl,
        host,
        ui_out,
        rx,
        tray: None,
        gfx: None,
        main: None,
        osd: None,
        exit: false,
        hash: std::env::var("SWITCHBOARD_PAGE").unwrap_or_default(),
        sys_dark: !sys::apps_light(),
        trim_at: None,
    }
}

/// Core process: run the tray, the OSD and the UI process's lifecycle until Quit.
pub fn run(ctl: Arc<Ctl>, host: Host, rx: Receiver<HostCmd>, show: bool) {
    now();
    let tray = tray::create(ctl.clone(), host.clone());
    let mut sh = shell(Some(ctl.clone()), host, rx, None);
    sh.tray = tray;
    SHELL.with(|s| *s.borrow_mut() = Some(sh));
    ctl.refresh_tray();
    if show {
        with_shell(|s| s.open_ui());
    }
    message_loop();
}

/// UI process: run the main window until it closes.
pub fn run_ui(host: Host, rx: Receiver<HostCmd>, out: Arc<Outbox<ToCore>>) {
    now();
    SHELL.with(|s| *s.borrow_mut() = Some(shell(None, host, rx, Some(out))));
    with_shell(|s| s.show_main());
    drain_queue();
    if with_shell(|s| s.exit).unwrap_or(true) {
        return;
    }
    message_loop();
}

fn message_loop() {
    let mut msg = MSG::default();
    loop {
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    SHELL.with(|s| s.borrow_mut().take());
                    return;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
                drain_queue();
            }
        }
        let r = with_shell(|s| {
            s.drain();
            s.render_all()
        });
        drain_queue();
        let (anim, wake) = r.unwrap_or((false, None));
        if anim {
            // pace to the compositor: one frame per refresh
            unsafe {
                let _ = DwmFlush();
            }
            continue;
        }
        let timeout = match wake {
            Some(w) => (((w - now()) * 1000.0).ceil().max(0.0) as u32).min(60_000),
            None => INFINITE,
        };
        unsafe {
            MsgWaitForMultipleObjectsEx(None, timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
}
