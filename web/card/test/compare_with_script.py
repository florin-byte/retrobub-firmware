#!/usr/bin/env python3
"""Compare independent writers on copies; never mutate the reference card or art."""
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[3]
TMP = ROOT / 'web/card/test/tmp'
ART = Path('/srv/storage/gamebub/fpga/gb419/thumbs')
SCRIPT = ROOT / 'scripts/rev2/make_games_index.py'
NODE = ROOT / 'web/card/test/run-library.js'


def run(args):
    result = subprocess.run([str(x) for x in args], cwd=ROOT, capture_output=True, text=True,
                            env={**os.environ, 'PYTHONDONTWRITEBYTECODE': '1', 'TMPDIR': str(TMP)})
    if result.returncode:
        raise RuntimeError(result.stdout + result.stderr)
    return result.stdout


def coverage(path):
    data = path.read_bytes()
    h, c, r, nc, ng, pool = struct.unpack_from('<HHHHII', data, 4)
    return {data[pool + off:pool + off + size].decode(): thumb != 0xffffffff
            for i in range(ng)
            for off, size, thumb in [(struct.unpack_from('<I', data, h + nc*c + i*r + 64)[0],
                                      struct.unpack_from('<H', data, h + nc*c + i*r + 68)[0],
                                      struct.unpack_from('<I', data, h + nc*c + i*r + 72)[0])]}


def main():
    card = Path(sys.argv[1]).resolve()
    if not card.is_dir() or not ART.is_dir():
        raise ValueError('The reference card and cover library must exist')
    TMP.mkdir(parents=True, exist_ok=True)
    # Retain this run for inspection, including after a failure.
    work = Path(tempfile.mkdtemp(prefix='compare-', dir=TMP))
    py, js = work / 'python-card', work / 'javascript-card'

    def ignore_previous_output(directory, names):
        # Compare clean writers, independently of covers already present on the reference card.
        # Refresh now deliberately retains old covers on download failure or when offline.
        if Path(directory) == card / 'games':
            return set(names) & {'index.rbg', 'index.rbg.old', 'thumbs.rbt'}
        return set()

    shutil.copytree(card, py, symlinks=True, ignore=ignore_previous_output)
    shutil.copytree(card, js, symlinks=True, ignore=ignore_previous_output)
    run([sys.executable, SCRIPT, py])
    run(['node', NODE, js])
    p = (py / 'games/index.rbg').read_bytes()
    j = (js / 'games/index.rbg').read_bytes()
    if p != j:
        offset = next((i for i, (a, b) in enumerate(zip(p, j)) if a != b), min(len(p), len(j)))
        raise AssertionError(f'No-cover index differs at byte {offset}; lengths {len(p)}, {len(j)}')
    print(f'PASS no covers: index.rbg identical ({len(p)} bytes, {len(coverage(py / "games/index.rbg"))} games)', flush=True)
    run([sys.executable, SCRIPT, py, '--thumbs-dir', ART])
    run(['node', NODE, js, ART])
    pc, jc = coverage(py / 'games/index.rbg'), coverage(js / 'games/index.rbg')
    differences = [name for name in pc.keys() | jc.keys() if pc.get(name) != jc.get(name)]
    if differences:
        raise AssertionError(f'Cover presence differs: {differences[:20]}')
    print(f'PASS local covers: same games have covers ({sum(pc.values())}/{len(pc)})', flush=True)
    print(f'Artifacts: {work.relative_to(ROOT)}', flush=True)


if __name__ == '__main__':
    try:
        main()
    except (AssertionError, OSError, RuntimeError, ValueError) as error:
        print(f'FAIL: {error}', file=sys.stderr)
        sys.exit(1)
