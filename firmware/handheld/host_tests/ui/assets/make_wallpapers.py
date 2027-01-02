"""Makes the pictures of fixture/wallpaper (GB-436): a landscape and a busy pattern for the scenes, and gradients of every
kind of JPEG for the tests of src/util/jpeg.rs. python3 make_wallpapers.py (needs Pillow)"""
import math, random
from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter

OUT = Path(__file__).resolve().parents[1] / 'fixture/wallpaper'

im = Image.new('RGB', (960, 640)); d = ImageDraw.Draw(im)
for y in range(640): d.line((0, y, 960, y), fill=(40 + y // 4, 90 + y // 6, 200 - y // 8))
d.ellipse((640, 60, 780, 200), fill=(255, 220, 120))
for k, (c, b) in enumerate((((90, 110, 160), 330), ((60, 140, 110), 430), ((30, 80, 60), 530))):
    d.polygon([(0, 640)] + [(x, b + int(70 * math.sin(x / (70 + 30 * k) + k))) for x in range(0, 961, 8)] + [(960, 640)], fill=c)
im.filter(ImageFilter.GaussianBlur(1)).save(OUT / 'landscape.jpg', quality=80)

r = random.Random(1); im = Image.new('RGB', (480, 320)); d = ImageDraw.Draw(im)
for _ in range(900):
    x, y, s = r.randrange(480), r.randrange(320), r.randrange(6, 40)
    d.rectangle((x, y, x + s, y + s), fill=tuple(r.choice((0, 90, 180, 255)) for _ in range(3)))
im.save(OUT / 'busy.jpg', quality=75)

# Red grows to the right, green downwards, blue falls to the right: jpeg_tests.rs has the same formula.
def gradient(w, h):
    im = Image.new('RGB', (w, h))
    im.putdata([(255 * x // (w - 1), 255 * y // (h - 1), 255 - 255 * x // (w - 1)) for y in range(h) for x in range(w)])
    return im
for name, w, h, kw in (('g_420', 800, 480, dict(subsampling=2)), ('g_422', 500, 340, dict(subsampling=1)), ('g_444', 479, 319, dict(subsampling=0)),
                       ('g_small', 100, 70, dict(subsampling=2)), ('g_tall', 300, 900, dict(subsampling=2)), ('g_big', 2000, 1400, dict(subsampling=2)),
                       ('g_restart', 481, 323, dict(subsampling=2, restart_marker_rows=1)), ('g_optimized', 640, 480, dict(optimize=True)),
                       ('progressive', 400, 300, dict(progressive=True)), ('long', 6000, 170, dict(subsampling=0, quality=30))):
    gradient(w, h).save(OUT / (name + '.jpg'), **{'quality': 85, **kw})
gradient(400, 300).convert('L').save(OUT / 'gray.jpg', quality=85)
