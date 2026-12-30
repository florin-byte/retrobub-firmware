//! GB-434: after a scan, box art and console pictures are made from the PNG files that are already
//! on the card. Only what is missing is made: a game that has a cover and a console that has a
//! picture are left alone, so a second scan continues where a stopped one ended.
//!
//! Where a PNG is looked for, with the name of the game's file (`Game (USA).gba` -> `Game (USA).png`):
//! next to the game, or in the folder `Imgs` next to the game.
//! A console picture is `games/consoles/<core id>.png`, `<last part of the id>.png` or `<tag>.png`.
//!
//! Every cover is complete on the card before the next one starts: the picture is appended to
//! `thumbs.rbt` and synced, its count is written and synced, then the game's record in `index.rbg`
//! gets the number. The count never says more than the file holds and a record never points to a
//! picture that is not on the card. A power loss before the count leaves a picture that the next
//! one overwrites; one between the count and the record leaves a picture no game points to
//! (12,800 bytes, until the page or the script rewrites the file). Nothing here can fail a scan:
//! the list is already in place.

use super::*;
#[cfg(not(target_os = "espidf"))]
use crate::png_thumb as png;
#[cfg(target_os = "espidf")]
use crate::util::png_thumb as png;

const INDEX: &str = "games/index.rbg";
const THUMBS: &str = "games/thumbs.rbt";
const ICON_TMP: &str = "games/consoles/icon.tmp";
const COVER_BYTES: u64 = (png::SIDE * png::SIDE * 2) as u64;
/// Game records read at a time.
const BATCH: usize = 20;

/// The decoder reads through this: B stops a picture in the middle instead of after it.
struct Source<'a> {
    file: File,
    cancel: &'a AtomicBool,
}

impl Read for Source<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        #[cfg(test)]
        faults::ART_READ.with(|fault| {
            if let Some(left) = fault.get() {
                fault.set(left.checked_sub(1));
                if left == 0 {
                    self.cancel.store(true, Ordering::Release);
                }
            }
        });
        if self.cancel.load(Ordering::Acquire) {
            // Not Interrupted: read_exact would ask again for ever.
            return Err(io::ErrorKind::Other.into());
        }
        // The decoder asks for small pieces; a short read is fine for it.
        loop {
            match self.file.read(out) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                result => return result,
            }
        }
    }
}

/// Rows from the decoder wait here and go to the card in large writes.
struct Sink<'a> {
    file: &'a mut File,
    buffer: &'a mut [u8],
    used: usize,
    failed: bool,
}

impl Sink<'_> {
    fn push(&mut self, bytes: &[u8]) {
        if self.failed {
            return;
        }
        if self.used + bytes.len() > self.buffer.len() {
            self.flush();
        }
        if bytes.len() > self.buffer.len() {
            self.failed = true;
            return;
        }
        self.buffer[self.used..self.used + bytes.len()].copy_from_slice(bytes);
        self.used += bytes.len();
    }

    fn flush(&mut self) {
        if !self.failed && self.file.write_all(&self.buffer[..self.used]).is_err() {
            self.failed = true;
        }
        self.used = 0;
    }
}

fn joined<'a>(out: &'a mut [u8; 640], parts: &[&str]) -> Option<&'a str> {
    let mut len = 0;
    for part in parts {
        let end = len + part.len();
        out.get_mut(len..end)?.copy_from_slice(part.as_bytes());
        len = end;
    }
    std::str::from_utf8(&out[..len]).ok()
}

/// What a folder of games has, read once: probing every game for a PNG that is not there costs a
/// search of the whole folder each time.
#[derive(Clone, Copy, Default)]
struct Folder {
    hash: u64,
    known: bool,
    png: bool,
    imgs: bool,
}

struct Known {
    folders: [Folder; 48],
    next: usize,
}

impl Known {
    #[inline(never)]
    fn folder(&mut self, root: &Path, path: &str) -> Folder {
        let hash = path.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
        if let Some(found) = self.folders.iter().find(|f| f.known && f.hash == hash) {
            return *found;
        }
        // Unreadable: look for each game's file as before.
        let mut folder = Folder { hash, known: true, png: true, imgs: true };
        if let Ok(items) = directory(root, path.trim_end_matches('/')) {
            (folder.png, folder.imgs) = (false, false);
            for item in items {
                let Ok(item) = item else {
                    (folder.png, folder.imgs) = (true, true);
                    break;
                };
                let name = &item.name[..item.len];
                if item.dir {
                    folder.imgs |= name.eq_ignore_ascii_case(b"Imgs");
                } else {
                    folder.png |= name.len() > 4 && name[name.len() - 4..].eq_ignore_ascii_case(b".png");
                }
            }
        }
        self.folders[self.next] = folder;
        self.next = (self.next + 1) % self.folders.len();
        folder
    }
}

/// The first PNG there is for the game, in the order of the module's description.
#[inline(never)]
fn cover_file(root: &Path, path: &str, known: &mut Known) -> Option<File> {
    let name = stem(path);
    let folder = &path[..path.len() - path.rsplit('/').next().unwrap_or(path).len()];
    let has = known.folder(root, folder);
    let mut buffer = [0u8; 640];
    for (inner, there) in [("", has.png), ("Imgs/", has.imgs)] {
        if !there {
            continue;
        }
        if let Some(file) = joined(&mut buffer, &[folder, inner, name, ".png"]).and_then(|p| open(root, p).ok()) {
            return Some(file);
        }
    }
    None
}

struct Thumbs {
    file: File,
    count: u32,
}

impl Thumbs {
    /// The file as it is, or a new empty one. One that is not 80 x 80 or is shorter than its
    /// count says is left alone: no cover is made. One without a whole header (a power loss while
    /// it was being created) holds no picture and no game points into it: it is made anew.
    fn open(root: &Path) -> Result<Self> {
        match open_update(root, THUMBS) {
            Ok(mut file) => {
                let len = file.metadata()?.len();
                if len >= 16 {
                    let mut header = [0; 16];
                    file.read_exact(&mut header)?;
                    let count = get32(&header, 8);
                    // The size is 32 bits wide on the console: the count is kept far below it.
                    if header[..8] != *b"RBT1\x50\x00\x50\x00" || count > 100_000
                        || len < 16 + count as u64 * COVER_BYTES
                    {
                        return Err(Error::Invalid);
                    }
                    return Ok(Self { file, count });
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let mut file = create(root, THUMBS)?;
        file.write_all(b"RBT1\x50\x00\x50\x00\0\0\0\0\0\0\0\0")?;
        file.sync_all()?;
        Ok(Self { file, count: 0 })
    }
}

struct Blocks<'a> {
    window: &'a mut [u8],
    small: &'a mut [u8],
    out: &'a mut [u8],
}

/// One cover: decoded, appended and counted. Ok(false): the PNG could not be used.
#[inline(never)]
fn cover(thumbs: &mut Thumbs, source: &mut Source, blocks: &mut Blocks) -> Result<bool> {
    thumbs.file.seek(SeekFrom::Start(16 + thumbs.count as u64 * COVER_BYTES))?;
    let mut sink = Sink { file: &mut thumbs.file, buffer: &mut *blocks.out, used: 0, failed: false };
    let decoded = png::decode(source, blocks.window, blocks.small, &mut |row| sink.push(row), &mut |_| {});
    sink.flush();
    if sink.failed {
        return Err(Error::Io);
    }
    if decoded.is_err() || thumbs.count >= 100_000 {
        return Ok(false);
    }
    // The picture is on the card before the count says so.
    thumbs.file.sync_all()?;
    thumbs.file.seek(SeekFrom::Start(8))?;
    thumbs.file.write_all(&(thumbs.count + 1).to_le_bytes())?;
    thumbs.file.sync_all()?;
    thumbs.count += 1;
    Ok(true)
}

#[inline(never)]
fn covers<F: FnMut(Progress)>(
    root: &Path,
    index: &mut File,
    cores: &[u8],
    games: u32,
    pool: (u64, u32),
    records: &mut [u8],
    blocks: &mut Blocks,
    status: &mut Status<F>,
    summary: &mut Summary,
) -> Result<()> {
    let first_record = 136 + cores.len() as u64;
    let mut known = Known {
        folders: [Folder::default(); 48],
        next: 0,
    };
    let mut thumbs = None;
    let mut path = [0u8; 256];
    for batch in (0..games).step_by(BATCH) {
        let count = (games - batch).min(BATCH as u32) as usize;
        index.seek(SeekFrom::Start(first_record + batch as u64 * 80))?;
        index.read_exact(&mut records[..count * 80])?;
        for k in 0..count {
            let game = batch + k as u32;
            status.value.games = game + 1;
            status.tick(Stage::Covers)?;
            let record = &records[k * 80..(k + 1) * 80];
            let (core, len) = (record[70] as usize, u16::from_le_bytes([record[68], record[69]]) as usize);
            let offset = get32(record, 64);
            // A seek past the end would make the console's FAT driver grow the list.
            if get32(record, 72) != NONE || len > 255 || (core + 1) * 40 > cores.len()
                || offset as u64 + len as u64 > pool.1 as u64
            {
                continue;
            }
            index.seek(SeekFrom::Start(pool.0 + offset as u64))?;
            index.read_exact(&mut path[..len])?;
            let Ok(name) = std::str::from_utf8(&path[..len]) else {
                continue;
            };
            let Some(file) = cover_file(root, name, &mut known) else {
                continue;
            };
            if thumbs.is_none() {
                thumbs = Some(Thumbs::open(root)?);
            }
            let thumbs = thumbs.as_mut().unwrap();
            let mut source = Source { file, cancel: status.cancel };
            if !cover(thumbs, &mut source, blocks)? {
                continue;
            }
            index.seek(SeekFrom::Start(first_record + game as u64 * 80 + 72))?;
            index.write_all(&(thumbs.count - 1).to_le_bytes())?;
            index.sync_all()?;
            summary.covers += 1;
            summary.made += 1;
            // Shown by the next game's tick, at most four times a second.
            status.value.made = summary.made;
        }
    }
    Ok(())
}

/// One console picture, written under a temporary name and renamed when it is whole.
#[inline(never)]
fn icon(root: &Path, id: &str, source: &mut Source, blocks: &mut Blocks) -> Result<bool> {
    let (width, height): (u16, u16) = if cfg!(feature = "rev4") { (192, 128) } else { (96, 64) };
    let mut name = [0u8; 640];
    let Some(target) = joined(&mut name, &["games/consoles/", id, ".rbi"]) else {
        return Ok(false);
    };
    // First pass: where the drawing is, so that empty margins do not make it small.
    let Ok(part) = png::content(source, blocks.window, blocks.small) else {
        return Ok(false);
    };
    if source.file.seek(SeekFrom::Start(0)).is_err() {
        return Err(Error::Io);
    }
    let mut file = create(root, ICON_TMP)?;
    let mut header = *b"RBI1\0\0\0\0";
    put16(&mut header, 4, width);
    put16(&mut header, 6, height);
    let mut sink = Sink { file: &mut file, buffer: &mut *blocks.out, used: 0, failed: false };
    sink.push(&header);
    let decoded = png::decode_box(source, blocks.window, blocks.small, width as u32, height as u32,
        part, &mut |row| sink.push(row), &mut |_| {});
    sink.flush();
    let written = !sink.failed && decoded.is_ok() && file.sync_all().is_ok();
    drop(file);
    if written && rename(root, ICON_TMP, target).is_ok() {
        return Ok(true);
    }
    remove(root, ICON_TMP)?;
    if decoded.is_ok() { Err(Error::Io) } else { Ok(false) }
}

#[inline(never)]
fn icons<F: FnMut(Progress)>(
    root: &Path, cores: &[u8], blocks: &mut Blocks, status: &mut Status<F>, summary: &mut Summary,
) -> Result<()> {
    if !exists(root, "games/consoles").unwrap_or(false) {
        return Ok(());
    }
    let _ = remove(root, ICON_TMP);
    let mut name = [0u8; 640];
    for core in 0..cores.len() / 40 {
        status.tick(Stage::Icons)?;
        let id = text(&cores[core * 40..core * 40 + 32]);
        let tag = text(&cores[core * 40 + 32..core * 40 + 40]);
        // The id becomes a file name: nothing that could lead out of games/consoles.
        let plain = id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) && !id.starts_with('.');
        if id.is_empty() || !plain || (0..core).any(|earlier| core_matches(cores, earlier as u8, core)) {
            continue;
        }
        if joined(&mut name, &["games/consoles/", id, ".rbi"]).is_none_or(|p| exists(root, p).unwrap_or(true)) {
            continue;
        }
        let last = id.rsplit('.').next().unwrap_or(id);
        let Some(file) = [id, last, tag].into_iter().filter(|n| !n.is_empty()).find_map(|n| {
            joined(&mut name, &["games/consoles/", n, ".png"]).and_then(|p| open(root, p).ok())
        }) else {
            continue;
        };
        let mut source = Source { file, cancel: status.cancel };
        if icon(root, id, &mut source, blocks)? {
            summary.icons += 1;
        }
    }
    Ok(())
}

/// After the list is in place. Whatever happens here, the scan has succeeded: without memory for
/// the decoder, with a damaged `thumbs.rbt` or after B, the covers made so far stay and the rest
/// wait for the next scan.
pub(super) fn run<F: FnMut(Progress)>(
    root: &Path, work: &mut [u8], status: &mut Status<F>, summary: &mut Summary,
) {
    let (mut window, mut small) = (Vec::new(), Vec::new());
    if window.try_reserve_exact(png::WINDOW_BYTES).is_err() || small.try_reserve_exact(png::SMALL_BYTES).is_err() {
        return;
    }
    window.resize(png::WINDOW_BYTES, 0u8);
    small.resize(png::SMALL_BYTES, 0u8);
    let _ = (|| -> Result<()> {
        let mut index = open_update(root, INDEX)?;
        let mut header = [0; 136];
        index.read_exact(&mut header)?;
        let cores_bytes = u16::from_le_bytes([header[10], header[11]]) as usize * 40;
        let (games, pool, pool_size) = (get32(&header, 12), get32(&header, 16) as u64, get32(&header, 20));
        if header[..10] != *b"RBG1\x88\x00\x28\x00\x50\x00" || cores_bytes > CORES
            || 136 + cores_bytes as u64 + games as u64 * 80 > pool
            || pool + pool_size as u64 > index.metadata()?.len()
        {
            return Err(Error::Invalid);
        }
        let (cores, rest) = work.split_at_mut(CORES);
        let cores = &mut cores[..cores_bytes];
        index.read_exact(cores)?;
        let (records, out) = rest.split_at_mut(BATCH * 80);
        let mut blocks = Blocks { window: &mut window, small: &mut small, out };
        status.value = Progress { folders: 0, games: 0, stage: Stage::Icons, made: 0, total: summary.games };
        // A card error on a picture of a console is no reason to leave the covers out.
        match icons(root, cores, &mut blocks, status, summary) {
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            _ => {}
        }
        covers(root, &mut index, cores, games, (pool, pool_size), records, &mut blocks, status, summary)
    })();
}
