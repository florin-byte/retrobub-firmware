//! A wallpaper behind the menus: a JPEG of the card's `wallpaper` folder (GB-436).
//! The idea, the JPEG decoder and the first version came from a user of this firmware.
//!
//! The console has no memory to keep a picture of the whole screen, and reading it from the card
//! for every frame made the menus half as fast. When a wallpaper is chosen it is decoded once
//! (`bake`) into a part of the console's flash that nothing else uses, and drawn from there as if
//! it were a part of the firmware. It is mixed with the background of an older theme, and the
//! screens draw over it, with panels under their text (`ui/look.rs`).
//!
//! The flash has places for two pictures: the one shown stays whole until the next is complete.

use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use super::look;
use super::pixel::Argb1555;
use super::widgets::Colors;
use crate::util::jpeg;

/// The folder of the card the pictures are in.
pub const FOLDER: &str = "wallpaper";
const MAGIC: &[u8; 4] = b"RBW3";
/// One place. Two fit between the `nvs` and `factory` partitions (`partitions.csv`).
const PLACE: usize = 0x30000;
/// The smallest part of the flash that can be erased. The header of a place has the first one.
const SECTOR: usize = 4096;
/// The picture that is a part of the firmware, and the name it is saved and shown by: no file of a
/// card can have it.
pub const OWN: &str = ":Green hill";
static OWN_PICTURE: &[u8] = include_bytes!("../../res/green_hill.jpg");
/// The pictures offered in the Settings, at most.
pub const MOST: usize = 40;
/// How much of a pixel is the wallpaper, in eighths; the rest is the background of the theme.
const SHARE: u32 = 3;

/// The wallpaper that is drawn: its pixels, two bytes each, and its width.
#[derive(Clone, Copy)]
struct Shown {
    px: &'static [u8],
    w: usize,
}

static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);
/// Held while a picture is prepared. False: the card is not ours to read.
static BAKING: Mutex<bool> = Mutex::new(true);

fn lock<T>(mutex: &'static Mutex<T>) -> MutexGuard<'static, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A wallpaper is drawn.
pub fn on() -> bool {
    lock(&SHOWN).is_some()
}

/// Draw the last picture that was prepared for a screen of this size, if there is one.
pub fn enable(w: usize, h: usize) {
    let newest = flash::all().and_then(|all| newest(all, w, h).map(|(place, _)| &all[place * PLACE + SECTOR..][..w * h * 2]));
    *lock(&SHOWN) = newest.map(|px| Shown { px, w });
}

/// No wallpaper.
pub fn disable() {
    *lock(&SHOWN) = None;
}

/// What the first bytes of a place are, for picture number `turn`.
fn header(w: usize, h: usize, turn: u32) -> [u8; 12] {
    let mut header = [0; 12];
    header[..4].copy_from_slice(MAGIC);
    header[4..6].copy_from_slice(&(w as u16).to_le_bytes());
    header[6..8].copy_from_slice(&(h as u16).to_le_bytes());
    header[8..].copy_from_slice(&turn.to_le_bytes());
    header
}

/// The place of the last complete picture of this size, and its number.
fn newest(all: &[u8], w: usize, h: usize) -> Option<(usize, u32)> {
    let turn = |place: usize| {
        let at = place * PLACE;
        let turn = u32::from_le_bytes(all.get(at + 8..at + 12)?.try_into().ok()?);
        (all[at..at + 12] == header(w, h, turn)).then_some((place, turn))
    };
    (0..2).filter_map(turn).max_by_key(|(_, turn)| *turn)
}

/// The card is given to the computer, until the console starts again: a picture being prepared is
/// finished first, and no other one is begun.
pub fn give_card_away() {
    *lock(&BAKING) = false;
}

/// What a pixel of the picture is mixed with, and how much of it is left, in eighths: red and blue,
/// then green, with their parts.
fn under(color: Argb1555, share: u32) -> (u32, u32) {
    let color = color.as_u16() as u32;
    ((color & 0x7C1F) * (8 - share) + 0x1004, (color & 0x03E0) * (8 - share) + 0x80)
}

/// The pixel `picture` mixed with `under`, the three colors rounded.
fn mix(picture: u16, under: (u32, u32), share: u32) -> Argb1555 {
    let picture = picture as u32;
    let (rb, g) = ((picture & 0x7C1F) * share + under.0, (picture & 0x03E0) * share + under.1);
    Argb1555::from_raw(0x8000 | (rb >> 3 & 0x7C1F) as u16 | (g >> 3 & 0x03E0) as u16)
}

/// Columns `x ..` of line `y` of what is behind a screen `height` lines high: the wallpaper, as
/// much of it as the theme wants; without one the land of the theme's style, or its background.
pub fn paint(y: i32, x: i32, px: &mut [Argb1555], c: &Colors<Argb1555>, height: i32) {
    let style = c.look.style();
    px.fill(style.map_or(c.bg, |s| look::rgb(look::shade(&s.land, y, height - 1))));
    let line = (*lock(&SHOWN)).and_then(|s| {
        let (y, x) = (usize::try_from(y).ok()?, usize::try_from(x).ok()?);
        s.px.get(y * s.w * 2..(y + 1) * s.w * 2)?.get(x * 2..)
    });
    let (color, share) = style.map_or((c.bg, SHARE), |s| (look::rgb(s.tint.0), s.tint.1));
    let under = under(color, share);
    for (p, b) in px.iter_mut().zip(line.unwrap_or(&[]).chunks_exact(2)) {
        *p = mix(u16::from_le_bytes([b[0], b[1]]), under, share);
    }
}

/// The pictures of the folder, by name.
pub fn files(dir: &Path) -> Vec<String> {
    let mut names = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else { return names };
    for name in entries.flatten().filter_map(|e| e.file_name().into_string().ok()) {
        let lower = name.to_ascii_lowercase();
        if name.starts_with('.') || !(lower.ends_with(".jpg") || lower.ends_with(".jpeg")) {
            continue;
        }
        let at = names.partition_point(|n: &String| n.to_ascii_lowercase() < lower);
        if at < MOST {
            names.insert(at, name);
            names.truncate(MOST);
        }
    }
    names
}

/// The name of a picture as the Settings show it: without its ending, and not too long.
pub fn label(file: &str) -> String {
    if file == OWN {
        return file[1..].to_string();
    }
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    if stem.chars().count() <= 16 {
        return stem.to_string();
    }
    stem.chars().take(15).chain(['~']).collect()
}

/// Make the picture `name` of the folder the wallpaper. If it cannot be used, the one there was
/// stays. What was wrong, for the user to read.
pub fn bake(dir: &Path, name: &str, w: usize, h: usize) -> Result<(), String> {
    let ours = lock(&BAKING);
    if !*ours {
        return Err("The card is with the computer".into());
    }
    let file = if name == OWN { None } else { Some(File::open(dir.join(name)).map_err(|e| format!("Wallpaper not opened: {e}"))?) };
    let all = flash::all().ok_or("No place for a wallpaper in the flash")?;
    // The other place than the one of the picture shown now.
    let (place, turn) = newest(all, w, h).map_or((0, 0), |(place, turn)| (1 - place, turn.wrapping_add(1)));
    if SECTOR + w * h * 2 > PLACE {
        return Err("The screen is too large for a wallpaper".into());
    }
    let source: &mut dyn Read = match &file {
        Some(file) => &mut &*file,
        None => &mut &*OWN_PICTURE,
    };
    fill(place * PLACE, source, w, h, turn).map_err(|e| format!("Wallpaper: {e}"))?;
    drop(ours);
    enable(w, h);
    Ok(())
}

/// Decode `source` into the place that starts at `start`. Not inlined: as a part of `bake` the
/// Xtensa compiler fails on it ("Cannot select: Constant<4096>").
#[inline(never)]
fn fill(start: usize, source: &mut dyn Read, w: usize, h: usize, turn: u32) -> Result<(), jpeg::JpegError> {
    let end = start + SECTOR + w * h * 2;
    flash::erase(start, (end - start).next_multiple_of(SECTOR))?;
    let mut out = BufWriter::with_capacity(SECTOR, Pixels { at: start + SECTOR, end });
    jpeg::decode_cover(source, w, h, &mut out)?;
    out.flush()?;
    // The header last: without it there is no picture in the place.
    flash::write(start, &header(w, h, turn))?;
    Ok(())
}

/// Writes one after another into an erased place.
struct Pixels {
    at: usize,
    end: usize,
}

impl Write for Pixels {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if data.len() > self.end - self.at {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        flash::write(self.at, data)?;
        self.at += data.len();
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The part of the flash between the `nvs` and `factory` partitions. It is in no partition, in the
/// official firmware either, so the partition table stays as it is.
#[cfg(target_os = "espidf")]
mod flash {
    use esp_idf_svc::sys;
    use std::sync::OnceLock;

    const START: usize = 0xA0000;

    struct Area(*const sys::esp_partition_t, &'static [u8]);
    // The partition is never taken away, and its functions may be called from any thread.
    unsafe impl Send for Area {}
    unsafe impl Sync for Area {}

    fn area() -> Option<&'static Area> {
        static AREA: OnceLock<Option<Area>> = OnceLock::new();
        AREA.get_or_init(|| unsafe {
            let size = 2 * super::PLACE;
            let mut partition = std::ptr::null();
            let data = sys::esp_partition_type_t_ESP_PARTITION_TYPE_DATA;
            let kind = sys::esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_DATA_UNDEFINED;
            let made = sys::esp_partition_register_external(std::ptr::null_mut(), START, size, c"wallpaper".as_ptr(), data, kind, &mut partition);
            if made != sys::ESP_OK {
                log::warn!("wallpaper: no place in the flash: {made}");
                return None;
            }
            let (mut start, mut handle) = (std::ptr::null(), 0);
            let memory = sys::esp_partition_mmap_memory_t_ESP_PARTITION_MMAP_DATA;
            let mapped = sys::esp_partition_mmap(partition, 0, size, memory, &mut start, &mut handle);
            if mapped != sys::ESP_OK {
                log::warn!("wallpaper: the flash is not mapped: {mapped}");
                return None;
            }
            Some(Area(partition, std::slice::from_raw_parts(start.cast(), size)))
        })
        .as_ref()
    }

    /// Both places, as memory.
    pub fn all() -> Option<&'static [u8]> {
        area().map(|area| area.1)
    }

    fn check(result: sys::esp_err_t) -> std::io::Result<()> {
        if result == sys::ESP_OK { Ok(()) } else { Err(std::io::Error::other("the flash was not written")) }
    }

    pub fn erase(at: usize, len: usize) -> std::io::Result<()> {
        let area = area().ok_or(std::io::ErrorKind::NotFound)?;
        check(unsafe { sys::esp_partition_erase_range(area.0, at, len) })
    }

    pub fn write(at: usize, data: &[u8]) -> std::io::Result<()> {
        let area = area().ok_or(std::io::ErrorKind::NotFound)?;
        check(unsafe { sys::esp_partition_write(area.0, at, data.as_ptr().cast(), data.len()) })
    }
}

/// On the computer: memory that behaves as the flash does.
#[cfg(not(target_os = "espidf"))]
pub(crate) mod flash {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::OnceLock;

    const SIZE: usize = 2 * super::PLACE;
    /// For the tests: so many writes work, then none.
    pub static WRITES: AtomicUsize = AtomicUsize::new(usize::MAX);

    fn start() -> *mut u8 {
        static START: OnceLock<usize> = OnceLock::new();
        *START.get_or_init(|| Box::leak(vec![0xFFu8; SIZE].into_boxed_slice()).as_mut_ptr() as usize) as *mut u8
    }

    pub fn all() -> Option<&'static [u8]> {
        Some(unsafe { std::slice::from_raw_parts(start(), SIZE) })
    }

    pub fn erase(at: usize, len: usize) -> std::io::Result<()> {
        assert!(at % super::SECTOR == 0 && len % super::SECTOR == 0 && at + len <= SIZE);
        unsafe { start().add(at).write_bytes(0xFF, len) };
        Ok(())
    }

    pub fn write(at: usize, data: &[u8]) -> std::io::Result<()> {
        if WRITES.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1)).is_err() {
            return Err(std::io::Error::other("the flash was not written"));
        }
        assert!(at + data.len() <= SIZE);
        for (i, v) in data.iter().enumerate() {
            unsafe {
                let p = start().add(at + i);
                assert_eq!(*p, 0xFF, "written twice without erasing");
                *p = *v;
            }
        }
        Ok(())
    }
}
