"""Pillow oracle and synthetic PNG fixtures for GB-434f; stdout is a binary test protocol."""
import io
from pathlib import Path
import runpy
import struct
import sys
import zlib
from PIL import Image

ROOT = Path(__file__).resolve().parents[5]
thumbnail = runpy.run_path(str(ROOT / 'scripts/rev2/make_games_index.py'))['thumbnail']


def chunk(kind, payload):
    return struct.pack('>I', len(payload)) + kind + payload + struct.pack('>I', zlib.crc32(kind + payload))


def paeth(a, b, c):
    p = a + b - c
    return min((a, b, c), key=lambda v: abs(p - v))


def fixture(color, depth, filt, strategy, transparent):
    w, h = 37, 19
    channels = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}[color]
    maximum = (1 << depth) - 1
    rows = []
    # Both axes and low bytes vary, including transparent/opaque alpha and tRNS key matches.
    for y in range(h):
        samples = []
        for x in range(w):
            for c in range(channels):
                value = (x * 19 + y * 31 + c * 67) % (maximum + 1)
                if depth == 16:
                    value = ((x * 19 + y * 31 + c * 67) % 256) * 256 + (x * 13 + y * 11) % 256
                if color in (4, 6) and c == channels - 1:
                    value = (0, maximum // 3, maximum // 2, maximum)[(x + y) % 4]
                samples.append(value)
        if depth < 8:
            data = bytearray((w * depth + 7) // 8)
            for i, value in enumerate(samples):
                data[i * depth // 8] |= value << (8 - depth - i * depth % 8)
            rows.append(bytes(data))
        elif depth == 8:
            rows.append(bytes(samples))
        else:
            rows.append(struct.pack('>' + 'H' * len(samples), *samples))
    bpp = max(1, (channels * depth + 7) // 8)
    filtered = bytearray()
    previous = bytes(len(rows[0]))
    for row in rows:
        filtered.append(filt)
        for i, value in enumerate(row):
            a = row[i - bpp] if i >= bpp else 0
            b = previous[i]
            c = previous[i - bpp] if i >= bpp else 0
            predictor = (0, a, b, (a + b) // 2, paeth(a, b, c))[filt]
            filtered.append((value - predictor) % 256)
        previous = row
    compressor = zlib.compressobj(0 if strategy == 'stored' else 6, zlib.DEFLATED, 15,
                                  strategy=zlib.Z_FIXED if strategy == 'fixed' else zlib.Z_DEFAULT_STRATEGY)
    compressed = compressor.compress(filtered) + compressor.flush()
    png = b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, depth, color, 0, 0, 0))
    if color == 3:
        entries = 1 << depth
        palette = bytes(v for i in range(entries) for v in ((i * 13) % 256, (i * 29) % 256, i))
        png += chunk(b'PLTE', palette)
        if transparent:
            png += chunk(b'tRNS', bytes((0, 127, 128, 255)[i % 4] for i in range(entries)))
    elif transparent and color in (0, 2):
        # The first pixel matches exactly, including low bits for 16-bit samples.
        key = [int.from_bytes(rows[0][i * 2:i * 2 + 2], 'big') if depth == 16
               else (0 if color == 0 else (i * 67) % 256) for i in range(channels)]
        png += chunk(b'tRNS', struct.pack('>' + 'H' * channels, *key))
    png += chunk(b'tEXt', b'probe\0CRC checked even for skipped chunks')
    # Empty chunks and one-byte IDAT fragments exercise byte/bit/Adler boundaries.
    png += chunk(b'IDAT', b'')
    for i in range(0, len(compressed), 7):
        png += chunk(b'IDAT', compressed[i:i + 7])
    png += chunk(b'IDAT', b'') + chunk(b'IEND', b'')
    return png, (compressed[2] >> 1) & 3


def reference(png):
    with Image.open(io.BytesIO(png)) as image:
        image.load()
        if image.mode in ('I;16', 'I;16B', 'I'):
            # Pillow's RGBA conversion clips 16-bit gray. Normalize its decoded samples explicitly.
            key = image.info.get('transparency')
            rgba = bytes(v for sample in image.getdata()
                         for v in (sample >> 8, sample >> 8, sample >> 8,
                                   0 if sample == key else 255))
        else:
            rgba = image.convert('RGBA').tobytes()
    return rgba, thumbnail(png, 80)


def emit(png, kind):
    rgba, thumb = reference(png)
    sys.stdout.buffer.write(struct.pack('<III', len(png), len(rgba), kind) + png + rgba + thumb)


if sys.argv[1] == 'generated':
    formats = [(0, d) for d in (1, 2, 4, 8, 16)] + [(3, d) for d in (1, 2, 4, 8)]
    formats += [(c, d) for c in (2, 4, 6) for d in (8, 16)]
    for color, depth in formats:
        for filt in range(5):
            for strategy in ('stored', 'fixed', 'dynamic'):
                for transparent in (False, True) if color in (0, 2, 3) else (False,):
                    png, kind = fixture(color, depth, filt, strategy, transparent)
                    emit(png, kind)
elif sys.argv[1] == 'file':
    emit(Path(sys.argv[2]).read_bytes(), 99)
