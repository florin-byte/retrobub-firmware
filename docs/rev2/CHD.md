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

## Dreamcast GD-ROM (GB-419c)

GD-ROM CHDs made from GDI input by `chdman createcd` are supported (`CHGD` metadata),
as are Redump cue sheets with `REM HIGH-DENSITY AREA` before the first HD `FILE`.
GDI itself is not a firmware input format. Legacy `CHGT` images are refused with a
conversion message; recreate them with current chdman.

The first area starts at FAD 150 (LBA 0). The high-density area starts at FAD 45150
(LBA 45000), track 3 in a CHD. The gap between the areas reads as zeros. The CHD's
frame cursor includes **all** `FRAMES`, rounded up to four frames per track; the disc
cursor excludes `PAD`. In a GD-ROM, `PAD` can contain the entire gap before HD, and
is distinct from four-frame alignment. A stored pregap (`PGTYPE:V...`) precedes index
1 in the track data; a virtual pregap inserts zeros without consuming CHD frames.
The existing three CHD work pieces have unchanged sizes.

The core reads one flat raw image through `FILE_READ`: byte offset
`(FAD - 150) * 2352`. `DISC_GET_TOC` continues to use the existing Saturn/CD format.
The new request `DISC_GET_GDROM_TABLE` (`0x8401`) takes `(file_id, core_address)`,
requires an on-demand disc file and returns `FILE_STATUS_OK` or the existing file/I/O
error status. It writes the following **little-endian 32-bit words** relative to the
supplied address (which must have room for a 4 KiB table):

| Offset | Written data |
| --- | --- |
| `0x000..0x41f` | Words 0..263 of the Dreamcast information block |
| `0x800` | `0` (one flat file starting at LBA 0) |
| `0xffc` | `0x44430001` (DC signature, one file) |

Both TOCs and sessions come from the same track list as `DISC_GET_TOC`. Each TOC is
408 bytes, at `0x000` (LD) and `0x200` (HD). It has 99 track records, followed by
first track, last track and lead-out records. A track record has byte `0x41` for data
or `0x01` for audio, followed by its index-1 FAD in **big-endian 24-bit** form;
unused records in a present area are `ff ff ff ff`. First/last records contain the
control byte, track number, zero, zero. Lead-out uses the last track's control and
the area's end FAD. An absent HD TOC is zero, matching the reference information block.

At `0x400` the type byte is `0x80` for GD-ROM or `0x10` for CD-ROM. `0x401` is the
number of TOCs (2 or 1), `0x402` the number of session records (3 or 2). Records at
`0x408 + 4*n` contain a session byte followed by a big-endian 24-bit FAD: record 0
has the session count and disc lead-out; record 1 has session 1 and the first LD
index-1 FAD; record 2, when present, has session 2 and the first HD index-1 FAD.
Other information bytes are zero. The request writes all 264 information words,
including their defaults, then the mapping word and finally the signature.

### Synthetic checks and local inspection

From the worktree root on Dev central (no game or BIOS files are needed):

```sh
export RUSTUP_HOME=/srv/storage/gamebub/tools/rustup
export CARGO_HOME=/srv/storage/gamebub/tools/cargo
export PATH="$CARGO_HOME/bin:$PATH"
export CARGO_TARGET_DIR="$PWD/target/host-disc"
export LD_LIBRARY_PATH=/srv/storage/gamebub/tools/chdman/x/usr/lib/x86_64-linux-gnu
CHDMAN=/srv/storage/gamebub/tools/chdman/x/usr/bin/chdman
HOST=firmware/handheld/host_tests/disc
REF=/srv/storage/gamebub/fpga/gb411/gb416/tree/tools/make_disc_image.py
python3 scripts/rev2/saturn_mkdisc.py --out "$HOST/fixtures/single" --single-bin --selftest
python3 scripts/rev2/saturn_mkdisc.py --out "$HOST/fixtures/multi" --selftest
python3 "$HOST/make_chd_fixtures.py" "$HOST/fixtures/chd" "$CHDMAN"
python3 "$HOST/make_gdrom_fixtures.py" "$HOST/fixtures/gd" "$CHDMAN" "$REF"
cargo +1.95.0 test --offline --manifest-path "$HOST/Cargo.toml" --target x86_64-unknown-linux-gnu
```

The GD-ROM fixtures contain raw and cooked data, odd track lengths, LD padding,
and stored/virtual pregaps. The normal GDI fixtures use unmodified chdman output.
Separate pregap variants replace only CHGD metadata (their overall SHA-1 is not
recomputed); every original frame and the hunk map remain unchanged. The generator
runs the reference's `parse_cue`, `layout`, and `info_block` on the same tracks;
the Rust tests compare every information byte against those Python outputs.
Existing Saturn single/multi fixtures still compare the original TOC byte for byte.

To inspect a local CHD, set its path without copying it into the repository:

```sh
GDROM_CHECK='/absolute/path/to/disc.chd' cargo +1.95.0 test --offline \
  --manifest-path "$HOST/Cargo.toml" --target x86_64-unknown-linux-gnu \
  gdrom_tests::inspect_gdrom -- --ignored --nocapture
```

The ignored test prints track number/type/first FAD/sector count, the MSF and first
16 user bytes at FAD 150 and 45150, and information words 0..263 in hex. It does not
write image data. This host inspection cannot validate SPI transfers or console
heap/stack headroom and playback timing.
