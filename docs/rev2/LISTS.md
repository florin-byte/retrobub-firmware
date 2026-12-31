# Lists, genres and folders of the Games screen

What the console, the setup page (`web/card`) and `scripts/rev2/make_games_index.py` agree on. The index itself is in
[GAMES_INDEX.md](GAMES_INDEX.md).

## Your own lists: `/games/lists/<name>.txt`

One text file per list; the name of the file is the name of the list. You can make them on a computer, and the console
writes the same files. `Favorites.txt` is the list Favorites.

    # Lines that start with # are comments.
    roms/gba/Advance Wars (USA).gba
    Sonic Adventure (USA).chd
    roms/snes/Puzzle/
    search: bomberman

- A path from the root of the card is that game.
- A name without a folder is the game with that file name, if only one game has it.
- A line that ends in `/` is every game in that folder and in the folders inside it.
- `search: text` is every game whose title contains the text, compared as the search of the Games screen does.

`\` counts as `/`; a leading `/` or a drive (`E:\`) is ignored; spaces around a line, Windows line ends and a UTF-8 mark
at the start are fine. Upper and lower case of A to Z do not matter. The old form "number, tab, path" is read too.

A path that is not in the index is looked for by its file name, as above, so a game that was moved to another folder is
found again. A line that finds nothing stays in the file. Nothing but the user's own choice removes a line.

Limits: 24 lists with Favorites; 500 lines that are not comments in a list (the rest is not used, and the console does not add more), at most 8 of
them `search:`; 24 characters in a name, without `/ \ : * ? " < > |` and not starting with a dot; 512 bytes in a line.
A list can show more than 500 games when it has folders or a search. Files that start with a dot are ignored; the
console writes a list to `.<name>.txt.new` first and then puts it in place, so a list is never half written. Lists,
genres and folders use the first 8,192 games of an index, the most the page and the script put in one.

When `lists/Favorites.txt` does not exist and `/games/favorites.txt` does, the console copies it once, without the
numbers. The old file stays.

## Genres: bytes 71 and 76 of a game record

The low half of byte 71 is the first genre, the high half the second, 0 for none:

    1 Platformer   2 Action      3 Adventure    4 RPG      5 Strategy
    6 Puzzle       7 Racing      8 Sports       9 Fighting 10 Beat 'em up
    11 Shooter     12 Simulation 13 Pinball     14 Board & cards   15 Music

Bit 0 of byte 76 is Arcade Classics, beside the genres: Pac-Man is an Action game and an Arcade Classic, and a
collection like Namco Museum is only the second. A game with neither is under Other.

The console shows a genre, Other or a folder from 3 games up, counted in the place you are in: all the games, or those
of one console. Your own lists and Favorites are always there.

### The genre of a game

The first of these that says something:

1. Your own genres, `/games/genres.txt`, for the file's name. Nothing else is looked at then.
2. The table of titles, for the file's name.
3. For a disc (`cue chd gdi bin iso ccd cdi img`) in a folder of its own: the same two for the name of the folder it is
   in. The console's own folder is not one.
4. The folder. When the name of the first folder under the console's folder (`roms/gba/<this one>/...`, only if the game
   is inside it) contains one of these words, in this order and without regard to case, a game without a genre gets its
   genres:

        platform: 1    puzzle: 6    shooter: 11    rpg: 4 5    racing: 8 7    fighting: 9 10    pinball: 13
        action adventure: 2 3

   A folder with `arcade classic` in its name makes every game in it an Arcade Classic, also those with a genre.

The console's folder is found by its name, with only the letters and digits: `Mega Drive` is `megadrive`. The names are in
`FOLDERS` in the script; a core that is not there has the folder named as the last part of its id.

## Your own genres: `/games/genres.txt`

When a game is under the wrong genre or under Other, write it here, one game per line, and scan the card again:

    # Lines that start with # are comments.
    Namco Museum = Arcade Classics
    Drill Dozer (USA).gba = Action, Puzzle
    My Homebrew = Other

The name is the name of the file, with or without the extension and what is in brackets, and counts for that game on every
console. After `=` come one or two genres, spelled as on the console, and Arcade Classics if you want it. `Other` takes
the genre away. A line with a genre that does not exist is not used. Limits: 500 lines that are used, 512 bytes in one; of
two lines for one game the last counts.

## The table of titles: `genres.rbn`

    0   4     magic "RBN2"
    4   4     number of titles (N)
    8   N*4   the hashes, in increasing order, u32 little-endian
    ... N     the genres of each, as in byte 71
    ... N     what each is for: 1 Arcade Classics, 2 WHOLE, 4 START, 8 TITLE

It is made by `scripts/rev2/make_genres.py` from `scripts/rev2/genres.txt`, a list of 28,000 titles with their genres that
can be read and corrected. The hash is 32-bit FNV-1a of a key, the words of a title joined without spaces:

1. Take what is after the last `/`, without the last extension.
2. Decompose (NFKD), keep only ASCII, lower case.
3. Remove every `(...)` and `[...]` up to the first closing one.
4. Remove everything from the first ` # `.
5. Remove three digits and a space at the start when a letter follows.
6. Remove everything from the first version number: a word made of an optional `v`, one digit, a dot and digits.
7. Remove apostrophes. Split into parts at ` - `, ` ~ `, ` / `, `: ` and `_ `, and each part into words of a-z and 0-9;
   `&` is the word `and`.
8. Remove from the start of each part one of: `classic nes series`, `classic nes`, `famicom mini`, `disney pixar`,
   `disneys`, `disney`.
9. Drop the words `the`, `a`, `an`, `version`; write `ii iii iv vi vii viii ix xi xii xiii` as numbers.
10. Remove every letter `s`: `Link's`, `Links` and `Link` are the same. A word with nothing left is dropped.

A name of one word is looked for once more as `!` and the word as it is written: the short file names of arcade games
(`!mslug`) and of old collections.

### Finding a title

The first that is in the table with the flag named here. An entry without a genre and without Arcade Classics is a file
known not to be a game.

1. The whole name: WHOLE; then the short name: WHOLE.
2. The name without the words at its end that only tell which copy it is (`demo hack test probe beta proto prototype
   english disc disk cd unl 32x jap`, `disc2`, `disc 2`): WHOLE.
3. Without a number at its end: TITLE. The next game of a series is mostly of the same kind.
4. `2 Games in 1` (any number, also `2 in 1`) at the start is left out from here on.
5. When the name has parts, each of at least 7 letters, the longest first: START for the first one, WHOLE for the others.
6. The words from the start, one fewer each time: START. These are series whose games are alike.
7. When there is an `and`, each name between them of at least 7 letters: TITLE.

The same title on two consoles is one entry. `scripts/rev2/tests/genre_keys.json` has examples that the script, the page
and the console are tested with.

## Folders as lists: `/games/folders.txt`

The first folder under a console's folder can be a list, the same one on every console that has it. A number and spaces
at the start of its name are not part of the name (`00 Top 20` is `Top 20`). A folder that gives a genre is not offered,
nor one with fewer than 3 games on the card: discs often have a folder for each game. The console shows it where it has 3.

    + Top 20
    + Hidden Gems
    - mbc1

`+` is shown as a list, `-` is not. A folder that is in neither is new, and the scan asks about it. At most 32
lines, 40 bytes in a name: longer names are not offered, and when there are more folders, those with the most games are.
Lines past the limits are not used.
