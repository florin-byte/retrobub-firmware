#!/usr/bin/env python3
"""Makes the console pictures the firmware carries (firmware/handheld/res/consoles/*.rbi, RBI1,
at most 96 x 64) from assets/consoles/*.png. Run it after changing a picture and commit the result.

Usage: make_console_icons.py   (from anywhere; needs Pillow)
"""
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import make_games_index

root = Path(__file__).resolve().parents[2]
out = root / "firmware/handheld/res/consoles"
out.mkdir(exist_ok=True)
for picture in sorted((root / "assets/consoles").glob("*.png")):
    data = make_games_index.console_picture(picture.read_bytes(), 96, 64)
    (out / (picture.stem + ".rbi")).write_bytes(data)
    print(f"{picture.stem}: {len(data)} bytes")
