"""Byte-level checks for the SD card games index writer."""

import importlib.util
import io
import json
from pathlib import Path
import struct
import sys
from urllib.error import URLError

from PIL import Image
import pytest


SCRIPT = Path(__file__).resolve().parents[1] / "make_games_index.py"
SPEC = importlib.util.spec_from_file_location("make_games_index", SCRIPT)
writer = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = writer
SPEC.loader.exec_module(writer)


def put(root, name, data=b""):
    path = root / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)
    return path


def core(card, core_id, extensions):
    put(card, f"cores/{core_id}/core.json", json.dumps({
        "metadata": {"id": core_id, "name": core_id + " console"}}).encode())
    put(card, f"cores/{core_id}/files.json", json.dumps({"files": [
        {"id": 0, "user_selected": True, "extensions": extensions},
        {"id": 1, "user_selected": True, "extensions": ["bios"]},
        {"id": 0, "user_selected": False, "extensions": ["ignored"]},
    ]}).encode())


def png(size=(2, 2), color=(255, 0, 0, 255)):
    out = io.BytesIO()
    Image.new("RGBA", size, color).save(out, format="PNG")
    return out.getvalue()


def decode(card):
    data = (card / "games/index.rbg").read_bytes()
    magic, h, c, r, nc, ng, offset, length = struct.unpack_from("<4sHHHHIII", data)
    console_offset, console_length = struct.unpack_from("<II", data, 128)
    assert (magic, h, c, r) == (b"RBG1", 136, 40, 80)
    assert offset == 136 + nc * 40 + ng * 80
    assert console_offset == offset + length
    counts = [struct.unpack_from("<I", data, console_offset + i * 112)[0] for i in range(nc)]
    assert console_length == nc * 112 + sum(counts) * 4
    assert len(data) == console_offset + console_length
    cores = [struct.unpack_from("<32s8s", data, 136 + i * 40) for i in range(nc)]
    cores = [(a.rstrip(b"\0").decode(), b.rstrip(b"\0").decode()) for a, b in cores]
    table = writer.read_genres()
    records, paths = [], []
    for i in range(ng):
        rec = struct.unpack_from("<64sIHBBII", data, 136 + nc * 40 + i * 80)
        assert rec[0][-1] == 0
        assert rec[6] == 0
        paths.append(data[offset + rec[1]:offset + rec[1] + rec[2]].decode("utf-8"))
        core_id, tag = cores[rec[3]]
        console = writer.Core(core_id, '', tag, set())
        assert (rec[4], rec[6]) == writer.game_genres(paths[-1], console, table)
        records.append((rec[0].rstrip(b"\0").decode(), cores[rec[3]], rec[5]))
    assert length == sum(len(p.encode("utf-8")) for p in paths)
    assert data[offset:console_offset] == "".join(paths).encode()
    return data, cores, records, paths


def test_card_binary_contract(tmp_path, capsys):
    card, art = tmp_path / "card", tmp_path / "art"
    core(card, "Retro-Bub.MD", ["bin", "md", "sav", "txt"])
    core(card, "Retro-Bub.Saturn", ["cue", "bin", "iso"])
    core(card, "Example.Unknown", ["xyz"])
    names = ["roms/gb/2 Fast.gb", "roms/gb/Alpha.gb", "roms/gb/The Adventure.gb",
             "roms/gb/Dr. Mario (USA).gb", "roms/gb/Super Mario Land (Europe).gb",
             "roms/gba/Dr. Mario (USA).gba", "roms/gb/Zelda (USA) (Rev 1) [!].gb",
             "roms/gb/Zelda (USA) (Rev 2) [!].gb", "roms/gb/Pokémon.gb",
             "roms/gbc/Color.GBC", "roms/megadrive/Drive.bin",
             "roms/disc/Disc.cue", "roms/disc/Unused.iso", "Other.xyz"]
    for name in names:
        put(card, name, b'FILE "Track.bin" BINARY\n' if name.endswith(".cue") else b"")
    for name in ["roms/disc/Track.bin", "Unplaced.bin", "save.sav",
                 "notes.txt", "boot.bios", "no.ignored", ".hidden.gb", "._Apple.gb",
                 ".hidden/Hidden.gb", "cores/Hidden.gb", "games/Hidden.gb",
                 "settings/Hidden.gb", "cheats/Hidden.gb", "SYSTEM-data/Hidden.gb"]:
        put(card, name)
    put(card, "games/recent.txt", b"keep me\n")
    put(card, "games/consoles/existing.rbi", b"keep icon")
    box = art / "Nintendo - Game Boy/Named_Boxarts"
    put(box, "Dr. Mario (USA).png", png((2, 4)))
    put(art / "Nintendo - Game Boy Advance/Named_Boxarts", "Dr. Mario (USA).png", png((2, 4)))
    assert writer.main([str(card), "--thumbs-dir", str(art), "--thumb-size", "4"]) == 0
    data, cores, records, paths = decode(card)
    # A path is the file's own name, accents and all: the console opens it. A disc's data file
    # is left out because its .cue names it; the .iso beside it is a game of its own.
    assert set(paths) == set(names)
    assert cores == [("Game-Bub.GB", "GB"), ("Game-Bub.GB", "GBC"), ("Game-Bub.GBA", "GBA"),
                     ("Example.Unknown", "UNKN"), ("Retro-Bub.MD", "MD"), ("Retro-Bub.Saturn", "SAT")]
    titles = [r[0] for r in records]
    assert titles == ["2 Fast", "The Adventure", "Alpha", "Color", "Disc", "Drive", "Dr. Mario",
                      "Dr. Mario", "Super Mario Land", "Other", "Pokemon", "Unused", "Zelda (Rev 1)", "Zelda (Rev 2)"]
    assert records[3][1] == ("Game-Bub.GB", "GBC")
    assert records[5][1] == ("Retro-Bub.MD", "MD")
    expected_letters = [1, 3, 3, 4, 6, 6, 6, 6, 6, 6, 6, 6, 6, 9, 9, 10,
                        11, 11, 11, 11, 11, 12, 12, 12, 12, 12]
    assert data[24:128] == struct.pack("<26I", *expected_letters)
    console_offset, console_size = struct.unpack_from("<II", data, 128)
    assert console_offset + console_size == len(data)
    nc = len(cores)
    for core_index, expected_ids in enumerate([
            [i for i, record in enumerate(records) if record[1][0] == core[0]]
            for core in cores]):
        count, list_offset, *letters = struct.unpack_from("<II26I", data,
                                                          console_offset + core_index * 112)
        assert count == len(expected_ids)
        assert list_offset == nc * 112 + sum(
            sum(record[1][0] == cores[prior][0] for record in records) * 4
            for prior in range(core_index))
        actual_ids = list(struct.unpack_from("<" + "I" * count, data,
                                             console_offset + list_offset)) if count else []
        assert actual_ids == expected_ids == sorted(expected_ids)
        keys = [writer.sort_key(records[i][0], writer.SERIES) for i in expected_ids]
        expected_core_letters = [next((i for i, key in enumerate(keys)
                                       if chr(letter).lower() <= key[:1] <= "z"), count)
                                 for letter in range(ord("A"), ord("Z") + 1)]
        assert letters == expected_core_letters
    thumbs = (card / "games/thumbs.rbt").read_bytes()
    expected_pixels = [0, 0xFC00, 0xFC00, 0] * 4
    assert thumbs == struct.pack("<4sHHII16H", b"RBT1", 4, 4, 1, 0, *expected_pixels)
    assert [r[2] for r in records] == [0xFFFFFFFF] * 6 + [0, 0] + [0xFFFFFFFF] * 6
    assert (card / "games/recent.txt").read_bytes() == b"keep me\n"
    assert (card / "games/consoles/existing.rbi").read_bytes() == b"keep icon"
    assert sorted(p.name for p in (card / "games").iterdir()) == ["Hidden.gb", "consoles", "index.rbg", "recent.txt", "thumbs.rbt"]
    output = capsys.readouterr().out
    assert "Unplaced.bin: ambiguous" in output
    assert "Track.bin: disc data" in output
    assert "Covers: 2/14" in output
    # A second run replaces both outputs without changing their bytes.
    assert writer.main([str(card), "--thumbs-dir", str(art), "--thumb-size", "4"]) == 0
    assert (card / "games/index.rbg").read_bytes() == data
    assert (card / "games/thumbs.rbt").read_bytes() == thumbs


def test_alpha_threshold_and_scaling():
    image = Image.new("RGBA", (2, 1))
    image.putdata([(255, 255, 255, 127), (0, 255, 0, 128)])
    stream = io.BytesIO()
    image.save(stream, format="PNG")
    assert writer.thumbnail(stream.getvalue(), 2) == struct.pack("<4H", 0, 0x83E0, 0, 0)
    pixels = struct.unpack("<16H", writer.thumbnail(png((8, 4), (0, 0, 255, 255)), 4))
    assert pixels == (0,) * 4 + (0x801F,) * 8 + (0,) * 4


def test_art_matching(tmp_path):
    for name in ["Game (USA).png", "Game (Europe).png", "Mixed.PNG", "A_B_.png"]:
        put(tmp_path, name, png())
    assert writer.find_art(tmp_path, "Game (USA)").name == "Game (USA).png"
    assert writer.find_art(tmp_path, "mIxEd").name == "Mixed.PNG"
    assert writer.find_art(tmp_path, "Game (Japan)").name == "Game (Europe).png"
    assert writer.find_art(tmp_path, "A&B?").name == "A_B_.png"
    assert writer.art_name('&*/:`<>?\\|"') == "_" * 11


def test_dry_run_and_download(tmp_path, capsys):
    card, art = tmp_path / "card", tmp_path / "art"
    put(card, "A & B (USA).gb")
    put(card, "Missing.gb")
    calls = []

    def opener(url, timeout):
        calls.append((url, timeout))
        if "Missing" in url:
            raise URLError("offline")
        return io.BytesIO(png())

    args = [str(card), "--thumbs-dir", str(art), "--download"]
    assert writer.main(args + ["--dry-run"], opener=opener) == 0
    assert not art.exists()
    assert not (card / "games").exists()
    assert writer.main(args, opener=opener) == 0
    # No list of covers could be read (the opener gives a picture): the file's own name is asked for.
    assert calls[0][0] == "https://api.github.com/repos/libretro-thumbnails/Nintendo_-_Game_Boy/git/trees/master?recursive=1"
    assert ("https://raw.githubusercontent.com/libretro-thumbnails/Nintendo_-_Game_Boy/master/Named_Boxarts/A%20_%20B%20%28USA%29.png", 30) in calls
    assert (art / "Nintendo - Game Boy/Named_Boxarts/A _ B (USA).png").read_bytes() == png()
    _, _, records, _ = decode(card)
    assert records[0][2] == 0 and records[1][2] == 0xFFFFFFFF
    assert "offline" in capsys.readouterr().out


def test_paths_are_composed_and_a_cue_that_names_nothing_hides_its_folder(tmp_path):
    import unicodedata
    card = tmp_path / "card"
    core(card, "Retro-Bub.Saturn", ["cue", "bin", "iso"])
    # As macOS hands the name out: "e" and a combining accent.
    put(card, unicodedata.normalize("NFD", "roms/gb/Pokémon.gb"))
    put(card, "roms/saturn/a/Game.cue", b"REM nothing named here\n")
    put(card, "roms/saturn/a/Game.iso")
    put(card, "roms/saturn/b/Two.cue", b"file Two.BIN binary\n  FILE \"sub\\Two (Track 2).bin\" BINARY\n")
    put(card, "roms/saturn/b/two.bin")
    put(card, "roms/saturn/b/Two (Track 2).bin")
    put(card, "roms/saturn/b/Other.iso")
    assert writer.main([str(card)]) == 0
    _, _, _, paths = decode(card)
    assert set(paths) == {"roms/gb/Pokémon.gb", "roms/saturn/a/Game.cue", "roms/saturn/b/Two.cue",
                          "roms/saturn/b/Other.iso"}


def test_the_index_is_written_last(tmp_path, monkeypatch):
    card = tmp_path / "card"
    put(card, "Alpha.gb")
    put(card, "games/index.rbg", b"old index")
    put(card, "games/thumbs.rbt", b"old thumbs")
    seen = []
    real = writer.os.replace

    def replace(source, target):
        seen.append((Path(target).name, (card / "games/index.rbg").exists()))
        real(source, target)

    monkeypatch.setattr(writer.os, "replace", replace)
    assert writer.main([str(card)]) == 0
    # While the pictures are put in place there is no index beside them.
    assert seen == [("thumbs.rbt", False), ("index.rbg", False)]


def test_series_override_and_ascii_titles(tmp_path):
    card = tmp_path / "card"
    for name in ["Super Mario.gb", "Dr. Mario.gb", "The Alpha.gb", "Pokémon 雪.gb", "X" * 80 + ".gb"]:
        put(card, name)
    series = put(tmp_path, "series.txt", b"Alpha\n")
    assert writer.main([str(card), "--series-file", str(series)]) == 0
    _, _, records, _ = decode(card)
    assert [r[0] for r in records] == ["The Alpha", "Dr. Mario", "Pokemon ?", "Super Mario", "X" * 63]
    assert (card / "games/thumbs.rbt").read_bytes() == struct.pack("<4sHHII", b"RBT1", 80, 80, 0, 0)
    assert writer.sort_key("Sonicade", ["Sonic"]) == "sonicade"


def test_empty_card_and_dry_run_preserves_existing(tmp_path):
    put(tmp_path, "games/index.rbg", b"old index")
    put(tmp_path, "games/thumbs.rbt", b"old thumbs")
    assert writer.main([str(tmp_path), "--dry-run"]) == 0
    assert (tmp_path / "games/index.rbg").read_bytes() == b"old index"
    assert (tmp_path / "games/thumbs.rbt").read_bytes() == b"old thumbs"
    assert writer.main([str(tmp_path)]) == 0
    data, cores, records, paths = decode(tmp_path)
    assert len(cores) == 3 and not records and not paths
    assert data[24:128] == bytes(104)
    console_offset, console_length = struct.unpack_from("<II", data, 128)
    assert console_offset == len(data) - console_length and console_length == len(cores) * 112
    for i in range(len(cores)):
        count, list_offset, *letters = struct.unpack_from("<II26I", data, console_offset + i * 112)
        assert count == 0 and list_offset == len(cores) * 112 and letters == [0] * 26


def test_console_lists_include_each_core_and_empty_core(tmp_path):
    card = tmp_path / "card"
    core(card, "Retro-Bub.MD", ["md"])
    core(card, "Example.Empty", ["empty"])
    for name in ["roms/gb/Alpha.gb", "roms/gb/2 Fast.gb", "roms/md/Mario.md",
                 "roms/md/Zelda.md"]:
        put(card, name)
    assert writer.main([str(card)]) == 0
    data = (card / "games/index.rbg").read_bytes()
    console_offset, console_size = struct.unpack_from("<II", data, 128)
    _, _, _, _, nc, ng, path_offset, path_size = struct.unpack_from("<4sHHHHIII", data)
    assert console_offset == path_offset + path_size
    # The two entries of the Game Boy core (GB, GBC) each list its games: 2 + 2 + 0 (GBA) ...
    counts = [struct.unpack_from("<I", data, console_offset + i * 112)[0] for i in range(nc)]
    assert console_size == nc * 112 + sum(counts) * 4
    assert sum(counts) >= ng
    # Built-in cores are first; the remaining entries follow the sorted core table.
    cores = [struct.unpack_from("<32s", data, 136 + i * 40)[0].rstrip(b"\0").decode()
             for i in range(nc)]
    records_start = 136 + nc * 40
    titles = [struct.unpack_from("<64s", data, records_start + i * 80)[0]
              .rstrip(b"\0").decode() for i in range(ng)]
    record_cores = [struct.unpack_from("<B", data, records_start + i * 80 + 70)[0]
                     for i in range(ng)]
    for core_index, core_id in enumerate(cores):
        count, list_offset, *letters = struct.unpack_from("<II26I", data,
                                                          console_offset + core_index * 112)
        expected = [i for i, record_core in enumerate(record_cores) if cores[record_core] == core_id]
        assert count == len(expected)
        assert list_offset == nc * 112 + sum(
            struct.unpack_from("<I", data, console_offset + i * 112)[0] * 4
            for i in range(core_index))
        actual = list(struct.unpack_from("<" + "I" * count, data,
                                         console_offset + list_offset)) if count else []
        assert actual == expected == sorted(expected)
        keys = [writer.sort_key(titles[i], writer.SERIES) for i in expected]
        expected_letters = [next((i for i, key in enumerate(keys)
                                  if chr(letter).lower() <= key[:1] <= "z"), count)
                            for letter in range(ord("A"), ord("Z") + 1)]
        assert letters == expected_letters
        if core_id == "Example.Empty":
            assert count == 0 and letters == [0] * 26


@pytest.mark.parametrize("options", [["--download"], ["--thumb-size", "0"], ["--thumb-size", "129"]])
def test_invalid_options(tmp_path, options):
    with pytest.raises(SystemExit) as error:
        writer.main([str(tmp_path)] + options)
    assert error.value.code == 2
    assert list(tmp_path.iterdir()) == []


def test_download_finds_the_cover_of_another_release(tmp_path):
    card, art = tmp_path / "card", tmp_path / "art"
    put(card, "mario kart.gba")
    put(card, "Zelda DX (USA) (Rev 2).gbc")
    put(card, "Unknown Game.gba")
    listing = {
        "Nintendo_-_Game_Boy_Advance": ["Mario Kart - Super Circuit (USA)", "Mario Kart (Japan) (Virtual Console)",
                                        "Mario Kart (Europe)", "Mario Kart (USA)"],
        "Nintendo_-_Game_Boy_Color": ["Zelda DX (USA)", "Zelda DX (Japan)"],
    }
    calls = []

    def opener(url, timeout):
        calls.append(url)
        for repo, names in listing.items():
            if url == f"https://api.github.com/repos/libretro-thumbnails/{repo}/git/trees/master?recursive=1":
                tree = [{"path": f"Named_Boxarts/{name}.png"} for name in names] + [{"path": "Named_Snaps/x.png"}]
                return io.BytesIO(json.dumps({"tree": tree}).encode())
        if url.endswith("Mario%20Kart%20%28USA%29.png"):
            # A link to the real file.
            return io.BytesIO(b"Mario Kart (Europe).png")
        return io.BytesIO(png())

    assert writer.main([str(card), "--thumbs-dir", str(art), "--download"], opener=opener) == 0
    files = [url for url in calls if "raw.githubusercontent.com" in url]
    assert files == [
        "https://raw.githubusercontent.com/libretro-thumbnails/Nintendo_-_Game_Boy_Advance/master/Named_Boxarts/Mario%20Kart%20%28USA%29.png",
        "https://raw.githubusercontent.com/libretro-thumbnails/Nintendo_-_Game_Boy_Advance/master/Named_Boxarts/Mario%20Kart%20%28Europe%29.png",
        "https://raw.githubusercontent.com/libretro-thumbnails/Nintendo_-_Game_Boy_Color/master/Named_Boxarts/Zelda%20DX%20%28USA%29.png",
    ]
    assert (art / "Nintendo - Game Boy Advance/Named_Boxarts/mario kart.png").is_file()
    assert (art / "Nintendo - Game Boy Advance/Named_Boxarts.txt").read_text().splitlines()[0] == "Mario Kart (Europe)"
    # The second run asks for nothing that it has: the lists and the covers are kept.
    calls.clear()
    assert writer.main([str(card), "--thumbs-dir", str(art), "--download"], opener=opener) == 0
    assert calls == []



def test_console_pictures_are_trimmed_scaled_and_named_by_core(tmp_path):
    from PIL import Image, ImageDraw
    card = tmp_path / "card"
    (card / "roms" / "gba").mkdir(parents=True)
    (card / "roms" / "gba" / "A.gba").write_bytes(b"")
    art = tmp_path / "consoles"
    art.mkdir()
    # No transparency: a white sheet with a red console in the middle.
    sheet = Image.new("RGB", (400, 300), (255, 255, 255))
    ImageDraw.Draw(sheet).rectangle((100, 100, 299, 199), fill=(200, 0, 0))
    sheet.save(art / "gba.png")
    # Transparency: the same console on nothing.
    clear = Image.new("RGBA", (400, 300))
    ImageDraw.Draw(clear).rectangle((100, 100, 299, 199), fill=(0, 0, 200, 255))
    clear.save(art / "Game-Bub.GB.png")

    assert writer.main([str(card), "--consoles-dir", str(art)]) == 0
    for name, blue in [("Game-Bub.GBA.rbi", 0), ("Game-Bub.GB.rbi", 25)]:
        data = (card / "games" / "consoles" / name).read_bytes()
        magic, width, height = struct.unpack_from("<4sHH", data)
        assert (magic, width, height) == (b"RBI1", 96, 48) and len(data) == 8 + 96 * 48 * 2
        pixel = struct.unpack_from("<H", data, 8 + (24 * 96 + 48) * 2)[0]
        assert pixel & 0x8000 and pixel & 0x1F == blue
    assert not list((card / "games" / "consoles").glob(".*"))


def test_a_core_without_files_json_has_no_games(tmp_path):
    """A test core (a memory probe) has only core.json: it is listed with no games, the rest is indexed."""
    core(tmp_path, "Retro-Bub.Dreamcast", ["chd", "cue"])
    put(tmp_path, "cores/Retro-Bub.UmemTest150/core.json", json.dumps({
        "metadata": {"id": "Retro-Bub.UmemTest150", "name": "UmemTest 150"}}).encode())
    put(tmp_path, "roms/dreamcast/Sonic Adventure (USA).chd")
    cores = writer.read_cores(tmp_path)
    probe = next(c for c in cores if c.id == "Retro-Bub.UmemTest150")
    assert probe.extensions == set()
    games, skipped = writer.scan_games(tmp_path, cores)
    assert [cores[g.core].tag for g in games] == ["DC"] and not skipped


def test_a_card_with_too_many_games_is_refused():
    """8,192 games are a list; one more is an error, not a list the console cannot search."""
    from types import SimpleNamespace as N
    cores = [N(id="Game-Bub.GBA", tag="GBA")]
    games = [N(title="G", key="g", relative="roms/gba/g.gba", core=0, thumb=0, genres=0, arcade=0)
             for _ in range(writer.MAX_GAMES)]
    assert struct.unpack_from("<I", writer.make_index(games, cores), 12)[0] == 8192
    with pytest.raises(ValueError, match="8,193 games"):
        writer.make_index(games + games[:1], cores)


def test_shared_genre_keys():
    cases = json.loads((SCRIPT.parent / 'tests/genre_keys.json').read_text())
    assert len(cases) >= 60
    table = writer.read_genres()
    console = writer.Core('Game-Bub.GBA', 'GBA', 'GBA', {'gba'})
    assert writer.genre_hash('') == 0x811C9DC5
    assert writer.genre_hash('hello') == 0x4F9F2CAB
    for case in cases:
        assert writer.genre_key(case['filename']) == case['key'], case
        assert writer.genre_hash(case['key']) == case['hash'], case
        assert writer.game_genres(case['filename'], console, table) == (case['genres'], case['arcade']), case
    assert writer.genre_key('Addams Family, The (World)', filename=False) == 'addamfamily'
    assert writer.genre_key('Dr. Mario (USA)', filename=False) == 'drmario'
    assert writer.genre_key('Game v1.2', filename=False) == 'game'


def test_the_title_comes_before_the_folder_and_your_own_genres_before_both():
    console = writer.Core('Game-Bub.GBA', 'GBA', 'GBA', {'gba'})
    title = lambda value, flags=writer.WHOLE: {writer.genre_hash('game'): (value, flags)}
    genre = lambda path, table={}, own={}: writer.game_genres(path, console, table, own)
    assert genre('roms/gba/Racing/Game.gba', title(6)) == (6, 0)
    assert genre('roms/gba/Racing/Game.gba', title(0)) == (0x78, 0)
    assert genre('roms/gba/Racing/Game.gba') == (0x78, 0)
    assert genre('roms/gba/Racing/Game.gba', title(0, writer.WHOLE | writer.IS_ARCADE)) == (0, 1)
    assert genre('roms/gba/Arcade Classics/Game.gba', title(8)) == (8, 1)
    assert genre('roms/gba/Top 20/Racing/Game.gba') == (0, 0)
    assert genre('roms/gb/Racing/Game.gba') == (0, 0)
    assert genre('roms/gba/Action Adventure/Unknown.gba') == (0x32, 0)
    assert genre('roms/gba/Platform Puzzle/Unknown.gba') == (1, 0)
    # A disc whose name says nothing has the name of its folder, but not of the console's.
    assert genre('roms/gba/Game/CD1.CUE', title(6)) == (6, 0)
    assert genre('roms/gba/Game/CD1.gba', title(6)) == (0, 0)
    assert genre('roms/gba/CD1.cue', {writer.genre_hash('gba'): (6, writer.WHOLE)}) == (0, 0)
    own = writer.read_own_genres(b'\xef\xbb\xbf# mine\r\nGame (USA).gba = Puzzle, arcade classics\r\nDr. Mario=beat em up,RPG,Music\n'
                                 b'Nothing = Cooking\nbroken \xff = RPG\nQuiet=Other\nno genre\n' + b'x' * 512 + b'=RPG\n')
    assert own == {writer.genre_hash('game'): (6, 1), writer.genre_hash('drmario'): (0x4A, 0),
                   writer.genre_hash('quiet'): (0, 0)}
    assert genre('roms/gba/Racing/Game.gba', title(9), own) == (6, 1)
    assert genre('roms/gba/Racing/Quiet.gba', {}, own) == (0, 0)


def test_folders_flag_preserves_existing_choices(tmp_path):
    put(tmp_path, 'roms/gba/00 Top 20/Game.gba')
    put(tmp_path, 'roms/gb/Top 20/Game.gb')
    put(tmp_path, 'roms/gb/Top 20/Other.gb')
    put(tmp_path, 'roms/gba/One game/Disc.gba')
    for n in range(3):
        put(tmp_path, f'roms/gba/{"é" * 21}/{n}.gba')
    put(tmp_path, 'roms/gba/Hidden Gems/Game.gba')
    put(tmp_path, 'roms/gba/Racing/Game.gba')
    put(tmp_path, 'roms/gba/mbc1/Game.gba')
    original = b'\xef\xbb\xbf- Hidden Gems\r\n+ Old Folder\r\n- mbc1\r\n'
    path = put(tmp_path, 'games/folders.txt', original)
    assert writer.main([str(tmp_path)]) == 0
    assert path.read_bytes() == original
    assert writer.main([str(tmp_path), '--folders', '--dry-run']) == 0
    assert path.read_bytes() == original
    assert writer.main([str(tmp_path), '--folders']) == 0
    assert path.read_text() == '- Hidden Gems\n+ Old Folder\n+ Top 20\n- mbc1\n'
    cores = writer.read_cores(tmp_path)
    games, _ = writer.scan_games(tmp_path, cores)
    # A folder with a game or two, or with too long a name, is not offered; one that was chosen stays.
    assert writer.found_folders(games, cores, {}) == {'Top 20': 3}
    assert writer.found_folders(games, cores, {'mbc1': False}) == {'Top 20': 3, 'mbc1': 1}
    # With no room for all of them nothing stops: lines past the limits are left out.
    full = {str(i): True for i in range(32)}
    assert writer.found_folders(games, cores, full) == {}
    assert writer.read_folders(''.join(f'+ {i}\n' for i in range(40)) + '- 3\n+ ' + 'é' * 21) == {**full, '3': False}


def test_genre_generator():
    spec = importlib.util.spec_from_file_location('make_genres', SCRIPT.with_name('make_genres.py'))
    generator = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(generator)
    rows = generator.read_labels('# comment\nLion King, The\tP\nStreet Fighter II - The World Warrior\tF\tsf2 sf2a\n'
                                 + ''.join(f'Pinball Saga {n} - Part {c}\tN\n' for n, c in enumerate('bcdefg'))
                                 + 'Tool Disk\tx\nOld Games\tk\n!adv\tVA\n')
    data = generator.pack(generator.build(rows))
    assert data == generator.pack(generator.build(rows))
    table = writer.read_genres(data)
    match = lambda name: (writer.match_title(name, table) or (None,))[0]
    assert match('The Lion King') == match('THELIONKING') == match('Lion King 2') == 1
    assert match('sf2a') == match('Street Fighter II') == match('World Warrior') == 9
    assert match('Pinball Saga Forever') == 13
    assert match('adv') == 0x23 and match('Adv Thing') is None and match('Tool Disk') == 0
    genres, flags = writer.match_title('Old Games', table)
    assert genres == 0 and flags & writer.IS_ARCADE
    for line in ['Name', 'Name\tQ', 'Name\tPAV', 'Name\tP\ta\tb']:
        with pytest.raises((ValueError, IndexError)):
            generator.read_labels(line)
    # The table of the page and the console is the one these labels make.
    source = generator.SOURCE.read_text(encoding='utf-8')
    assert generator.pack(generator.build(generator.read_labels(source))) == writer.GENRES_TABLE.read_bytes()
    for broken in [b'', b'nope' + data[4:], data[:-1]]:
        with pytest.raises(ValueError):
            writer.read_genres(broken)