//! GB-434: measurements for building the games index on the console (feature `scan-probe`).
//!
//! Before the scan itself is written, this answers on a real console and a real card what cannot be
//! known on a PC: how much memory the firmware has right after it has started and how much the menu
//! leaves, in which pieces; whether the blocks a scan and a PNG decoder would need can be had; how
//! long walking the card takes with and without asking for each entry's kind; how fast files are
//! opened and read. The memory is noted twice while the firmware starts, and the rest runs each time
//! the Tools screen is opened, on the worker thread. Everything is appended to
//! `/games/scan-probe.txt` on the card. Nothing here is part of a release.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;

use esp_idf_svc::sys;

const CARD: &str = "/sdcard";
const OUT: &str = "/sdcard/games/scan-probe.txt";
const CAPS: u32 = sys::MALLOC_CAP_INTERNAL | sys::MALLOC_CAP_8BIT;
/// Folders waiting to be walked; more than this are counted and left out.
const PENDING: usize = 64;
/// Files opened to time an open and a first read.
const SAMPLES: usize = 48;

/// The blocks asked for together, by what would need them.
const WANTED: &[(&str, &[usize])] = &[
    // The index builder: a sort arena and its buffers and tables (the sizes of two CHD pieces).
    ("scan", &[18_816, 12_288]),
    // A PNG decoder: the inflate window, then its state and two rows.
    ("png", &[32_768, 11_264]),
    ("png-small-window", &[16_384, 11_264]),
    ("scan+png", &[32_768, 18_816, 12_288, 11_264]),
    ("one-40k", &[40_960]),
    ("one-48k", &[49_152]),
];

fn ms() -> u64 {
    (unsafe { sys::esp_timer_get_time() } / 1000) as u64
}

fn open_out() -> Option<File> {
    let _ = std::fs::create_dir_all("/sdcard/games");
    OpenOptions::new().create(true).append(true).open(OUT).ok()
}

#[inline(never)]
fn memory(out: &mut File, point: &str) {
    // Read everything first: writing the lines must not change what they report. `min` is the
    // lowest since the firmware started, not since the last line.
    let free = unsafe { sys::heap_caps_get_free_size(CAPS) };
    let min = unsafe { sys::heap_caps_get_minimum_free_size(CAPS) };
    let largest = unsafe { sys::heap_caps_get_largest_free_block(CAPS) };
    let regions = crate::heap_map::regions();
    let _ = writeln!(out, "mem {point}: free={free} lowest_since_boot={min} largest={largest}");
    for (i, r) in regions.list.iter().enumerate() {
        let _ = writeln!(
            out,
            "  r{i}: start={:08X} size={} free={} largest={} free_blocks={} used_blocks={}",
            r.start, r.size, r.free, r.largest, r.free_blocks, r.used_blocks
        );
    }
    let _ = out.sync_all();
}

/// GB-434: what happens along the row of consoles, kept in memory while the row is shown and
/// written when it is left (writing to the card at each event would change what is measured).
/// An event: the time in ms, a letter, two numbers below 4096.
static EVENTS: std::sync::Mutex<arrayvec::ArrayVec<[u32; 2], 400>> = std::sync::Mutex::new(arrayvec::ArrayVec::new_const());
static EVENTS_ON: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

pub fn events_on(on: bool) {
    EVENTS_ON.store(on, core::sync::atomic::Ordering::Relaxed);
}

pub fn event(kind: u8, a: u32, b: u32) {
    if EVENTS_ON.load(core::sync::atomic::Ordering::Relaxed) {
        if let Ok(mut events) = EVENTS.lock() {
            let _ = events.try_push([ms() as u32, (kind as u32) << 24 | (a & 0xFFF) << 12 | b & 0xFFF]);
        }
    }
}

/// K: the selected console changed (console, pictures ready: 1 selected, 2 next, 4 previous).
/// B / D: a button event carried out / dropped as late (button, 1 pressed + 2 repeat).
/// Q: a picture is asked for (console). W: the worker read it (console, ms). A: the screen has it
/// (console). R: a frame was drawn (ms, pictures ready + 8 x the selected console).
pub fn events_write() {
    let Some(mut out) = open_out() else { return };
    if let Ok(mut events) = EVENTS.lock() {
        let _ = writeln!(out, "events ({}{}):", events.len(), if events.is_full() { ", full" } else { "" });
        for [at, what] in events.iter() {
            let _ = writeln!(out, "  {at} {} {} {}", (what >> 24) as u8 as char, what >> 12 & 0xFFF, what & 0xFFF);
        }
        events.clear();
    }
    let _ = out.sync_all();
}

/// The memory at a point named by the caller.
pub fn mark(name: &str) {
    if let Some(mut out) = open_out() {
        let _ = writeln!(out, "--- {} ms", ms());
        memory(&mut out, name);
    }
}

/// The memory at a point of the firmware's start, before the menus exist.
pub fn point(name: &str) {
    if let Some(mut out) = open_out() {
        let _ = writeln!(out, "--- start of the firmware, {} ms", ms());
        memory(&mut out, name);
    }
}

/// After "Scan card for games": how long it took and how much stack and memory it left.
pub fn scan_done(took_ms: u64, outcome: &dyn core::fmt::Debug) {
    let stack = unsafe { sys::uxTaskGetStackHighWaterMark(core::ptr::null_mut()) };
    let free = unsafe { sys::heap_caps_get_free_size(CAPS) };
    let least = unsafe { sys::heap_caps_get_minimum_free_size(CAPS) };
    if let Some(mut out) = open_out() {
        let _ = writeln!(out, "scan card: {took_ms} ms, {outcome:?}");
        let _ = writeln!(out, "scan card: worker stack least free {stack}, memory free {free}, least since the start {least}");
        let _ = out.sync_all();
    }
}

/// Whether the blocks can be had. Nothing is written while they are held: the menu is drawn by
/// another thread, which must not find the heap empty for longer than the calls themselves.
#[inline(never)]
fn blocks(out: &mut File) {
    let regions = crate::heap_map::regions();
    for (name, sizes) in WANTED {
        let mut got = [core::ptr::null_mut::<core::ffi::c_void>(); 4];
        let mut place = [-1i32; 4];
        for (i, &bytes) in sizes.iter().enumerate() {
            got[i] = unsafe { sys::heap_caps_malloc(bytes, CAPS) };
            if !got[i].is_null() {
                let at = got[i] as usize;
                place[i] = regions.list.iter().position(|r| at >= r.start && at < r.start + r.size).map_or(-2, |r| r as i32);
            }
        }
        let left = unsafe { sys::heap_caps_get_free_size(CAPS) };
        let largest = unsafe { sys::heap_caps_get_largest_free_block(CAPS) };
        let all = got.iter().take(sizes.len()).all(|p| !p.is_null());
        for pointer in got {
            if !pointer.is_null() {
                unsafe { sys::heap_caps_free(pointer) };
            }
        }
        let _ = write!(out, "blocks {name}: {}", if all { "ok" } else { "NO" });
        for (&bytes, at) in sizes.iter().zip(place) {
            let _ = write!(out, " {bytes}@r{at}");
        }
        let _ = writeln!(out, " (-1: not had); while held free={left} largest={largest}");
    }
    let _ = out.sync_all();
}

/// A name that ends like a file's: a dot and one to four letters or digits.
fn has_extension(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty() && (1..=4).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

/// Walk the whole card. `every`: ask for the kind of every entry (a `stat` each) and keep a few
/// files for `opens`; otherwise only of the names that do not end like a file's. Returns the number
/// of files.
#[inline(never)]
fn walk(out: &mut File, every: bool, files_before: u32, samples: &mut Vec<PathBuf>, largest: &mut (u64, Option<PathBuf>)) -> u32 {
    let start = ms();
    let (mut dirs, mut files, mut stats, mut names, mut most, mut depth_most) = (0u32, 0u32, 0u32, 0u32, 0u32, 0u32);
    let (mut unread, mut not_utf8, mut stat_failed, mut left_out) = (0u32, 0u32, 0u32, 0u32);
    let mut slowest = (0u64, 0u32);
    let every_nth = (files_before / SAMPLES as u32).max(1);
    let mut pending: Vec<(PathBuf, u32)> = Vec::with_capacity(PENDING);
    pending.push((PathBuf::from(CARD), 0));
    while let Some((dir, depth)) = pending.pop() {
        let began = ms();
        let Ok(entries) = dir.read_dir() else {
            unread += 1;
            continue;
        };
        dirs += 1;
        depth_most = depth_most.max(depth);
        let mut here = 0u32;
        for entry in entries {
            let Ok(entry) = entry else {
                unread += 1;
                continue;
            };
            here += 1;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                not_utf8 += 1;
                continue;
            };
            names += name.len() as u32;
            if name.starts_with('.') {
                continue;
            }
            let mut is_dir = false;
            if every || !has_extension(name) {
                stats += 1;
                match entry.metadata() {
                    Ok(meta) => {
                        is_dir = meta.is_dir();
                        if every && !is_dir && meta.len() > largest.0 {
                            *largest = (meta.len(), Some(entry.path()));
                        }
                    }
                    Err(_) => stat_failed += 1,
                }
            }
            if is_dir {
                if pending.len() < PENDING {
                    pending.push((entry.path(), depth + 1));
                } else {
                    left_out += 1;
                }
            } else {
                files += 1;
                if every && files % every_nth == 0 && samples.len() < SAMPLES {
                    samples.push(entry.path());
                }
            }
        }
        most = most.max(here);
        let took = ms() - began;
        if took > slowest.0 {
            slowest = (took, here);
        }
    }
    let _ = writeln!(
        out,
        "walk {}: {} ms, dirs={dirs} files={files} stats={stats} name_bytes={names} most_in_a_dir={most} \
         deepest={depth_most} slowest_dir={} ms ({} entries); unread={unread} not_utf8={not_utf8} \
         stat_failed={stat_failed} dirs_left_out={left_out}",
        if every { "stat-all" } else { "stat-few" },
        ms() - start,
        slowest.0,
        slowest.1
    );
    let _ = out.sync_all();
    files
}

/// What a scan that reads something of every game would pay per file: an open and a first sector.
#[inline(never)]
fn opens(out: &mut File, samples: &[PathBuf]) {
    let mut sector = [0u8; 512];
    let (start, mut done, mut slowest) = (ms(), 0u32, 0u64);
    for path in samples {
        let began = ms();
        if File::open(path).and_then(|mut file| file.read(&mut sector)).is_ok() {
            done += 1;
        }
        slowest = slowest.max(ms() - began);
    }
    let _ = writeln!(out, "open + first sector: {done} of {} files in {} ms, slowest {slowest} ms", samples.len(), ms() - start);
}

/// Read speed, in a row and in single sectors far apart, on the largest file of the card.
#[inline(never)]
fn reads(out: &mut File, largest: &(u64, Option<PathBuf>)) {
    let Some(mut file) = largest.1.as_ref().and_then(|path| File::open(path).ok()) else {
        let _ = writeln!(out, "read: no file to read");
        return;
    };
    let size = largest.0;
    let mut buffer = vec![0u8; 4096];
    let (start, mut total) = (ms(), 0usize);
    while total < 1024 * 1024 {
        match file.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(n) => total += n,
        }
    }
    let _ = writeln!(out, "read in a row: {total} bytes in {} ms (4 KB at a time, file of {size} bytes)", ms() - start);
    let start = ms();
    let mut done = 0;
    if size >= 1024 {
        for i in 0..64u64 {
            // Far apart and not in order.
            let at = (i * 2_654_435_761 % (size - 512)) & !511;
            if file.seek(SeekFrom::Start(at)).is_ok() && matches!(file.read(&mut buffer[..512]), Ok(512)) {
                done += 1;
            }
        }
    }
    let _ = writeln!(out, "read far apart: {done} of 64 sectors in {} ms", ms() - start);
    let _ = out.sync_all();
}

/// Decode up to twelve covers with exactly the two blocks tried by blocks(). Output is streamed
/// into its CRC; retaining a 12800-byte thumbnail would ask the heap for an unnecessary third block.
#[inline(never)]
fn pngs(out: &mut File) {
    use crate::util::png_thumb as png;

    let window = unsafe { sys::heap_caps_calloc(1, png::WINDOW_BYTES, CAPS) };
    let small = unsafe { sys::heap_caps_calloc(1, png::SMALL_BYTES, CAPS) };
    if window.is_null() || small.is_null() {
        let _ = writeln!(out, "png: buffers unavailable window={} small={}",
            !window.is_null(), !small.is_null());
        if !window.is_null() {
            unsafe { sys::heap_caps_free(window) };
        }
        if !small.is_null() {
            unsafe { sys::heap_caps_free(small) };
        }
        return;
    }
    // SAFETY: both allocations are exclusive, live until the frees below, with the requested sizes.
    let window_bytes = unsafe {
        core::slice::from_raw_parts_mut(window.cast::<u8>(), png::WINDOW_BYTES)
    };
    let small_bytes = unsafe {
        core::slice::from_raw_parts_mut(small.cast::<u8>(), png::SMALL_BYTES)
    };
    let _ = writeln!(out, "png buffers: window={} small={} state={} alignment={} RGBA8_max={}",
        png::WINDOW_BYTES, png::SMALL_BYTES, png::STATE_BYTES, png::STATE_ALIGNMENT,
        png::max_width(6, 8));
    let (mut count, mut good, mut errors, mut interlaced, mut total) = (0u32, 0u32, 0u32, 0u32, 0u64);
    match std::fs::read_dir("/sdcard/games/png-probe") {
        Ok(entries) => {
            for entry in entries {
                let Ok(entry) = entry else {
                    errors += 1;
                    let _ = writeln!(out, "png: directory entry read failed");
                    continue;
                };
                let path = entry.path();
                if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("png")) {
                    continue;
                }
                if count == 12 {
                    break;
                }
                count += 1;
                let mut crc = !0;
                let mut size = 0;
                let mut dimensions = None;
                let began = ms();
                let result = File::open(&path).map_err(|_| "open failed").and_then(|mut file| {
                    size = file.metadata().map_or(0, |meta| meta.len());
                    png::decode(&mut file, window_bytes, small_bytes,
                        &mut |line| crc = png::crc32_update(crc, line),
                        &mut |row| dimensions = Some(row.info))
                });
                let took = ms() - began;
                total += took;
                match result {
                    Ok(info) => {
                        good += 1;
                        let _ = writeln!(out,
                            "png {}: bytes={size} {}x{} color={} depth={} ms={took} crc32={:08X}",
                            path.display(), info.width, info.height, info.color, info.depth, !crc);
                    }
                    Err(error) => {
                        errors += 1;
                        if error == "interlaced PNG not supported" {
                            interlaced += 1;
                        }
                        let _ = writeln!(out,
                            "png {}: bytes={size} info={dimensions:?} ms={took} error={error}",
                            path.display());
                    }
                }
            }
        }
        Err(error) => {
            let _ = writeln!(out, "png: cannot read /sdcard/games/png-probe: {error}");
        }
    }
    unsafe {
        sys::heap_caps_free(window);
        sys::heap_caps_free(small);
    }
    let mean = if count == 0 { 0 } else { total / count as u64 };
    let _ = writeln!(out,
        "png total: covers={count} ok={good} errors={errors} interlaced={interlaced} ms={total} mean_ms={mean}");
    let _ = out.sync_all();
}

pub fn run() {
    let Some(mut out) = open_out() else {
        log::warn!("scan probe: cannot write {OUT}");
        return;
    };
    let _ = writeln!(out, "--- Tools opened, {} ms after the start", ms());
    // The menu may still be changing screens when this is taken.
    memory(&mut out, "menu");
    let mut samples = Vec::with_capacity(SAMPLES);
    let mut largest = (0u64, None);
    let files = walk(&mut out, false, 0, &mut samples, &mut largest);
    memory(&mut out, "after stat-few");
    walk(&mut out, true, files, &mut samples, &mut largest);
    opens(&mut out, &samples);
    reads(&mut out, &largest);
    drop(samples);
    memory(&mut out, "before blocks");
    // Last: it takes the lowest-since-boot figure down for every line after it.
    blocks(&mut out);
    pngs(&mut out);
    let stack = unsafe { sys::uxTaskGetStackHighWaterMark(core::ptr::null_mut()) };
    let _ = writeln!(out, "worker stack: least free {stack} bytes since the start");
    let _ = out.sync_all();
    log::info!("scan probe: written to {OUT}");
}
