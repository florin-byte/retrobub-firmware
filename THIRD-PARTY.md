# Third-party notices

This repository is Eli Lipsitz's Game Bub firmware and FPGA framework with Florin's changes. Every component keeps its
own copyright headers and license text; this page lists them in one place, with what was written by Florin.

| Component | Where | Authors | License |
| --- | --- | --- | --- |
| Game Bub firmware, DFU firmware and scripts | `firmware/`, `fpga/scripts/`, `scripts/` (except Florin's scripts below) | Eli Lipsitz and Game Bub contributors | GPL-3.0-only (`LICENSE-GPL-V3`) |
| Game Bub FPGA framework, platform and built-in cores (boot, Game Boy / Game Boy Color, Game Boy Advance) | `fpga/` (except the files listed here as other authors' or Florin's) | Eli Lipsitz and Game Bub contributors | CERN-OHL-S-2.0 (`LICENSE-CERN-OHL-S`) |
| Audio decimator, audio rate adapter, DC blocker, low-priority memory mux, `BUFG` / `PLL` wrappers; the SDRAM controller's `readCaptureFalling` option | `fpga/src/main/scala/lib/audio/AudioDecimator.scala`, `AudioRateAdapter.scala`, `AudioDcBlocker.scala`, `lib/mem/PipelineMemoryLowPriorityMux.scala`, `xilinx/BUFG.scala`, `xilinx/PLL.scala`, `lib/mem/sdram/BurstSdramController.scala` | minuitfranck, from his Mega Drive port for the Game Bub | CERN-OHL-S-2.0, as part of the framework |
| Line buffer and line read cache, `BUFGCE` wrapper, byte-port bridge, SRAM host adapter; the options `fair` / `handover` (`MemoryArbiter`), `registeredOutputs` / `handover` (`AsyncSramController`), `safeWrites` (`PipelineMemoryBurstCdc`), `passThroughUntilLoaded` (`ColorCorrection`), `prechargeAll` (`BurstSdramController`) | `fpga/src/main/scala/lib/mem/cache/LineBuffer.scala`, `LineReadCache.scala`, `xilinx/BUFGCE.scala`, `lib/mem/sram/BytePortBridge.scala`, `SramHostAdapter.scala`, and the modules named | Jeremy O'Brien (neutralinsomniac), from his SNES port for the Game Bub (the bridge and the adapter through minuitfranck's NES port) | CERN-OHL-S-2.0, as part of the framework |
| `VideoV0.framePeriodSlow` and the ILI9488 driver's slow line (50 Hz pictures on the rev2 LCD) | `fpga/src/main/scala/net/gamebub/framework/interface/VideoV0.scala`, `platform/handheld/display/ILI9488.scala` | minuitfranck, from his NES port for the Game Bub | CERN-OHL-S-2.0, as part of the framework |
| HDMI transmitter (Eli Lipsitz's fork of hdl-util/hdmi; a submodule upstream, included as files) | `fpga/verilog/hdmi/` | Sameer Puri and contributors | MIT or Apache-2.0 (`fpga/verilog/hdmi/LICENSE-MIT`, `LICENSE-APACHE`) |
| Rounded rectangles of the UI (`rounded`), taken from the software renderer of Slint 1.12 (`draw_rounded_rectangle_line` in `i-slint-core`) so that they look as they did when Slint drew the UI | `firmware/handheld/src/ui/draw.rs` | SixtyFPS GmbH and the Slint contributors (https://github.com/slint-ui/slint) | GPL-3.0-only (one of Slint's licenses; `LICENSE-GPL-V3`) |
| Ark Pixel Font (the firmware's UI font, 12 px proportional, regular and bold) | `firmware/handheld/res/fonts/` | TakWolf (https://github.com/TakWolf/ark-pixel-font) | SIL Open Font License 1.1 (`firmware/handheld/res/fonts/LICENSE-OFL`) |
| PicoRV32 (the boot design's soft CPU) | `fpga/verilog/picorv32.v` | Claire Xenia Wolf | ISC |
| Mill launchers | `fpga/mill`, `fpga/mill.bat` | The Mill project (com-lihaoyi/mill 1.1.7) | MIT |
| Chisel, Mill, firtool, ESP-IDF and the Rust crates | build time only, not in this repository | their projects | Apache-2.0, MIT and others |

## Written by Florin

GPL-2.0-or-later (`LICENSE-GPL-V2`, `LICENSE-GPL-V3`):

- the disc images of the cores with a CD drive: `firmware/handheld/src/core/disc.rs`, `core/files_disc.rs`, the
  host tests in `firmware/handheld/host_tests/disc/` and `scripts/rev2/saturn_mkdisc.py`; the UI host harness
  `firmware/handheld/host_tests/ui/`;

- the firmware additions: `firmware/handheld/src/core/on_demand.rs` (on-demand core files: save states for the cores
  on the SD card), `core/cheats.rs` (cheats from `.cht` files), `util/atomic_file.rs` (safe saves, `.bak`),
  `util/localtime.rs` (time zone), and the UI drawn by the firmware itself (`ui/draw.rs`, `ui/frame.rs`, the screens
  in `ui/*_screen.rs`, the in-game menu and its panels, `ui/chrome.rs`, `ui/power_menu.rs`, `ui/shell.rs`,
  `ui/timer.rs`), which replaced the Slint UI. They are part of a GPL-3.0-only program, so the firmware as a whole is GPL-3.0-only;
- the Game Boy save-state walker `fpga/src/main/scala/net/gamebub/core/gameboy/GbSaveStateWalker.scala`, the Game Boy
  test simulator `fpga/sim/test_main.cpp` and `scripts/rev2/gb_test_sim.sh`;
- the LCD aspect scaler (used by cores on the SD card): `fpga/src/main/scala/platform/handheld/LcdAspectScaler.scala`,
  `lib/video/PolyphaseScaler.scala`, `net/gamebub/framework/interface/VideoScalerV0.scala` and its wiring in
  `HandheldTop.scala`, `fpga/src/test/scala/platform/handheld/LcdAspectScalerSpec.scala`;
- `fpga/src/test/scala/lib/mem/sdram/BurstSdramControllerSpec.scala`;
- the build scripts `scripts/rev2/make_vivado_bundle.py`, `pack_vivado_bundles.py`, `finish_bitstream.py`,
  `make_system_data.sh`;
- the "Retro Bub" logo (pixel art; the letters "e" and "Bub" keep the pixels of the original Game Bub logo's font):
  `firmware/handheld/res/logo.png` and the two theme masks `logo-face.png`, `logo-shadow.png`, the boot design's
  `fpga/src/main/resources/logo.png`, all generated by `scripts/rev2/make_logo.py`;
- the rev2 drawing in the first-start tutorial, `firmware/handheld/res/device-rev2.png`, generated by
  `scripts/rev2/make_device_rev2.py` (the sizes measured from Eli Lipsitz's rev2 case and board).

Florin's changes to Eli Lipsitz's files (the Game Boy core fixes, the GBA Classic NES Series support, the firmware's
`core/`, `ui/`, `bitstream/` and `device/` modules, `HandheldTop.scala`, `XpmFifoAsync.scala`, `build_core.py`, ...)
are under those files' licenses.

## Console pictures

The pictures of the consoles in the Easy menu (`assets/consoles/*.png`, and `firmware/handheld/res/consoles/*.rbi`
made from them by `scripts/rev2/make_console_icons.py`, which are part of the firmware image) are from
[KyleBing/retro-game-console-icons](https://github.com/KyleBing/retro-game-console-icons) (`b4facf0`, the 600-pixel
TrimUI series), licensed under CC BY 4.0. Changes: the files were renamed after the cores (FC -> NES, SFC -> SNES,
MS -> SMS, PS -> PSX, ARCADE -> Other; DC is unchanged) and, for the firmware, scaled down to fit 96 x 64 with 15-bit color.
`Jaguar.png` is not from that set: it is Florin's, drawn by `scripts/rev2/draw_jaguar_icon.py`, GPL-3.0-only.

The standard console pictures of the card page (`web/card/icons/*.png`, written to a user's card as
`games/consoles/*.rbi`) are from the same collection and commit, copied unchanged, CC BY 4.0; `JAGUAR.png` there is
the project's own. See `web/card/icons/README.md`; `scripts/rev2/update_console_icons.py` refreshes them.

## Titles and genres of the games

`scripts/rev2/genres.txt` and `web/card/lib/genres.rbn`, which is made from it and is also part of the firmware image: the
titles are from [libretro-database](https://github.com/libretro/libretro-database) (CC BY-SA 4.0) and
[Wikidata](https://www.wikidata.org/) (CC0). The two files are CC BY-SA 4.0; see `web/card/lib/GENRES-LICENSE.md`.

## Not included

No BIOS (Game Boy / Game Boy Color / Game Boy Advance boot ROMs) and no games.

"Game Bub" is Eli Lipsitz's project and trademark; this firmware is unofficial and uses neither the name nor the logo
as its own.
