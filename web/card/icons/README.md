# Standard console pictures

The card page gives every console without a picture of its own one of these.

All files except `JAGUAR.png` are copied, unchanged, from
[Retro Game Console Icons](https://github.com/KyleBing/retro-game-console-icons) by KyleBing
(commit `b4facf0720a0bfaa8befc8234d714b29141f3b99`, folder `series_trimui/600w@2x`),
licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The page scales a
picture down and reduces its colours when it writes it to a card.

`JAGUAR.png` is this project's own (`scripts/rev2/draw_jaguar_icon.py`), GPL-3.0-only.

The copies do not follow the original collection by themselves. To take new or changed
pictures, run `scripts/rev2/update_console_icons.py`: it downloads the pictures named in
`web/card/lib/tables.js` from a commit of the collection and writes that commit here.
