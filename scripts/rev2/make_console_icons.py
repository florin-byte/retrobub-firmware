#!/usr/bin/env python3
"""Makes, from assets/consoles/*.png (RBI1, at most 96 x 64): the general console picture the
firmware carries (firmware/handheld/res/consoles/Other.rbi) and the pictures the UI tests use as
their card (firmware/handheld/host_tests/ui/fixture/consoles). The pictures of the consoles
themselves are on the user's card, made by the card page or by "Scan card for games".
Run it after changing a picture and commit the result.

Usage: make_console_icons.py   (from anywhere; needs Pillow)
"""
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import make_games_index

root = Path(__file__).resolve().parents[2]
firmware = root / "firmware/handheld/res/consoles"
tests = root / "firmware/handheld/host_tests/ui/fixture/consoles"
for picture in sorted((root / "assets/consoles").glob("*.png")):
    data = make_games_index.console_picture(picture.read_bytes(), 96, 64)
    out = firmware if picture.stem == "Other" else tests
    out.mkdir(parents=True, exist_ok=True)
    (out / (picture.stem + ".rbi")).write_bytes(data)
    print(f"{picture.stem}: {len(data)} bytes")
