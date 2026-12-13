//! Owns an `App` and its `Ui` and turns input into frames. Shared by the real
//! window and the frame recorder so both run exactly the same code.

use super::app::*;
use super::ui::*;

pub struct Driver {
    pub app: App,
    pub ui: Ui<Msg>,
}

impl Driver {
    pub fn new(app: App, w: f32, h: f32, reduced: bool) -> Driver {
        let th = app.theme();
        let mut ui = Ui::new(th);
        ui.w = w;
        ui.h = h;
        ui.reduced = reduced;
        Driver { app, ui }
    }

    fn at(&mut self, now: f64) {
        if now > self.ui.now {
            self.ui.now = now;
        }
    }

    fn dispatch(&mut self) {
        // handlers can produce more messages (e.g. focus activation); drain until quiet
        for _ in 0..8 {
            let msgs = self.ui.take_msgs();
            if msgs.is_empty() {
                break;
            }
            for (m, ev) in msgs {
                self.app.handle(&mut self.ui, m, ev);
            }
        }
    }

    pub fn resize(&mut self, w: f32, h: f32) {
        self.ui.w = w;
        self.ui.h = h;
    }

    pub fn pointer_move(&mut self, now: f64, x: f32, y: f32) {
        self.at(now);
        self.app.pointer_move(&mut self.ui, x, y);
        self.ui.pointer_move(x, y);
        self.dispatch();
    }
    pub fn pointer_leave(&mut self, now: f64) {
        self.at(now);
        self.ui.pointer_leave();
    }
    pub fn pointer_down(&mut self, now: f64, x: f32, y: f32, button: u8) {
        self.at(now);
        self.app.pointer_down_capture(&mut self.ui, x, y);
        self.ui.pointer_down(x, y, button);
        self.dispatch();
    }
    pub fn pointer_up(&mut self, now: f64, x: f32, y: f32, button: u8) {
        self.at(now);
        self.ui.pointer_up(x, y, button);
        self.dispatch();
        if button == 0 {
            self.app.pointer_up(&mut self.ui);
        }
    }
    pub fn wheel(&mut self, now: f64, x: f32, y: f32, notches: f32) {
        self.at(now);
        self.ui.wheel(x, y, notches);
        self.dispatch();
    }
    /// Returns true when the key was used (so the host does not pass it on).
    pub fn key(&mut self, now: f64, vk: u32, down: bool, mods: u32) -> bool {
        self.at(now);
        let used = self.app.key(&mut self.ui, vk, down, mods);
        self.dispatch();
        used
    }
    pub fn state(&mut self, now: f64, s: Snap) {
        self.at(now);
        self.app.set_state(&mut self.ui, s);
    }
    pub fn levels(&mut self, now: f64, l: Vec<(String, f32, f32, bool)>) {
        self.at(now);
        self.app.levels(&mut self.ui, l);
    }
    pub fn result(&mut self, now: f64, ticket: u64, r: Result<u32, String>) {
        self.at(now);
        self.app.result(&mut self.ui, ticket, r);
    }

    /// Build and lay out one frame at `now`.
    pub fn frame(&mut self, now: f64) -> Frame {
        self.at(now);
        self.app.tick(&mut self.ui);
        self.dispatch();
        self.ui.th = self.app.theme();
        let root = self.app.view(&mut self.ui);
        let f = self.ui.frame(root, |_, _| {});
        super::text::sweep();
        f
    }

    /// Earliest time something needs a frame without input (timers).
    pub fn next_wake(&self) -> Option<f64> {
        self.app.next_timer()
    }

    /// A state change due between frames (a deferred `:active` release).
    pub fn release_due(&self) -> Option<f64> {
        self.ui.release_due()
    }

    pub fn cursor(&self) -> Cursor {
        self.ui.cursor_override.unwrap_or(self.ui.cursor)
    }

    /// Window-drag regions: the titlebar outside the window buttons, unless an
    /// overlay (menu, modal) covers it.
    pub fn caption_open(&self) -> bool {
        self.app.menu.is_none() && self.app.editor.is_none() && self.app.drag.is_none()
    }
}
