#!/usr/bin/env python3
"""Generate the deterministic three-track Saturn disc used by firmware and FPGA tests."""
import argparse
import math
from pathlib import Path
import struct

SECTOR = 2352
SYNC = b'\x00' + b'\xff' * 10 + b'\x00'


def bcd(value):
    return (value // 10 << 4) | value % 10


def msf(lba):
    return (bcd(lba // 4500) << 16) | (bcd(lba // 75 % 60) << 8) | bcd(lba % 75)


def edc(data):
    value = 0
    for byte in data:
        value ^= byte
        for _ in range(8):
            value = (value >> 1) ^ (0xD8018001 if value & 1 else 0)
    return value


def data_sector(index):
    sector = bytearray(SECTOR)
    sector[:12] = SYNC
    address = msf(index + 150)
    sector[12:16] = bytes((address >> 16, address >> 8 & 255, address & 255, 1))
    sector[16:2064] = bytes((index * 17 + i * 23) & 255 for i in range(16, 2064))
    if index == 0:
        sector[16:32] = b'SEGA SEGASATURN '
        sector[48:64] = b'T-TEST01        '
        sector[80] = ord('U')
    struct.pack_into('<I', sector, 2064, edc(sector[:2064]))
    return sector


def audio_track(frequency, right):
    track = bytearray(300 * SECTOR)
    for sample in range(300 * 588):
        value = round(16000 * math.sin(2 * math.pi * frequency * sample / 44100))
        struct.pack_into('<hh', track, sample * 4, 0 if right else value, value if right else 0)
    return track


def expected_toc():
    # Program area: 600 data, 150 stored pregap, 300 audio,
    # 150 virtual pregap, 300 audio. Absolute LBA starts at 150.
    words = [0x0303, 1650, msf(1650), 0]
    for start, end, index, audio in [(150, 749, 150, False),
                                      (750, 1199, 900, True),
                                      (1200, 1649, 1350, True)]:
        words.extend((start, end, index, msf(index) | (int(audio) << 31)))
    return struct.pack('<16I', *words)


def generate(out, single):
    out.mkdir(parents=True, exist_ok=True)
    data = b''.join(data_sector(i) for i in range(600))
    left = bytes(150 * SECTOR) + audio_track(1000, False)
    right = audio_track(440, True)
    if single:
        (out / 'disc.bin').write_bytes(data + left + right)
        cue = '''FILE "disc.bin" BINARY
  TRACK 01 MODE1/2352
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    INDEX 00 00:08:00
    INDEX 01 00:10:00
  TRACK 03 AUDIO
    PREGAP 00:02:00
    INDEX 01 00:14:00
'''
    else:
        for name, content in [('data.bin', data), ('left.bin', left), ('right.bin', right)]:
            (out / name).write_bytes(content)
        cue = '''FILE "data.bin" BINARY
  TRACK 01 MODE1/2352
    INDEX 01 00:00:00
FILE "left.bin" BINARY
  TRACK 02 AUDIO
    INDEX 00 00:00:00
    INDEX 01 00:02:00
FILE "right.bin" BINARY
  TRACK 03 AUDIO
    PREGAP 00:02:00
    INDEX 01 00:00:00
'''
    (out / 'test.cue').write_text(cue, encoding='ascii')
    (out / 'toc.bin').write_bytes(expected_toc())


def selftest(out, single):
    if single:
        raw = (out / 'disc.bin').read_bytes()
        assert len(raw) == 1350 * SECTOR
        data, left, right = raw[:600 * SECTOR], raw[600 * SECTOR:1050 * SECTOR], raw[1050 * SECTOR:]
    else:
        data, left, right = [(out / name).read_bytes() for name in ('data.bin', 'left.bin', 'right.bin')]
    assert tuple(map(len, (data, left, right))) == (600 * SECTOR, 450 * SECTOR, 300 * SECTOR)
    toc = struct.unpack('<16I', (out / 'toc.bin').read_bytes())
    assert toc == (0x303, 1650, 0x2200, 0, 150, 749, 150, 0x200,
                   750, 1199, 900, 0x80001200, 1200, 1649, 1350, 0x80001800)
    assert (out / 'toc.bin').read_bytes() == expected_toc()
    for i in range(600):
        sector = data[i * SECTOR:(i + 1) * SECTOR]
        assert sector[:12] == SYNC and sector[15] == 1
        assert sector[12:15] == msf(i + 150).to_bytes(3, 'big')
        assert struct.unpack_from('<I', sector, 2064)[0] == edc(sector[:2064])
        assert sector[2068:] == bytes(284)
        assert sector == data_sector(i)
    assert data[16:32] == b'SEGA SEGASATURN ' and data[48:64] == b'T-TEST01        ' and data[80] == ord('U')
    assert left[:150 * SECTOR] == bytes(150 * SECTOR)
    for track, active in [(left[150 * SECTOR:], 0), (right, 1)]:
        samples = list(struct.iter_unpack('<hh', track))
        assert all(s[1 - active] == 0 for s in samples)
        assert any(s[active] != 0 for s in samples)
    assert left[150 * SECTOR:] == audio_track(1000, False)
    assert right == audio_track(440, True)
    print(f'Selftest OK: {out} ({"single" if single else "multi"}, 3 tracks, 1500 logical sectors)')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--out', required=True, type=Path)
    parser.add_argument('--single-bin', action='store_true')
    parser.add_argument('--selftest', action='store_true')
    args = parser.parse_args()
    generate(args.out, args.single_bin)
    if args.selftest:
        selftest(args.out, args.single_bin)


if __name__ == '__main__':
    main()
