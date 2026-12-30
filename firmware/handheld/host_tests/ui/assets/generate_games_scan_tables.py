#!/usr/bin/env python3
"""Regenerate the scanner's allocation-free Unicode 15.0 tables (use the games Python venv)."""

from pathlib import Path
import unicodedata as ud


def rust_string(value):
    return '"' + ''.join(
        c if ' ' <= c <= '~' and c not in '\\"' else f'\\u{{{ord(c):x}}}'
        for c in value
    ) + '"'


def main():
    if ud.unidata_version != '15.0.0':
        raise SystemExit('Use Python with unicodedata 15.0.0 to match the index oracle.')
    tables = {'ASCII': [], 'NFD': [], 'FOLD': [], 'CCC': [], 'COMPOSE': []}
    for point in range(128, 0x110000):
        if 0xD800 <= point <= 0xDFFF:
            continue
        char = chr(point)
        # Hangul normalization is arithmetic, avoiding 11,172 redundant table entries.
        if not 0xAC00 <= point <= 0xD7A3:
            ascii_text = ''.join(c if ' ' <= c <= '~' else '?'
                                 for c in ud.normalize('NFKD', char) if not ud.combining(c))
            if ascii_text != '?':
                tables['ASCII'].append((point, ascii_text))
            decomposed = ud.normalize('NFD', char)
            if decomposed != char:
                tables['NFD'].append((point, decomposed))
        if ud.combining(char):
            tables['CCC'].append((point, ud.combining(char)))
        raw = ud.decomposition(char)
        if raw and not raw.startswith('<'):
            pair = [int(c, 16) for c in raw.split()]
            if len(pair) == 2 and ud.normalize('NFC', ''.join(map(chr, pair))) == char:
                tables['COMPOSE'].append((*pair, point))
        if char.casefold() != char:
            tables['FOLD'].append((point, char.casefold()))
    target = Path(__file__).resolve().parents[3] / 'src/ui/games_scan_unicode.rs'
    with target.open('w') as output:
        output.write('//! Unicode 15.0.0 tables generated with Python unicodedata. No runtime allocation.\n')
        for name in ['ASCII', 'NFD', 'FOLD']:
            output.write(f'pub static {name}: &[(u32, &str)] = &[\n')
            for point, value in tables[name]:
                output.write(f'    (0x{point:x}, {rust_string(value)}),\n')
            output.write('];\n')
        output.write('pub static CCC: &[(u32, u8)] = &[\n')
        for point, value in tables['CCC']:
            output.write(f'    (0x{point:x}, {value}),\n')
        output.write('];\npub static COMPOSE: &[(u32, u32, u32)] = &[\n')
        for first, second, result in sorted(tables['COMPOSE']):
            output.write(f'    (0x{first:x}, 0x{second:x}, 0x{result:x}),\n')
        output.write('];\n')
    print(target)


if __name__ == '__main__':
    main()
