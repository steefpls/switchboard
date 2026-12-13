# Changelog

## 1.1.0 — 2026-12-13

The interface is now drawn natively. Same look, same animations, a fraction of the memory.

- Rewrote the UI in Rust on Direct2D, DirectWrite and DirectComposition (layout by taffy). WebView2 and Tauri are gone
- Every page, menu, dialog, toast, tooltip and the switch popup match 1.0 frame for frame, checked by an automated
  side-by-side comparison against the original HTML/CSS
- Memory: ~3 MB in the tray (was ~7 MB), ~115 MB with the window open even without a GPU (was ~180 MB)
- One 6 MB exe and a 2 MB installer, with nothing else to install
- New per-user NSIS installer that upgrades 1.0 in place and keeps your settings
- The window renders only while something moves, paced to the display

## 1.0.0 — 2026-12-13

First release.

- Output and input device switching with live updates, per-device volume, mute and level meters
- Global hotkeys: switch to a device, cycle favourites, toggle mute
- Hotkeys, favourites and priorities find devices again by name when Windows changes their IDs
- Auto-switch priority lists for outputs and inputs
- Non-activating on-screen display that stays out of fullscreen games
- Tray icon that reflects the current output, with a quick-switch menu
- Drag-to-reorder for device cards, hotkeys and auto-switch priorities (mouse or arrow keys)
- Per-user installer with a clean uninstaller (removes the autostart entry; optionally your settings)
- Imports Audio Switcher hotkeys on first run
