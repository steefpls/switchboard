"""Record the README media from the real UI.

Runs ui/ in headless Microsoft Edge against a mocked backend (mock.js): no audio devices change,
nothing touches your mouse or keyboard. Input is driven inside the browser with eased, human-paced
motion and a drawn cursor. Frames come from the DevTools screencast, are resampled to a constant
frame rate, and are encoded with gifski.

    pip install playwright        # uses the installed Edge, no browser download
    cargo install gifski
    python tools/record/record.py            # everything
    python tools/record/record.py tour osd   # just some
"""

import asyncio
import base64
import functools
import http.server
import math
import random
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

from playwright.async_api import async_playwright

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
MEDIA = ROOT / "docs" / "media"
SHOTS = ROOT / "docs" / "screenshots"
W, H = 940, 640
FPS = 30
random.seed(7)

FRAME_CSS = """
#__frame { position: fixed; inset: 0; z-index: 2147483640; pointer-events: none;
  box-shadow: inset 0 0 0 1px rgba(255,255,255,.10); }
"""


def serve():
    class Quiet(http.server.SimpleHTTPRequestHandler):
        def log_message(self, *a):
            pass

    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=str(ROOT)))
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{srv.server_address[1]}"


class Recorder:
    """Collects screencast frames with their timestamps."""

    def __init__(self, cdp):
        self.cdp, self.frames, self.end = cdp, [], 0.0
        cdp.on("Page.screencastFrame", self._frame)

    def _frame(self, p):
        self.frames.append((p["metadata"]["timestamp"], base64.b64decode(p["data"])))
        asyncio.ensure_future(self.cdp.send("Page.screencastFrameAck", {"sessionId": p["sessionId"]}))

    async def start(self):
        await self.cdp.send("Page.startScreencast", {"format": "png", "everyNthFrame": 1})

    async def stop(self):
        self.end = time.time()
        await self.cdp.send("Page.stopScreencast")

    def encode(self, out: Path, width: int, skip: float = 0.0, quality: int = 92):
        if not self.frames:
            raise RuntimeError("no frames captured")
        t0 = self.frames[0][0] + skip
        n = int((self.end - t0) * FPS)
        tmp = Path(tempfile.mkdtemp(prefix="sbrec-"))
        try:
            names, j, last = [], 0, None
            for i in range(n):
                t = t0 + i / FPS
                while j + 1 < len(self.frames) and self.frames[j + 1][0] <= t:
                    j += 1
                if j != last:
                    (tmp / f"{j:05}.png").write_bytes(self.frames[j][1])
                    last = j
                names.append(str(tmp / f"{j:05}.png"))
            out.parent.mkdir(parents=True, exist_ok=True)
            subprocess.run(
                ["gifski", "--fps", str(FPS), "--quality", str(quality), "--width", str(width), "-o", str(out), *names],
                check=True, capture_output=True,
            )
        finally:
            shutil.rmtree(tmp, ignore_errors=True)
        print(f"  {out.relative_to(ROOT)}  {out.stat().st_size / 1e6:.1f} MB, {n / FPS:.1f}s, "
              f"{len(self.frames)} source frames")


class Mouse:
    """Human-paced pointer: eased, slightly curved paths at ~60 Hz."""

    def __init__(self, page, x=W * 0.62, y=H * 0.86):
        self.page, self.x, self.y = page, x, y

    async def park(self):
        await self.page.mouse.move(self.x, self.y)

    async def to(self, x, y, dur=None):
        dx, dy = x - self.x, y - self.y
        dist = math.hypot(dx, dy)
        if dist < 1:
            return
        dur = dur or min(0.85, max(0.32, 0.22 + dist / 1500))
        steps = max(4, int(dur * 60))
        bend = random.uniform(-0.07, 0.07) * dist
        nx, ny = (-dy / dist, dx / dist)
        sx, sy = self.x, self.y
        for i in range(1, steps + 1):
            t = i / steps
            e = 4 * t**3 if t < 0.5 else 1 - (-2 * t + 2) ** 3 / 2
            arc = math.sin(math.pi * e) * bend
            await self.page.mouse.move(sx + dx * e + nx * arc, sy + dy * e + ny * arc)
            await asyncio.sleep(dur / steps)
        self.x, self.y = x, y

    async def box(self, target):
        loc = self.page.locator(target) if isinstance(target, str) else target
        b = await loc.first.bounding_box()
        if not b:
            raise RuntimeError(f"not visible: {target}")
        return b

    async def over(self, target, fx=0.5, fy=0.5, dur=None):
        b = await self.box(target)
        await self.to(b["x"] + b["width"] * fx, b["y"] + b["height"] * fy, dur)

    async def click(self, target=None, fx=0.5, fy=0.5, pause=0.1):
        if target is not None:
            await self.over(target, fx, fy)
        await asyncio.sleep(pause)
        await self.page.mouse.down()
        await asyncio.sleep(0.09)
        await self.page.mouse.up()

    async def drag(self, grip, to_y=None, to_x=None, target=None, dur=1.1):
        await self.over(grip)
        await asyncio.sleep(0.25)
        await self.page.mouse.down()
        await asyncio.sleep(0.18)
        if target is not None:
            b = await self.box(target)
            to_x, to_y = b["x"] + b["width"] * 0.5, b["y"] + b["height"] * 0.45
        await self.to(self.x if to_x is None else to_x, self.y if to_y is None else to_y, dur)
        await asyncio.sleep(0.35)
        await self.page.mouse.up()


def card(page, name):
    return page.locator(".card").filter(has=page.locator(".dev-name", has_text=re.compile(f"^{re.escape(name)}$")))


def prow(page, name):
    return page.locator(".prow").filter(has=page.locator("b", has_text=re.compile(f"^{re.escape(name)}$")))


async def open_app(ctx, base, rec_hash="playback", width=W, height=H, keycast=False):
    page = await ctx.new_page()
    await page.set_viewport_size({"width": width, "height": height})
    await page.add_init_script(f"window.__recording = true; window.__keycast = {str(keycast).lower()};")
    await page.add_init_script(path=str(HERE / "mock.js"))
    cdp = await ctx.new_cdp_session(page)
    await page.set_content('<html style="background:#131318"></html>')
    rec = Recorder(cdp)
    await rec.start()
    await page.goto(f"{base}/ui/index.html#{rec_hash}")
    await page.add_style_tag(content=FRAME_CSS)
    await page.evaluate("document.body.insertAdjacentHTML('beforeend', '<div id=\"__frame\"></div>')")
    m = Mouse(page)
    await m.park()
    return page, rec, m


async def nav(m, page_name, wait=1.3):
    await m.click(f'.nav-item[data-page="{page_name}"]')
    await asyncio.sleep(wait)


# ---------------------------------------------------------------- scenes

async def tour(ctx, base):
    page, rec, m = await open_app(ctx, base)
    await asyncio.sleep(1.4)
    await m.over(card(page, "Headphones"), 0.55, 0.62)
    await asyncio.sleep(0.5)
    await m.over(card(page, "Speakers"), 0.4, 0.55)
    await asyncio.sleep(0.35)
    await m.click(card(page, "Speakers"), 0.4, 0.55)
    await asyncio.sleep(1.2)
    await m.click('.chip[data-filter="show_disabled"]')
    await asyncio.sleep(1.3)
    await m.click('.chip[data-filter="show_disabled"]')
    await asyncio.sleep(1.0)
    await nav(m, "hotkeys")
    await nav(m, "auto")
    await nav(m, "settings", 1.1)
    await nav(m, "playback", 1.4)
    await rec.stop()
    rec.encode(MEDIA / "tour.gif", W, skip=0.05)
    await page.close()


async def reorder(ctx, base):
    page, rec, m = await open_app(ctx, base)
    await asyncio.sleep(1.3)
    await m.over(card(page, "LG ULTRAGEAR"), 0.5, 0.45)
    await asyncio.sleep(0.4)
    await m.drag(card(page, "LG ULTRAGEAR").locator(".grip"), target=card(page, "Headphones"), dur=1.0)
    await asyncio.sleep(1.0)
    await nav(m, "auto", 1.2)
    await m.over(prow(page, "Speakers"), 0.55, 0.5)
    await asyncio.sleep(0.3)
    await m.drag(prow(page, "Speakers").locator(".grip"), target=prow(page, "Headset Earphone"), dur=0.9)
    await asyncio.sleep(1.4)
    await rec.stop()
    rec.encode(MEDIA / "reorder.gif", W, skip=0.05)
    await page.close()


async def hotkey(ctx, base):
    page, rec, m = await open_app(ctx, base, "hotkeys", keycast=True)
    await asyncio.sleep(1.2)
    await m.click("#add-hk")
    await asyncio.sleep(0.9)
    await m.to(m.x - 260, m.y + 40, 0.5)
    for k in ("Control", "Shift"):
        await page.keyboard.down(k)
        await asyncio.sleep(0.12)
    await page.keyboard.press("KeyH")
    await asyncio.sleep(0.12)
    for k in ("Shift", "Control"):
        await page.keyboard.up(k)
    await asyncio.sleep(1.0)
    await m.over(".picker", 0.5, 0.6)
    await page.mouse.wheel(0, 60)
    await asyncio.sleep(0.5)
    pick = page.locator(".pick").filter(has_text="Headset Earphone")
    await m.click(pick, 0.4)
    await asyncio.sleep(0.8)
    await m.click("#hk-save")
    await asyncio.sleep(1.6)
    await rec.stop()
    rec.encode(MEDIA / "hotkey.gif", W, skip=0.05)
    await page.close()


async def osd(ctx, base):
    page = await ctx.new_page()
    await page.set_viewport_size({"width": 720, "height": 300})
    await page.add_init_script("window.__recording = true;")
    await page.add_init_script(path=str(HERE / "mock.js"))
    cdp = await ctx.new_cdp_session(page)
    await page.goto(f"{base}/tools/record/scene.html")
    await page.wait_for_function("window.sceneReady === true")
    rec = Recorder(cdp)
    await rec.start()
    await asyncio.sleep(0.7)
    steps = [
        (["Ctrl", "Alt", "2"], {"icon": "speakers", "title": "Speakers (Realtek(R) Audio)", "subtitle": "Default output + communications", "warn": False}),
        (["Ctrl", "Alt", "1"], {"icon": "headphones", "title": "Headphones (Scarlett 2i2 USB)", "subtitle": "Default output + communications", "warn": False}),
        (["Ctrl", "Alt", "M"], {"icon": "muted", "title": "Muted", "subtitle": "Microphone (Scarlett 2i2 USB)", "warn": True}),
    ]
    for keys, payload in steps:
        await page.evaluate("([k, p]) => window.press(k, p)", [keys, payload])
        await asyncio.sleep(2.45)
    await asyncio.sleep(0.4)
    await rec.stop()
    rec.encode(MEDIA / "osd.gif", 720)
    await page.close()


async def screenshots(ctx, base):
    async def shot(name, hash_, prep=None):
        page, rec, m = await open_app(ctx, base, hash_)
        await page.evaluate("document.getElementById('__cur') && (document.getElementById('__cur').style.opacity = 0)")
        await asyncio.sleep(1.5)
        if prep:
            await prep(page, m)
        await rec.stop()
        SHOTS.mkdir(parents=True, exist_ok=True)
        await page.screenshot(path=str(SHOTS / f"{name}.png"))
        print(f"  docs/screenshots/{name}.png")
        await page.close()

    async def editor(page, m):
        await page.click("#add-hk")
        await asyncio.sleep(0.5)
        await page.keyboard.down("Control")
        await page.keyboard.down("Shift")
        await page.keyboard.press("KeyH")
        await page.keyboard.up("Shift")
        await page.keyboard.up("Control")
        await page.locator(".pick").filter(has_text="Headphones").first.click()
        await asyncio.sleep(0.9)

    await shot("output", "playback")
    await shot("input", "recording")
    await shot("hotkeys", "hotkeys")
    await shot("editor", "hotkeys", editor)
    await shot("auto", "auto")
    await shot("settings", "settings")


SCENES = {"tour": tour, "reorder": reorder, "hotkey": hotkey, "osd": osd, "screenshots": screenshots}


async def main(names):
    base = serve()
    async with async_playwright() as p:
        browser = await p.chromium.launch(channel="msedge", headless=True, args=["--force-color-profile=srgb", "--font-render-hinting=none"])
        ctx = await browser.new_context(viewport={"width": W, "height": H}, device_scale_factor=1, color_scheme="dark", reduced_motion="no-preference")
        for n in names or SCENES:
            print(n)
            await SCENES[n](ctx, base)
        await browser.close()


if __name__ == "__main__":
    asyncio.run(main(sys.argv[1:]))
