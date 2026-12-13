<div align="center">

<img src="icons/icon.png" width="96" alt="Switchboard icon">

# Switchboard

**A fast, good-looking audio device switcher for Windows, with hotkeys that never break.**

Switch your speakers, headphones and microphones from a hotkey, the tray, or a sleek native window.
Written in Rust and drawn natively with Direct2D: a single 5 MB exe with no WebView, using ~3 MB of RAM in the tray.

[Download](https://github.com/steefpls/switchboard/releases/latest) ·
[Features](#features) ·
[Why another switcher?](#why-another-switcher) ·
[Build from source](#build-from-source)

<img src="docs/media/tour.gif" width="760" alt="Switching devices and moving between pages in Switchboard">

</div>

## Why another switcher?

Most switchers save a hotkey against the device's Windows **endpoint ID**. Windows hands out a new ID when a
device is reinstalled, plugged into a different USB port, or sometimes just power-cycled. Your hotkey then points
at a device that no longer exists, and you are back in the settings rebinding everything.

Switchboard remembers *what* a device is (its name and hardware) as well as its ID. Each time it needs a
device, it looks among the ones connected right now and quietly updates the stored ID when Windows has changed it.
Hotkeys, favourites and priorities survive replugging, new ports, driver updates and reboots.

## Features

- **Instant switching.** Click a device to make it the default. Optionally switch the communications device
  (Discord, Teams, Zoom) at the same time.
- **Global hotkeys** that can:
  - switch to a specific device
  - cycle through your favourites (or every connected device)
  - mute or unmute the current output or microphone
- **Auto-switch priority.** Rank your devices. When a better one connects (your headset turns on), Switchboard
  switches to it. When the current one disconnects, it falls back to the next best. No more Windows picking your
  monitor's speakers.
- **Live everything.** Devices appear and disappear the moment you plug them in, with no refresh button.
  Per-device volume, mute and smooth level meters.
- **On-screen display.** A small popup confirms each hotkey switch on the monitor your mouse is on. It never
  steals focus and stays hidden while a fullscreen game is running.
- **Tray icon** that shows the current output (and when it's muted), with a one-click switching menu.
  Middle-click it to step through your favourite outputs; scroll over it to change the volume.
- **Drag to reorder.** Grab the ⠿ handle to arrange device cards, hotkeys and auto-switch priorities. The order
  carries over to the tray menu and to cycling. Arrow keys work on the handle too.
- **Compact window.** Settings → Appearance → Window → Compact swaps the sidebar and pages for a narrow quick-switch list: Output and
  Input, one row per device with its volume and mute. Each mode remembers its own position.
- **Favourites**, enabling and disabling devices, and a shortcut to the classic Sound panel.
- **Imports your Audio Switcher hotkeys** on first run.
- Dark and light themes that follow Windows, with your accent colour. Animations respect *Reduce motion*.

### Hotkeys in seconds

Press a combination, pick a device, done. Hotkeys match devices by name, so they keep working through replugs.

<p align="center"><img src="docs/media/hotkey.gif" width="760" alt="Recording a new hotkey"></p>

### Arrange everything

Drag cards, hotkeys and priority lists into the order you want. Everything else slides out of the way.

<p align="center"><img src="docs/media/reorder.gif" width="760" alt="Dragging device cards and auto-switch priorities"></p>

### A popup that stays out of the way

Each hotkey switch is confirmed on the monitor your mouse is on, without taking focus from what you're doing.

<p align="center"><img src="docs/media/osd.gif" width="560" alt="On-screen display confirming a switch"></p>

### Screenshots

<table>
<tr>
<td><img src="docs/screenshots/output.png" alt="Output devices"></td>
<td><img src="docs/screenshots/input.png" alt="Input devices"></td>
</tr>
<tr>
<td><img src="docs/screenshots/hotkeys.png" alt="Hotkeys page"></td>
<td><img src="docs/screenshots/editor.png" alt="Hotkey editor"></td>
</tr>
<tr>
<td><img src="docs/screenshots/auto.png" alt="Auto-switch priority"></td>
<td><img src="docs/screenshots/settings.png" alt="Settings"></td>
</tr>
</table>

## Built to be robust

| Situation | What Switchboard does |
|---|---|
| Windows gives a device a new ID (replug, new port, driver reinstall) | Finds it again by name and hardware, and updates the saved ID |
| A hotkey's device is unplugged | Shows "Not connected" and works again as soon as the device returns |
| Another app already owns a shortcut | Shows the conflict on that hotkey instead of failing silently |
| Recording a shortcut that's already bound | Pauses all hotkeys while you record |
| Plugging in a USB interface fires dozens of Windows events | Waits until the burst is over, then refreshes once |
| A device notification is missed | Rescans every 15 s, and re-checks before any switch |
| The Windows audio service restarts | Rebuilds its connection to the service, retrying with backoff |
| Explorer restarts | Puts the tray icon back |
| A fullscreen game is running | Doesn't show the popup, so the game isn't minimised |
| The settings file is corrupted | Moves the broken file aside and starts fresh. Saves are atomic, with a `.bak` copy |
| The exe is moved or updated | Points the autostart entry at the current exe again |
| Launched twice | Opens the existing window instead of starting a second copy |
| Taskbar switches between light and dark | Redraws the tray icon in the right colour |

## Lightweight

Since 1.1 the whole UI is drawn natively (Direct2D, DirectWrite and DirectComposition, laid out with
[taffy](https://github.com/DioxusLabs/taffy)). There is no browser engine and no runtime to install.

The window runs in its own process. The part that stays in the tray (hotkeys, tray icon, device listener,
auto-switch, the switch popup) never loads the window's graphics; opening the window starts a second copy of the
exe, and closing it ends that copy, so every byte the window used goes back to Windows. Measured on Windows 11
(release build, AMD Radeon RX 7900 XTX):

| State | Private memory | CPU |
|---|---|---|
| In the tray, window never opened | **2.9 MB** | idle |
| In the tray, after the window was opened and closed | **3.0 MB** | idle |
| Window open, nothing playing | 3.3 MB + ~125 MB for the window* | idle between frames |

\* Most of the window's memory is the graphics driver's own (Direct3D, here AMD's), loaded into the window's
process. 1.0 needed ~180 MB here (WebView2). Opening the window takes about 0.14 s.

The window only renders while something is animating and is paced to the display, so a still window costs no CPU.
Level meters only send updates when a level actually changes, so a silent system costs nothing.

## Install

Download **`Switchboard_x.y.z_x64-setup.exe`** from the [latest release](https://github.com/steefpls/switchboard/releases/latest)
and run it. It installs for your user only (no admin prompt), adds a Start menu entry and starts with Windows.

Installing 1.1 over 1.0 upgrades it in place and keeps your settings.

To remove it, use **Settings → Apps → Installed apps → Switchboard → Uninstall**. The uninstaller also removes the
autostart entry. Tick *Settings, hotkeys and logs* to remove your settings as well.

Prefer no installer? Each release also has a portable `Switchboard.exe` you can run from anywhere.

Requirements: Windows 10 or 11 (64-bit). Nothing else: no WebView2 or other runtime.

Settings live in `%APPDATA%\Switchboard\config.json`, next to a small log file.

## Using it

- **Left-click** a device card to make it the default. Click **⋯** (or right-click) for more: communications
  only, add a hotkey, add to auto-switch, disable.
- **★** marks a favourite. Favourites fill the tray menu and are what cycle hotkeys step through.
- **Tray:** left-click opens the window (or cycles outputs; you choose). Right-click opens the quick menu.
  Middle-click switches to the next favourite output, and the scroll wheel changes the volume (both can be
  turned off in Settings).
- **Hotkeys → Add hotkey**, press your combination, pick what it does. Use **Test** to try it before saving.
- `Ctrl+1` to `Ctrl+5` switch pages.

## Build from source

You need the Rust stable toolchain (MSVC). There is no Node or npm step.

```powershell
git clone https://github.com/steefpls/switchboard
cd switchboard
cargo build --release
.\target\release\switchboard.exe
```

`SWITCHBOARD_PAGE=hotkeys` (or `recording`, `auto`, `settings`) opens straight to a page.

To build the installer as well, install [NSIS](https://nsis.sourceforge.io) and run:

```powershell
makensis /DVERSION=1.1.3 installer\switchboard.nsi   # writes dist\Switchboard_1.1.3_x64-setup.exe
```

### The reference design and the parity check

`ui/` holds the original HTML/CSS/JS interface from 1.0. It is no longer shipped: it is the design reference that
the native UI reproduces, animation for animation. `tools/record/compare.py` keeps the two honest. It plays the
same scripted scene (clicks, hovers, drags, key presses, waits) through both, on a virtual clock and a mocked
backend, and diffs the frames:

```powershell
pip install playwright pillow
python tools/record/compare.py tools/record/scenes/modal.txt   # writes web | native | difference sheets to target\cmp
```

The native side runs as `switchboard --dev-record <scene> <out-dir>`, which renders offscreen and never touches
your audio devices, mouse or keyboard. The 24 scenes in `tools/record/scenes` (146 frames) cover every page, hover,
press, toggle, drag and drop, menu, dialog, toast, tooltip, notice, empty state, scroll and the switch popup.
Two numbers come out per frame: the share of pixels that differ by more than 24 levels (0.48% on average, most of
it glyph anti-aliasing: DirectWrite and Skia rasterise text a little differently), and the same count after a
1.2 px blur of both, which washes that out and leaves anything misplaced, mistimed or miscoloured (0.34% on
average, median 0.31%, no frame above 1.5%). `--noise` renders the reference twice to show how much of a
difference is the browser's own jitter. Chromium starts a page change's view transition on its next rendering
frame, a few milliseconds after the click depending on the run, so the comparison pins those animations to one
frame after the click.

The GIFs and screenshots in this README are the native app, recorded by `tools/record/media.py`: the same
offscreen player on a virtual clock, with a drawn cursor and eased, human-paced pointer motion.

## How it works

```
src/
  audio.rs    Core Audio engine on its own MTA thread: enumeration, IMMNotificationClient,
              IPolicyConfig (set default / enable), volume & peak meters. Debounced, self-healing.
  resolve.rs  Finding a remembered device among connected ones (id → name → hardware)
  hotkeys.rs  RegisterHotKey on a dedicated message-loop thread, per-hotkey error reporting
  ctl.rs      Controller: config + device state, auto-switch, hotkey actions, OSD, UI state
  tray.rs     Tray icon (rendered from SVG to match the taskbar theme) and menu
  wheel.rs    Scroll-over-the-tray-icon volume (a mouse hook installed only while the pointer is on the icon)
  uiproc.rs   Starting, showing and supervising the window's process
  ipc.rs      The pipe protocol between the tray process and the window's process
  win.rs      Win32 windows: the borderless main window, the non-activating OSD, the message loop
  osd.rs      The switch popup's drawing and timeline
  config.rs   Settings, atomic saves, Audio Switcher import
  gui/
    gfx.rs    Direct2D / DirectComposition renderer (pixel-snapped like Chromium, backdrop blur, shadows)
    text.rs   DirectWrite layout with Chromium's line metrics
    ui.rs     Retained element tree on taffy: hover, press, focus, scrolling, transitions, FLIP moves
    anim.rs   Tweens, CSS cubic-béziers, springs and keyframes
    app.rs, pages*.rs, logic.rs   The app itself: state, every page, menus, the hotkey editor
    compact.rs                    The compact quick-switch window
  record.rs   Offscreen scene player used by the parity check
ui/           The 1.0 HTML/CSS/JS interface, kept as the design reference
installer/    NSIS script and artwork
tools/record/ Parity check (compare.py, scenes/) and the README media recorder (media.py)
```

Setting the default device uses the undocumented `IPolicyConfig` COM interface, the same one every Windows audio
switcher (and the Sound control panel) relies on. There is no supported public API for it.

## Privacy

Switchboard makes no network requests: no telemetry, update pings or accounts. It reads and writes only its own
settings file and the per-user autostart registry entry.

## License

[MIT](LICENSE)
