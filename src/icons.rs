//! Line glyphs (24x24, stroke) shared in spirit with ui/app.js, rendered for the tray.

use tauri::image::Image;

pub fn glyph(form: &str) -> &'static str {
    match form {
        "headphones" => {
            r#"<path d="M3 18v-6a9 9 0 0 1 18 0v6"/><path d="M21 19a2 2 0 0 1-2 2h-1a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2h3zM3 19a2 2 0 0 0 2 2h1a2 2 0 0 0 2-2v-3a2 2 0 0 0-2-2H3z"/>"#
        }
        "headset" => {
            r#"<path d="M3 17v-5a9 9 0 0 1 18 0v5"/><path d="M21 17a2 2 0 0 1-2 2h-1v-6h3zM3 17a2 2 0 0 0 2 2h1v-6H3z"/><path d="M19 19c0 1.7-1.8 3-4 3h-2"/>"#
        }
        "microphone" => {
            r#"<rect x="9" y="2" width="6" height="12" rx="3"/><path d="M5 10v1a7 7 0 0 0 14 0v-1"/><path d="M12 18v4"/><path d="M8 22h8"/>"#
        }
        "display" => r#"<rect x="2" y="3" width="20" height="14" rx="2"/><path d="M8 21h8"/><path d="M12 17v4"/>"#,
        "digital" | "line" | "network" => {
            r#"<path d="M12 2v5"/><rect x="8" y="7" width="8" height="7" rx="1.5"/><path d="M12 14v8"/><path d="M10 7V4M14 7V4"/>"#
        }
        "handset" => {
            r#"<path d="M22 16.9v3a2 2 0 0 1-2.2 2 19.8 19.8 0 0 1-8.6-3.1 19.5 19.5 0 0 1-6-6A19.8 19.8 0 0 1 2.1 4.2 2 2 0 0 1 4.1 2h3a2 2 0 0 1 2 1.7c.1 1 .4 1.9.7 2.8a2 2 0 0 1-.5 2.1L8 9.9a16 16 0 0 0 6 6l1.3-1.3a2 2 0 0 1 2.1-.4c.9.3 1.8.6 2.8.7a2 2 0 0 1 1.7 2z"/>"#
        }
        "muted" => r#"<path d="M11 5 6 9H3v6h3l5 4z"/><path d="m22 9-6 6"/><path d="m16 9 6 6"/>"#,
        "none" => r#"<path d="M11 5 6 9H3v6h3l5 4z"/><path d="M16 12h5" opacity=".6"/>"#,
        _ => {
            r#"<path d="M11 5 6 9H3v6h3l5 4z"/><path d="M15.5 8.5a5 5 0 0 1 0 7"/><path d="M18.5 5.5a9 9 0 0 1 0 13"/>"#
        }
    }
}

pub fn render(form: &str, color: &str, size: u32) -> Option<Image<'static>> {
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="{size}" height="{size}" fill="none" stroke="{color}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{}</svg>"#,
        glyph(form)
    );
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).ok()?;
    let mut pm = resvg::tiny_skia::Pixmap::new(size, size)?;
    resvg::render(&tree, resvg::tiny_skia::Transform::default(), &mut pm.as_mut());
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for p in pm.pixels() {
        let c = p.demultiply();
        rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    Some(Image::new_owned(rgba, size, size))
}

/// Small-icon size for the current DPI (16 at 100%, 24 at 150%, 32 at 200%).
pub fn tray_size() -> u32 {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};
    let s = unsafe { GetSystemMetrics(SM_CXSMICON) };
    if s >= 16 {
        s as u32
    } else {
        16
    }
}
