# Retro Bub firmware for the Game Bub

This is my firmware for the [Game Bub](https://github.com/elipsitz/gamebub). It includes Eli's changes up to firmware
1.1.0 with the things I added and fixed. The repo also has the FPGA framework and the built-in cores (boot, Game Boy / Game Boy
Color and Game Boy Advance) with my fixes, so you can build all of it. It is not the official Game Bub firmware.

## Easy menu setup page

### 👉 <https://florin-byte.github.io/retrobub-firmware/web/card/>

This page makes the Games list, the genres, the covers and the console pictures for the Easy menu, from the games you already
have on your SD card. Open it in Chrome or Edge on a computer, every time you add games. It is explained below.

The firmware files are in the [releases](../../releases).

## Update v0.10.0 (2 Jan 2027)

### A picture behind the menus

You can now have a wallpaper. It stays behind all the menus, and the lists and buttons are drawn over it:

![The Easy menu with the Royal theme and the Green hill wallpaper](docs/rev2/img/easy-menu.png)

One picture, Green hill, comes with the firmware. To turn it on, go to Settings, General, Wallpaper:

![Wallpaper and Theme in Settings](docs/rev2/img/settings-look.png)

To use your own pictures, make a folder named `wallpaper` on the SD card and copy them there as JPG files:

    wallpaper/Sunset.jpg
    wallpaper/Mountains.jpg

They show up in the same place in Settings, by name. Any size works, the console cuts the picture to fit the screen. Calm pictures look better than busy ones, because the text is easier to read over them. If the console says it cannot use a picture, save it again as a normal JPG, not a "progressive" one.

The console copies the picture you choose into its own memory, so the menus do not get slower and the picture stays there even if you change the card. You see it only in the menus, not in games. To go back to how it was, choose None.

**The idea and the first version of the wallpaper came from Toady M, who tried it on this firmware and sent it to me. Thank you!**

### All the themes are new

Until now a theme was only a set of colors. Now each one has its own boxes, buttons and bars. The six you know, Game Bub, DMG, GBC, GBA, NES and Sky, are drawn again, and there are four new ones: Royal, Glass, Picnic and Desktop.

Here are nine of them with the same wallpaper. From left to right: Game Bub, DMG and GBC, then GBA, NES and Sky, then Royal, Glass and Picnic.

![Nine themes in the Easy menu](docs/rev2/img/themes-menu.png)

Each theme has a dark version too. You turn it on with Dark Mode, in Settings, General:

![The same nine themes in Dark Mode](docs/rev2/img/themes-dark.png)

And this is the Consoles screen in Royal, Glass and Picnic:

![The Consoles screen in Royal, Glass and Picnic](docs/rev2/img/themes-consoles.png)

You choose the theme in Settings, General, Theme. They work with or without a wallpaper, in the Classic menu and in the Easy menu. If you made your own theme with a `theme.txt` file, it still works.

### The Desktop theme

This one is different from the others. The first screen has a Start menu and a bar at the bottom, and every other screen opens in a window:

![The Desktop theme: the Start menu, Games, Consoles and Lists](docs/rev2/img/theme-desktop.png)

The buttons do the same things as in the other themes. Choose it in Settings, General, Theme, Desktop. It looks best with Green hill behind it.

### The logo moves out of the way

Without a wallpaper the logo is in the middle of the first screen. With a wallpaper it moves to the bar at the top, so you can see the picture:

![The logo without a wallpaper and with one](docs/rev2/img/wallpaper-logo.png)

If you want it always in the same place, use Settings, General, Menu Logo: Auto, Center or Top Bar.

### Leaving a game is fast now

When you left a game, the console sometimes stayed several seconds before the menu came back. On my card, leaving a Jaguar game took 9 seconds. Now it takes less than one.

The time was lost when the console saved your progress. To write a file it needs a free place on the card, and it was looking for one from the start of the card, every time. On a big card with many games this is slow. Now it finds a free place once, when you turn the console on, and remembers it. Also, if your save did not change, it is not written again.

Saves are also safer. If the power goes off while the console is writing one, it finds the good copy by itself the next time you start the game. As before, the previous version of a save stays next to it as a `.bak` file.

### Also fixed

When you moved fast in the Consoles screen, one of the three pictures could be missing for a moment. Now all three are there.

Versions 0.8.0 and 0.9.0 wrote a file named `dc_diag.txt` on the card when you played Dreamcast games. It was for my own tests and it should not have been in a public version. It is gone now. If you have this file on your card, you can delete it.

### How to install

On rev4, copy `retrobub-firmware-rev4.uf2` to the console in DFU mode, the same way as with Eli's updates. On rev2, use `retrobub-firmware-rev2-espflash.zip` and follow the README inside it; take the full backup it describes first, and do step 4 too, because the logo is now drawn by the firmware and the built-in boot core is new.

If the folder `system` on your card has `boot.bit.hs`, `gameboy.bit.hs` or `gba.bit.hs` from an older package, move them away, because the console uses them instead of the ones in the firmware. With an old `boot.bit.hs` you would see the old logo behind the menus.

If you come from v0.9.0, this is all. Your games list, covers, lists and saves stay as they are. If you come from v0.8.0, make the games list again once, with Tools, Scan card for games, to get the genres and the folders. If you come from v0.7.0 or older, use the setup page once and choose your board in step 3, because it puts the pictures of the consoles on the card:

#### 👉 <https://florin-byte.github.io/retrobub-firmware/web/card/>

Game Boy, Game Boy Color, Game Boy Advance and the Dual Core Link files are the same as in v0.5.0. If you have the Dual Core Link files on the card, keep them. If you do not know what they are, you do not need them; they are explained [below](#what-are-the-retrobub-dualcore-files).

### What I tested

I use the rev2 firmware on my consoles: the themes, the wallpaper, and leaving games on Jaguar, Saturn, Dreamcast, SNES and Lynx. I do not have a rev4, so the rev4 file is built from the same source but I have not run it. If you try it, tell me how it goes.

The pictures on this page are made on a computer by the same code that draws the menus on the console, with an example list of games. The colored blocks are in place of the covers.

### Credits

Thanks to Toady M for the wallpaper, to Eli Lipsitz, to ModRetro for the open Chromatic link protocol, and to the contributors credited in THIRD-PARTY.md. No games, BIOS or saves are included.

## Update v0.9.0 (31 Dec 2026)

### Lists in the Games screen

The Easy menu (Settings, Menu, Easy) has a Games screen with every game on your card in one list. With a few hundred games that list gets long, so now you can split it into smaller ones. In Games, press **Y**:

![The lists over the games](docs/rev2/img/lists-covers.png)

Here you have three kinds of lists: the ones you make, the genres and your folders. You pick one with the arrows, press A and you see only those games. B brings you back.

### Your own lists

Press **X** on a game and the console asks in which list you want it. Pick a list, or New list to make one. The console suggests a few names, like Kids, To finish or With friends, so most of the time you do not have to type. A game can be in more than one list.

![Adding a game to a list, and the list Kids](docs/rev2/img/lists-add.png)

In a list, X takes the game out. On the lists screen, X on a list of yours lets you rename or delete it. If you delete a list, the games stay on the card, only the list goes away.

The favorites you already have are in the list Favorites. You do not have to do anything for that.

You can also keep a search as a list. Press Select, type for example MARIO, press Y to see the results and Y again to save them. When you add another Mario game and make the games list again, it is in that list too.

### Genres

Platformer, RPG, Racing, Puzzle and so on. You do not have to sort anything: the console knows about 28,000 game titles, for many consoles, and puts your games in the right genre by their names. It does not need internet for this. Old arcade games and collections like Namco Museum are also under Arcade Classics.

![A genre, and a folder](docs/rev2/img/lists-genres.png)

What the console does not know goes under Other. On my card, 26 of 1,300 games are there. A genre shows up when you have at least three games of it.

It will be wrong sometimes. You can correct it with a text file on the card, `games/genres.txt`, with one game on each line:

    Namco Museum = Arcade Classics
    Drill Dozer = Action, Puzzle

Then make the games list again and the game moves.

### Your folders

If you keep your games in folders, like `roms/gba/Top 20` or `roms/snes/Hidden Gems`, these folders can be lists too. When you scan the card and the console finds new folders like these, it asks you which ones you want to see:

![The new folders after a scan](docs/rev2/img/scan-folders.png)

If you have the same folder for more consoles, for example Top 20 for GBA and Top 20 for SNES, you get one list with all of them.

### Lists for one console

If you open the games of one console from the Consoles screen and press Y there, the lists have only the games of that console. So Racing can be all the racing games you have, or only the ones for Game Boy Advance.

### Choose how the lists look

In Settings, General, Lists there are three looks: Covers, Tags and Tiles.

| Covers | Tags | Tiles |
| --- | --- | --- |
| ![Covers](docs/rev2/img/lists-covers.png) | ![Tags](docs/rev2/img/lists-tags.png) | ![Tiles](docs/rev2/img/lists-tiles.png) |

### After you update, make the games list again

The genres and the folders are saved together with the list of games, so the old list does not have them. You have to make it again once. There are two ways, the same as before.

On the console: Tools, Scan card for games.

On a computer: the Easy menu setup page, in Chrome or Edge.

#### 👉 <https://florin-byte.github.io/retrobub-firmware/web/card/>

Here they are side by side:

| | Scan on the console | Setup page |
| --- | --- | --- |
| **What you need** | nothing else | a computer with Chrome or Edge, and the card in it |
| **Internet** | no | yes |
| **Genres and folders** | yes | yes, the same |
| **Covers** | from PNG pictures you put on the card | downloaded for you, or your own pictures |
| **Pictures of the consoles** | from PNG pictures you put on the card | the standard ones, or your own |
| **How many games** | up to 3,072 | up to 8,192 |

The first time, or when you added many games, use the page, because it downloads the covers. When you copied a few games and want to see them right away, use the scan. You can use both on the same card. The scan keeps the covers from the page, and your games, saves and lists are not changed.

### Making a list on a computer

A list is a simple text file on the card, in the folder `games/lists`. The name of the file is the name of the list, for example `games/lists/Kids.txt`. Write one game on each line:

    Tetris (World).gb
    roms/gba/Advance Wars (USA).gba
    roms/snes/Puzzle/
    search: mario

The first line is the name of a game, the second is a game with its folder, the third is a whole folder and the last one is a search. You can have up to 24 lists, with up to 500 lines in each. [docs/rev2/LISTS.md](docs/rev2/LISTS.md) has all the details.

### How to install

On rev4, copy `retrobub-firmware-rev4.uf2` to the console in DFU mode, the same way as with Eli's updates. On rev2, use `retrobub-firmware-rev2-espflash.zip` and follow the README inside it; take the full backup it describes first. If the folder `system` on your card has `boot.bit.hs`, `gameboy.bit.hs` or `gba.bit.hs` from an older package, move them away, because the console uses them instead of the ones in the firmware.

If you come from v0.7.0 or older, use the setup page once and choose your board in step 3, because the pictures of the consoles are on the card since v0.8.0.

Boot, Game Boy, Game Boy Color, Game Boy Advance and the Dual Core Link files are the same as in v0.5.0. If you have them, keep them.

### What are the retrobub-dualcore files?

They are only for Dual Core Link, a way to play Game Boy, Game Boy Color and Game Boy Advance link games with another Game Bub over the air. Each console runs the games of both players and only the buttons travel over the air, so the game runs at full speed. For this the console needs a second Game Boy or Game Boy Advance core, and that one does not fit inside it, so it stays on the SD card.

If you want to use it, take `retrobub-dualcore-rev2.zip` or `retrobub-dualcore-rev4.zip`, the one for your board, and copy the two files from it to the folder `system` on the card. Do this on both consoles. Then tick Dual Core Link in Settings, in the Core section of GB / GBC or GBA. From then on, when you start a game, the console asks you: Play or Dual Core Link.

If you do not want it, you do not need these files. Everything else works without them, also the normal Wireless link.

### What I tested

I use the rev2 firmware on my console, with my 1,300 games. I do not have a rev4, so the rev4 file is built from the same source but I have not run it. The rev4 has a bigger screen, so more lists fit on it at once. If you try it, tell me how it goes.

### Credits

The titles of the games come from [libretro-database](https://github.com/libretro/libretro-database) (CC BY-SA 4.0) and [Wikidata](https://www.wikidata.org/) (CC0). Most of the genres were made for this firmware with the help of an AI model, title by title, so tell me if you find wrong ones. The standard console pictures are from [KyleBing/retro-game-console-icons](https://github.com/KyleBing/retro-game-console-icons) (CC BY 4.0). Thanks to Eli Lipsitz, to ModRetro for the open Chromatic link protocol, and to the contributors credited in THIRD-PARTY.md. No games, BIOS or saves are included.

## Update v0.8.0 (30 Dec 2026)

### The Easy menu, now without a script

The Easy menu is the simple way to use the console. You turn it on in Settings, Menu, Easy, and the first screen becomes this one, with two big buttons, Games and Consoles:

![The first screen of the Easy menu](docs/rev2/img/easy-menu.png)

**Games** is one list with every game on your card, whatever console it is for. Each game has its cover on the right and the short name of its console next to the title. You press A on a game and it starts. L and R jump to the next letter, Select opens the search. X puts the game in a list and Y shows your lists (in v0.8.0 these two were only for the favorites).

![The Games screen](docs/rev2/img/easy-games.png)

**Consoles** is a row with the consoles you have cores for, each with its picture, the year it came out and how many games you have for it. Left and Right move through them, and A on a console opens the same Games list with only the games of that console.

![The Consoles screen](docs/rev2/img/easy-consoles.png)

For these two screens the console needs three things on the SD card: the list of games, a cover for each game and a picture for each console. This release is about how you get them there.

Until now the list of games and the covers had to be made with a Python script on a computer, which is not something everybody wants to do. From this version you do not need the script. There are two ways to do it, and you can use one, the other, or both.

### Way 1: the Easy menu setup page

#### 👉 <https://florin-byte.github.io/retrobub-firmware/web/card/>

This is a web page. It looks at the games that are already on your SD card and makes what the Easy menu needs: the list of games, a cover for every game and a picture for every console. That is all it does. It does not put games or cores on the card, it does not format the card, and your games and saves stay exactly where they are.

You need a computer with Chrome or Edge, and the SD card in that computer. It does not work on a phone, in Safari or in Firefox.

Put the card in the computer and open the link. In step 1 choose the SD card. In step 3 choose your board, rev2 or rev4. Then press Prepare card and wait until it says the card is ready. The page finds your games and downloads the covers for you (they come from libretro-thumbnails). On my card, with 1,081 games, it took a minute and a half and it found covers for 872 of them. Put the card back in the console and open Games or Consoles.

Keep the link. Every time you add games you come back to the same page and press the same button. It remembers what it did last time and only works on the new games.

### Way 2: Scan card for games, on the console

This one needs no computer. On the console go to Tools, choose Scan card for games and press A.

![Tools, Scan card for games](docs/rev2/img/scan-start.png)

The console goes through the card and makes the list of games. For my 1,081 games it takes 12 seconds. After that, the games you copied to the card show up in the Easy menu.

The console has no internet, so it cannot download covers. What it can do is make covers from pictures that you put on the card yourself. This is how.

A cover is a PNG picture with the same name as the game, in the same folder as the game:

    roms/gba/Advance Wars (USA).gba     the game
    roms/gba/Advance Wars (USA).png     its cover

If you do not want pictures mixed with your games, make a folder named `Imgs` in the same place and put them there:

    roms/gba/Advance Wars (USA).gba
    roms/gba/Imgs/Advance Wars (USA).png

For a game on a disc, use the name of its `.cue` or `.chd` file. The picture has to be a PNG; the console cannot read JPG (the page from Way 1 can). Any shape is fine. Around 500 pixels on the long side is plenty, and it should not be wider than 1,000 pixels.

You can give a console its own picture in the same way. Put a PNG in the folder `games/consoles` on the card, named with the short name you see next to a game in the list (GBA, SNES, MD and so on):

    games/consoles/GBA.png

Use a drawing of the console on a transparent background, so it looks like the others.

Then run Scan card for games. After the list is done the console makes the pictures, one by one, about 2.5 seconds each, and it tells you how far it is. You can press B to stop; what it made stays, and the next scan goes on from there. A game that already has a cover is skipped, so scanning again after you add a few games is quick.

![The scan making covers, and the result](docs/rev2/img/scan-covers.png)

### Which one should I use?

Use the page the first time, or when you have many games: it finds the covers for you and it is much faster. Use the scan on the console when you added a few games and you do not have a computer near you, or when you already have your own pictures. Both write the same files on the card, so nothing breaks if you mix them. The only limit of the console is 3,072 games; above that it tells you, and you use the page.

### If you update from v0.7.0, open the page once

In v0.7.0 the pictures of the consoles were inside the firmware. Now they are on the SD card, so you can change them. This means that right after the update every console shows the same general picture, the one on the right below. Open the setup page once, press Prepare card, and each console gets its picture back.

![A console with its picture, and the general picture](docs/rev2/img/console-picture.png)

### Also new

In the setup page you can replace the picture of any console with one of your own: in step 3, Choose my own picture. Remove my picture brings the standard one back.

You can make your own colors for the menus. A small text file on the card, `/settings/theme.txt`, adds one more choice in Settings, Theme, named Card. Two lines are enough to start: `bg = #102030` and `text = #F0F0F0`. [docs/rev2/THEME.md](docs/rev2/THEME.md) has the full list of colors and an example to copy.

The About screen now says Retro Bub and its version, next to the version of the Game Bub firmware it is based on.

### Fixed

After you played a game, the covers and the console pictures sometimes came late in the menus, or did not come at all when you moved fast. It did not happen every time. Reading the SD card in the menus could become five times slower after a game. Now it stays fast.

### For the Dreamcast core

The [Dreamcast core](https://github.com/florin-byte/gamebub-dreamcast) needs this firmware. This version brings what the core asks for: GD-ROM discs (a `.chd`, or a Redump `.cue`), the right date and time for the Dreamcast BIOS, and CHD discs that read faster.

### How to install

On rev4, copy `retrobub-firmware-rev4.uf2` to the console in DFU mode, the same way as with Eli's updates. On rev2, use `retrobub-firmware-rev2-espflash.zip` and follow the README inside it; take the full backup it describes first. More under [Install](#install). If the folder `system` on your card has `boot.bit.hs`, `gameboy.bit.hs` or `gba.bit.hs` from an older package, move them away, because the console uses them instead of the ones in the firmware.

Boot, Game Boy, Game Boy Color, Game Boy Advance and the Dual Core Link files are the same as in v0.5.0. If you have them, keep them.

### What I tested

I ran the rev2 firmware on both my consoles: the scan, the pictures, both menus, and big Dreamcast and Saturn games from CHD. The setup page I used in Chrome on a Mac; I have not tried it on Windows yet. I do not have a rev4, so the rev4 file is built from the same source but I have not run it. If you try it, tell me how it goes.

### Credits

The standard console pictures are from [KyleBing/retro-game-console-icons](https://github.com/KyleBing/retro-game-console-icons) (CC BY 4.0). Thanks to Eli Lipsitz, to ModRetro for the open Chromatic link protocol, and to the contributors credited in THIRD-PARTY.md. No games, BIOS or saves are included.

Where to put your own pictures, with all the details: [docs/rev2/CARD_ART.md](docs/rev2/CARD_ART.md).

## Update v0.7.0 (15 Dec 2026)

The biggest change is under the hood: the menus are no longer drawn by Slint. The firmware draws them itself, one
screen line at a time, and they look as before. The application is more than a third smaller (1.9 MB instead
of 3.0 MB) and Slint's renderer no longer takes memory while a menu is drawn. About now reports 1.1.0.

**The Easy menu** (Settings, Menu: Classic / Easy; Classic is the default and is the menu you know).
- **Games**: every game on the card in one list, whatever console it is for, with its box art; A starts it. L and R
  jump to the next letter, X marks a favorite, Y shows only the favorites, and the games played last come first.
  Select opens a search: pick letters from a grid and the list narrows as you go.
- **Consoles**: the cores as a row of consoles, each with its picture, the year it came out and how many games you
  have for it. A opens the Games list with only that console's games.
- The Games list is not made by the console. A script on your computer writes an index to the card,
  `scripts/rev2/make_games_index.py` (Python 3 with Pillow): `make_games_index.py /path/to/card`, with
  `--thumbs-dir covers --download` for the box art, which it takes from the libretro thumbnails. Run it again when
  you add games. Without an index the Easy menu still has the consoles and their file lists.
  [docs/rev2/GAMES_INDEX.md](docs/rev2/GAMES_INDEX.md) has the details.

**CHD disc images** for cores with a CD drive, next to `.cue` / `.bin` and `.iso`: version 5 CHDs made by
`chdman createcd` with its default codecs (`cdlz`, `cdzl`, `cdfl`); not Zstandard, not a CHD with a parent. The
[Sega Saturn core](https://github.com/florin-byte/gamebub-saturn) lists `.chd` from its v0.5.1 on. The console has
no spare memory for this, so a CHD is decoded in 40 KB of work space taken when the disc is opened and given back
when the core exits; [docs/rev2/CHD.md](docs/rev2/CHD.md).

**From Eli's firmware 1.1.0**: the buttons of a docked controller reach the older cores too, the console shuts down
cleanly when the battery is critical, the charging indicator follows the charger at once, a file choice can be
cancelled.

**Fixes.**
- The crashes on rev4 when browsing a folder or a few seconds into a GBA game
  ([#1](../../issues/1)) came from running out of memory while drawing text. buggerman confirmed that a test build
  with the first memory savings no longer crashed on his rev4; this release has those and the new menus.
- Crashes that came at random after the Easy menu was added: on this processor a certain kind of local variable
  makes the compiler break the stack of the calling function. The code that did it is gone and every build is now
  checked for it ([docs/rev2/STACK_CHECK.md](docs/rev2/STACK_CHECK.md)).
- A button pressed while the console was busy is dropped instead of being acted on late.

If the console does crash, it now leaves a report in `crash-log.txt` on the card; attach it if you open an issue.

The built-in cores (boot, Game Boy / Game Boy Color, Game Boy Advance) and the Dual Core Link files are still the
ones from v0.5.0, not rebuilt.

I use the rev2 build on my console every day: both menus, games on all my cores, the Saturn from CHD. The rev4 file
is built from the same source and I have not run it, I have no rev4.

The console pictures are from [KyleBing/retro-game-console-icons](https://github.com/KyleBing/retro-game-console-icons)
(CC BY 4.0).

## Update v0.6.0 (25 Nov 2026)

This one brings Eli's newer firmware work (his `v1.1-beta` branch up to `5fea463`, firmware 1.0.3) and adds disc
images, which the [Sega Saturn core](https://github.com/florin-byte/gamebub-saturn) needs.

From Eli:
- New lists in every menu, built only for the rows on the screen, and a small popup for choosing a value instead of
  the old list box. L and R scroll the core list by pages.
- The screen dims after a while without input (Settings).
- The power and volume buttons are handled in the firmware's Rust code.
- A core can ask for a minimum firmware version (`min_firmware` in `core.json`). Stock firmware requires the field;
  mine also loads cores that do not have it, so the cores you have keep working.
- SD card transfers aligned for DMA and a larger fast-seek map, for big and fragmented files.

Mine:
- **Disc images for cores with a CD drive** (`"disc": true` in `files.json`): `.cue` with one or many `.bin` files,
  a single `.bin`, or `.iso`; data and audio tracks; the table of contents for the core; changing the disc from the
  menu (Next disc). The firmware does the disc so the core does not have to, see the Saturn core's README. CHD images
  are not supported.
- The in-game Settings keep their look over the game (outlined rows, the value changed in place with Left / Right);
  Eli's popup is used in the menus outside the game.
- Saves are still written to a temporary file first and the previous one kept as `.bak`.
- A core with a clock gets the console's date and time before every start (`"rtc": { "address": "0x.." }` in
  `core.json`, the layout MiSTer cores take). The Saturn core uses it.

The built-in cores (boot, Game Boy / Game Boy Color, Game Boy Advance) and the Dual Core Link files are the ones
from v0.5.0, not rebuilt: only the firmware changed. The FPGA sources in this repo do have Eli's newer framework
(vibration in the input interface, a wider frame buffer read), which those bitstreams do not use yet.

I tested the rev2 build on my console: the menus in and out of a game, volume and brightness, games on several
cores, and the Saturn core. The rev4 file is built from the same source, but nobody has run it yet.

## Update v0.5.1 (19 Nov 2026)

- Fix: opening the in-game Settings could crash the console (out of memory), for example over every Game Gear game.
  The black outline of the in-game menu was drawn by copies of every text, icon and frame, which more than doubled
  the memory of the Settings panel. Now the firmware adds the outline itself after drawing: every transparent pixel
  next to a light one becomes black. The menu looks the same (frames are no longer cut by a neighbour's outline),
  and the Settings panel needs about a third less memory and less than half the peak while drawing.
- The FPGA scaler shared with the SD card cores handles Integer scaling of the game window (Game Gear v0.5.1).
  The built-in cores do not use it, so they are the same as in v0.5.0.

I tested the rev2 build on my two consoles (the in-game menu and Settings no longer crash). The rev4
files are built from the same source, but nobody has run them yet.

## Update of 19 Nov 2026 (v0.5.0)

This one moves everything to Eli's 1.1.0-beta4 and fixes what I found while testing it.

From Eli's beta4:
- The new in-game menu with a sidebar, and core load errors shown on the screen instead of a silent failure.
- A new input protocol for gamepads through the dock, and a setting to keep the built-in screen when docked.
- The cores on the SD card are checked before loading: `core.json`, `files.json`, `settings.json` and the bitstream.
  File names in a core's JSON must be inside the core folder, and settings at framework addresses are refused.
- Up to 16 files per core, natural sorting in the file lists, faster seeking in big files.
- FPGA: no more tearing from conflicting framebuffer writes, HDMI frame switching fix, 64 MB SDRAM on rev4,
  GBA 2 MHz serial fix.

Mine:
- The in-game menu is drawn over the darkened game, with a black outline under the text so it stays readable.
- In the in-game Settings the label no longer runs into its value.
- The lists keep a scrolling text only on the selected row. Before, every row had one, and after a GBA game the
  console could run out of memory and crash in a folder list.
- The Run Core screen fits long names.
- GBA Config Override finds `<game>.json` again.
- Swap A/B is added by the firmware to cores that ask for it (`hardware.button_remap`), since beta4 refuses the entry
  in their `settings.json`.

**The cores on the SD card must be updated too.** With beta4, older JSON files can fail to load ("invalid filename"
or a setting at a framework address). Use the new Game Gear (v0.5.0) and Lynx (v0.3.0) releases. The Lynx boot ROM
now goes in `cores/Retro-Bub.Lynx/lynxboot.img`. The Dual Core Link files in `system/` must also be the new ones from
this release.

I tested the rev2 build on my two consoles. The rev4 files are built from the same source, but nobody has run them yet.

## Update prepared on 12 Nov 2026

This one adds wireless link for Game Boy, Game Boy Color and Game Boy Advance, and a Cheats page.

- **Wireless link**: two Game Bubs play link games over the air, no cable and no pairing. Start the game with Play,
  press Home, open Wireless link and choose Start searching on both. GB/GBC uses the same protocol as the ModRetro
  Chromatic (Shiny Relay). GBA is between two Game Bubs.
- **Dual Core Link**: each console runs both players' games and only the buttons travel over the air, so the game runs
  at full speed. It needs two files on the SD card (`system/gameboy-dual.bit.hs`, `system/gba-dual.bit.hs`, they are in
  the release) because the two-core bitstreams do not fit inside the console. Tick Dual Core Link in Settings > Core,
  then the game asks Play or Dual Core Link. If your saves are different you can play without them; the files on the
  card are not touched. What you do in a Dual Core Link session is not saved.
- **Cheats**: a Cheats page in the game menu. Put `.cht` files next to the ROM or in `/cheats/<system>/` on the card.

I do not have a rev4. The rev4 files are built from the same source and should work, but nobody has run them yet, so
please tell me how it goes.

I also found an old bug in the Game Boy CPU: an interrupt that arrived exactly while another one was being
acknowledged was lost. With the wireless link this froze a game about once a minute. It is fixed in this update
(`fpga/src/main/scala/gameboy/cpu/Cpu.scala`).

## Update prepared on 23 Oct 2026

I tested the beta3 integration on my rev2: startup, GB/GBA speaker and headphone audio, GB save/load with music,
GG/Lynx on-demand states and per-core Swap A/B, plus the requested SD-core runtime checks.
Those console results used MCU commit `3035e84`. The version-only correction reports `1.1.0-beta3`
(MCU commit `f3b5165`); the rebuilt binaries have not yet been reflashed for a startup/About check.
The FPGA images remain unchanged at `a04f4e1`. The new rev4 build meets timing and package checks,
but remains hardware-untested. Stock GG/Lynx containers are left for other users to test.

The firmware version in About now comes from package version `1.1.0-beta3`. On the first boot after an
update, the existing update notification can appear once. This metadata correction changes no emulation,
save-state or remapping logic and needs no new FPGA build.

This update includes the battery shutdown deadlock fix and 20/10/5% alerts, 10 MHz SPI read cap,
optional file selection, shorter headphone startup and the USB storage B-button fix from beta3.
The built-in GB/GBA cores also have the beta3 audio/core fixes. Physical GB cartridge reset, GBA Flash-save
specific behavior, controlled critical-battery shutdown and dock/gamepad behavior were not separately verified.

## What is new compared to Eli's firmware

Save states and saves:
- Save states for the cores on the SD card. Eli's firmware only moves files between the card and a core at the start
  and at the exit; I added "on demand" files that move while the game runs (`firmware/handheld/src/core/on_demand.rs`).
  A core uses them only with json (see below). My Lynx and Game Gear cores use it, other cores can too.
- Game Boy / Game Boy Color save states (State Slot 1-4, Save State, Load State in the core menu).
- Saves are written safely: first to a temporary file, then renamed, so a cut (battery, card) in the middle does not
  break the old save. Same for the core settings.
- The previous battery save is kept as `<rom>.sav.bak` when it changes, so a save that goes wrong can be recovered.
  This one is new, I am still testing it.
- A core that says its save is empty does not get an empty `.sav` on the card any more.

Wireless link (new on 12 Nov 2026):
- Wireless link for GB, GBC and GBA over ESP-NOW (`firmware/handheld/components/cwl`, `firmware/handheld/src/link`).
  The radio starts only when you ask for it and it is released when you leave the game.
- Dual Core Link for GB, GBC and GBA: a second, hidden core in the bitstream runs the other player's game, and the two
  consoles keep the buttons in step frame by frame. Games with a clock or a sensor, and real cartridges, fall back to
  the ordinary Wireless link.
- In-game Cheats page, and cheat files from `/cheats` on the card.

Game Boy / Game Boy Color core:
- Fixes from my older rev2 firmware: the HALT bug, IE / IF register bits, the P1 select bits, MBC1 RAM banking,
  the OAM DMA start, MBC1M multicarts (detected by the firmware). 49 of the 105 mooneye and blargg test roms pass,
  36 before.
- The cartridge clock (RTC) does not jump forward any more when the device clock is behind the save.

Game Boy Advance:
- The Classic NES Series and Famicom Mini cartridges work (the controls and the "Game Pak Error").

Cheats:
- Cheats chosen in the core menu, from a RetroArch `.cht` file next to the rom (same name as the rom). A core needs a
  cheat engine for it (my NES build has one).

Controls:
- Swap A/B in each rebuilt core's menu, saved per core, including Game Boy and GBA.
- The framework-v2 list uses `0xF1001208`; `0xF1001018` is video darken. Copy matching JSON files and
  bitstreams together. The old Swap A/B checkbox at `0x1018` must not be paired with a new framework-v2 bitstream.
- Menus keep their original controls. Handheld remapping and docked gamepad remapping are separate.
- The platform keeps the Nearest scaling filter for cores that use the aspect scaler.

Look and feel:
- Ten themes, each with a dark mode: Game Bub, DMG, GBC, GBA, NES, Sky (blue, after my Retro Bub case), Royal, Glass, Picnic and
  Desktop. A wallpaper behind the menus ([docs/rev2/WALLPAPER.md](docs/rev2/WALLPAPER.md)).
- My "Retro Bub" logo, in the colors of the theme, in the middle of the first screen or in the bar at the top.
- Long names of cores and files scroll, the core author stays visible, the lists scroll to the selected item.
- Status bar: a clock with your time zone (UTC offset, daylight saving for Europe or North America, 24 hour clock)
  and "CHG" while charging.
- Rom files are found also with capital extensions (`GAME.GBA`).
- On rev2 the tutorial at the first start shows a rev2 Game Bub (Eli's shows the rev4 one).

## Cores on the SD card

- Atari Lynx: https://github.com/florin-byte/gamebub-lynx
- Sega Game Gear: https://github.com/florin-byte/gamebub-gg

Use the matching new GG/Lynx archives with this firmware and choose the JSON files from
`sdcard/savestate-firmware/`. Their stock `sdcard/cores/` alternative uses a four-slot container written
at normal game exit; that stock path is left for other users to test. Individual `.ssN` files and stock
containers are separate, with no automatic conversion.

How the save states work: when you press Save State, the firmware sends the core `FILE_READ_START` for its State
file, the core writes the whole machine into its memory and answers with the size, the firmware reads it and writes
`<rom>.ss0` to `.ss3` next to the rom (slot 1 to 4). Load State is the same the other way (`FILE_WRITE_START`,
`FILE_WRITE_END`). In the core's json: a file with `"on_demand": true` in `files.json`, and in `settings.json` a list
with `"file_slots": <file id>` and two actions with `"file": <file id>` (one of them with `"load": true`). The Lynx
README explains it step by step.

Swap A/B for a rebuilt framework-v2 core: use `"hardware": { "button_remap": true }` in `core.json`.
The firmware adds one Off/On list before Reset (beta4 refuses the entry in `settings.json`, the address is a framework one). Off writes
`0x0B0A0908`, On writes `0x0A0B0908` at `0xF1001208`, setting ID `0x7FF1`. Old checkbox IDs/values are not reused.

## Install

Back up your SD core folders, settings and saves before updating. Use files for your board only.
The update has `retrobub-firmware-rev2.uf2` and `retrobub-firmware-rev4.uf2`; each contains the application
and matching built-in boot/GB/GBA images. UF2 pages do not include NVS, the bootloader or the DFU partition.

- rev4: install the rev4 UF2 in the existing Game Bub DFU mode, as in Eli's firmware-update guide.
  Keep a backup and a known-good firmware to return to; this new rev4 build is hardware-untested.
- rev2: use the espflash archive and its README. Hold Home, press Power with USB-C connected to enter
  download mode. Read the complete 8 MiB flash backup first. Flash the supplied ELF and system_data together;
  the instructions do not erase NVS. They assume the existing 1.1 partition layout (factory at 0x100000,
  system_data at 0x600000); migrating from the old 0.1 layout is a separate operation.

Check `system/` on the SD card before booting the update. If `boot.bit.hs`, `gameboy.bit.hs` or `gba.bit.hs`
exist there, they override the internal images. Back them up and replace them with the matching files from
the same board package, or move those three overrides off the card so the new internal images are used.
Do not remove BIOS files or other system files. The rev2 espflash archive includes matching replacements.
The UF2-only route can use the new internal images after retiring the three old overrides.

Update SD-core JSON files and bitstreams as matched sets from each core's maintainer. The new GG/Lynx
packages provide both stock and on-demand alternatives; choose the on-demand folder for this firmware.
No other maintainer's core is included in this firmware package. To return to a previous installation,
restore its matching firmware, built-in overrides and core files together; the rev2 full-flash restoration
command is in the espflash README. Saves/settings have their own backups.

## Building

Firmware (ESP-IDF 5.4.3, Rust with the `esp` toolchain from [espup](https://github.com/esp-rs/espup)), from
`firmware/handheld/`:

```bash
. ~/export-esp.sh
unset IDF_PATH IDF_PYTHON_ENV_PATH        # avoid an exported ESP-IDF 5.3.1 environment
cargo build --release --features rev4        # or rev2
```

Build from a git clone, the build needs the commit hash. Release build-inputs include the exact dependency
lock used for the shipped firmware; restore it to firmware/handheld/Cargo.lock and use --locked to keep
those dependency versions. The repository currently ignores Cargo.lock.

The built-in cores, from the root of the repo (Java 17, Python 3 with `edalize==0.6.7`, Vivado; I use 2025.2):

```bash
python3 scripts/rev2/make_vivado_bundle.py --core-class net.gamebub.core.boot.HandheldBoot --name boot --target gamebub_rev4
python3 scripts/rev2/make_vivado_bundle.py --core-class net.gamebub.core.gameboy.HandheldGameboy --name gameboy --target gamebub_rev4
python3 scripts/rev2/make_vivado_bundle.py --core-class net.gamebub.core.gba.HandheldGba --name gba --target gamebub_rev4
```

The accepted GBA rev4 implementation used Explore P&R on the original synthesis checkpoint.
Implementation directives can change timing without RTL changes; check setup and hold for every build.

Run Vivado in each bundle under `dist/vivado/` (`make` on Linux, `build.bat` on Windows), then make the compressed
`.bit.hs` files the firmware loads:

```bash
python3 scripts/rev2/finish_bitstream.py path/to/boot-gamebub_rev4.bit --name boot
```

The `.uf2` (firmware + built-in cores), from `firmware/handheld/`, with the three `.bit.hs` files in one folder
(needs `IDF_PATH` pointing to ESP-IDF 5.4.3 for the FAT image):

```bash
python3 generate_firmware_uf2.py --firmware target/xtensa-esp32s3-espidf/release/handheld --system-data path/to/folder --hw-revision 4 --output retrobub-firmware-rev4.uf2
```

## License and credits

- Eli's firmware and FPGA framework, also with my changes in his files, keep his licenses: GPL-3.0-only for the
  firmware and the scripts (`LICENSE-GPL-V3`), CERN-OHL-S-2.0 for `fpga/` (`LICENSE-CERN-OHL-S`).
- My own files (listed in `THIRD-PARTY.md`) are GPL-2.0-or-later (`LICENSE-GPL-V2`, `LICENSE-GPL-V3`). The firmware
  as a whole stays GPL-3.0-only, because it is Eli's GPL-3.0-only program.

Everybody whose code is in here, and under which license: `THIRD-PARTY.md`. Thanks to Eli for the Game Bub.

"Game Bub" is Eli's project and trademark, this is a community firmware. No bios and no games in here.
