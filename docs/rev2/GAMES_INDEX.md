# The games index on the SD card

The "Games" screen of the Retro Bub firmware lists every game on the card in one list, whatever
console it is for, with its box art, and starts the chosen game directly. It reads an index made by
Tools, **Scan card for games**, the [Easy menu setup page](../../web/card/README.md), or the computer script
(`scripts/rev2/make_games_index.py`). The console only ever reads the page of the list that is on
screen, so the length of the list costs it no memory.

Everything is in the folder `/games` of the card:

| file | written by | what |
| --- | --- | --- |
| `index.rbg` | the scanner, web page or script | the list of games, sorted |
| `thumbs.rbt` | the scanner, web page or script | the box art, one small picture per game that has one |
| `consoles/<core id>.rbi` | the scanner, web page or script | the picture of a console |
| `recent.txt` | the firmware | the games played last |
| `lists/<name>.txt` | the user or the firmware | a list of games; `Favorites.txt` is the favorites ([LISTS.md](LISTS.md)) |
| `folders.txt` | the scanner, web page or script | the folders that are shown as lists |
| `favorites.txt` | older firmware | copied once to `lists/Favorites.txt`, then not used |

All numbers are little-endian. Texts are UTF-8, padded with zero bytes to their fixed length, and hold
only ASCII, U+0020..U+007E (the script drops an accent to its base letter, "Pokémon" becomes
"Pokemon", and writes `?` for any other character).

## Scanning on the console

Tools, Scan card for games, then A. The console goes through the card with the same rules as the script (which
core plays a file, discs, titles, the order), writes the list, and the Games screen and the Easy menu use it at
once. `recent.txt` and the lists are not changed. A game keeps the cover it had.

When the list is in place the same scan makes the pictures that are missing, from PNG files already on the card:
a cover for every game without one and a picture for every console without one. Where the files go and how long
it takes is in [CARD_ART.md](CARD_ART.md). B stops it (the button says Stop by then): the list is complete, the
covers made so far stay, and the next scan goes on with the rest.

The console has little memory, so the scan has limits. It can handle 3,072 games, because the games are sorted in
memory; above that it stops with "Too many games for a scan", the list on the card stays as it was, and the setup page
or the script makes the list instead (up to 8,192 games; above that they stop too and change nothing). A path longer
than 255 bytes, or a name that is not UTF-8, is left out. A folder under `/cores` without a `core.json` is ignored. And if there is no memory for the picture decoder, the scan ends with
the list alone.

The memory it uses is taken once at the start and given back at the end; nothing is taken per game or per folder.
The paths wait in a temporary file on the card, `/games/scan.tmp/pool`, which is removed afterwards.

What happens if the power goes: the new list is written next to the old one (`index.rbg.new`) and the old one is
kept as `index.rbg.old` until the new one has its name. FAT cannot swap two names in one step, so a power loss at
the wrong moment can leave only the backup; the firmware puts it back at the next start. A cover is added to
`thumbs.rbt` and counted there before its game points to it, so at most the cover being made is lost.

## `index.rbg`

    offset  size  what
    0       4     magic "RBG1"
    4       2     header size in bytes (H = 136)
    6       2     size of a core entry (C = 40)
    8       2     size of a game record (R = 80)
    10      2     number of cores (NC, at most 64)
    12      4     number of games (NG)
    16      4     offset of the path pool from the start of the file
    20      4     size of the path pool in bytes
    24      104   letter table: 26 entries of 4 bytes, for 'A'..'Z': the index of the first game whose
                  sort key starts with that letter or a later one (NG when there is none). Games
                  whose key starts with anything else (digits) come first, before 'A'.
    128     4     offset of the console lists from the start of the file
    132     4     size of the console lists in bytes
    H       NC*C  the cores
    ...     NG*R  the games, in the order they are shown
    ...           the path pool
    ...           the console lists

The console lists follow the path pool. They let the firmware show the games for one core without
walking all game records. First come NC entries of 112 bytes, in core-table order:

    0   4   number of games for this core
    4   4   offset of this core's list from the start of the console-lists section
    8   104 letter table: 26 entries of 4 bytes, for 'A'..'Z', the position in this core's list
             of the first game whose sort key starts with that letter or a later one (the number
             of games for this core when there is none)

After the entries come the lists, one per entry in the same order. Each list contains the game
indices in the index, as little-endian 32-bit integers in increasing order. A list holds the games
of every entry with the same core id: "Game-Bub.GB" is in the table twice, with the tags GB and GBC,
and both entries list the games of both. An entry without games has a zero count and a letter table
filled with zeroes.

A core entry (40 bytes):

    0   32  the core's id, as in its core.json and its folder under /cores ("Retro-Bub.Saturn"),
            or "Game-Bub.GB" / "Game-Bub.GBA" for the two built-in cores
    32  8   the console's tag shown next to a title, at most 4 characters ("GB", "GBA", "SMS", "SAT")

A game record (80 bytes):

    0   64  the title shown (at most 63 bytes and a zero)
    64  4   offset of the game's path in the path pool
    68  2   length of the path in bytes (at most 255)
    70  1   index of its core in the table of cores
    71  1   genres: low nibble first, high nibble second, 0 for none (see LISTS.md)
    72  4   index of its picture in thumbs.rbt, or 0xFFFFFFFF when it has none
    76  1   bit 0: one of the Arcade Classics (see LISTS.md)
    77  3   0 (reserved)

A path in the pool is relative to the root of the card, with `/` between folders and no leading `/`
(`roms/gba/Game (USA).gba`); it is not zero-terminated. Unlike the other texts it is not limited to
ASCII: it is the name of the file as it is on the card, in UTF-8 (composed, NFC), so that the console
can open it. The path is the file the user would have
chosen in the core's file list: for a disc, the `.cue`.

### The order

The games are sorted by a key that the script makes from the title: lower case, without a leading
"The ", and, for a game of a known series, the name of the series put first. So "Super Mario World"
and "Dr. Mario" stand together under M. The series are a plain list of words in the script
(`SERIES`), matched as whole words in the title; `--series-file` replaces it. Two files of the same
game for two consoles are two entries, next to each other.

## `thumbs.rbt`

    0   4   magic "RBT1"
    4   2   width of a picture in pixels (W, at most 128)
    6   2   height (Ht, at most 128)
    8   4   number of pictures
    12  4   0 (reserved)
    16      the pictures, W*Ht pixels of 2 bytes each, row by row from the top

A pixel is ARGB1555: bit 15 = opaque, bits 14..10 red, 9..5 green, 4..0 blue. A transparent pixel is
0x0000. The box art keeps its proportions: it is scaled to fit in W x Ht, centered, and the rest is
transparent. The default is 80 x 80.

## `consoles/<core id>.rbi`

One picture, shown for the core in the list of cores:

    0   4   magic "RBI1"
    4   2   width
    6   2   height
    8       width*height pixels, as above

The firmware looks for a core's picture on the card, in this order:

1. `/games/consoles/<core id>.rbi`: the one the setup page, the scan or the script made, or your own;
2. `/cores/<core id>/icon.rbi`: one that the core brings with it.

It can be at most 96 x 64 on rev2 and 192 x 128 on rev4; a larger one is not shown. Without either file the core
gets the one picture the firmware has, an arcade cabinet (`firmware/handheld/res/consoles/Other.rbi`).

The setup page puts a standard picture there for every console it knows, and takes your own PNG instead if you
give it one; see [CARD_ART.md](CARD_ART.md). The script makes them from the pictures in `--consoles-dir` (PNG,
WebP or JPEG), named after the core's id (`Someone.Else.png`), its last part (`Else.png`) or its tag: the picture
is trimmed to the console, scaled to fit `--console-size` (96x64 unless given) and what is around the console
becomes transparent, also when the file has a flat background instead of transparency.

Under the console's name the Easy menu shows the year it came out (a table in the firmware,
`ui/console_art.rs`) and how many games the index lists for its core: "Released 1989 · 312 games".
Each part is shown only when known: a console the firmware has no year for shows none, and without an
index, or without games for the core, there is no count.

## `recent.txt`

Written by the firmware: one game per line, the game played last first, at most 10 lines. A line
is the game's number in the index, a tab and its path (as in the path pool). The script neither
reads nor writes it. After the index has been made again the firmware looks each path up: a game
that has moved gets its new number, one that is no longer in the index is left out.

## Which core plays a file

The script decides it once, when it writes the index. It reads `files.json` of every core under
`/cores` on the card: the extensions of the file with `"id": 0` and `"user_selected": true` are that
core's. The two built-in cores are not on the card: "Game-Bub.GB" takes `gb`, `gbc`, "Game-Bub.GBA"
takes `gba`. When two cores take the same extension (`bin`), the folder decides: the script has a
table of folder names per console (`sms`, `mastersystem`, `Mega Drive`, `genesis`, `saturn`, ...) and
looks at every folder on the way to the file; a file it cannot place is left out and listed at the
end of the run. For a disc with a `.cue`, only the `.cue` is listed, not the `.bin` files it names.

Genre IDs, title keys and folder rules are specified in [LISTS.md](LISTS.md).
Use `--folders` to enable new folder lists in `/games/folders.txt`; existing choices are kept.
Without this option the script leaves that file alone.
