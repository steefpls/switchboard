"""Record the README media from the native app.

Every frame is the real renderer: `switchboard --dev-record` plays a storyboard on its own
virtual clock against the mock backend, so nothing touches your audio devices, mouse or
keyboard. The pointer follows eased, slightly curved, human-paced paths at 60 Hz and frames are
taken at 30 fps. The cursor, click rings and keycast are drawn over the frames afterwards (they
are sprites rendered once from the same SVG and CSS the old recorder used); gifski encodes.

    pip install playwright pillow   # Playwright only renders the overlay sprites and the OSD backdrop
    cargo install gifski
    cargo build --release
    python tools/record/media.py              # everything
    python tools/record/media.py tour osd     # just some
"""

import asyncio
import io
import math
import random
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
EXE = ROOT / "target" / "release" / "switchboard.exe"
MEDIA = ROOT / "docs" / "media"
SHOTS = ROOT / "docs" / "screenshots"
W, H = 940, 640
FPS = 30
STEP = 1 / 60

# ------------------------------------------------------------------ easing


def bezier(x1, y1, x2, y2):
    def f(t):
        if t <= 0 or t >= 1:
            return min(max(t, 0.0), 1.0)
        lo, hi = 0.0, 1.0
        for _ in range(40):
            u = (lo + hi) / 2
            x = 3 * (1 - u) ** 2 * u * x1 + 3 * (1 - u) * u**2 * x2 + u**3
            lo, hi = (u, hi) if x < t else (lo, u)
        u = (lo + hi) / 2
        return 3 * (1 - u) ** 2 * u * y1 + 3 * (1 - u) * u**2 * y2 + u**3

    return f


SPRING = bezier(0.34, 1.56, 0.64, 1)
OUT = bezier(0.16, 1, 0.3, 1)

# ------------------------------------------------------------------ storyboard


class Board:
    """A storyboard: the scene script for --dev-record plus what to draw over each frame."""

    def __init__(self, page="playback", size=None, keycast=False):
        self.lines = [f"page {page}"] if page else []
        if size:
            self.lines.insert(0, f"size {size[0]} {size[1]}")
        self.t, self.steps = 0.0, 0
        self.x, self.y = W * 0.62, H * 0.86
        self.kind, self.down, self.down_t = "default", False, -9.0
        self.frames = []  # (name, x, y, kind, press scale)
        self.rings = []  # (t, x, y)
        self.keys = []  # (t, text or None)
        self.keycast = keycast
        self.cursor = True
        # the renderer has something to draw (after `start`, or after the first `osd`)
        self.live = page is not None

    def start(self):
        self.lines.append("start")
        self.lines.append(f"move {self.x:.2f} {self.y:.2f}")
        self.shoot()

    def shoot(self):
        name = f"f{len(self.frames):05}"
        if self.live:
            self.lines.append(f"shot {name}")
        # the pointer shrinks to .86 on press with a .12s spring, and springs back on release
        k = SPRING(min(1.0, (self.t - self.down_t) / 0.12))
        sc = 1 - 0.14 * k if self.down else 0.86 + 0.14 * k if self.down_t > -9 else 1.0
        self.frames.append((name, self.x, self.y, self.kind, sc))

    def wait(self, sec):
        n = max(1, round(sec / STEP))
        for _ in range(n):
            self.lines.append(f"wait {STEP:.6f}")
            self.t += STEP
            self.steps += 1
            if self.steps % 2 == 0:
                self.shoot()

    def to(self, x, y, dur=None):
        dx, dy = x - self.x, y - self.y
        dist = math.hypot(dx, dy)
        if dist < 1:
            return
        dur = dur or min(0.85, max(0.32, 0.22 + dist / 1500))
        steps = max(4, int(dur * 60))
        bend = random.uniform(-0.07, 0.07) * dist
        nx, ny = -dy / dist, dx / dist
        sx, sy = self.x, self.y
        for i in range(1, steps + 1):
            t = i / steps
            e = 4 * t**3 if t < 0.5 else 1 - (-2 * t + 2) ** 3 / 2
            arc = math.sin(math.pi * e) * bend
            self.x, self.y = sx + dx * e + nx * arc, sy + dy * e + ny * arc
            self.lines.append(f"move {self.x:.2f} {self.y:.2f}")
            self.wait(STEP)
        self.x, self.y = x, y

    def over(self, r, fx=0.5, fy=0.5, dur=None):
        self.to(r[0] + r[2] * fx, r[1] + r[3] * fy, dur)

    def press(self):
        self.lines.append(f"down {self.x:.2f} {self.y:.2f}")
        self.down, self.down_t = True, self.t
        self.rings.append((self.t, self.x, self.y))

    def release(self):
        self.lines.append(f"up {self.x:.2f} {self.y:.2f}")
        self.down, self.down_t = False, self.t

    def click(self, r=None, fx=0.5, fy=0.5, pause=0.1):
        if r is not None:
            self.over(r, fx, fy)
        self.wait(pause)
        self.press()
        self.wait(0.09)
        self.release()

    def drag(self, grip, target, dur=1.1):
        self.over(grip)
        self.kind = "grab"
        self.wait(0.25)
        self.press()
        self.kind = "grabbing"
        self.wait(0.18)
        self.to(target[0] + target[2] * 0.5, target[1] + target[3] * 0.45, dur)
        self.wait(0.35)
        self.release()
        self.kind = "default"

    def key(self, name, phase, held, cast=None):
        self.lines.append(f"key{phase} {name} {held}")
        if self.keycast and cast is not None:
            self.keys.append((self.t, cast))

    def wheel(self, notches):
        self.lines.append(f"wheel {self.x:.2f} {self.y:.2f} {notches}")


def nav_item(page):
    return (10, {"playback": 50, "recording": 90, "hotkeys": 130, "auto": 170, "settings": 210}[page], 192, 38)


CARD = {"Headphones": (242, 145.5, 328, 137), "Speakers": (582, 145.5, 328, 137),
        "Headset Earphone": (242, 294.5, 328, 137), "LG ULTRAGEAR": (582, 294.5, 328, 137)}
CHIP_DISABLED = (703.5, 95.5, 93.1, 30)
PROW = {"Headset Earphone": (260, 311.5, 291, 51.5), "Headphones": (260, 369.0, 291, 51.5),
        "Speakers": (260, 426.5, 291, 51.5)}


def grip_of(r):
    """The 6-dot grip at the left edge of a card (14x28) or a priority row (18x28)."""
    return (r[0], r[1] + 21, 14, 28) if r[3] > 100 else (r[0] + 4, r[1] + (r[3] - 28) / 2, 18, 28)


def go(b, page, wait=1.3):
    b.click(nav_item(page))
    b.wait(wait)


def tour():
    b = Board()
    b.start()
    b.wait(1.4)
    b.over(CARD["Headphones"], 0.55, 0.62)
    b.wait(0.5)
    b.over(CARD["Speakers"], 0.4, 0.55)
    b.wait(0.35)
    b.click(CARD["Speakers"], 0.4, 0.55)
    b.wait(1.2)
    b.click(CHIP_DISABLED)
    b.wait(1.3)
    b.click(CHIP_DISABLED)
    b.wait(1.0)
    go(b, "hotkeys")
    go(b, "auto")
    go(b, "settings", 1.1)
    go(b, "playback", 1.4)
    return b


def reorder():
    b = Board()
    b.start()
    b.wait(1.3)
    b.over(CARD["LG ULTRAGEAR"], 0.5, 0.45)
    b.wait(0.4)
    b.drag(grip_of(CARD["LG ULTRAGEAR"]), CARD["Headphones"], dur=1.0)
    b.wait(1.0)
    go(b, "auto", 1.2)
    b.over(PROW["Speakers"], 0.55, 0.5)
    b.wait(0.3)
    b.drag(grip_of(PROW["Speakers"]), PROW["Headset Earphone"], dur=0.9)
    b.wait(1.4)
    return b


def hotkey():
    b = Board("hotkeys", keycast=True)
    b.start()
    b.wait(1.2)
    b.click((791.5, 111, 118.5, 34))  # Add hotkey
    b.wait(0.9)
    b.to(b.x - 260, b.y + 40, 0.5)
    b.key("ctrl", "down", "ctrl", "Ctrl")
    b.wait(0.12)
    b.key("shift", "down", "ctrl+shift", "Ctrl+Shift")
    b.wait(0.12)
    b.key("h", "down", "ctrl+shift", "Ctrl+Shift+H")
    b.key("h", "up", "ctrl+shift")
    b.wait(0.12)
    b.key("shift", "up", "ctrl")
    b.key("ctrl", "up", "none")
    if b.keycast:
        b.keys.append((b.t, None))
    b.wait(1.0)
    b.over((212, 301.4, 516, 172), 0.5, 0.6)  # the device picker
    b.wheel(0.6)
    b.wait(0.5)
    b.click((216, 435.2 - 60, 508, 51), 0.4)  # Headset Earphone, after the 60px scroll
    b.wait(0.8)
    b.click((629, 563.8, 99, 34))  # Add hotkey
    b.wait(1.6)
    return b


# ------------------------------------------------------------------ overlays

SPRITE_HTML = """<html><body style="margin:0;background:transparent">
<div id="s" style="display:inline-block;padding:6px;filter:drop-shadow(0 2px 3px rgba(0,0,0,.35))">%s</div>
</body></html>"""
SVG = '<svg width="{w}" height="{w}" viewBox="0 0 32 32">{inner}</svg>'
HAND_OPEN = '<path d="M14 15V6a2 2 0 0 1 4 0v8m0-1V9a2 2 0 0 1 4 0v6m0-3a2 2 0 0 1 4 0v6a8 8 0 0 1-8 8h-2.2a7 7 0 0 1-5.2-2.3l-4.4-4.9a2 2 0 0 1 2.9-2.8L14 20V10a2 2 0 0 0-4 0"/>'
HAND_SHUT = '<path d="M10 14v-2a2 2 0 0 1 4 0v1m0-1v-1a2 2 0 0 1 4 0v2m0-1a2 2 0 0 1 4 0v2m0 0a2 2 0 0 1 4 0v5a8 8 0 0 1-8 8h-2.2a7 7 0 0 1-5.2-2.3L7.2 20.4a2 2 0 0 1 2.9-2.8L12 19.5V15"/>'
HAND = '<g fill="#fff" stroke="#111" stroke-width="1.6" stroke-linejoin="round" stroke-linecap="round" transform="translate(-2 -1)">{}</g>'
CURSORS = {
    "default": ('<path d="M5 3.5v20.2l5.1-4.8 3.3 7.6 3.6-1.6-3.2-7.4H21z" fill="#fff" stroke="#111" stroke-width="1.5" stroke-linejoin="round"/>', 5, 3.5),
    "grab": (HAND.format(HAND_OPEN), 14, 10),
    "grabbing": (HAND.format(HAND_SHUT), 14, 12),
}
KEYS_CSS = """#k{display:inline-flex;gap:6px;align-items:center;padding:8px 10px;border-radius:14px;background:rgba(18,18,24,.82);
box-shadow:0 0 0 1px rgba(255,255,255,.1),0 12px 32px rgba(0,0,0,.45);font:600 13px "Segoe UI Variable Text","Segoe UI",sans-serif;color:#fff;margin:40px}
#k kbd{font:inherit;min-width:14px;text-align:center;padding:4px 9px;border-radius:7px;background:linear-gradient(#3a3a46,#2c2c36);
box-shadow:inset 0 -2px 0 rgba(0,0,0,.35),0 0 0 1px rgba(255,255,255,.08)}#k i{font-style:normal;opacity:.45}"""


async def render_sprites(scales, casts):
    """Cursor sprites (per kind and press scale) and keycast pills, as RGBA images."""
    from playwright.async_api import async_playwright

    out = {}
    async with async_playwright() as p:
        b = await p.chromium.launch(headless=True, args=["--force-color-profile=srgb"])
        page = await b.new_page(viewport={"width": 400, "height": 200}, device_scale_factor=1)
        for kind, (inner, hx, hy) in CURSORS.items():
            for sc in scales:
                # scaled about (6, 4) of the sprite, as `transform-origin: 6px 4px` did
                w = 32
                svg = SVG.format(w=w, inner=f'<g transform="translate({6 - 6 * sc} {4 - 4 * sc}) scale({sc})">{inner}</g>')
                await page.set_content(SPRITE_HTML % svg)
                png = await page.locator("#s").screenshot(omit_background=True)
                out[(kind, sc)] = (Image.open(io.BytesIO(png)).convert("RGBA"), hx + 6, hy + 6)
        for text in casts:
            parts = text.split("+")
            html = "".join(("<i>+</i>" if i else "") + f"<kbd>{k}</kbd>" for i, k in enumerate(parts))
            await page.set_content(f'<html><style>{KEYS_CSS}</style><body style="margin:0;background:transparent"><div id="k">{html}</div></body></html>')
            # with its 40px margin, so the shadow comes along
            box = await page.locator("#k").bounding_box()
            full = await page.screenshot(omit_background=True, clip={"x": box["x"] - 40, "y": box["y"] - 40, "width": box["width"] + 80, "height": box["height"] + 80})
            out[("keys", text)] = Image.open(io.BytesIO(full)).convert("RGBA")
        await b.close()
    return out


def ring(t):
    """The click ring at age t: 34px, scale .3 -> 1.25 and fading, .55s out."""
    if t < 0 or t >= 0.55:
        return None
    k = OUT(t / 0.55)
    sc, op = 0.3 + 0.95 * k, 1 - k
    S = 4
    d = 34 * sc * S
    size = int(d + 8 * S)
    im = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    dr = ImageDraw.Draw(im)
    c = size / 2
    dr.ellipse((c - d / 2, c - d / 2, c + d / 2, c + d / 2), fill=(124, 108, 255, int(255 * 0.16 * op)),
               outline=(156, 145, 255, int(255 * 0.9 * op)), width=max(1, int(2 * sc * S)))
    return im.resize((size // S, size // S), Image.LANCZOS)


def compose(b, src: Path, dst: Path, sprites, frame_border=True):
    for i, (name, x, y, kind, sc) in enumerate(b.frames):
        t = i / FPS
        im = Image.open(src / f"{name}.png").convert("RGBA")
        for (rt, rx, ry) in b.rings:
            r = ring(t - rt)
            if r:
                im.alpha_composite(r, (int(round(rx - r.width / 2)), int(round(ry - r.height / 2))))
        if b.cursor:
            sp, hx, hy = sprites[(kind, round(sc, 2))]
            im.alpha_composite(sp, (int(round(x - hx)), int(round(y - hy))))
        # keycast (#__keys): fixed, centred, bottom 22px; shows with a .35s spring from
        # translateY(14px) scale(.94) and a .25s fade, hides the same way .9s after the keys go up
        past = [(kt, tx) for kt, tx in b.keys if kt <= t]
        shown = [kt for kt, tx in past if tx is not None]
        if shown:
            text = [tx for kt, tx in past if tx is not None][-1]
            on_t = shown[0]
            off = [kt + 0.9 for kt, tx in past if tx is None]
            if off and t >= off[-1]:
                a = t - off[-1]
                k, op = 1 - SPRING(min(1.0, a / 0.35)), 1 - min(1.0, a / 0.25)
            else:
                a = t - on_t
                k, op = SPRING(min(1.0, a / 0.35)), min(1.0, a / 0.25)
            if op > 0.01:
                pill = sprites[("keys", text)]
                s2, ty = 0.94 + 0.06 * k, 14 * (1 - k)
                pw, ph = max(1, round(pill.width * s2)), max(1, round(pill.height * s2))
                p2 = pill.resize((pw, ph), Image.LANCZOS)
                if op < 1:
                    p2.putalpha(p2.getchannel("A").point(lambda v: int(v * op)))
                cy = H - 22 - (pill.height - 80) / 2 + ty
                im.alpha_composite(p2, (round(W / 2 - pw / 2), round(cy - ph / 2)))
        if frame_border:
            d = ImageDraw.Draw(im, "RGBA")
            d.rectangle((0, 0, im.width - 1, im.height - 1), outline=(255, 255, 255, 26))
        im.convert("RGB").save(dst / f"{i:05}.png")


def gif(frames_dir: Path, out: Path, width: int, quality=92):
    names = sorted(str(p) for p in frames_dir.glob("*.png"))
    out.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(["gifski", "--fps", str(FPS), "--quality", str(quality), "--width", str(width), "-o", str(out), *names],
                   check=True, capture_output=True)
    print(f"  {out.relative_to(ROOT)}  {out.stat().st_size / 1e6:.1f} MB, {len(names) / FPS:.1f}s")


def run_board(b, tmp: Path):
    scene = tmp / "scene.txt"
    scene.write_text("\n".join(b.lines) + "\n", encoding="utf-8")
    raw = tmp / "raw"
    subprocess.run([str(EXE), "--dev-record", str(scene), str(raw)], check=True, capture_output=True)
    return raw


def record(name, make):
    random.seed(7)
    b = make()
    tmp = Path(tempfile.mkdtemp(prefix=f"sb-{name}-"))
    try:
        raw = run_board(b, tmp)
        scales = sorted({round(f[4], 2) for f in b.frames})
        casts = sorted({k[1] for k in b.keys if k[1]})
        sprites = asyncio.run(render_sprites(scales, casts))
        out = tmp / "out"
        out.mkdir()
        compose(b, raw, out, sprites)
        gif(out, MEDIA / f"{name}.gif", W)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


# ------------------------------------------------------------------ the OSD over a desktop


async def osd_backdrop(times, n):
    """The decorative desktop of scene.html (wallpaper, taskbar, keycast), without its OSD
    iframe, one frame per 1/30 s on a paused clock."""
    import functools
    import http.server
    import threading

    from playwright.async_api import async_playwright

    class Q(http.server.SimpleHTTPRequestHandler):
        def log_message(self, *a):
            pass

    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Q, directory=str(ROOT)))
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{srv.server_address[1]}"
    frames = []
    async with async_playwright() as p:
        b = await p.chromium.launch(headless=True, args=["--force-color-profile=srgb", "--font-render-hinting=none"])
        page = await b.new_page(viewport={"width": 720, "height": 300}, device_scale_factor=1)
        await page.clock.install(time=0)
        await page.clock.pause_at(1000)
        await page.goto(f"{base}/tools/record/scene.html")
        await page.add_style_tag(content="#osd{display:none}")
        await page.clock.run_for(600)
        pending = sorted(times)
        for i in range(n):
            t = i / FPS
            while pending and pending[0][0] <= t:
                _, combo = pending.pop(0)
                await page.evaluate("(k) => { const o = document.getElementById('osd'); o.contentWindow.__mock = {emit(){}}; window.press(k, {}); }", combo)
            frames.append(await page.screenshot())
            await page.clock.run_for(int(1000 / FPS))
        await b.close()
    srv.shutdown()
    return frames


def osd():
    steps = [
        (["Ctrl", "Alt", "2"], "0 speakers Speakers (Realtek(R) Audio) | Default output + communications"),
        (["Ctrl", "Alt", "1"], "0 headphones Headphones (Scarlett 2i2 USB) | Default output + communications"),
        (["Ctrl", "Alt", "M"], "1 muted Muted | Microphone (Scarlett 2i2 USB)"),
    ]
    b = Board(page=None, size=(420, 120))
    b.cursor = False
    b.wait(0.7)
    times = []
    for combo, args in steps:
        times.append((b.t, combo))
        b.wait(0.12)  # scene.html shows the OSD 120 ms after the keys
        b.lines.append(f"osd {args}")
        b.live = True
        b.wait(2.45 - 0.12)
    b.wait(0.4)
    tmp = Path(tempfile.mkdtemp(prefix="sb-osd-"))
    try:
        raw = run_board(b, tmp)
        backs = asyncio.run(osd_backdrop(times, len(b.frames)))
        out = tmp / "out"
        out.mkdir()
        for i, (name, *_rest) in enumerate(b.frames):
            bg = Image.open(io.BytesIO(backs[i])).convert("RGBA")
            f = raw / f"{name}.png"
            if f.exists():
                bg.alpha_composite(Image.open(f).convert("RGBA"), (150, 300 - 52 - 120))
            bg.convert("RGB").save(out / f"{i:05}.png")
        gif(out, MEDIA / "osd.gif", 720)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


# ------------------------------------------------------------------ screenshots


def screenshots():
    def shot(name, page, extra=()):
        tmp = Path(tempfile.mkdtemp(prefix="sb-shot-"))
        try:
            lines = [f"page {page}", "start", "move 900 600", "wait 1.5", *extra, "shot s"]
            (tmp / "scene.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
            subprocess.run([str(EXE), "--dev-record", str(tmp / "scene.txt"), str(tmp / "raw")], check=True, capture_output=True)
            SHOTS.mkdir(parents=True, exist_ok=True)
            Image.open(tmp / "raw" / "s.png").convert("RGB").save(SHOTS / f"{name}.png")
            print(f"  docs/screenshots/{name}.png")
        finally:
            shutil.rmtree(tmp, ignore_errors=True)

    shot("output", "playback")
    shot("input", "recording")
    shot("hotkeys", "hotkeys")
    shot("editor", "hotkeys", ["click 850 128", "wait 0.5", "keydown ctrl ctrl", "keydown shift ctrl+shift",
                               "keydown h ctrl+shift", "keyup h ctrl+shift", "keyup shift ctrl", "keyup ctrl none",
                               "click 470 349", "move 900 600", "wait 0.9"])
    shot("auto", "auto")
    shot("settings", "settings")


SCENES = {"tour": lambda: record("tour", tour), "reorder": lambda: record("reorder", reorder),
          "hotkey": lambda: record("hotkey", hotkey), "osd": osd, "screenshots": screenshots}

if __name__ == "__main__":
    if not EXE.exists():
        sys.exit("build first: cargo build --release")
    for n in sys.argv[1:] or SCENES:
        print(n)
        SCENES[n]()
