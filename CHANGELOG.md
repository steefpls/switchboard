# Changelog

## Unreleased

- The window runs in its own process (`switchboard.exe --ui`, started by the tray process over anonymous pipes).
  The tray process never loads the window's graphics, and closing the window returns all of its memory to Windows

Less memory, smaller exe.

- Closing the window gives everything back: the graphics device, swapchain, bitmap pools, DirectWrite and the
  icon hit-test geometry are released, the heap is compacted and the working set trimmed. The process
  settles at ~1.5 MB private working set (was ~5 MB) and ~5 MB committed (was ~8 MB)
- The app opts into the Windows segment heap, which returns freed pages to the OS much better
- The switch popup releases its graphics 4 s after it hides (was 60 s)
- An open window that has drawn nothing for 2 s hands back its bitmap pools and Direct2D caches
- Layer, backdrop and isolation bitmap pools are capped; frames that need more use temporary bitmaps
- Frames without backdrop blur draw straight into the swapchain buffer (no window-sized copy); the swapchain
  uses flip-discard
- Built with `opt-level = "s"`: the exe is 18% smaller with no measurable change in frame time

## 1.1.2 — 2026-12-13

The last pixels of difference from 1.0.

- Page changes cross-fade like 1.0: the new page draws over the old one at whole pixels, not added to it
- The hotkey dialog fades in and out as one piece with its blurred backdrop, and the page behind stays
  untouchable until it has gone
- Hovering an icon (the star, the menu dots) follows its outline, as the browser hit-tests SVG shapes
- Tooltips size and place themselves as in 1.0: long ones wrap at 260 px, and they anchor to where the
  element is drawn, including any animation
- Shadows and focus rings around moving cards keep their exact spread
- Hovered and animating cards, the switch popup's text and the app's opening animation land on the same pixels
  as in 1.0
- The key-combination field drops its focus and stops pulsing straight away when it stops listening
- 1.0's own page had two bugs, now fixed in the reference: closing the hotkey dialog skipped its fade-out, and
  dropping a dragged card replayed its entrance animation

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
