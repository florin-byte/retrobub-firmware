#!/usr/bin/env python3
"""Fail if a function of a firmware image moves its stack pointer after `entry`.

The Xtensa compiler gives a function with a local aligned beyond 16 bytes (a
std::sync::mpsc channel is aligned to 64 while it is built) a prologue that
adds to a1 after `entry`, and the function returns without putting a1 back.
With the windowed ABI the registers of its caller, if they were saved in the
meantime (a task switch, a deep call), are then restored from the wrong place:
the firmware crashes at random with pointers that are small numbers or stale
values (GB-382).

Usage: check_stack_realign.py <firmware.elf> [--tools <dir with xtensa-*-nm, -objcopy>]
"""
import argparse
import bisect
import glob
import os
import shutil
import subprocess
import sys
import tempfile

SECTIONS = (".flash.text", ".iram0.text")
LOOK_AHEAD = 10  # instructions after `entry`


def tool(tools, name):
    names = [f"xtensa-esp32s3-elf-{name}", f"xtensa-esp-elf-{name}"]
    for candidate in names:
        path = os.path.join(tools, candidate) if tools else shutil.which(candidate)
        if path and os.path.exists(path):
            return path
    roots = [os.environ.get("IDF_TOOLS_PATH", ""), "~/.espressif"]
    for root in filter(None, roots):
        pattern = os.path.join(os.path.expanduser(root), "tools/xtensa-esp-elf/*/xtensa-esp-elf/bin/")
        for folder in sorted(glob.glob(pattern)):
            for candidate in names:
                if os.path.exists(os.path.join(folder, candidate)):
                    return os.path.join(folder, candidate)
    sys.exit(f"error: no {names[0]} found; give --tools")


def step(code):
    """What the instruction at the start of `code` is: (length, "moves" if it computes a1 from a1
    other than by movsp, "ends" if the straight line of the prologue ends with it, else "")."""
    if len(code) < 2:
        return 3, "ends"
    op0 = code[0] & 0x0F
    t, s, r = code[0] >> 4, code[1] & 0x0F, code[1] >> 4
    if op0 >= 8:  # the two-byte instructions
        if op0 == 0xA:  # add.n ar, as, at
            return 2, "moves" if r == 1 and 1 in (s, t) else ""
        if op0 == 0xB:  # addi.n ar, as, imm
            return 2, "moves" if r == 1 and s == 1 else ""
        if op0 == 0xC and t & 0x8:  # beqz.n, bnez.n
            return 2, "ends"
        if op0 == 0xD and r == 0xF:  # ret.n, retw.n, break.n...
            return 2, "ends"
        return 2, ""
    if len(code) < 3:
        return 3, "ends"
    op1, op2 = code[2] & 0x0F, code[2] >> 4
    if op0 == 0 and op1 == 0:
        if op2 == 0:  # the special group: ret, retw, jx, callx, movsp...
            return 3, "" if r == 1 else "ends"
        if op2 in (0x8, 0xC):  # add, sub ar, as, at
            return 3, "moves" if r == 1 and 1 in (s, t) else ""
        return 3, ""
    if op0 == 2 and r in (0xC, 0xD):  # addi, addmi at, as, imm
        return 3, "moves" if t == 1 and s == 1 else ""
    if op0 in (5, 6, 7):  # call, j, the branches (and entry)
        return 3, "ends"
    return 3, ""


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("elf")
    parser.add_argument("--tools", default=None)
    args = parser.parse_args()

    nm = subprocess.run([tool(args.tools, "nm"), "-n", args.elf], capture_output=True, text=True, check=True).stdout
    symbols = []
    for line in nm.splitlines():
        parts = line.split()
        if len(parts) == 3 and parts[1] in "Tt":
            symbols.append((int(parts[0], 16), parts[2]))
    headers = subprocess.run([tool(args.tools, "objdump"), "-h", args.elf], capture_output=True, text=True, check=True).stdout

    found = []
    looked = 0
    with tempfile.TemporaryDirectory() as folder:
        for section in SECTIONS:
            base = None
            for line in headers.splitlines():
                parts = line.split()
                if len(parts) >= 4 and parts[1] == section:
                    base = int(parts[3], 16)
            if base is None:
                continue
            raw = os.path.join(folder, "section.bin")
            subprocess.run([tool(args.tools, "objcopy"), "-O", "binary", "-j", section, args.elf, raw], check=True)
            data = open(raw, "rb").read()
            for address, name in symbols:
                at = address - base
                if not 0 <= at < len(data) - 3:
                    continue
                # entry a1, N
                if data[at] != 0x36 or data[at + 1] & 0x0F != 1:
                    continue
                looked += 1
                at += 3
                for _ in range(LOOK_AHEAD):
                    length, what = step(data[at:at + 3])
                    if what == "moves":
                        found.append((base + at, name))
                    if what:
                        break
                    at += length
    print(f"{looked} functions looked at")
    if not found:
        print("OK: no function moves its stack pointer after entry")
        return 0
    for address, name in found:
        print(f"FAIL: {name} moves a1 at {address:#x}")
    print(f"{len(found)} function(s) realign their stack: find the local aligned beyond 16 bytes")
    return 1


if __name__ == "__main__":
    sys.exit(main())
