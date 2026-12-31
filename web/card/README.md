# The Easy menu setup page

### 👉 <https://florin-byte.github.io/retrobub-firmware/web/card/>

The Easy menu of the Retro Bub firmware shows all your games in one list, with covers, and your consoles in a row, with
pictures. For that the console needs three things on the SD card: the list of games, a cover for each game and a
picture for each console. This page makes them, from the games that are already on your card.

That is all it does. It does not put games or cores on the card, it does not format the card and it does not install
firmware. Your games, your saves, your recent games and your favorites are not touched.

## What you need

A computer with Chrome or Edge, and the SD card in that computer, in a card reader or with the console in SD card mode.
The page does not work on a phone, in Safari or in Firefox, because those browsers cannot write to a folder. There is
nothing to install.

## How to use it

Put the SD card in the computer and open the link above. In step 1 press the button and choose the SD card itself, not
a folder on it; the browser asks if the page may read and change the files, and you allow it. If Chrome refuses a whole
drive, drag the card from Finder or Explorer onto the page instead.

After reading the card, the page shows the folders you keep your games in (`Top 20`, `Hidden Gems`...) and how many games
each has. Tick the ones you want to see as lists on the console. Folders named after a genre, such as `Puzzle`, are not in
this choice: they already tell the genre of the games the table does not know. Folders with one or two games are left out too.

The page also gives every game its genre, from a table of about 28,000 titles. If one is wrong, you can
correct it in `games/genres.txt` ([how](../../docs/rev2/LISTS.md)). The lists you made (`games/lists` on the
card) are not changed; at the end the page tells you if a line in them finds no game.

Step 2 is optional. If you keep covers in a folder on the computer, choose that folder and the page uses them before it
downloads anything.

In step 3 choose your board, rev2 or rev4, so the console pictures are made in the right size. Here you can also give a
console a picture of your own.

In step 4 press Prepare card and wait. The page finds your games, gets the covers and, at the end, writes everything on
the card. On my card, with 1,081 games, it took a minute and a half. When it says the card is ready, eject the card,
put it back in the console and open Games or Consoles.

The list holds up to 8,192 games. With more than that the page tells you and changes nothing on the card.

Come back to the same page every time you add games. It keeps what it made last time and only works on what is new.

## Where a cover comes from

For each game the page takes the first picture it finds, looking in this order. First, a picture of yours next to the
game, with the game's name:

    roms/gba/Advance Wars (USA).gba     the game
    roms/gba/Advance Wars (USA).png     its cover

Then a picture of yours in a folder named `Imgs` next to the game (`roms/gba/Imgs/Advance Wars (USA).png`). Then a
picture with the game's name in the folder on the computer that you chose in step 2. Then the cover the card already
had for that game from last time. And only at the end a cover downloaded from
[libretro-thumbnails](https://github.com/libretro-thumbnails), found by the name of the game.

So your own pictures always win, and they can be PNG, JPEG or WebP. They are only read, never moved or changed. If you
want fresh downloads instead of the covers from last time, tick Download all covers again.

A game whose cover is not found anywhere stays without one. The report at the end, which is also saved on the card as
`games/index-report.txt`, tells you which games those are.

## Console pictures

Every console in the Easy menu gets a picture. Unless you say otherwise it is the standard one that comes with this
page. In step 3, Choose my own picture on a console takes a PNG of yours instead, and Remove my picture puts the
standard one back. The best picture is a drawing of the console on a transparent background, so it looks like the others.

The page knows the consoles listed in `lib/tables.js`. A core for a console that is not there gets no standard picture
and no downloaded covers; give it your own, or it shows the general picture of the firmware.

The standard pictures are from
[KyleBing/retro-game-console-icons](https://github.com/KyleBing/retro-game-console-icons) (CC BY 4.0), copied
unchanged; `JAGUAR.png` is mine. [icons/README.md](icons/README.md) has the exact version.

## Is it safe for my card?

The page writes only in the folder `games` of the card: the list (`index.rbg`), the covers (`thumbs.rbt`), the console
pictures (`games/consoles`), folder choices (`folders.txt`) and the report. Nothing is written until everything is
ready, so if you press Cancel while it works, the card stays as it was.

If the writing itself fails, for example because the card came loose, keep the page open, put the card back and press
Write again. It writes what it had already prepared, without starting over.

## What goes over the internet

Nothing of yours is uploaded. The page asks GitHub for the lists of covers and for the covers themselves, so GitHub sees
the names of the games it looks for, and that is all. Once the page and its genre table are loaded, it can use your
own pictures without cover downloads.
If the genre table cannot be read, it stops before writing.

GitHub lets one address ask for a limited number of lists in an hour. If you reach that limit the page tells you and
goes on with what it can; run it again later for the rest.

If you want to change the page's code, see [DEVELOPING.md](DEVELOPING.md).
