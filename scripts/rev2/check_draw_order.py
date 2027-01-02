#!/usr/bin/env python3
"""The code that draws a line of a screen, in the instruction cache of the ESP32-S3.

Usage: check_draw_order.py <firmware ELF>

firmware/handheld/draw_order.ld puts this code side by side in the flash. This looks at the
firmware that came out: the cache has 128 sets of 8 lines of 32 bytes, and where more than 8
lines of the code of one screen fall into a set, they push each other out, for every line drawn.
Needs `xtensa-esp32s3-elf-nm` on the PATH, or its name in NM. Fails when a screen
has more than a few such sets (MOST).
"""
import collections
import os
import re
import subprocess
import sys

MOST = 4

COMMON = [
    r"ui::frame::paint_line$", r"LocalKey.*paint_line", r"ui::wallpaper::paint$", r"ui::look::(draw|shade|write)\b", r"ui::look::shade",
    r"Look>::caption", r"ui::draw::Span<[^>]*Argb1555>>::(run|pill|text|text_\w+|frame|panel|bitmap\w*)\b", r"ui::draw::rounded",
    r"ui::draw::Font>::(glyph|fit|text_width)", r"Argb1555 as [^>]*Pixel>::blend", r"Chrome>::(paint|status_text|note_rect)\b",
    r"ui::logo::(small|mix|draw_bar)", r"Lettering>::at", r"PowerMenu>::(paint|rect)", r">::compose::", r"StackStr<[^>]*>>::as_str",
    r"ui::widgets::(pill_hints?|panel|overlay|hint_in)\b", r"mutex::Mutex>::(lock|unlock)$", r"^pthread_mutex_(lock|unlock|lock_internal)$", r"str::converts::from_utf8$",
]
SCREENS = {
    "Consoles": [r"CoresScreen>::(paint|draw_consoles?|draw_container)\b", r"ui::console_art::"],
    "Games": [r"GamesScreen>::(paint|draw\w*)\b", r"games_tags::.*Argb1555", r"ui::widgets::(list_frame|row|row_shadow|hints)\b"],
}


def main():
    out = subprocess.run([os.environ.get("NM", "xtensa-esp32s3-elf-nm"), "-S", "-C", sys.argv[1]], check=True, capture_output=True, text=True).stdout
    code = []
    for line in out.splitlines():
        part = line.split(None, 3)
        if len(part) == 4 and part[2] in "tTwW" and part[0].startswith("42"):
            code.append((int(part[0], 16), int(part[1], 16), re.sub(r"\[[0-9a-f]{12,16}\]", "", part[3])))
    bad = False
    for screen, own in SCREENS.items():
        wanted = re.compile("|".join(COMMON + own))
        found = [c for c in code if wanted.search(c[2])]
        if not any(re.search(own[0], name) for _, _, name in found):
            sys.exit(f"{screen}: its functions were not found")
        lines = {k for at, size, _ in found for k in range(at >> 5, (at + size + 31) >> 5)}
        sets = collections.Counter(k % 128 for k in lines)
        over = sum(n > 8 for n in sets.values())
        bad |= over > MOST
        print(f"{screen}: {len(found)} functions, {len(lines) / 32:.1f} KB, {over} of 128 sets over 8 lines, the fullest has {max(sets.values())}")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
