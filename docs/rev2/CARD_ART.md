# Covers and console pictures for the Easy menu

The Easy menu has two screens. Games is one list with every game on your card, with its cover on the right. Consoles is
a row of your consoles, each with its picture.

![The Games screen](img/easy-games.png) ![The Consoles screen](img/easy-consoles.png)

The covers and the pictures are not in the firmware. They are on the SD card, and this page explains how they get there
and how you use your own.

## Two ways to make them

The first way is the setup page, in Chrome or Edge on a computer:

### 👉 <https://florin-byte.github.io/retrobub-firmware/web/card/>

You choose the SD card and press one button. It makes the list of games, downloads a cover for each game and gives each
console a standard picture. It also uses your own pictures, if you have any. How it works is in
[web/card/README.md](../../web/card/README.md).

The second way is on the console itself, with no computer: Tools, Scan card for games, A.

![Tools, Scan card for games](img/scan-start.png)

The console makes the list of games, then makes covers and console pictures from PNG files that you put on the card. It
has no internet, so it does not download anything.

Both ways write the same files, so you can use one after the other. Use the page when you want the covers found for
you, or when you have many games. Use the console when you added a few games, or when you already have your own
pictures.

## Your own cover for a game

Make a PNG picture and give it exactly the name of the game's file, with `.png` at the end instead of the game's
extension. Put it in the same folder as the game:

    roms/gba/Advance Wars (USA).gba     the game
    roms/gba/Advance Wars (USA).png     its cover

If you do not want pictures mixed with your games, make a folder named `Imgs` in the same place and put them there:

    roms/gba/Advance Wars (USA).gba
    roms/gba/Imgs/Advance Wars (USA).png

For a game on a disc, the name is that of its `.cue` or `.chd` file:

    roms/saturn/Some Game (USA).chd
    roms/saturn/Some Game (USA).png

These are the only two places where a cover is looked for. If another system kept your covers in folders of its own,
copy them to one of these two places, with the names of the games.

Then run Scan card for games on the console, or the setup page. A game that already has a cover keeps it; the scan only
makes what is missing. To replace a cover that is already made, put the new picture on the card and use the page, which
always takes your picture first.

What the picture has to be depends on who reads it. The console reads only PNG, and not the interlaced kind; if your
picture is a JPG, save it again as PNG or use the page, which also reads JPEG and WebP. The shape does not matter, the
picture keeps its proportions. The size does not have to be big: the cover is shown at 80 x 80 pixels, so about 500
pixels on the long side is plenty, and a smaller picture is made faster. The console refuses a picture wider than 1,000
pixels or with more than 4 million pixels in all. A picture it cannot read is skipped, and that game simply stays
without a cover.

## Your own picture for a console

The simple way is the setup page: in step 3, press Choose my own picture next to the console and pick a PNG. Remove my
picture puts the standard one back.

Without the page, put a PNG in the folder `games/consoles` on the card and run Scan card for games. The name of the file
is the short name you see next to a game in the Games list:

    games/consoles/GBA.png
    games/consoles/SNES.png

If two cores share that short name, use the name of the core's folder under `cores` instead, for example
`games/consoles/Retro-Bub.SNES.png`.

For the picture to look like the others, use one drawing of the console on a transparent background. The empty margin
around the drawing is cut away and the drawing is scaled to fit the place in the menu (96 x 64 pixels on rev2, 192 x 128
on rev4). If the picture has a filled background instead of a transparent one, the page removes the background, but the
console keeps it and the picture comes out as a rectangle. The limits are the same as for covers: PNG, not interlaced,
at most 1,000 pixels wide.

A console that already has a picture keeps it on a scan. To replace it from the console, delete its `.rbi` file from
`games/consoles` and scan again.

## Why a console shows a general picture

The firmware has only one picture inside, a general one. A console shows it when there is no picture for it on the card.

![A console with its picture, and the general picture](img/console-picture.png)

This happens right after you update from v0.7.0, because until then the pictures were inside the firmware; open the
setup page once and every console gets its picture. It also happens for a core that the page does not know. The list of
consoles it knows is in [`web/card/lib/tables.js`](../../web/card/lib/tables.js); for any other, give it your own
picture as described above. The console alone cannot fetch the standard pictures.

## How long it takes

I measured on a Game Bub rev2 with a 32 GB card that holds 1,081 games.

| What | Time |
| --- | --- |
| Setup page: the list, 101 of my own covers and 872 downloaded | 93 seconds, then 3 seconds to write the card |
| Console: the list of 1,081 games | 12 seconds |
| Console: one picture from a PNG | about 2.5 seconds |
| Console: 100 covers and 3 console pictures | about 4 minutes |

![The scan making covers, and the result](img/scan-covers.png)

On the console the time for one picture grows with its size: a 256 x 256 one takes under a second, a 512 x 800 one close
to four. While the pictures are being made you can press B to stop. The list is complete by then, the covers made so
far stay, and the next scan goes on with the rest.

The console can scan at most 3,072 games. Above that it says "Too many games for a scan", leaves the card as it was, and
you use the setup page, which takes up to 8,192 games.

## Where the standard pictures come from

They are in [`web/card/icons`](../../web/card/icons), copied unchanged from
[KyleBing/retro-game-console-icons](https://github.com/KyleBing/retro-game-console-icons), which its author publishes
under CC BY 4.0: free to copy, change and share, with credit. The exact version, and the one picture that is mine, are
named in [`web/card/icons/README.md`](../../web/card/icons/README.md). When that collection gains a console,
`scripts/rev2/update_console_icons.py` brings the new picture in. Nothing is fetched from there while you use the page.
