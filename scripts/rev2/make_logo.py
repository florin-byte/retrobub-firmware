#!/usr/bin/env python3
"""Write the "Retro Bub" lettering as the firmware draws it (src/ui/logo_data.rs).

The pictures, one for each size it is shown in (firmware/handheld/res):
    logo-center.png         in the middle of the main menu, 240 x 160 screen
    logo-center-large.png   the same, 360 x 240 screen
    logo-bar.png            in the status bar

Gray with alpha: the alpha is where the letters are with their outline, the gray where their face
is. The colors come from the theme (src/ui/logo.rs). 16 levels of each are kept.

Usage: python3 scripts/rev2/make_logo.py   (needs Pillow)
"""

from pathlib import Path

from PIL import Image

HANDHELD = Path(__file__).resolve().parents[2] / "firmware" / "handheld"


def main() -> None:
    out = ["//! Written by scripts/rev2/make_logo.py from res/logo-*.png.", "", "use super::logo::Lettering;"]
    for name in ("center", "center-large", "bar"):
        image = Image.open(HANDHELD / "res" / f"logo-{name}.png").convert("LA")
        data = [(full // 17) << 4 | (face // 17) for face, full in image.getdata()]
        out += ["", f"pub static {name.upper().replace('-', '_')}: Lettering = Lettering {{",
                f"    w: {image.width},", f"    h: {image.height},", "    px: &["]
        out += ["        " + " ".join(f"0x{v:02X}," for v in data[i:i + 20]) for i in range(0, len(data), 20)]
        out += ["    ],", "};"]
    (HANDHELD / "src" / "ui" / "logo_data.rs").write_text("\n".join(out) + "\n")


if __name__ == "__main__":
    main()
