#!/usr/bin/env python3
"""Refreshes the standard console pictures of the card page (web/card/icons) from
KyleBing/retro-game-console-icons (CC BY 4.0): every picture that SYSTEMS in
web/card/lib/tables.js names, except the project's own JAGUAR.png, from one commit of the
collection. The commit is then written into web/card/icons/README.md. Review and commit the result.

Usage: update_console_icons.py [commit]   (default: the newest commit of the collection)
"""
import json
import re
import sys
import urllib.request
from pathlib import Path

REPO = "KyleBing/retro-game-console-icons"
root = Path(__file__).resolve().parents[2]
icons = root / "web/card/icons"


def get(url):
    with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "update-console-icons"})) as r:
        return r.read()


commit = sys.argv[1] if len(sys.argv) > 1 else "HEAD"
commit = json.loads(get(f"https://api.github.com/repos/{REPO}/commits/{commit}"))["sha"]
tables = (root / "web/card/lib/tables.js").read_text()
systems = json.loads(re.search(r"export const SYSTEMS = (\[.*\]);", tables).group(1))
changed = 0
for name in sorted({row[2] for row in systems if row[2] and row[2] != "JAGUAR"}):
    data = get(f"https://raw.githubusercontent.com/{REPO}/{commit}/series_trimui/600w@2x/{name}.png")
    assert data[:8] == b"\x89PNG\r\n\x1a\n", name
    path = icons / f"{name}.png"
    if not path.exists() or path.read_bytes() != data:
        path.write_bytes(data)
        changed += 1
        print(f"updated {name}.png")
readme = icons / "README.md"
readme.write_text(re.sub(r"commit `[0-9a-f]{40}`", f"commit `{commit}`", readme.read_text()))
print(f"{changed} pictures changed; collection commit {commit}")
