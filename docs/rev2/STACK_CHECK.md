# Stack check of a firmware image

Run after every firmware build, before the image goes to a console:

```
python3 scripts/rev2/check_stack_realign.py <target dir>/xtensa-esp32s3-espidf/release/handheld
```

It prints `OK: no function moves its stack pointer after entry` or a list of
`FAIL: <function> moves a1 at <address>` and exits with 1. The tools
(`xtensa-esp32s3-elf-nm`, `-objcopy`) are found on `PATH`, under
`IDF_TOOLS_PATH` or `~/.espressif`, or in the folder given with `--tools`.

## What it looks for

The ESP32-S3 uses the windowed ABI: the registers of a caller are saved, when
the register window is needed, 16 bytes below the stack pointer of the
function it called, and restored from the same place when that function
returns.

A function with a local variable aligned beyond 16 bytes gets a prologue that
moves `a1` again after `entry` to align it. The compiler does not put `a1`
back before `retw`. If the caller's registers were saved while the function
ran (a task switch, a deep call), they are restored from the wrong place, and
the firmware crashes later with a stack pointer or a pointer that is a small
number or a stale value. The crashes look random and depend on timing.

`std::sync::mpsc::channel()` is such a local: the channel is aligned to 64
bytes while it is built. A channel made in the function that ran on every
button press of the in-game menu crashed the firmware all over (GB-382).

## What to do when it fails

Keep the over-aligned value off the stack of the named function:

- for a queue between threads use `util::queue::channel()`, built in an `Arc`;
- for a one-shot wake-up use `util::signal::Signal`.

`host_tests/ui` cannot find this: it runs on the PC, with another compiler
back end and another ABI.

# Drawing code and the instruction cache

`firmware/handheld/draw_order.ld` puts the functions that draw the screens side by side in the
flash, so that the speed of the menus does not change with every build. After a change of the
drawing code:

```
python3 scripts/rev2/check_draw_order.py <target dir>/xtensa-esp32s3-espidf/release/handheld
```

It prints, for the Consoles and the Games screen, how many sets of the cache have more code than
they can hold, and exits with 1 if there are more than four. A new function that runs for every line goes
into both files.
