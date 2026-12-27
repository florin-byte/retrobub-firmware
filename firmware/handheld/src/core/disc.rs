//! CD images for cores with a disc drive: a `.cue` sheet with its `.bin`
//! files, or a lone `.bin`, of raw 2352-byte sectors; or a 2048-byte-sector
//! image (an `.iso`, or a cue sheet's `MODE1/2048` track), whose raw sectors
//! are made up as a pressed disc has them (see [`mode1_frame`]); or a CHD
//! (see [`super::chd`]).
//!
//! A file marked `disc` (and `on_demand`) in the core's `files.json` is not
//! transferred: the core reads it as one raw image and gets its table of
//! contents (see [`DiscImage::toc`]) through core requests (see
//! `files_disc.rs`).
//!
//! Sector addresses are absolute LBAs, counted from the start of the disc's
//! program area: track 1 starts at 150 (00:02:00), as on a real disc, where
//! the first two seconds are track 1's pregap. Sectors that are not in any
//! file (that pregap, a `PREGAP` in the sheet, beyond the lead-out) read as
//! zeros.
//!
//! The SD card has room for only a few open files (`max_files` where it is
//! mounted), and a cue sheet can name a file per track, so the image's files
//! are opened as the core reads them: the first stays open once opened (on a
//! PlayStation disc it holds the data track, and as the largest file it is
//! the slowest to open: fast seek maps all its clusters then), and the others
//! take turns in one more. After a seek, the core asks for its first sector
//! when the seek starts, so opening a file overlaps the drive's seek time.

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::Instant,
};

use super::chd::Chd;

/// Quoted FILE names from a cue sheet line, without allocating the cue text.
pub fn cue_file_name(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let (keyword, rest) = line.split_once(char::is_whitespace)?;
    if !keyword.eq_ignore_ascii_case("FILE") {
        return None;
    }
    rest.trim_start().strip_prefix('"')?.split_once('"').map(|(name, _)| name)
}

/// Select from a streaming directory listing. Only the smallest and next names
/// are retained; cue references are supplied separately, normalized to lowercase.
/// Input errors abort selection rather than silently skipping a possible disc.
pub fn next_disc_name(
    current: &Path,
    names: impl IntoIterator<Item = std::io::Result<String>>,
    cue_files: &std::collections::HashSet<String>,
) -> std::io::Result<Option<String>> {
    fn compare(a: &str, b: &str) -> std::cmp::Ordering {
        a.chars().flat_map(char::to_lowercase).cmp(b.chars().flat_map(char::to_lowercase))
    }
    let Some(current) = current.file_name().and_then(|s| s.to_str()) else {
        return Ok(None);
    };
    let mut first: Option<String> = None;
    let mut next: Option<String> = None;
    for name in names {
        let name = name?;
        let extension = Path::new(&name).extension().and_then(|s| s.to_str()).unwrap_or("");
        let candidate = extension.eq_ignore_ascii_case("cue") || extension.eq_ignore_ascii_case("iso")
            || extension.eq_ignore_ascii_case("chd")
            || (extension.eq_ignore_ascii_case("bin") && !cue_files.contains(&name.to_lowercase()));
        if !candidate || compare(&name, current).is_eq() {
            continue;
        }
        if compare(&name, current).is_gt()
            && next.as_ref().is_none_or(|best| compare(&name, best).then_with(|| name.cmp(best)).is_lt())
        {
            next = Some(name.clone());
        }
        if first.as_ref().is_none_or(|best| compare(&name, best).then_with(|| name.cmp(best)).is_lt()) {
            first = Some(name);
        }
    }
    Ok(next.or(first))
}

pub const SECTOR_SIZE: usize = 2352;
/// The user data of a MODE1 sector: what a 2048-byte-sector image holds.
const COOKED_SIZE: usize = 2048;
/// The sync pattern that starts every raw data sector.
const SYNC: [u8; 12] = [0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00];
/// The absolute LBA of the first sector of the first file.
const FIRST_LBA: u32 = 150;
pub const HD_FAD: u32 = 45150;
const MAX_TRACKS: usize = 99;

#[derive(Debug)]
struct Track {
    number: u8,
    audio: bool,
    /// The track's first sector (its pregap, if it has one) and last sector.
    start: u32,
    end: u32,
    /// Where the track's index 1 starts (what the table of contents gives as the track's position).
    index1: u32,
    /// The track's first sector that is in a file, which file and which sector there.
    data_start: u32,
    /// The track's last sector in the file, if the track goes on after it
    /// (a CHD track's postgap); otherwise the file has all up to `end`.
    data_end: Option<u32>,
    file: usize,
    file_sector: u64,
}

struct ImageFile {
    path: PathBuf,
    /// 2048-byte sectors of MODE1 user data, not raw 2352-byte sectors.
    cooked: bool,
    // ESP-IDF's std::fs::File::open allocates a CString for paths >= 32 bytes.
    // Prepare it at image open, before the allocation-free sector read path.
    #[cfg(target_os = "espidf")]
    c_path: std::ffi::CString,
}

impl ImageFile {
    fn new(path: PathBuf, cooked: bool) -> Result<Self, String> {
        #[cfg(target_os = "espidf")]
        let c_path = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())
            .map_err(|_| "disc file path contains a NUL byte".to_string())?;
        Ok(Self {
            path,
            cooked,
            #[cfg(target_os = "espidf")]
            c_path,
        })
    }

    fn open(&self) -> std::io::Result<File> {
        #[cfg(target_os = "espidf")]
        {
            use std::os::fd::FromRawFd;
            // SAFETY: a valid, owned, NUL-terminated path, opened read-only.
            let fd = unsafe {
                esp_idf_svc::sys::open(self.c_path.as_ptr(), esp_idf_svc::sys::O_RDONLY as i32)
            };
            if fd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            // SAFETY: open returned a new descriptor, now owned only by this File.
            Ok(unsafe { File::from_raw_fd(fd) })
        }
        #[cfg(not(target_os = "espidf"))]
        File::open(&self.path)
    }
}

/// The space a CHD read is lent for the compressed hunk (word-aligned, for
/// the SD card's DMA).
/// A CHD read longer than this gets a helper thread (a hunk of 8 sectors), with this much stack.
const AHEAD_FROM: usize = 8 * SECTOR_SIZE;
const AHEAD_STACK: usize = 8192;
/// Whether long CHD reads get the helper thread.
pub static CHD_HELPER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
pub const CHD_SPARE: usize = super::chd::MAX_HUNK_FRAMES as usize * super::chd::FRAME_SIZE;

/// Work pieces owned by the caller and lent while reading a CHD.
pub type ChdWork = [&'static mut [u32]; 3];

pub struct DiscImage {
    /// For a CHD, one per track (whose sectors are the CHD's frames from the
    /// track's `file_sector` on), all with the CHD's path.
    files: Vec<ImageFile>,
    chd: Option<Box<Chd>>,
    /// Borrowed CHD cache and decoder storage; reclaimed with `take_chd_work`.
    work: Option<ChdWork>,
    /// Where the pieces go when the image is dropped with them.
    back: Option<fn(ChdWork)>,
    /// The first file, and one other (by index), once opened.
    first: Option<File>,
    other: Option<(usize, File)>,
    tracks: Vec<Track>,
    /// The first sector after the last track.
    lead_out: u32,
    /// First track in the high-density area; absent for a CD.
    hd_track: Option<u8>,
    /// The CHD helper thread, started once at the first long read; `Some(None)`: it could not
    /// be started and the image reads without it.
    helper: Option<Option<Helper>>,
}

/// One helper thread for the life of the image: nothing is allocated per read (GB-423; a thread
/// per read ran the console out of memory after about a hundred reads).
struct Helper {
    ahead: std::sync::Arc<super::chd::Ahead>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Helper {
    fn start() -> Option<Self> {
        let ahead = std::sync::Arc::new(super::chd::Ahead::new());
        let theirs = ahead.clone();
        let thread = std::thread::Builder::new()
            .name("chd".into())
            .stack_size(AHEAD_STACK)
            .spawn(move || theirs.run())
            .ok()?;
        Some(Helper { ahead, thread: Some(thread) })
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.ahead.stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Minutes, seconds and frames of an absolute LBA, in BCD: `0x00MMSSFF`.
fn msf_bcd(lba: u32) -> u32 {
    fn bcd(x: u32) -> u32 {
        ((x / 10) << 4) | (x % 10)
    }
    let minutes = (lba / 75 / 60).min(99);
    let seconds = (lba / 75) % 60;
    let frames = lba % 75;
    (bcd(minutes) << 16) | (bcd(seconds) << 8) | bcd(frames)
}

/// The EDC's CRC table (polynomial 0xD8018001, reflected).
const fn edc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut e = i as u32;
        let mut k = 0;
        while k < 8 {
            e = (e >> 1) ^ if e & 1 != 0 { 0xd801_8001 } else { 0 };
            k += 1;
        }
        t[i] = e;
        i += 1;
    }
    t
}
static EDC: [u32; 256] = edc_table();

/// Make the raw MODE1 sector at absolute LBA `lba` around the 2048 bytes of
/// user data at 16..2064 of `sector`: the sync pattern, the header (the
/// sector's MSF address, mode 1), the EDC and the P and Q ECC (ECMA-130), as
/// on a pressed disc.
fn mode1_frame(lba: u32, sector: &mut [u8; SECTOR_SIZE]) {
    let msf = msf_bcd(lba);
    sector[..12].copy_from_slice(&SYNC);
    sector[12..16].copy_from_slice(&[(msf >> 16) as u8, (msf >> 8) as u8, msf as u8, 1]);
    let edc = sector[..2064]
        .iter()
        .fold(0u32, |e, &b| (e >> 8) ^ EDC[((e ^ b as u32) & 0xff) as usize]);
    sector[2064..2068].copy_from_slice(&edc.to_le_bytes());
    sector[2068..2076].fill(0);
    ecc_generate(sector);
}

/// The P and Q ECC of a sector (over its header and data, 12..2076).
pub(super) fn ecc_generate(sector: &mut [u8; SECTOR_SIZE]) {
    disc_codec::ecc_generate(sector)
}

/// `mm:ss:ff` in sectors.
fn parse_msf(s: &str) -> Option<u32> {
    let mut parts = s.split(':').map(|p| p.trim().parse::<u32>().ok());
    let (m, s, f) = (parts.next()??, parts.next()??, parts.next()??);
    if parts.next().is_some() || s >= 60 || f >= 75 {
        return None;
    }
    m.checked_mul(60)?.checked_add(s)?.checked_mul(75)?.checked_add(f)
}

/// A track being parsed: number, audio, `PREGAP` length, `INDEX 00`, `INDEX 01`.
struct Pending {
    number: u8,
    audio: bool,
    pregap: u32,
    index0: Option<u32>,
    index1: Option<u32>,
}

/// Place a parsed track on the disc: `file_base` is the absolute LBA of the
/// current file's first sector, `shift` the `PREGAP` sectors inserted so far.
fn finish_track(
    pending: Option<Pending>,
    files: &[ImageFile],
    tracks: &mut Vec<Track>,
    file_base: u32,
    shift: &mut u32,
) -> Result<(), String> {
    let Some(p) = pending else { return Ok(()) };
    let index1 = p
        .index1
        .ok_or_else(|| format!("track {} has no INDEX 01", p.number))?;
    if files.is_empty() {
        return Err(format!("track {} before any FILE", p.number));
    }
    if p.index0.is_some_and(|i| i > index1) {
        return Err(format!("track {}: INDEX 00 follows INDEX 01", p.number));
    }
    *shift = shift.checked_add(p.pregap).ok_or("disc address overflow")?;
    let first_in_file = p.index0.unwrap_or(index1);
    let base = file_base.checked_add(*shift).ok_or("disc address overflow")?;
    let data_start = base.checked_add(first_in_file).ok_or("disc address overflow")?;
    let track = Track {
        number: p.number,
        audio: p.audio,
        start: data_start - p.pregap,
        end: 0, // set by the next track, or the lead-out
        index1: base.checked_add(index1).ok_or("disc address overflow")?,
        data_start,
        data_end: None,
        file: files.len() - 1,
        file_sector: first_in_file as u64,
    };
    if let Some(previous) = tracks.last_mut() {
        if track.start <= previous.start {
            return Err(format!(
                "track {} starts before track {}",
                track.number, previous.number
            ));
        }
        if previous.end == 0 { previous.end = track.start - 1; }
    }
    tracks.push(track);
    Ok(())
}

impl Drop for DiscImage {
    fn drop(&mut self) {
        // The helper uses the work pieces: it ends before they go back.
        self.helper = None;
        if let (Some(work), Some(back)) = (self.work.take(), self.back) {
            back(work);
        }
    }
}

impl DiscImage {
    /// Open a `.cue` sheet, or a single image file (one data track): a
    /// `.bin` of raw sectors, or any other (an `.iso`) of raw sectors if it
    /// starts with the sync pattern and of 2048-byte sectors otherwise.
    pub fn open(path: &Path) -> Result<Self, String> {
        let extension_is = |ext: &str| path.extension().map_or(false, |e| e.eq_ignore_ascii_case(ext));
        if extension_is("cue") {
            Self::open_cue(path)
        } else if extension_is("chd") {
            Self::open_chd(path)
        } else {
            let size = Self::size(path)?;
            let raw = extension_is("bin") || Self::starts_with_sync(path)?;
            if !raw && size % COOKED_SIZE as u64 != 0 && size % SECTOR_SIZE as u64 != 0 {
                return Err(format!(
                    "{}: not a disc image ({size} bytes, a multiple of neither 2048 nor {SECTOR_SIZE})",
                    path.display()
                ));
            }
            let cooked = !raw && size % COOKED_SIZE as u64 == 0;
            // A lone raw BIN keeps the legacy size rounded down to whole sectors.
            let sectors = if extension_is("bin") {
                u32::try_from(size / SECTOR_SIZE as u64)
                    .ok().filter(|&n| n <= u32::MAX - FIRST_LBA)
                    .ok_or_else(|| "disc image is too large".to_string())?
            } else {
                Self::sector_count(path, size, cooked)?
            };
            let track = Track {
                number: 1,
                audio: false,
                start: FIRST_LBA,
                end: (FIRST_LBA + sectors).saturating_sub(1),
                index1: FIRST_LBA,
                data_start: FIRST_LBA,
                data_end: None,
                file: 0,
                file_sector: 0,
            };
            Ok(DiscImage {
                files: vec![ImageFile::new(path.to_path_buf(), cooked)?],
                chd: None,
                work: None, back: None,
                first: None,
                other: None,
                tracks: vec![track],
                lead_out: FIRST_LBA + sectors,
                hd_track: None,
                helper: None,
            })
        }
    }

    fn size(path: &Path) -> Result<u64, String> {
        Ok(std::fs::metadata(path)
            .map_err(|e| format!("{}: {e}", path.display()))?
            .len())
    }

    fn starts_with_sync(path: &Path) -> Result<bool, String> {
        let mut head = [0u8; 12];
        let n = File::open(path)
            .and_then(|mut f| f.read(&mut head))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(n == head.len() && head == SYNC)
    }

    /// The number of sectors in a file of `size` bytes.
    fn sector_count(path: &Path, size: u64, cooked: bool) -> Result<u32, String> {
        let (sector_size, kind) = if cooked { (COOKED_SIZE, "2048-byte-sector") } else { (SECTOR_SIZE, "raw") };
        if size == 0 || size % sector_size as u64 != 0 {
            return Err(format!(
                "{}: not a {kind} image ({size} bytes, not a multiple of {sector_size})",
                path.display()
            ));
        }
        u32::try_from(size / sector_size as u64)
            .ok().filter(|&n| n <= u32::MAX - FIRST_LBA)
            .ok_or_else(|| "disc image is too large".to_string())
    }

    /// Parse a cue sheet. Each `FILE` follows the previous one on the disc;
    /// `INDEX` times are positions in the current file; `PREGAP` inserts
    /// silence that is in no file before the track's index 1.
    fn open_cue(path: &Path) -> Result<Self, String> {
        let mut text = String::new();
        File::open(path)
            .and_then(|mut f| f.read_to_string(&mut text))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let dir = path.parent().unwrap_or(Path::new("/"));

        let mut files: Vec<ImageFile> = Vec::new();
        let mut tracks: Vec<Track> = Vec::new();
        // The absolute LBA of the current file's first sector, before any
        // PREGAP insertion (`shift` adds those).
        let mut file_base = FIRST_LBA;
        // The current file's size, and its length in sectors once its first
        // track has given the sector size (2048 for MODE1/2048, else 2352).
        let mut file_size = 0u64;
        let mut file_sectors: Option<u32> = None;
        let mut shift = 0u32;
        let sectors_of = |file: &ImageFile, size: u64, known: Option<u32>| match known {
            Some(n) => Ok(n),
            None => Self::sector_count(&file.path, size, false),
        };

        let mut pending: Option<Pending> = None;
        let mut hd_track = None;
        let mut hd_file_pending = false;
        for line in text.lines() {
            let line = line.trim();
            let (keyword, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            let rest = rest.trim();
            match keyword.to_ascii_uppercase().as_str() {
                "REM" if rest.eq_ignore_ascii_case("HIGH-DENSITY AREA") => {
                    if hd_track.is_some() || files.is_empty() {
                        return Err("misplaced HIGH-DENSITY AREA".into());
                    }
                    finish_track(pending.take(), &files, &mut tracks, file_base, &mut shift)?;
                    let end = file_base.checked_add(shift)
                        .and_then(|n| n.checked_add(file_sectors.unwrap_or(0)))
                        .ok_or("disc address overflow")?;
                    if end > HD_FAD { return Err("low-density area overlaps high-density area".into()); }
                    tracks.last_mut().ok_or("no low-density tracks")?.end = end - 1;
                    hd_track = Some(tracks.len() as u8 + 1);
                    hd_file_pending = true;
                }
                "FILE" => {
                    finish_track(pending.take(), &files, &mut tracks, file_base, &mut shift)?;
                    // FILE "name" TYPE, or FILE name TYPE
                    let (name, kind) = if let Some(quoted) = rest.strip_prefix('"') {
                        let (name, after) = quoted
                            .split_once('"')
                            .ok_or_else(|| format!("bad FILE line: {line}"))?;
                        (name, after.trim())
                    } else {
                        rest.rsplit_once(char::is_whitespace)
                            .ok_or_else(|| format!("bad FILE line: {line}"))?
                    };
                    if !kind.eq_ignore_ascii_case("BINARY") {
                        return Err(format!("{name}: unsupported file type {kind}"));
                    }
                    let file_path: PathBuf = dir.join(name);
                    if hd_file_pending {
                        file_base = HD_FAD;
                        shift = 0;
                        hd_file_pending = false;
                    } else if let Some(previous) = files.last() {
                        file_base = file_base.checked_add(sectors_of(previous, file_size, file_sectors)?)
                            .ok_or("disc address overflow")?;
                    }
                    file_size = Self::size(&file_path)?;
                    file_sectors = None;
                    files.push(ImageFile::new(file_path, false)?);
                }
                "TRACK" => {
                    if hd_file_pending { return Err("HIGH-DENSITY AREA must precede a FILE".into()); }
                    finish_track(pending.take(), &files, &mut tracks, file_base, &mut shift)?;
                    let (number, mode) = rest
                        .split_once(char::is_whitespace)
                        .ok_or_else(|| format!("bad TRACK line: {line}"))?;
                    let number: u8 = number
                        .parse()
                        .map_err(|_| format!("bad TRACK line: {line}"))?;
                    let (audio, cooked) = match mode.trim().to_ascii_uppercase().as_str() {
                        "AUDIO" => (true, false),
                        "MODE1/2352" | "MODE2/2352" => (false, false),
                        "MODE1/2048" => (false, true),
                        other => return Err(format!(
                            "track {number}: unsupported mode {other} (AUDIO, MODE1/2352, MODE2/2352 and MODE1/2048 are)"
                        )),
                    };
                    let file = files
                        .last_mut()
                        .ok_or_else(|| format!("track {number} before any FILE"))?;
                    match file_sectors {
                        None => {
                            file.cooked = cooked;
                            file_sectors = Some(Self::sector_count(&file.path, file_size, cooked)?);
                        }
                        Some(_) if file.cooked != cooked => {
                            return Err(format!(
                                "{}: tracks with 2048- and 2352-byte sectors in one file",
                                file.path.display()
                            ));
                        }
                        Some(_) => {}
                    }
                    if number as usize != tracks.len() + 1 {
                        return Err(format!("track {number} out of order"));
                    }
                    if tracks.len() >= MAX_TRACKS {
                        return Err("too many tracks".to_string());
                    }
                    pending = Some(Pending { number, audio, pregap: 0, index0: None, index1: None });
                }
                "INDEX" => {
                    let p = pending
                        .as_mut()
                        .ok_or_else(|| format!("INDEX outside a track: {line}"))?;
                    let (index, time) = rest
                        .split_once(char::is_whitespace)
                        .ok_or_else(|| format!("bad INDEX line: {line}"))?;
                    let sector = parse_msf(time).ok_or_else(|| format!("bad INDEX line: {line}"))?;
                    if sector >= file_sectors.unwrap_or(0) {
                        return Err(format!("track {}: INDEX beyond the end of its file", p.number));
                    }
                    match index.parse::<u32>() {
                        Ok(0) => p.index0 = Some(sector),
                        Ok(1) => p.index1 = Some(sector),
                        Ok(_) => {} // further indexes: positions within the track, not needed
                        Err(_) => return Err(format!("bad INDEX line: {line}")),
                    }
                }
                "PREGAP" => {
                    let p = pending
                        .as_mut()
                        .ok_or_else(|| format!("PREGAP outside a track: {line}"))?;
                    p.pregap = parse_msf(rest).ok_or_else(|| format!("bad PREGAP line: {line}"))?;
                }
                // REM, CATALOG, TITLE, PERFORMER, FLAGS, ISRC, POSTGAP, ...
                _ => {}
            }
        }
        finish_track(pending.take(), &files, &mut tracks, file_base, &mut shift)?;
        if hd_file_pending { return Err("no high-density tracks".into()); }
        if tracks.is_empty() {
            return Err("no tracks".to_string());
        }
        let lead_out = file_base.checked_add(shift)
            .and_then(|n| n.checked_add(file_sectors.unwrap_or(0)))
            .ok_or("disc address overflow")?;
        let last = tracks.last_mut().unwrap();
        if last.start >= lead_out {
            return Err(format!("track {} is beyond the end of its file", last.number));
        }
        last.end = lead_out - 1;

        Ok(DiscImage { files, chd: None, work: None, back: None, first: None, other: None, tracks, lead_out, hd_track, helper: None })
    }

    /// Open a CHD. As in MAME (`cdrom_file`), a track's pregap is either in
    /// the CHD before its index 1 (`PGTYPE:V...`, from a cue sheet's
    /// `INDEX 00`) or silence that is in no file, and its postgap is silence
    /// after it. Track 1 starts at 150 like the other formats.
    fn open_chd(path: &Path) -> Result<Self, String> {
        let chd = Chd::open(path)?;
        let mut files = Vec::new();
        let mut tracks = Vec::new();
        let mut lba = FIRST_LBA;
        for t in &chd.tracks {
            if chd.gdrom && t.number == 3 {
                if lba > HD_FAD { return Err("low-density area overlaps high-density area".into()); }
                lba = HD_FAD;
            }
            let start = lba;
            let index1 = start + t.pregap;
            let data_start = if t.pregap_in_data { start } else { index1 };
            let data_end = data_start.checked_add(t.frames - t.pad)
                .and_then(|n| n.checked_sub(1)).ok_or("disc address overflow")?;
            let end = data_end + t.postgap;
            files.push(ImageFile::new(path.to_path_buf(), t.cooked)?);
            tracks.push(Track {
                number: t.number,
                audio: t.audio,
                start,
                end,
                index1,
                data_start,
                data_end: Some(data_end),
                file: files.len() - 1,
                file_sector: t.chd_frame as u64,
            });
            // A GD-ROM track's PAD frames are in its FRAMES but in no file: the gap up to the next track (MAME's
            // logical layout; chdman extracts track 2 of a GD-ROM at LBA = track 1's FRAMES). The track and the
            // lead-out end with the data, as on the disc.
            lba = end + 1 + t.pad;
        }
        let hd_track = chd.gdrom.then_some(3);
        Ok(DiscImage { files, chd: Some(chd), work: None, back: None, first: None, other: None, tracks, lead_out: lba, hd_track, helper: None })
    }

    /// Whether this CHD still needs the caller's work pieces.
    pub fn needs_chd_work(&self) -> bool {
        self.chd.is_some() && self.work.is_none()
    }

    /// Lend the same pieces for all reads until they are reclaimed.
    pub fn lend_chd_work(&mut self, work: ChdWork) {
        if let Some(chd) = &mut self.chd {
            chd.invalidate_cache();
        }
        self.work = Some(work);
    }

    /// [`DiscImage::lend_chd_work`]; the image hands the pieces to `back` when it is dropped.
    #[allow(dead_code)]
    pub fn lend_chd_work_until_drop(&mut self, work: ChdWork, back: fn(ChdWork)) {
        self.lend_chd_work(work);
        self.back = Some(back);
    }

    /// Reclaim the pieces before reusing them elsewhere.
    #[allow(dead_code)]
    pub fn take_chd_work(&mut self) -> Option<ChdWork> {
        if let Some(chd) = &mut self.chd {
            chd.invalidate_cache();
        }
        self.work.take()
    }

    pub fn log(&self) {
        log::info!("Disc: {} tracks, lead-out at {}", self.tracks.len(), self.lead_out);
        for t in &self.tracks {
            log::info!(
                "  track {:2} {}: {}-{}, index 1 at {}, file {} ({}) from sector {}",
                t.number,
                if t.audio { "audio" } else { "data " },
                t.start,
                t.end,
                t.index1,
                t.file,
                if self.files[t.file].cooked { "2048-byte sectors" } else { "raw" },
                t.file_sector,
            );
        }
        if self.chd.is_some() {
            log::info!("  CHD work space in pieces of {:?} bytes", self.work.as_ref().map(|w| w.each_ref().map(|p| p.len() * 4)));
        }
    }

    /// The table of contents, as the core gets it (little-endian words):
    ///
    /// | Word | Content |
    /// | --- | --- |
    /// | 0 | number of tracks (bits 7-0), the same in BCD (bits 15-8) |
    /// | 1 | lead-out LBA |
    /// | 2 | lead-out position, BCD `0x00MMSSFF` |
    /// | 3 | 0 |
    /// | 4 + 4n | track n+1: first LBA (its pregap, if any) |
    /// | 5 + 4n | last LBA |
    /// | 6 + 4n | index 1 LBA |
    /// | 7 + 4n | index 1 position, BCD `0x00MMSSFF`; bit 31: audio track |
    /// The lead-out's absolute LBA (the sector after the last track).
    pub fn lead_out(&self) -> u32 {
        self.lead_out
    }

    pub fn toc(&self) -> Vec<u8> {
        let count = self.tracks.len() as u32;
        let mut words = vec![
            count | (((count / 10) << 12) | ((count % 10) << 8)),
            self.lead_out,
            msf_bcd(self.lead_out),
            0,
        ];
        for t in &self.tracks {
            words.extend_from_slice(&[
                t.start,
                t.end,
                t.index1,
                msf_bcd(t.index1) | ((t.audio as u32) << 31),
            ]);
        }
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    /// Dreamcast information block and single flat-file mapping, little-endian words.
    /// TOC/session records themselves contain a control byte and a big-endian 24-bit FAD.
    pub fn gdrom_table(&self) -> Vec<u8> {
        let mut table = vec![0u8; 0x1000];
        let record = |bytes: &mut [u8], control: u8, fad: u32| {
            bytes[0] = control;
            bytes[1..4].copy_from_slice(&fad.to_be_bytes()[1..]);
        };
        let control = |t: &Track| if t.audio { 0x01 } else { 0x41 };
        let high = |t: &Track| self.hd_track.is_some_and(|n| t.number >= n);
        for hd in [false, true] {
            let area: Vec<_> = self.tracks.iter().filter(|t| high(t) == hd).collect();
            let Some(first) = area.first() else { continue };
            let last = area.last().unwrap();
            let base = if hd { 0x200 } else { 0 };
            table[base..base + 408].fill(0xff);
            for t in &area {
                let at = base + (t.number as usize - 1) * 4;
                record(&mut table[at..at + 4], control(t), t.index1);
            }
            table[base + 396..base + 400].copy_from_slice(&[control(first), first.number, 0, 0]);
            table[base + 400..base + 404].copy_from_slice(&[control(last), last.number, 0, 0]);
            record(&mut table[base + 404..base + 408], control(last), last.end + 1);
        }
        let sessions = if self.hd_track.is_some() { 2 } else { 1 };
        table[0x400..0x403].copy_from_slice(&[
            if self.hd_track.is_some() { 0x80 } else { 0x10 }, sessions, sessions + 1,
        ]);
        record(&mut table[0x408..0x40c], sessions, self.lead_out);
        record(&mut table[0x40c..0x410], 1, self.tracks[0].index1);
        if let Some(n) = self.hd_track {
            record(&mut table[0x410..0x414], 2, self.tracks[n as usize - 1].index1);
        }
        // +0x800 is zero: FILE_READ exposes the whole disc starting at LBA 0.
        table[0xffc..].copy_from_slice(&0x4443_0001u32.to_le_bytes());
        table
    }

    /// Transfer bytes at the FILE_READ offset, including silence past lead-out.
    /// Neither this loop nor sector reads allocate Rust heap memory.
    /// Not for a CHD: see [`DiscImage::read_at_with`].
    #[allow(dead_code)]
    pub fn read_at<F>(&mut self, offset: u64, length: usize,
        sector: &mut [u8; SECTOR_SIZE], write: F) -> std::io::Result<()>
    where F: FnMut(usize, &[u8]) -> std::io::Result<()> {
        self.read_at_with(offset, length, sector, &mut [], write)
    }

    /// [`DiscImage::read_at`] with `spare`, [`CHD_SPARE`] bytes of word-aligned
    /// space a CHD needs for the call (its compressed hunk).
    pub fn read_at_with<F>(&mut self, offset: u64, length: usize,
        sector: &mut [u8; SECTOR_SIZE], spare: &mut [u8], mut write: F) -> std::io::Result<()>
    where F: FnMut(usize, &[u8]) -> std::io::Result<()> {
        if offset.checked_add(length as u64).is_none() {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        // A CHD read of more than a hunk: a helper thread prepares the next hunk while this one
        // sends the current hunk's sectors (GB-423). Without the thread (no memory for its stack)
        // the read goes on as before.
        if self.chd.is_none() || self.work.is_none() || length <= AHEAD_FROM
            || !CHD_HELPER.load(std::sync::atomic::Ordering::Relaxed) {
            return self.read_loop(offset, length, sector, spare, &mut write, None);
        }
        let helper = self.helper.get_or_insert_with(Helper::start);
        let Some(ahead) = helper.as_ref().map(|h| h.ahead.clone()) else {
            super::chd::PROBE_US[10].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return self.read_loop(offset, length, sector, spare, &mut write, None);
        };
        let result = self.read_loop(offset, length, sector, spare, &mut write, Some(&ahead));
        if let (Some(chd), Some(work)) = (&mut self.chd, &mut self.work) {
            chd.ahead_finish(&mut work.each_mut().map(|w| &mut **w), &ahead);
        }
        result
    }

    fn read_loop(&mut self, offset: u64, length: usize, sector: &mut [u8; SECTOR_SIZE], spare: &mut [u8],
        write: &mut dyn FnMut(usize, &[u8]) -> std::io::Result<()>, ahead: Option<&super::chd::Ahead>) -> std::io::Result<()> {
        let mut transferred = 0;
        while transferred < length {
            let pos = offset + transferred as u64;
            let lba = FIRST_LBA as u64 + pos / SECTOR_SIZE as u64;
            let within = (pos % SECTOR_SIZE as u64) as usize;
            let n = (SECTOR_SIZE - within).min(length - transferred);
            if lba > u32::MAX as u64 {
                sector.fill(0);
            } else {
                let more = (length - transferred - n).div_ceil(SECTOR_SIZE) as u32;
                self.read_sector_ahead(lba as u32, sector, spare, more, ahead)?;
            }
            write(transferred, &sector[within..within + n])?;
            transferred += n;
        }
        Ok(())
    }

    /// Read the sector at absolute LBA `lba` (raw: from a 2048-byte-sector
    /// file, made up around its user data).
    /// Not for a CHD: see [`DiscImage::read_sector_with`].
    #[allow(dead_code)]
    pub fn read_sector(&mut self, lba: u32, buffer: &mut [u8; SECTOR_SIZE]) -> std::io::Result<()> {
        self.read_sector_with(lba, buffer, &mut [])
    }

    /// [`DiscImage::read_sector`] with the `spare` of [`DiscImage::read_at_with`].
    pub fn read_sector_with(&mut self, lba: u32, buffer: &mut [u8; SECTOR_SIZE], spare: &mut [u8]) -> std::io::Result<()> {
        self.read_sector_ahead(lba, buffer, spare, 0, None)
    }

    /// [`DiscImage::read_sector_with`] in a call that reads `more` sectors after this one, with
    /// the call's helper thread, if it has one ([`super::chd::Chd::read_frame_ahead`]).
    fn read_sector_ahead(&mut self, lba: u32, buffer: &mut [u8; SECTOR_SIZE], spare: &mut [u8],
        more: u32, ahead: Option<&super::chd::Ahead>) -> std::io::Result<()> {
        let track = self.tracks.iter().find(|t| lba >= t.start && lba <= t.end);
        let Some(track) = track.filter(|t| lba >= t.data_start && t.data_end.map_or(true, |end| lba <= end)) else {
            buffer.fill(0);
            return Ok(());
        };
        let sector = track.file_sector + (lba - track.data_start) as u64;
        let index = track.file;
        let cooked = self.files[index].cooked;
        if let Some(chd) = &mut self.chd {
            let work = self.work.as_mut().ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "CHD work pieces have not been lent")
            })?;
            chd.read_frame_ahead(sector as u32, more, buffer, spare, &mut work.each_mut().map(|w| &mut **w), ahead)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
            if cooked {
                buffer.copy_within(0..COOKED_SIZE, 16);
                mode1_frame(lba, buffer);
            } else if track.audio {
                // CHDs keep CD-DA samples big-endian.
                for pair in buffer.chunks_exact_mut(2) {
                    pair.swap(0, 1);
                }
            }
            return Ok(());
        }
        let file = self.file(index)?;
        if cooked {
            file.seek(SeekFrom::Start(sector * COOKED_SIZE as u64))?;
            file.read_exact(&mut buffer[16..16 + COOKED_SIZE])?;
            mode1_frame(lba, buffer);
            Ok(())
        } else {
            file.seek(SeekFrom::Start(sector * SECTOR_SIZE as u64))?;
            file.read_exact(buffer)
        }
    }

    /// File `index`, opened if it is not open yet: the first file stays
    /// open, and any other replaces the one opened before it.
    fn file(&mut self, index: usize) -> std::io::Result<&mut File> {
        let open = |image: &ImageFile| {
            let start = Instant::now();
            let file = image.open()?;
            log::info!("Disc: opened file {index} in {} ms", start.elapsed().as_millis());
            Ok::<_, std::io::Error>(file)
        };
        if index == 0 {
            if self.first.is_none() {
                self.first = Some(open(&self.files[0])?);
            }
            return Ok(self.first.as_mut().unwrap());
        }
        if self.other.as_ref().map(|(i, _)| *i) != Some(index) {
            // Closed first, to free its handle for the next.
            self.other = None;
            self.other = Some((index, open(&self.files[index])?));
        }
        Ok(&mut self.other.as_mut().unwrap().1)
    }
}
