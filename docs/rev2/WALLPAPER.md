# A wallpaper behind the menus

![The Easy menu with the Green hill wallpaper](img/easy-menu.png)

Choose one in Settings, under **Wallpaper**. **Green hill** is a part of the firmware. For your own, put pictures in a folder
named `wallpaper` on the SD card:

```
wallpaper/Sunset.jpg
wallpaper/Mountains.jpg
```

- JPEG only (`.jpg`, `.jpeg`), and not "progressive" ones: the console says so if it cannot use a picture. Save it again as
  a normal (baseline) JPEG.
- Any size. The picture is scaled to fill the screen and what does not fit is cut off evenly. 480x320 (rev2) or 720x480
  (rev4) is enough; a bigger one only takes longer to prepare.
- The Settings offer the first 40 pictures, by name. `None` removes the wallpaper.
- The themes of the firmware show the picture in its own colors, darker in Dark Mode; DMG makes it green. A theme of the card
  mixes it with its background. Text has a panel under it. Calm pictures work better than busy ones.
- With a wallpaper the logo of the main menu is in the status bar, out of its way; without one it is in the middle of the
  screen. **Menu Logo** in Settings changes that: `Auto`, `Center` or `Top Bar`.
- It is shown in the menus, not in a running game.
- The console keeps the picture: it is still there with another card in, or after the file is deleted.

## How it works

The console has no memory for a picture of the whole screen, and reading it from the card for every frame made the menus half
as fast. When a picture is chosen, the worker decodes it once (`util/jpeg.rs`) into the console's flash, and `ui/wallpaper.rs`
draws from there, as if the picture were a part of the firmware. That takes no memory and does not touch the card.

The picture is written to 0xA0000-0xFFFFF, between the `nvs` and `factory` partitions. No partition of the official firmware
or of this one covers that part, so the partition table does not change. There are two places of 192 KB in it: a header (a
mark, the size of the screen, the number of the picture) in the first 4 KB, then the pixels, two bytes each. A new picture
goes to the place that is not shown, and its header is written last, so that the old one stays if the new one cannot be used
or the power goes off.

`frame::paint_line` draws the line of the wallpaper first, mixed as the theme wants it, and the screen over it. What a screen
has under its text is in `ui/look.rs`: nothing without a wallpaper, a translucent panel for a theme of the card, or the boxes
of the theme. A theme of the firmware without a wallpaper has a plain sky and ground behind it.

The idea, the JPEG decoder and the first version are a contribution of Toady M.
