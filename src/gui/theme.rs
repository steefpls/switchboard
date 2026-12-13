//! Design tokens, computed exactly like the CSS custom properties of the web UI.

use super::color::*;
use super::ui::{sh, Shs};

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub dark: bool,
    pub accent: Color,
    pub on_accent: Color,
    pub accent_soft: Color,
    pub accent_faint: Color,
    pub accent_strong: Color,
    pub bg: Color,
    pub glow_a: Color,
    pub glow_b: Color,
    pub side: Color,
    pub surface: Color,
    pub surface2: Color,
    pub surface3: Color,
    pub border: Color,
    pub border2: Color,
    pub text: Color,
    pub text2: Color,
    pub text3: Color,
    pub shadow: Shs,
    pub shadow_lg: Shs,
    pub popover: Color,
    pub ok: Color,
    pub warn: Color,
    pub err: Color,
    pub track: Color,
    pub lift: Color,
    /// `.badge` text colour
    pub badge_text: Color,
    /// slider thumb background
    pub thumb: Color,
    /// modal backdrop tint
    pub scrim: Color,
}

impl Theme {
    pub fn new(dark: bool, accent: Color) -> Theme {
        let lum = accent.luminance();
        let on_accent = if lum > 0.62 { hex("#111111") } else { WHITE };
        let accent_soft = mix(accent, 0.20, TRANSPARENT);
        let accent_faint = mix(accent, 0.10, TRANSPARENT);
        let accent_strong = mix(accent, 0.80, WHITE);
        if dark {
            Theme {
                dark,
                accent,
                on_accent,
                accent_soft,
                accent_faint,
                accent_strong,
                bg: hex("#131318"),
                glow_a: mix(accent, 0.16, TRANSPARENT),
                glow_b: mix(hex("#ec4899"), 0.07, TRANSPARENT),
                side: rgba(255, 255, 255, 0.025),
                surface: rgba(255, 255, 255, 0.045),
                surface2: rgba(255, 255, 255, 0.07),
                surface3: rgba(255, 255, 255, 0.1),
                border: rgba(255, 255, 255, 0.075),
                border2: rgba(255, 255, 255, 0.14),
                text: hex("#f4f4f6"),
                text2: hex("#b4b4bd"),
                text3: hex("#80808b"),
                shadow: Shs::of(&[
                    sh(0.0, 1.0, 2.0, 0.0, rgba(0, 0, 0, 0.35)),
                    sh(0.0, 8.0, 24.0, 0.0, rgba(0, 0, 0, 0.28)),
                ]),
                shadow_lg: Shs::of(&[
                    sh(0.0, 2.0, 6.0, 0.0, rgba(0, 0, 0, 0.35)),
                    sh(0.0, 24.0, 64.0, 0.0, rgba(0, 0, 0, 0.5)),
                ]),
                popover: rgba(36, 36, 44, 0.92),
                ok: hex("#4ade80"),
                warn: hex("#fbbf24"),
                err: hex("#f87171"),
                track: rgba(255, 255, 255, 0.12),
                lift: hex("#25252d"),
                badge_text: accent_strong,
                thumb: hex("#45454f"),
                scrim: rgba(0, 0, 0, 0.38),
            }
        } else {
            Theme {
                dark,
                accent,
                on_accent,
                accent_soft,
                accent_faint,
                accent_strong,
                bg: hex("#f4f4f7"),
                glow_a: mix(accent, 0.12, TRANSPARENT),
                glow_b: mix(hex("#ec4899"), 0.06, TRANSPARENT),
                side: rgba(0, 0, 0, 0.02),
                surface: rgba(255, 255, 255, 0.62),
                surface2: rgba(255, 255, 255, 0.85),
                surface3: rgba(255, 255, 255, 1.0),
                border: rgba(0, 0, 0, 0.07),
                border2: rgba(0, 0, 0, 0.13),
                text: hex("#18181b"),
                text2: hex("#52525b"),
                text3: hex("#8a8a94"),
                shadow: Shs::of(&[
                    sh(0.0, 1.0, 2.0, 0.0, rgba(0, 0, 0, 0.06)),
                    sh(0.0, 6.0, 20.0, 0.0, rgba(0, 0, 0, 0.07)),
                ]),
                shadow_lg: Shs::of(&[
                    sh(0.0, 2.0, 6.0, 0.0, rgba(0, 0, 0, 0.08)),
                    sh(0.0, 24.0, 64.0, 0.0, rgba(0, 0, 0, 0.18)),
                ]),
                popover: rgba(252, 252, 255, 0.94),
                ok: hex("#16a34a"),
                warn: hex("#d97706"),
                err: hex("#dc2626"),
                track: rgba(0, 0, 0, 0.12),
                lift: WHITE,
                badge_text: mix(accent, 0.75, BLACK),
                thumb: rgba(255, 255, 255, 1.0),
                scrim: rgba(30, 30, 40, 0.2),
            }
        }
    }
}
