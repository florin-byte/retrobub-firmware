//! GB-348: reading the games index of the SD card (`/games/index.rbg`, `thumbs.rbt`,
//! `recent.txt`; the format is in docs/rev2/GAMES_INDEX.md).
//!
//! The index is written on a computer and may hold thousands of games. Nothing here reads more of
//! it than it is asked for: the header and the consoles' tags when it is opened, then the records
//! of the rows on screen and one picture. It works on anything that can be read and sought, so the
//! tests and the host harness use it as the console does.

use std::io::{self, Read, Seek, SeekFrom};

/// The folder of the index on the card, and its files.
pub const DIR: &str = "games";
pub const INDEX: &str = "index.rbg";
pub const THUMBS: &str = "thumbs.rbt";
pub const RECENT: &str = "recent.txt";
/// GB-392: the games marked with X.
pub const FAVORITES: &str = "favorites.txt";
/// Characters available on the games search keyboard.
pub const SEARCH_KEYS: &[u8; 37] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 ";

/// The form used to compare a game title and search text.
pub fn search_fold(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    fold_into(text, &mut folded);
    folded
}

fn fold_into(text: &str, folded: &mut String) {
    folded.clear();
    for ch in text.chars() {
        let normalized = if ch.is_ascii_lowercase() {
            ch.to_ascii_uppercase()
        } else if ch.is_ascii_uppercase() || ch.is_ascii_digit() {
            ch
        } else {
            ' '
        };
        if normalized == ' ' {
            if !folded.is_empty() && !folded.ends_with(' ') {
                folded.push(' ');
            }
        } else {
            folded.push(normalized);
        }
    }
}

/// GB-394: what a search of the titles found.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Found {
    /// The matching games, in index order, up to the requested limit.
    pub games: Vec<u32>,
    /// How many games match, including those not stored in `games`.
    pub count: u32,
    /// Bit i: the character `SEARCH_KEYS[i]` follows the text in a matching title.
    pub next: u64,
}

/// GB-435: the games the lists, genres and folders are made of: as many as the card page and the
/// script put in an index. (An index made before they had a limit may hold more.)
pub const VISITED_MAX: u32 = 8192;

/// No picture.
pub const NO_THUMB: u32 = u32::MAX;
/// The games played last that are kept.
pub const RECENT_MAX: usize = 10;
/// The maximum number of matching games kept while searching.
pub const SEARCH_MAX: usize = 3072;

const MAX_CORES: usize = 64;
/// The most a header, an entry of the table of cores or a record may take, and the most games.
const MAX_HEADER: u32 = 4096;
const MAX_ENTRY: u32 = 256;
pub const MAX_GAMES: u32 = 100_000;
/// `recent.txt` is ten short lines: more than this is not read.
pub const RECENT_BYTES: u64 = 8 * 1024;
pub const FAVORITES_MAX: usize = 200;
pub const FAVORITES_BYTES: u64 = 64 * 1024;
/// A list line longer than this is ignored.
pub const LIST_LINE_MAX: usize = 512;
const TITLE: usize = 64;
const MAX_SIDE: usize = 128;

fn bad(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// The text of a field padded with zero bytes.
fn text(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

/// A game of the index.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Game {
    pub title: String,
    /// Its core in the table of cores.
    pub core: u8,
    /// Low and high nibbles: the first and second genre, or zero.
    pub genres: u8,
    /// One of the Arcade Classics.
    pub arcade: bool,
    /// Its picture in `thumbs.rbt`, or `NO_THUMB`.
    pub thumb: u32,
    path_at: u32,
    path_len: u16,
}

impl Game {
    /// In the place of a record that could not be read.
    pub fn unreadable() -> Self {
        Game { title: "?".to_string(), core: u8::MAX, genres: 0, arcade: false, thumb: NO_THUMB, path_at: 0, path_len: 0 }
    }
}

pub struct Index<R> {
    file: R,
    header: u32,
    core_size: u32,
    record: u32,
    games: u32,
    pool_at: u32,
    pool_len: u32,
    letters: [u32; 26],
    /// The consoles' tags, in the order of the table of cores.
    tags: Vec<[u8; 4]>,
    /// GB-390: the lists of the consoles' games (length 0: an index without them).
    lists_at: u32,
    lists_len: u32,
}

/// GB-390: the games of one console, as the index lists them: `count` places in the index, in
/// its order, and for 'A'..'Z' the first of them at or after that letter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleList {
    pub core: u8,
    pub count: u32,
    pub letters: [u32; 26],
    /// Where the list is in the file.
    at: u64,
}

/// The size of a console's entry in the lists.
const LIST_ENTRY: u32 = 8 + 26 * 4;

impl<R: Read + Seek> Index<R> {
    pub fn open(mut file: R) -> io::Result<Self> {
        let mut h = [0u8; 128];
        file.seek(SeekFrom::Start(0))?;
        file.read_exact(&mut h)?;
        if &h[0..4] != b"RBG1" {
            return Err(bad("not a games index"));
        }
        let header = u16_at(&h, 4) as u32;
        let core_size = u16_at(&h, 6) as u32;
        let record = u16_at(&h, 8) as u32;
        let cores = u16_at(&h, 10) as usize;
        if header < 128 || core_size < 40 || record < 80 || cores > MAX_CORES {
            return Err(bad("games index: sizes"));
        }
        // GB-374: the card is not to be trusted. Sizes a reader of this version has no use for,
        // more games than a list can hold, or tables that end past the file: not an index.
        let (games, pool_at, pool_len) = (u32_at(&h, 12), u32_at(&h, 16), u32_at(&h, 20));
        let length = file.seek(SeekFrom::End(0))?;
        let records_end = header as u64 + cores as u64 * core_size as u64 + games as u64 * record as u64;
        if header > MAX_HEADER
            || core_size > MAX_ENTRY
            || record > MAX_ENTRY
            || games > MAX_GAMES
            || records_end > pool_at as u64
            || pool_at as u64 + pool_len as u64 > length
        {
            return Err(bad("games index: sizes"));
        }
        let mut letters = [0u32; 26];
        for (i, letter) in letters.iter_mut().enumerate() {
            *letter = u32_at(&h, 24 + 4 * i);
        }
        // GB-390: a header of 136 bytes or more names the lists of the consoles' games, after
        // the paths. Lists that do not fit in the file are as none.
        let (mut lists_at, mut lists_len) = (0, 0);
        if header >= 136 {
            let mut more = [0u8; 8];
            file.seek(SeekFrom::Start(128))?;
            file.read_exact(&mut more)?;
            (lists_at, lists_len) = (u32_at(&more, 0), u32_at(&more, 4));
            let fits = lists_at as u64 >= pool_at as u64 + pool_len as u64
                && lists_at as u64 + lists_len as u64 <= length
                && lists_len as u64 >= cores as u64 * LIST_ENTRY as u64;
            if !fits {
                (lists_at, lists_len) = (0, 0);
            }
        }
        let mut tags = Vec::with_capacity(cores);
        let mut entry = [0u8; 40];
        for i in 0..cores as u32 {
            file.seek(SeekFrom::Start((header + i * core_size) as u64))?;
            file.read_exact(&mut entry)?;
            let mut tag = [0u8; 4];
            tag.copy_from_slice(&entry[32..36]);
            tags.push(tag);
        }
        Ok(Index {
            file,
            header,
            core_size,
            record,
            games,
            pool_at,
            pool_len,
            letters,
            tags,
            lists_at,
            lists_len,
        })
    }

    /// The entries of the table with this core id (two for the Game Boy: GB and GBC).
    pub fn cores_of(&mut self, id: &str) -> io::Result<Vec<u8>> {
        let mut cores = Vec::new();
        for core in 0..self.tags.len() as u8 {
            if self.core_id(core)? == id {
                cores.push(core);
            }
        }
        Ok(cores)
    }

    /// GB-390: the list of a console's games (those of every entry with the same core id).
    /// None: the index has no lists.
    pub fn console(&mut self, core: u8) -> io::Result<Option<ConsoleList>> {
        if self.lists_len == 0 || core as usize >= self.tags.len() {
            return Ok(None);
        }
        let mut e = [0u8; LIST_ENTRY as usize];
        self.file.seek(SeekFrom::Start(self.lists_at as u64 + core as u64 * LIST_ENTRY as u64))?;
        self.file.read_exact(&mut e)?;
        let (count, at) = (u32_at(&e, 0), u32_at(&e, 4));
        if count > self.games || at as u64 + count as u64 * 4 > self.lists_len as u64 {
            return Err(bad("games index: console list"));
        }
        let mut letters = [0u32; 26];
        for (i, letter) in letters.iter_mut().enumerate() {
            *letter = u32_at(&e, 8 + 4 * i).min(count);
        }
        Ok(Some(ConsoleList { core, count, letters, at: self.lists_at as u64 + at as u64 }))
    }

    /// The place in the index of game number `position` of a console's list.
    pub fn listed(&mut self, list: &ConsoleList, position: u32) -> io::Result<u32> {
        if position >= list.count {
            return Err(bad("games index: no such game"));
        }
        let mut b = [0u8; 4];
        self.file.seek(SeekFrom::Start(list.at + position as u64 * 4))?;
        self.file.read_exact(&mut b)?;
        let game = u32::from_le_bytes(b);
        if game >= self.games {
            return Err(bad("games index: console list"));
        }
        Ok(game)
    }

    /// How many games the index has.
    pub fn count(&self) -> u32 {
        self.games
    }

    /// For 'A'..'Z': the first game at or after that letter.
    pub fn letters(&self) -> &[u32; 26] {
        &self.letters
    }

    pub fn tags(&self) -> &[[u8; 4]] {
        &self.tags
    }

    fn records_at(&self) -> u64 {
        self.header as u64 + self.tags.len() as u64 * self.core_size as u64
    }

    fn parse(r: &[u8]) -> Game {
        Game {
            title: text(&r[..TITLE]),
            path_at: u32_at(r, 64),
            path_len: u16_at(r, 68),
            core: r[70],
            genres: r[71],
            arcade: r[76] & 1 != 0,
            thumb: u32_at(r, 72),
        }
    }

    /// The game at `index`.
    pub fn game(&mut self, index: u32) -> io::Result<Game> {
        if index >= self.games {
            return Err(bad("games index: no such game"));
        }
        let mut r = [0u8; 80];
        self.file.seek(SeekFrom::Start(self.records_at() + index as u64 * self.record as u64))?;
        self.file.read_exact(&mut r)?;
        Ok(Self::parse(&r))
    }

    /// GB-435: go through all the games in their order; with `paths`, each with the path of its
    /// file (without, or when it has none that can be read: an empty one). The card is read a few
    /// kilobytes at a time: the paths lie in the order of the games, so that they too are read
    /// once from one end to the other.
    pub fn visit(&mut self, paths: bool, mut visit: impl FnMut(u16, &Game, &str) -> io::Result<()>) -> io::Result<()> {
        const BATCH: u32 = 32;
        const WINDOW: u32 = 4096;
        let mut records = vec![0; (BATCH * self.record) as usize];
        let mut window = vec![0; if paths { WINDOW as usize } else { 0 }];
        // The part of the paths in `window`.
        let (mut at, mut len) = (0u32, 0u32);
        let mut first = 0;
        let count = self.games.min(VISITED_MAX);
        while first < count {
            let n = BATCH.min(count - first);
            self.file.seek(SeekFrom::Start(self.records_at() + first as u64 * self.record as u64))?;
            self.file.read_exact(&mut records[..(n * self.record) as usize])?;
            for i in 0..n {
                let game = Self::parse(&records[(i * self.record) as usize..]);
                let need = game.path_len as u32;
                let left = self.pool_len.saturating_sub(game.path_at);
                if !paths || need == 0 || need > 255 || need > left {
                    visit((first + i) as u16, &game, "")?;
                    continue;
                }
                if game.path_at < at || game.path_at + need > at + len {
                    (at, len) = (game.path_at, left.min(WINDOW));
                    self.file.seek(SeekFrom::Start(self.pool_at as u64 + at as u64))?;
                    self.file.read_exact(&mut window[..len as usize])?;
                }
                let from = (game.path_at - at) as usize;
                visit((first + i) as u16, &game, std::str::from_utf8(&window[from..from + need as usize]).unwrap_or(""))?;
            }
            first += n;
        }
        Ok(())
    }

    /// The path of a game's file, from the root of the card.
    pub fn path(&mut self, game: &Game) -> io::Result<String> {
        let (at, len) = (game.path_at, game.path_len as u32);
        if len == 0 || len > 255 || at.checked_add(len).is_none_or(|end| end > self.pool_len) {
            return Err(bad("games index: path"));
        }
        let mut b = vec![0u8; len as usize];
        self.file.seek(SeekFrom::Start(self.pool_at as u64 + at as u64))?;
        self.file.read_exact(&mut b)?;
        String::from_utf8(b).map_err(|_| bad("games index: path"))
    }

    /// The id of a core of the table ("Retro-Bub.Saturn").
    pub fn core_id(&mut self, core: u8) -> io::Result<String> {
        if core as usize >= self.tags.len() {
            return Err(bad("games index: core"));
        }
        let mut b = [0u8; 32];
        self.file.seek(SeekFrom::Start(self.header as u64 + core as u64 * self.core_size as u64))?;
        self.file.read_exact(&mut b)?;
        Ok(text(&b))
    }

    /// The game whose file is `path`: all records are looked at, a few at a time. For the list of
    /// the games played last, after the index was written anew.
    pub fn find(&mut self, path: &str) -> io::Result<Option<u32>> {
        Ok(self.find_all(&[path])?[0])
    }

    /// GB-392: as `find`, for several files in one pass over the records.
    pub fn find_all(&mut self, paths: &[&str]) -> io::Result<Vec<Option<u32>>> {
        const BATCH: u32 = 16;
        let mut found = vec![None; paths.len()];
        let mut left = paths.len();
        let mut buf = vec![0u8; (BATCH * self.record) as usize];
        let mut first = 0;
        while first < self.games && left > 0 {
            let n = BATCH.min(self.games - first);
            let bytes = &mut buf[..(n * self.record) as usize];
            self.file.seek(SeekFrom::Start(self.records_at() + first as u64 * self.record as u64))?;
            self.file.read_exact(bytes)?;
            let same: Vec<(u32, Game)> = (0..n)
                .map(|i| (first + i, Self::parse(&bytes[(i * self.record) as usize..])))
                .filter(|(_, g)| paths.iter().zip(&found).any(|(p, f)| f.is_none() && g.path_len as usize == p.len()))
                .collect();
            for (index, game) in same {
                let path = match self.path(&game) {
                    Ok(path) => path,
                    // A damaged record is no game of a list; a card that does not read says nothing.
                    Err(e) if e.kind() == io::ErrorKind::InvalidData => continue,
                    Err(e) => return Err(e),
                };
                if let Some(at) = paths.iter().zip(&found).position(|(p, f)| f.is_none() && *p == path) {
                    found[at] = Some(index);
                    left -= 1;
                }
            }
            first += n;
        }
        Ok(found)
    }

    /// GB-394: find titles containing `text` and the characters that may follow it. The titles
    /// in which the text begins a word come first ("MAR": "Mario Kart" before "Nightmare"), each
    /// group in the order of the index.
    ///
    /// GB-435: `among`: only these games are looked through (places in the index, in its order).
    pub fn search(&mut self, text: &str, cores: Option<&[u8]>, among: Option<&[u16]>, most: usize) -> io::Result<Found> {
        // All the records are read at every key: in few reads.
        const BATCH: u32 = 64;
        let mut found = Found::default();
        let mut buf = vec![0u8; (BATCH * self.record) as usize];
        let mut folded = String::new();
        // The games that have the text inside a word only.
        let mut inside = Vec::new();
        let mut first = 0;
        while first < self.games {
            let n = BATCH.min(self.games - first);
            let bytes = &mut buf[..(n * self.record) as usize];
            self.file.seek(SeekFrom::Start(self.records_at() + first as u64 * self.record as u64))?;
            self.file.read_exact(bytes)?;
            for i in 0..n {
                let game = Self::parse(&bytes[(i * self.record) as usize..]);
                if cores.is_some_and(|allowed| !allowed.contains(&game.core)) {
                    continue;
                }
                if among.is_some_and(|games| u16::try_from(first + i).map_or(true, |at| games.binary_search(&at).is_err())) {
                    continue;
                }
                fold_into(&game.title, &mut folded);
                folded.truncate(folded.trim_end().len());
                if !folded.contains(text) {
                    continue;
                }
                found.count += 1;
                let begins = folded.match_indices(text).any(|(at, _)| at == 0 || folded.as_bytes()[at - 1] == b' ');
                if begins {
                    if found.games.len() < most {
                        found.games.push(first + i);
                    }
                } else if inside.len() < most {
                    inside.push(first + i);
                }
                if text.is_empty() {
                    for &ch in folded.as_bytes() {
                        if ch != b' ' {
                            if let Some(at) = SEARCH_KEYS.iter().position(|&key| key == ch) {
                                found.next |= 1u64 << at;
                            }
                        }
                    }
                } else {
                    let mut from = 0;
                    while let Some(at) = folded[from..].find(text) {
                        let end = from + at + text.len();
                        // A space too: the text never ends with one here when it does (a title
                        // has no two spaces in a row), nor does a title end with one.
                        if let Some(&ch) = folded.as_bytes().get(end) {
                            if let Some(key) = SEARCH_KEYS.iter().position(|&key| key == ch) {
                                found.next |= 1u64 << key;
                            }
                        }
                        from += at + 1;
                        if from >= folded.len() {
                            break;
                        }
                    }
                }
            }
            first += n;
        }
        inside.truncate(most - found.games.len().min(most));
        found.games.append(&mut inside);
        Ok(found)
    }
}

/// The pictures of the games.
pub struct Thumbs<R> {
    file: R,
    pub w: usize,
    pub h: usize,
    count: u32,
}

impl<R: Read + Seek> Thumbs<R> {
    pub fn open(mut file: R) -> io::Result<Self> {
        let mut h = [0u8; 16];
        file.seek(SeekFrom::Start(0))?;
        file.read_exact(&mut h)?;
        let (w, ht) = (u16_at(&h, 4) as usize, u16_at(&h, 6) as usize);
        if &h[0..4] != b"RBT1" || w == 0 || ht == 0 || w > MAX_SIDE || ht > MAX_SIDE {
            return Err(bad("not a pictures file"));
        }
        Ok(Thumbs { file, w, h: ht, count: u32_at(&h, 8) })
    }

    /// Picture `index`, as `w * h` pixels of ARGB1555 from the top left.
    pub fn read(&mut self, index: u32, into: &mut Vec<u16>) -> io::Result<()> {
        if index >= self.count {
            return Err(bad("pictures: no such picture"));
        }
        let size = self.w * self.h;
        into.clear();
        into.reserve_exact(size);
        self.file.seek(SeekFrom::Start(16 + index as u64 * size as u64 * 2))?;
        let mut row = [0u8; 2 * MAX_SIDE];
        for _ in 0..self.h {
            let row = &mut row[..2 * self.w];
            self.file.read_exact(row)?;
            into.extend(row.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])));
        }
        Ok(())
    }
}

/// A picture of its own (`RBI1`, a console for the list of cores): width, height, pixels.
pub fn read_picture<R: Read>(mut file: R, max_w: usize, max_h: usize) -> io::Result<(usize, usize, Vec<u16>)> {
    let mut h = [0u8; 8];
    file.read_exact(&mut h)?;
    let (w, ht) = (u16_at(&h, 4) as usize, u16_at(&h, 6) as usize);
    if &h[0..4] != b"RBI1" || w == 0 || ht == 0 || w > max_w || ht > max_h {
        return Err(bad("not a picture"));
    }
    let mut bytes = vec![0u8; 2 * w];
    let mut px = Vec::new();
    px.reserve_exact(w * ht);
    for _ in 0..ht {
        file.read_exact(&mut bytes)?;
        px.extend(bytes.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])));
    }
    Ok((w, ht, px))
}

/// As `read_picture`, into memory the caller already has: nothing is asked for. `zoom`: 1, or keep
/// only every `zoom`-th pixel of every `zoom`-th line. The size of what was kept; an error when it
/// does not fit in the capacity of `px`.
pub fn read_picture_into<R: Read>(mut file: R, max_w: usize, max_h: usize, zoom: usize, px: &mut Vec<u16>) -> io::Result<(usize, usize)> {
    let mut h = [0u8; 8];
    file.read_exact(&mut h)?;
    let (w, ht) = (u16_at(&h, 4) as usize, u16_at(&h, 6) as usize);
    let mut line = [0u8; 2 * 192];
    if &h[0..4] != b"RBI1" || w == 0 || ht == 0 || w > max_w || ht > max_h || 2 * w > line.len() || zoom == 0 {
        return Err(bad("not a picture"));
    }
    let (kept_w, kept_h) = (w.div_ceil(zoom), ht.div_ceil(zoom));
    if kept_w * kept_h > px.capacity() {
        return Err(bad("picture too large"));
    }
    px.clear();
    for y in 0..ht {
        file.read_exact(&mut line[..2 * w])?;
        if y % zoom == 0 {
            px.extend(line[..2 * w].chunks_exact(2).step_by(zoom).map(|p| u16::from_le_bytes([p[0], p[1]])));
        }
    }
    Ok((kept_w, kept_h))
}

/// The red, green and blue of an ARGB1555 pixel, or None for a transparent one.
pub fn rgb(pixel: u16) -> Option<[u8; 3]> {
    let wide = |v: u16| ((v & 31) as u8) << 3 | ((v & 31) as u8) >> 2;
    (pixel & 0x8000 != 0).then(|| [wide(pixel >> 10), wide(pixel >> 5), wide(pixel)])
}

/// The lines of `recent.txt`: the game's place in the index when the line was written, and its path.
pub fn recent_parse(text: &str) -> Vec<(u32, String)> {
    list_parse(text, RECENT_MAX)
}

/// GB-392: `favorites.txt` has the same lines.
pub fn list_parse(text: &str, most: usize) -> Vec<(u32, String)> {
    text.lines()
        .filter_map(|line| {
            let (index, path) = line.split_once('\t')?;
            Some((index.trim().parse().ok()?, path.trim_end_matches('\r').to_string()))
        })
        .filter(|(_, path)| !path.is_empty())
        .take(most)
        .collect()
}

pub fn recent_text(list: &[(u32, String)]) -> String {
    list.iter().map(|(index, path)| format!("{index}\t{path}\n")).collect()
}

/// A game was started: it goes first.
pub fn recent_push(list: &mut Vec<(u32, String)>, index: u32, path: &str) {
    list.retain(|(_, p)| p != path);
    list.insert(0, (index, path.to_string()));
    list.truncate(RECENT_MAX);
}

/// GB-392: a game is a favorite, or not any more. False: the list is as it was (it is full, or
/// the game was not in it).
pub fn favorite_set(list: &mut Vec<(u32, String)>, index: u32, path: &str, on: bool) -> bool {
    let at = list.iter().position(|(_, p)| p == path);
    match (at, on) {
        (None, true) if list.len() < FAVORITES_MAX => list.push((index, path.to_string())),
        (Some(at), false) => drop(list.remove(at)),
        _ => return false,
    }
    true
}

/// Read a bounded text list without buffering the whole file. Long lines are skipped.
pub fn read_list<R: Read>(reader: R, bytes: u64, most: usize) -> io::Result<Vec<(u32, String)>> {
    use std::io::BufRead;
    let mut reader = io::BufReader::with_capacity(LIST_LINE_MAX, reader);
    let mut list = Vec::new();
    let mut line = [0u8; LIST_LINE_MAX];
    let mut used = 0usize;
    let mut long = false;
    let mut read = 0u64;
    while read < bytes && list.len() < most {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            break;
        }
        let n = available.len().min((bytes - read) as usize);
        for &byte in &available[..n] {
            read += 1;
            if byte == b'\n' {
                if !long {
                    let parsed = String::from_utf8_lossy(&line[..used]);
                    list.extend(list_parse(&parsed, 1));
                }
                used = 0;
                long = false;
                if list.len() == most {
                    break;
                }
            } else if !long {
                if used == line.len() {
                    long = true;
                    used = 0;
                } else {
                    line[used] = byte;
                    used += 1;
                }
            }
        }
        reader.consume(n);
    }
    if read <= bytes && used > 0 && !long && list.len() < most {
        let parsed = String::from_utf8_lossy(&line[..used]);
        list.extend(list_parse(&parsed, 1));
    }
    Ok(list)
}

/// GB-435: the lines of `recent.txt` as they stand in this index: a game that has moved is looked
/// for, one that is gone is left out. True: the list has changed and is to be written again. An
/// error: the card could not be read; the list is as it was and its places are not to be used.
pub fn recent_resolve<R: Read + Seek>(index: &mut Index<R>, list: &mut Vec<(u32, String)>) -> io::Result<bool> {
    resolve_list(index, list, false)
}

/// As `recent_resolve`, for the favorites: a game that is gone stays in the list, without a place
/// (`u32::MAX`), and is looked for again the next time.
pub fn favorites_resolve<R: Read + Seek>(index: &mut Index<R>, list: &mut Vec<(u32, String)>) -> io::Result<bool> {
    resolve_list(index, list, true)
}

fn resolve_list<R: Read + Seek>(index: &mut Index<R>, list: &mut Vec<(u32, String)>, keep_missing: bool) -> io::Result<bool> {
    let mut moved = Vec::new();
    for (i, (at, path)) in list.iter().enumerate() {
        let matches = if *at < index.count() {
            match index.game(*at).and_then(|g| index.path(&g)) {
                Ok(current) => current == *path,
                Err(e) if e.kind() == io::ErrorKind::InvalidData => false,
                Err(e) => return Err(e),
            }
        } else {
            false
        };
        if !matches {
            moved.push(i);
        }
    }
    if moved.is_empty() {
        return Ok(false);
    }
    let paths: Vec<&str> = moved.iter().map(|&i| list[i].1.as_str()).collect();
    let found = index.find_all(&paths)?;
    let mut changed = false;
    for (&i, place) in moved.iter().zip(found) {
        match place {
            Some(place) => {
                changed |= list[i].0 != place;
                list[i].0 = place;
            }
            None if keep_missing => {
                changed |= list[i].0 != u32::MAX;
                list[i].0 = u32::MAX;
            }
            None => {
                changed = true;
                list[i].0 = u32::MAX;
            }
        }
    }
    if !keep_missing {
        list.retain(|(at, _)| *at != u32::MAX);
    }
    Ok(changed)
}

/// An index made in memory, for the tests and the host harness: `(title, core, path, thumb)` in
/// the order shown; the letter table is made from the titles as they are.
#[allow(dead_code)]
pub fn build(cores: &[(&str, &str)], games: &[(&str, u8, &str, u32)]) -> Vec<u8> {
    build_with(cores, games, true)
}

/// `lists`: with the lists of the consoles' games (GB-390), or as the index was before them.
#[allow(dead_code)]
pub fn build_with(cores: &[(&str, &str)], games: &[(&str, u8, &str, u32)], lists: bool) -> Vec<u8> {
    let header = if lists { 136 } else { 128 };
    let letter_of = |title: &str| title.bytes().next().filter(|c| c.is_ascii_alphabetic()).map(|c| c.to_ascii_uppercase());
    let mut out = vec![0u8; header];
    out[0..4].copy_from_slice(b"RBG1");
    out[4..6].copy_from_slice(&(header as u16).to_le_bytes());
    out[6..8].copy_from_slice(&40u16.to_le_bytes());
    out[8..10].copy_from_slice(&80u16.to_le_bytes());
    out[10..12].copy_from_slice(&(cores.len() as u16).to_le_bytes());
    out[12..16].copy_from_slice(&(games.len() as u32).to_le_bytes());
    for letter in 0..26u8 {
        let first = games
            .iter()
            .position(|g| g.0.bytes().next().is_some_and(|c| c.to_ascii_uppercase() >= b'A' + letter && c.is_ascii_alphabetic()))
            .unwrap_or(games.len()) as u32;
        let at = 24 + 4 * letter as usize;
        out[at..at + 4].copy_from_slice(&first.to_le_bytes());
    }
    for (id, tag) in cores {
        let mut entry = [0u8; 40];
        entry[..id.len()].copy_from_slice(id.as_bytes());
        entry[32..32 + tag.len()].copy_from_slice(tag.as_bytes());
        out.extend_from_slice(&entry);
    }
    let mut pool = Vec::new();
    for (title, core, path, thumb) in games {
        let mut r = [0u8; 80];
        r[..title.len().min(63)].copy_from_slice(&title.as_bytes()[..title.len().min(63)]);
        r[64..68].copy_from_slice(&(pool.len() as u32).to_le_bytes());
        r[68..70].copy_from_slice(&(path.len() as u16).to_le_bytes());
        r[70] = *core;
        r[72..76].copy_from_slice(&thumb.to_le_bytes());
        pool.extend_from_slice(path.as_bytes());
        out.extend_from_slice(&r);
    }
    let pool_at = out.len() as u32;
    out[16..20].copy_from_slice(&pool_at.to_le_bytes());
    out[20..24].copy_from_slice(&(pool.len() as u32).to_le_bytes());
    out.extend_from_slice(&pool);
    if lists {
        let lists_at = out.len();
        let mut entries = Vec::new();
        let mut numbers = Vec::new();
        for core in 0..cores.len() as u8 {
            // Two entries of one core (Game Boy and Game Boy Color) list the games of both.
            let own: Vec<u32> = (0..games.len() as u32).filter(|&g| cores[games[g as usize].1 as usize].0 == cores[core as usize].0).collect();
            entries.extend_from_slice(&(own.len() as u32).to_le_bytes());
            entries.extend_from_slice(&((cores.len() * LIST_ENTRY as usize + numbers.len()) as u32).to_le_bytes());
            for letter in 0..26u8 {
                let first = own
                    .iter()
                    .position(|&g| letter_of(games[g as usize].0).is_some_and(|c| c >= b'A' + letter))
                    .unwrap_or(own.len()) as u32;
                entries.extend_from_slice(&first.to_le_bytes());
            }
            own.iter().for_each(|g| numbers.extend_from_slice(&g.to_le_bytes()));
        }
        out.extend_from_slice(&entries);
        out.extend_from_slice(&numbers);
        out[128..132].copy_from_slice(&(lists_at as u32).to_le_bytes());
        let lists_len = (out.len() - lists_at) as u32;
        out[132..136].copy_from_slice(&lists_len.to_le_bytes());
    }
    out
}

/// A pictures file made in memory: every picture one color.
#[allow(dead_code)]
pub fn build_thumbs(w: u16, h: u16, colors: &[u16]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"RBT1");
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    out.extend_from_slice(&(colors.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for color in colors {
        for _ in 0..w as usize * h as usize {
            out.extend_from_slice(&color.to_le_bytes());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    struct FailRead {
        cursor: Cursor<Vec<u8>>,
        calls: usize,
        fail_at: usize,
    }

    impl Read for FailRead {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            self.calls += 1;
            if self.calls == self.fail_at {
                return Err(io::Error::other("injected read error"));
            }
            self.cursor.read(out)
        }
    }

    impl Seek for FailRead {
        fn seek(&mut self, at: SeekFrom) -> io::Result<u64> {
            self.cursor.seek(at)
        }
    }

    const CORES: [(&str, &str); 2] = [("Game-Bub.GBA", "GBA"), ("Retro-Bub.Saturn", "SAT")];

    fn sample() -> Vec<u8> {
        build(
            &CORES,
            &[
                ("1942", 0, "roms/gba/1942.gba", NO_THUMB),
                ("Advance Wars", 0, "roms/gba/Advance Wars (USA).gba", 0),
                ("Nights", 1, "saturn/Nights/Nights.cue", 1),
                ("Zelda", 0, "roms/gba/Zelda.gba", NO_THUMB),
            ],
        )
    }

    fn search_sample() -> Vec<u8> {
        build(
            &CORES,
            &[
                ("Super Mario World", 0, "a", NO_THUMB),
                ("Mario Kart", 0, "b", NO_THUMB),
                ("Metroid", 1, "c", NO_THUMB),
                ("Super M", 1, "d", NO_THUMB),
                ("MAR", 0, "e", NO_THUMB),
            ],
        )
    }

    #[test]
    fn search_folds_ascii_and_collapses_separators() {
        assert_eq!(search_fold("Pokemon - Emerald?"), "POKEMON EMERALD ");
        assert_eq!(search_fold("  Super   42 "), "SUPER 42 ");
        assert_eq!(search_fold(""), "");
    }

    #[test]
    fn searches_titles_and_reports_following_keys() {
        let mut index = Index::open(Cursor::new(search_sample())).unwrap();
        let empty = index.search("", None, None, usize::MAX).unwrap();
        assert_eq!(empty.games, [0, 1, 2, 3, 4]);
        assert_eq!(empty.count, 5);
        let expected = [b'I', b'M', b'W', b'K', b'E', b'T', b'R', b'O', b'D', b'S', b'U', b'P', b'A', b'L', b' '];
        let expected_mask = expected.iter().fold(0u64, |mask, ch| {
            SEARCH_KEYS.iter().position(|key| key == ch).map_or(mask, |at| mask | (1 << at))
        });
        assert_eq!(empty.next, expected_mask & !(1u64 << 36));

        let mar = index.search("MAR", None, None, 10).unwrap();
        assert_eq!(mar.games, [0, 1, 4]);
        assert_eq!(mar.count, 3);
        assert_eq!(mar.next, 1u64 << SEARCH_KEYS.iter().position(|&key| key == b'I').unwrap());

        let filtered = index.search("MAR", Some(&[1]), None, 10).unwrap();
        assert_eq!((filtered.games, filtered.count, filtered.next), (vec![], 0, 0));
        let limited = index.search("MAR", Some(&[0]), None, 1).unwrap();
        assert_eq!(limited.games, [0]);
        assert_eq!(limited.count, 3);
        assert_eq!(index.search("NO MATCH", None, None, 10).unwrap(), Found::default());

        let with_space = index.search("SUPER M", None, None, 10).unwrap();
        assert_eq!(with_space.games, [0, 3]);
        assert_eq!(with_space.count, 2);
        assert_eq!(with_space.next, 1u64 << SEARCH_KEYS.iter().position(|&key| key == b'A').unwrap());

        // The titles in which the text begins a word come first.
        let words = build(&CORES, &[("Nightmare", 0, "a", NO_THUMB), ("Dr. Mario", 0, "b", NO_THUMB), ("Smart", 0, "c", NO_THUMB), ("Mars", 0, "d", NO_THUMB)]);
        let mut words = Index::open(Cursor::new(words)).unwrap();
        assert_eq!(words.search("MAR", None, None, 10).unwrap().games, [1, 3, 0, 2]);
        assert_eq!((words.search("MAR", None, None, 3).unwrap().games, words.search("MAR", None, None, 1).unwrap().games), (vec![1, 3, 0], vec![1]));
        // After a word comes its space.
        assert_eq!(index.search("SUPER", None, None, 10).unwrap().next, 1u64 << 36);
        let trailing_space = index.search("SUPER ", None, None, 10).unwrap();
        assert_eq!(trailing_space.games, [0, 3]);
        assert_eq!(trailing_space.next, 1u64 << SEARCH_KEYS.iter().position(|&key| key == b'M').unwrap());

        let end = index.search("WORLD", Some(&[0]), None, 10).unwrap();
        assert_eq!(end.games, [0]);
        assert_eq!((end.count, end.next), (1, 0));
    }

    #[test]
    fn search_keeps_the_exact_count_with_a_bounded_result() {
        let paths: Vec<String> = (0..9000).map(|i| format!("g{i}")).collect();
        let games: Vec<(&str, u8, &str, u32)> = paths.iter().map(|p| ("MATCH", 0, p.as_str(), NO_THUMB)).collect();
        let mut index = Index::open(Cursor::new(build(&[("core", "GBA")], &games))).unwrap();
        let found = index.search("MATCH", None, None, SEARCH_MAX).unwrap();
        assert_eq!(found.games.len(), SEARCH_MAX);
        assert_eq!(found.count, 9000);
    }

    #[test]
    fn the_games_of_a_console_are_listed() {
        let mut index = Index::open(Cursor::new(sample())).unwrap();
        assert_eq!((index.cores_of("Retro-Bub.Saturn").unwrap(), index.cores_of("Nobody.None").unwrap()), (vec![1], vec![]));
        let gba = index.console(0).unwrap().unwrap();
        assert_eq!((gba.core, gba.count), (0, 3));
        // "1942" comes before the letters; A is "Advance Wars", B..Z is "Zelda".
        assert_eq!((gba.letters[0], gba.letters[1], gba.letters[25]), (1, 2, 2));
        let games: Vec<u32> = (0..3).map(|i| index.listed(&gba, i).unwrap()).collect();
        assert_eq!(games, [0, 1, 3]);
        assert!(index.listed(&gba, 3).is_err());
        let saturn = index.console(1).unwrap().unwrap();
        assert_eq!((saturn.count, saturn.letters[13], saturn.letters[14]), (1, 0, 1));
        assert_eq!(index.listed(&saturn, 0).unwrap(), 2);
        assert_eq!(index.console(2).unwrap(), None);

        // The Game Boy is in the table twice (GB, GBC): both entries list the games of both.
        let two = build(
            &[("Game-Bub.GB", "GB"), ("Game-Bub.GB", "GBC"), ("Game-Bub.GBA", "GBA")],
            &[("Alpha", 0, "a.gb", NO_THUMB), ("Beta", 2, "b.gba", NO_THUMB), ("Color", 1, "c.gbc", NO_THUMB)],
        );
        let mut index = Index::open(Cursor::new(two)).unwrap();
        assert_eq!(index.cores_of("Game-Bub.GB").unwrap(), [0, 1]);
        for core in [0, 1] {
            let list = index.console(core).unwrap().unwrap();
            assert_eq!((list.count, index.listed(&list, 0).unwrap(), index.listed(&list, 1).unwrap()), (2, 0, 2));
        }

        // An index made before the lists has none; one whose lists run past the file neither.
        let old = build_with(&CORES, &[("Nights", 1, "saturn/Nights.cue", NO_THUMB)], false);
        assert_eq!(Index::open(Cursor::new(old)).unwrap().console(1).unwrap(), None);
        let mut cut = sample();
        cut.truncate(cut.len() - 4);
        assert_eq!(Index::open(Cursor::new(cut)).unwrap().console(0).unwrap(), None);
        // A list that names a game the index does not have is refused.
        let mut wrong = sample();
        let n = wrong.len();
        wrong[n - 4..].copy_from_slice(&9u32.to_le_bytes());
        let mut index = Index::open(Cursor::new(wrong)).unwrap();
        let saturn = index.console(1).unwrap().unwrap();
        assert!(index.listed(&saturn, 0).is_err());
    }

    #[test]
    fn a_header_that_promises_more_than_the_file_holds_is_not_an_index() {
        // GB-374: a damaged card. Each of these was read as an index before: the count went to
        // the list as a negative number, the record size to an allocation of a megabyte.
        let good = sample();
        assert!(Index::open(Cursor::new(good.clone())).is_ok());
        let with = |at: usize, bytes: &[u8]| {
            let mut data = good.clone();
            data[at..at + bytes.len()].copy_from_slice(bytes);
            Index::open(Cursor::new(data)).is_err()
        };
        assert!(with(12, &u32::MAX.to_le_bytes()), "games");
        assert!(with(12, &5u32.to_le_bytes()), "one game more than the file has");
        assert!(with(12, &(MAX_GAMES + 1).to_le_bytes()), "more games than a list holds");
        assert!(with(8, &u16::MAX.to_le_bytes()), "record size");
        assert!(with(6, &u16::MAX.to_le_bytes()), "core entry size");
        assert!(with(4, &u16::MAX.to_le_bytes()), "header size");
        assert!(with(20, &u32::MAX.to_le_bytes()), "path pool past the end");
        // Cut short inside the paths (cut inside the consoles' lists it is an index without them).
        let mut cut = good.clone();
        cut.truncate((u32_at(&good, 16) + u32_at(&good, 20)) as usize - 1);
        assert!(Index::open(Cursor::new(cut)).is_err(), "a file cut short");
    }

    #[test]
    fn the_header_the_tags_and_the_records_are_read() {
        let mut index = Index::open(Cursor::new(sample())).unwrap();
        assert_eq!(index.count(), 4);
        assert_eq!(index.tags(), &[*b"GBA\0", *b"SAT\0"]);
        let game = index.game(2).unwrap();
        assert_eq!((game.title.as_str(), game.core, game.thumb), ("Nights", 1, 1));
        assert_eq!(index.path(&game).unwrap(), "saturn/Nights/Nights.cue");
        assert_eq!(index.core_id(1).unwrap(), "Retro-Bub.Saturn");
        assert!(index.game(4).is_err());
        // Digits come before 'A'; a letter without games points at the next one's.
        assert_eq!(index.letters()[0], 1);
        assert_eq!(index.letters()[1], 2);
        assert_eq!(index.letters()[(b'N' - b'A') as usize], 2);
        assert_eq!(index.letters()[25], 3);
    }

    #[test]
    fn a_file_that_is_not_an_index_is_refused() {
        assert!(Index::open(Cursor::new(vec![0u8; 200])).is_err());
        assert!(Index::open(Cursor::new(b"RBG1".to_vec())).is_err());
        let mut wrong = sample();
        wrong[8] = 40;
        assert!(Index::open(Cursor::new(wrong)).is_err());
        // A path that points past the pool.
        let mut broken = sample();
        let at = 136 + 2 * 40 + 64;
        broken[at..at + 4].copy_from_slice(&9999u32.to_le_bytes());
        let mut index = Index::open(Cursor::new(broken)).unwrap();
        let game = index.game(0).unwrap();
        assert!(index.path(&game).is_err());
    }

    #[test]
    fn a_picture_is_read_by_its_number() {
        let mut thumbs = Thumbs::open(Cursor::new(build_thumbs(4, 3, &[0x8001, 0xFC00]))).unwrap();
        let mut px = Vec::new();
        thumbs.read(1, &mut px).unwrap();
        assert_eq!(px, vec![0xFC00; 12]);
        assert!(thumbs.read(2, &mut px).is_err());
        assert_eq!(rgb(0xFC00), Some([255, 0, 0]));
        assert_eq!(rgb(0x7FFF), None);
    }

    #[test]
    fn the_games_played_last_follow_the_index() {
        let mut index = Index::open(Cursor::new(sample())).unwrap();
        let mut list = recent_parse("2\tsaturn/Nights/Nights.cue\n0\troms/gba/Zelda.gba\r\n7\tgone.gba\nnonsense\n");
        assert_eq!(list.len(), 3);
        // The second has moved, the third is gone.
        assert!(recent_resolve(&mut index, &mut list).unwrap());
        assert_eq!(list, [(2, "saturn/Nights/Nights.cue".to_string()), (3, "roms/gba/Zelda.gba".to_string())]);
        assert!(!recent_resolve(&mut index, &mut list).unwrap());
        recent_push(&mut list, 3, "roms/gba/Zelda.gba");
        assert_eq!(list[0].0, 3);
        assert_eq!(list.len(), 2);
        assert_eq!(recent_text(&list), "3\troms/gba/Zelda.gba\n2\tsaturn/Nights/Nights.cue\n");
        for i in 0..20 {
            recent_push(&mut list, i, &format!("g{i}"));
        }
        assert_eq!(list.len(), RECENT_MAX);
    }

    #[test]
    fn the_favorites_are_kept_as_the_games_played_last() {
        let mut index = Index::open(Cursor::new(sample())).unwrap();
        let mut list = Vec::new();
        assert!(favorite_set(&mut list, 2, "saturn/Nights/Nights.cue", true));
        assert!(favorite_set(&mut list, 0, "roms/gba/Zelda.gba", true));
        // Once more: the list is as it was.
        assert!(!favorite_set(&mut list, 2, "saturn/Nights/Nights.cue", true));
        assert_eq!(list_parse(&recent_text(&list), FAVORITES_MAX), list);
        // Both that moved are found in one pass.
        assert_eq!(index.find_all(&["roms/gba/Zelda.gba", "gone.gba", "saturn/Nights/Nights.cue"]).unwrap(), [Some(3), None, Some(2)]);
        assert!(recent_resolve(&mut index, &mut list).unwrap());
        assert_eq!(list, [(2, "saturn/Nights/Nights.cue".to_string()), (3, "roms/gba/Zelda.gba".to_string())]);
        assert!(favorite_set(&mut list, 3, "roms/gba/Zelda.gba", false));
        assert!(!favorite_set(&mut list, 3, "roms/gba/Zelda.gba", false));
        assert_eq!(list.len(), 1);
        // A full list takes no more.
        let mut full: Vec<(u32, String)> = (0..FAVORITES_MAX as u32).map(|i| (i, format!("g{i}"))).collect();
        assert!(!favorite_set(&mut full, 999, "one more", true));
        assert_eq!(full.len(), FAVORITES_MAX);
    }

    #[test]
    fn every_read_error_leaves_a_list_unchanged() {
        let original = vec![
            (2, "saturn/Nights/Nights.cue".to_string()),
            (0, "roms/gba/Zelda.gba".to_string()),
        ];
        let mut completed = false;
        for fail_at in 1..64 {
            let file = FailRead { cursor: Cursor::new(sample()), calls: 0, fail_at: usize::MAX };
            let mut index = Index::open(file).unwrap();
            index.file.calls = 0;
            index.file.fail_at = fail_at;
            let mut list = original.clone();
            if recent_resolve(&mut index, &mut list).is_ok() {
                completed = true;
                break;
            }
            assert_eq!(list, original, "read {fail_at}");
        }
        assert!(completed);
        completed = false;
        for fail_at in 1..64 {
            let file = FailRead { cursor: Cursor::new(sample()), calls: 0, fail_at: usize::MAX };
            let mut index = Index::open(file).unwrap();
            index.file.calls = 0;
            index.file.fail_at = fail_at;
            let mut list = original.clone();
            if favorites_resolve(&mut index, &mut list).is_ok() {
                completed = true;
                break;
            }
            assert_eq!(list, original, "favorite read {fail_at}");
        }
        assert!(completed);
    }

    #[test]
    fn missing_favorite_is_retained_and_found_after_it_reappears() {
        let mut list = vec![(3, "roms/gba/relocated.gba".to_string())];
        let mut index = Index::open(Cursor::new(sample())).unwrap();
        assert!(favorites_resolve(&mut index, &mut list).unwrap());
        assert_eq!(list[0].0, u32::MAX);
        assert!(!favorites_resolve(&mut index, &mut list).unwrap());
        assert_eq!(list.len(), 1);

        let games = [("Moved", 0, "roms/gba/relocated.gba", NO_THUMB)];
        let mut index = Index::open(Cursor::new(build(&[("core", "GBA")], &games))).unwrap();
        assert!(favorites_resolve(&mut index, &mut list).unwrap());
        assert_eq!(list[0].0, 0);
    }

    #[test]
    fn list_reader_is_bounded_and_handles_text_edges() {
        let text = format!("0\ttoo-long-{}\n1\tone\r\n2\ttwo", "x".repeat(LIST_LINE_MAX));
        let list = read_list(Cursor::new(text.into_bytes()), 4096, 10).unwrap();
        assert_eq!(list, [(1, "one".to_string()), (2, "two".to_string())]);
        let invalid = b"3\tbad\xffpath\n";
        assert_eq!(read_list(Cursor::new(invalid), 64, 10).unwrap()[0].1, "bad\u{fffd}path");
        let capped = read_list(Cursor::new(b"0\tone\n1\ttwo\n"), 8, 10).unwrap();
        assert_eq!(capped, [(0, "one".to_string())]);
    }

    #[test]
    fn a_picture_of_its_own_is_read() {
        let mut file = b"RBI1".to_vec();
        file.extend_from_slice(&2u16.to_le_bytes());
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&[0x00, 0x80, 0xFF, 0xFF]);
        assert_eq!(read_picture(Cursor::new(file.clone()), 160, 96).unwrap(), (2, 1, vec![0x8000, 0xFFFF]));
        assert!(read_picture(Cursor::new(file), 1, 96).is_err());
    }
}
