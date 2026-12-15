# Third-party notices

## Shiny Relay 1.1.5 — CWL2 and local-radio core

`components/cwl/cwl_proto.c`, `cwl_proto.h`, `cwl_lx.c`, `cwl_lx.h` and
`components/cwl/host/proto_test.c` are unchanged copies from
`shiny-relay-src-1.1.5/mcu/components/cwl/`, licensed under GNU GPL version 3.
Upstream source: https://install.shinyrelay.com/download/shiny-relay-src-1.1.5.tar.gz

The Chromatic workspace README records the tarball SHA-256 as
`2eea73f7…1160d` (abbreviated). Original source comments are retained; the
GPL-3.0 license text is in `components/cwl/COPYING`. Game Bub's adapter and
new host tests are GPL-3.0-only. See `components/cwl/README.md` for provenance
and integration details.

## apolkosnik/gamebub (3DO fork) — disc images and CHD

`src/core/chd.rs` and `src/core/chd_codec.rs` are unchanged copies from
https://github.com/apolkosnik/gamebub, branch `3do-beta4`, commit `0a58bbb`
(author: Adam Polkosnik). `src/core/disc.rs` and `src/core/files_disc.rs` were
ported from the same branch (cue sheets with several files, ISO framing, the
table of contents, and the CHD entry points) and then extended here. That
repository is a fork of Game Bub and carries the same licences
(`LICENSE-GPL-V3` for the firmware).

As their headers say, the CHD reader follows MAME's `chd.cpp`, `chdcodec.cpp`,
`huffman.cpp` and `cdrom.cpp`, and the decoders were written after zlib's
`puff.c` (deflate), the LZMA SDK's `LzmaSpec.cpp` (LZMA) and the FLAC format
specification, so that nothing is allocated while a core runs.

## KyleBing/retro-game-console-icons — console pictures

The pictures of the consoles in the Easy menu (`res/consoles/*.rbi`, except `Jaguar.rbi`) are made from
[KyleBing/retro-game-console-icons](https://github.com/KyleBing/retro-game-console-icons) (`b4facf0`), licensed under
CC BY 4.0: renamed, scaled down to fit 96 x 64 and reduced to 15-bit color.
