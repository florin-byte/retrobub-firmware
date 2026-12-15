#!/usr/bin/env python3
"""Synthetic CD images for the CHD tests (GB-402): a cue sheet with its .bin files, and CHDs made
from it with chdman, one per codec set. Usage: make_fixtures.py <out dir> <chdman>"""
import os, random, struct, subprocess, sys, math

out, chdman = sys.argv[1], sys.argv[2]
os.makedirs(out, exist_ok=True)

# EDC / ECC of a Mode 1 sector (ECMA-130).
EDC = []
for i in range(256):
    e = i
    for _ in range(8):
        e = (e >> 1) ^ (0xD8018001 if e & 1 else 0)
    EDC.append(e)
F = [(i << 1) ^ (0x11D if i & 0x80 else 0) for i in range(256)]
B = [0] * 256
for i in range(256):
    B[i ^ F[i]] = i

def edc(data):
    e = 0
    for b in data:
        e = (e >> 8) ^ EDC[(e ^ b) & 0xFF]
    return e

def ecc_block(s, major, minor, mult, inc, dest):
    size = major * minor
    for mj in range(major):
        idx = (mj >> 1) * mult + (mj & 1)
        a = b = 0
        for _ in range(minor):
            t = s[12 + idx]
            idx += inc
            if idx >= size:
                idx -= size
            a ^= t
            b ^= t
            a = F[a]
        a = B[F[a] ^ b]
        s[dest + mj] = a
        s[dest + mj + major] = a ^ b

def mode1(lba, user):
    s = bytearray(2352)
    s[0:12] = b"\x00" + b"\xff" * 10 + b"\x00"
    m, r = divmod(lba + 150, 4500)
    sec, fr = divmod(r, 75)
    bcd = lambda x: (x // 10) << 4 | x % 10
    s[12:16] = bytes([bcd(m), bcd(sec), bcd(fr), 1])
    s[16:2064] = user
    s[2064:2068] = struct.pack("<I", edc(s[0:2064]))
    ecc_block(s, 86, 24, 2, 86, 2076 - 0)   # P
    ecc_block(s, 52, 43, 86, 88, 2248)      # Q
    return s

rng = random.Random(400)
words = [bytes(rng.choices(b"abcdefghijklmnopqrstuvwxyz ", k=rng.randint(3, 9))) for _ in range(200)]

def user_data(n):
    kind = n % 5
    if kind == 0:
        return bytes(2048)
    if kind == 1:
        return rng.randbytes(2048)
    if kind == 2:
        return (b"".join(rng.choice(words) for _ in range(600)))[:2048]
    if kind == 3:
        return bytes((n * 7 + i // 16) & 0xFF for i in range(2048))
    return rng.randbytes(64) * 32

def audio(sectors, tone):
    data = bytearray()
    for i in range(sectors * 588):
        l = int(9000 * math.sin(i * tone) + rng.randint(-300, 300))
        r = int(7000 * math.sin(i * tone * 1.5)) if (i // 20000) % 3 else 0
        data += struct.pack("<hh", l, r)
    return bytes(data)

# Disc A: raw Mode 1 data track (some sectors with a broken ECC), an audio track with a PREGAP that
# is in no file, an audio track whose INDEX 00 is in its file. Odd lengths, so hunks straddle tracks.
t1 = bytearray()
for n in range(333):
    s = mode1(n, user_data(n))
    if n % 37 == 5:
        s[2100] ^= 0x55
    t1 += s
open(f"{out}/a1.bin", "wb").write(t1)
open(f"{out}/a2.bin", "wb").write(audio(407, 0.031))
open(f"{out}/a3.bin", "wb").write(audio(150 + 261, 0.012))
open(f"{out}/a.cue", "w").write(
    'FILE "a1.bin" BINARY\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n'
    'FILE "a2.bin" BINARY\n  TRACK 02 AUDIO\n    PREGAP 00:02:00\n    INDEX 01 00:00:00\n'
    'FILE "a3.bin" BINARY\n  TRACK 03 AUDIO\n    INDEX 00 00:00:00\n    INDEX 01 00:02:00\n')
# Disc B: a cooked data track (2048 bytes a sector) and an audio track.
open(f"{out}/b1.iso", "wb").write(b"".join(user_data(n) for n in range(301)))
open(f"{out}/b2.bin", "wb").write(audio(222, 0.05))
open(f"{out}/b.cue", "w").write(
    'FILE "b1.iso" BINARY\n  TRACK 01 MODE1/2048\n    INDEX 01 00:00:00\n'
    'FILE "b2.bin" BINARY\n  TRACK 02 AUDIO\n    PREGAP 00:02:00\n    INDEX 01 00:00:00\n')

sets = {"default": None, "lz": "cdlz", "zl": "cdzl", "fl": "cdfl", "zlfl": "cdzl,cdfl", "none": "none"}
for disc in "ab":
    for name, codecs in sets.items():
        target = f"{out}/{disc}-{name}.chd"
        cmd = [chdman, "createcd", "-f", "-i", f"{out}/{disc}.cue", "-o", target]
        if codecs:
            cmd += ["-c", codecs]
        subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        print(target, os.path.getsize(target))
# Hunks of 4 frames.
subprocess.run([chdman, "createcd", "-f", "-i", f"{out}/a.cue", "-o", f"{out}/a-hs4.chd", "-hs", str(4 * 2448)],
               check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
print("done")
