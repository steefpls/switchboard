"""Crop the same region from web and native frames and enlarge it side by side.
    python tools/record/zoom.py target/cmp/static playback 230 130 340 160 3"""
import sys
from pathlib import Path
from PIL import Image
base, name = Path(sys.argv[1]), sys.argv[2]
x, y, w, h = map(int, sys.argv[3:7]); k = int(sys.argv[7]) if len(sys.argv) > 7 else 3
a = Image.open(base / "web" / f"{name}.png").convert("RGB").crop((x, y, x + w, y + h)).resize((w * k, h * k), Image.NEAREST)
b = Image.open(base / "native" / f"{name}.png").convert("RGB").crop((x, y, x + w, y + h)).resize((w * k, h * k), Image.NEAREST)
out = Image.new("RGB", (w * k, h * k * 2 + 4), (255, 0, 255))
out.paste(a, (0, 0)); out.paste(b, (0, h * k + 4))
p = base / "zoom" / f"{name}_{x}_{y}.png"; p.parent.mkdir(exist_ok=True); out.save(p); print(p)
