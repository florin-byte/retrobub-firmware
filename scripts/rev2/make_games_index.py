#!/usr/bin/env python3
"""Build the SD card games index described in docs/rev2/GAMES_INDEX.md."""

import argparse
from collections import Counter, defaultdict
from dataclasses import dataclass
import io
import json
import os
from pathlib import Path
import re
import struct
import tempfile
import unicodedata
from urllib.parse import quote
from urllib.request import urlopen

from PIL import Image, ImageChops, ImageDraw


SERIES = [
    "Pokemon", "Mario", "Zelda", "Sonic", "Kirby", "Metroid", "Donkey Kong",
    "Final Fantasy", "Mega Man", "Castlevania", "Street Fighter", "Tetris",
    "Wario", "Yoshi", "Fire Emblem", "Dragon Quest",
]
TAGS = dict(zip(
    ["Game-Bub.GB", "Game-Bub.GBA", "Retro-Bub.SMS", "Retro-Bub.GG", "Retro-Bub.Lynx",
     "Retro-Bub.MD", "Retro-Bub.SNES", "Retro-Bub.NES", "Retro-Bub.Saturn", "Retro-Bub.Jaguar",
     "Retro-Bub.Dreamcast"],
    ["GB", "GBA", "SMS", "GG", "LYNX", "MD", "SNES", "NES", "SAT", "JAG", "DC"],
))
# The folders of a console, by its tag: letters and digits only.
FOLDERS = {
    "GB": {"gb", "gameboy"}, "GBC": {"gbc", "gameboycolor"}, "GBA": {"gba", "gameboyadvance"},
    "SMS": {"sms", "mastersystem"}, "GG": {"gg", "gamegear"}, "MD": {"md", "megadrive", "genesis"},
    "SAT": {"saturn"}, "JAG": {"jaguar"}, "SNES": {"snes", "supernintendo", "superfamicom"},
    "NES": {"nes", "famicom"}, "LYNX": {"lynx"}, "PSX": {"psx", "ps1", "playstation"},
    "DC": {"dreamcast", "dc"}, "MEGA": {"megadrive", "md", "genesis"}, "N64": {"n64", "nintendo64"},
    "2600": {"2600", "atari2600", "a2600", "vcs"}, "3DO": {"3do"}, "COLE": {"colecovision", "coleco"},
    "WOND": {"wonderswan", "wonderswancolor", "ws", "wsc"},
    "NGPC": {"ngpc", "ngp", "neogeopocket", "neogeopocketcolor"},
    "PCEN": {"pcengine", "pcenginecd", "pce", "pcecd", "turbografx", "turbografx16", "tg16", "turbografxcd"},
    "NEOG": {"neogeo", "neogeoaes", "neogeomvs"}, "CPS1": {"cps1", "cps15"}, "CPS2": {"cps2"},
    "MINI": {"minimig", "minimig040", "amiga"}, "APPL": {"appleiigs", "apple2gs"},
    "MACL": {"maclc", "mac", "macintosh"}, "SEGA": {"segasys1", "segasystem1"},
    "TAIT": {"taitoasuka", "taito"}, "PICO": {"pico8"}, "SG10": {"sg1000"},
}
LIBRETRO = {
    ("Game-Bub.GB", "GB"): "Nintendo - Game Boy",
    ("Game-Bub.GB", "GBC"): "Nintendo - Game Boy Color",
    ("Game-Bub.GBA", "GBA"): "Nintendo - Game Boy Advance",
    ("Retro-Bub.SMS", "SMS"): "Sega - Master System - Mark III",
    ("Retro-Bub.GG", "GG"): "Sega - Game Gear",
    ("Retro-Bub.MD", "MD"): "Sega - Mega Drive - Genesis",
    ("Retro-Bub.SNES", "SNES"): "Nintendo - Super Nintendo Entertainment System",
    ("Retro-Bub.NES", "NES"): "Nintendo - Nintendo Entertainment System",
    ("Retro-Bub.Lynx", "LYNX"): "Atari - Lynx",
    ("Retro-Bub.Saturn", "SAT"): "Sega - Saturn",
    ("Retro-Bub.Jaguar", "JAG"): "Atari - Jaguar",
    ("Retro-Bub.PSX", "PSX"): "Sony - PlayStation",
    ("Retro-Bub.Dreamcast", "DC"): "Sega - Dreamcast",
}
NEVER_GAMES = {"sav", "srm", "cht", "bak", "json", "txt"}
NO_THUMB = 0xFFFFFFFF
TRAILING = re.compile(r"\s*(\([^()]*\)|\[[^\[\]]*\])\s*$")
INVALID_ART = re.compile(r'[&*/:`<>?\\|"]')


@dataclass
class Core:
    id: str
    name: str
    tag: str
    extensions: set


@dataclass
class Game:
    path: Path
    relative: str
    core: int
    title: str = ""
    key: str = ""
    thumb: int = NO_THUMB
    genres: int = 0
    arcade: int = 0


GENRES_TABLE = Path(__file__).resolve().parents[2] / "web/card/lib/genres.rbn"
GENRES = ["Platformer", "Action", "Adventure", "RPG", "Strategy", "Puzzle", "Racing", "Sports", "Fighting",
          "Beat 'em up", "Shooter", "Simulation", "Pinball", "Board & cards", "Music", "Arcade Classics"]
ARCADE = 16
# What an entry of the table is for: LISTS.md.
IS_ARCADE, WHOLE, START, TITLE = 1, 2, 4, 8
FOLDER_GENRES = [("arcade classic", (ARCADE,)), ("platform", (1,)), ("puzzle", (6,)), ("shooter", (11,)),
                 ("rpg", (4, 5)), ("racing", (8, 7)), ("fighting", (9, 10)),
                 ("pinball", (13,)), ("action adventure", (2, 3))]
ROMAN = dict(zip("ii iii iv vi vii viii ix xi xii xiii".split(), "2 3 4 6 7 8 9 11 12 13".split()))
DROP = {"the", "a", "an", "version"}
TAIL = {"demo", "hack", "test", "probe", "beta", "proto", "prototype", "english", "disc", "disk", "cd", "unl",
        "32x", "jap"}
PREFIXES = [p.split() for p in ["classic nes series", "classic nes", "famicom mini", "disney pixar", "disneys", "disney"]]
DISCS = {"cue", "chd", "gdi", "bin", "iso", "ccd", "cdi", "img"}


def file_stem(name):
    name = name.rsplit("/", 1)[-1]
    return name.rsplit(".", 1)[0] if "." in name else name


def genre_words(name):
    """The words of a title (LISTS.md): (word as written, word of the key, part of the title)."""
    name = unicodedata.normalize("NFKD", name).encode("ascii", "ignore").decode().lower()
    name = re.sub(r"[\(\[].*?[\)\]]", "", name)
    name = name.split(" # ", 1)[0]
    name = re.sub(r"^[0-9]{3} (?=[a-z])", "", name)
    name = re.split(r"\bv?[0-9]\.[0-9]+\b", name, maxsplit=1)[0]
    name = name.replace("'", "")
    words = []
    for part, text in enumerate(re.split(r" [-~/] |[:_] ", name)):
        found = re.findall(r"[a-z0-9]+|&", text)
        for prefix in PREFIXES:
            if found[:len(prefix)] == prefix:
                found = found[len(prefix):]
                break
        words += [(word, part) for word in found]
    result = []
    for word, part in words:
        word = "and" if word == "&" else word
        key = "" if word in DROP else ROMAN.get(word, word).replace("s", "")
        if key:
            result.append((word, key, part))
    return result


def genre_key(name, filename=True):
    return "".join(key for _, key, _ in genre_words(file_stem(name) if filename else name))


def genre_hash(key):
    value = 2166136261
    for byte in key.encode("ascii"):
        value = ((value ^ byte) * 16777619) & 0xFFFFFFFF
    return value


def read_genres(data=None):
    """The table: {hash: (genres, flags)}."""
    data = GENRES_TABLE.read_bytes() if data is None else data
    if len(data) < 8 or data[:4] != b"RBN2":
        raise ValueError("The genre table could not be read")
    count = struct.unpack_from("<I", data, 4)[0]
    if len(data) != 8 + count * 6:
        raise ValueError("The genre table has an invalid size")
    hashes = struct.unpack_from(f"<{count}I", data, 8)
    if any(a >= b for a, b in zip(hashes, hashes[1:])):
        raise ValueError("The genre table is not sorted")
    return dict(zip(hashes, zip(data[8 + count * 4:8 + count * 5], data[8 + count * 5:])))


def match_title(name, table):
    """The entry of the table for a title, or None: LISTS.md, "Finding a title"."""
    words = genre_words(name)
    keys = [key for _, key, _ in words]

    def find(parts, flag):
        entry = table.get(genre_hash("".join(parts))) if parts else None
        return entry if entry and entry[1] & flag else None

    entry = find(keys, WHOLE)
    if entry:
        return entry
    if len(words) == 1:
        entry = find(["!", words[0][0]], WHOLE)
        if entry:
            return entry
    # Words that say what kind of copy it is, and the number of the disc.
    while keys:
        if words[len(keys) - 1][0] in TAIL or re.fullmatch(r"(disc|disk|cd)[0-9]+", words[len(keys) - 1][0]):
            keys.pop()
        elif len(keys) > 1 and keys[-1].isdigit() and words[len(keys) - 2][0] in {"disc", "disk", "cd"}:
            keys.pop()
        else:
            break
    entry = find(keys, WHOLE)
    if entry:
        return entry
    # A number after a title: the next game of the same kind.
    if len(keys) > 1 and keys[-1].isdigit():
        entry = find(keys[:-1], TITLE)
        if entry:
            return entry
    # "2 Games in 1 - ": what follows is the name.
    skip = next((i + 2 for i in range(1, min(3, len(keys) - 2))
                 if words[0][0].isdigit() and words[i][0] == "in" and words[i + 1][0] == "1"), 0)
    words, keys = words[skip:], keys[skip:]
    # One part of the name, the longest first. The first one is mostly the name of a series: only
    # one whose games are alike says something.
    parts = defaultdict(list)
    for (_, key, part), _ in zip(words, keys):
        parts[part].append(key)
    if len(parts) > 1:
        first = min(parts)
        for part, text in sorted(parts.items(), key=lambda p: -len("".join(p[1]))):
            entry = find(text, START if part == first else WHOLE) if len("".join(text)) >= 7 else None
            if entry:
                return entry
    # The start of a series.
    for n in range(len(keys), 0, -1):
        entry = find(keys[:n], START)
        if entry:
            return entry
    # Two names with "and" between them.
    at = [i for i in range(len(keys)) if words[i][0] == "and"]
    for text in [keys[a + 1:b] for a, b in zip([-1] + at, at + [len(keys)])] if at else []:
        entry = find(text, TITLE) if len("".join(text)) >= 7 else None
        if entry:
            return entry
    return None


def folder_genres(name):
    return next((genres for word, genres in FOLDER_GENRES if word in name.lower()), ())


def is_core_folder(name, core):
    """Whether a folder with this name is the console's: "Mega Drive" is "megadrive"."""
    word = lambda text: re.sub(r"[^A-Za-z0-9]", "", text).lower()
    # A core without folder names of its own: the folder named as the last part of its id.
    return word(name) in FOLDERS.get(core.tag, {word(core.id.rsplit(".", 1)[-1])} - {""})


def core_folder(relative, core):
    """The place of the console's own folder in the path, or None."""
    return next((i for i, part in enumerate(relative.split("/")[:-1]) if is_core_folder(part, core)), None)


def game_folder(relative, core):
    parts, at = relative.split("/"), core_folder(relative, core)
    return parts[at + 1] if at is not None and at + 2 < len(parts) else ""


# Your own genres, /games/genres.txt: the bytes of a line and the lines that are used.
GENRE_LINE, GENRE_LINES = 512, 500


def plain(text):
    return re.sub(r"[^A-Za-z0-9]", "", text.replace("&", "and")).lower()


GENRE_NAMES = {plain(name): i + 1 for i, name in enumerate(GENRES)} | {"other": 0}


def read_own_genres(data):
    """{hash of the title: (genres, flags)} of the lines "Name = Genre, Genre"."""
    own, count = {}, 0
    for line in data.removeprefix(b"\xef\xbb\xbf").split(b"\n"):
        line = line.removesuffix(b"\r")
        try:
            text = line.decode("utf-8").strip()
        except UnicodeDecodeError:
            continue
        if len(line) > GENRE_LINE:
            continue
        line = text
        name, equals, genres = line.rpartition("=")
        if line.startswith("#") or not equals:
            continue
        ids = [GENRE_NAMES.get(plain(genre)) for genre in genres.split(",")]
        # "Tetris (World).gb" or "Tetris": an extension has no spaces, unlike "Dr. Mario".
        stem, dot, end = name.strip().rpartition(".")
        if not (dot and re.fullmatch(r"[A-Za-z0-9]{1,4}", end)):
            stem = name.strip()
        key = genre_key(stem, False)
        if None in ids or not key or count == GENRE_LINES:
            continue
        count += 1
        kinds = [i for i in ids if i not in (0, ARCADE)][:2] + [0, 0]
        own[genre_hash(key)] = kinds[0] | kinds[1] << 4, IS_ARCADE if ARCADE in ids else 0
    return own


def game_genres(relative, core, table, own={}):
    """Bytes 71 and 76 of the record of a game: LISTS.md, "The genre of a game"."""
    stem = file_stem(relative)
    entry = own.get(genre_hash(genre_key(stem, False)))
    if entry:
        return entry
    entry = match_title(stem, table)
    parts = relative.split("/")
    if entry is None and relative.rsplit(".", 1)[-1].lower() in DISCS and len(parts) > 1:
        # A disc with a name that says nothing, in a folder of its own.
        at = core_folder(relative, core)
        if at is not None and at < len(parts) - 2:
            entry = own.get(genre_hash(genre_key(parts[-2], False))) or match_title(parts[-2], table)
    genres, flags = entry or (0, 0)
    arcade = flags & IS_ARCADE
    folder = folder_genres(game_folder(relative, core))
    if folder == (ARCADE,):
        arcade = IS_ARCADE
    elif not genres and not arcade and folder:
        genres = folder[0] | (folder[1] << 4 if len(folder) > 1 else 0)
    return genres, arcade


# The lines of folders.txt, the bytes of a name, and the games a folder has to have to be offered:
# discs often have a folder for each game.
FOLDERS_MAX, FOLDER_NAME, FOLDER_GAMES = 32, 40, 3


def folder_name(name):
    return re.sub(r"^[0-9]+\s*", "", name).strip()


def read_folders(text):
    folders = {}
    for line in text.lstrip("\ufeff").splitlines():
        match = re.fullmatch(r"\s*([+-])\s+(.+?)\s*", line)
        if match:
            name = match[2]
            if len(name.encode("utf-8")) <= FOLDER_NAME and (name in folders or len(folders) < FOLDERS_MAX):
                folders[name] = match[1] == "+"
    return folders


def found_folders(games, cores, states):
    """The folders to offer, those with the most games first where there is no room for all."""
    counts = Counter()
    for game in games:
        name = game_folder(game.relative, cores[game.core])
        if name and not folder_genres(name) and folder_name(name):
            counts[folder_name(name)] += 1
    room = FOLDERS_MAX - len(states)
    new = [n for n in counts if n not in states and counts[n] >= FOLDER_GAMES and len(n.encode("utf-8")) <= FOLDER_NAME]
    new = sorted(new, key=lambda n: (-counts[n], n))[:room]
    return {name: count for name, count in counts.items() if name in states or name in new}


def folders_text(states):
    return "".join(f"{'+' if states[name] else '-'} {name}\n" for name in sorted(states))


def key_name(name):
    """A file name as it is compared: composed, without case."""
    return unicodedata.normalize("NFC", name).casefold()


def cue_files(path):
    """The names of the data files a .cue names, as key_name gives them."""
    try:
        text = path.read_bytes().decode("utf-8", errors="replace")
    except OSError:
        return set()
    names = re.findall(r'^\s*FILE\s+(?:"([^"]+)"|(\S+))', text, flags=re.IGNORECASE | re.MULTILINE)
    return {key_name(re.split(r"[\\/]", quoted or bare)[-1]) for quoted, bare in names}


def card_path(relative):
    """The path of a game as the console opens it: the file's own name, UTF-8, composed (macOS
    hands out decomposed names). It was written without its accents, and such a game was not
    found, or another file was started."""
    return unicodedata.normalize("NFC", relative).encode("utf-8")


def ascii_text(text):
    text = unicodedata.normalize("NFKD", text)
    return "".join(c if " " <= c <= "~" else "?" for c in text
                   if not unicodedata.combining(c))


def title_parts(stem):
    parts = []
    while True:
        match = TRAILING.search(stem)
        if not match:
            return stem.strip(), list(reversed(parts))
        parts.append(match.group(1))
        stem = stem[:match.start()]


def sort_key(title, series):
    key = re.sub(r"^the\s+", "", title.lower())
    for name in series:
        name = ascii_text(name).strip().lower()
        if name and re.search(r"(?<!\w)" + re.escape(name) + r"(?!\w)", key):
            return name + " " + key
    return key


def read_cores(card):
    cores = [Core("Game-Bub.GB", "Game Boy", "GB", {"gb"}),
             Core("Game-Bub.GB", "Game Boy Color", "GBC", {"gbc"}),
             Core("Game-Bub.GBA", "Game Boy Advance", "GBA", {"gba"})]
    root = card / "cores"
    for folder in sorted(root.iterdir()) if root.is_dir() else []:
        if not folder.is_dir() or folder.name.startswith(".") or folder.is_symlink():
            continue
        metadata = json.loads((folder / "core.json").read_text(encoding="utf-8"))["metadata"]
        # A core that opens no files (a test core) has no files.json and no games.
        files_json = folder / "files.json"
        files = json.loads(files_json.read_text(encoding="utf-8"))["files"] if files_json.exists() else []
        core_id, name = metadata["id"], metadata["name"]
        extensions = {ext.lower().lstrip(".") for item in files
                      if item.get("id") == 0 and item.get("user_selected") is True
                      for ext in item.get("extensions", [])}
        if core_id in {"Game-Bub.GB", "Game-Bub.GBA"}:
            continue
        if not core_id or len(core_id.encode("ascii")) > 31:
            raise ValueError("Core id must fit in 31 ASCII bytes: " + core_id)
        cores.append(Core(core_id, name, TAGS.get(core_id, core_id.rsplit(".", 1)[-1][:4].upper()),
                          extensions))
    if len(cores) > 64:
        raise ValueError("More than 64 core entries")
    return cores


def scan_games(card, cores):
    extensions = defaultdict(list)
    for i, core in enumerate(cores):
        for ext in core.extensions - NEVER_GAMES:
            extensions[ext].append(i)
    games, skipped = [], []
    for root, dirs, names in os.walk(card, followlinks=False):
        dirs[:] = sorted(d for d in dirs if not d.startswith(".")
                         and d.lower() not in {"cores", "games", "settings", "cheats"}
                         and not d.lower().startswith("system")
                         and not (Path(root) / d).is_symlink())
        visible = sorted(n for n in names if not n.startswith("."))
        # The data files of the discs in this folder: what its .cue files name. A .cue that
        # names nothing readable hides every .bin and .iso beside it, as none can be told apart.
        disc_data, unreadable_cue = set(), False
        for n in visible:
            if Path(n).suffix.lower() == ".cue":
                named = cue_files(Path(root) / n)
                disc_data.update(named)
                unreadable_cue = unreadable_cue or not named
        for name in visible:
            path = Path(root) / name
            ext = path.suffix.lower().lstrip(".")
            if ext not in extensions or path.is_symlink():
                continue
            relative = path.relative_to(card).as_posix()
            if ext in {"bin", "iso"} and (unreadable_cue or key_name(name) in disc_data):
                skipped.append((relative, "disc data: named by a .cue" if not unreadable_cue
                                else "disc data: folder contains a .cue that could not be read"))
                continue
            choices = extensions[ext]
            if len(choices) > 1:
                # The nearest recognized parent folder wins over a broader collection folder.
                for parent in reversed(path.relative_to(card).parts[:-1]):
                    matches = [i for i in choices if is_core_folder(parent, cores[i])]
                    if matches:
                        choices = matches
                        break
            if len(choices) != 1:
                skipped.append((relative, "ambiguous extension: " + ext))
                continue
            if len(card_path(relative)) > 255:
                skipped.append((relative, "path exceeds 255 bytes"))
                continue
            games.append(Game(path, relative, choices[0]))
    return games, skipped


def set_titles(games, cores, series):
    groups = defaultdict(list)
    for game in games:
        base, parts = title_parts(ascii_text(game.path.stem))
        groups[(cores[game.core].tag, base[:63].lower())].append((game, base, parts))
    for group in groups.values():
        differing = None
        if len(group) > 1:
            for i in range(max(len(parts) for _, _, parts in group)):
                if len({parts[i] if i < len(parts) else "" for _, _, parts in group}) > 1:
                    differing = i
                    break
        for game, base, parts in group:
            suffix = " " + parts[differing] if differing is not None and differing < len(parts) else ""
            game.title = base[:max(0, 63 - len(suffix))] + suffix[:63]
            game.key = sort_key(game.title, series)
    games.sort(key=lambda g: ("a" <= g.key[:1] <= "z", g.key,
                             cores[g.core].id, cores[g.core].tag, g.relative))


def art_name(stem):
    return INVALID_ART.sub("_", stem)


def find_art(directory, stem):
    if not directory.is_dir():
        return None
    wanted = art_name(stem)
    exact = directory / (wanted + ".png")
    if exact.is_file():
        return exact
    images = sorted(p for p in directory.iterdir() if p.suffix.lower() == ".png" and p.is_file())
    for path in images:
        if path.stem.lower() == wanted.lower():
            return path
    base = title_parts(wanted)[0].lower()
    return next((p for p in images if title_parts(p.stem)[0].lower() == base), None)


def thumbnail(data, size):
    with Image.open(io.BytesIO(data)) as source:
        art = source.convert("RGBA")
    art.thumbnail((size, size), Image.Resampling.LANCZOS)
    canvas = Image.new("RGBA", (size, size))
    canvas.paste(art, ((size - art.width) // 2, (size - art.height) // 2))
    pixels = [0 if a < 128 else 0x8000 | ((r >> 3) << 10) | ((g >> 3) << 5) | (b >> 3)
              for y in range(size) for x in range(size)
              for r, g, b, a in [canvas.getpixel((x, y))]]
    return struct.pack("<" + "H" * len(pixels), *pixels)


def console_picture(data, width, height):
    """A drawing of a console as an RBI1 picture: trimmed, scaled to fit, transparent around it."""
    with Image.open(io.BytesIO(data)) as source:
        art = source.convert("RGBA")
    if art.getextrema()[3][0] >= 128:
        # No transparency in the file: the flat colour of the corners is the background.
        flat = art.convert("RGB")
        for corner in [(0, 0), (art.width - 1, 0), (0, art.height - 1), (art.width - 1, art.height - 1)]:
            if flat.getpixel(corner) != (255, 0, 254):
                ImageDraw.floodfill(flat, corner, (255, 0, 254), thresh=40)
        alpha = Image.eval(ImageChops.difference(flat, Image.new("RGB", flat.size, (255, 0, 254))).convert("L"),
                           lambda v: 255 if v else 0)
        art.putalpha(alpha)
    box = art.getchannel("A").point(lambda a: 255 if a >= 128 else 0).getbbox()
    if box is None:
        raise ValueError("the picture is empty")
    art = art.crop(box)
    art.thumbnail((width, height), Image.Resampling.LANCZOS)
    pixels = [0 if a < 128 else 0x8000 | ((r >> 3) << 10) | ((g >> 3) << 5) | (b >> 3)
              for y in range(art.height) for x in range(art.width)
              for r, g, b, a in [art.getpixel((x, y))]]
    return struct.pack("<4sHH", b"RBI1", art.width, art.height) + struct.pack("<" + "H" * len(pixels), *pixels)


def make_consoles(cores, directory, width, height):
    """The pictures in `directory`, named after a core's id, its last part or its tag, by core id."""
    pictures, problems = {}, []
    files = {path.stem.lower(): path for path in sorted(directory.iterdir())
             if path.suffix.lower() in {".png", ".webp", ".jpg", ".jpeg"} and not path.name.startswith(".")}
    for core in cores:
        names = [core.id, core.id.rsplit(".", 1)[-1], core.tag]
        path = next((files[name.lower()] for name in names if name.lower() in files), None)
        if path is None or core.id in pictures:
            continue
        try:
            pictures[core.id] = console_picture(path.read_bytes(), width, height)
            print(f"  {core.id}: {path.name}", flush=True)
        except (OSError, ValueError) as error:
            problems.append((path.name, "console picture unavailable: " + str(error)))
    return pictures, problems


ART_LIST = "https://api.github.com/repos/libretro-thumbnails/{repo}/git/trees/master?recursive=1"
ART_FILE = "https://raw.githubusercontent.com/libretro-thumbnails/{repo}/master/Named_Boxarts/{name}"
# Covers that are not the game as it was sold are the last choice.
ART_LAST = ("virtual console", "beta", "proto", "demo", "sample", "pirate", "unl")
ART_REGIONS = ("usa", "world", "europe", "japan")


def art_system(game, cores):
    """The libretro-thumbnails set of a game: Game Boy Color games have their own."""
    core = cores[game.core]
    tag = "GBC" if core.id == "Game-Bub.GB" and game.path.suffix.lower() == ".gbc" else core.tag
    return LIBRETRO.get((core.id, tag))


def art_key(text):
    """A title as the cover sets and hand-made file names both reduce to."""
    text = ascii_text(text).lower().split(" # ")[0]
    text = re.sub(r"\b(the|a|disney's)\b", " ", text)
    text = re.sub(r"\b(classic nes|famicom mini)( series)?\b", "classic", text)
    return re.sub(r"[^a-z0-9]+", "", text.replace("&", "_"))


def art_listing(system, directory, opener, dry_run):
    """The names of the covers libretro-thumbnails has for a system (cached next to the covers)."""
    cache = directory / system / "Named_Boxarts.txt"
    if cache.is_file():
        return cache.read_text(encoding="utf-8").splitlines()
    url = ART_LIST.format(repo=quote(system.replace(" ", "_"), safe=""))
    try:
        with opener(url, timeout=60) as response:
            tree = json.loads(response.read().decode("utf-8"))["tree"]
        names = sorted(entry["path"][len("Named_Boxarts/"):-len(".png")] for entry in tree
                       if entry["path"].startswith("Named_Boxarts/") and entry["path"].lower().endswith(".png"))
    except (OSError, ValueError, KeyError, TypeError):
        return []
    if names and not dry_run:
        cache.parent.mkdir(parents=True, exist_ok=True)
        cache.write_text("\n".join(names) + "\n", encoding="utf-8")
    return names


def art_choices(stem, names):
    """The covers for a file name, best first: the same name, or the same title in the nearest release."""
    wanted = art_name(stem)
    if not names or wanted in names:
        return [wanted]
    lower = {name.lower(): name for name in names}
    if wanted.lower() in lower:
        return [lower[wanted.lower()]]
    base, parts = title_parts(wanted)
    key = art_key(base)
    same = [name for name in names if art_key(title_parts(name)[0]) == key]
    if not same and len(key) >= 6:
        # A shortened name ("mario kart"): the titles that begin with it.
        same = [name for name in names if art_key(title_parts(name)[0]).startswith(key)]
    if not same:
        return []
    own = {part.strip("()[]").lower() for part in parts}

    def score(name):
        tags = [part.strip("()[]").lower() for part in title_parts(name)[1]]
        text = " ".join(tags)
        region = next((i for i, region in enumerate(ART_REGIONS) if region in text), len(ART_REGIONS))
        return (any(word in text for word in ART_LAST), -len(own.intersection(tags)), region, len(name), name)

    return sorted(same, key=score)


def art_choice(stem, names):
    return next(iter(art_choices(stem, names)), None)


def art_fetch(system, name, opener):
    repo = quote(system.replace(" ", "_"), safe="")
    for _ in range(2):
        with opener(ART_FILE.format(repo=repo, name=quote(name + ".png", safe="")), timeout=30) as response:
            data = response.read()
        if data.startswith(b"\x89PNG") or len(data) > 400:
            return data
        # A cover shared by several releases is a link: the name of the real file.
        name = Path(data.decode("utf-8", "replace").strip()).stem
    return data


def make_thumbs(games, cores, directory, size, download, dry_run, skipped, opener):
    pictures, seen, listings = [], {}, {}
    wanted = [game for game in games if directory is not None and art_system(game, cores) is not None]
    for number, game in enumerate(wanted, 1):
        system = art_system(game, cores)
        boxarts = directory / system / "Named_Boxarts"
        path = find_art(boxarts, game.path.stem)
        try:
            data = path.read_bytes() if path else None
            if data is None and download:
                if system not in listings:
                    print(f"  {system}: reading the list of covers...", flush=True)
                    listings[system] = art_listing(system, directory, opener, dry_run)
                names = art_choices(game.path.stem, listings[system])[:4]
                if not names:
                    skipped.append((game.relative, "no cover with this title"))
                    continue
                for last, name in enumerate(names, 1):
                    print(f"  [{number}/{len(wanted)}] {name}", flush=True)
                    try:
                        data = art_fetch(system, name, opener)
                        # Decode before caching so an error page never becomes a cached PNG.
                        pixels = thumbnail(data, size)
                        break
                    except (OSError, ValueError):
                        # Some pictures in the sets do not decode: the next release has another.
                        if last == len(names):
                            raise
                if not dry_run:
                    boxarts.mkdir(parents=True, exist_ok=True)
                    (boxarts / (art_name(game.path.stem) + ".png")).write_bytes(data)
            elif data is not None:
                pixels = thumbnail(data, size)
            else:
                continue
            if pixels not in seen:
                seen[pixels] = len(pictures)
                pictures.append(pixels)
            game.thumb = seen[pixels]
        except (OSError, ValueError) as error:
            skipped.append((game.relative, "cover unavailable: " + str(error)))
    return struct.pack("<4sHHII", b"RBT1", size, size, len(pictures), 0) + b"".join(pictures)


def letter_table(keys):
    return [next((i for i, key in enumerate(keys)
                 if chr(letter).lower() <= key[:1] <= "z"), len(keys))
            for letter in range(ord("A"), ord("Z") + 1)]


# The most games in one list; the same number is in web/card/lib/binary.js.
MAX_GAMES = 8192


def make_index(games, cores):
    if len(games) > MAX_GAMES:
        raise ValueError(f"this card has {len(games):,} games and the list holds at most {MAX_GAMES:,}; "
                         "nothing was changed on the card")
    pool, records = bytearray(), bytearray()
    for game in games:
        path = card_path(game.relative)
        records.extend(struct.pack("<64sIHBBII", game.title.encode("ascii"), len(pool), len(path),
                                   game.core, game.genres, game.thumb, game.arcade))
        pool.extend(path)
    letters = letter_table([game.key for game in games])
    path_offset = 136 + len(cores) * 40 + len(records)
    console_offset = path_offset + len(pool)
    console_lists = bytearray()
    console_entries = bytearray()
    for core_index in range(len(cores)):
        # Two entries of one core (Game Boy and Game Boy Color) list the games of both.
        indices = [i for i, game in enumerate(games) if cores[game.core].id == cores[core_index].id]
        list_offset = len(cores) * 112 + len(console_lists)
        keys = [games[i].key for i in indices]
        console_entries.extend(struct.pack("<II26I", len(indices), list_offset,
                                           *letter_table(keys)))
        console_lists.extend(struct.pack("<" + "I" * len(indices), *indices))
    header = struct.pack("<4sHHHHIII26III", b"RBG1", 136, 40, 80, len(cores), len(games),
                         path_offset, len(pool), *letters, console_offset,
                         len(console_entries) + len(console_lists))
    table = b"".join(struct.pack("<32s8s", c.id.encode("ascii"), ascii_text(c.tag).encode("ascii")) for c in cores)
    return header + table + records + pool + console_entries + console_lists


def write_outputs(directory, index, thumbs, consoles=None, folders=None):
    directory.mkdir(parents=True, exist_ok=True)
    files = [("index.rbg", index), ("thumbs.rbt", thumbs)]
    if folders is not None:
        files.append(("folders.txt", folders))
    if consoles:
        (directory / "consoles").mkdir(exist_ok=True)
        files += [("consoles/" + core + ".rbi", data) for core, data in sorted(consoles.items())]
    staged = []
    try:
        for name, data in files:
            target = directory / name
            with tempfile.NamedTemporaryFile(dir=target.parent, prefix="." + target.name, delete=False) as out:
                staged.append((Path(out.name), target))
                out.write(data)
                out.flush()
                os.fsync(out.fileno())
        # The pictures are numbered by the index: an index beside the pictures of another one
        # shows wrong covers. So the old index goes first and the new one comes last; a run cut
        # short leaves no index, which the console says, and the next run puts right.
        (directory / "index.rbg").unlink(missing_ok=True)
        for temporary, target in sorted(staged, key=lambda pair: pair[1].name == "index.rbg"):
            os.replace(temporary, target)
    finally:
        for temporary, _ in staged:
            if temporary.exists():
                temporary.unlink()


def main(argv=None, opener=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("card", type=Path, help="SD card root or a copy of it")
    parser.add_argument("--thumbs-dir", type=Path, help="libretro-thumbnails root")
    parser.add_argument("--thumb-size", type=int, default=80, help="square thumbnail size, 1..128 (default: 80)")
    parser.add_argument("--series-file", type=Path, help="replace the built-in series list, one name per line")
    parser.add_argument("--download", action="store_true", help="download missing covers into --thumbs-dir")
    parser.add_argument("--consoles-dir", type=Path,
                        help="pictures of the consoles (GBA.png, Retro-Bub.Saturn.png, ...) for the Consoles screen")
    parser.add_argument("--console-size", default="96x64",
                        help="largest console picture, WxH (default: 96x64 for rev2; 192x128 for rev4)")
    parser.add_argument("--dry-run", action="store_true", help="scan and report without writing any files")
    parser.add_argument("--folders", action="store_true", help="enable new folders as lists in games/folders.txt")
    args = parser.parse_args(argv)
    if not args.card.is_dir():
        parser.error("card must be an existing directory")
    if not 1 <= args.thumb_size <= 128:
        parser.error("--thumb-size must be between 1 and 128")
    if args.download and args.thumbs_dir is None:
        parser.error("--download requires --thumbs-dir")
    size = re.fullmatch(r"(\d+)x(\d+)", args.console_size)
    if not size or not (1 <= int(size[1]) <= 192 and 1 <= int(size[2]) <= 128):
        parser.error("--console-size must be WxH, at most 192x128")
    if args.consoles_dir is not None and not args.consoles_dir.is_dir():
        parser.error("--consoles-dir must be an existing directory")
    try:
        series = args.series_file.read_text(encoding="utf-8").splitlines() if args.series_file else SERIES
        print("Reading cores and scanning games...")
        cores = read_cores(args.card)
        games, skipped = scan_games(args.card, cores)
        set_titles(games, cores, series)
        table = read_genres()
        path = args.card / "games/genres.txt"
        own = read_own_genres(path.read_bytes() if path.exists() else b"")
        for game in games:
            game.genres, game.arcade = game_genres(game.relative, cores[game.core], table, own)
        folders = None
        if args.folders:
            path = args.card / "games/folders.txt"
            states = read_folders(path.read_text(encoding="utf-8") if path.exists() else "")
            for name in found_folders(games, cores, states):
                states.setdefault(name, True)
            folders = folders_text(states)
        print("Preparing covers...")
        thumbs = make_thumbs(games, cores, args.thumbs_dir, args.thumb_size, args.download,
                             args.dry_run, skipped, opener or urlopen)
        index = make_index(games, cores)
        consoles = {}
        if args.consoles_dir is not None:
            print("Preparing the pictures of the consoles...")
            consoles, problems = make_consoles(cores, args.consoles_dir, int(size[1]), int(size[2]))
            skipped.extend(problems)
        if not args.dry_run:
            print("Writing games/index.rbg and games/thumbs.rbt...")
            write_outputs(args.card / "games", index, thumbs, consoles,
                          folders.encode("utf-8") if folders is not None else None)
        for tag, count in sorted(Counter(cores[g.core].tag for g in games).items()):
            print(f"{tag}: {count} games")
        print(f"Covers: {sum(g.thumb != NO_THUMB for g in games)}/{len(games)} games")
        print(f"Genres: {sum(bool(g.genres or g.arcade) for g in games)}/{len(games)} games")
        if args.consoles_dir is not None:
            print(f"Console pictures: {len(consoles)}")
        for path, reason in skipped:
            print(f"Skipped: {path}: {reason}")
        print("Success (dry run; nothing written)." if args.dry_run else "Success.")
        return 0
    except (OSError, ValueError, KeyError, TypeError) as error:
        print(f"Error: {error}")
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
