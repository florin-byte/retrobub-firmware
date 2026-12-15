#!/usr/bin/env python3
"""Writes src/ui/setup_data.rs: the pictures of the Setup screen, from the PNG files in res/.

Run from firmware/handheld with Pillow installed:  python3 host_tests/ui/assets/make_setup_data.py

The two tables at the end (BAKED) are not made from a file: they are what Slint 1.12 drew, kept so
that the screen looks as it did (see the comments written with them).
"""
import os
import sys
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
out = []


def mask(name, path):
    im = Image.open(path).convert("RGBA")
    w, h = im.size
    stride = (w + 7) // 8
    data = bytearray()
    for y in range(h):
        row = bytearray(stride)
        for x in range(w):
            if im.getpixel((x, y))[3] > 127:
                row[x >> 3] |= 0x80 >> (x & 7)
        data += row
    out.append(f"/// {os.path.basename(path)}: {w} x {h}, one bit per pixel, {stride} bytes per line.")
    out.append(f"pub const {name}: Picture = Picture {{ w: {w}, h: {h}, bits: &{name}_BITS }};")
    table(f"{name}_BITS", data)


def table(name, data):
    out.append(f"static {name}: [u8; {len(data)}] = [")
    for i in range(0, len(data), 20):
        out.append("    " + ", ".join(str(b) for b in data[i:i + 20]) + ",")
    out.append("];")


def alpha(name, path):
    im = Image.open(path).convert("RGBA")
    w, h = im.size
    data = bytes(im.getpixel((x, y))[3] for y in range(h) for x in range(w))
    out.append(f"/// {os.path.basename(path)}: {w} x {h}, how opaque its black is at each pixel.")
    out.append(f"pub const {name}: Shade = Shade {{ w: {w}, h: {h}, alpha: &{name}_ALPHA }};")
    table(f"{name}_ALPHA", data)


out.append("// Written by host_tests/ui/assets/make_setup_data.py; do not edit.")
out.append("")
out.append("use super::{Picture, Shade};")
out.append("")
mask("DEVICE_REV2", "res/device-rev2.png")
mask("DEVICE", "res/device.png")
for n in ("ce", "ukca", "weee", "fcc"):
    alpha(f"LEGAL_{n.upper()}", f"res/icons/legal/{n}-45px.png")
baked = os.path.join(HERE, "setup_baked.rs")
if os.path.exists(baked):
    out.append(open(baked).read().rstrip())
open("src/ui/setup_data.rs", "w").write("\n".join(out) + "\n")
