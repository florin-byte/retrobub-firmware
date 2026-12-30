//! GB-348: the Games screen: every game on the card in one list, whatever its console, with its
//! box art, started with one press.
//!
//! The list is the index a script writes on the card (`games_index`, docs/rev2/GAMES_INDEX.md).
//! It may be thousands of games long, so the screen keeps only the rows in view and one picture:
//! after a button it says which rows and which picture it is missing (`wanted`), and its owner
//! reads them from the card (`fill`). The games played last come first, above the rest.
//!
//! It has no hardware in it, so all of it runs in the tests on the PC.

use core::cell::RefCell;
use core::fmt::Write as _;
use std::io::{Read, Seek};

use super::draw::{corner, Pixel, Rect, Span, StackStr, FONT10, FONT12, FONT12B};
use super::game_screen::Key;
use super::games_index::{self, ConsoleList, Found, Game, Index, Thumbs, NO_THUMB};

/// GB-434: where the page that prepares the card is (`web/card`), as shown to the user.
const CARD_PAGE: &str = "florin-byte.github.io/retrobub-firmware";
use super::list::{marquee, List, MARQUEE_STEP_MS};
use super::widgets::{self, Areas, Colors, LINE, PILL, STATUS};

/// A row of the list.
pub const ROW: i32 = LINE;
/// The console's tag at the right end of a row.
const TAG: i32 = 30;
/// Around the picture, inside its plate.
const PLATE: i32 = 2;
/// Between the list and the picture: the scrollbar is in it.
const RAIL: i32 = 8;

/// The color of a console's tag under the picture; any other console has the theme's.
fn tag_rgb(tag: &str) -> Option<[u8; 3]> {
    Some(match tag {
        "GB" => [0x8C, 0xA0, 0x20],
        "GBC" => [0x90, 0x50, 0xD0],
        "GBA" => [0x50, 0x60, 0xE0],
        "SMS" => [0xD0, 0x38, 0x38],
        "GG" => [0x20, 0x90, 0xB0],
        "SG" => [0x40, 0x70, 0xB0],
        "MD" => [0xC0, 0x48, 0x48],
        "NES" => [0xC8, 0x30, 0x30],
        "SNES" => [0x88, 0x78, 0xC8],
        "LYNX" => [0xE0, 0x80, 0x20],
        "SAT" => [0x38, 0x78, 0xC0],
        "JAG" => [0xD0, 0x20, 0x20],
        _ => return None,
    })
}

/// What the firmware has to do after a button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    MainMenu,
    /// GB-390: B in the list of one console's games: back to the consoles.
    Consoles,
    /// Start this game of the index.
    Run(u32),
    /// GB-392: X: this game of the index is a favorite (true), or not any more.
    Favorite(u32, bool),
    /// GB-392: Y: the other list is shown; the title of the screen has changed.
    View,
}

/// GB-392: which games are listed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum View {
    /// The games played last, then all of them.
    All,
    Favorites,
    /// GB-395: the games whose title has the text that was typed.
    Search,
}

/// GB-395: the keys of the search: `SEARCH_KEYS` (A-Z, 0-9 in a grid six wide, then the space)
/// and the key that deletes.
const KEY_SPACE: usize = 36;
const KEY_DELETE: usize = 37;
const KEY_COLUMNS: usize = 6;
const KEY_W: i32 = 13;
const KEY_H: i32 = 14;
/// The plate of the keys.
const KEYS_W: i32 = KEY_COLUMNS as i32 * KEY_W + 8;
const KEYS_H: i32 = 7 * KEY_H + 4;
/// The longest text to look for.
const SEARCH_TEXT: usize = 16;

/// The room for the title of the screen, between the clock and the battery.
const TITLE_ROOM: i32 = 160;
/// GB-391: how long the letter stays over the list after the button that showed it.
const LETTER_MS: u32 = 600;
/// The letter's plate.
const LETTER_BOX: i32 = 48;
/// A star, 7 x 7.
const STAR: [u8; 7] = [0x10, 0x10, 0xFE, 0x7C, 0x38, 0x6C, 0x44];
/// From the left end of a star to the title after it.
const STAR_ROOM: i32 = 10;

/// GB-391: rows a held Up or Down moves by: faster the longer it is held (a repeat comes every
/// 50 ms).
fn held_step(repeats: u16) -> usize {
    match repeats {
        0..=9 => 1,
        10..=24 => 2,
        25..=49 => 4,
        _ => 8,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum What {
    /// Nothing read yet.
    Opening,
    /// The card has no index.
    Missing,
    Ready,
}

/// GB-390: the console whose games are the only ones listed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Console {
    /// The core's id ("Retro-Bub.Saturn").
    pub id: String,
    pub name: String,
}

/// What the screen is told of an index that was opened.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Opened {
    /// The games listed: all of the index, or those of one console.
    pub games: u32,
    /// For 'A'..'Z': the first of them at or after that letter.
    pub letters: [u32; 26],
    pub tags: Vec<[u8; 4]>,
    /// The games played last, as places in the index: the first rows of the list.
    pub recent: Vec<u32>,
    /// GB-392: the favorites among the games listed, as places in the index, in its order.
    pub favorites: Vec<u32>,
    /// The size of a picture, or (0, 0) without pictures.
    pub thumb: (usize, usize),
    /// The games are those of a console's list: which game of the index a row is, the card says.
    pub listed: bool,
}

/// A game the screen asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    /// This game of the index.
    Game(u32),
    /// The game at this place of the console's list.
    Listed(u32),
}

/// A row in view: its place in the list and what it shows.
struct Row {
    at: usize,
    /// Its place in the index.
    game: u32,
    title: String,
    core: u8,
    thumb: u32,
}

pub struct GamesScreen {
    active: bool,
    screen: Rect,
    what: What,
    /// GB-390: only the games of this console.
    console: Option<Console>,
    listed: bool,
    /// The games listed, in the order of the index.
    games: u32,
    /// The games played last, as places in the index: the first rows of the list.
    recent: Vec<u32>,
    /// GB-392: the favorites, as places in the index, in its order.
    favorites: Vec<u32>,
    view: View,
    /// The list of all games as it was left for the favorites.
    all: List,
    /// GB-391: repeats of the button that is held.
    held: u16,
    /// The letter shown over the list, and for how long yet.
    letter: Option<char>,
    letter_ms: u32,
    /// GB-395: the search: the text typed so far, as `games_index::search_fold` makes it.
    text: String,
    /// The key that is selected, and whether the results have the buttons instead.
    key: usize,
    in_results: bool,
    /// What the card found for the text: the games, how many, and the keys that lead on.
    hits: Vec<u32>,
    hit_count: u32,
    next: u64,
    /// The card has not answered for the text as it is now.
    waiting: bool,
    /// The text was made longer by the last key (not shorter).
    typed: bool,
    /// The list the search was opened from.
    back: (View, List),
    letters: [u32; 26],
    tags: Vec<[u8; 4]>,
    /// The size of a picture (0: the card has none).
    thumb: (i32, i32),
    list: List,
    rows: Vec<Row>,
    /// The picture that is loaded (`NO_THUMB`: the selected game has none), if any was asked for.
    cover: Option<u32>,
    cover_px: Vec<u16>,
    /// A was pressed: the game is being started.
    starting: bool,
    marquee_ms: u32,
    marquee_at: i32,
    dirty: Areas,
}

/// What the screen is missing of the card.
#[derive(Default, PartialEq, Eq, Debug)]
pub struct Wanted {
    /// Rows: the place in the list and the game.
    pub rows: Vec<(usize, Ask)>,
    pub cover: Option<u32>,
    /// GB-395: the text to look for in the titles.
    pub search: Option<String>,
}

impl GamesScreen {
    pub const fn new() -> Self {
        GamesScreen {
            active: false,
            screen: Rect::new(0, 0, 0, 0),
            what: What::Opening,
            console: None,
            listed: false,
            games: 0,
            recent: Vec::new(),
            favorites: Vec::new(),
            view: View::All,
            all: List::new(true),
            held: 0,
            letter: None,
            letter_ms: 0,
            text: String::new(),
            key: 0,
            in_results: false,
            hits: Vec::new(),
            hit_count: 0,
            next: 0,
            waiting: false,
            typed: false,
            back: (View::All, List::new(true)),
            letters: [0; 26],
            tags: Vec::new(),
            thumb: (0, 0),
            list: List::new(true),
            rows: Vec::new(),
            cover: None,
            cover_px: Vec::new(),
            starting: false,
            marquee_ms: 0,
            marquee_at: 0,
            dirty: Areas::new(),
        }
    }

    // ---- what the firmware tells the screen ----

    /// The Games screen is the one shown, or not any more. True: it was just entered and the index
    /// is to be opened. Left, it gives back what it read: a game is about to need the memory.
    pub fn set_active(&mut self, active: bool, screen: Rect) -> bool {
        if active == self.active && (!active || screen == self.screen) {
            return false;
        }
        let entered = active && !self.active;
        self.active = active;
        self.screen = screen;
        self.dirty.take();
        if !active {
            self.rows = Vec::new();
            self.cover_px = Vec::new();
            self.cover = None;
            self.tags = Vec::new();
            self.recent = Vec::new();
            self.favorites = Vec::new();
            self.hits = Vec::new();
            self.text = String::new();
            self.view = View::All;
            self.letter = None;
            self.what = What::Opening;
            return false;
        }
        self.dirty.add(screen);
        if entered {
            self.what = What::Opening;
            self.starting = false;
        } else {
            self.list.resize(ROW, self.view().h);
        }
        entered
    }

    pub fn active(&self) -> bool {
        self.active
    }

    /// GB-390: list only the games of a console (None: all games). Before the screen is shown.
    pub fn set_console(&mut self, console: Option<Console>) {
        self.console = console;
    }

    pub fn console(&self) -> Option<&Console> {
        self.console.as_ref()
    }

    /// The title of the screen.
    pub fn title(&self) -> String {
        let name = self.console.as_ref().map_or("Games", |c| c.name.as_str());
        match (self.what, self.view, &self.console) {
            (What::Ready, View::Favorites, _) => {
                let title = format!("{name} - Favorites ({})", self.favorites.len());
                // A long console's name leaves no room between the clock and the battery.
                if FONT12.text_width(&title) <= TITLE_ROOM { title } else { format!("Favorites ({})", self.favorites.len()) }
            }
            // GB-397: the games found, listed as any others.
            (What::Ready, View::Search, _) if self.in_results => {
                let games = format!("{} game{}", self.hit_count, if self.hit_count == 1 { "" } else { "s" });
                let title = format!("{}: {games}", self.text.trim_end());
                if FONT12.text_width(&title) <= TITLE_ROOM { title } else { games }
            }
            (What::Ready, View::Search, _) => {
                let title = format!("{name} - Search");
                if self.console.is_some() && FONT12.text_width(&title) <= TITLE_ROOM { title } else { "Search".to_string() }
            }
            (What::Ready, View::All, Some(_)) => format!("{name}: {} game{}", self.games, if self.games == 1 { "" } else { "s" }),
            _ => name.to_string(),
        }
    }

    /// The card has no index (or it cannot be read).
    pub fn set_missing(&mut self) {
        self.what = What::Missing;
        self.mark_all();
    }

    /// The index was opened.
    pub fn set_index(&mut self, opened: Opened) {
        self.what = What::Ready;
        self.games = opened.games;
        self.letters = opened.letters;
        self.tags = opened.tags;
        self.recent = opened.recent;
        self.favorites = opened.favorites;
        self.view = View::All;
        self.letter = None;
        self.held = 0;
        self.listed = opened.listed;
        self.thumb = (opened.thumb.0 as i32, opened.thumb.1 as i32);
        self.rows.clear();
        self.cover = None;
        self.cover_px.clear();
        let count = self.count();
        // The list opens on the game played last, or on its first game.
        self.list.reset(count, Some(0), ROW, self.view().h);
        self.restart_marquee();
        self.mark_all();
    }

    /// The rows of the games played last, above the others.
    fn recent_rows(&self) -> usize {
        if self.view == View::All { self.recent.len() } else { 0 }
    }

    /// The game on row `at` of the list.
    fn game_at(&self, at: usize) -> Ask {
        match self.view {
            View::Favorites => return Ask::Game(self.favorites.get(at).copied().unwrap_or(u32::MAX)),
            View::Search => return Ask::Game(self.hits.get(at).copied().unwrap_or(u32::MAX)),
            View::All => {}
        }
        let place = (at - self.recent.len().min(at)) as u32;
        match self.recent.get(at) {
            Some(&game) => Ask::Game(game),
            None if self.listed => Ask::Listed(place),
            None => Ask::Game(place),
        }
    }

    fn count(&self) -> usize {
        match self.view {
            View::All => self.recent.len() + self.games as usize,
            View::Favorites => self.favorites.len(),
            View::Search => self.hits.len(),
        }
    }

    fn is_favorite(&self, game: u32) -> bool {
        self.favorites.binary_search(&game).is_ok()
    }

    /// The rows in view, first and one past the last.
    fn in_view(&self) -> (usize, usize) {
        let view = self.view();
        if view.h <= 0 {
            return (0, 0);
        }
        let first = (self.list.scroll() / ROW) as usize;
        let last = ((self.list.scroll() + view.h + ROW - 1) / ROW) as usize;
        (first.min(self.count()), last.min(self.count()))
    }

    fn row(&self, at: usize) -> Option<&Row> {
        self.rows.iter().find(|r| r.at == at)
    }

    /// What is to be read from the card for the screen as it stands.
    pub fn wanted(&self) -> Wanted {
        if !self.active || self.what != What::Ready {
            return Wanted::default();
        }
        // GB-395: the text is looked for first: the rows are those of what it finds.
        if self.view == View::Search && self.waiting {
            return Wanted { search: Some(self.text.clone()), ..Wanted::default() };
        }
        let (first, last) = self.in_view();
        let rows = (first..last).filter(|&at| self.row(at).is_none()).map(|at| (at, self.game_at(at))).collect();
        let cover = (self.thumb.0 > 0 && !self.keys_shown())
            .then(|| self.list.current().and_then(|at| self.row(at)).map(|r| r.thumb))
            .flatten()
            .filter(|&thumb| self.cover != Some(thumb) && thumb != NO_THUMB);
        Wanted { rows, cover, search: None }
    }

    /// A row that was asked for.
    pub fn put_row(&mut self, at: usize, number: u32, game: Game) {
        let (first, last) = self.in_view();
        self.rows.retain(|r| r.at != at && r.at >= first && r.at < last);
        self.rows.push(Row { at, game: number, title: game.title, core: game.core, thumb: game.thumb });
        if self.list.current() == Some(at) {
            self.restart_marquee();
            // A game without a picture shows none.
            if game.thumb == NO_THUMB && self.cover != Some(NO_THUMB) {
                self.cover = Some(NO_THUMB);
                self.cover_px.clear();
            }
            self.mark_cover();
        }
        self.mark_row(at);
    }

    /// What was read for the screen. The list may have moved on since it was asked for: a row
    /// out of view goes with the next one that comes, and a picture is kept only if it is still
    /// the selected game's.
    pub fn put(&mut self, loaded: Loaded) {
        for (at, number, game) in loaded.rows {
            self.put_row(at, number, game);
        }
        if let Some((thumb, pixels)) = loaded.cover {
            if self.wanted().cover == Some(thumb) {
                self.set_cover(thumb, pixels);
            }
        }
        if let Some((text, found)) = loaded.found {
            self.set_found(&text, found);
        }
    }

    /// GB-395: what the card found for `text` (dropped if the text has changed since).
    fn set_found(&mut self, text: &str, found: Found) {
        if self.view != View::Search || !self.waiting || text != self.text {
            return;
        }
        self.waiting = false;
        self.hits = found.games;
        self.hit_count = found.count;
        self.next = found.next;
        self.rows.clear();
        self.in_results &= !self.hits.is_empty();
        let visible = self.view().h;
        self.list.reset(self.hits.len(), Some(0), ROW, visible);
        // A key that leads nowhere any more gives the selection to the first one that does.
        if !self.key_on(self.key) {
            self.key = (0..=KEY_DELETE).find(|&k| self.key_on(k)).unwrap_or(KEY_DELETE);
        }
        self.restart_marquee();
        self.mark_all();
        // GB-399: the last character there was to type: nothing more can narrow the games down,
        // so they are listed, with their pictures.
        if std::mem::take(&mut self.typed) && !self.hits.is_empty() && (0..=KEY_SPACE).all(|k| !self.key_on(k)) {
            self.show_results(true);
        }
    }

    /// The picture that was asked for (empty: it could not be read).
    pub fn set_cover(&mut self, thumb: u32, pixels: Vec<u16>) {
        self.cover = Some(thumb);
        self.cover_px = pixels;
        self.mark_cover();
    }

    /// The game could not be started: the list has the buttons again.
    pub fn set_starting(&mut self, starting: bool) {
        if self.starting != starting {
            self.starting = starting;
            self.mark_all();
        }
    }

    // ---- buttons ----

    /// A button was pressed (`repeat`: it is held) or released.
    pub fn button(&mut self, key: Key, pressed: bool, repeat: bool) -> Option<Action> {
        if !self.active || self.starting {
            return None;
        }
        // GB-365: Home acts on its release, the only event of it a screen gets (`route.rs`).
        if key == Key::Home {
            return (!pressed).then_some(Action::MainMenu);
        }
        if !pressed {
            return None;
        }
        if self.keys_shown() {
            return if self.what == What::Ready { self.search_button(key, repeat) } else { None };
        }
        if self.view == View::Search {
            // GB-397: the games found are listed as any others; B goes back to the keys, with
            // the text as it was.
            match key {
                // GB-399: Left too: the list was come to with Right.
                Key::B | Key::Left => return (!repeat).then(|| self.show_results(false)),
                Key::Y => return None,
                _ => {}
            }
        }
        if key == Key::B {
            let back = if self.console.is_some() { Action::Consoles } else { Action::MainMenu };
            return (!repeat).then_some(back);
        }
        if self.what != What::Ready {
            return None;
        }
        if key == Key::Y {
            return (!repeat).then(|| self.other_view());
        }
        if self.count() == 0 {
            return None;
        }
        // GB-391: a button that is held goes faster after a while.
        self.held = if repeat { self.held.saturating_add(1) } else { 0 };
        let step = held_step(self.held);
        let visible = self.view().h;
        let before = self.list;
        match key {
            Key::Up if step > 1 => self.select(before.current().unwrap_or(0).saturating_sub(step)),
            Key::Down if step > 1 => self.select(before.current().unwrap_or(0) + step),
            Key::Up => self.list.up(ROW, visible),
            Key::Down => self.list.down(ROW, visible),
            Key::Left => self.list.page_up(ROW, visible),
            Key::Right => self.list.page_down(ROW, visible),
            Key::L if self.view == View::All => self.letter(false),
            Key::R if self.view == View::All => self.letter(true),
            Key::X if !repeat => return self.star(),
            Key::A if !repeat => {
                let at = self.list.current()?;
                // A game of a console's list is known once its row was read.
                let game = match self.game_at(at) {
                    Ask::Game(game) => game,
                    Ask::Listed(_) => self.row(at)?.game,
                };
                self.starting = true;
                self.mark_all();
                return Some(Action::Run(game));
            }
            _ => {}
        }
        if self.list != before {
            // The picture of the game that was left goes at once: the next one may take a moment.
            if self.cover.is_some_and(|c| c != NO_THUMB) {
                self.cover = None;
                self.cover_px.clear();
            }
            if self.list.current().and_then(|at| self.row(at)).is_some_and(|r| r.thumb == NO_THUMB) {
                self.cover = Some(NO_THUMB);
            }
            self.restart_marquee();
            // GB-361: a list that did not scroll has two rows to draw again, and the picture
            // with the game's place under it; one that scrolled has all of its rows.
            // GB-387: one that scrolled has the lines of the list, not the hints under it. Whole
            // lines: they go out several in a write, which costs less than the list and the
            // picture apart.
            if self.list.scroll() != before.scroll() {
                if self.active {
                    let list = self.container();
                    self.dirty.add(Rect::new(self.screen.x, list.y, self.screen.w, list.h));
                }
            } else {
                for at in [before.current(), self.list.current()].into_iter().flatten() {
                    self.mark_row(at);
                }
            }
            self.mark_cover();
            // GB-391: where the list is by now, in a letter: after a jump to a letter, and while a
            // held button goes through the list faster than its rows can be read.
            let fast = repeat && (step > 1 || matches!(key, Key::Left | Key::Right));
            if matches!(key, Key::L | Key::R) || fast {
                self.show_letter();
            }
        }
        None
    }

    // ---- GB-395: the search ----

    /// Select: the search opens over the list, or closes.
    pub fn search_key(&mut self) -> Option<Action> {
        if !self.active || self.starting || self.what != What::Ready {
            return None;
        }
        if self.view == View::Search {
            return Some(self.close_search());
        }
        self.back = (self.view, self.list);
        self.view = View::Search;
        self.text.clear();
        self.hits.clear();
        self.hit_count = 0;
        self.next = 0;
        self.key = 0;
        self.in_results = false;
        self.typed = false;
        self.waiting = true;
        let visible = self.view().h;
        self.list.reset(0, None, ROW, visible);
        self.forget_rows();
        Some(Action::View)
    }

    fn close_search(&mut self) -> Action {
        let (view, list) = self.back;
        self.view = view;
        self.hits = Vec::new();
        self.text.clear();
        self.waiting = false;
        // The favorites may have changed meanwhile.
        let visible = self.view().h;
        self.list.reset(self.count(), list.current(), ROW, visible);
        self.list.set_scroll(list.scroll(), ROW, visible);
        self.forget_rows();
        Action::View
    }

    /// The key that is selected and whether it has the buttons (for the host harness, which
    /// types a text as a hand would).
    #[allow(dead_code)]
    pub fn search_at(&self) -> Option<usize> {
        (self.view == View::Search && !self.in_results && !self.waiting).then_some(self.key)
    }

    /// The keys of the search are shown, and have the buttons.
    fn keys_shown(&self) -> bool {
        self.view == View::Search && !self.in_results
    }

    /// GB-397: the games found in the place of the keys, as the list of all games is shown, with
    /// the pictures; or the keys again.
    fn show_results(&mut self, results: bool) -> Action {
        self.in_results = results;
        let visible = self.view().h;
        self.list.resize(ROW, visible);
        self.cover = None;
        self.cover_px.clear();
        self.held = 0;
        self.restart_marquee();
        self.mark_all();
        Action::View
    }

    /// The key can be pressed: a character that some title has after the text, or the delete key
    /// when there is something to delete.
    fn key_on(&self, key: usize) -> bool {
        match key {
            KEY_DELETE => !self.text.is_empty(),
            _ if self.text.len() >= SEARCH_TEXT => false,
            _ => self.next & (1 << key) != 0,
        }
    }

    /// The row and the column of a key; the space and the delete key share the last row.
    fn key_place(key: usize) -> (usize, usize) {
        match key {
            KEY_SPACE => (6, 1),
            KEY_DELETE => (6, 4),
            _ => (key / KEY_COLUMNS, key % KEY_COLUMNS),
        }
    }

    fn key_at(row: usize, column: usize) -> usize {
        match row {
            6 if column < KEY_COLUMNS / 2 => KEY_SPACE,
            6 => KEY_DELETE,
            _ => row * KEY_COLUMNS + column,
        }
    }

    /// The selection goes to the nearest key that can be pressed in that direction. Right of the
    /// last one are the results.
    fn move_key(&mut self, dx: i32, dy: i32) -> Option<Action> {
        let (row, column) = Self::key_place(self.key);
        let mut target = None;
        if dx != 0 {
            let mut c = column as i32 + dx;
            while (0..KEY_COLUMNS as i32).contains(&c) && target.is_none() {
                let key = Self::key_at(row, c as usize);
                target = (key != self.key && self.key_on(key)).then_some(key);
                c += dx;
            }
            if target.is_none() && dx > 0 && !self.hits.is_empty() {
                return Some(self.show_results(true));
            }
        } else {
            let mut r = row as i32 + dy;
            while (0..7).contains(&r) && target.is_none() {
                target = (0..KEY_COLUMNS)
                    .map(|c| Self::key_at(r as usize, c))
                    .filter(|&key| self.key_on(key))
                    .min_by_key(|&key| (Self::key_place(key).1 as i32 - column as i32).abs());
                r += dy;
            }
        }
        if let Some(key) = target {
            self.key = key;
            self.mark_keys();
        }
        None
    }

    /// The text has a character more, or one less: the card is asked again.
    fn type_key(&mut self, key: usize) {
        match key {
            KEY_DELETE => drop(self.text.pop()),
            _ if self.waiting || !self.key_on(key) => return,
            _ => self.text.push(games_index::SEARCH_KEYS[key] as char),
        }
        self.typed = key != KEY_DELETE;
        self.waiting = true;
        self.mark_all();
    }

    fn search_button(&mut self, key: Key, repeat: bool) -> Option<Action> {
        match key {
            Key::Up => return self.move_key(0, -1),
            Key::Down => return self.move_key(0, 1),
            Key::Left => return self.move_key(-1, 0),
            Key::Right => return self.move_key(1, 0),
            Key::A if !repeat => self.type_key(self.key),
            // GB-397: Y: the games found so far, as a list with its pictures.
            Key::Y if !repeat && !self.hits.is_empty() && !self.waiting => return Some(self.show_results(true)),
            // B takes the last character away; with none left it closes the search.
            Key::B if !self.text.is_empty() => self.type_key(KEY_DELETE),
            Key::B if !repeat => return Some(self.close_search()),
            _ => {}
        }
        None
    }

    /// The text that is looked for, at the top.
    fn field_box(&self) -> Rect {
        let area = self.area();
        Rect::new(area.x, area.y, area.w, LINE)
    }

    /// The plate of the keys, under the text at the left.
    fn keys_box(&self) -> Rect {
        let area = self.area();
        Rect::new(area.x, area.y + LINE + 3, KEYS_W, KEYS_H)
    }

    fn mark_keys(&mut self) {
        if self.active {
            let keys = self.keys_box();
            self.dirty.add(keys);
        }
    }

    /// GB-392: Y: the favorites in place of all the games, or back.
    fn other_view(&mut self) -> Action {
        let visible = self.view().h;
        match self.view {
            View::All => {
                self.all = self.list;
                self.view = View::Favorites;
                self.list.reset(self.count(), Some(0), ROW, visible);
            }
            View::Favorites => {
                // The list of all games is where it was left.
                self.view = View::All;
                self.list = self.all;
                self.list.resize(ROW, visible);
            }
            View::Search => {}
        }
        self.forget_rows();
        Action::View
    }

    /// The rows are other games now.
    fn forget_rows(&mut self) {
        self.rows.clear();
        self.cover = None;
        self.cover_px.clear();
        self.letter = None;
        self.held = 0;
        self.restart_marquee();
        self.mark_all();
    }

    /// GB-392: X: the selected game gets its star, or loses it.
    fn star(&mut self) -> Option<Action> {
        let at = self.list.current()?;
        let game = self.row(at)?.game;
        if game == u32::MAX {
            return None;
        }
        let on = match self.favorites.binary_search(&game) {
            Ok(place) => {
                self.favorites.remove(place);
                false
            }
            Err(_) if self.favorites.len() >= games_index::FAVORITES_MAX => return None,
            Err(place) => {
                self.favorites.insert(place, game);
                true
            }
        };
        if self.view == View::Favorites {
            // The game leaves the list; the one after it is selected.
            let (scroll, visible) = (self.list.scroll(), self.view().h);
            self.list.reset(self.count(), Some(at), ROW, visible);
            self.list.set_scroll(scroll, ROW, visible);
            self.forget_rows();
        } else if self.active {
            // The game may be on a second row, among those played last.
            let list = self.container();
            self.dirty.add(list);
        }
        Some(Action::Favorite(game, on))
    }

    /// GB-391: the letter of the selected game, from the table of the index ('#': before "A").
    fn letter_here(&self) -> Option<char> {
        if self.view != View::All {
            return None;
        }
        let place = self.list.current()?.checked_sub(self.recent.len())? as u32;
        let last = self.letters.iter().rposition(|&start| start <= place);
        Some(last.map_or('#', |i| (b'A' + i as u8) as char))
    }

    fn show_letter(&mut self) {
        let letter = self.letter_here();
        if letter != self.letter || letter.is_some() {
            self.letter = letter;
            self.letter_ms = LETTER_MS;
            self.mark_letter();
        }
    }

    fn letter_box(&self) -> Rect {
        let view = self.view();
        Rect::new(view.x + (view.w - LETTER_BOX) / 2, view.y + (view.h - LETTER_BOX) / 2, LETTER_BOX, LETTER_BOX)
    }

    fn mark_letter(&mut self) {
        if self.active {
            let plate = self.letter_box().inset(-2);
            self.dirty.add(plate);
        }
    }

    /// To the first game of the next letter that has games, or of the one before.
    fn letter(&mut self, forward: bool) {
        let recent = self.recent_rows();
        let Some(at) = self.list.current() else { return };
        // The place among all games (None: among the games played last).
        let place = at.checked_sub(recent).map(|p| p as u32);
        let starts = || self.letters.iter().copied().filter(|&s| s < self.games);
        let target = if forward {
            match place {
                None => Some(0),
                Some(p) => starts().find(|&s| s > p),
            }
        } else {
            match place {
                None => None,
                Some(0) => return self.select(0),
                Some(p) => Some(starts().filter(|&s| s < p).last().unwrap_or(0)),
            }
        };
        if let Some(game) = target {
            self.select(recent + game as usize);
        }
    }

    fn select(&mut self, at: usize) {
        self.list.select(at, ROW, self.view().h);
    }

    // ---- the text that scrolls ----

    fn restart_marquee(&mut self) {
        self.marquee_ms = 0;
        self.marquee_at = 0;
    }

    fn overflow(&self) -> i32 {
        let Some(row) = self.list.current().and_then(|at| self.row(at)) else { return 0 };
        (FONT12B.text_width(&row.title) - self.title_width(row.game)).max(0)
    }

    /// The selected row has a title too wide for it, which scrolls by the clock.
    pub fn animating(&self) -> bool {
        self.active && self.what == What::Ready && !self.starting && (self.overflow() > 0 || self.letter.is_some())
    }

    pub const TICK_MS: u64 = MARQUEE_STEP_MS as u64;

    pub fn tick(&mut self, elapsed_ms: u32) {
        if !self.animating() {
            return;
        }
        // GB-391: the letter goes a moment after the last button that showed it.
        if self.letter.is_some() {
            self.letter_ms = self.letter_ms.saturating_sub(elapsed_ms);
            if self.letter_ms == 0 {
                self.letter = None;
                self.mark_letter();
            }
        }
        if self.overflow() == 0 {
            return;
        }
        self.marquee_ms = self.marquee_ms.saturating_add(elapsed_ms);
        let at = marquee(self.marquee_ms, self.overflow());
        if at != self.marquee_at {
            self.marquee_at = at;
            if let Some(current) = self.list.current() {
                self.mark_row(current);
            }
        }
    }

    // ---- where things are ----

    fn mark_all(&mut self) {
        if self.active {
            self.dirty.add(Rect::new(self.screen.x, STATUS, self.screen.w, self.screen.h - STATUS));
        }
    }

    /// The lines of row `at`, if it is in view.
    fn mark_row(&mut self, at: usize) {
        let view = self.view();
        let top = view.y - self.list.scroll() + at as i32 * ROW;
        let (top, bottom) = (top.max(view.y), (top + ROW).min(view.bottom()));
        if self.active && top < bottom {
            // GB-387: its columns only: the picture at its right is not drawn again.
            self.dirty.add(Rect::new(view.x, top, view.w, bottom - top));
        }
    }

    /// The lines of the picture and of what is written under it.
    fn mark_cover(&mut self) {
        let cover = self.cover_box();
        if self.active && cover.w > 0 {
            self.dirty.add(Rect::new(cover.x, cover.y, cover.w, cover.h + 5 + 12));
        }
    }

    /// The areas to have drawn again.
    pub fn take_dirty(&mut self) -> Areas {
        let areas = self.dirty.take();
        if self.active { areas } else { Areas::new() }
    }

    fn area(&self) -> Rect {
        widgets::area(self.screen)
    }

    /// The plate of the picture, at the top right (empty without pictures).
    fn cover_box(&self) -> Rect {
        let area = self.area();
        if self.thumb.0 <= 0 || self.keys_shown() {
            return Rect::new(area.right(), area.y, 0, 0);
        }
        let (w, h) = (self.thumb.0 + 2 * PLATE, self.thumb.1 + 2 * PLATE);
        Rect::new(area.right() - w, area.y, w, h)
    }

    /// The list with its scrollbar: left of the picture, above the button hints.
    fn container(&self) -> Rect {
        let area = self.area();
        if self.keys_shown() {
            // GB-395: the results: right of the keys, under the text.
            let keys = self.keys_box();
            let x = keys.right() + 4;
            return Rect::new(x, keys.y, area.right() - x, (area.bottom() - PILL - 2 - keys.y) / ROW * ROW);
        }
        let cover = self.cover_box();
        // Whole rows only.
        Rect::new(area.x, area.y, area.w - cover.w, (area.h - 4 - PILL) / ROW * ROW)
    }

    /// The rows' window; the scrollbar is to its right.
    fn view(&self) -> Rect {
        let c = self.container();
        if self.keys_shown() {
            return c;
        }
        Rect::new(c.x, c.y, c.w - RAIL, c.h)
    }

    /// The room for the title of `game` on its row.
    fn title_width(&self, game: u32) -> i32 {
        // GB-390: the games of one console do not each say which console.
        let tag = if self.console.is_some() { 8 } else { TAG };
        // GB-392: a favorite has its star before the title.
        self.view().w - 8 - tag - if self.is_favorite(game) { STAR_ROOM } else { 0 }
    }

    fn tag(&self, core: u8) -> &str {
        let Some(tag) = self.tags.get(core as usize) else { return "" };
        let end = tag.iter().position(|&c| c == 0).unwrap_or(tag.len());
        core::str::from_utf8(&tag[..end]).unwrap_or("")
    }

    // ---- drawing ----

    /// Columns `x ..` of screen line `y`, as the screen has them.
    pub fn paint<P: Pixel>(&self, y: i32, x: i32, px: &mut [P], c: &Colors<P>) {
        px.fill(c.bg);
        if !self.active || y < STATUS {
            return;
        }
        let span = &mut Span { y, x, px };
        match self.what {
            What::Opening => self.draw_box(span, c, "Loading..."),
            What::Missing => {
                let area = self.area();
                let top = area.y + (area.h - PILL - 3 * LINE) / 2;
                for (i, text) in ["No game list on the card.", "Make it on a computer, at", CARD_PAGE].iter().enumerate() {
                    span.text_middle(&FONT12, area.x, area.w, top + i as i32 * LINE, text, if i == 0 { c.fg } else { c.text_secondary }, area);
                }
                widgets::pill_hints(span, c, self.screen, &[("B", "Back")], &[]);
            }
            What::Ready if self.keys_shown() => self.draw_search(span, c),
            What::Ready if self.count() == 0 => {
                // GB-392: no favorites yet.
                let area = self.area();
                let top = area.y + (area.h - PILL - 2 * LINE) / 2;
                span.text_middle(&FONT12, area.x, area.w, top, "No favorites yet.", c.fg, area);
                span.text_middle(&FONT12, area.x, area.w, top + LINE, "X on a game makes it one.", c.text_secondary, area);
                let back = if self.console.is_some() { "Consoles" } else { "Back" };
                widgets::pill_hints(span, c, self.screen, &[], &[("Y", "All"), ("B", back)]);
            }
            What::Ready => self.draw_ready(span, c),
        }
    }

    /// A plate with one line of text in the middle of the screen.
    fn draw_box<P: Copy>(&self, span: &mut Span<P>, c: &Colors<P>, text: &str) {
        let area = self.area();
        let w = FONT12.text_width(text) + 24;
        let rect = Rect::new(area.x + (area.w - w) / 2, area.y + (area.h - LINE - 12) / 2, w, LINE + 12);
        if rect.inset(-2).has_line(span.y) {
            span.pill(rect.inset(-2), 9, c.bg);
            span.pill(rect, 8, c.surface);
            span.text_middle(&FONT12, rect.x, rect.w, rect.y + 6, text, c.fg_surface, rect);
        }
    }

    fn draw_ready<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let view = self.view();
        // The scrollbar: a thin rail and its thumb.
        let rail = view.right() + RAIL / 2 - 1;
        if let Some((top, bottom)) = self.list.thumb(ROW, view.h, view.h) {
            span.fill(Rect::new(rail, view.y, 1, view.h), c.border_dim);
            span.fill(Rect::new(rail - 1, view.y + top, 3, bottom - top), c.text_dim);
        }
        if view.has_line(span.y) {
            let at = ((span.y - view.y + self.list.scroll()) / ROW) as usize;
            let top = view.y - self.list.scroll() + at as i32 * ROW;
            let selected = self.list.current() == Some(at);
            // A line under the games played last.
            let recent = self.recent_rows() as i32;
            if recent > 0 && span.y == view.y - self.list.scroll() + recent * ROW - 1 {
                span.fill(Rect::new(view.x + 8, span.y, view.w - 16, 1), c.border_dim);
            }
            if selected {
                let cut = corner(ROW / 2, (span.y - top).min(top + ROW - 1 - span.y));
                span.fill(Rect::new(view.x + cut, span.y, view.w - 2 * cut, 1), c.highlight);
            }
            if let Some(row) = self.row(at) {
                let (font, fg) = if selected { (&FONT12B, c.fg_highlight) } else { (&FONT12, c.fg) };
                let (mut x, width) = (view.x + 8, self.title_width(row.game));
                if self.is_favorite(row.game) {
                    span.bitmap(x, top + (ROW - STAR.len() as i32) / 2, 7, &STAR, if selected { fg } else { c.text_secondary }, view);
                    x += STAR_ROOM;
                }
                if selected && self.marquee_at > 0 {
                    let clip = Rect::new(x, top, width, ROW).intersect(&view);
                    span.text(font, x - self.marquee_at, top, &row.title, fg, clip);
                } else {
                    span.text_fit(font, x, width, top, &row.title, fg, view);
                }
                let tag_top = top + (ROW - FONT10.line_height) / 2;
                if self.console.is_none() {
                    span.text_right(&FONT10, view.right() - TAG - 8, TAG, tag_top, self.tag(row.core), if selected { fg } else { c.text_dim }, view);
                }
            }
        }
        // GB-391: the letter the list is at, over its rows.
        if let Some(letter) = self.letter {
            let plate = self.letter_box();
            if plate.inset(-2).has_line(span.y) {
                span.pill(plate.inset(-2), 12, c.bg);
                span.pill(plate, 10, c.surface);
                span.glyph_big(&FONT12, letter, 3, plate, c.fg_surface);
            }
        }
        self.draw_cover(span, c);
        let back = if self.console.is_some() { "Consoles" } else { "Back" };
        // GB-392: with X and Y, the list of all games has no room to say what B does.
        match self.view {
            View::All => widgets::pill_hints(span, c, self.screen, &[], &[("L R", "A-Z"), ("Y", "Favs"), ("X", "Fav"), ("A", "Play")]),
            View::Favorites => widgets::pill_hints(span, c, self.screen, &[], &[("Y", "All"), ("X", "Remove"), ("B", back), ("A", "Play")]),
            View::Search => widgets::pill_hints(span, c, self.screen, &[], &[("B", "Letters"), ("X", "Fav"), ("A", "Play")]),
        }
        if self.starting {
            self.draw_box(span, c, "Loading...");
        }
    }

    /// GB-395: the search: the text, the keys that lead to a game, and the games found so far.
    fn draw_search<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let field = self.field_box();
        if field.has_line(span.y) {
            span.pill(field, LINE / 2, c.surface);
            let top = field.y + (LINE - FONT12B.line_height) / 2;
            let end = span.text(&FONT12B, field.x + 8, top, &self.text, c.fg_surface, field);
            span.fill(Rect::new(end + 1, field.y + 3, 2, LINE - 6), c.highlight);
            let mut count = StackStr::<16>::new();
            let _ = write!(count, "{} game{}", self.hit_count, if self.hit_count == 1 { "" } else { "s" });
            let top = field.y + (LINE - FONT10.line_height) / 2;
            span.text_right(&FONT10, field.x, field.w - 8, top, count.as_str(), c.text_secondary, field);
        }
        let keys = self.keys_box();
        if keys.has_line(span.y) {
            span.pill(keys, 8, c.surface);
            for key in 0..=KEY_DELETE {
                let (row, column) = Self::key_place(key);
                let cell = match key {
                    KEY_SPACE => Rect::new(keys.x + 4, keys.y + 2 + 6 * KEY_H, 3 * KEY_W, KEY_H),
                    KEY_DELETE => Rect::new(keys.x + 4 + 3 * KEY_W, keys.y + 2 + 6 * KEY_H, 3 * KEY_W, KEY_H),
                    _ => Rect::new(keys.x + 4 + column as i32 * KEY_W, keys.y + 2 + row as i32 * KEY_H, KEY_W, KEY_H),
                };
                if !cell.has_line(span.y) {
                    continue;
                }
                let (on, selected) = (self.key_on(key), key == self.key && !self.in_results);
                if selected {
                    span.pill(cell, 4, c.highlight);
                }
                let fg = if selected { c.fg_highlight } else if on { c.fg_surface } else { c.text_dim };
                let mut label = [0u8; 4];
                let (font, text) = match key {
                    KEY_SPACE => (&FONT10, "space"),
                    KEY_DELETE => (&FONT10, "del"),
                    _ => (if on { &FONT12B } else { &FONT12 }, (games_index::SEARCH_KEYS[key] as char).encode_utf8(&mut label) as &str),
                };
                span.text_middle(font, cell.x, cell.w, cell.y + (KEY_H - font.line_height) / 2, text, fg, cell);
            }
        }
        let view = self.view();
        if view.has_line(span.y) {
            if self.hits.is_empty() && !self.waiting {
                span.text_middle(&FONT12, view.x, view.w, view.y + ROW, "No games", c.text_secondary, view);
            }
            let at = ((span.y - view.y + self.list.scroll()) / ROW) as usize;
            let top = view.y - self.list.scroll() + at as i32 * ROW;
            // The first games found, to look at: Y (or Right of the keys) lists them all.
            if let Some(row) = self.row(at) {
                let (mut x, width) = (view.x + 8, self.title_width(row.game));
                if self.is_favorite(row.game) {
                    span.bitmap(x, top + (ROW - STAR.len() as i32) / 2, 7, &STAR, c.text_secondary, view);
                    x += STAR_ROOM;
                }
                span.text_fit(&FONT12, x, width, top, &row.title, c.fg, view);
                if self.console.is_none() {
                    let tag_top = top + (ROW - FONT10.line_height) / 2;
                    span.text_right(&FONT10, view.right() - TAG - 8, TAG, tag_top, self.tag(row.core), c.text_dim, view);
                }
            }
        }
        let list: &[(&str, &str)] = if self.hits.is_empty() { &[] } else { &[("Y", "List")] };
        let keys: [(&str, &str); 2] = [("B", if self.text.is_empty() { "Close" } else { "Delete" }), ("A", "Letter")];
        let hints: Vec<(&str, &str)> = list.iter().chain(&keys).copied().collect();
        widgets::pill_hints(span, c, self.screen, &[], &hints);
        if self.starting {
            self.draw_box(span, c, "Loading...");
        }
    }

    /// The picture of the selected game on its plate, and under it the game's console and its
    /// place in the list.
    fn draw_cover<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let cover = self.cover_box();
        if cover.w <= 0 {
            return;
        }
        let selected = self.list.current();
        let row = selected.and_then(|at| self.row(at));
        if cover.has_line(span.y) {
            span.pill(cover, 6, c.surface);
            let (w, h) = (self.thumb.0, self.thumb.1);
            let line = span.y - cover.y - PLATE;
            if self.cover_px.len() == (w * h) as usize && (0..h).contains(&line) {
                // The picture's corners are round too.
                let cut = corner(4, line.min(h - 1 - line));
                let pixels = &self.cover_px[(line * w) as usize..((line + 1) * w) as usize];
                for (i, &pixel) in pixels.iter().enumerate().skip(cut as usize).take((w - 2 * cut).max(0) as usize) {
                    let at = cover.x + PLATE + i as i32 - span.x;
                    if let (Some([r, g, b]), true) = (games_index::rgb(pixel), at >= 0 && (at as usize) < span.px.len()) {
                        span.px[at as usize] = P::from_rgb(r, g, b);
                    }
                }
            } else if self.cover == Some(NO_THUMB) {
                // No picture: the console's tag in its place.
                if let Some(row) = row {
                    span.text_middle(&FONT12B, cover.x, cover.w, cover.y + (cover.h - LINE) / 2, self.tag(row.core), c.text_dim, cover);
                }
            }
        }
        let under = Rect::new(cover.x, cover.bottom() + 5, cover.w, 12);
        if under.has_line(span.y) {
            let top = under.y + (under.h - FONT10.line_height) / 2;
            let mut free = under.w - 1;
            if let Some(row) = row {
                let tag = self.tag(row.core);
                let pill = Rect::new(under.x, under.y, FONT10.text_width(tag) + 10, under.h);
                free -= pill.w + 3;
                let (fill, text) = match tag_rgb(tag) {
                    Some([r, g, b]) => (P::from_rgb(r, g, b), P::from_rgb(0xFF, 0xFF, 0xFF)),
                    None => (c.surface, c.fg_surface),
                };
                span.pill(pill, under.h / 2, fill);
                span.text_middle(&FONT10, pill.x, pill.w, top, tag, text, under);
            }
            if let Some(at) = selected {
                let mut place = StackStr::<16>::new();
                let _ = write!(place, "{} / {}", at + 1, self.count());
                if FONT10.text_width(place.as_str()) > free {
                    // A long list: the place is written tight so it stays clear of the tag.
                    place = StackStr::new();
                    let _ = write!(place, "{}/{}", at + 1, self.count());
                }
                span.text_right(&FONT10, under.x, under.w - 1, top, place.as_str(), c.text_secondary, under);
            }
        }
    }
}

/// What was read of the card for the screen.
#[derive(Default, PartialEq, Eq, Debug)]
pub struct Loaded {
    /// The place in the list, the place in the index and the game.
    pub rows: Vec<(usize, u32, Game)>,
    /// A picture and its pixels (none: it could not be read).
    pub cover: Option<(u32, Vec<u16>)>,
    /// GB-395: the text that was looked for and what has it.
    pub found: Option<(String, Found)>,
}

/// GB-368: read what the screen is missing. On the console this is the worker's part: the card
/// may take its time, and the buttons must not wait for it.
pub fn read<R: Read + Seek, T: Read + Seek>(wanted: &Wanted, index: &mut Index<R>, list: Option<&ConsoleList>, thumbs: Option<&mut Thumbs<T>>) -> Loaded {
    let rows = wanted
        .rows
        .iter()
        .map(|&(at, ask)| {
            let number = match (ask, list) {
                (Ask::Game(game), _) => Ok(game),
                (Ask::Listed(place), Some(list)) => index.listed(list, place),
                (Ask::Listed(_), None) => Ok(u32::MAX),
            };
            match number.and_then(|n| Ok((n, index.game(n)?))) {
                Ok((n, game)) => (at, n, game),
                Err(_) => (at, u32::MAX, Game::unreadable()),
            }
        })
        .collect();
    let cover = wanted.cover.zip(thumbs).map(|(thumb, thumbs)| {
        let mut pixels = Vec::new();
        if thumbs.read(thumb, &mut pixels).is_err() {
            pixels.clear();
        }
        (thumb, pixels)
    });
    // GB-395: among the games of the console that is listed, or among all.
    let found = wanted.search.as_ref().map(|text| {
        let cores = list.and_then(|l| index.core_id(l.core).and_then(|id| index.cores_of(&id)).ok());
        (text.clone(), index.search(text, cores.as_deref(), games_index::MAX_GAMES as usize).unwrap_or_default())
    });
    Loaded { rows, cover, found }
}

/// GB-390: what to tell the screen of an index that was opened, for all games or for those of
/// the console with core id `console`, and that console's list. `recent`: the games played last,
/// as places in the index. None: the index does not list any game of that console.
pub fn open<R: Read + Seek>(
    index: &mut Index<R>,
    recent: &[u32],
    favorites: &[u32],
    console: Option<&str>,
    thumb: (usize, usize),
) -> std::io::Result<Option<(Opened, Option<ConsoleList>)>> {
    let mut opened = Opened {
        games: index.count(),
        letters: *index.letters(),
        tags: index.tags().to_vec(),
        recent: recent.iter().copied().filter(|&g| g < index.count()).collect(),
        favorites: favorites.iter().copied().filter(|&g| g < index.count()).collect(),
        thumb,
        listed: false,
    };
    opened.favorites.sort_unstable();
    opened.favorites.dedup();
    let Some(id) = console else { return Ok(Some((opened, None))) };
    let cores = index.cores_of(id)?;
    let Some(&core) = cores.first() else { return Ok(None) };
    let Some(list) = index.console(core)?.filter(|l| l.count > 0) else { return Ok(None) };
    opened.games = list.count;
    opened.letters = list.letters;
    opened.listed = true;
    // Of the games played last, those of this console.
    let mut own = Vec::new();
    for &game in &opened.recent {
        if cores.contains(&index.game(game)?.core) {
            own.push(game);
        }
    }
    opened.recent = own;
    let mut own = Vec::new();
    for &game in &opened.favorites {
        if cores.contains(&index.game(game)?.core) {
            own.push(game);
        }
    }
    opened.favorites = own;
    Ok(Some((opened, Some(list))))
}

/// Read what the screen is missing and give it to the screen, at once: the rows that came into
/// view, then the picture of the selected game, which its row names.
pub fn fill<R: Read + Seek, T: Read + Seek>(screen: &mut GamesScreen, index: &mut Index<R>, list: Option<&ConsoleList>, mut thumbs: Option<&mut Thumbs<T>>) {
    for _ in 0..3 {
        let wanted = screen.wanted();
        if wanted == Wanted::default() {
            break;
        }
        screen.put(read(&wanted, index, list, thumbs.as_deref_mut()));
    }
}

thread_local! {
    static SCREEN: RefCell<GamesScreen> = const { RefCell::new(GamesScreen::new()) };
}

/// The Games screen of the UI thread.
pub fn with<R>(f: impl FnOnce(&mut GamesScreen) -> R) -> R {
    SCREEN.with(|screen| f(&mut screen.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const SCREEN: Rect = Rect::new(0, 0, 240, 160);
    const COLORS: Colors<u8> = Colors {
        bg: 1, surface: 2, surface_alt: 3, highlight: 4, border: 5, border_dim: 6, text: 7,
        text_dim: 8, text_secondary: 9, icon: 10, fg: 11, fg_highlight: 12, fg_surface: 13,
        logo_face: 14, logo_shadow: 15, fg_rgba: [16, 0, 0, 255], status_bg: 20, status_fg: 21, icon_dim: 22,
        border_rgb: [23, 0, 0], surface_rgb: [24, 0, 0], track_rgb: [25, 0, 0], level_rgb: [26, 0, 0],
    };

    /// 40 games: "A0 game" .. "T1 game", two per letter, every other one with a picture.
    fn index() -> Index<Cursor<Vec<u8>>> {
        let titles: Vec<String> = (0..40).map(|i| format!("{}{} game", (b'A' + i / 2) as char, i % 2)).collect();
        let paths: Vec<String> = (0..40).map(|i| format!("roms/g{i}.gba")).collect();
        let games: Vec<(&str, u8, &str, u32)> = (0..40)
            .map(|i| (titles[i].as_str(), (i % 2) as u8, paths[i].as_str(), if i % 2 == 0 { (i / 2) as u32 } else { NO_THUMB }))
            .collect();
        Index::open(Cursor::new(games_index::build(&[("Game-Bub.GBA", "GBA"), ("Retro-Bub.MD", "MD")], &games))).unwrap()
    }

    fn thumbs() -> Thumbs<Cursor<Vec<u8>>> {
        let colors: Vec<u16> = (0..20).map(|i| 0x8000 | (i as u16 + 1) << 10).collect();
        Thumbs::open(Cursor::new(games_index::build_thumbs(64, 64, &colors))).unwrap()
    }

    fn shown(recent: Vec<u32>) -> (GamesScreen, Index<Cursor<Vec<u8>>>, Thumbs<Cursor<Vec<u8>>>) {
        let (mut index, mut thumbs) = (index(), thumbs());
        let mut s = GamesScreen::new();
        assert!(s.set_active(true, SCREEN));
        let (opened, _) = open(&mut index, &recent, &[], None, (thumbs.w, thumbs.h)).unwrap().unwrap();
        s.set_index(opened);
        fill(&mut s, &mut index, None, Some(&mut thumbs));
        s.take_dirty();
        (s, index, thumbs)
    }

    fn press(s: &mut GamesScreen, index: &mut Index<Cursor<Vec<u8>>>, thumbs: &mut Thumbs<Cursor<Vec<u8>>>, key: Key) -> Option<Action> {
        let action = s.button(key, true, false);
        fill(s, index, None, Some(thumbs));
        action
    }

    fn title(s: &GamesScreen) -> &str {
        s.list.current().and_then(|at| s.row(at)).map(|r| r.title.as_str()).unwrap_or("")
    }

    #[test]
    fn select_opens_a_search_that_offers_only_the_keys_that_lead_on() {
        let key = |c: u8| games_index::SEARCH_KEYS.iter().position(|&k| k == c).unwrap();
        let (mut s, mut index, mut thumbs) = shown(vec![]);
        for _ in 0..9 {
            press(&mut s, &mut index, &mut thumbs, Key::Down);
        }
        assert_eq!(s.search_key(), Some(Action::View));
        // The card is asked for the text before any row.
        assert_eq!(s.wanted(), Wanted { search: Some(String::new()), ..Wanted::default() });
        assert_eq!(s.search_at(), None);
        fill(&mut s, &mut index, None, Some(&mut thumbs));
        assert_eq!((s.title().as_str(), s.hit_count, s.count(), s.search_at()), ("Search", 40, 40, Some(0)));
        // Six rows of results, right of the keys; no picture.
        assert_eq!((s.view(), s.rows.len(), s.cover_box().w), (Rect::new(94, 39, 142, 96), 6, 0));
        // "A0 game" .. "T1 game": A-T, 0 and 1, and the letters of "game"; no U, no 2, no space
        // at the start.
        assert!(s.key_on(key(b'T')) && s.key_on(key(b'M')) && s.key_on(key(b'1')));
        assert!(!s.key_on(key(b'U')) && !s.key_on(key(b'2')) && !s.key_on(KEY_SPACE) && !s.key_on(KEY_DELETE));
        // Down from A: G (the same column); right: H.
        press(&mut s, &mut index, &mut thumbs, Key::Down);
        press(&mut s, &mut index, &mut thumbs, Key::Right);
        assert_eq!(s.key, key(b'H'));
        // K, then A to type it: only "K0 game" and "K1 game" have it, and 0 or 1 come next.
        press(&mut s, &mut index, &mut thumbs, Key::Right);
        press(&mut s, &mut index, &mut thumbs, Key::Right);
        press(&mut s, &mut index, &mut thumbs, Key::Right);
        assert_eq!(s.key, key(b'K'));
        assert_eq!(s.button(Key::A, true, false), None);
        assert_eq!(s.wanted(), Wanted { search: Some("K".to_string()), ..Wanted::default() });
        // Until the card has answered, no other letter is taken.
        s.button(Key::A, true, false);
        assert_eq!(s.text, "K");
        fill(&mut s, &mut index, None, Some(&mut thumbs));
        assert_eq!((s.hits.as_slice(), s.hit_count, s.next), (&[20u32, 21][..], 2, 1 << key(b'0') | 1 << key(b'1')));
        // K leads nowhere now: the first key that does is selected.
        assert_eq!((s.key, s.in_results), (key(b'0'), false));
        press(&mut s, &mut index, &mut thumbs, Key::Up);
        assert_eq!(s.key, key(b'0'));
        press(&mut s, &mut index, &mut thumbs, Key::Down);
        assert_eq!(s.key, KEY_DELETE);
        // Up from the delete key: the nearest key of the row above that can be pressed.
        press(&mut s, &mut index, &mut thumbs, Key::Up);
        assert_eq!((s.key, s.in_results), (key(b'1'), false));
        // Right of the last key (or Y) are the games found, listed as any others: seven rows and
        // the picture.
        assert_eq!(press(&mut s, &mut index, &mut thumbs, Key::Right), Some(Action::View));
        assert!(s.in_results);
        assert_eq!((s.title().as_str(), s.view().h, s.cover_box().w), ("K: 2 games", 112, 68));
        assert_eq!(s.cover, Some(10));
        // Y and the letters of L and R are for the list of all games.
        assert_eq!(press(&mut s, &mut index, &mut thumbs, Key::Y), None);
        press(&mut s, &mut index, &mut thumbs, Key::R);
        assert_eq!(title(&s), "K0 game");
        press(&mut s, &mut index, &mut thumbs, Key::Down);
        assert_eq!(title(&s), "K1 game");
        assert_eq!(press(&mut s, &mut index, &mut thumbs, Key::X), Some(Action::Favorite(21, true)));
        assert_eq!(press(&mut s, &mut index, &mut thumbs, Key::A), Some(Action::Run(21)));
        s.set_starting(false);
        // B: the keys again; B: the letter goes; B: the search closes, and the list is where it was.
        assert_eq!(press(&mut s, &mut index, &mut thumbs, Key::B), Some(Action::View));
        assert!(!s.in_results);
        assert_eq!((s.title().as_str(), s.text.as_str(), s.view().h), ("Search", "K", 96));
        assert_eq!(press(&mut s, &mut index, &mut thumbs, Key::Y), Some(Action::View));
        // Select from the list of the games found: all the games, where they were left.
        assert_eq!(s.search_key(), Some(Action::View));
        fill(&mut s, &mut index, None, Some(&mut thumbs));
        assert_eq!((s.title().as_str(), title(&s)), ("Games", "E1 game"));
        s.search_key();
        fill(&mut s, &mut index, None, Some(&mut thumbs));
        s.type_key(key(b'K'));
        fill(&mut s, &mut index, None, Some(&mut thumbs));
        assert_eq!(press(&mut s, &mut index, &mut thumbs, Key::B), None);
        assert_eq!((s.text.as_str(), s.hit_count), ("", 40));
        assert_eq!(press(&mut s, &mut index, &mut thumbs, Key::B), Some(Action::View));
        assert_eq!((s.title().as_str(), title(&s), s.count()), ("Games", "E1 game", 40));
        assert!(s.is_favorite(21));
        // GB-399: after the last character there is to type, the games are listed at once; Left
        // goes back to the keys as B does, and deleting does not list them again.
        s.search_key();
        fill(&mut s, &mut index, None, Some(&mut thumbs));
        for c in [b'K', b'1', b' ', b'G', b'A', b'M'] {
            assert!(!s.in_results);
            s.type_key(key(c));
            fill(&mut s, &mut index, None, Some(&mut thumbs));
        }
        assert!(!s.in_results);
        s.type_key(key(b'E'));
        fill(&mut s, &mut index, None, Some(&mut thumbs));
        assert_eq!((s.in_results, s.title().as_str(), title(&s), s.cover_box().w), (true, "K1 GAME: 1 game", "K1 game", 68));
        assert_eq!(press(&mut s, &mut index, &mut thumbs, Key::Left), Some(Action::View));
        assert_eq!((s.in_results, s.key), (false, KEY_DELETE));
        press(&mut s, &mut index, &mut thumbs, Key::B);
        assert_eq!((s.in_results, s.text.as_str()), (false, "K1 GAM"));
        assert_eq!(s.search_key(), Some(Action::View));
        // Select closes it too.
        assert_eq!(s.search_key(), Some(Action::View));
        assert_eq!(s.search_key(), Some(Action::View));
        assert_eq!(s.title(), "Games");
    }

    #[test]
    fn a_console_is_searched_alone() {
        let (mut index, mut thumbs) = (index(), thumbs());
        let mut s = GamesScreen::new();
        s.set_console(Some(Console { id: "Retro-Bub.MD".into(), name: "Mega Drive".into() }));
        assert!(s.set_active(true, SCREEN));
        let (opened, list) = open(&mut index, &[], &[], Some("Retro-Bub.MD"), (thumbs.w, thumbs.h)).unwrap().unwrap();
        s.set_index(opened);
        fill(&mut s, &mut index, list.as_ref(), Some(&mut thumbs));
        s.search_key();
        fill(&mut s, &mut index, list.as_ref(), Some(&mut thumbs));
        // The odd games are the Mega Drive's: "A1 game" .. "T1 game", so no 0 to type.
        assert_eq!((s.title().as_str(), s.hit_count), ("Mega Drive - Search", 20));
        assert!(s.key_on(27) && !s.key_on(26));
    }

    #[test]
    fn x_marks_a_favorite_and_y_lists_the_favorites() {
        let (mut s, mut index, mut thumbs) = shown(vec![]);
        assert_eq!(s.title(), "Games");
        for _ in 0..3 {
            press(&mut s, &mut index, &mut thumbs, Key::Down);
        }
        assert_eq!(press(&mut s, &mut index, &mut thumbs, Key::X), Some(Action::Favorite(3, true)));
        press(&mut s, &mut index, &mut thumbs, Key::Right);
        assert_eq!(press(&mut s, &mut index, &mut thumbs, Key::X), Some(Action::Favorite(10, true)));
        // Held, X does nothing more.
        assert_eq!(s.button(Key::X, true, true), None);
        assert!(s.is_favorite(3) && s.is_favorite(10) && !s.is_favorite(4));
        // The star takes its room from the title.
        assert_eq!(s.title_width(4) - s.title_width(3), STAR_ROOM);
        assert_eq!(press(&mut s, &mut index, &mut thumbs, Key::Y), Some(Action::View));
        assert_eq!((s.title().as_str(), s.count(), title(&s)), ("Games - Favorites (2)", 2, "B1 game"));
        // L and R have no letters to go to here.
        press(&mut s, &mut index, &mut thumbs, Key::R);
        assert_eq!(title(&s), "B1 game");
        // X: the game leaves the list and the next one is selected.
        assert_eq!(press(&mut s, &mut index, &mut thumbs, Key::X), Some(Action::Favorite(3, false)));
        assert_eq!((s.title().as_str(), title(&s)), ("Games - Favorites (1)", "F0 game"));
        assert_eq!(press(&mut s, &mut index, &mut thumbs, Key::A), Some(Action::Run(10)));
        s.set_starting(false);
        assert_eq!(press(&mut s, &mut index, &mut thumbs, Key::X), Some(Action::Favorite(10, false)));
        // None left: only Y and B do anything.
        assert_eq!((s.count(), press(&mut s, &mut index, &mut thumbs, Key::A)), (0, None));
        assert_eq!(press(&mut s, &mut index, &mut thumbs, Key::Y), Some(Action::View));
        // All the games, where the list was left.
        assert_eq!((s.title().as_str(), title(&s)), ("Games", "F0 game"));
    }

    #[test]
    fn the_favorites_of_the_card_are_those_of_the_console() {
        let (mut index, mut thumbs) = (index(), thumbs());
        let mut s = GamesScreen::new();
        s.set_console(Some(Console { id: "Retro-Bub.MD".into(), name: "Mega Drive".into() }));
        assert!(s.set_active(true, SCREEN));
        // As written on the card: in the order they were marked, one of them of another console,
        // one that the index does not have.
        let (opened, list) = open(&mut index, &[], &[9, 2, 5, 400, 5], Some("Retro-Bub.MD"), (thumbs.w, thumbs.h)).unwrap().unwrap();
        assert_eq!(opened.favorites, [5, 9]);
        s.set_index(opened);
        fill(&mut s, &mut index, list.as_ref(), Some(&mut thumbs));
        s.button(Key::Y, true, false);
        fill(&mut s, &mut index, list.as_ref(), Some(&mut thumbs));
        assert_eq!((s.title().as_str(), title(&s)), ("Mega Drive - Favorites (2)", "C1 game"));
        let (opened, _) = open(&mut index, &[], &[9, 2, 5, 400, 5], None, (0, 0)).unwrap().unwrap();
        assert_eq!(opened.favorites, [2, 5, 9]);
    }

    #[test]
    fn a_held_button_goes_faster_and_shows_the_letter() {
        let (mut s, mut index, mut thumbs) = shown(vec![]);
        press(&mut s, &mut index, &mut thumbs, Key::Down);
        assert_eq!((s.letter, s.animating()), (None, false));
        // Nine repeats go a row each, the next ones two.
        for _ in 0..9 {
            s.button(Key::Down, true, true);
        }
        assert_eq!((s.list.current(), s.letter), (Some(10), None));
        s.take_dirty();
        s.button(Key::Down, true, true);
        fill(&mut s, &mut index, None, Some(&mut thumbs));
        assert_eq!((s.list.current(), s.letter, title(&s)), (Some(12), Some('G'), "G0 game"));
        assert!(s.animating());
        // The letter is drawn in its plate, over the rows.
        let plate = s.letter_box();
        let mut line = [0u8; 240];
        s.paint(plate.y + plate.h / 2, 0, &mut line, &COLORS);
        assert_eq!(line[plate.x as usize + 1], COLORS.surface);
        assert!(line[plate.x as usize..plate.right() as usize].contains(&COLORS.fg_surface));
        for _ in 0..40 {
            s.button(Key::Down, true, true);
        }
        // It stops at the last game.
        assert_eq!((s.list.current(), s.letter), (Some(39), Some('T')));
        // A new press goes one row again; the letter leaves a moment after the last fast step.
        s.take_dirty();
        s.tick(LETTER_MS - 1);
        assert!(s.letter.is_some() && s.take_dirty().as_slice().is_empty());
        s.tick(1);
        assert_eq!((s.letter, s.take_dirty().as_slice()), (None, &[plate.inset(-2)][..]));
        press(&mut s, &mut index, &mut thumbs, Key::Up);
        assert_eq!((s.list.current(), s.letter), (Some(38), None));
        // L and R show the letter they went to; among the games played last there is none.
        press(&mut s, &mut index, &mut thumbs, Key::L);
        assert_eq!((title(&s), s.letter), ("S0 game", Some('S')));
        let (mut s, mut index, mut thumbs) = shown(vec![7]);
        press(&mut s, &mut index, &mut thumbs, Key::R);
        assert_eq!((title(&s), s.letter), ("A0 game", Some('A')));
        press(&mut s, &mut index, &mut thumbs, Key::L);
        assert_eq!(s.letter, None);
    }

    #[test]
    fn only_the_rows_in_view_are_kept() {
        let (mut s, mut index, mut thumbs) = shown(vec![]);
        // 240 x 160: the window is seven whole rows.
        assert_eq!(s.view().h, 112);
        assert_eq!(s.rows.len(), 7);
        assert_eq!(title(&s), "A0 game");
        assert_eq!(s.wanted(), Wanted::default());
        for _ in 0..20 {
            press(&mut s, &mut index, &mut thumbs, Key::Down);
        }
        assert_eq!(title(&s), "K0 game");
        assert!(s.rows.len() <= 8);
        // Up from the first row goes to the last game.
        let (mut s, mut index, mut thumbs) = shown(vec![]);
        press(&mut s, &mut index, &mut thumbs, Key::Up);
        assert_eq!(title(&s), "T1 game");
    }

    #[test]
    fn the_games_played_last_come_first_and_start_as_any_other() {
        let (mut s, mut index, mut thumbs) = shown(vec![17, 4, 99]);
        // A place the index does not have is left out.
        assert_eq!(s.count(), 42);
        assert_eq!(title(&s), "I1 game");
        assert_eq!(press(&mut s, &mut index, &mut thumbs, Key::A), Some(Action::Run(17)));
        // While it starts, the buttons do nothing.
        assert_eq!(press(&mut s, &mut index, &mut thumbs, Key::Down), None);
        assert_eq!(title(&s), "I1 game");
        s.set_starting(false);
        press(&mut s, &mut index, &mut thumbs, Key::Down);
        press(&mut s, &mut index, &mut thumbs, Key::Down);
        assert_eq!(title(&s), "A0 game");
        assert_eq!(press(&mut s, &mut index, &mut thumbs, Key::A), Some(Action::Run(0)));
    }

    #[test]
    fn l_and_r_go_from_letter_to_letter() {
        let (mut s, mut index, mut thumbs) = shown(vec![5]);
        // From the games played last, R goes to the first of all games.
        press(&mut s, &mut index, &mut thumbs, Key::R);
        assert_eq!(title(&s), "A0 game");
        press(&mut s, &mut index, &mut thumbs, Key::R);
        assert_eq!(title(&s), "B0 game");
        press(&mut s, &mut index, &mut thumbs, Key::Down);
        press(&mut s, &mut index, &mut thumbs, Key::R);
        assert_eq!(title(&s), "C0 game");
        press(&mut s, &mut index, &mut thumbs, Key::Down);
        // From inside a letter, L goes to its first game, then to the letter before.
        press(&mut s, &mut index, &mut thumbs, Key::L);
        assert_eq!(title(&s), "C0 game");
        press(&mut s, &mut index, &mut thumbs, Key::L);
        assert_eq!(title(&s), "B0 game");
        press(&mut s, &mut index, &mut thumbs, Key::L);
        press(&mut s, &mut index, &mut thumbs, Key::L);
        // From the first game, L goes to the games played last (game 5 here).
        assert_eq!(title(&s), "C1 game");
        assert_eq!(s.list.current(), Some(0));
        // R stops at the last letter.
        for _ in 0..30 {
            press(&mut s, &mut index, &mut thumbs, Key::R);
        }
        assert_eq!(title(&s), "T0 game");
    }

    #[test]
    fn a_step_draws_two_rows_and_the_picture_not_the_lines_between() {
        let (mut s, mut index, mut thumbs) = shown(vec![]);
        s.take_dirty();
        press(&mut s, &mut index, &mut thumbs, Key::Down);
        let (view, cover) = (s.view(), s.cover_box());
        let rows = Rect::new(view.x, view.y, view.w, 2 * ROW);
        let picture = Rect::new(cover.x, cover.y, cover.w, cover.h + 17);
        let areas = s.take_dirty();
        assert_eq!(areas.as_slice(), [rows, picture]);
        // Under a third of the screen (it was the lines of the picture, all of their width).
        let pixels: i32 = areas.as_slice().iter().map(|a| a.w * a.h).sum();
        assert!(pixels * 3 < 240 * 160, "{pixels}");
        // A list that scrolls: the lines of the list; the picture is in them.
        for _ in 0..12 {
            press(&mut s, &mut index, &mut thumbs, Key::Down);
        }
        assert!(s.list.scroll() > 0);
        let list = s.container();
        assert_eq!(s.take_dirty().as_slice(), [Rect::new(0, list.y, 240, list.h)]);
    }

    #[test]
    fn a_console_lists_only_its_games() {
        let (mut index, mut thumbs) = (index(), thumbs());
        let mut s = GamesScreen::new();
        s.set_console(Some(Console { id: "Retro-Bub.MD".into(), name: "Mega Drive".into() }));
        assert!(s.set_active(true, SCREEN));
        assert_eq!(Some(s.title().as_str()), Some("Mega Drive"));
        // Games 3 and 4 were played last: only 3 is a Mega Drive game (the odd ones are).
        let (opened, list) = open(&mut index, &[4, 3], &[], Some("Retro-Bub.MD"), (thumbs.w, thumbs.h)).unwrap().unwrap();
        assert_eq!((opened.games, opened.listed, opened.recent.as_slice()), (20, true, &[3u32][..]));
        s.set_index(opened);
        fill(&mut s, &mut index, list.as_ref(), Some(&mut thumbs));
        assert_eq!(Some(s.title().as_str()), Some("Mega Drive: 20 games"));
        assert_eq!(s.count(), 21);
        // The game played last, then the console's games in the order of the index.
        let titles: Vec<&str> = (0..4).map(|at| s.row(at).unwrap().title.as_str()).collect();
        assert_eq!(titles, ["B1 game", "A1 game", "B1 game", "C1 game"]);
        // R: the next letter that has games of this console.
        s.button(Key::R, true, false);
        fill(&mut s, &mut index, list.as_ref(), Some(&mut thumbs));
        assert_eq!(title(&s), "A1 game");
        s.button(Key::R, true, false);
        fill(&mut s, &mut index, list.as_ref(), Some(&mut thumbs));
        assert_eq!(title(&s), "B1 game");
        // A starts the game by its place in the index; B goes back to the consoles.
        assert_eq!(s.button(Key::A, true, false), Some(Action::Run(3)));
        s.set_starting(false);
        assert_eq!(s.button(Key::B, true, false), Some(Action::Consoles));

        // A console the index has no games of, or an index without lists: nothing to show.
        assert_eq!(open(&mut index, &[], &[], Some("Nobody.None"), (0, 0)).unwrap(), None);
    }

    #[test]
    fn the_picture_follows_the_selected_game() {
        let (mut s, mut index, mut thumbs) = shown(vec![]);
        assert_eq!(s.cover, Some(0));
        let cover = s.cover_box();
        assert_eq!(cover, Rect::new(168, 20, 68, 68));
        let mut px = [0u8; 240];
        s.paint(cover.y + 10, 0, &mut px, &COLORS);
        // Picture 0 is red 1 of 31: 8 of 255.
        assert_eq!(px[(cover.x + 2) as usize], 8);
        assert_eq!(px[(cover.x + 1) as usize], COLORS.surface);
        // The plate's corners are round.
        s.paint(cover.y, 0, &mut px, &COLORS);
        assert_eq!(px[cover.x as usize], COLORS.bg);
        s.paint(cover.y + 10, 0, &mut px, &COLORS);
        // The next game has none.
        press(&mut s, &mut index, &mut thumbs, Key::Down);
        assert_eq!(s.cover, Some(NO_THUMB));
        s.paint(cover.y + 10, 0, &mut px, &COLORS);
        assert_eq!(px[(cover.x + 4) as usize], COLORS.surface);
        press(&mut s, &mut index, &mut thumbs, Key::Down);
        assert_eq!(s.cover, Some(1));
    }

    #[test]
    fn home_leaves_on_its_release() {
        // GB-365: the console gives a screen only the release of Home.
        let (mut s, _index, _thumbs) = shown(Vec::new());
        assert_eq!(s.button(Key::Home, true, false), None);
        assert_eq!(s.button(Key::Home, false, false), Some(Action::MainMenu));
        assert_eq!(s.button(Key::B, false, false), None);
        assert_eq!(s.button(Key::B, true, false), Some(Action::MainMenu));
    }

    #[test]
    fn what_was_read_for_a_list_that_moved_on_is_not_shown() {
        // GB-368: the card is read by the worker, and the answer may come late.
        let (mut s, mut index, mut thumbs) = shown(Vec::new());
        press(&mut s, &mut index, &mut thumbs, Key::Down);
        let (cover, pixels) = (s.cover, s.cover_px.clone());
        // The picture of a game the list has left since.
        s.put(Loaded { rows: Vec::new(), cover: Some((u32::MAX - 1, vec![0; 4])), found: None });
        assert_eq!((s.cover, &s.cover_px), (cover, &pixels));
        // Nothing is missing, so nothing is asked for again.
        assert_eq!(s.wanted(), Wanted::default());
    }

    #[test]
    fn without_an_index_the_screen_says_so_and_can_be_left() {
        let mut s = GamesScreen::new();
        assert!(s.set_active(true, SCREEN));
        assert_eq!(s.button(Key::A, true, false), None);
        s.set_missing();
        assert_eq!(s.button(Key::A, true, false), None);
        assert_eq!(s.button(Key::Down, true, false), None);
        assert_eq!(s.button(Key::B, true, false), Some(Action::MainMenu));
        // Left, it keeps nothing.
        let (mut s, _, _) = shown(vec![3]);
        s.set_active(false, SCREEN);
        assert!(s.rows.is_empty() && s.cover_px.is_empty() && s.recent.is_empty());
    }

    #[test]
    fn without_pictures_the_list_has_all_of_the_width() {
        let mut index = index();
        let mut s = GamesScreen::new();
        s.set_active(true, SCREEN);
        s.set_index(open(&mut index, &[], &[], None, (0, 0)).unwrap().unwrap().0);
        fill(&mut s, &mut index, None, None::<&mut Thumbs<Cursor<Vec<u8>>>>);
        assert_eq!(s.container().w, 232);
        assert_eq!(s.wanted(), Wanted::default());
    }

    #[test]
    fn a_long_title_scrolls_on_the_selected_row() {
        let long = "A very long title of a game that does not fit its row at all";
        let mut index =
            Index::open(Cursor::new(games_index::build(&[("Game-Bub.GBA", "GBA")], &[(long, 0, "a.gba", NO_THUMB)]))).unwrap();
        let mut s = GamesScreen::new();
        s.set_active(true, SCREEN);
        let mut opened = open(&mut index, &[], &[], None, (64, 64)).unwrap().unwrap().0;
        opened.games = 1;
        s.set_index(opened);
        fill(&mut s, &mut index, None, None::<&mut Thumbs<Cursor<Vec<u8>>>>);
        s.take_dirty();
        assert!(s.animating());
        s.tick(900);
        assert!(s.take_dirty().is_empty());
        s.tick(200);
        let view = s.view();
        assert_eq!(s.take_dirty().as_slice(), [Rect::new(view.x, view.y, view.w, ROW)]);
    }
}
