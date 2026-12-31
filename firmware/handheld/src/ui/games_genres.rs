//! Offline title genres, shared with the card page and index script.

use super::games_scan::{is_core_folder, unicode};

static TABLE: &[u8] = include_bytes!("../../../../web/card/lib/genres.rbn");

/// Arcade Classics: a mark of its own, beside the genres of a game.
pub const ARCADE: u8 = 16;
const IS_ARCADE: u8 = 1;
const WHOLE: u8 = 2;
const START: u8 = 4;
const TITLE: u8 = 8;
const TEXT: usize = 320;
const WORDS: usize = 128;

/// The place in `path` after the console's own folder, if it is in one.
fn after_console<'a>(path: &'a str, tag: &str, core_id: &str) -> Option<&'a str> {
    let mut rest = path;
    while let Some((part, next)) = rest.split_once('/') {
        rest = next;
        if is_core_folder(part, tag, core_id) { return Some(rest); }
    }
    None
}

pub(super) fn game_folder<'a>(path: &'a str, tag: &str, core_id: &str) -> Option<&'a str> {
    after_console(path, tag, core_id)?.split_once('/').map(|(folder, _)| folder)
}

/// The genres a folder with this name gives its games: as in byte 71, or `ARCADE`.
pub(super) fn folder_genres(name: &str) -> u8 {
    for (word, genres) in [("arcade classic", ARCADE), ("platform", 1), ("puzzle", 6), ("shooter", 11), ("rpg", 0x54),
        ("racing", 0x78), ("fighting", 0xa9), ("pinball", 13), ("action adventure", 0x32)] {
        if name.as_bytes().windows(word.len()).any(|s| s.eq_ignore_ascii_case(word.as_bytes())) { return genres; }
    }
    0
}

fn word(b: u8) -> bool { b.is_ascii_alphanumeric() || b == b'_' }

fn file_stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// A word of a title: where it is in the text, where in the key, and the part of the title.
#[derive(Clone, Copy)]
struct Word { from: u16, to: u16, key: u16, end: u16, part: u8 }

/// The words of a title (docs/rev2/LISTS.md). The key is their text without spaces.
struct Words { text: [u8; TEXT], key: [u8; TEXT], words: [Word; WORDS], n: usize }

impl Words {
    const NONE: Self = Words {
        text: [0; TEXT], key: [0; TEXT], words: [Word { from: 0, to: 0, key: 0, end: 0, part: 0 }; WORDS], n: 0,
    };

    #[cfg(test)]
    fn of(name: &str) -> Self {
        let mut words = Self::NONE;
        words.take(name);
        words
    }

    /// Read a name into empty words: in their place, as a copy is two kilobytes of the stack.
    #[inline(never)]
    fn take(&mut self, name: &str) {
        if self.read(name).is_none() { self.n = 0; }
    }

    /// NFKD's ASCII projection. The scan's table uses '?' for non-ASCII decomposition parts.
    fn read(&mut self, name: &str) -> Option<()> {
        let out = &mut self.text;
        let mut len = 0;
        for ch in name.chars() {
            let mut ascii = [0; 1];
            let bytes = if ch.is_ascii() { ascii[0] = ch as u8; &ascii[..] }
                else { unicode::ASCII.binary_search_by_key(&(ch as u32), |v| v.0).ok()
                    .map_or(&[][..], |i| unicode::ASCII[i].1.as_bytes()) };
            for &b in bytes {
                if !ch.is_ascii() && b == b'?' { continue; }
                if len == TEXT { return None; }
                out[len] = b.to_ascii_lowercase(); len += 1;
            }
        }
        let (mut read, mut write) = (0, 0);
        while read < len {
            if out[read] == b'(' || out[read] == b'[' {
                if let Some(end) = out[read + 1..len].iter().position(|&b| b == b')' || b == b']') {
                    read += end + 2; continue;
                }
            }
            out[write] = out[read]; write += 1; read += 1;
        }
        len = write;
        if let Some(at) = out[..len].windows(3).position(|s| s == b" # ") { len = at; }
        let start = if len >= 5 && out[..3].iter().all(u8::is_ascii_digit)
            && out[3] == b' ' && out[4].is_ascii_lowercase() { 4 } else { 0 };
        for at in start..len {
            if at > start && word(out[at - 1]) { continue; }
            let digit = at + usize::from(out[at] == b'v');
            if digit + 2 >= len || !out[digit].is_ascii_digit() || out[digit + 1] != b'.'
                || !out[digit + 2].is_ascii_digit() { continue; }
            let mut end = digit + 3;
            while end < len && out[end].is_ascii_digit() { end += 1; }
            if end == len || !word(out[end]) { len = at; break; }
        }
        write = start;
        for read in start..len { if out[read] != b'\'' { out[write] = out[read]; write += 1; } }
        len = write;
        // The words as they are written, and the part of the title each is in.
        let (mut at, mut part) = (start, 0);
        while at < len {
            // " - " and ": " begin another part.
            let sign = at + usize::from(out[at] == b' ');
            if sign + 1 < len && out[sign + 1] == b' '
                && if sign == at { matches!(out[at], b':' | b'_') } else { matches!(out[sign], b'-' | b'~' | b'/') } {
                at = sign + 2;
                part += 1;
                continue;
            }
            let from = at;
            at += 1;
            if out[from] != b'&' {
                if !out[from].is_ascii_alphanumeric() { continue; }
                while at < len && out[at].is_ascii_alphanumeric() { at += 1; }
            }
            if self.n == WORDS { return None; }
            self.words[self.n] = Word { from: from as u16, to: at as u16, key: 0, end: 0, part };
            self.n += 1;
        }
        self.keep()
    }

    /// Leave out what is not part of the name, and make the key.
    fn keep(&mut self) -> Option<()> {
        let (mut kept, mut n, mut i) = (0, 0, 0);
        let mut part = None;
        while i < self.n {
            if part != Some(self.words[i].part) {
                part = Some(self.words[i].part);
                let same = |prefix: &[&str]| prefix.iter().enumerate().all(|(k, p)|
                    i + k < self.n && Some(self.words[i + k].part) == part && self.raw(i + k) == p.as_bytes());
                let skip = [&["classic", "nes", "series"][..], &["classic", "nes"], &["famicom", "mini"],
                    &["disney", "pixar"], &["disneys"], &["disney"]].into_iter().find(|p| same(p)).map_or(0, <[&str]>::len);
                if skip != 0 { i += skip; continue; }
            }
            let mut w = self.words[i];
            i += 1;
            let raw: &[u8] = match &self.text[w.from as usize..w.to as usize] {
                b"the" | b"a" | b"an" | b"version" => continue,
                b"&" => b"and", b"ii" => b"2", b"iii" => b"3", b"iv" => b"4", b"vi" => b"6", b"vii" => b"7",
                b"viii" => b"8", b"ix" => b"9", b"xi" => b"11", b"xii" => b"12", b"xiii" => b"13", raw => raw };
            w.key = n as u16;
            for &b in raw.iter().filter(|&&b| b != b's') {
                *self.key.get_mut(n)? = b;
                n += 1;
            }
            w.end = n as u16;
            if w.key != w.end { self.words[kept] = w; kept += 1; }
        }
        self.n = kept;
        Some(())
    }

    fn raw(&self, i: usize) -> &[u8] {
        match &self.text[self.words[i].from as usize..self.words[i].to as usize] { b"&" => b"and", raw => raw }
    }

    /// The key of the words `from..to`.
    fn key(&self, from: usize, to: usize) -> &[u8] {
        if from >= to { return &[]; }
        &self.key[self.words[from].key as usize..self.words[to - 1].end as usize]
    }

    fn whole(&self) -> &[u8] { self.key(0, self.n) }

    fn number(&self, i: usize) -> bool { self.key(i, i + 1).iter().all(u8::is_ascii_digit) }

    fn find(&self, from: usize, to: usize, flag: u8) -> Option<(u8, u8)> {
        let key = self.key(from, to);
        if key.is_empty() { return None; }
        lookup(hash(&[key])).filter(|entry| entry.1 & flag != 0)
    }

    /// LISTS.md, "Finding a title".
    fn entry(&self) -> Option<(u8, u8)> {
        let mut n = self.n;
        if let Some(entry) = self.find(0, n, WHOLE) { return Some(entry); }
        if n == 1 {
            if let Some(entry) = lookup(hash(&[b"!", self.raw(0)])).filter(|e| e.1 & WHOLE != 0) { return Some(entry); }
        }
        // Words that say what kind of copy it is, and the number of the disc.
        let disc = |w: &[u8]| matches!(w, b"disc" | b"disk" | b"cd");
        while n > 0 {
            let last = self.raw(n - 1);
            let letters = last.iter().position(u8::is_ascii_digit).unwrap_or(last.len());
            if matches!(last, b"demo" | b"hack" | b"test" | b"probe" | b"beta" | b"proto" | b"prototype" | b"english"
                    | b"disc" | b"disk" | b"cd" | b"unl" | b"32x" | b"jap")
                || letters < last.len() && disc(&last[..letters]) && last[letters..].iter().all(u8::is_ascii_digit)
                || n > 1 && self.number(n - 1) && disc(self.raw(n - 2)) { n -= 1; } else { break; }
        }
        if let Some(entry) = self.find(0, n, WHOLE) { return Some(entry); }
        // A number after a title: the next game of the same kind.
        if n > 1 && self.number(n - 1) {
            if let Some(entry) = self.find(0, n - 1, TITLE) { return Some(entry); }
        }
        // "2 Games in 1 - ": what follows is the name.
        let start = (1..3).find(|&i| i + 2 < n && self.raw(0).iter().all(u8::is_ascii_digit)
            && self.raw(i) == b"in" && self.raw(i + 1) == b"1").map_or(0, |i| i + 2);
        // One part of the name, the longest first. The first one is mostly the name of a series:
        // only one whose games are alike says something.
        if start < n && self.words[start].part != self.words[n - 1].part {
            let mut last = (usize::MAX, 0);
            loop {
                let mut best: Option<(usize, usize, usize)> = None;
                let mut from = start;
                while from < n {
                    let to = (from..n).find(|&i| self.words[i].part != self.words[from].part).unwrap_or(n);
                    let len = self.key(from, to).len();
                    if (len < last.0 || len == last.0 && from > last.1) && best.is_none_or(|b| len > b.0) {
                        best = Some((len, from, to));
                    }
                    from = to;
                }
                let Some((len, from, to)) = best.filter(|b| b.0 >= 7) else { break };
                if let Some(entry) = self.find(from, to, if from == start { START } else { WHOLE }) { return Some(entry); }
                last = (len, from);
            }
        }
        // The start of a series.
        for to in (start + 1..=n).rev() {
            if let Some(entry) = self.find(start, to, START) { return Some(entry); }
        }
        // Two names with "and" between them.
        if (start..n).any(|i| self.raw(i) == b"and") {
            let mut from = start;
            while from <= n {
                let to = (from..n).find(|&i| self.raw(i) == b"and").unwrap_or(n);
                if self.key(from, to).len() >= 7 {
                    if let Some(entry) = self.find(from, to, TITLE) { return Some(entry); }
                }
                from = to + 1;
            }
        }
        None
    }
}

fn hash(parts: &[&[u8]]) -> u32 {
    parts.iter().flat_map(|p| p.iter()).fold(2166136261, |h, &b| (h ^ b as u32).wrapping_mul(16777619))
}

/// The genres and flags of the title with this hash.
fn lookup(hash: u32) -> Option<(u8, u8)> {
    let count = u32::from_le_bytes(TABLE[4..8].try_into().unwrap()) as usize;
    let (mut low, mut high) = (0, count);
    while low < high {
        let mid = (low + high) / 2;
        let at = 8 + mid * 4;
        match u32::from_le_bytes(TABLE[at..at + 4].try_into().unwrap()).cmp(&hash) {
            std::cmp::Ordering::Less => low = mid + 1,
            std::cmp::Ordering::Greater => high = mid,
            std::cmp::Ordering::Equal => return Some((TABLE[8 + count * 4 + mid], TABLE[8 + count * 5 + mid])),
        }
    }
    None
}

/// The user's own genres, `/games/genres.txt`: "Name = Genre, Genre".
#[derive(Default)]
pub struct Own(Vec<(u32, u8, u8)>);

impl Own {
    /// The lines that are used.
    const LINES: usize = 500;

    /// Add a line of the file, if it says something.
    #[inline(never)]
    pub fn line(&mut self, count: &mut usize, line: &str) {
        let Some((name, genres)) = line.rsplit_once('=') else { return };
        if line.starts_with('#') || *count == Self::LINES { return; }
        let (mut kinds, mut arcade) = (0, 0);
        for genre in genres.split(',') {
            match genre_id(genre) {
                None => return,
                Some(0) => {}
                Some(ARCADE) => arcade = IS_ARCADE,
                Some(id) if kinds == 0 => kinds = id,
                Some(id) if kinds < 16 => kinds |= id << 4,
                Some(_) => {}
            }
        }
        let name = name.trim();
        let stem = match name.rsplit_once('.') {
            Some((stem, end)) if (1..=4).contains(&end.len()) && end.bytes().all(|b| b.is_ascii_alphanumeric()) => stem,
            _ => name,
        };
        let mut words = Words::NONE;
        words.take(stem);
        if words.n == 0 { return; }
        let hash = hash(&[words.whole()]);
        *count += 1;
        match self.0.iter_mut().find(|o| o.0 == hash) {
            Some(own) => *own = (hash, kinds, arcade),
            None => self.0.push((hash, kinds, arcade)),
        }
    }

    fn find(&self, words: &Words) -> Option<(u8, u8)> {
        if self.0.is_empty() || words.n == 0 { return None; }
        let hash = hash(&[words.whole()]);
        self.0.iter().find(|o| o.0 == hash).map(|o| (o.1, o.2))
    }
}

/// The number of a genre from its name, without regard to case, spaces and signs; 0 is Other.
fn genre_id(name: &str) -> Option<u8> {
    fn plain(text: &str) -> impl Iterator<Item = u8> + '_ {
        text.bytes().flat_map(|b| if b == b'&' { *b"and" } else { [b.to_ascii_lowercase(), 0, 0] })
            .filter(u8::is_ascii_alphanumeric)
    }
    if plain(name).eq(plain("Other")) { return Some(0); }
    super::games_tags::GENRES.iter().position(|g| plain(name).eq(plain(g.0))).map(|i| i as u8 + 1)
}

#[inline(never)]
fn title(name: &str, own: &Own) -> Option<(u8, u8, bool)> {
    let mut words = Words::NONE;
    words.take(name);
    own.find(&words).map(|(genres, flags)| (genres, flags, true))
        .or_else(|| words.entry().map(|(genres, flags)| (genres, flags, false)))
}

/// Bytes 71 and 76 of the record of a game (LISTS.md, "The genre of a game").
pub fn genres_of(path: &str, tag: &str, core_id: &str, own: &Own) -> [u8; 2] {
    let mut entry = title(file_stem(path), own);
    if let Some((genres, flags, true)) = entry { return [genres, flags & IS_ARCADE]; }
    let end = path.rsplit('.').next().unwrap_or("");
    if entry.is_none() && ["cue", "chd", "gdi", "bin", "iso", "ccd", "cdi", "img"].iter().any(|d| end.eq_ignore_ascii_case(d)) {
        // A disc with a name that says nothing, in a folder of its own.
        if let Some((folders, _)) = after_console(path, tag, core_id).and_then(|rest| rest.rsplit_once('/')) {
            entry = title(folders.rsplit('/').next().unwrap_or(folders), own);
        }
    }
    let (mut genres, flags, _) = entry.unwrap_or((0, 0, false));
    let mut arcade = flags & IS_ARCADE;
    match game_folder(path, tag, core_id).map_or(0, folder_genres) {
        ARCADE => arcade = IS_ARCADE,
        folder if genres == 0 && arcade == 0 => genres = folder,
        _ => {}
    }
    [genres, arcade]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_json_keys_hashes_and_genres() {
        let json = include_str!("../../../../scripts/rev2/tests/genre_keys.json");
        let mut count = 0;
        for object in json.split('{').skip(1) {
            let field = |name: &str| {
                object.lines().find_map(|line| {
                    let (key, value) = line.trim().split_once(": ")?;
                    (key.trim_matches('"') == name).then_some(value.trim_end_matches(','))
                }).unwrap()
            };
            // The common fixture uses literal UTF-8 strings, without JSON escapes.
            let path = field("filename").trim_matches('"');
            let expected = field("key").trim_matches('"');
            assert!(!path.contains('\\') && !expected.contains('\\'));
            let words = Words::of(file_stem(path));
            assert_eq!(std::str::from_utf8(words.whole()).unwrap(), expected, "{path}");
            assert_eq!(hash(&[words.whole()]), field("hash").parse::<u32>().unwrap(), "{path}");
            assert_eq!(genres_of(path, "GBA", "Game-Bub.GBA", &Own::default()).map(|n| n.to_string()),
                [field("genres"), field("arcade")], "{path}");
            count += 1;
        }
        assert_eq!(count, json.matches("\"filename\"").count());
        assert!(count > 80);
    }

    #[test]
    fn flash_table_is_valid_and_keys_need_no_heap() {
        assert_eq!(&TABLE[..4], b"RBN2");
        let count = u32::from_le_bytes(TABLE[4..8].try_into().unwrap()) as usize;
        assert_eq!(TABLE.len(), 8 + count * 6);
        assert!(TABLE[8..8 + count * 4].chunks_exact(4).map(|s| u32::from_le_bytes(s.try_into().unwrap()))
            .try_fold(None, |last, h| if last.is_none_or(|v| v < h) { Ok(Some(h)) } else { Err(()) }).is_ok());
        let none = Own::default();
        super::super::games_lists::tracking::start();
        let genres = genres_of("roms/gba/Racing/Cars.gba", "GBA", "Game-Bub.GBA", &none);
        let (peak, largest, live) = super::super::games_lists::tracking::stop();
        assert_eq!((genres, peak, largest, live), ([7, 0], 0, 0, 0));
        assert_eq!(genres_of("roms/gba/RPG/Tetris.gb", "GBA", "Game-Bub.GBA", &none), [6, 0]);
        assert_eq!(genres_of("roms/new/Puzzle/Unheard Of.bin", "NEW", "Maker.New", &none), [6, 0]);
        assert_eq!(genres_of("roms/new/Unheard Of.bin", "NEW", "Maker.New", &none), [0, 0]);
        // As the script gives it: the "A" alone is an article.
        assert_eq!(Words::of("Àéîõü Čřșț Őű ḀẠệ ﬁ Ａ＆Ｂ").whole(), b"aeioucrtouaaefiandb");
        assert_eq!(Words::of("Disney & Pixar Game").whole(), b"andpixargame");
        // A name too long to be one.
        assert_eq!(Words::of(&"x".repeat(TEXT + 1)).n, 0);
        assert_eq!(Words::of(&"x ".repeat(WORDS + 1)).n, 0);
    }

    #[test]
    fn the_genres_of_the_user_come_first() {
        let mut own = Own::default();
        let mut count = 0;
        for line in ["# mine", "Tetris (USA).gba = Music, arcade classics", "Dr. Mario=beat em up,RPG,Music",
            "Nothing = Cooking", "Quiet=Other", "no genre", "tetris=Music,Arcade Classics"] { own.line(&mut count, line); }
        assert_eq!((count, own.0.len()), (4, 3));
        let of = |path| genres_of(path, "GBA", "Game-Bub.GBA", &own);
        assert_eq!(of("roms/gba/Racing/Tetris.gba"), [15, 1]);
        assert_eq!(of("Dr. Mario.gba"), [0x4a, 0]);
        assert_eq!(of("roms/gba/Racing/Quiet.gba"), [0, 0]);
        for n in 0..600 { own.line(&mut count, &format!("Game number {n} = RPG")); }
        assert_eq!(count, Own::LINES);
    }

    /// GENRES_COMPARE="<file of 'tag<tab>core<tab>path' lines>": prints what the script and the
    /// page print for the same file.
    #[test]
    #[ignore]
    fn compare_with_the_computer() {
        let list = std::fs::read_to_string(std::env::var("GENRES_COMPARE").unwrap()).unwrap();
        let out: String = list.lines().map(|line| {
            let mut fields = line.split('\t');
            let (tag, core, path) = (fields.next().unwrap(), fields.next().unwrap(), fields.next().unwrap());
            let [genres, arcade] = genres_of(path, tag, core, &Own::default());
            format!("{genres} {arcade} {path}\n")
        }).collect();
        std::fs::write(std::env::var("GENRES_OUT").unwrap(), out).unwrap();
    }
}
