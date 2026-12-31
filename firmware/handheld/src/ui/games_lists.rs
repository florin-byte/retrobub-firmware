//! Card lists shared by the Games screen and its worker. No UI or threads.

use super::games_index::{self, Game, Index};
use super::games_genres::ARCADE;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const LISTS_MAX: usize = 24;
pub const LINES_MAX: usize = 500;
pub const NAME_MAX: usize = 24;
pub const LINE_MAX: usize = 512;
/// The lines `search:` of one list that are used.
pub const SEARCHES_MAX: usize = 8;
pub const FAVORITES: &str = "Favorites";
const NONE: u16 = u16::MAX;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Filter { All, Genre(u8), Folder(String), Search(String), List(String) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Games, Search }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct List {
    pub name: String,
    pub kind: Kind,
    pub count: u32,
    file: String,
}
#[cfg(test)]
impl List {
    pub fn new(name: &str, count: u32) -> Self { Self { name: name.into(), count, kind: Kind::Games, file: Default::default() } }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder { pub name: String, pub count: u32 }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overview {
    pub games: u32,
    /// Index zero is Other; a repeated genre nibble is counted once.
    pub genres: [u32; ARCADE as usize + 1],
    pub folders: Vec<Folder>,
    pub lists: Vec<List>,
}

#[derive(Debug)]
pub enum Error {
    Io(io::Error), NameTaken, ListLimit, LineLimit, InvalidName, Indirect, SearchOnly, FavoritesProtected,
}
impl From<io::Error> for Error { fn from(e: io::Error) -> Self { Self::Io(e) } }
impl Error {
    /// What the user is told.
    pub fn message(&self) -> &'static str {
        match self {
            Error::Io(_) => "The card could not be written",
            Error::NameTaken => "There is a list with this name",
            Error::ListLimit => "The card has 24 lists: delete one",
            Error::LineLimit => "This list is full",
            Error::InvalidName => "A list cannot have this name",
            Error::Indirect => "A folder or a search puts it here",
            Error::SearchOnly => "This list fills itself by a search",
            Error::FavoritesProtected => "Favorites stays as it is",
        }
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            _ => f.write_str(self.message()),
        }
    }
}
impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;

fn invalid() -> io::Error { io::ErrorKind::InvalidData.into() }
fn dir(root: &Path) -> PathBuf { root.join("games/lists") }
fn name_ok(name: &str) -> bool {
    !name.is_empty() && name == name.trim() && !name.starts_with('.')
        && name.chars().count() <= NAME_MAX
        && !name.chars().any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
}
fn optional(path: &Path) -> io::Result<Option<CardFile>> {
    match CardFile::open(path) {
        Ok(f) => Ok(Some(f)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
fn exists(path: &Path) -> io::Result<bool> {
    step()?;
    match fs::metadata(path) {
        Ok(m) => Ok(m.is_file()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}
fn remove(path: &Path) -> io::Result<()> {
    step()?;
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}
fn move_file(from: &Path, to: &Path) -> io::Result<()> { step()?; fs::rename(from, to) }
/// The file a list is written to, or kept in, while it is replaced: `.Kids.txt.new`, `.Kids.txt.old`.
/// With the dot it is never one of the user's own (a `Kids.txt.old` beside the list).
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(suffix);
    path.with_file_name(name)
}
fn recover_file(path: &Path) -> io::Result<()> {
    let old = sibling(path, ".old");
    if exists(path)? { remove(&old)?; }
    else if exists(&old)? { move_file(&old, path)?; }
    remove(&sibling(path, ".new"))
}

/// Call after mounting the card, and before enumerating lists. Idempotent after any interruption.
pub fn recover(root: &Path) -> io::Result<()> {
    recover_file(&root.join("games/folders.txt"))?;
    step()?;
    let entries = match fs::read_dir(dir(root)) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for entry in entries {
        step()?;
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let base = name.strip_prefix('.').and_then(|n| n.strip_suffix(".old").or_else(|| n.strip_suffix(".new")));
        if let Some(base) = base {
            if list_name(base).is_some() { recover_file(&dir(root).join(base))?; }
        }
    }
    Ok(())
}
fn list_name(file: &str) -> Option<&str> {
    let (name, ext) = file.rsplit_once('.')?;
    (ext.eq_ignore_ascii_case("txt") && name_ok(name)).then_some(name)
}
fn lists(root: &Path) -> io::Result<Vec<List>> {
    recover(root)?;
    let mut out = Vec::with_capacity(LISTS_MAX);
    out.push(List { name: FAVORITES.into(), file: "Favorites.txt".into(), kind: Kind::Games, count: 0 });
    step()?;
    let entries = match fs::read_dir(dir(root)) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e),
    };
    for entry in entries {
        step()?;
        let entry = entry?;
        let file = entry.file_name();
        let Some(file) = file.to_str() else { continue };
        let Some(name) = list_name(file) else { continue };
        step()?;
        if !entry.metadata()?.is_file() { continue; }
        if name.eq_ignore_ascii_case(FAVORITES) {
            out[0].file = file.into();
            continue;
        }
        if out.iter().any(|v| v.name.eq_ignore_ascii_case(name)) { return Err(invalid()); }
        let at = out[1..].partition_point(|v| v.name.to_ascii_lowercase() < name.to_ascii_lowercase()) + 1;
        if at < LISTS_MAX {
            if out.len() == LISTS_MAX { out.pop(); }
            out.insert(at, List { name: name.into(), file: file.into(), kind: Kind::Games, count: 0 });
        }
    }
    Ok(out)
}
fn list_file(root: &Path, name: &str) -> Result<PathBuf> {
    if !name_ok(name) { return Err(Error::InvalidName); }
    lists(root)?.into_iter().find(|l| l.name.eq_ignore_ascii_case(name))
        .map(|l| dir(root).join(l.file)).ok_or_else(|| Error::Io(io::ErrorKind::NotFound.into()))
}

// Every card operation has a failure boundary in the host tests, including reads and syncs.
fn step() -> io::Result<()> {
    #[cfg(test)]
    fault::step()?;
    Ok(())
}
struct CardFile(File);
impl CardFile {
    fn new(file: File) -> Self {
        #[cfg(test)]
        fault::opened(1);
        Self(file)
    }
    fn open(path: &Path) -> io::Result<Self> { step()?; File::open(path).map(Self::new) }
    fn create(path: &Path) -> io::Result<Self> { step()?; File::create(path).map(Self::new) }
    fn sync(&self) -> io::Result<()> { step()?; self.0.sync_all() }
}
#[cfg(test)]
impl Drop for CardFile {
    fn drop(&mut self) { fault::opened(-1); }
}
impl Read for CardFile {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> { step()?; self.0.read(b) }
}
impl Seek for CardFile {
    fn seek(&mut self, at: SeekFrom) -> io::Result<u64> { step()?; self.0.seek(at) }
}
impl Write for CardFile {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> { step()?; self.0.write(b) }
    fn flush(&mut self) -> io::Result<()> { step()?; self.0.flush() }
}

pub(super) struct Lines<R> { reader: BufReader<R>, at: u64 }
pub(super) struct Line { bytes: [u8; LINE_MAX + 4], len: usize, start: u64, size: u64, valid: bool }
impl Line {
    pub(super) fn text(&self) -> Option<&str> {
        if !self.valid { return None; }
        let text = std::str::from_utf8(&self.bytes[..self.len]).ok()?;
        let text = text.strip_suffix('\r').unwrap_or(text);
        let text = if self.start == 0 { text.trim_start_matches('\u{feff}') } else { text };
        (text.len() <= LINE_MAX).then_some(text.trim())
    }
    fn active(&self) -> bool {
        let start = self.bytes[..self.len].strip_prefix(b"\xef\xbb\xbf").unwrap_or(&self.bytes[..self.len]);
        !start.trim_ascii_start().starts_with(b"#") && self.text().is_none_or(|t| !t.is_empty())
    }
}
impl<R: Read> Lines<R> {
    pub(super) fn new(reader: R) -> Self { Self { reader: BufReader::with_capacity(512, reader), at: 0 } }
    pub(super) fn next(&mut self) -> io::Result<Option<Line>> {
        let mut line = Line { bytes: [0; LINE_MAX + 4], len: 0, start: self.at, size: 0, valid: true };
        loop {
            let buf = self.reader.fill_buf()?;
            if buf.is_empty() { break; }
            let n = buf.iter().position(|&b| b == b'\n').map_or(buf.len(), |n| n + 1);
            for &b in &buf[..n] {
                if b != b'\n' {
                    if line.len < line.bytes.len() { line.bytes[line.len] = b; line.len += 1; }
                    else { line.valid = false; }
                }
            }
            let end = buf[n - 1] == b'\n';
            line.size += n as u64;
            self.reader.consume(n);
            if end { break; }
        }
        self.at += line.size;
        Ok((line.size != 0).then_some(line))
    }
}
fn line_path(text: &str) -> String {
    let text = if let Some((number, path)) = text.split_once('\t') {
        if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) { path.trim() } else { text }
    } else { text };
    let mut path = text.replace('\\', "/");
    if path.as_bytes().get(1) == Some(&b':') && path.as_bytes()[0].is_ascii_alphabetic() { path.drain(..2); }
    path.trim_start_matches('/').to_ascii_lowercase()
}
const PRIME: u64 = 0x100000001b3;
fn hash(text: &str) -> u64 { hash_bytes(text.as_bytes()) }
fn hash_bytes(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |h, &b| (h ^ b as u64).wrapping_mul(PRIME))
}
fn folded(text: &str) -> String { games_index::search_fold(text).trim_end().to_string() }

// Packed to 20 bytes: two hashes, a candidate position, kind, resolution flags.
// A path's fallback is accepted only when its filename occurs exactly once in the whole index.
#[derive(Clone)]
struct Rule([u8; 20]);
impl Rule {
    fn new(text: &str) -> Self {
        let mut r = Self([0; 20]);
        r.set_at(NONE);
        if text.get(..7).is_some_and(|s| s.eq_ignore_ascii_case("search:")) {
            r.0[18] = 2;
            let query = folded(text[7..].trim());
            // A title in the index has at most 64 bytes: what is longer finds nothing, as it should.
            r.0[..8].copy_from_slice(&hash(&query).to_le_bytes());
            r.0[8] = query.len().min(255) as u8;
        } else {
            let path = line_path(text);
            r.0[18] = u8::from(path.ends_with('/'));
            r.0[..8].copy_from_slice(&hash(&path).to_le_bytes());
            r.0[8..16].copy_from_slice(&hash(path.rsplit('/').next().unwrap_or("")).to_le_bytes());
        }
        r
    }
    fn key(&self) -> u64 { u64::from_le_bytes(self.0[..8].try_into().unwrap()) }
    fn base(&self) -> u64 { u64::from_le_bytes(self.0[8..16].try_into().unwrap()) }
    fn at(&self) -> u16 { u16::from_le_bytes([self.0[16], self.0[17]]) }
    fn set_at(&mut self, n: u16) { self.0[16..18].copy_from_slice(&n.to_le_bytes()); }
    fn search(&self, title: &str) -> bool {
        let n = self.0[8] as usize;
        n <= title.len() && title.as_bytes().windows(n.max(1)).any(|s| {
            n == 0 || hash_bytes(s) == self.key()
        }) || n == 0
    }
    fn path(&mut self, n: u16, path: &Hashes) -> bool {
        match self.0[18] {
            0 => {
                if path.full == self.key() { self.0[19] |= 1; self.set_at(n); true }
                else {
                    if self.0[19] & 1 == 0 && path.base == self.base() {
                        if self.0[19] & 2 != 0 { self.0[19] |= 4; }
                        else { self.0[19] |= 2; self.set_at(n); }
                    }
                    false
                }
            }
            1 => path.dirs[..path.depth].contains(&self.key()),
            _ => false,
        }
    }
    fn resolved(&self) -> Option<u16> {
        (self.0[18] == 0 && (self.0[19] & 1 != 0 || self.0[19] & 6 == 2)).then_some(self.at())
    }
}
/// The hashes of a game's path that lines are compared with, made once for all the lines.
struct Hashes { full: u64, base: u64, dirs: [u64; 16], depth: usize }
impl Hashes {
    /// As of `line_path` of the path, which in the index has neither a drive nor a number.
    fn new(path: &str) -> Self {
        let path = path.trim_start_matches('/');
        let mut h = Self { full: hash(""), base: hash(""), dirs: [0; 16], depth: 0 };
        for b in path.bytes() {
            let b = b.to_ascii_lowercase();
            h.full = (h.full ^ b as u64).wrapping_mul(PRIME);
            h.base = if b == b'/' { hash("") } else { (h.base ^ b as u64).wrapping_mul(PRIME) };
            if b == b'/' && h.depth < h.dirs.len() {
                h.dirs[h.depth] = h.full;
                h.depth += 1;
            }
        }
        h
    }
}
struct Rules { items: Vec<Rule>, lines: usize, kind: Kind }
fn read_rules(path: &Path) -> io::Result<Rules> {
    let mut rules = Rules { items: Vec::new(), lines: 0, kind: Kind::Search };
    if let Some(file) = optional(path)? {
        let mut lines = Lines::new(file);
        let mut searches = 0;
        while let Some(line) = lines.next()? {
            if !line.active() { continue; }
            if rules.lines == LINES_MAX { break; }
            rules.lines += 1;
            if let Some(text) = line.text() {
                let rule = Rule::new(text);
                if rule.0[18] != 2 { rules.kind = Kind::Games; }
                else { searches += 1; if searches > SEARCHES_MAX { continue; } }
                rules.items.push(rule);
            } else { rules.kind = Kind::Games; }
        }
    }
    if rules.lines == 0 { rules.kind = Kind::Games; }
    Ok(rules)
}
fn allowed(cores: Option<&[u8]>, game: &Game) -> bool { cores.is_none_or(|v| v.contains(&game.core)) }
fn set(bits: &mut [u8], n: u16) { bits[n as usize / 8] |= 1 << (n % 8); }
fn has(bits: &[u8], n: u16) -> bool { bits[n as usize / 8] & (1 << (n % 8)) != 0 }
fn count<R: Read + Seek>(index: &Index<R>) -> usize { index.count().min(games_index::VISITED_MAX) as usize }

/// The games the lines of a list stand for, a bit for each game of the index. A filename that
/// stands in for a path is the only one of the whole index, whatever console is shown.
fn resolve<R: Read + Seek>(index: &mut Index<R>, rules: &mut Rules, cores: Option<&[u8]>) -> io::Result<Vec<u8>> {
    let mut group = [Part { rules: std::mem::take(&mut rules.items), bits: Vec::new() }];
    let own = resolve_all(index, &mut group, cores, |_, _| {})?;
    let [part] = group;
    rules.items = part.rules;
    drop(own);
    Ok(part.bits)
}

/// One list of those that are resolved together.
struct Part { rules: Vec<Rule>, bits: Vec<u8> }

/// All the lists of `parts` in one pass through the index; `seen` gets every game of `cores`.
fn resolve_all<R: Read + Seek>(
    index: &mut Index<R>, parts: &mut [Part], cores: Option<&[u8]>, mut seen: impl FnMut(&Game, &str),
) -> io::Result<Vec<u8>> {
    let bytes = (count(index) + 7) / 8;
    let mut own = vec![0; bytes];
    for part in parts.iter_mut() { part.bits = vec![0; bytes]; }
    let titles = parts.iter().any(|p| p.rules.iter().any(|r| r.0[18] == 2));
    index.visit(true, |n, game, path| {
        let own_game = allowed(cores, game);
        if own_game { set(&mut own, n); seen(game, path); }
        let title = if titles { folded(&game.title) } else { String::new() };
        let hashes = Hashes::new(path);
        for part in parts.iter_mut() {
            for rule in &mut part.rules {
                let matched = if rule.0[18] == 2 { rule.search(&title) } else { rule.path(n, &hashes) };
                if matched && own_game { set(&mut part.bits, n); }
            }
        }
        Ok(())
    })?;
    for part in parts {
        for rule in &part.rules {
            if let Some(n) = rule.resolved() { if has(&own, n) { set(&mut part.bits, n); } }
        }
    }
    Ok(own)
}

/// Resolve `lists` in as few passes through the index as their lines allow, usually one, and give
/// each to `done`; `seen` gets every game of `cores` once.
fn each_list<R: Read + Seek>(
    index: &mut Index<R>, root: &Path, lists: &mut [List], cores: Option<&[u8]>,
    mut seen: impl FnMut(&Game, &str), mut done: impl FnMut(&mut List, &Part),
) -> io::Result<()> {
    // The bytes that the lines and the games of the lists take in memory at a time.
    const TOGETHER: usize = 22 * 1024;
    let bits = (count(index) + 7) / 8;
    let mut next = 0;
    loop {
        let from = next;
        let mut parts: Vec<Part> = Vec::with_capacity(lists.len() - from);
        let mut lines = 0;
        while next < lists.len() {
            let rules = read_rules(&dir(root).join(&lists[next].file))?;
            // Read again with the next ones, so that it takes no room in this pass.
            let needed = (lines + rules.items.len()) * size_of::<Rule>() + (parts.len() + 2) * bits;
            if needed > TOGETHER && !parts.is_empty() { break; }
            lines += rules.items.len();
            lists[next].kind = rules.kind;
            // No more room than the lines need: most lists are short.
            parts.push(Part { rules: rules.items.as_slice().to_vec(), bits: Vec::new() });
            next += 1;
        }
        resolve_all(index, &mut parts, cores, |game, path| if from == 0 { seen(game, path) })?;
        for (list, part) in lists[from..].iter_mut().zip(&parts) { done(list, part); }
        if next == lists.len() { return Ok(()); }
    }
}

/// The lists there are for the games of `cores`, with their numbers of games.
pub fn overview<R: Read + Seek>(index: &mut Index<R>, root: &Path, cores: Option<&[u8]>) -> io::Result<Overview> {
    let mut over = Overview { folders: folders(root)?, lists: lists(root)?, ..Overview::default() };
    let tags = index.tags().to_vec();
    let ids = core_ids(index)?;
    let Overview { games, genres, folders, lists } = &mut over;
    each_list(index, root, lists, cores, |game, path| {
        *games += 1;
        let (a, b) = (game.genres & 15, game.genres >> 4);
        if a != 0 || !game.arcade { genres[a as usize] += 1; }
        if game.arcade { genres[ARCADE as usize] += 1; }
        if b != 0 && b != a { genres[b as usize] += 1; }
        if let Some(name) = folder_name(&tag(&tags, game), path, core_id(&ids, game)) {
            if let Some(folder) = folders.iter_mut().find(|f| f.name.eq_ignore_ascii_case(name)) { folder.count += 1; }
        }
    }, |list, part| list.count = part.bits.iter().map(|b| b.count_ones()).sum())?;
    Ok(over)
}

/// Positions in index order; a filename fallback is unique across all consoles.
pub fn select<R: Read + Seek>(index: &mut Index<R>, root: &Path, filter: &Filter, cores: Option<&[u8]>) -> io::Result<Vec<u16>> {
    let bits = if let Filter::List(name) = filter {
        let mut rules = read_rules(&list_file(root, name).map_err(|e| io::Error::other(e.to_string()))?)?;
        resolve(index, &mut rules, cores)?
    } else {
        let tags = index.tags().to_vec();
        let ids = if matches!(filter, Filter::Folder(_)) { core_ids(index)? } else { Vec::new() };
        let mut bits = vec![0; (count(index) + 7) / 8];
        let query = if let Filter::Search(q) = filter { folded(q) } else { String::new() };
        index.visit(matches!(filter, Filter::Folder(_)), |n, game, path| {
            let matched = allowed(cores, game) && match filter {
                Filter::Genre(ARCADE) => game.arcade,
                Filter::Genre(g) => if *g == 0 { game.genres & 15 == 0 && !game.arcade }
                    else { *g <= 15 && (game.genres & 15 == *g || game.genres >> 4 == *g) },
                Filter::Search(_) => folded(&game.title).contains(&query),
                Filter::Folder(name) => folder_name(&tag(&tags, game), path, core_id(&ids, game)).is_some_and(|f| f.eq_ignore_ascii_case(name)),
                Filter::All | Filter::List(_) => true,
            };
            if matched { set(&mut bits, n); }
            Ok(())
        })?;
        bits
    };
    let mut out = Vec::with_capacity(bits.iter().map(|b| b.count_ones() as usize).sum());
    for n in 0..count(index) { if has(&bits, n as u16) { out.push(n as u16); } }
    Ok(out)
}

/// The pictures (as numbers in `thumbs.rbt`) of at most four games with one, spread over the
/// selection, which is in the order of the index.
pub fn covers<R: Read + Seek>(index: &mut Index<R>, selection: &[u16]) -> io::Result<Vec<u32>> {
    let mut covered = vec![0; (count(index) + 7) / 8];
    let mut next = selection.iter().peekable();
    index.visit(false, |n, game, _| {
        if next.next_if(|&&at| at == n).is_some() && game.thumb != games_index::NO_THUMB { set(&mut covered, n); }
        Ok(())
    })?;
    let n: usize = covered.iter().map(|b| b.count_ones() as usize).sum();
    let mut out = Vec::with_capacity(4);
    for (i, &at) in selection.iter().filter(|&&at| has(&covered, at)).enumerate() {
        if out.len() < 4 && i == if n <= 4 { out.len() } else { out.len() * (n - 1) / 3 } { out.push(index.game(at as u32)?.thumb); }
    }
    Ok(out)
}

fn folder_genre(name: &str) -> bool { super::games_genres::folder_genres(name) != 0 }

/// The first folder under the console's own, without its numeric prefix or a genre name.
fn folder_name<'a>(tag: &[u8; 4], path: &'a str, core_id: &str) -> Option<&'a str> {
    let tag = std::str::from_utf8(tag).unwrap_or("").trim_end_matches('\0');
    let name = super::games_genres::game_folder(path, tag, core_id)?;
    if folder_genre(name) { return None; }
    let name = name.trim_start_matches(|c: char| c.is_ascii_digit()).trim();
    (!name.is_empty()).then_some(name)
}
fn tag(tags: &[[u8; 4]], game: &Game) -> [u8; 4] { tags.get(game.core as usize).copied().unwrap_or_default() }
fn core_ids<R: Read + Seek>(index: &mut Index<R>) -> io::Result<Vec<String>> {
    (0..index.tags().len()).map(|n| index.core_id(n as u8)).collect()
}
fn core_id<'a>(ids: &'a [String], game: &Game) -> &'a str {
    ids.get(game.core as usize).map_or("", String::as_str)
}

fn folder_states(root: &Path, legacy: bool) -> io::Result<Vec<(String, bool)>> {
    let path = root.join("games/folders.txt");
    recover_file(&path)?;
    let mut states: Vec<(String, bool)> = Vec::with_capacity(32);
    if let Some(file) = optional(&path)? {
        let mut lines = Lines::new(file);
        while let Some(line) = lines.next()? {
            let Some(text) = line.text() else { continue };
            let Some(sign) = text.as_bytes().first() else { continue };
            if !matches!(sign, b'+' | b'-') || (!legacy && !text[1..].starts_with(char::is_whitespace)) { continue; }
            let name = text[1..].trim();
            if name.is_empty() || name.len() > 40 { continue; }
            if let Some(old) = states.iter_mut().find(|s| s.0 == name) { old.1 = *sign == b'+'; }
            else if states.len() < 32 { states.push((name.into(), *sign == b'+')); }
        }
    }
    Ok(states)
}
fn folders(root: &Path) -> io::Result<Vec<Folder>> {
    Ok(folder_states(root, true)?.into_iter().filter(|(name, on)| *on && !folder_genre(name))
        .map(|(name, _)| Folder { name, count: 0 }).collect())
}

/// Count fixed-size alphabetical batches, then retain only the most populated new folders.
pub fn new_folders(root: &Path) -> io::Result<Vec<(String, u32)>> {
    let states = folder_states(root, false)?;
    let room = 32 - states.len();
    let mut best: Vec<(String, u32)> = Vec::with_capacity(room);
    if room == 0 { return Ok(best); }
    let mut index = open_index(root)?;
    let tags = index.tags().to_vec();
    let ids = core_ids(&mut index)?;
    let mut after = String::new();
    loop {
        let mut batch: Vec<(String, u32)> = Vec::with_capacity(32);
        index.visit(true, |_, game, path| {
            let Some(name) = folder_name(&tag(&tags, game), path, core_id(&ids, game)) else { return Ok(()) };
            if name.len() > 40 || name <= after.as_str() || states.iter().any(|s| s.0 == name) { return Ok(()); }
            let at = batch.partition_point(|s| s.0.as_str() < name);
            if at < batch.len() && batch[at].0 == name { return Ok(()); }
            if at < 32 {
                if batch.len() == 32 { batch.pop(); }
                batch.insert(at, (name.into(), 0));
            }
            Ok(())
        })?;
        let Some(last) = batch.last() else { break };
        after.clear(); after.push_str(&last.0);
        index.visit(true, |_, game, path| {
            if let Some(name) = folder_name(&tag(&tags, game), path, core_id(&ids, game)) {
                if let Ok(at) = batch.binary_search_by(|s| s.0.as_str().cmp(name)) { batch[at].1 += 1; }
            }
            Ok(())
        })?;
        for item in batch.into_iter().filter(|s| s.1 >= 3) {
            let at = best.partition_point(|s| s.1 > item.1 || (s.1 == item.1 && s.0 < item.0));
            if at < room {
                if best.len() == room { best.pop(); }
                best.insert(at, item);
            }
        }
    }
    Ok(best)
}

/// Add choices once; an earlier choice keeps its sign, including a rejected folder.
pub fn save_folders(root: &Path, choices: &[(String, bool)]) -> io::Result<()> {
    let mut states = folder_states(root, false)?;
    for (name, on) in choices {
        if name.is_empty() || name.len() > 40 || name.trim() != name || name.contains(['\r', '\n']) { return Err(invalid()); }
        if states.len() < 32 && !states.iter().any(|s| s.0 == *name) { states.push((name.clone(), *on)); }
    }
    states.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    step()?;
    fs::create_dir_all(root.join("games"))?;
    atomic(&root.join("games/folders.txt"), |file| {
        for (name, on) in &states {
            file.write_all(if *on { b"+ " } else { b"- " })?;
            file.write_all(name.as_bytes())?;
            file.write_all(b"\n")?;
        }
        Ok(())
    })
}

fn atomic(path: &Path, write: impl FnOnce(&mut CardFile) -> io::Result<()>) -> io::Result<()> {
    recover_file(path)?;
    let new = sibling(path, ".new");
    let old = sibling(path, ".old");
    let mut file = CardFile::create(&new)?;
    write(&mut file)?;
    file.flush()?;
    file.sync()?;
    drop(file);
    if exists(path)? { move_file(path, &old)?; }
    move_file(&new, path)?;
    remove(&old)
}
fn reserve(root: &Path, name: &str) -> Result<PathBuf> {
    if !name_ok(name) { return Err(Error::InvalidName); }
    let all = lists(root)?;
    if all.iter().any(|l| l.name.eq_ignore_ascii_case(name)) {
        // Favorites is a reserved virtual list even before its file exists.
        return Err(Error::NameTaken);
    }
    if all.len() == LISTS_MAX { return Err(Error::ListLimit); }
    step()?;
    fs::create_dir_all(dir(root))?;
    Ok(dir(root).join(format!("{name}.txt")))
}
pub fn create(root: &Path, name: &str) -> Result<()> {
    let path = reserve(root, name)?;
    Ok(atomic(&path, |_| Ok(()))?)
}
pub fn create_search(root: &Path, name: &str, query: &str) -> Result<()> {
    if query.contains(['\n', '\r']) || query.len() + 8 > LINE_MAX { return Err(Error::LineLimit); }
    let path = reserve(root, name)?;
    Ok(atomic(&path, |f| { f.write_all(b"search: ")?; f.write_all(query.as_bytes())?; f.write_all(b"\n") })?)
}
pub fn rename(root: &Path, name: &str, new_name: &str) -> Result<()> {
    if name.eq_ignore_ascii_case(FAVORITES) { return Err(Error::FavoritesProtected); }
    let path = list_file(root, name)?;
    if !name_ok(new_name) { return Err(Error::InvalidName); }
    let all = lists(root)?;
    if all.iter().any(|l| l.name.eq_ignore_ascii_case(new_name) && !l.name.eq_ignore_ascii_case(name)) {
        return Err(Error::NameTaken);
    }
    Ok(move_file(&path, &dir(root).join(format!("{new_name}.txt")))?)
}
pub fn delete(root: &Path, name: &str) -> Result<()> {
    if name.eq_ignore_ascii_case(FAVORITES) { return Err(Error::FavoritesProtected); }
    let path = list_file(root, name)?;
    Ok(remove(&path)?)
}
fn open_index(root: &Path) -> io::Result<Index<CardFile>> { Index::open(CardFile::open(&root.join("games/index.rbg"))?) }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Membership { pub name: String, pub on: bool }
/// The lists the game with this path is in; those that are only searches are left out: nothing
/// can be put in them.
pub fn contains<R: Read + Seek>(index: &mut Index<R>, root: &Path, path: &str) -> Result<Vec<Membership>> {
    let mut lists = lists(root)?;
    let mut out = Vec::with_capacity(lists.len());
    let full = hash(&line_path(path));
    // The game is met in the pass that resolves the first lists, so it is known when they are done.
    let (mut n, target) = (0, std::cell::Cell::new(None));
    each_list(index, root, &mut lists, None, |_, path| {
        if Hashes::new(path).full == full { target.set(Some(n)); }
        n += 1;
    }, |list, part| if list.kind == Kind::Games {
        out.push(Membership { name: list.name.clone(), on: target.get().is_some_and(|n| has(&part.bits, n)) });
    })?;
    Ok(out)
}

/// Direct lines are removed by their resolved identity, including moved and legacy paths.
pub fn toggle<R: Read + Seek>(index: &mut Index<R>, root: &Path, list: &str, path: &str, on: bool) -> Result<()> {
    let list = list_file(root, list)?;
    let mut rules = read_rules(&list)?;
    if rules.kind == Kind::Search { return Err(Error::SearchOnly); }
    // The game itself is looked for in the same pass, as a list of one line.
    let mut parts = [
        Part { rules: std::mem::take(&mut rules.items), bits: Vec::new() },
        Part { rules: vec![Rule::new(path)], bits: Vec::new() },
    ];
    resolve_all(index, &mut parts, None, |_, _| {})?;
    let [Part { rules: items, bits }, wanted] = parts;
    rules.items = items;
    let game = wanted.rules[0].resolved();
    let present = game.is_some_and(|n| has(&bits, n));
    if !on && present {
        // An indirect rule still selects the game after all direct lines are removed.
        let game_record = index.game(game.unwrap() as u32)?;
        let title = folded(&game_record.title);
        let current_path = Hashes::new(&index.path(&game_record)?);
        if rules.items.iter_mut().any(|r| match r.0[18] {
            1 => r.path(game.unwrap(), &current_path), 2 => r.search(&title), _ => false,
        }) { return Err(Error::Indirect); }
    }
    if on && present { return Ok(()); }
    if on && rules.lines >= LINES_MAX { return Err(Error::LineLimit); }
    if path.len() > LINE_MAX || path.contains(['\n', '\r']) { return Err(Error::LineLimit); }
    step()?;
    fs::create_dir_all(list.parent().ok_or_else(invalid)?)?;
    // The card has room for four open files, and two are the index and the pictures: the list is
    // read through once for the lines to leave out, and copied from the same file.
    let mut input = optional(&list)?;
    let mut skipped: Vec<(u64, u64)> = Vec::new();
    if let (Some(file), Some(game), false) = (input.as_mut(), game, on) {
        let mut lines = Lines::new(file);
        let mut rule = 0;
        while let Some(line) = lines.next()? {
            if !line.active() { continue; }
            if rule == rules.lines { break; }
            rule += 1;
            let Some(text) = line.text() else { continue };
            // Its resolved counterpart is found by the hashes.
            let r = Rule::new(text);
            if rules.items.iter().any(|old| old.0[..16] == r.0[..16] && old.0[18] == 0 && old.resolved() == Some(game)) {
                skipped.push((line.start, line.size));
            }
        }
    }
    drop(rules);
    atomic(&list, |output| {
        let mut last = b'\n';
        if let Some(input) = input.as_mut() {
            let mut buffer = [0; 512];
            let (mut at, mut skipped) = (0, skipped.iter().peekable());
            input.seek(SeekFrom::Start(0))?;
            loop {
                if let Some(&(_, size)) = skipped.next_if(|s| s.0 == at) {
                    at += size;
                    input.seek(SeekFrom::Start(at))?;
                    continue;
                }
                let most = skipped.peek().map_or(buffer.len() as u64, |s| (s.0 - at).min(buffer.len() as u64));
                let n = input.read(&mut buffer[..most as usize])?;
                if n == 0 { break; }
                output.write_all(&buffer[..n])?;
                last = buffer[n - 1];
                at += n as u64;
            }
        }
        // The list is replaced under its name: it must not be open then.
        drop(input.take());
        if on {
            if last != b'\n' { output.write_all(b"\n")?; }
            output.write_all(path.as_bytes())?;
            output.write_all(b"\n")?;
        }
        Ok(())
    })?;
    Ok(())
}

/// Copy once, stripping only the old numeric prefix; keep the old file untouched.
pub fn migrate_favorites(root: &Path) -> Result<()> {
    let all = lists(root)?;
    let path = dir(root).join(&all[0].file);
    if exists(&path)? { return Ok(()); }
    let Some(input) = optional(&root.join("games/favorites.txt"))? else { return Ok(()) };
    step()?;
    fs::create_dir_all(dir(root))?;
    atomic(&path, |output| {
        let mut lines = Lines::new(input);
        let mut n = 0;
        while let Some(line) = lines.next()? {
            if line.active() { if n == LINES_MAX { break; } n += 1; }
            if let Some(text) = line.text() {
                let text = text.split_once('\t').filter(|(number, _)| {
                    !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
                }).map_or(text, |(_, path)| path);
                output.write_all(text.as_bytes())?;
                output.write_all(b"\n")?;
            }
        }
        Ok(())
    })?;
    Ok(())
}

#[cfg(test)]
mod fault {
    use std::cell::Cell;
    thread_local! { static STATE: Cell<(usize, usize)> = const { Cell::new((usize::MAX, 0)) }; }
    thread_local! { static OPEN: Cell<i32> = const { Cell::new(0) }; }
    /// The card takes four open files (`sdcard.rs`), and the Games screen keeps the pictures open
    /// (and the index, which the tests open as a `CardFile` when it is counted).
    pub fn opened(n: i32) {
        OPEN.with(|o| { o.set(o.get() + n); assert!(o.get() <= 3, "{} files are open, with the pictures {}", o.get(), o.get() + 1); });
    }
    pub fn start(fail: usize) { STATE.with(|s| s.set((fail, 0))); }
    pub fn stop() -> usize { STATE.with(|s| { let n = s.get().1; s.set((usize::MAX, 0)); n }) }
    pub fn step() -> std::io::Result<()> {
        STATE.with(|s| {
            let (fail, n) = s.get(); s.set((fail, n + 1));
            if fail == n { Err(std::io::Error::other("injected card failure")) } else { Ok(()) }
        })
    }
}

#[cfg(test)]
#[path = "games_lists_tests.rs"]
mod tests;

/// The host allocator reports sizes directly, so measurements include filesystem buffers and
/// every small allocation, without a fixed table of live pointers.
#[cfg(test)]
pub(crate) mod tracking {
    use std::cell::Cell;
    thread_local! { static STATE: Cell<(bool, isize, usize, usize)> = const { Cell::new((false, 0, 0, 0)) }; }
    pub fn allocation(size: usize) {
        STATE.with(|s| {
            let (active, live, peak, largest) = s.get();
            if active { let live = live + size as isize; s.set((true, live, peak.max(live.max(0) as usize), largest.max(size))); }
        });
    }
    pub fn deallocation(size: usize) {
        STATE.with(|s| { let (active, live, peak, largest) = s.get(); if active { s.set((true, live - size as isize, peak, largest)); } });
    }
    pub fn start() { STATE.with(|s| s.set((true, 0, 0, 0))); }
    pub fn stop() -> (usize, usize, isize) {
        STATE.with(|s| { let (_, live, peak, largest) = s.get(); s.set((false, 0, 0, 0)); (peak, largest, live) })
    }
}
