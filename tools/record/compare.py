"""Run a scene script (tools/record/scenes/*.txt) against the web UI and the native UI and
write both sets of frames plus a side-by-side diff for each `shot`.

The web UI runs in headless Chromium against mock.js on a virtual clock: timers, Date and
requestAnimationFrame are faked (Playwright clock), and every CSS animation/transition/WAAPI
animation is paused the moment it appears and then seeked to the scene's virtual time, so
frames are exact regardless of how fast the machine is. The native UI runs the same script
via `switchboard --dev-record` on its own virtual clock.

    python tools/record/compare.py tools/record/scenes/static.txt
"""

import asyncio, json
import functools
import http.server
import subprocess
import sys
import threading
from pathlib import Path

from PIL import Image, ImageChops, ImageFilter
from playwright.async_api import async_playwright

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
EXE = ROOT / "target" / "debug" / "switchboard.exe"
STEP = 4  # ms per virtual clock step on the web side

KEYS = {"escape": "Escape", "esc": "Escape", "tab": "Tab", "enter": "Enter", "space": " ", "up": "ArrowUp",
        "down": "ArrowDown", "left": "ArrowLeft", "right": "ArrowRight"}

# Tag every animation with the virtual time it first appeared, pause it, and seek all of them.
#
# A view transition is the exception. Chromium captures the old page on a rendering frame, runs
# the update callback, and starts the pseudo-element animations (and the new page's own) on the
# frame after; headless, those frames run on wall time, so the tags would land anywhere from 4 to
# 32 ms after the click from run to run. In the app at 60 Hz they start one frame after the
# click, so everything that appears while a transition is pending is pinned to that instant.
VT = """(() => {
  const start = Document.prototype.startViewTransition;
  if (!start) return;
  Document.prototype.startViewTransition = function (...a) { window.__vtOpen = true; return start.apply(this, a); };
})();"""
TAG = """(v) => {
  // what the input started synchronously (ripple, indicator, hover) starts now; what the
  // transition's update brings in starts a frame later
  for (const a of document.getAnimations()) {
    if (a.__v === undefined) { a.__v = v; a.pause(); a.currentTime = 0; }
  }
  if (window.__vtOpen && window.__vtV === undefined) window.__vtV = v + 1000 / 60;
}"""
SEEK = """(v) => {
  let vtStarted = false;
  for (const a of document.getAnimations()) {
    if (a.__v === undefined) {
      a.__v = window.__vtV ?? v;
      a.pause();
      if (a.effect && (a.effect.pseudoElement || '').startsWith('::view-transition')) vtStarted = true;
    }
    const t = Math.max(0, v - a.__v);
    const end = a.effect ? a.effect.getComputedTiming().endTime : Infinity;
    // a finite animation that reached its end finishes for real, so animationend /
    // transitionend handlers run as they would in the app
    if (end !== Infinity && t >= end && a.playState !== 'finished') a.finish();
    else if (a.playState !== 'finished') a.currentTime = t;
  }
  if (vtStarted) { window.__vtOpen = false; window.__vtV = undefined; }
}"""


def serve():
    class Quiet(http.server.SimpleHTTPRequestHandler):
        def log_message(self, *a):
            pass

    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=str(ROOT)))
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{srv.server_address[1]}"


class Web:
    def __init__(self, page, out):
        self.page, self.out, self.v = page, out, 0

    async def tick(self, ms):
        end = self.v + ms
        while self.v < end:
            d = min(STEP, end - self.v)
            await self.page.clock.run_for(d)
            self.v += d
            await self.page.evaluate(SEEK, self.v)

    async def sync(self):
        await self.page.evaluate(SEEK, self.v)

    async def after_input(self):
        # style changes from the input start transitions now: tag them at this instant
        await self.page.evaluate(TAG, self.v)


async def run_web(script, out: Path):
    base = serve()
    out.mkdir(parents=True, exist_ok=True)
    lines = [l.split("//")[0].strip() for l in script.splitlines()]
    lines = [l for l in lines if l]
    size, page_hash, theme, accent = (940, 640), "", "dark", None
    async with async_playwright() as p:
        browser = await p.chromium.launch(headless=True, ignore_default_args=["--hide-scrollbars"], args=["--force-color-profile=srgb", "--font-render-hinting=none", "--enable-smooth-scrolling",
                                                              "--disable-lcd-text"])
        ctx = await browser.new_context(viewport={"width": size[0], "height": size[1]}, device_scale_factor=1,
                                        color_scheme="dark", reduced_motion="no-preference")
        page = await ctx.new_page()
        await page.clock.install(time=0)
        await page.clock.pause_at(1000)
        # meters off: they are random in mock.js (installed before mock.js grabs setInterval)
        await page.add_init_script("""(() => { const iv = window.setInterval; window.setInterval = (f, ms, ...a) => ms === 50 ? 0 : iv(f, ms, ...a); })();""")
        await page.add_init_script(path=str(HERE / "mock.js"))
        await page.add_init_script(VT)
        w = Web(page, out)
        osd_mode = False
        for line in lines:
            a = line.split()
            cmd = a[0]
            if cmd == "size":
                size = (int(float(a[1])), int(float(a[2])))
                await page.set_viewport_size({"width": size[0], "height": size[1]})
            elif cmd == "theme":
                theme = a[1]
            elif cmd == "accent":
                accent = a[1]
            elif cmd == "page":
                page_hash = a[1]
            elif cmd == "start":
                init = f"window.__theme = {theme!r};"
                # mock.js ran just before this script: set the theme before app.js reads state
                await page.add_init_script("(() => { window.__mock.cfg.settings.theme = %r; })();" % theme)
                await page.emulate_media(color_scheme="light" if theme == "light" else "dark")
                await page.goto(f"{base}/ui/index.html#{page_hash}")
                await w.after_input()
            elif cmd == "wait":
                await w.tick(round(float(a[1]) * 1000))
            elif cmd in ("move", "down", "up", "click", "rclick"):
                x, y = float(a[1]), float(a[2])
                await w.sync()
                await page.mouse.move(x, y)
                if cmd == "down":
                    await page.mouse.down()
                elif cmd == "up":
                    await page.mouse.up()
                elif cmd == "click":
                    await page.mouse.down()
                    await page.mouse.up()
                elif cmd == "rclick":
                    await page.mouse.click(x, y, button="right")
                await w.after_input()
            elif cmd == "wheel":
                await w.sync()
                await page.mouse.move(float(a[1]), float(a[2]))
                await page.mouse.wheel(0, float(a[3]) * 100)
                await w.after_input()
            elif cmd == "key":
                parts = a[1].split("+")
                mods = {"ctrl": "Control", "alt": "Alt", "shift": "Shift", "win": "Meta"}
                k = "+".join(mods.get(q.lower(), KEYS.get(q.lower(), q.upper() if len(q) == 1 else q)) for q in parts)
                await w.sync()
                await page.keyboard.press(k)
                await w.after_input()
            elif cmd == "shot":
                await w.sync()
                await page.screenshot(path=str(out / f"{a[1]}.png"), animations="allow", omit_background=osd_mode)
            elif cmd == "probe":
                await w.sync()
                print(w.v, await page.evaluate("() => " + " ".join(a[1:])))
            elif cmd == "anims":
                await w.sync()
                print(await page.evaluate("() => document.getAnimations().filter(a => a.effect && a.effect.target && a.effect.target.closest && a.effect.target.closest('.row')).map(a => [a.animationName || a.transitionProperty, a.effect.target.className.baseVal ?? a.effect.target.className, a.__v, a.currentTime, a.playState, getComputedStyle(a.effect.target).opacity])"))
            elif cmd == "notice":
                await page.add_init_script("window.__notice = %r;" % " ".join(a[1:]))
            elif cmd == "osd":
                # osd <warn 0|1> <icon> <title> | <subtitle>: the OSD window page on its own
                rest = " ".join(a[3:])
                title, _, sub = rest.partition("|")
                payload = {"icon": a[2], "title": title.strip(), "subtitle": sub.strip(), "warn": a[1] == "1"}
                shim = ("window.__TAURI__ = { core: { invoke: async (c) => c === 'get_state' ? { accent: %r } : %s },"
                        " event: { listen: async () => () => {} } };") % (accent or '#7c6cff', json.dumps(payload))
                await page.add_init_script(shim)
                await page.goto(f"{base}/ui/osd.html")
                await w.after_input()
                osd_mode = True
            elif cmd in ("scale", "reduced", "set", "rect"):
                pass  # native-only or handled elsewhere
            else:
                raise SystemExit(f"unknown command {cmd}")
        await browser.close()


def diff(web: Path, nat: Path, out: Path):
    out.mkdir(parents=True, exist_ok=True)
    rows = []
    for wf in sorted(web.glob("*.png")):
        nf = nat / wf.name
        if not nf.exists():
            continue
        def load(f):
            im = Image.open(f)
            if im.mode == "RGBA":  # transparent windows (OSD): judge over a fixed grey
                bg = Image.new("RGBA", im.size, (70, 70, 78, 255))
                return Image.alpha_composite(bg, im).convert("RGB")
            return im.convert("RGB")
        a, b = load(wf), load(nf)
        if a.size != b.size:
            b = b.resize(a.size)
        d = ImageChops.difference(a, b)
        px = list(d.getdata())
        bad = sum(1 for p in px if max(p) > 24)
        mean = sum(sum(p) for p in px) / (len(px) * 3)
        heat = d.point(lambda v: min(255, v * 4))
        w, h = a.size
        sheet = Image.new("RGB", (w * 3, h))
        sheet.paste(a, (0, 0))
        sheet.paste(b, (w, 0))
        sheet.paste(heat, (w * 2, 0))
        sheet.save(out / wf.name)
        # "shape": the same count after a slight blur of both. Glyph rasterisation (DirectWrite
        # vs Skia anti-aliasing) washes out; anything misplaced, mistimed or miscoloured stays.
        sa, sb = a.filter(ImageFilter.GaussianBlur(1.2)), b.filter(ImageFilter.GaussianBlur(1.2))
        sd = list(ImageChops.difference(sa, sb).getdata())
        shape = sum(1 for p in sd if max(p) > 12) / len(sd) * 100
        rows.append((wf.stem, bad / len(px) * 100, mean, shape))
    for n, pct, mean, shape in rows:
        print(f"  {n:24} {pct:6.2f}% px off   mean {mean:5.2f}   shape {shape:5.2f}%")


def main():
    scene = Path(sys.argv[1])
    name = scene.stem
    base = ROOT / "target" / "cmp" / name
    script = scene.read_text(encoding="utf-8")
    if "--noise" in sys.argv:
        # the reference against itself: how far two runs of the same scene drift apart
        asyncio.run(run_web(script, base / "web"))
        asyncio.run(run_web(script, base / "web2"))
        diff(base / "web", base / "web2", base / "noise")
        return
    # probe / anims are web-side diagnostics: the native player gets the scene without them
    nat_scene = base / "native_scene.txt"
    base.mkdir(parents=True, exist_ok=True)
    nat_scene.write_text("".join(l for l in script.splitlines(True) if l.split()[:1] not in (["probe"], ["anims"])), encoding="utf-8")
    subprocess.run([str(EXE), "--dev-record", str(nat_scene), str(base / "native")], check=True)
    asyncio.run(run_web(script, base / "web"))
    diff(base / "web", base / "native", base / "diff")
    print(f"sheets: {base / 'diff'}")


if __name__ == "__main__":
    main()
