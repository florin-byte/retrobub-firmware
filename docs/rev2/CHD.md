# CHD disc images

The Retro Bub firmware reads CD images in CHD format for cores with a disc drive (`"disc": true`
in the core's `files.json`), next to `.cue` + `.bin` and `.iso`. To offer them in the file list,
the core's `files.json` on the card lists `chd` among the disc file's extensions.

The official firmware does not read CHDs.

## What is read

- CHD version 5 made by `chdman createcd`, with the CD codecs `cdlz`, `cdzl` and `cdfl`, or
  uncompressed (`-c none`).
- Hunks of at most 8 frames (the default of `createcd`).

Not read: `cdzs` (Zstandard), CHDs with a parent, hard disk or DVD CHDs. The file list shows them,
and opening one says why it cannot be read.

If a disc made with the default codecs is too slow to decode (stutter in films or music), make it
again without LZMA:

    chdman createcd -i game.cue -o game.chd -c cdzl,cdfl

## Memory

The console has no PSRAM. A CHD is read with 40 512 bytes of work space in three pieces
(`core/chd.rs`, `WORK_PIECES`): the sector data of the current hunk (18 816), the LZMA literal
tables or one FLAC channel (12 288), and the other LZMA tables or the other FLAC channel, then the
hunk's subcode (9 408). The compressed hunk is read into the firmware's fixed transfer buffer.

`core/chd_work.rs` takes the pieces from the heap when a CHD is opened, outside the heap's large
region where it can, keeps them from one disc to the next and gives them back when the core exits.
With `retrobub-memory.txt` in the root of the card, the memory log has the points
`chd-before-core`, `chd-work` and, when the heap has no room, `chd-no-memory`.

## Tests

`firmware/handheld/host_tests/disc`: `make_chd_fixtures.py <dir> <chdman>` makes two small discs
(raw and cooked data tracks, audio tracks with both kinds of pregap) and a CHD of each per codec
set; the test `a_chd_reads_as_its_cue_sheet` (`DISC_PAIRS`, run with `--ignored`) compares every
sector of a CHD with the cue sheet it was made from.

## Measured on a rev2 console

One session with a game made by `chdman createcd` with its default codecs (1 880 hunks of 8
sectors; a 2x drive leaves 53 ms for a hunk):

| codec | hunks | read from the card, average / longest | decode, average / longest |
|---|---|---|---|
| cdlz | 1 529 | 4.6 ms / 11.4 ms | 20.8 ms / 31.0 ms |
| cdzl | 130 | 7.4 ms / 13.8 ms | 20.6 ms / 24.3 ms |
| cdfl | 221 | 6.7 ms / 49.1 ms | 22.9 ms / 36.0 ms |

One hunk took more than 53 ms, because of the card. The thread that reads the disc had 4 448
bytes of stack to spare before the CHD was opened and the same after the session.
