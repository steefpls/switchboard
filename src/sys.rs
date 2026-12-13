//! Small Windows integration helpers.

use crate::logf;
use std::os::windows::process::CommandExt;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
use winreg::RegKey;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "Switchboard";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Keep the Run entry in sync with the setting, always pointing at the current exe
/// (so moving/updating the exe never leaves a dead autostart entry behind).
pub fn sync_autostart(enabled: bool) {
    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN_KEY, KEY_READ | KEY_WRITE) else {
        return logf!("autostart: cannot open Run key");
    };
    if enabled {
        let Ok(exe) = std::env::current_exe() else { return };
        let want = format!("\"{}\" --autostart", exe.display());
        if key.get_value::<String, _>(RUN_NAME).ok().as_deref() != Some(want.as_str()) {
            if let Err(e) = key.set_value(RUN_NAME, &want) {
                logf!("autostart: set failed: {e}");
            }
        }
    } else {
        let _ = key.delete_value(RUN_NAME);
    }
}

fn personalize(name: &str) -> Option<u32> {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|k| k.get_value::<u32, _>(name))
        .ok()
}

/// Taskbar (system) theme decides the tray glyph colour.
pub fn light_taskbar() -> bool {
    personalize("SystemUsesLightTheme") == Some(1)
}

/// App theme ("Choose your app mode") decides the System theme setting.
pub fn apps_light() -> bool {
    personalize("AppsUseLightTheme") == Some(1)
}

pub const BRAND_ACCENT: &str = "#7c6cff";

/// Windows accent colour as #rrggbb (DWM stores it as 0xAABBGGRR). A grey or
/// near-black/near-white accent would flatten the whole UI, so those fall back
/// to the app's own accent.
pub fn accent_color() -> String {
    let Ok(c) = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\DWM")
        .and_then(|k| k.get_value::<u32, _>("AccentColor"))
    else {
        return BRAND_ACCENT.into();
    };
    let (r, g, b) = ((c & 0xFF) as f32 / 255.0, ((c >> 8) & 0xFF) as f32 / 255.0, ((c >> 16) & 0xFF) as f32 / 255.0);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let l = (mx + mn) / 2.0;
    let s = if mx == mn { 0.0 } else { (mx - mn) / (1.0 - (2.0 * l - 1.0).abs()) };
    if s < 0.3 || l < 0.18 || l > 0.85 {
        return BRAND_ACCENT.into();
    }
    format!("#{:02x}{:02x}{:02x}", c & 0xFF, (c >> 8) & 0xFF, (c >> 16) & 0xFF)
}

pub fn open_sound_panel(recording: bool) {
    let page = if recording { "mmsys.cpl,,1" } else { "mmsys.cpl,,0" };
    let _ = std::process::Command::new("rundll32.exe")
        .args(["shell32.dll,Control_RunDLL", page])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

pub fn open_folder(p: &std::path::Path) {
    let _ = std::process::Command::new("explorer.exe").arg(p).spawn();
}

/// True while a fullscreen game / presentation is in front: popping a topmost
/// window over an exclusive-fullscreen game can minimise it, so the OSD stays quiet.
pub fn fullscreen_app_running() -> bool {
    use windows::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    match unsafe { SHQueryUserNotificationState() } {
        Ok(s) => s == QUNS_BUSY || s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE,
        Err(_) => false,
    }
}

/// Give back what the process no longer uses: compact every heap (returns freed tail
/// pages to the OS) and trim the working set. Call after the window's memory is released.
pub fn trim_memory() {
    use windows::Win32::System::Memory::{GetProcessHeaps, HeapCompact, HEAP_FLAGS};
    use windows::Win32::System::Threading::GetCurrentProcess;
    use windows::Win32::System::Threading::SetProcessWorkingSetSize;
    unsafe {
        let mut heaps = [windows::Win32::Foundation::HANDLE::default(); 64];
        let n = (GetProcessHeaps(&mut heaps) as usize).min(heaps.len());
        for h in &heaps[..n] {
            HeapCompact(*h, HEAP_FLAGS(0));
        }
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}
