//! Tiny append-only log in %APPDATA%\Switchboard\switchboard.log (rotated at 1 MB).

use parking_lot::Mutex;
use std::io::Write;
use std::path::PathBuf;

static LOCK: Mutex<()> = Mutex::new(());

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let dir = base.join("Switchboard");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn timestamp() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    )
}

pub fn write(msg: &str) {
    let _g = LOCK.lock();
    let path = data_dir().join("switchboard.log");
    if std::fs::metadata(&path).map(|m| m.len() > 1_000_000).unwrap_or(false) {
        let _ = std::fs::rename(&path, path.with_extension("log.old"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{} {}", timestamp(), msg);
    }
    #[cfg(debug_assertions)]
    eprintln!("{msg}");
}

#[macro_export]
macro_rules! logf {
    ($($t:tt)*) => { $crate::log::write(&format!($($t)*)) };
}

/// Timing marks for measuring how fast the window opens; only written when
/// `SWITCHBOARD_TRACE` is set.
pub fn trace(msg: &str) {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("SWITCHBOARD_TRACE").is_some()) {
        write(&format!("trace {msg}"));
    }
}

pub fn install_panic_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        write(&format!("PANIC: {info}"));
        prev(info);
    }));
}
