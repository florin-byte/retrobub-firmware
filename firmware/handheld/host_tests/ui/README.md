# UI host harness

Draws the firmware's own screens on the PC and writes one PNG per scene, so that a UI change can be
looked at and compared before it goes to a console.

The firmware's UI is plain Rust that draws one screen line at a time. Everything of it that does not
touch the hardware is compiled into this crate unchanged: the screens (`src/ui/*_screen.rs`, the
in-game menu and its panels, the status bar and the bars over the screen, the power menu), the
frame renderer (`src/ui/frame.rs`), the pixel type (`src/ui/pixel.rs`), the timers and the outline
pass of the in-game overlay. The harness sets a scene up, feeds it keys and collects the lines the
renderer sends, where the firmware hands them to the FPGA. The in-game scenes go through the outline
pass; transparent pixels keep alpha 0 in the PNG.

Until GB-345 the UI was drawn by Slint 1.12. The hashes in `reference/reference.txt` were taken
while it still was, so every scene is checked against what Slint drew.

Each scene runs in its own child process and, after its picture is taken, gets a key sequence that
walks past both ends of the list on screen. A panic fails the scene.

## Running

From `firmware/handheld`, with the PC's own target (no network needed once the firmware has been
built):

    cargo run --offline --manifest-path host_tests/ui/Cargo.toml --target x86_64-unknown-linux-gnu
    cargo test --offline --manifest-path host_tests/ui/Cargo.toml --target x86_64-unknown-linux-gnu

(`x86_64-pc-windows-msvc` on Windows.) The pictures do not depend on the computer: nothing of the
build host goes into them. `cargo test` runs the unit tests of the UI modules.

GB-434e also compiles the allocation-bounded card scanner unchanged. Its fixture index in
`assets/games_scan_fixture.rbg` is the committed Python witness; when the approved games Python
venv exists, tests compare against a fresh script run as well. The ignored test copies only names
and core/CUE text from the GB-419 card snapshot, never ROM payloads or covers. The 5,000-game test
uses the harness allocator and excludes only `read_dir`/directory iteration and `file_name` internals
when counting the scanner's own two allocations. Unicode tables can be regenerated with
`assets/generate_games_scan_tables.py` using that same Python venv.

Options after `--`:

- `--compare host_tests/ui/reference` compares the hashes with `reference.txt` in that folder, prints
  a `DIFF` line per scene that changed and exits with 1 if any did.
- `--write-reference` rewrites `reference/reference.txt` from this run. Do it only after looking at
  the pictures.
- `--scene <name>` runs one scene in this process (what the parent does for each scene).
- `--changes` checks the drawing of changes: every scene is taken through its steps twice, once
  redrawing only what the screens report as changed (as the firmware does) and once drawing every
  line, and the two pictures must be the same after each step. `UI_CHANGES_OUT=<folder>` writes
  the two pictures of a step that differs; `UI_SHOW_LINES` prints the lines sent.
- `--font-check` compares the glyph tables of `src/ui/draw.rs` with what `--gen-font` would write.
  `--gen-font` rewrites the tables (`src/ui/font*_data.rs`) from the font files.
- `--alloc` prints what each scene allocates on the PC (a guide only: sizes differ on the console).

Output: `out/<scene>.png` (ignored by git), one line `SCENE <name> OK 240x160 hash=...` per scene
and a final `RESULT` line. Exit code 0 only if no scene failed and none differs.

## Adding a scene

Add its name to `SCENES` and a branch to `setup()` in `src/main.rs`: fill the screen's data, call
`set_screen`, then send keys with `h.keys(&[...])`. Return `true` from `setup()` for scenes shown
over a running game, so they are rendered through the outline pass.

## What it does not cover

- The LCD driver, the FPGA overlay (which keeps only 2 bits per pixel while a core runs) and the
  transfer to it.
- Memory use and stack depth on the ESP32, and timing.
- The firmware's glue in `src/ui/mod.rs` and `src/ui/state`: the main loop, messages from the other
  threads, what an `Action` does to the hardware, the theme read from the settings. Values here are
  test data set by the harness.
- Animations over time (scrolling text is captured at its start position, except in `--animate`).
- "·" and "—": Slint drew neither (the UI's fonts lack the first; the second came only in texts made
  at run time, which its compiler did not embed). The firmware's own drawing has both, so the
  scenes with them (the list of partners, two of the waiting room) differ from the Slint pictures
  in those characters. With the two glyphs emptied they were the same (GB-340).

## The pictures of the Setup screen

`src/ui/setup_data.rs` is written by `host_tests/ui/assets/make_setup_data.py` (Python with Pillow,
run from `firmware/handheld`) from the PNG files in `res/`: the two drawings of the console and the
four marks of the legal page. `host_tests/ui/assets/setup_baked.rs` is appended to it as it is: the
row of the four marks as Slint 1.12 drew it on the 240 px wide screen, where they do not fit at
their size and were made narrower. That picture was taken from Slint's own frame (light theme) and
cannot be made again now that Slint is gone; the corners of the round marks on the console's
drawing (`ROUND`, `ROUND5` in `src/ui/setup_screen.rs`) were measured the same way.
