#!/usr/bin/env python3
"""Build web/card/lib/genres.rbn, the table of titles and genres, from genres.txt."""

import argparse
from collections import Counter, defaultdict
from pathlib import Path
import struct

from make_games_index import (GENRES_TABLE, IS_ARCADE, START, TITLE, WHOLE, genre_hash, genre_words)

SOURCE = Path(__file__).with_name("genres.txt")
LETTERS = {letter: i + 1 for i, letter in enumerate("PAVRSZCOFBHMNDU")}
# How players shorten the names of series in file names.
SHORT = [("legend of zelda", "zelda"), ("super mario bros", "smb"), ("super mario bros", "mario bros"),
         ("teenage mutant ninja turtles", "tmnt"), ("street fighter", "sf"), ("final fantasy", "ff"),
         ("donkey kong country", "dkc"), ("grand theft auto", "gta"), ("metal gear solid", "mgs"),
         ("tournament edition", "te"), ("mortal kombat", "mk"), ("king of fighters", "kof"),
         ("dragon ball z", "dbz"), ("need for speed", "nfs"), ("resident evil", "re"),
         ("castlevania", "cv"), ("mega man", "megaman"), ("tom clancys", ""), ("super robot taisen", "srt")]

# "Gold Edition" is no title.
GENERIC = {"edition", "collection", "volume", "special", "pack", "set", "series", "remix"}


def read_labels(text):
    """[(title, genres, flags, other names)]"""
    rows = []
    for number, line in enumerate(text.splitlines(), 1):
        if not line or line.startswith("#"):
            continue
        fields = line.split("\t")
        letters = fields[1].rstrip("kx")
        flags = fields[1][len(letters):]
        if len(fields) > 3 or len(letters) > 2 or any(c not in LETTERS for c in letters) or flags not in ("", "k", "x"):
            raise ValueError(f"genres.txt, line {number}: {line!r}")
        ids = [LETTERS[c] for c in letters] + [0, 0]
        rows.append((fields[0], ids[0] | ids[1] << 4, IS_ARCADE if flags == "k" else 0,
                     fields[2].split() if len(fields) == 3 else []))
    return rows


def agreed(values, share):
    """The genres and flag that enough of these titles have, or None."""
    values = [v for v in values if v != (0, 0)]
    if not values:
        return None
    first, count = Counter(v[0] & 15 for v in values).most_common(1)[0]
    if count < share * len(values):
        return None
    genres = Counter(v[0] for v in values if v[0] & 15 == first).most_common(1)[0][0]
    return genres, int(sum(v[1] for v in values) >= .9 * len(values))


def build(rows):
    titles, words, codes = {}, {}, defaultdict(list)
    same = defaultdict(list)
    for title, genres, flags, others in rows:
        if title.startswith("!"):
            codes[title[1:]].append((genres, flags))
            continue
        w = genre_words(title)
        key = "".join(k for _, k, _ in w)
        if not key:
            continue
        same[key].append((genres, flags))
        words.setdefault(key, w)
        for other in others:
            codes[other].append((genres, flags))
    for key, values in same.items():
        titles[key] = agreed(values, 0) or (0, 0)
    begins, aliases = defaultdict(dict), defaultdict(dict)
    for key, w in words.items():
        value = titles[key]
        for n in range(1, len(w)):
            begins["".join(k for _, k, _ in w[:n])][key] = value
        # Written without spaces, the words the key leaves out are still there.
        aliases["".join(genre_words("".join(x for x, _, _ in w))[0][1:2])][key] = value
        for part in range(1, w[-1][2] + 1):
            tail = [k for _, k, p in w if p == part]
            if len(tail) >= 2 and len("".join(tail)) >= 8 and w[-1][0] not in GENERIC:
                aliases["".join(tail)][key] = value
    for title, genres, flags, _ in rows:
        if title.startswith("!"):
            continue
        low = title.lower().replace("'", "")
        for long, short in SHORT:
            if long in low:
                w = genre_words(low.replace(long, short))
                alias = "".join(k for _, k, _ in w)
                if len(alias) >= 4:
                    aliases[alias][title] = (genres, flags)
        # "Lion King, The" as TheLionKing: every word as it is written.
        joined = "".join(c for c in low.split(" (")[0] if c.isascii() and c.isalnum())
        if low.endswith(", the"):
            joined = "the" + joined[:-3]
        alias = joined.replace("s", "")
        if len(alias) >= 5:
            aliases[alias][title] = (genres, flags)
    entries = {key: [value, WHOLE | TITLE] for key, value in titles.items()}
    for key, by in begins.items():
        value = agreed(by.values(), 1 if len(by) < 4 else .9)
        if value and len(key) >= 7 and key not in entries:
            entries[key] = [value, WHOLE]
    for key, by in aliases.items():
        value = agreed(by.values(), 1)
        if value and key not in entries:
            entries[key] = [value, WHOLE]
    starts = {}
    for key in set(begins) | set(titles):
        values = list(begins.get(key, {}).values()) + ([titles[key]] if key in titles else [])
        if len(values) >= 4 and len(key) >= 4 or key in titles and len(words[key]) >= 2 and len(key) >= 7:
            value = agreed(values, .9)
            if value:
                starts[key] = value
    # A start says nothing new when the next shorter one says the same.
    said = set()
    for w in words.values():
        last = None
        for n in range(1, len(w) + 1):
            key = "".join(k for _, k, _ in w[:n])
            if key in starts:
                if starts[key] != last:
                    said.add(key)
                last = starts[key]
    for key, value in starts.items():
        if key not in said:
            continue
        if key not in entries:
            entries[key] = [value, START]
        elif entries[key][0] == value:
            entries[key][1] |= START
    for code, values in codes.items():
        entries["!" + code] = [agreed(values, 0) or (0, 0), WHOLE]
    return entries


def pack(entries):
    records, keys = {}, {}
    # Titles first: when two names have the same hash, the title keeps it.
    for key, ((genres, arcade), use) in sorted(entries.items(), key=lambda e: (not e[1][1] & TITLE, e[0])):
        hashed = genre_hash(key)
        if hashed in keys:
            if use & TITLE:
                raise ValueError(f"Hash collision: {keys[hashed]!r} and {key!r}")
            print(f"Left out, same hash as {keys[hashed]!r}: {key!r}")
            continue
        keys[hashed] = key
        records[hashed] = genres, arcade | use
    hashes = sorted(records)
    return (struct.pack("<4sI", b"RBN2", len(hashes)) + struct.pack(f"<{len(hashes)}I", *hashes)
            + bytes(records[h][0] for h in hashes) + bytes(records[h][1] for h in hashes))


def main():
    argparse.ArgumentParser(description=__doc__).parse_args()
    rows = read_labels(SOURCE.read_text(encoding="utf-8"))
    entries = build(rows)
    data = pack(entries)
    GENRES_TABLE.write_bytes(data)
    print(f"Success: {len(rows)} titles, {len(entries)} names, {len(data)} bytes: {GENRES_TABLE}")


if __name__ == "__main__":
    main()
