//! On-card index builder: two fallible arenas, a variable-length pool and an in-memory sort.
//! The Python builder is the byte-for-byte oracle; no ESP or third-party dependencies live here.

use std::cmp::Ordering as Cmp;
use std::fs::{self, File as StdFile, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[path = "games_scan_unicode.rs"]
pub(super) mod unicode;
#[path = "games_art.rs"]
mod art;

pub const LIMIT: u32 = 3072;
pub const MEMORY_ERROR: &str = "Not enough memory. Restart the console and try again.";
const SORT_SIZES: [usize; 4] = [61_440, 49_152, 36_864, 24_576];
const FREE_RESERVE: usize = 40 * 1024;
const WORK: usize = 12_288;
const CORES: usize = 64 * 40;
const TMP: &str = "games/scan.tmp";
const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Cores,
    Scanning,
    Titles,
    Sorting,
    Writing,
    /// GB-434: console pictures, then box art, from PNG files on the card. B keeps what is made.
    Icons,
    Covers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub folders: u32,
    pub games: u32,
    pub stage: Stage,
    /// Covers made by this scan, and the games in the new list (both only from Stage::Icons on).
    pub made: u32,
    pub total: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub games: u32,
    /// Games with a cover, those made by this scan included.
    pub covers: u32,
    /// Made by this scan from PNG files on the card.
    pub made: u32,
    pub icons: u32,
}

/// Static errors keep failure reporting independent of the heap, including allocation failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Memory,
    Cancelled,
    Limit(u32),
    Io,
    Invalid,
}

impl Error {
    pub fn message(self) -> &'static str {
        match self {
            Self::Memory => MEMORY_ERROR,
            Self::Cancelled => "Scan cancelled. Previous list kept.",
            Self::Limit(_) => "Too many games for a scan on the console. Use the card page on a computer.",
            Self::Io => "Card read or write failed. Try scanning again.",
            Self::Invalid => "Invalid card data or a name exceeds the scanner limits.",
        }
    }
}

impl From<io::Error> for Error {
    fn from(_: io::Error) -> Self {
        Self::Io
    }
}

type Result<T> = std::result::Result<T, Error>;

fn std_call<T>(f: impl FnOnce() -> T) -> T {
    #[cfg(test)]
    let _scope = tracking::StdScope::new();
    f()
}

/// One name of a folder. The console's FAT driver says with each name whether it is a folder, so
/// no name needs a `stat`; std is not used there (it allocates for every name, and its
/// `file_type()` reads ESP-IDF's type numbers wrongly).
struct Item {
    name: [u8; 256],
    len: usize,
    dir: bool,
}

impl Item {
    /// None for a name that is not UTF-8: such a file is left out.
    fn name(&self) -> Option<&str> {
        std::str::from_utf8(&self.name[..self.len]).ok()
    }
}

#[cfg(not(target_os = "espidf"))]
struct Directory(fs::ReadDir);

#[cfg(not(target_os = "espidf"))]
impl Iterator for Directory {
    type Item = io::Result<Item>;

    fn next(&mut self) -> Option<Self::Item> {
        std_call(|| {
            let entry = match self.0.next()? {
                Ok(entry) => entry,
                Err(error) => return Some(Err(error)),
            };
            let mut item = Item { name: [0; 256], len: 0, dir: false };
            let name = entry.file_name();
            let bytes = name.as_encoded_bytes();
            // A longer name cannot be on the console's card; here it is left out like a bad one.
            item.len = if bytes.len() <= 255 { bytes.len() } else { 0 };
            item.name[..item.len].copy_from_slice(&bytes[..item.len]);
            if bytes.len() > 255 {
                item.name[0] = 0xff;
                item.len = 1;
            }
            // A link to a folder is not followed, as in the script.
            item.dir = entry.file_type().is_ok_and(|t| t.is_dir());
            Some(Ok(item))
        })
    }
}

#[cfg(not(target_os = "espidf"))]
fn directory(root: &Path, path: &str) -> io::Result<Directory> {
    std_call(|| at(root, path, |p| fs::read_dir(p))).map(Directory)
}

#[cfg(target_os = "espidf")]
struct Directory(*mut esp_idf_svc::sys::DIR);

#[cfg(target_os = "espidf")]
impl Iterator for Directory {
    type Item = io::Result<Item>;

    fn next(&mut self) -> Option<Self::Item> {
        use esp_idf_svc::sys;
        // SAFETY: the handle is open until drop; the entry is read before the next call.
        let entry = unsafe { sys::readdir(self.0) };
        if entry.is_null() {
            return None;
        }
        let entry = unsafe { &*entry };
        let mut item = Item { name: [0; 256], len: 0, dir: entry.d_type as u32 == sys::DT_DIR };
        while item.len < 255 && entry.d_name[item.len] != 0 {
            item.name[item.len] = entry.d_name[item.len] as u8;
            item.len += 1;
        }
        Some(Ok(item))
    }
}

#[cfg(target_os = "espidf")]
impl Drop for Directory {
    fn drop(&mut self) {
        unsafe { esp_idf_svc::sys::closedir(self.0) };
    }
}

#[cfg(target_os = "espidf")]
fn directory(root: &Path, path: &str) -> io::Result<Directory> {
    let root = root.to_str().ok_or(io::ErrorKind::InvalidInput)?.trim_end_matches('/');
    let path = path.trim_end_matches('/');
    let mut name = [0u8; 1280];
    let end = root.len() + 1 + path.len();
    if end >= name.len() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    name[..root.len()].copy_from_slice(root.as_bytes());
    name[root.len()] = b'/';
    name[root.len() + 1..end].copy_from_slice(path.as_bytes());
    let end = if path.is_empty() { root.len() } else { end };
    name[end] = 0;
    // SAFETY: the name is NUL-terminated.
    let handle = unsafe { esp_idf_svc::sys::opendir(name.as_ptr().cast()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(Directory(handle))
}

#[cfg(test)]
pub(crate) mod tracking {
    use std::cell::Cell;

    #[derive(Clone, Copy)]
    struct Count {
        active: bool,
        own: bool,
        pointers: [(usize, usize); 16],
        live: usize,
        peak: usize,
        blocks: usize,
        largest: usize,
    }

    thread_local! {
        static COUNT: Cell<Count> = const { Cell::new(Count {
            active: false, own: true, pointers: [(0, 0); 16], live: 0, peak: 0, blocks: 0,
            largest: 0,
        }) };
    }

    pub fn allocation(pointer: usize, size: usize) {
        COUNT.with(|cell| {
            let mut c = cell.get();
            if c.active && c.own && pointer != 0 {
                c.blocks += 1;
                c.live += size;
                c.peak = c.peak.max(c.live);
                c.largest = c.largest.max(size);
                if let Some(slot) = c.pointers.iter_mut().find(|p| p.0 == 0) {
                    *slot = (pointer, size);
                }
                cell.set(c);

            }
        });
    }

    pub fn deallocation(pointer: usize) {
        COUNT.with(|cell| {
            let mut c = cell.get();
            if c.active {
                if let Some(slot) = c.pointers.iter_mut().find(|p| p.0 == pointer && pointer != 0) {
                    c.live -= slot.1;
                    *slot = (0, 0);
                    cell.set(c);
                }
            }
        });
    }

    pub fn start() {
        COUNT.with(|c| {
            let mut v = c.get();
            v.active = true;
            v.own = true;
            v.pointers = [(0, 0); 16];
            v.live = 0;
            v.peak = 0;
            v.blocks = 0;
            v.largest = 0;
            c.set(v);
        });
    }

    pub fn stop() -> (usize, usize, usize, usize) {
        COUNT.with(|c| {
            let mut v = c.get();
            v.active = false;
            c.set(v);
            (v.peak, v.blocks, v.largest, v.live)
        })
    }

    pub struct StdScope(bool);

    impl StdScope {
        pub fn new() -> Self {
            Self(COUNT.with(|c| {
                let mut v = c.get();
                let previous = v.own;
                v.own = false;
                c.set(v);
                previous
            }))
        }
    }

    impl Drop for StdScope {
        fn drop(&mut self) {
            COUNT.with(|c| {
                let mut v = c.get();
                v.own = self.0;
                c.set(v);
            });
        }
    }
}

struct Status<'a, F> {
    cancel: &'a AtomicBool,
    progress: F,
    value: Progress,
    last: Instant,
}

impl<F: FnMut(Progress)> Status<'_, F> {
    fn tick(&mut self, stage: Stage) -> Result<()> {
        #[cfg(test)]
        if faults::CANCEL.with(|c| c.get() == Some(stage)) {
            self.cancel.store(true, Ordering::Release);
        }
        if self.cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        self.value.stage = stage;
        if self.last.elapsed() >= Duration::from_millis(250) {
            (self.progress)(self.value);
            self.last = Instant::now();
        }
        Ok(())
    }
}

/// Twenty bytes per game: 3072 / 2457 / 1843 / 1228 slots for the four arena sizes.
#[derive(Clone, Copy)]
struct Entry {
    offset: u32,
    prefix: [u8; 12],
    core: u8,
    differing: u8,
    first: u8,
    reserved: u8,
}

impl Entry {
    fn empty() -> Self {
        Self { offset: 0, prefix: [0; 12], core: 0, differing: 255, first: 0, reserved: 0 }
    }
}

fn text(bytes: &[u8]) -> &str {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    std::str::from_utf8(&bytes[..end]).unwrap_or("")
}

fn get32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn put32(b: &mut [u8], at: usize, n: u32) {
    b[at..at + 4].copy_from_slice(&n.to_le_bytes());
}

fn put16(b: &mut [u8], at: usize, n: u16) {
    b[at..at + 2].copy_from_slice(&n.to_le_bytes());
}

/// A raw decomposed path can be longer than its <=255-byte NFC representation.
#[inline(never)]
fn at<T>(root: &Path, relative: &str, f: impl FnOnce(&Path) -> io::Result<T>) -> io::Result<T> {
    let root = root.to_str().ok_or(io::ErrorKind::InvalidInput)?.trim_end_matches('/');
    let mut name = [0u8; 1280];
    if root.len() + 1 + relative.len() > name.len() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    name[..root.len()].copy_from_slice(root.as_bytes());
    name[root.len()] = b'/';
    let end = root.len() + 1 + relative.len();
    name[root.len() + 1..end].copy_from_slice(relative.as_bytes());
    f(Path::new(std::str::from_utf8(&name[..end]).unwrap()))
}

fn open(root: &Path, relative: &str) -> io::Result<File> {
    #[cfg(test)]
    io_counts::update(|c| c.opens += 1);
    at(root, relative, |p| StdFile::open(p)).map(File)
}

/// An existing file, to read and to change in place.
fn open_update(root: &Path, relative: &str) -> io::Result<File> {
    #[cfg(test)]
    io_counts::update(|c| c.opens += 1);
    at(root, relative, |p| OpenOptions::new().read(true).write(true).open(p)).map(File)
}
fn create(root: &Path, relative: &str) -> io::Result<File> {
    #[cfg(test)]
    io_counts::update(|c| c.opens += 1);
    at(root, relative, |p| OpenOptions::new().read(true).write(true).create(true).truncate(true).open(p)).map(File)
}

fn mkdir(root: &Path, relative: &str) -> io::Result<()> {
    match at(root, relative, |p| fs::create_dir(p)) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        result => result,
    }
}

#[cfg(test)]
mod faults {
    use super::Stage;
    use std::cell::Cell;

    thread_local! {
        pub static IO: Cell<Option<u8>> = const { Cell::new(None) };
        pub static CANCEL: Cell<Option<Stage>> = const { Cell::new(None) };
        /// B arrives while a PNG is being decoded: at this read, counted over all pictures.
        pub static ART_READ: Cell<Option<u32>> = const { Cell::new(None) };
    }
}

fn checkpoint(step: u8) -> io::Result<()> {
    #[cfg(test)]
    if faults::IO.with(|fault| fault.get() == Some(step)) {
        return Err(io::ErrorKind::Other.into());
    }
    let _ = step;
    Ok(())
}

fn remove(root: &Path, relative: &str) -> io::Result<()> {
    #[cfg(test)]
    io_counts::update(|c| c.deletes += 1);
    match at(root, relative, |p| fs::remove_file(p)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn exists(root: &Path, relative: &str) -> io::Result<bool> {
    match metadata(root, relative) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// Only the fixed names under `games/`: two short buffers, so the frame stays small on the
/// thread that runs `recover` when the firmware starts.
fn rename(root: &Path, from: &str, to: &str) -> io::Result<()> {
    let root = root.to_str().ok_or(io::ErrorKind::InvalidInput)?.trim_end_matches('/');
    let mut names = [[0u8; 256]; 2];
    let mut ends = [0; 2];
    for (i, relative) in [from, to].into_iter().enumerate() {
        let end = root.len() + 1 + relative.len();
        if end > 256 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        names[i][..root.len()].copy_from_slice(root.as_bytes());
        names[i][root.len()] = b'/';
        names[i][root.len() + 1..end].copy_from_slice(relative.as_bytes());
        ends[i] = end;
    }
    fs::rename(Path::new(std::str::from_utf8(&names[0][..ends[0]]).unwrap()),
        Path::new(std::str::from_utf8(&names[1][..ends[1]]).unwrap()))
}

/// Also used at boot, after mounting the card. Idempotent at every commit interruption point.
pub fn recover(root: &Path) -> io::Result<()> {
    // With a list in place an old one left behind is stale: it must not come back later, when
    // thumbs.rbt may have been rewritten for another list.
    if exists(root, "games/index.rbg")? {
        remove(root, "games/index.rbg.old")?;
    } else if exists(root, "games/index.rbg.old")? {
        rename(root, "games/index.rbg.old", "games/index.rbg")?;
    }
    remove(root, "games/index.rbg.new")
}

fn clean(root: &Path) -> io::Result<()> {
    let entries = match directory(root, TMP) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        let Some(name) = entry.name() else { continue };
        let mut path = [0; 512];
        let mut n = 0;
        append(&mut path, &mut n, TMP.as_bytes()).map_err(|_| io::ErrorKind::InvalidData)?;
        append(&mut path, &mut n, b"/").map_err(|_| io::ErrorKind::InvalidData)?;
        append(&mut path, &mut n, name.as_bytes()).map_err(|_| io::ErrorKind::InvalidData)?;
        remove(root, std::str::from_utf8(&path[..n]).unwrap())?;
    }
    at(root, TMP, |p| fs::remove_dir(p))
}

/// Checkpoints are injectable in tests, including the synced candidate and both renames.
fn commit(root: &Path, mut checkpoint: impl FnMut(u8) -> io::Result<()>) -> io::Result<()> {
    checkpoint(0)?;
    remove(root, "games/index.rbg.old")?;
    checkpoint(1)?;
    if exists(root, "games/index.rbg")? {
        rename(root, "games/index.rbg", "games/index.rbg.old")?;
    }
    checkpoint(2)?;
    rename(root, "games/index.rbg.new", "games/index.rbg")?;
    checkpoint(3)?;
    remove(root, "games/index.rbg.old")?;
    checkpoint(4)
}

pub fn scan(root: &Path, cancel: &AtomicBool, progress: impl FnMut(Progress)) -> Result<Summary> {
    scan_with_free(root, cancel, progress, || usize::MAX)
}

/// The firmware supplies the free internal heap AFTER each candidate allocation.
pub fn scan_with_free(
    root: &Path,
    cancel: &AtomicBool,
    progress: impl FnMut(Progress),
    free: impl FnMut() -> usize,
) -> Result<Summary> {
    scan_memory(root, cancel, progress, usize::MAX, free)
}

fn scan_memory(
    root: &Path,
    cancel: &AtomicBool,
    progress: impl FnMut(Progress),
    budget: usize,
    mut free: impl FnMut() -> usize,
) -> Result<Summary> {
    // Allocate before recovery, cleanup or writes: memory refusal must leave the card untouched.
    // The sort block first: taken after the small one it could find the largest free block split.
    if budget < WORK {
        return Err(Error::Memory);
    }
    let mut entries = Vec::new();
    for size in SORT_SIZES {
        let count = size / std::mem::size_of::<Entry>();
        if WORK + size > budget || entries.try_reserve_exact(count).is_err() {
            continue;
        }
        if free() >= FREE_RESERVE + WORK {
            entries.resize_with(count, Entry::empty);
            break;
        }
        entries = Vec::new();
    }
    if entries.is_empty() {
        return Err(Error::Memory);
    }
    let mut work = Vec::new();
    work.try_reserve_exact(WORK).map_err(|_| Error::Memory)?;
    work.resize(WORK, 0u8);
    let mut status = Status {
        cancel,
        progress,
        value: Progress { folders: 0, games: 0, stage: Stage::Cores, made: 0, total: 0 },
        last: Instant::now(),
    };
    status.tick(Stage::Cores)?;
    recover(root)?;
    clean(root)?;
    mkdir(root, "games")?;
    mkdir(root, TMP)?;
    let mut result = build(root, &mut entries, &mut work, &mut status);
    if result.is_err() {
        recover(root)?;
    }
    // The new list is already in place: leftovers are removed by the next scan.
    let _ = clean(root);
    if let Ok(summary) = &mut result {
        // The sort block goes back first: the PNG decoder takes its two blocks from that room.
        drop(entries);
        art::run(root, &mut work, &mut status, summary);
    }
    match result {
        // With less than the largest block the limit was memory, not the card.
        Err(Error::Limit(limit)) if limit < LIMIT => Err(Error::Memory),
        result => result,
    }
}

fn lookup(table: &'static [(u32, &'static str)], c: char) -> Option<&'static str> {
    table.binary_search_by_key(&(c as u32), |v| v.0).ok().map(|i| table[i].1)
}

fn ccc(c: u32) -> u8 {
    unicode::CCC.binary_search_by_key(&c, |v| v.0).ok().map(|i| unicode::CCC[i].1).unwrap_or(0)
}

fn compose(a: u32, b: u32) -> Option<u32> {
    if (0x1100..0x1113).contains(&a) && (0x1161..0x1176).contains(&b) {
        return Some(0xac00 + (a - 0x1100) * 588 + (b - 0x1161) * 28);
    }
    if (0xac00..0xd7a4).contains(&a) && (a - 0xac00) % 28 == 0 && (0x11a8..0x11c3).contains(&b) {
        return Some(a + b - 0x11a7);
    }
    unicode::COMPOSE.binary_search_by_key(&(a, b), |v| (v.0, v.1)).ok()
        .map(|i| unicode::COMPOSE[i].2)
}

/// NFC through a byte arena of decomposed code points (no aligned or large stack variables).
fn nfc(input: &str, out: &mut [u8], arena: &mut [u8]) -> Result<usize> {
    let mut count = 0;
    for c in input.chars() {
        if (0xac00..0xd7a4).contains(&(c as u32)) {
            let s = c as u32 - 0xac00;
            add_point(arena, &mut count, 0x1100 + s / 588)?;
            add_point(arena, &mut count, 0x1161 + s % 588 / 28)?;
            if s % 28 != 0 {
                add_point(arena, &mut count, 0x11a7 + s % 28)?;
            }
        } else if let Some(decomposed) = lookup(unicode::NFD, c) {
            for d in decomposed.chars() {
                add_point(arena, &mut count, d as u32)?;
            }
        } else {
            add_point(arena, &mut count, c as u32)?;
        }
    }
    let mut starter = 0;
    let mut previous = 0;
    let mut used = 0;
    for i in 0..count {
        let point = get32(arena, i * 4);
        let class = ccc(point);
        let joined = if used > 0 && (previous < class || previous == 0) {
            compose(get32(arena, starter * 4), point)
        } else {
            None
        };
        if let Some(composed) = joined {
            put32(arena, starter * 4, composed);
        } else {
            if class == 0 {
                starter = used;
            }
            put32(arena, used * 4, point);
            used += 1;
            previous = class;
        }
    }
    let mut len = 0;
    for i in 0..used {
        let mut bytes = [0; 4];
        let s = char::from_u32(get32(arena, i * 4)).ok_or(Error::Invalid)?.encode_utf8(&mut bytes);
        append(out, &mut len, s.as_bytes())?;
    }
    Ok(len)
}

fn add_point(arena: &mut [u8], count: &mut usize, point: u32) -> Result<()> {
    if (*count + 1) * 4 > arena.len() {
        return Err(Error::Invalid);
    }
    let mut at = *count;
    let class = ccc(point);
    while class != 0 && at > 0 {
        let prior = get32(arena, (at - 1) * 4);
        if ccc(prior) <= class {
            break;
        }
        put32(arena, at * 4, prior);
        at -= 1;
    }
    put32(arena, at * 4, point);
    *count += 1;
    Ok(())
}

fn append(out: &mut [u8], len: &mut usize, bytes: &[u8]) -> Result<()> {
    if *len + bytes.len() > out.len() {
        return Err(Error::Invalid);
    }
    out[*len..*len + bytes.len()].copy_from_slice(bytes);
    *len += bytes.len();
    Ok(())
}

fn ascii(input: &str, out: &mut [u8]) -> Result<usize> {
    let mut len = 0;
    for c in input.chars() {
        if c.is_ascii() {
            append(out, &mut len, &[if (' '..='~').contains(&c) { c as u8 } else { b'?' }])?;
        } else if (0xac00..0xd7a4).contains(&(c as u32)) {
            let size = if (c as u32 - 0xac00) % 28 == 0 { 2 } else { 3 };
            append(out, &mut len, &b"???"[..size])?;
        } else {
            append(out, &mut len, lookup(unicode::ASCII, c).unwrap_or("?").as_bytes())?;
        }
    }
    Ok(len)
}

fn suffix(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => &name[i + 1..],
        _ => "",
    }
}

fn stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ext = suffix(name);
    if ext.is_empty() { name } else { &name[..name.len() - ext.len() - 1] }
}

/// Index of the end of the base, before the trailing release tags, in ASCII text.
fn base_end(s: &str) -> usize {
    let mut end = s.trim_end().len();
    loop {
        let close = s.as_bytes().get(end.wrapping_sub(1)).copied().unwrap_or(0);
        let open = match close {
            b')' => b'(',
            b']' => b'[',
            _ => break,
        };
        let mut found = None;
        for i in (0..end - 1).rev() {
            if s.as_bytes()[i] == close {
                break;
            }
            if s.as_bytes()[i] == open {
                found = Some(i);
                break;
            }
        }
        match found {
            Some(i) => end = s[..i].trim_end().len(),
            None => break,
        }
    }
    end
}

fn part(s: &str, wanted: usize) -> &str {
    let mut rest = &s[base_end(s)..];
    for i in 0..=wanted {
        rest = rest.trim_start();
        let close = match rest.as_bytes().first() {
            Some(b'(') => ')',
            Some(b'[') => ']',
            _ => return "",
        };
        let Some(end) = rest.find(close) else { return "" };
        if i == wanted {
            return &rest[..=end];
        }
        rest = &rest[end + 1..];
    }
    ""
}

const SERIES: &[&str] = &[
    "pokemon", "mario", "zelda", "sonic", "kirby", "metroid", "donkey kong", "final fantasy",
    "mega man", "castlevania", "street fighter", "tetris", "wario", "yoshi", "fire emblem",
    "dragon quest",
];

fn key(title: &str, out: &mut [u8; 84]) -> usize {
    out.fill(0);
    let mut lower = [0; 64];
    let n = title.len();
    for (a, b) in lower.iter_mut().zip(title.bytes()) {
        *a = b.to_ascii_lowercase();
    }
    let mut title = &lower[..n];
    if title.starts_with(b"the ") {
        title = &title[3..];
        while title.first() == Some(&b' ') {
            title = &title[1..];
        }
    }
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    for name in SERIES {
        for (i, chunk) in title.windows(name.len()).enumerate() {
            if chunk == name.as_bytes()
                && (i == 0 || !word(title[i - 1]))
                && (i + name.len() == title.len() || !word(title[i + name.len()]))
            {
                out[..name.len()].copy_from_slice(name.as_bytes());
                out[name.len()] = b' ';
                out[name.len() + 1..name.len() + 1 + title.len()].copy_from_slice(title);
                return name.len() + 1 + title.len();
            }
        }
    }
    out[..title.len()].copy_from_slice(title);
    title.len()
}

/// A streaming JSON lexer; strings are bounded by the card format, not by JSON file size.
struct Json<'a> {
    file: File,
    buffer: &'a mut [u8],
    pos: usize,
    len: usize,
    saved: Option<u8>,
    cancel: Option<&'a AtomicBool>,
    limit: u64,
}

struct Token {
    kind: u8,
    bytes: [u8; 256],
    len: usize,
}

impl Token {
    fn is(&self, value: &str) -> bool {
        self.len <= self.bytes.len() && &self.bytes[..self.len] == value.as_bytes()
    }

    fn string(&self) -> Result<&str> {
        if self.kind != b'"' || self.len > self.bytes.len() {
            return Err(Error::Invalid);
        }
        std::str::from_utf8(&self.bytes[..self.len]).map_err(|_| Error::Invalid)
    }

    fn push(&mut self, bytes: &[u8]) {
        // Unknown descriptions and other unused JSON strings can be arbitrarily long.
        // Only fields actually consumed by the scanner must fit in the bounded token.
        let kept = bytes.len().min(self.bytes.len().saturating_sub(self.len));
        if kept > 0 {
            self.bytes[self.len..self.len + kept].copy_from_slice(&bytes[..kept]);
        }
        self.len += bytes.len();
    }
}

impl<'a> Json<'a> {
    fn new(file: File, buffer: &'a mut [u8]) -> Self {
        Self { file, buffer, pos: 0, len: 0, saved: None, cancel: None, limit: u64::MAX }
    }

    fn cancellable(mut self, cancel: &'a AtomicBool) -> Self {
        self.cancel = Some(cancel);
        self
    }

    fn byte(&mut self) -> Result<Option<u8>> {
        if let Some(b) = self.saved.take() {
            return Ok(Some(b));
        }
        if self.pos == self.len {
            if self.cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
                return Err(Error::Cancelled);
            }
            let position = self.file.stream_position()?;
            let remaining = self.limit.saturating_sub(position).min(self.buffer.len() as u64) as usize;
            self.len = if remaining == 0 { 0 } else { self.file.read(&mut self.buffer[..remaining])? };
            self.pos = 0;
            if self.len == 0 {
                return Ok(None);
            }
        }
        let b = self.buffer[self.pos];
        self.pos += 1;
        Ok(Some(b))
    }

    fn required(&mut self) -> Result<u8> {
        self.byte()?.ok_or(Error::Invalid)
    }

    fn character(&mut self) -> Result<Option<char>> {
        let Some(first) = self.byte()? else { return Ok(None) };
        if first < 128 {
            return Ok(Some(first as char));
        }
        let (mut value, size) = match first {
            0xc2..=0xdf => ((first & 31) as u32, 2),
            0xe0..=0xef => ((first & 15) as u32, 3),
            0xf0..=0xf4 => ((first & 7) as u32, 4),
            _ => return Ok(Some('\u{fffd}')),
        };
        for i in 1..size {
            let Some(b) = self.byte()? else { return Ok(Some('\u{fffd}')) };
            let valid = b & 0xc0 == 0x80 && (i != 1 || match first {
                0xe0 => b >= 0xa0,
                0xed => b < 0xa0,
                0xf0 => b >= 0x90,
                0xf4 => b < 0x90,
                _ => true,
            });
            if !valid {
                self.saved = Some(b);
                return Ok(Some('\u{fffd}'));
            }
            value = value * 64 + (b & 63) as u32;
        }
        Ok(Some(char::from_u32(value).unwrap_or('\u{fffd}')))
    }

    fn position(&mut self) -> Result<u64> {
        Ok(self.file.stream_position()? - (self.len - self.pos) as u64 - u64::from(self.saved.is_some()))
    }

    fn rewind_to(&mut self, position: u64) -> Result<()> {
        self.file.seek(SeekFrom::Start(position))?;
        self.pos = 0;
        self.len = 0;
        self.saved = None;
        Ok(())
    }

    fn hex(&mut self) -> Result<u32> {
        let mut value = 0;
        for _ in 0..4 {
            let b = self.required()?;
            value = value * 16 + (b as char).to_digit(16).ok_or(Error::Invalid)?;
        }
        Ok(value)
    }

    #[inline(never)]
    fn next(&mut self) -> Result<Token> {
        let mut token = Token { kind: 0, bytes: [0; 256], len: 0 };
        let first = loop {
            match self.byte()? {
                Some(b) if b.is_ascii_whitespace() => {}
                Some(b) => break b,
                None => return Ok(token),
            }
        };
        token.kind = first;
        if b"{}[]:,".contains(&first) {
            return Ok(token);
        }
        if first == b'"' {
            loop {
                let b = self.required()?;
                match b {
                    b'"' => return Ok(token),
                    b'\\' => {
                        let escaped = self.required()?;
                        let b = match escaped {
                            b'"' | b'\\' | b'/' => escaped,
                            b'b' => 8,
                            b'f' => 12,
                            b'n' => 10,
                            b'r' => 13,
                            b't' => 9,
                            b'u' => {
                                let mut point = self.hex()?;
                                if (0xd800..0xdc00).contains(&point) {
                                    if self.required()? != b'\\' || self.required()? != b'u' {
                                        return Err(Error::Invalid);
                                    }
                                    let low = self.hex()?;
                                    if !(0xdc00..0xe000).contains(&low) {
                                        return Err(Error::Invalid);
                                    }
                                    point = 0x10000 + (point - 0xd800) * 1024 + low - 0xdc00;
                                }
                                let mut utf8 = [0; 4];
                                let s = char::from_u32(point).ok_or(Error::Invalid)?.encode_utf8(&mut utf8);
                                token.push(s.as_bytes());
                                continue;
                            }
                            _ => return Err(Error::Invalid),
                        };
                        token.push(&[b]);
                    }
                    0..=31 => return Err(Error::Invalid),
                    _ => token.push(&[b]),
                }
            }
        }
        token.push(&[first]);
        while let Some(b) = self.byte()? {
            if b.is_ascii_whitespace() || b"{}[]:,".contains(&b) {
                self.saved = Some(b);
                break;
            }
            token.push(&[b]);
        }
        Ok(token)
    }

    fn expect(&mut self, kind: u8) -> Result<()> {
        if self.next()?.kind != kind {
            return Err(Error::Invalid);
        }
        Ok(())
    }

    #[inline(never)]
    fn property(&mut self, first: &mut bool) -> Result<Option<Token>> {
        let mut token = self.next()?;
        if token.kind == b'}' {
            return Ok(None);
        }
        if !*first {
            if token.kind != b',' {
                return Err(Error::Invalid);
            }
            token = self.next()?;
        }
        if token.kind != b'"' {
            return Err(Error::Invalid);
        }
        self.expect(b':')?;
        *first = false;
        Ok(Some(token))
    }

    fn skip(&mut self, token: Token) -> Result<()> {
        let mut depth = usize::from(token.kind == b'{' || token.kind == b'[');
        while depth > 0 {
            match self.next()?.kind {
                b'{' | b'[' => depth += 1,
                b'}' | b']' => depth -= 1,
                0 => return Err(Error::Invalid),
                _ => {}
            }
        }
        Ok(())
    }
}

#[inline(never)]
fn core_metadata(json: &mut Json, core: &mut [u8]) -> Result<()> {
    json.expect(b'{')?;
    let mut first = true;
    let mut found = false;
    while let Some(property) = json.property(&mut first)? {
        let token = json.next()?;
        if property.is("metadata") && token.kind == b'{' {
            let mut first = true;
            while let Some(property) = json.property(&mut first)? {
                let token = json.next()?;
                if property.is("id") {
                    let id = token.string()?;
                    if id.is_empty() || id.len() > 31 || !id.is_ascii() || id.contains('\0') {
                        return Err(Error::Invalid);
                    }
                    core[..id.len()].copy_from_slice(id.as_bytes());
                    found = true;
                } else {
                    json.skip(token)?;
                }
            }
        } else {
            json.skip(token)?;
        }
    }
    if !found {
        return Err(Error::Invalid);
    }
    let id = text(&core[..32]);
    let tag = match id {
        "Game-Bub.GB" => "GB",
        "Game-Bub.GBA" => "GBA",
        "Retro-Bub.SMS" => "SMS",
        "Retro-Bub.GG" => "GG",
        "Retro-Bub.Lynx" => "LYNX",
        "Retro-Bub.MD" => "MD",
        "Retro-Bub.SNES" => "SNES",
        "Retro-Bub.NES" => "NES",
        "Retro-Bub.Saturn" => "SAT",
        "Retro-Bub.Jaguar" => "JAG",
        "Retro-Bub.Dreamcast" => "DC",
        _ => id.rsplit('.').next().unwrap_or(id),
    };
    let mut tag_bytes = [0; 8];
    for (out, c) in tag_bytes[..4].iter_mut().zip(tag.bytes()) {
        *out = c.to_ascii_uppercase();
    }
    core[32..40].copy_from_slice(&tag_bytes);
    Ok(())
}

#[inline(never)]
fn extension_write(file: &mut Extensions, core: u8, value: &str) -> Result<()> {
    let value = value.trim_start_matches('.');
    let mut bytes = [0; 256];
    let mut len = 0;
    for c in value.chars().flat_map(char::to_lowercase) {
        let mut utf8 = [0; 4];
        append(&mut bytes, &mut len, c.encode_utf8(&mut utf8).as_bytes())?;
    }
    file.push(&[core])?;
    file.push(&(len as u16).to_le_bytes())?;
    file.push(&bytes[..len])?;
    Ok(())
}

#[inline(never)]
fn core_files(json: &mut Json, extensions: &mut Extensions, core: u8) -> Result<()> {
    json.expect(b'{')?;
    let mut first = true;
    while let Some(property) = json.property(&mut first)? {
        let token = json.next()?;
        if !property.is("files") || token.kind != b'[' {
            json.skip(token)?;
            continue;
        }
        let mut token = json.next()?;
        while token.kind != b']' {
            if token.kind != b'{' {
                return Err(Error::Invalid);
            }
            core_file(json, extensions, core)?;
            token = json.next()?;
            if token.kind == b',' {
                token = json.next()?;
            } else if token.kind != b']' {
                return Err(Error::Invalid);
            }
        }
    }
    Ok(())
}

#[inline(never)]
fn core_file(json: &mut Json, extensions: &mut Extensions, core: u8) -> Result<()> {
    let start = extensions.len;
    let mut zero = false;
    let mut user = false;
    let mut first = true;
    while let Some(property) = json.property(&mut first)? {
        let token = json.next()?;
        if property.is("id") {
            zero = token.is("0");
        } else if property.is("user_selected") {
            user = token.is("true");
        } else if property.is("extensions") && token.kind == b'[' {
            extensions_array(json, extensions, core)?;
        } else {
            json.skip(token)?;
        }
    }
    if !zero || !user {
        extensions.len = start;
    }
    Ok(())
}

#[inline(never)]
fn extensions_array(json: &mut Json, extensions: &mut Extensions, core: u8) -> Result<()> {
    let mut token = json.next()?;
    while token.kind != b']' {
        extension_write(extensions, core, token.string()?)?;
        token = json.next()?;
        if token.kind == b',' {
            token = json.next()?;
        } else if token.kind != b']' {
            return Err(Error::Invalid);
        }
    }
    Ok(())
}

fn join(out: &mut [u8], a: &str, b: &str) -> Result<usize> {
    let mut len = 0;
    append(out, &mut len, a.as_bytes())?;
    if !a.is_empty() {
        append(out, &mut len, b"/")?;
    }
    append(out, &mut len, b.as_bytes())?;
    Ok(len)
}

fn is_link(root: &Path, path: &str) -> bool {
    // ESP-IDF mounts FAT: symlinks cannot exist there, and stat on known ROM names is avoided.
    // Host filesystems can have links; lstat is needed only for that host-only compatibility.
    #[cfg(target_os = "espidf")]
    {
        let _ = (root, path);
        false
    }
    #[cfg(not(target_os = "espidf"))]
    {
        {
            #[cfg(test)]
            io_counts::update(|c| c.host_link_checks += 1);
            at(root, path, |p| fs::symlink_metadata(p)).is_ok_and(|m| m.file_type().is_symlink())
        }
    }
}

#[inline(never)]
fn read_cores(
    root: &Path, cores: &mut [u8], extensions: &mut Extensions, buffer: &mut [u8],
    cancel: &AtomicBool,
) -> Result<usize> {
    cores.fill(0);
    cores[..11].copy_from_slice(b"Game-Bub.GB");
    cores[32..34].copy_from_slice(b"GB");
    cores[40..51].copy_from_slice(b"Game-Bub.GB");
    cores[72..75].copy_from_slice(b"GBC");
    cores[80..92].copy_from_slice(b"Game-Bub.GBA");
    cores[112..115].copy_from_slice(b"GBA");
    for (i, ext) in ["gb", "gbc", "gba"].iter().enumerate() {
        extension_write(extensions, i as u8, ext)?;
    }
    let mut count = 3;
    let mut previous = [0; 256];
    let mut next = [0; 256];
    loop {
        next.fill(0);
        let entries = match directory(root, "cores") {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            Err(e) => return Err(e.into()),
        };
        for entry in entries {
            let entry = entry?;
            let Some(name) = entry.name() else { continue };
            if !entry.dir || name.starts_with('.') || name <= text(&previous)
                || (!text(&next).is_empty() && name >= text(&next))
            {
                continue;
            }
            if name.len() > 255 {
                return Err(Error::Invalid);
            }
            next.fill(0);
            next[..name.len()].copy_from_slice(name.as_bytes());
        }
        if text(&next).is_empty() {
            break;
        }
        previous.copy_from_slice(&next);
        count = read_core_folder(root, text(&next), cores, count, buffer, extensions, cancel)?;
    }
    Ok(count)
}

#[inline(never)]
fn read_core_folder(
    root: &Path,
    folder: &str,
    cores: &mut [u8],
    count: usize,
    buffer: &mut [u8],
    extensions: &mut Extensions,
    cancel: &AtomicBool,
) -> Result<usize> {
    let mut name = [0; 512];
    let n = join(&mut name, "cores", folder)?;
    let folder_len = n;
    // Read into the next slot, or a stack-sized entry when checking a 65th core.
    let mut core = [0; 40];
    let n = append_name(&mut name, folder_len, "/core.json")?;
    {
        // A leftover folder without core.json is not a core.
        let file = match open(root, text(&name[..n])) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(count),
            Err(e) => return Err(e.into()),
        };
        let mut json = Json::new(file, buffer).cancellable(cancel);
        core_metadata(&mut json, &mut core)?;
    }
    if matches!(text(&core[..32]), "Game-Bub.GB" | "Game-Bub.GBA") {
        return Ok(count);
    }
    if count == 64 {
        return Err(Error::Invalid);
    }
    cores[count * 40..(count + 1) * 40].copy_from_slice(&core);
    let n = append_name(&mut name, folder_len, "/files.json")?;
    match open(root, text(&name[..n])) {
        Ok(file) => core_files(&mut Json::new(file, buffer).cancellable(cancel), extensions, count as u8)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    Ok(count + 1)
}

fn append_name(out: &mut [u8], mut len: usize, tail: &str) -> Result<usize> {
    append(out, &mut len, tail.as_bytes())?;
    Ok(len)
}

/// Whether a folder's name says its files belong to this core (a 40-byte core entry).
fn folder_core(core: &[u8], folder: &str) -> bool {
    is_core_folder(folder, text(&core[32..40]), text(&core[..32]))
}

/// Whether a folder with this name is the console's: "Mega Drive" is "megadrive".
pub(super) fn is_core_folder(name: &str, tag: &str, core_id: &str) -> bool {
    fn word(text: &str) -> impl Iterator<Item = u8> + '_ {
        text.bytes().filter(u8::is_ascii_alphanumeric).map(|b| b.to_ascii_lowercase())
    }
    if word(name).next().is_none() { return false; }
    let known = tag_folders(tag);
    if known.is_empty() {
        // A core without folder names of its own: the folder named as the last part of its id.
        return word(core_id.rsplit('.').next().unwrap_or("")).eq(word(name));
    }
    known.iter().any(|f| f.bytes().eq(word(name)))
}

/// The folders of a console, by its tag: letters and digits only.
fn tag_folders(tag: &str) -> &'static [&'static str] {
    match tag {
        "GB" => &["gb", "gameboy"],
        "GBC" => &["gbc", "gameboycolor"],
        "GBA" => &["gba", "gameboyadvance"],
        "SMS" => &["sms", "mastersystem"],
        "GG" => &["gg", "gamegear"],
        "MD" => &["md", "megadrive", "genesis"],
        "SAT" => &["saturn"],
        "JAG" => &["jaguar"],
        "SNES" => &["snes", "supernintendo", "superfamicom"],
        "NES" => &["nes", "famicom"],
        "LYNX" => &["lynx"],
        "PSX" => &["psx", "ps1", "playstation"],
        "DC" => &["dreamcast", "dc"],
        "MEGA" => &["megadrive", "md", "genesis"],
        "N64" => &["n64", "nintendo64"],
        "2600" => &["2600", "atari2600", "a2600", "vcs"],
        "3DO" => &["3do"],
        "COLE" => &["colecovision", "coleco"],
        "WOND" => &["wonderswan", "wonderswancolor", "ws", "wsc"],
        "NGPC" => &["ngpc", "ngp", "neogeopocket", "neogeopocketcolor"],
        "PCEN" => &["pcengine", "pcenginecd", "pce", "pcecd", "turbografx", "turbografx16", "tg16", "turbografxcd"],
        "NEOG" => &["neogeo", "neogeoaes", "neogeomvs"],
        "CPS1" => &["cps1", "cps15"],
        "CPS2" => &["cps2"],
        "MINI" => &["minimig", "minimig040", "amiga"],
        "APPL" => &["appleiigs", "apple2gs"],
        "MACL" => &["maclc", "mac", "macintosh"],
        "SEGA" => &["segasys1", "segasystem1"],
        "TAIT" => &["taitoasuka", "taito"],
        "PICO" => &["pico8"],
        "SG10" => &["sg1000"],
        _ => &[],
    }
}

fn choose(extensions: &Extensions, ext: &str, folder: &str, cores: &[u8]) -> Result<(bool, Option<u8>)> {
    if ["sav", "srm", "cht", "bak", "json", "txt"].iter().any(|s| s.eq_ignore_ascii_case(ext)) {
        return Ok((false, None));
    }
    let mut choices = 0u64;
    let mut position = 0;
    while position < extensions.len {
        let header = &extensions.bytes[position..position + 3];
        let len = u16::from_le_bytes([header[1], header[2]]) as usize;
        let candidate = std::str::from_utf8(&extensions.bytes[position + 3..position + 3 + len])
            .map_err(|_| Error::Invalid)?;
        if ext.chars().flat_map(char::to_lowercase).eq(candidate.chars()) {
            choices |= 1u64 << header[0];
        }
        position += 3 + len;
    }
    let known = choices != 0;
    if choices.count_ones() > 1 {
        for parent in folder.rsplit('/') {
            let mut matched = 0;
            for i in 0..cores.len() / 40 {
                if choices & (1u64 << i) != 0 && folder_core(&cores[i * 40..i * 40 + 40], parent) {
                    matched |= 1u64 << i;
                }
            }
            if matched != 0 {
                choices = matched;
                break;
            }
        }
    }
    Ok((known, (choices.count_ones() == 1).then(|| choices.trailing_zeros() as u8)))
}

fn skipped_dir(name: &str) -> bool {
    name.starts_with('.')
        || ["cores", "games", "settings", "cheats"].iter().any(|s| name.eq_ignore_ascii_case(s))
        || name.get(..6).is_some_and(|s| s.eq_ignore_ascii_case("system"))
}

fn folded(c: char) -> std::str::Chars<'static> {
    lookup(unicode::FOLD, c).unwrap_or("").chars()
}

fn fold_eq(a: &str, b: &str) -> bool {
    // The small iterator retains each unchanged character without making a String.
    fn iter(s: &str) -> impl Iterator<Item = char> + '_ {
        s.chars().flat_map(|c| {
        let changed = lookup(unicode::FOLD, c);
        let single = if changed.is_none() { Some(c.to_ascii_lowercase()) } else { None };
        single.into_iter().chain(folded(c))
        })
    }
    iter(a).eq(iter(b))
}

#[inline(never)]
#[cfg(test)]
fn cue_names(reader: &mut Json, wanted: &str, arena: &mut [u8]) -> Result<(bool, bool)> {
    let mut matched = false;
    let any = cue_visit(reader, arena, |name| {
        matched |= fold_eq(name, wanted);
        Ok(())
    })?;
    Ok((any, matched))
}

fn cue_visit(
    reader: &mut Json, arena: &mut [u8], mut visit: impl FnMut(&str) -> Result<()>,
) -> Result<bool> {
    let mut any = false;
    let mut start = true;
    while let Some(mut c) = reader.character()? {
        if !start {
            start = c == '\n';
            continue;
        }
        if cue_space(c) {
            continue;
        }
        start = false;
        if !c.eq_ignore_ascii_case(&'F') {
            continue;
        }
        let mut valid = true;
        for expected in ['I', 'L', 'E'] {
            c = match reader.character()? {
                Some(c) => c,
                None => return Ok(any),
            };
            if !c.eq_ignore_ascii_case(&expected) {
                valid = false;
                break;
            }
        }
        if !valid {
            start = c == '\n';
            continue;
        }
        c = match reader.character()? {
            Some(c) => c,
            None => return Ok(any),
        };
        if !cue_space(c) {
            start = c == '\n';
            continue;
        }
        while cue_space(c) {
            c = match reader.character()? {
                Some(c) => c,
                None => return Ok(any),
            };
        }
        let quoted = c == '"';
        let mark = if quoted { reader.position()? - 1 } else { 0 };
        let mut name = [0; 256];
        let (mut len, complete, nonempty, mut over, mut newline) = cue_name(reader, c, quoted, &mut name)?;
        // The script's quoted alternative needs at least one character and a closing quote.
        // Otherwise its bare-name alternative includes the opening quote. Rewind for that case.
        if quoted && (!complete || !nonempty) {
            reader.rewind_to(mark)?;
            c = reader.character()?.ok_or(Error::Invalid)?;
            let result = cue_name(reader, c, false, &mut name)?;
            len = result.0;
            over = result.3;
            newline = result.4;
        }
        any = true;
        if !over && len > 0 {
            let mut normalized = [0; 256];
            let name = std::str::from_utf8(&name[..len]).map_err(|_| Error::Invalid)?;
            if let Ok(n) = nfc(name, &mut normalized, arena) {
                visit(std::str::from_utf8(&normalized[..n]).unwrap())?;
            }
        }
        start = newline;
    }
    Ok(any)
}

#[inline(never)]
fn cue_name(
    reader: &mut Json, mut c: char, quoted: bool, out: &mut [u8],
) -> Result<(usize, bool, bool, bool, bool)> {
    let mut len = 0;
    let mut nonempty = false;
    let mut over = false;
    if quoted {
        c = match reader.character()? {
            Some(c) => c,
            None => return Ok((0, false, false, false, false)),
        };
    }
    loop {
        if (quoted && c == '"') || (!quoted && cue_space(c)) {
            return Ok((len, true, nonempty, over, c == '\n'));
        }
        nonempty = true;
        if c == '/' || c == '\\' {
            len = 0;
            over = false;
        } else {
            let mut bytes = [0; 4];
            let bytes = c.encode_utf8(&mut bytes).as_bytes();
            if len + bytes.len() <= out.len() {
                out[len..len + bytes.len()].copy_from_slice(bytes);
                len += bytes.len();
            } else {
                over = true;
            }
        }
        c = match reader.character()? {
            Some(c) => c,
            None => return Ok((len, !quoted, nonempty, over, false)),
        };
    }
}

fn cue_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

fn letters_update(letters: &mut [u8], position: u32, first: u8) {
    for i in 0..26 {
        if get32(letters, i * 4) == NONE && (b'a' + i as u8..=b'z').contains(&first) {
            put32(letters, i * 4, position);
        }
    }
}

fn letters_finish(letters: &mut [u8], count: u32) {
    for i in 0..26 {
        if get32(letters, i * 4) == NONE {
            put32(letters, i * 4, count);
        }
    }
}

#[cfg(test)]
#[path = "games_scan_tests.rs"]
mod tests;

/// Count actual module file operations, below buffering; directory iteration is std-owned.
struct File(StdFile);

impl Read for File {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let result = self.0.read(out);
        #[cfg(test)]
        io_counts::update(|c| {
            c.reads += 1;
            c.read_bytes += result.as_ref().copied().unwrap_or(0) as u64;
        });
        result
    }
}

impl Write for File {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let result = self.0.write(bytes);
        #[cfg(test)]
        io_counts::update(|c| {
            c.writes += 1;
            c.write_bytes += result.as_ref().copied().unwrap_or(0) as u64;
        });
        result
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Seek for File {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.0.seek(position)
    }
}

impl File {
    fn sync_all(&self) -> io::Result<()> {
        self.0.sync_all()
    }

    fn metadata(&self) -> io::Result<fs::Metadata> {
        #[cfg(test)]
        io_counts::update(|c| c.stats += 1);
        self.0.metadata()
    }
}

#[cfg(test)]
mod io_counts {
    use std::cell::Cell;

    #[derive(Clone, Copy, Default, Debug)]
    pub struct Counts {
        pub read_bytes: u64,
        pub write_bytes: u64,
        pub reads: u32,
        pub writes: u32,
        pub opens: u32,
        pub stats: u32,
        pub deletes: u32,
        pub host_link_checks: u32,
    }

    thread_local! {
        static COUNTS: Cell<Counts> = Cell::new(Counts::default());
    }

    pub fn update(f: impl FnOnce(&mut Counts)) {
        COUNTS.with(|cell| {
            let mut value = cell.get();
            f(&mut value);
            cell.set(value);
        });
    }

    pub fn reset() {
        COUNTS.with(|cell| cell.set(Counts::default()));
    }

    pub fn get() -> Counts {
        COUNTS.with(Cell::get)
    }
}

struct Extensions<'a> {
    bytes: &'a mut [u8],
    len: usize,
}

impl Extensions<'_> {
    fn push(&mut self, bytes: &[u8]) -> Result<()> {
        append(self.bytes, &mut self.len, bytes)
    }
}

/// Borrowed 4 KiB output buffer: no BufWriter allocation, no per-record VFS writes.
struct Buffered<'a> {
    file: File,
    buffer: &'a mut [u8],
    used: usize,
    position: u32,
    moved: bool,
}

impl<'a> Buffered<'a> {
    fn new(file: File, buffer: &'a mut [u8]) -> Self {
        Self { file, buffer, used: 0, position: 0, moved: false }
    }

    fn push(&mut self, mut bytes: &[u8]) -> Result<()> {
        self.position = self.position.checked_add(bytes.len() as u32).ok_or(Error::Invalid)?;
        while !bytes.is_empty() {
            let count = bytes.len().min(self.buffer.len() - self.used);
            self.buffer[self.used..self.used + count].copy_from_slice(&bytes[..count]);
            self.used += count;
            bytes = &bytes[count..];
            if self.used == self.buffer.len() {
                self.flush()?;
            }
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        if self.moved {
            self.file.seek(SeekFrom::Start(self.position as u64 - self.used as u64))?;
            self.moved = false;
        }
        self.file.write_all(&self.buffer[..self.used])?;
        self.used = 0;
        Ok(())
    }

    /// Read back what was pushed, through the same handle: on FAT a second handle opened while
    /// this one writes sees the size the file had when it was opened.
    fn read_at(&mut self, at: u64, out: &mut [u8]) -> Result<()> {
        if at + out.len() as u64 > self.position as u64 {
            return Err(Error::Invalid);
        }
        if at + out.len() as u64 > self.position as u64 - self.used as u64 {
            self.flush()?;
        }
        self.file.seek(SeekFrom::Start(at))?;
        self.file.read_exact(out)?;
        self.moved = true;
        Ok(())
    }
}

/// Four recent 1 KiB sectors in a borrowed 4 KiB buffer. Prefix ties usually reuse these sectors.
struct Cached<'a> {
    file: &'a mut File,
    buffer: &'a mut [u8],
    starts: [u64; 4],
    lengths: [usize; 4],
    ages: [u64; 4],
    clock: u64,
}

impl<'a> Cached<'a> {
    fn new(file: &'a mut File, buffer: &'a mut [u8]) -> Self {
        Self { file, buffer, starts: [u64::MAX; 4], lengths: [0; 4], ages: [0; 4], clock: 0 }
    }

    fn read(&mut self, mut position: u64, mut out: &mut [u8]) -> Result<()> {
        let sector = self.buffer.len() / 4;
        while !out.is_empty() {
            let start = position / sector as u64 * sector as u64;
            let slot = if let Some(slot) = self.starts.iter().position(|&s| s == start) {
                slot
            } else {
                let slot = (0..4).min_by_key(|&i| self.ages[i]).unwrap();
                self.file.seek(SeekFrom::Start(start))?;
                let buffer = &mut self.buffer[slot * sector..(slot + 1) * sector];
                let mut len = 0;
                while len < buffer.len() {
                    let n = self.file.read(&mut buffer[len..])?;
                    if n == 0 {
                        break;
                    }
                    len += n;
                }
                self.starts[slot] = start;
                self.lengths[slot] = len;
                slot
            };
            self.clock += 1;
            self.ages[slot] = self.clock;
            let offset = (position - start) as usize;
            let count = out.len().min(self.lengths[slot].saturating_sub(offset));
            if count == 0 {
                return Err(Error::Invalid);
            }
            out[..count].copy_from_slice(&self.buffer[slot * sector + offset..slot * sector + offset + count]);
            position += count as u64;
            out = &mut out[count..];
        }
        Ok(())
    }

    /// Change bytes of the file and of every block of it held here.
    fn write(&mut self, position: u64, bytes: &[u8]) -> Result<()> {
        self.file.seek(SeekFrom::Start(position))?;
        self.file.write_all(bytes)?;
        let sector = self.buffer.len() / 4;
        for slot in 0..4 {
            let start = self.starts[slot];
            if start == u64::MAX {
                continue;
            }
            for (i, &byte) in bytes.iter().enumerate() {
                let at = position + i as u64;
                if at >= start && at < start + self.lengths[slot] as u64 {
                    self.buffer[slot * sector + (at - start) as usize] = byte;
                }
            }
        }
        Ok(())
    }

    fn genre_at(&mut self, entry: &Entry) -> Result<u64> {
        let mut sizes = [0; 4];
        self.read(entry.offset as u64, &mut sizes)?;
        Ok(entry.offset as u64 + 8 + u16::from_le_bytes([sizes[0], sizes[1]]) as u64
            + u16::from_le_bytes([sizes[2], sizes[3]]) as u64)
    }

    fn path(&mut self, entry: &Entry, raw: bool, out: &mut [u8]) -> Result<usize> {
        let mut header = [0; 8];
        self.read(entry.offset as u64, &mut header)?;
        let raw_len = u16::from_le_bytes([header[0], header[1]]) as usize;
        let path_len = u16::from_le_bytes([header[2], header[3]]) as usize;
        let len = if raw { raw_len } else { path_len };
        if len >= out.len() {
            return Err(Error::Invalid);
        }
        out.fill(0);
        self.read(entry.offset as u64 + 8 + if raw { 0 } else { raw_len as u64 }, &mut out[..len])?;
        Ok(len)
    }
}

fn metadata(root: &Path, path: &str) -> io::Result<fs::Metadata> {
    #[cfg(test)]
    io_counts::update(|c| c.stats += 1);
    #[cfg(target_os = "espidf")]
    return at(root, path, |p| fs::metadata(p));
    #[cfg(not(target_os = "espidf"))]
    at(root, path, |p| fs::symlink_metadata(p))
}

fn hidden_disc(
    pool: &mut Buffered, chunk: &mut [u8], start: u32, end: u32, name: &str, arena: &mut [u8],
) -> Result<bool> {
    if start == end {
        return Ok(false);
    }
    let mut normalized = [0; 256];
    let n = nfc(name, &mut normalized, arena)?;
    let wanted = std::str::from_utf8(&normalized[..n]).unwrap();
    // The references of a folder are few: they are read back in pieces of the chunk.
    let (mut base, mut have) = (0u64, 0usize);
    let mut read = |pool: &mut Buffered, at: u64, out: &mut [u8]| -> Result<()> {
        for (i, byte) in out.iter_mut().enumerate() {
            let p = at + i as u64;
            if p >= end as u64 {
                return Err(Error::Invalid);
            }
            if have == 0 || p < base || p >= base + have as u64 {
                let count = ((end as u64 - p) as usize).min(chunk.len());
                pool.read_at(p, &mut chunk[..count])?;
                base = p;
                have = count;
            }
            *byte = chunk[(p - base) as usize];
        }
        Ok(())
    };
    let mut cursor = start;
    while cursor < end {
        let mut length = [0; 2];
        read(pool, cursor as u64, &mut length)?;
        let len = u16::from_le_bytes(length) as usize;
        if len == 0 {
            return Ok(true);
        }
        if len > 256 || cursor + 2 + len as u32 > end {
            return Err(Error::Invalid);
        }
        let mut reference = [0; 256];
        read(pool, cursor as u64 + 2, &mut reference[..len])?;
        if fold_eq(std::str::from_utf8(&reference[..len]).map_err(|_| Error::Invalid)?, wanted) {
            return Ok(true);
        }
        cursor += 2 + len as u32;
    }
    Ok(false)
}

/// The user's own genres. The file is closed again before the walk opens any.
#[inline(never)]
fn own_genres(root: &Path) -> Result<super::games_genres::Own> {
    let mut own = super::games_genres::Own::default();
    if exists(root, "games/genres.txt")? {
        let mut lines = super::games_lists::Lines::new(open(root, "games/genres.txt")?);
        let mut count = 0;
        while let Some(line) = lines.next()? {
            if let Some(text) = line.text() { own.line(&mut count, text); }
        }
    }
    Ok(own)
}

/// DFS stores only each parent's ordinal and cue range. Reopen parents on ascent, never recurse.
#[inline(never)]
fn walk<F: FnMut(Progress)>(
    root: &Path, entries: &mut [Entry], cores: &[u8], extensions: &Extensions,
    io: &mut [u8], scratch: &mut [u8], status: &mut Status<F>,
) -> Result<()> {
    let own = own_genres(root)?;
    let mut pool = Buffered::new(create(root, "games/scan.tmp/pool")?, io);
    let (path, rest) = scratch.split_at_mut(1024);
    let (stack, rest) = rest.split_at_mut(64 * 12);
    let (arena, rest) = rest.split_at_mut(2048);
    let (normalized, buffer) = rest.split_at_mut(256);
    let mut depth = 0;
    let mut path_len = 0;
    let mut entered = false;
    let mut directory_cursor = None;
    loop {
        status.tick(Stage::Scanning)?;
        if !entered {
            // Cue parsing can reuse normalization and the path tail, but not the current path.
            let folder = std::str::from_utf8(&path[..path_len]).unwrap();
            let (start, end) = folder_cues_small(root, folder, &mut pool, arena, buffer,
                status.cancel)?;
            put32(stack, depth * 12, 0);
            put32(stack, depth * 12 + 4, start);
            put32(stack, depth * 12 + 8, end);
            status.value.folders += 1;
            directory_cursor = Some(directory(root, folder)?);
            entered = true;
        }
        if directory_cursor.is_none() {
            let mut reopened = directory(root, std::str::from_utf8(&path[..path_len]).unwrap())?;
            for _ in 0..get32(stack, depth * 12) {
                reopened.next().ok_or(Error::Invalid)??;
            }
            directory_cursor = Some(reopened);
        }
        let next = directory_cursor.as_mut().unwrap().next();
        let Some(entry) = next else {
            directory_cursor = None;
            if depth == 0 {
                break;
            }
            path_len = std::str::from_utf8(&path[..path_len]).unwrap().rfind('/').unwrap_or(0);
            depth -= 1;
            continue;
        };
        let entry = entry?;
        let ordinal = get32(stack, depth * 12) + 1;
        put32(stack, depth * 12, ordinal);
        let Some(name) = entry.name() else { continue };
        if name.starts_with('.') {
            continue;
        }
        let mut len = path_len;
        if len != 0 {
            append(path, &mut len, b"/")?;
        }
        append(path, &mut len, name.as_bytes())?;
        let full = std::str::from_utf8(&path[..len]).unwrap();
        let folder = std::str::from_utf8(&path[..path_len]).unwrap();
        if entry.dir {
            if skipped_dir(name) || is_link(root, full) {
                continue;
            }
            if depth + 1 == 64 {
                return Err(Error::Invalid);
            }
            directory_cursor = None;
            path_len = len;
            depth += 1;
            entered = false;
            continue;
        }
        let (_, core) = choose(extensions, suffix(name), folder, cores)?;
        if let Some(core) = core {
            if is_link(root, full) {
                continue;
            }
            if (suffix(name).eq_ignore_ascii_case("bin") || suffix(name).eq_ignore_ascii_case("iso"))
                && hidden_disc(&mut pool, buffer, get32(stack, depth * 12 + 4),
                    get32(stack, depth * 12 + 8), name, arena)?
            {
                continue;
            }
            let n = match nfc(full, normalized, arena) {
                Ok(n) => n,
                Err(Error::Invalid) => continue, // NFC paths over the format's 255-byte limit.
                Err(error) => return Err(error),
            };
            if n > 255 {
                continue;
            }
            let index = status.value.games as usize;
            if index == entries.len() {
                return Err(Error::Limit(entries.len() as u32));
            }
            let item = &mut entries[index];
            item.offset = pool.position;
            item.core = core;
            item.reserved = n as u8;
            pool.push(&(len as u16).to_le_bytes())?;
            pool.push(&(n as u16).to_le_bytes())?;
            pool.push(&NONE.to_le_bytes())?;
            pool.push(full.as_bytes())?;
            pool.push(&normalized[..n])?;
            let info = &cores[core as usize * 40..core as usize * 40 + 40];
            pool.push(&super::games_genres::genres_of(full, text(&info[32..36]), text(&info[..32]), &own))?;
            status.value.games += 1;
        }
    }
    pool.flush()
}

/// The walk owns a separate current path. A cue path fits on a bounded stack frame.
#[inline(never)]
fn folder_cues_small(
    root: &Path, folder: &str, pool: &mut Buffered, arena: &mut [u8],
    buffer: &mut [u8], cancel: &AtomicBool,
) -> Result<(u32, u32)> {
    let start = pool.position;
    for entry in directory(root, folder)? {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        let entry = entry?;
        let Some(name) = entry.name() else { continue };
        if entry.dir || name.starts_with('.') || !suffix(name).eq_ignore_ascii_case("cue") {
            continue;
        }
        let mut path = [0; 1024];
        let n = join(&mut path, folder, name)?;
        let any = match open(root, std::str::from_utf8(&path[..n]).unwrap()) {
            Ok(file) => {
                let mut reader = Json::new(file, buffer).cancellable(cancel);
                reader.limit = 65_536;
                match cue_visit(&mut reader, arena, |name| {
                    pool.push(&(name.len() as u16).to_le_bytes())?;
                    pool.push(name.as_bytes())
                }) {
                    Ok(any) => any,
                    Err(Error::Io) => false,
                    Err(error) => return Err(error),
                }
            }
            Err(_) => false,
        };
        if !any {
            pool.push(&0u16.to_le_bytes())?;
        }
    }
    pool.flush()?;
    Ok((start, pool.position))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortMode {
    Groups,
    Final,
    Path,
}

/// Returns the ASCII stem in the second part of a 2304-byte comparison slot.
fn entry_stem<'a>(cache: &mut Cached, entry: &Entry, scratch: &'a mut [u8]) -> Result<&'a str> {
    let (path, ascii_buffer) = scratch.split_at_mut(256);
    cache.path(entry, false, path)?;
    let n = ascii(stem(text(path)), ascii_buffer)?;
    std::str::from_utf8(&ascii_buffer[..n]).map_err(|_| Error::Invalid)
}

fn title(stem: &str, differing: u8, out: &mut [u8; 64]) {
    out.fill(0);
    let base = stem[..base_end(stem)].trim();
    let suffix = if differing == 255 { "" } else { part(stem, differing as usize) };
    let suffix_len = if suffix.is_empty() { 0 } else { 1 + suffix.len() };
    let base_len = base.len().min(63usize.saturating_sub(suffix_len));
    out[..base_len].copy_from_slice(&base.as_bytes()[..base_len]);
    if suffix_len != 0 {
        out[base_len] = b' ';
        let count = suffix.len().min(62 - base_len);
        out[base_len + 1..base_len + 1 + count].copy_from_slice(&suffix.as_bytes()[..count]);
    }
}

fn entry_key(
    cache: &mut Cached, entry: &Entry, scratch: &mut [u8], mode: SortMode, out: &mut [u8; 84],
) -> Result<()> {
    out.fill(0);
    if mode == SortMode::Path {
        cache.path(entry, false, scratch)?;
        let count = text(scratch).len().min(out.len());
        out[..count].copy_from_slice(&scratch[..count]);
    } else {
        let stem = entry_stem(cache, entry, scratch)?;
        let mut bytes = [0; 64];
        title(stem, if mode == SortMode::Groups { 255 } else { entry.differing }, &mut bytes);
        if mode == SortMode::Groups {
            for (to, from) in out.iter_mut().zip(bytes) {
                *to = from.to_ascii_lowercase();
            }
        } else {
            key(text(&bytes), out);
        }
    }
    Ok(())
}

fn prefixes<F: FnMut(Progress)>(
    entries: &mut [Entry], cache: &mut Cached, scratch: &mut [u8], mode: SortMode,
    status: &mut Status<F>,
) -> Result<()> {
    for entry in entries {
        status.tick(Stage::Sorting)?;
        let mut bytes = [0; 84];
        entry_key(cache, entry, scratch, mode, &mut bytes)?;
        entry.prefix.copy_from_slice(&bytes[..12]);
        entry.first = bytes[0];
    }
    Ok(())
}

#[inline(never)]
fn compare(
    a: &Entry, b: &Entry, cores: &[u8], mode: SortMode, cache: &mut Cached, scratch: &mut [u8],
) -> Result<Cmp> {
    let ca = &cores[a.core as usize * 40..a.core as usize * 40 + 40];
    let cb = &cores[b.core as usize * 40..b.core as usize * 40 + 40];
    let first = match mode {
        SortMode::Groups => ca[32..].cmp(&cb[32..]),
        SortMode::Final => a.first.is_ascii_lowercase().cmp(&b.first.is_ascii_lowercase()),
        SortMode::Path => Cmp::Equal,
    }.then_with(|| a.prefix.cmp(&b.prefix));
    if first != Cmp::Equal {
        return Ok(first);
    }
    let (left, right) = scratch.split_at_mut(scratch.len() / 2);
    if mode == SortMode::Path {
        cache.path(a, false, left)?;
        cache.path(b, false, right)?;
        return Ok(text(left).cmp(text(right)));
    }
    let mut ka = [0; 84];
    let mut kb = [0; 84];
    entry_key(cache, a, left, mode, &mut ka)?;
    entry_key(cache, b, right, mode, &mut kb)?;
    let order = ka.cmp(&kb);
    if order != Cmp::Equal || mode == SortMode::Groups {
        return Ok(order);
    }
    let order = ca[..32].cmp(&cb[..32]).then_with(|| ca[32..].cmp(&cb[32..]));
    if order != Cmp::Equal {
        return Ok(order);
    }
    cache.path(a, true, left)?;
    cache.path(b, true, right)?;
    Ok(text(left).cmp(text(right)))
}

fn sift(
    entries: &mut [Entry], mut root: usize, end: usize, cores: &[u8], mode: SortMode,
    cache: &mut Cached, scratch: &mut [u8],
) -> Result<()> {
    loop {
        let mut child = root * 2 + 1;
        if child >= end {
            return Ok(());
        }
        if child + 1 < end
            && compare(&entries[child], &entries[child + 1], cores, mode, cache, scratch)? == Cmp::Less
        {
            child += 1;
        }
        if compare(&entries[root], &entries[child], cores, mode, cache, scratch)? != Cmp::Less {
            return Ok(());
        }
        entries.swap(root, child);
        root = child;
    }
}

fn sort<F: FnMut(Progress)>(
    entries: &mut [Entry], cores: &[u8], mode: SortMode, cache: &mut Cached,
    scratch: &mut [u8], status: &mut Status<F>,
) -> Result<()> {
    prefixes(entries, cache, scratch, mode, status)?;
    for root in (0..entries.len() / 2).rev() {
        status.tick(Stage::Sorting)?;
        sift(entries, root, entries.len(), cores, mode, cache, scratch)?;
    }
    for end in (1..entries.len()).rev() {
        status.tick(Stage::Sorting)?;
        entries.swap(0, end);
        sift(entries, 0, end, cores, mode, cache, scratch)?;
    }
    Ok(())
}

fn titles<F: FnMut(Progress)>(
    entries: &mut [Entry], cores: &[u8], cache: &mut Cached, scratch: &mut [u8],
    status: &mut Status<F>,
) -> Result<()> {
    let mut start = 0;
    while start < entries.len() {
        status.tick(Stage::Titles)?;
        let mut end = start + 1;
        let mut differing = 255usize;
        while end < entries.len()
            && compare(&entries[start], &entries[end], cores, SortMode::Groups, cache, scratch)? == Cmp::Equal
        {
            status.tick(Stage::Titles)?;
            let (left, right) = scratch.split_at_mut(scratch.len() / 2);
            let initial = entry_stem(cache, &entries[start], left)?;
            let current = entry_stem(cache, &entries[end], right)?;
            for i in 0..differing {
                let a = part(initial, i);
                let b = part(current, i);
                if a != b {
                    differing = i;
                    break;
                }
                if a.is_empty() && b.is_empty() {
                    break;
                }
            }
            end += 1;
        }
        for entry in &mut entries[start..end] {
            entry.differing = differing as u8;
        }
        start = end;
    }
    Ok(())
}

/// Stream old records once; binary-search the new path-sorted entries. Both pools are cached.
/// Covers of the games that keep their path. A damaged old list or covers file is no reason to
/// refuse the scan: then no cover is kept.
fn preserve_covers<F: FnMut(Progress)>(
    root: &Path, entries: &mut [Entry], cores: &[u8], work: &mut [u8], status: &mut Status<F>,
) -> Result<()> {
    match preserve_covers_strict(root, entries, cores, work, status) {
        Err(Error::Invalid) => Ok(()),
        result => result,
    }
}

fn preserve_covers_strict<F: FnMut(Progress)>(
    root: &Path, entries: &mut [Entry], cores: &[u8], work: &mut [u8], status: &mut Status<F>,
) -> Result<()> {
    if !exists(root, "games/index.rbg")? {
        return Ok(());
    }
    let mut pool_file = open_update(root, "games/scan.tmp/pool")?;
    let (buffer, scratch) = work.split_at_mut(4096);
    let mut pool = Cached::new(&mut pool_file, buffer);
    sort(entries, cores, SortMode::Path, &mut pool, scratch, status)?;
    let pictures = if exists(root, "games/thumbs.rbt")? {
        let mut thumbs = open(root, "games/thumbs.rbt")?;
        let mut header = [0; 12];
        if thumbs.metadata()?.len() >= 16 {
            thumbs.read_exact(&mut header)?;
            if &header[..4] == b"RBT1" { get32(&header, 8) } else { 0 }
        } else { 0 }
    } else { 0 };
    let mut old = open(root, "games/index.rbg")?;
    if old.metadata()?.len() < 24 {
        return Err(Error::Invalid);
    }
    let mut header = [0; 24];
    old.read_exact(&mut header)?;
    let h = u16::from_le_bytes([header[4], header[5]]) as u64;
    let c = u16::from_le_bytes([header[6], header[7]]) as u64;
    let r = u16::from_le_bytes([header[8], header[9]]) as u64;
    let nc = u16::from_le_bytes([header[10], header[11]]) as u64;
    let count = get32(&header, 12);
    let path_pool = get32(&header, 16) as u64;
    let pool_len = get32(&header, 20) as u64;
    if &header[..4] != b"RBG1" || !(128..=4096).contains(&h) || !(40..=256).contains(&c)
        || !(80..=256).contains(&r) || nc > 64 || count > 100_000
        || h + nc * c + count as u64 * r > path_pool || path_pool + pool_len > old.metadata()?.len()
    {
        return Err(Error::Invalid);
    }
    let mut paths_file = open(root, "games/index.rbg")?;
    let (buffer, scratch) = scratch.split_at_mut(4096);
    let mut paths = Cached::new(&mut paths_file, buffer);
    for i in 0..count {
        status.tick(Stage::Sorting)?;
        let mut record = [0; 16];
        old.seek(SeekFrom::Start(h + nc * c + i as u64 * r + 64))?;
        old.read_exact(&mut record)?;
        let offset = get32(&record, 0) as u64;
        let len = u16::from_le_bytes([record[4], record[5]]) as usize;
        if len > 255 || offset + len as u64 > pool_len {
            return Err(Error::Invalid);
        }
        if get32(&record, 8) >= pictures {
            continue;
        }
        let (wanted, current) = scratch.split_at_mut(256);
        wanted.fill(0);
        paths.read(path_pool + offset, &mut wanted[..len])?;
        std::str::from_utf8(&wanted[..len]).map_err(|_| Error::Invalid)?;
        let mut low = 0;
        let mut high = entries.len();
        while low < high {
            let middle = (low + high) / 2;
            pool.path(&entries[middle], false, current)?;
            match text(current).cmp(text(wanted)) {
                Cmp::Less => low = middle + 1,
                Cmp::Greater => high = middle,
                Cmp::Equal => {
                    pool.write(entries[middle].offset as u64 + 4, &record[8..12])?;
                    break;
                }
            }
        }
    }
    Ok(())
}

fn core_matches(cores: &[u8], actual: u8, core: usize) -> bool {
    cores[actual as usize * 40..actual as usize * 40 + 32] == cores[core * 40..core * 40 + 32]
}

fn console_entry(entries: &[Entry], cores: &[u8], core: usize, offset: u32, out: &mut [u8; 112]) {
    out.fill(0);
    out[8..].fill(255);
    put32(out, 4, offset);
    let mut count = 0;
    for entry in entries {
        if core_matches(cores, entry.core, core) {
            letters_update(&mut out[8..], count, entry.first);
            count += 1;
        }
    }
    put32(out, 0, count);
    letters_finish(&mut out[8..], count);
}

/// Header and console tables come from sorted RAM entries. The candidate is written once, forwards.
fn write_index<F: FnMut(Progress)>(
    root: &Path, entries: &[Entry], cores: &[u8], work: &mut [u8], status: &mut Status<F>,
) -> Result<Summary> {
    let mut pool_file = open(root, "games/scan.tmp/pool")?;
    let (input, rest) = work.split_at_mut(4096);
    let (output, scratch) = rest.split_at_mut(4096);
    let mut pool = Cached::new(&mut pool_file, input);
    let mut output = Buffered::new(create(root, "games/index.rbg.new")?, output);
    checkpoint(0)?;
    let nc = cores.len() / 40;
    let count = entries.len() as u32;
    let pool_size: u32 = entries.iter().map(|e| e.reserved as u32).sum();
    let pool_offset = 136 + cores.len() as u32 + count * 80;
    let mut console_size = nc as u32 * 112;
    for core in 0..nc {
        console_size += 4 * entries.iter().filter(|e| core_matches(cores, e.core, core)).count() as u32;
    }
    let mut header = [0; 136];
    header[..4].copy_from_slice(b"RBG1");
    put16(&mut header, 4, 136);
    put16(&mut header, 6, 40);
    put16(&mut header, 8, 80);
    put16(&mut header, 10, nc as u16);
    put32(&mut header, 12, count);
    put32(&mut header, 16, pool_offset);
    put32(&mut header, 20, pool_size);
    header[24..128].fill(255);
    for (i, entry) in entries.iter().enumerate() {
        letters_update(&mut header[24..128], i as u32, entry.first);
    }
    letters_finish(&mut header[24..128], count);
    put32(&mut header, 128, pool_offset + pool_size);
    put32(&mut header, 132, console_size);
    output.push(&header)?;
    output.push(cores)?;
    let mut path_offset = 0;
    let mut covers = 0;
    for entry in entries {
        status.tick(Stage::Writing)?;
        let stem = entry_stem(&mut pool, entry, scratch)?;
        let mut game = [0; 80];
        title(stem, entry.differing, (&mut game[..64]).try_into().unwrap());
        put32(&mut game, 64, path_offset);
        put16(&mut game, 68, entry.reserved as u16);
        game[70] = entry.core;
        let at = pool.genre_at(entry)?;
        let mut genres = [0; 2];
        pool.read(at, &mut genres)?;
        [game[71], game[76]] = genres;
        pool.read(entry.offset as u64 + 4, &mut game[72..76])?;
        covers += u32::from(get32(&game, 72) != NONE);
        path_offset += entry.reserved as u32;
        output.push(&game)?;
    }
    for entry in entries {
        status.tick(Stage::Writing)?;
        let len = pool.path(entry, false, scratch)?;
        output.push(&scratch[..len])?;
    }
    let mut offset = nc as u32 * 112;
    for core in 0..nc {
        let mut bytes = [0; 112];
        console_entry(entries, cores, core, offset, &mut bytes);
        offset += 4 * get32(&bytes, 0);
        output.push(&bytes)?;
    }
    for core in 0..nc {
        for (i, entry) in entries.iter().enumerate() {
            status.tick(Stage::Writing)?;
            if core_matches(cores, entry.core, core) {
                output.push(&(i as u32).to_le_bytes())?;
            }
        }
    }
    output.flush()?;
    checkpoint(1)?;
    output.file.sync_all()?;
    checkpoint(2)?;
    drop(output);
    status.tick(Stage::Writing)?;
    commit(root, |step| checkpoint(10 + step))?;
    Ok(Summary { games: count, covers, made: 0, icons: 0 })
}

fn build<F: FnMut(Progress)>(
    root: &Path, entries: &mut [Entry], work: &mut [u8], status: &mut Status<F>,
) -> Result<Summary> {
    let (cores, rest) = work.split_at_mut(CORES);
    let count = {
        let (extensions, rest) = rest.split_at_mut(1024);
        let (io, scratch) = rest.split_at_mut(4096);
        let mut extensions = Extensions { bytes: extensions, len: 0 };
        let count = read_cores(root, cores, &mut extensions, io, status.cancel)?;
        walk(root, entries, &cores[..count * 40], &extensions, io, scratch, status)?;
        count
    };
    let cores = &cores[..count * 40];
    let entries = &mut entries[..status.value.games as usize];
    preserve_covers(root, entries, cores, rest, status)?;
    {
        let mut pool_file = open(root, "games/scan.tmp/pool")?;
        let (buffer, scratch) = rest.split_at_mut(4096);
        let mut pool = Cached::new(&mut pool_file, buffer);
        sort(entries, cores, SortMode::Groups, &mut pool, scratch, status)?;
        titles(entries, cores, &mut pool, scratch, status)?;
        sort(entries, cores, SortMode::Final, &mut pool, scratch, status)?;
    }
    write_index(root, entries, cores, rest, status)
}
