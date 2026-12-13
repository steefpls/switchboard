//! Wire protocol between the core process (tray, hotkeys, audio, OSD) and the UI
//! process (the main window), carried over the UI process's stdin/stdout, which
//! are anonymous pipes only those two processes hold.
//!
//! A frame is a u32 little-endian length followed by that many bytes of JSON.
//! Writing goes through an [`Outbox`]: producers push into a queue and never
//! block; a dedicated thread owns the blocking pipe write. State snapshots and
//! level updates replace an older unsent one of the same kind, so a slow reader
//! costs a bounded queue rather than a stalled producer.

use crate::config::Geom;
use crate::gui::app::{Call, Snap};
use parking_lot::{Condvar, Mutex};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Largest frame accepted; a bigger length means the stream is corrupt.
const MAX_FRAME: usize = 16 << 20;

/// Core -> UI.
#[derive(Serialize, Deserialize)]
pub enum ToUi {
    State(Box<Snap>),
    Levels(Vec<(String, f32, f32, bool)>),
    Result {
        ticket: u64,
        r: Result<u32, String>,
    },
    /// Bring the window to the front (a second launch or a tray click).
    Show,
    Exit,
}

/// UI -> core.
#[derive(Serialize, Deserialize)]
pub enum ToCore {
    Call {
        ticket: u64,
        call: Call,
    },
    /// Level meters on or off (off while the window is minimised).
    Metering(bool),
    /// "Keep running when the window closes" is off: quit everything.
    Quit,
    /// The window was moved or resized (position in pixels, size in DIPs): the core
    /// remembers it per mode, as the only writer of the config file.
    Window {
        compact: bool,
        geom: Geom,
    },
    /// A `Show` was handled.
    ShowAck,
    /// The window is closed and this process is about to exit.
    Closing,
}

/// Messages that can be coalesced: a newer one makes an unsent older one of the
/// same slot pointless.
pub trait Wire: Serialize + Send + 'static {
    fn slot(&self) -> Option<u8> {
        None
    }
}

impl Wire for ToUi {
    fn slot(&self) -> Option<u8> {
        match self {
            ToUi::State(_) => Some(0),
            ToUi::Levels(_) => Some(1),
            _ => None,
        }
    }
}
impl Wire for ToCore {}

pub fn write_frame<W: Write, T: Serialize>(w: &mut W, v: &T) -> io::Result<()> {
    let body = serde_json::to_vec(v).map_err(io::Error::other)?;
    let mut buf = Vec::with_capacity(body.len() + 4);
    buf.extend_from_slice(&(body.len() as u32).to_le_bytes());
    buf.extend_from_slice(&body);
    w.write_all(&buf)?;
    w.flush()
}

/// Read one frame. `Ok(None)` is a clean end of stream (between frames); a stream
/// that ends inside a frame is an error. Short reads are retried.
pub fn read_frame<R: Read, T: DeserializeOwned>(r: &mut R) -> io::Result<Option<T>> {
    let mut len = [0u8; 4];
    let mut got = 0;
    while got < 4 {
        match r.read(&mut len[got..]) {
            Ok(0) if got == 0 => return Ok(None),
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    let n = u32::from_le_bytes(len) as usize;
    if n > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too large"));
    }
    let mut body = vec![0u8; n];
    r.read_exact(&mut body)?;
    serde_json::from_slice(&body).map(Some).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

struct Inner<T> {
    q: VecDeque<T>,
    closed: bool,
    done: bool,
}

/// A queue drained by one writer thread.
pub struct Outbox<T> {
    m: Mutex<Inner<T>>,
    cv: Condvar,
}

impl<T: Wire> Outbox<T> {
    /// Start the writer thread on `w`. `on_fail` runs if a write fails (reader gone).
    pub fn spawn<W: Write + Send + 'static>(
        name: &str,
        mut w: W,
        on_fail: impl FnOnce() + Send + 'static,
    ) -> Arc<Outbox<T>> {
        let ob = Arc::new(Outbox {
            m: Mutex::new(Inner { q: VecDeque::new(), closed: false, done: false }),
            cv: Condvar::new(),
        });
        let o = ob.clone();
        let spawned = std::thread::Builder::new().name(name.into()).spawn(move || {
            let mut failed = false;
            loop {
                let msg = {
                    let mut g = o.m.lock();
                    loop {
                        if let Some(m) = g.q.pop_front() {
                            break Some(m);
                        }
                        if g.closed {
                            break None;
                        }
                        o.cv.wait(&mut g);
                    }
                };
                let Some(m) = msg else { break };
                if write_frame(&mut w, &m).is_err() {
                    failed = true;
                    break;
                }
            }
            let mut g = o.m.lock();
            g.closed = true;
            g.done = true;
            g.q.clear();
            o.cv.notify_all();
            drop(g);
            if failed {
                on_fail();
            }
        });
        if spawned.is_err() {
            let mut g = ob.m.lock();
            g.closed = true;
            g.done = true;
        }
        ob
    }

    /// Queue a message. Never blocks. False when the pipe is closed.
    pub fn push(&self, t: T) -> bool {
        let mut g = self.m.lock();
        if g.closed {
            return false;
        }
        if let Some(s) = t.slot() {
            g.q.retain(|x| x.slot() != Some(s));
        }
        g.q.push_back(t);
        self.cv.notify_one();
        true
    }

    /// Stop accepting messages; the writer finishes what is queued, then ends.
    pub fn close(&self) {
        self.m.lock().closed = true;
        self.cv.notify_all();
    }

    /// `close`, then wait (up to `max`) for the queue to be written out.
    pub fn close_and_wait(&self, max: Duration) {
        self.close();
        let end = Instant::now() + max;
        let mut g = self.m.lock();
        while !g.done {
            if self.cv.wait_until(&mut g, end).timed_out() {
                break;
            }
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.m.lock().q.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hands out one byte per read.
    struct Dribble(io::Cursor<Vec<u8>>);
    impl Read for Dribble {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            let n = b.len().min(1);
            self.0.read(&mut b[..n])
        }
    }

    #[test]
    fn frames_survive_partial_reads() {
        let mut buf = Vec::new();
        write_frame(&mut buf, &ToCore::Metering(true)).unwrap();
        write_frame(&mut buf, &ToCore::Quit).unwrap();
        let mut r = Dribble(io::Cursor::new(buf));
        assert!(matches!(read_frame::<_, ToCore>(&mut r).unwrap(), Some(ToCore::Metering(true))));
        assert!(matches!(read_frame::<_, ToCore>(&mut r).unwrap(), Some(ToCore::Quit)));
        assert!(read_frame::<_, ToCore>(&mut r).unwrap().is_none());
    }

    #[test]
    fn truncated_frame_is_an_error_and_oversize_is_refused() {
        let mut buf = Vec::new();
        write_frame(&mut buf, &ToCore::Quit).unwrap();
        buf.pop();
        assert!(read_frame::<_, ToCore>(&mut io::Cursor::new(buf)).is_err());
        let big = (MAX_FRAME as u32 + 1).to_le_bytes().to_vec();
        assert!(read_frame::<_, ToCore>(&mut io::Cursor::new(big)).is_err());
    }

    /// A writer that never accepts anything: the producer must not notice.
    struct Stuck;
    impl Write for Stuck {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            std::thread::sleep(Duration::from_secs(3600));
            Ok(0)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn slow_reader_costs_a_bounded_queue() {
        let ob: Arc<Outbox<ToUi>> = Outbox::spawn("t", Stuck, || {});
        let t = Instant::now();
        for i in 0..100_000 {
            ob.push(ToUi::Levels(vec![("a".into(), i as f32, 0.0, false)]));
        }
        ob.push(ToUi::Show);
        assert!(t.elapsed() < Duration::from_secs(2));
        // the writer holds one message; at most one levels update and the Show wait behind it
        assert!(ob.len() <= 2, "queue grew to {}", ob.len());
    }
}
