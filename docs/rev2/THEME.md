# A color theme on the SD card

The Retro Bub firmware has ten built-in themes: Game Bub, DMG, GBC, GBA, NES, Sky, **Royal** (glossy blue bars and cream
boxes), **Glass** (pale panes the picture shows through), **Picnic** (cream, pine green and apricot) and **Desktop** (a
Start menu and windows). Each has boxes and buttons of its own, and a dark version. You can add one of your own with a text file on the card,
`/settings/theme.txt`. When the file is good, Settings, Theme has one more choice: **Card**. Dark Mode switches to
the file's dark colors, if it has any.

![Nine of the themes in the Easy menu](img/themes-menu.png)

The file is read once, when the console starts. After changing it, restart the console; taking the card out and
putting it back is not enough. The colors are used for the menus and for the logo. A theme of the card is a set
of colors: its boxes are plain, not drawn as in the themes of the firmware.

If the file is missing or has a mistake in it, Card is simply not in the list, and a console that was set to Card
shows the Game Bub theme until a good file is back. Nothing else is affected.

## The format

Plain text, at most 4096 bytes. One color per line:

    name = #RRGGBB

The `#` can be left out. Upper or lower case does not matter, and spaces around the name, the `=` and the value
are fine. A line that starts with `#` or `;` is a comment; a comment after a value on the same line is not
allowed. Empty lines are fine, and so are Windows line endings.

The file starts with the normal colors. `bg` and `text` have to be there; everything else is optional. A line
with `[dark]` starts the colors for Dark Mode, which only needs the ones that differ. There is no `[light]`.

The firmware is strict: a name it does not know, a value that is not six hexadecimal digits, or a file that is too
long, and the whole file is refused. That is on purpose, so that a typing mistake does not give you a half-colored
menu.

## The colors and defaults

Eighteen names. Only `bg` and `text` are required; the last column says what a color is when you leave it out.
Colors are plain RGB, there is no transparency.

| Name | What it colors | If omitted |
| --- | --- | --- |
| `bg` | Screen background | Required in the base palette |
| `surface` | Menus, checkboxes and focused buttons | `bg` |
| `surface_alt` | Buttons without focus | `bg` |
| `fg` | Text without a color of its own | `text` |
| `text` | Text with a color of its own | Required in the base palette |
| `text_dim` | Unselected or inactive text and checkbox marks | `text` |
| `text_secondary` | Secondary text, such as a core's author, and subpage arrows | `text_dim` |
| `border` | Borders, scrollbars and progress bars | `text` |
| `border_dim` | Borders of buttons without focus | `text_dim` |
| `highlight` | Selected list row | `text_dim` |
| `status_bg` | Status bar background | `bg` |
| `status_fg` | Status bar text | `fg` |
| `icon` | Button hint pictures | `text` |
| `logo_face` | Color of the logo, and of what is selected among the lists | `#810F97` (original logo purple) |
| `logo_shadow` | The outline of the logo is a darker shade of it | `#5B0B6A` (original logo dark purple) |
| `level` | Filled part of the volume and brightness bars | `text` |
| `icon_dim` | Volume and brightness bar pictures | `text_dim` |
| `track` | Empty part of the volume and brightness bars | `text_dim` |

The order of the lines does not matter.

Without a `[dark]` part, Dark Mode shows the same colors. With one, the dark colors start from the normal ones you
wrote, take what `[dark]` changes, and then the table fills in what is still missing. So changing only `text`
under `[dark]` also changes `fg` and `icon`, unless you wrote those yourself.

The menu shown over a running game is drawn through the game's overlay, so the colors can look a little different
there.

## An example to copy

Warm paper with forest green text and a copper selection, and a dark version of it. Copy the whole block into
`/settings/theme.txt`. Every color is written out in both parts, so you can change one at a time and see what it
does. Keep the text readable against the background and against the selected row.

```ini
; Forest and copper: base palette
bg = #FAF3E0
surface = #FFF9ED
surface_alt = #E9DFC8
fg = #203B30
text = #203B30
text_dim = #657568
text_secondary = #4B6758
border = #486A57
border_dim = #899780
highlight = #E9BC8C
status_bg = #294D3B
status_fg = #FFF9ED
icon = #294D3B
logo_face = #B35F2D
logo_shadow = #513523
level = #B35F2D
icon_dim = #657568
track = #D4C9AF

[dark]
bg = #18251F
surface = #24392E
surface_alt = #203127
fg = #E5F0DC
text = #E5F0DC
text_dim = #A3B69E
text_secondary = #B8CCAE
border = #A3B69E
border_dim = #627E66
highlight = #69462F
status_bg = #304B39
status_fg = #F7F1DE
icon = #E5F0DC
logo_face = #F0BD87
logo_shadow = #7E5132
level = #F0BD87
icon_dim = #A3B69E
track = #405844
```
