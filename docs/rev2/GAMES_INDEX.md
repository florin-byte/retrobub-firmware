# The games index on the SD card

The "Games" screen of the Retro Bub firmware lists every game on the card in one list, whatever
console it is for, with its box art, and starts the chosen game directly. The firmware does not scan
the card for this: it reads an index that a script writes on a computer
(`scripts/rev2/make_games_index.py`). The console only ever reads the page of the list that is on
screen, so the length of the list costs it no memory.

Everything is in the folder `/games` of the card:

| file | written by | what |
| --- | --- | --- |
| `index.rbg` | the script | the list of games, sorted |
| `thumbs.rbt` | the script | the box art, one small picture per game that has one |
| `consoles/<core id>.rbi` | the script (optional) | the picture of a console the firmware has none of |
| `recent.txt` | the firmware | the games played last |
| `favorites.txt` | the firmware | the games marked with X |

All numbers are little-endian. Texts are UTF-8, padded with zero bytes to their fixed length, and hold
only ASCII, U+0020..U+007E (the script drops an accent to its base letter, "Pokémon" becomes
"Pokemon", and writes `?` for any other character).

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
    71  1   flags, 0 for now
    72  4   index of its picture in thumbs.rbt, or 0xFFFFFFFF when it has none
    76  4   0 (reserved)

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

The firmware carries the pictures of the consoles it knows (`firmware/handheld/res/consoles`, made
from `assets/consoles` by `scripts/rev2/make_console_icons.py`): flat icons made to be read at 96 x 64,
a handheld as itself and a home console as its controller. They are read from the flash, take no
memory, and the card is not asked for them. Where they come from and their license:
`THIRD-PARTY.md`.

Only for a core the firmware does not know is a picture looked for on the card:
`/cores/<core id>/icon.rbi` first, then `/games/consoles/<core id>.rbi`, of at most 96 x 64 on rev2
and 192 x 128 on rev4 (a larger one is not shown). The script makes the second kind from the
pictures in `--consoles-dir` (PNG, WebP or JPEG), named after the core's id (`Someone.Else.png`), its
last part (`Else.png`) or its tag: the picture is trimmed to the console, scaled to fit
`--console-size` (96x64 unless given) and what is around the console becomes transparent, also when
the file has a flat background instead of transparency. Without one, such a core gets the picture of
an arcade cabinet. Its neighbors in the row always show the firmware's pictures.

Under the console's name the Easy menu shows the year it came out (a table in the firmware,
`ui/console_art.rs`) and how many games the index lists for its core: "Released 1989 · 312 games".
Each part is shown only when known: a core the firmware does not know has no year, and without an
index, or without games for the core, there is no count.

## `recent.txt`

Written by the firmware: one game per line, the game played last first, at most 10 lines. A line
is the game's number in the index, a tab and its path (as in the path pool). The script neither
reads nor writes it. After the index has been made again the firmware looks each path up: a game
that has moved gets its new number, one that is no longer in the index is left out.

## `favorites.txt`

Written by the firmware when X is pressed on a game of the Games screen: the same lines as
`recent.txt`, in the order the games were marked, at most 200. The screen lists them in the order
of the index (Y), and after A on a console only those of that console. They follow the index when
it is made again, as the games played last do.

## Which core plays a file

The script decides it once, when it writes the index. It reads `files.json` of every core under
`/cores` on the card: the extensions of the file with `"id": 0` and `"user_selected": true` are that
core's. The two built-in cores are not on the card: "Game-Bub.GB" takes `gb`, `gbc`, "Game-Bub.GBA"
takes `gba`. When two cores take the same extension (`bin`), the folder decides: the script has a
table of folder names per console (`sms`, `mastersystem`, `megadrive`, `genesis`, `saturn`, ...) and
looks at every folder on the way to the file; a file it cannot place is left out and listed at the
end of the run. For a disc with a `.cue`, only the `.cue` is listed, not the `.bin` files it names.
