# Changelog

## 1.1.1 — 2026-12-13

Closer to 1.0, down to the pixel.

- Text weights now match 1.0: medium text uses Segoe UI Variable's Semibold, as Chromium does, and text contrast
  and gamma follow Chromium's
- Layout keeps fractional positions and snaps only when drawing, so nothing sits half a pixel off any more
- Popups (dialog, menus, toasts) and anything moving are drawn as their own layers, as Chromium composites them
- Inset rings keep their exact width at every position; hit-testing follows rounded corners
- Wheel scrolling uses Chromium's curve; the hotkey dialog scrolls when it doesn't fit
- Dismissing the notice collapses it the way 1.0 did; the key-combination field pulses as soon as it listens
- Hover, focus rings and tooltips appear and disappear on the same events as in 1.0
- The Enable button on a disabled device is dimmed like the rest of the card
- README GIFs and screenshots are now recorded from the native app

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
