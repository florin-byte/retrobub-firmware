//! GB-325, GB-326: the Cores screen (the list of cores, a core's details, the file list, the core
//! error), held and drawn by the firmware.
//!
//! In Slint it was five components with a model row per core and per file; the list of cores alone
//! kept 42 KB and a folder of 300 files up to 55 KB. Here the screen is this struct: the cores, the
//! names of the files in one block, which part is open and what is selected. It takes the buttons,
//! says what the firmware has to do (`Action`), and draws itself one screen line at a time, under
//! what lies over it (the status bar, the power menu, notifications).
//!
//! GB-349: in the Easy menu (a setting) the list of cores is a row of consoles: the picture of the
//! selected one in the middle, its neighbors at the sides, its name under it; A runs the core
//! at once, without the page of its details.
//!
//! It has no hardware in it, so all of it runs in the tests on the PC. It looks and
//! moves as the Slint screen did; the harness compares the two pixel by pixel.

use core::cell::RefCell;

use super::console_art;
use super::draw::{Pixel, Rect, Span, StackStr, FONT10, FONT12, FONT12B};
use super::game_screen::Key;
use super::list::{marquee, List, MARQUEE_STEP_MS};
pub use super::widgets::Colors;
use super::widgets::{self, BTN_A, BTN_B, BTN_HOME, GAP, HINT, LINE, STATUS};

const FILE_ROW: i32 = 16;
const CORE_ROW: i32 = 20;
const BUTTON: i32 = 22;
/// The widest a file name is drawn.
const NAME_MAX: i32 = 250;

const FOLDER: [u8; 8] = [0x00, 0xF0, 0x8F, 0x81, 0x81, 0x81, 0x81, 0xFF];
const NOPE: [u8; 8] = [0x3C, 0x42, 0x85, 0x89, 0x91, 0xA1, 0x42, 0x3C];
const ASK: [&str; 2] = ["Play", "Dual Core Link"];

pub struct Core {
    pub id: String,
    pub name: String,
    pub author: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Blank,
    Folder,
    /// The row that stands for "no file".
    Nope,
}

/// The names of a folder, packed into pieces of 4 KB: a `String` per name is a block of the heap per
/// file, and one block for all of them may be larger than any free place of a fragmented heap.
struct Files {
    pieces: Vec<String>,
    entries: Vec<Entry>,
}

/// Where a name is: its piece and its bytes there.
struct Entry {
    piece: u16,
    start: u16,
    end: u16,
    icon: Icon,
}

const PIECE: usize = 4096;

impl Files {
    const fn new() -> Self {
        Files { pieces: Vec::new(), entries: Vec::new() }
    }

    fn clear(&mut self) {
        *self = Files::new();
    }

    fn len(&self) -> usize {
        self.entries.len()
    }

    fn push(&mut self, name: &str, icon: Icon) {
        // A name longer than a piece's offsets can say is cut (no file system has such names).
        let mut end = name.len().min(u16::MAX as usize);
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        let name = &name[..end];
        if self.pieces.last().is_none_or(|piece| piece.len() + name.len() > piece.capacity().min(u16::MAX as usize)) {
            self.pieces.push(String::with_capacity(PIECE.max(name.len())));
        }
        let piece = self.pieces.len() - 1;
        let text = &mut self.pieces[piece];
        let start = text.len();
        // A line break in a name has no place on a row.
        text.extend(name.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }));
        self.entries.push(Entry { piece: piece as u16, start: start as u16, end: text.len() as u16, icon });
    }

    fn name(&self, index: usize) -> &str {
        let Some(entry) = self.entries.get(index) else { return "" };
        &self.pieces[entry.piece as usize][entry.start as usize..entry.end as usize]
    }

    fn icon(&self, index: usize) -> Option<Icon> {
        self.entries.get(index).map(|entry| entry.icon)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sub {
    List,
    Detail,
    Files,
    Error,
}

/// What the firmware has to do after a button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// Read the list of cores from the card.
    FetchCores,
    /// Run the core of this row.
    Run(usize),
    /// GB-390: A on a console of the Easy menu: show the games of the core of this row.
    Games(usize),
    /// A on a row of the file list.
    FileChosen(usize),
    /// B in the file list: the folder above.
    FileUp,
    /// The answer to "Play / Dual Core Link": 0, 1, or -1 for neither.
    FileAnswer(i8),
    /// The file list was left without a file.
    FileCancel,
    /// Back to the main menu.
    MainMenu,
}

pub struct CoresScreen {
    active: bool,
    screen: Rect,
    sub: Sub,
    cores: Vec<Core>,
    core_list: List,
    /// The core whose details are open.
    selected: usize,
    /// In the details: "Back" has the focus, not "Run Core".
    detail_back: bool,
    files: Files,
    file_list: List,
    path: String,
    loading: bool,
    file_error: String,
    /// The focused answer of "Play / Dual Core Link", while it is asked.
    ask: Option<usize>,
    error: String,
    /// Since the selected row changed: the clock of its scrolling text.
    marquee_ms: u32,
    /// The offsets last drawn, to redraw only when the text has moved.
    marquee_at: (i32, i32),
    /// Screen lines to draw again, end exclusive.
    dirty: Option<(i32, i32)>,
    /// GB-349: the Easy menu: the cores as a row of consoles.
    easy: bool,
    /// The picture the card has for a core (its place in the list, width, height, pixels; no
    /// pixels: the card has none and the firmware draws its own).
    picture: Option<(usize, i32, i32, Vec<u16>)>,
    /// GB-408: how many games the index of the card has for each core, as far as it was asked
    /// (none: not known, or the card has no index).
    games: Vec<Option<u32>>,
    /// The core whose picture was asked for and has not come yet.
    asked: Option<usize>,
}

impl CoresScreen {
    pub const fn new() -> Self {
        CoresScreen {
            active: false,
            screen: Rect::new(0, 0, 0, 0),
            sub: Sub::List,
            cores: Vec::new(),
            core_list: List::new(true),
            selected: 0,
            detail_back: false,
            files: Files::new(),
            file_list: List::new(true),
            path: String::new(),
            loading: false,
            file_error: String::new(),
            ask: None,
            error: String::new(),
            marquee_ms: 0,
            marquee_at: (0, 0),
            dirty: None,
            easy: false,
            picture: None,
            games: Vec::new(),
            asked: None,
        }
    }

    /// The Classic list of cores or the consoles of the Easy menu.
    pub fn set_easy(&mut self, easy: bool) {
        if self.easy != easy {
            self.easy = easy;
            if easy && self.sub == Sub::Detail {
                self.sub = Sub::List;
            }
            self.picture = None;
            self.asked = None;
            self.mark_all();
        }
    }

    /// The core whose picture is to be looked for on the card: the selected console, once.
    pub fn wanted_picture(&self) -> Option<usize> {
        if !self.active || !self.easy || self.sub != Sub::List {
            return None;
        }
        let current = self.core_list.current().filter(|&i| i < self.cores.len())?;
        (self.picture.as_ref().map(|p| p.0) != Some(current) && self.asked != Some(current)).then_some(current)
    }

    /// The picture of the core at `index` is being read: it is not asked for again.
    pub fn picture_asked(&mut self, index: usize) {
        self.asked = Some(index);
    }

    /// What the card has for the core at `index`: a picture no larger than the place of one, or
    /// nothing.
    pub fn set_picture(&mut self, index: usize, picture: Option<(usize, usize, Vec<u16>)>) {
        if self.asked == Some(index) {
            self.asked = None;
        }
        // The answer for a console that was left meanwhile is not kept.
        if !self.active || self.core_list.current() != Some(index) {
            return;
        }
        let (max_w, max_h) = (console_art::W * self.scale(), console_art::H * self.scale());
        self.picture = Some(match picture {
            Some((w, h, px)) if w as i32 <= max_w && h as i32 <= max_h && px.len() == w * h => (index, w as i32, h as i32, px),
            _ => (index, 0, 0, Vec::new()),
        });
        self.mark_all();
    }

    /// GB-408: how many games the card's index lists for the core at `index`.
    pub fn set_games(&mut self, index: usize, games: Option<u32>) {
        if let Some(place) = self.games.get_mut(index) {
            if *place != games {
                *place = games;
                if self.active && self.easy && self.core_list.current() == Some(index) {
                    self.mark_all();
                }
            }
        }
    }

    /// GB-408: the line under a console's name: when it came out and how many games the card has
    /// for it, each only if known ("Released 1989 · 312 games").
    fn console_line(&self, index: usize) -> StackStr<40> {
        use core::fmt::Write as _;
        let mut line = StackStr::<40>::new();
        let year = console_art::year(&self.cores[index].id);
        if let Some(year) = year {
            let _ = write!(line, "Released {year}");
        }
        if let Some(games) = self.games.get(index).copied().flatten().filter(|&n| n > 0) {
            let _ = write!(line, "{}{} game{}", if year.is_some() { " \u{B7} " } else { "" }, games, if games == 1 { "" } else { "s" });
        }
        line
    }

    // ---- what the firmware tells the screen ----

    /// The Cores screen is the one shown, or not any more. Shown anew, it opens on the list of cores
    /// (or on the error that brought it up).
    pub fn set_active(&mut self, active: bool, screen: Rect) -> Option<Action> {
        if active == self.active && (!active || screen == self.screen) {
            return None;
        }
        let entered = active && !self.active;
        self.active = active;
        self.screen = screen;
        if !active {
            // The names of the last folder are not kept while a game runs.
            self.picture = None;
            self.asked = None;
            self.files.clear();
            self.file_list.reset(0, None, FILE_ROW, 0);
            self.dirty = None;
            return None;
        }
        self.mark_all();
        if !entered {
            self.resize();
            return None;
        }
        self.files.clear();
        self.file_list.reset(0, None, FILE_ROW, 0);
        self.path.clear();
        self.loading = false;
        self.file_error.clear();
        self.ask = None;
        self.sub = if self.error.is_empty() { Sub::List } else { Sub::Error };
        self.resize();
        self.restart_marquee();
        self.cores.is_empty().then_some(Action::FetchCores)
    }

    pub fn active(&self) -> bool {
        self.active
    }

    pub fn sub(&self) -> Sub {
        self.sub
    }

    /// The cores of the card, with the one to select.
    pub fn set_cores(&mut self, cores: Vec<Core>, selected: usize) {
        self.cores = cores;
        self.games = vec![None; self.cores.len()];
        let visible = self.list_view(false).h;
        self.core_list.reset(self.cores.len(), Some(selected), CORE_ROW, visible);
        self.restart_marquee();
        self.mark_all();
    }

    pub fn core(&self, index: usize) -> Option<&Core> {
        self.cores.get(index)
    }

    /// A core asks for a file: the file list opens, empty, until the folder has been read.
    pub fn files_begin(&mut self) {
        self.sub = Sub::Files;
        self.files.clear();
        self.file_list.reset(0, None, FILE_ROW, 0);
        self.loading = true;
        self.ask = None;
        self.restart_marquee();
        self.mark_all();
    }

    /// The folder's rows (an empty name is the "no file" row; `true` marks a folder), with the one
    /// to select.
    pub fn set_files(&mut self, files: Vec<(String, bool)>, selected: usize) {
        // The old folder goes first, and each name of the new one as soon as it is packed.
        self.files.clear();
        let mut list = Files::new();
        list.entries.reserve_exact(files.len());
        for (name, folder) in files {
            if name.is_empty() {
                list.push("[No Selection]", Icon::Nope);
            } else {
                list.push(&name, if folder { Icon::Folder } else { Icon::Blank });
            }
        }
        if let Some(last) = list.pieces.last_mut() {
            last.shrink_to_fit();
        }
        self.files = list;
        let visible = self.list_view(true).h;
        self.file_list.reset(self.files.len(), Some(selected), FILE_ROW, visible);
        self.loading = false;
        self.restart_marquee();
        self.mark_all();
    }

    /// Row `index` of the file list: its name and what it is.
    pub fn file(&self, index: usize) -> Option<(&str, Icon)> {
        self.files.icon(index).map(|icon| (self.files.name(index), icon))
    }

    /// The folder shown above the file list.
    pub fn set_path(&mut self, path: &str) {
        if self.path != path {
            self.path.clear();
            self.path.push_str(path);
            self.mark_all();
        }
    }

    pub fn set_loading(&mut self, loading: bool) {
        if self.loading != loading {
            self.loading = loading;
            self.mark_all();
        }
    }

    /// The chosen file could not be used: said over the file list until A or B.
    pub fn set_file_error(&mut self, error: String) {
        self.loading = false;
        self.file_error = error;
        self.mark_all();
    }

    /// Ask "Play / Dual Core Link" over the file list, or stop asking.
    pub fn set_ask(&mut self, ask: bool) {
        if ask != self.ask.is_some() {
            self.ask = ask.then_some(0);
            self.mark_all();
        }
    }

    /// A core could not be started: the error page, until A or B.
    pub fn set_error(&mut self, error: String) {
        self.error = error;
        self.sub = Sub::Error;
        self.mark_all();
    }

    // ---- buttons ----

    /// A button was pressed (`repeat`: it is held) or released.
    pub fn button(&mut self, key: Key, pressed: bool, repeat: bool) -> Option<Action> {
        if !self.active {
            return None;
        }
        match self.sub {
            Sub::List => self.list_button(key, pressed, repeat),
            Sub::Detail => self.detail_button(key, pressed, repeat),
            Sub::Files => self.files_button(key, pressed, repeat),
            Sub::Error => {
                if pressed && matches!(key, Key::A | Key::B) {
                    self.error.clear();
                    self.open_detail();
                    return Some(Action::FileCancel);
                }
                None
            }
        }
    }

    fn list_button(&mut self, key: Key, pressed: bool, repeat: bool) -> Option<Action> {
        if !pressed {
            return None;
        }
        // GB-366: a card without cores leaves an empty list, which B leaves (the Slint screen
        // had no button at all there).
        if self.cores.is_empty() {
            return (key == Key::B && !repeat).then_some(Action::MainMenu);
        }
        let visible = self.view().h;
        let before = self.core_list;
        if self.easy {
            match key {
                Key::Left => self.core_list.up(CORE_ROW, visible),
                Key::Right => self.core_list.down(CORE_ROW, visible),
                Key::A if !repeat => {
                    if let Some(current) = self.core_list.current() {
                        self.selected = current;
                        return Some(Action::Games(current));
                    }
                }
                Key::B => return Some(Action::MainMenu),
                _ => {}
            }
            if before != self.core_list {
                self.mark_all();
            }
            return None;
        }
        match key {
            Key::Up => self.core_list.up(CORE_ROW, visible),
            Key::Down => self.core_list.down(CORE_ROW, visible),
            Key::L => self.core_list.page_up(CORE_ROW, visible),
            Key::R => self.core_list.page_down(CORE_ROW, visible),
            Key::A if !repeat => {
                if let Some(current) = self.core_list.current() {
                    self.selected = current;
                    self.open_detail();
                }
            }
            Key::B => return Some(Action::MainMenu),
            _ => {}
        }
        self.list_moved(before, self.core_list, CORE_ROW);
        None
    }

    fn detail_button(&mut self, key: Key, pressed: bool, repeat: bool) -> Option<Action> {
        if !pressed {
            return None;
        }
        match key {
            Key::B => self.open_list(),
            Key::Up | Key::Down if !repeat => {
                let back = key == Key::Down;
                if back != self.detail_back {
                    self.detail_back = back;
                    self.mark_all();
                }
            }
            Key::A if !repeat => {
                if self.detail_back {
                    self.open_list();
                } else {
                    return Some(Action::Run(self.selected));
                }
            }
            _ => {}
        }
        None
    }

    fn files_button(&mut self, key: Key, pressed: bool, repeat: bool) -> Option<Action> {
        if !pressed {
            // Home leaves the file list, whatever lies over it.
            if key == Key::Home {
                self.ask = None;
                self.open_detail();
                return Some(Action::FileCancel);
            }
            return None;
        }
        if self.loading {
            return None;
        }
        if let Some(focused) = self.ask {
            if repeat {
                return None;
            }
            match key {
                Key::A => return Some(Action::FileAnswer(focused as i8)),
                Key::B => return Some(Action::FileAnswer(-1)),
                Key::Up | Key::Down => {
                    let to = if key == Key::Up { focused.saturating_sub(1) } else { (focused + 1).min(ASK.len() - 1) };
                    if to != focused {
                        self.ask = Some(to);
                        self.mark_all();
                    }
                }
                _ => {}
            }
            return None;
        }
        if !self.file_error.is_empty() {
            if matches!(key, Key::A | Key::B) {
                self.file_error.clear();
                self.mark_all();
            }
            return None;
        }
        let visible = self.view().h;
        let before = self.file_list;
        let mut action = None;
        match key {
            Key::Up => self.file_list.up(FILE_ROW, visible),
            Key::Down => self.file_list.down(FILE_ROW, visible),
            Key::L => self.file_list.page_up(FILE_ROW, visible),
            Key::R => self.file_list.page_down(FILE_ROW, visible),
            Key::A if !repeat => action = self.file_list.current().map(Action::FileChosen),
            Key::B if !repeat => action = Some(Action::FileUp),
            _ => {}
        }
        self.list_moved(before, self.file_list, FILE_ROW);
        action
    }

    fn open_list(&mut self) {
        self.sub = Sub::List;
        self.restart_marquee();
        self.mark_all();
    }

    fn open_detail(&mut self) {
        if self.easy {
            // The Easy menu has no page of details: back to the consoles.
            return self.open_list();
        }
        self.sub = Sub::Detail;
        self.detail_back = false;
        self.mark_all();
    }

    // ---- redrawing ----

    fn mark(&mut self, top: i32, bottom: i32) {
        self.dirty = Some(match self.dirty {
            Some((a, b)) => (a.min(top), b.max(bottom)),
            None => (top, bottom),
        });
    }

    fn mark_all(&mut self) {
        if self.active {
            self.mark(0, self.screen.h);
        }
    }

    /// A list after a button: the rows that changed, or all of it when it scrolled.
    fn list_moved(&mut self, before: List, after: List, row: i32) {
        if before == after {
            return;
        }
        self.restart_marquee();
        let view = self.view();
        if before.scroll() != after.scroll() {
            let container = self.container();
            self.mark(container.y, container.bottom());
            return;
        }
        for current in [before.current(), after.current()].into_iter().flatten() {
            let y = view.y - after.scroll() + current as i32 * row;
            self.mark(y.max(view.y), (y + row).min(view.bottom()));
        }
    }

    fn restart_marquee(&mut self) {
        self.marquee_ms = 0;
        self.marquee_at = (0, 0);
    }

    /// The window was given another size.
    fn resize(&mut self) {
        self.core_list.resize(CORE_ROW, self.list_view(false).h);
        self.file_list.resize(FILE_ROW, self.list_view(true).h);
    }

    /// The lines to have drawn again, end exclusive.
    pub fn take_dirty(&mut self) -> Option<(i32, i32)> {
        self.dirty.take().filter(|_| self.active)
    }

    /// The selected row has a text too wide for it, which scrolls by the clock.
    pub fn animating(&self) -> bool {
        self.active && self.overflow() != (0, 0)
    }

    /// `elapsed_ms` have passed: move the scrolling text of the selected row.
    pub fn tick(&mut self, elapsed_ms: u32) {
        let overflow = self.overflow();
        if !self.active || overflow == (0, 0) {
            return;
        }
        self.marquee_ms = self.marquee_ms.saturating_add(elapsed_ms);
        let at = (marquee(self.marquee_ms, overflow.0), marquee(self.marquee_ms, overflow.1));
        if at != self.marquee_at {
            self.marquee_at = at;
            if let Some(row) = self.current_row() {
                let view = self.view();
                self.mark(row.y.max(view.y), row.bottom().min(view.bottom()));
            }
        }
    }

    /// How long until the scrolling text can move again.
    pub const TICK_MS: u64 = MARQUEE_STEP_MS as u64;

    /// How much wider than their place the texts of the selected row are (a core has two).
    fn overflow(&self) -> (i32, i32) {
        match self.sub {
            Sub::List if self.easy => (0, 0),
            Sub::List => {
                let Some(core) = self.core_list.current().and_then(|i| self.cores.get(i)) else { return (0, 0) };
                let (name, author) = self.columns(core);
                (
                    (FONT12.text_width(&core.name) - name).max(0),
                    (FONT12.text_width(&core.author) - author).max(0),
                )
            }
            Sub::Files if !self.loading && self.file_error.is_empty() && self.ask.is_none() => {
                let Some(current) = self.file_list.current() else { return (0, 0) };
                ((FONT12.text_width(self.files.name(current)) - self.name_width()).max(0), 0)
            }
            _ => (0, 0),
        }
    }

    // ---- where things are ----

    /// The screen without the status bar and the space around.
    fn area(&self) -> Rect {
        widgets::area(self.screen)
    }

    /// The framed box of the list: under the path in the file list, above the button hints.
    fn list_container(&self, files: bool) -> Rect {
        let area = self.area();
        let top = if files { LINE + GAP } else { 0 };
        Rect::new(area.x, area.y + top, area.w, area.h - top - GAP - HINT)
    }

    /// The rows' window inside the box; the scrollbar is to its right.
    fn list_view(&self, files: bool) -> Rect {
        let c = self.list_container(files);
        Rect::new(c.x + 2, c.y + 2, c.w - 8, c.h - 4)
    }

    fn container(&self) -> Rect {
        self.list_container(self.sub == Sub::Files)
    }

    fn view(&self) -> Rect {
        self.list_view(self.sub == Sub::Files)
    }

    /// The selected row of the list on screen (it may lie partly outside the window).
    fn current_row(&self) -> Option<Rect> {
        let view = self.view();
        let (list, row) = match self.sub {
            Sub::List => (&self.core_list, CORE_ROW),
            Sub::Files => (&self.file_list, FILE_ROW),
            _ => return None,
        };
        let current = list.current()?;
        Some(Rect::new(view.x, view.y - list.scroll() + current as i32 * row, view.w, row))
    }

    /// The width a file name has on its row.
    fn name_width(&self) -> i32 {
        NAME_MAX.min(self.list_view(true).w - 12)
    }

    /// The widths of a core's name and author on its row: what is left of the row is shared 2 to 1,
    /// and a text too wide gives way down to 120 and 60 pixels.
    fn columns(&self, core: &Core) -> (i32, i32) {
        let (name, author) = self.columns_exact(core);
        (name as i32, author as i32)
    }

    fn columns_exact(&self, core: &Core) -> (f32, f32) {
        let size = (self.list_view(false).w - 4 - 6) as f32;
        let min = [120.0f32, 60.0];
        let stretch = [2.0f32, 1.0];
        let mut s = [
            (FONT12.text_width(&core.name) as f32).max(min[0]),
            (FONT12.text_width(&core.author) as f32).max(min[1]),
        ];
        let grow = size >= s[0] + s[1];
        // As Slint's layout: give (or take) by the stretch, to those that can still change.
        for _ in 0..8 {
            let room = |i: usize| if grow { f32::MAX } else { s[i] - min[i] };
            let free = [room(0) > 0.0, room(1) > 0.0];
            let sum = |f: &dyn Fn(usize) -> f32| (0..2).filter(|&i| free[i]).map(f).sum::<f32>();
            let total_stretch = sum(&|i| stretch[i]);
            if total_stretch <= 0.0 {
                break;
            }
            let limit = (0..2).filter(|&i| free[i]).map(|i| room(i) / stretch[i]).fold(f32::MAX, f32::min);
            let left = if grow { size - (s[0] + s[1]) } else { s[0] + s[1] - size };
            if left <= 0.0 || limit <= 0.0 {
                break;
            }
            let step = (left / total_stretch).min(limit);
            for i in (0..2).filter(|&i| free[i]) {
                if grow {
                    s[i] += step * stretch[i];
                } else {
                    s[i] -= step * stretch[i];
                }
            }
        }
        (s[0], s[1])
    }

    // ---- drawing ----

    /// Columns `x ..` of screen line `y`, as the screen has them.
    pub fn paint<P: Pixel>(&self, y: i32, x: i32, px: &mut [P], c: &Colors<P>) {
        px.fill(c.bg);
        if !self.active || y < STATUS {
            return;
        }
        let span = &mut Span { y, x, px };
        match self.sub {
            Sub::List if self.easy => self.draw_consoles(span, c),
            Sub::List => self.draw_list(span, c),
            Sub::Detail => self.draw_detail(span, c),
            Sub::Files => self.draw_files(span, c),
            Sub::Error => self.draw_error(span, c),
        }
    }

    fn draw_container<P: Copy>(&self, span: &mut Span<P>, c: &Colors<P>, list: &List, row: i32) {
        widgets::list_frame(span, c, self.container(), self.view(), list, row);
    }

    fn draw_hints<P: Copy>(&self, span: &mut Span<P>, c: &Colors<P>, hints: &[(&[u16; 12], &str)]) {
        widgets::hints(span, c, self.screen, hints);
    }

    /// A framed box in the middle of the screen, `w` x `h`.
    fn centered(&self, w: i32, h: i32) -> Rect {
        let area = self.area();
        let x = (area.x as f32 + (area.w - w) as f32 / 2.0).round() as i32;
        let y = (area.y as f32 + (area.h - h) as f32 / 2.0).round() as i32;
        Rect::new(x, y, w, h)
    }

    /// A box with one line of text in the middle of the screen, no wider than `max`.
    /// A message in a box in the middle of the screen. GB-380: one line of the box for each line
    /// of the message ("More than 100 items in directory:" and what that means).
    fn draw_box<P: Copy>(&self, span: &mut Span<P>, c: &Colors<P>, text: &str, max: i32) {
        let widest = text.lines().map(|line| FONT12.text_width(line)).max().unwrap_or(0);
        let lines = text.lines().count().max(1) as i32;
        let rect = self.centered((widest + 16).min(max), lines * LINE + 16);
        if !rect.has_line(span.y) {
            return;
        }
        span.panel(rect, c.surface, c.border);
        for (index, line) in text.lines().enumerate() {
            span.text_middle(&FONT12, rect.x + 8, rect.w - 16, rect.y + 8 + index as i32 * LINE, line, c.fg_surface, rect);
        }
    }

    fn draw_list<P: Copy>(&self, span: &mut Span<P>, c: &Colors<P>) {
        if self.cores.is_empty() {
            self.draw_box(span, c, "Loading...", i32::MAX);
        }
        self.draw_container(span, c, &self.core_list, CORE_ROW);
        let view = self.view();
        if view.has_line(span.y) {
            let index = ((span.y - view.y + self.core_list.scroll()) / CORE_ROW) as usize;
            if let Some(core) = self.cores.get(index) {
                let top = view.y - self.core_list.scroll() + index as i32 * CORE_ROW + 2;
                let selected = self.core_list.current() == Some(index);
                let (name, _) = self.columns_exact(core);
                let name_x = view.x + 2;
                let author_x = (name_x as f32 + name + 6.0).round() as i32;
                let author_w = view.right() - 2 - author_x;
                let name_w = name as i32;
                let fg = if selected { c.fg_highlight } else { c.fg };
                let at = if selected { self.marquee_at } else { (0, 0) };
                if at.0 > 0 {
                    let clip = Rect::new(name_x, top, name_w, LINE).intersect(&view);
                    span.text(&FONT12, name_x - at.0, top, &core.name, fg, clip);
                } else {
                    span.text_fit(&FONT12, name_x, name_w, top, &core.name, fg, view);
                }
                if at.1 > 0 {
                    let clip = Rect::new(author_x, top, author_w, LINE).intersect(&view);
                    span.text(&FONT12, author_x - at.1, top, &core.author, c.text_secondary, clip);
                } else {
                    span.text_right(&FONT12, author_x, author_w, top, &core.author, c.text_secondary, view);
                }
            }
        }
        self.draw_hints(span, c, &[(&BTN_B, "Back"), (&BTN_A, "Select")]);
    }

    /// How large a pixel of a console's picture is: 1 on a 160-line screen, 2 on a 240-line one.
    fn scale(&self) -> i32 {
        (self.screen.h / 120).max(1)
    }

    /// The plate under the selected console's picture.
    fn plate(&self) -> Rect {
        let (area, s) = (self.area(), self.scale());
        let (w, h) = (console_art::W * s + 20, console_art::H * s + 18);
        Rect::new(area.x + (area.w - w) / 2, area.y + 2, w, h)
    }

    /// GB-349: the consoles of the Easy menu.
    fn draw_consoles<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let area = self.area();
        if self.cores.is_empty() {
            let w = FONT12.text_width("Loading...") + 24;
            let rect = self.centered(w, LINE + 12);
            span.pill(rect, 8, c.surface);
            span.text_middle(&FONT12, rect.x, rect.w, rect.y + 6, "Loading...", c.fg_surface, rect);
            return;
        }
        let (count, s) = (self.cores.len(), self.scale());
        let current = self.core_list.current().unwrap_or(0).min(count - 1);
        let plate = self.plate();
        let top = plate.y + 9;
        // The neighbors, faded, as far as the screen shows them.
        if count > 1 {
            for (index, x) in [((current + count - 1) % count, plate.x - 14 - console_art::W * s), ((current + 1) % count, plate.right() + 14)] {
                if count > 2 || index != current && (x > plate.x) == (index > current) {
                    console_art::draw(span, console_art::art(&self.cores[index].id), x, top, s, true, self.screen);
                }
            }
            // An arrow at each side of the plate.
            let middle = plate.y + plate.h / 2;
            let d = (span.y - middle).abs();
            if d < 4 {
                span.fill(Rect::new(plate.x - 9 + d, span.y, 2, 1), c.text_dim);
                span.fill(Rect::new(plate.right() + 7 - d, span.y, 2, 1), c.text_dim);
            }
        }
        span.pill(plate, 10, c.surface);
        match &self.picture {
            Some((index, w, h, px)) if *index == current && !px.is_empty() => {
                // The card's own picture, in the middle of the plate.
                let (left, first) = (plate.x + (plate.w - w) / 2, plate.y + (plate.h - h) / 2);
                let line = span.y - first;
                if (0..*h).contains(&line) {
                    for (i, &pixel) in px[(line * w) as usize..((line + 1) * w) as usize].iter().enumerate() {
                        let at = left + i as i32 - span.x;
                        if let (Some([r, g, b]), true) = (super::games_index::rgb(pixel), at >= 0 && (at as usize) < span.px.len()) {
                            span.px[at as usize] = P::from_rgb(r, g, b);
                        }
                    }
                }
            }
            _ => console_art::draw(span, console_art::art(&self.cores[current].id), plate.x + 10, top, s, false, plate),
        }
        let core = &self.cores[current];
        let name = plate.bottom() + 5;
        span.text_middle(&FONT12B, area.x, area.w, name, &core.name, c.fg, area);
        span.text_middle(&FONT10, area.x, area.w, name + LINE - 1, self.console_line(current).as_str(), c.text_secondary, area);
        // Where the console is in the row: a dot per console, or its number when they are many.
        let dots = name + LINE + FONT10.line_height + 3;
        if count <= 16 {
            if (dots..dots + 3).contains(&span.y) {
                let left = area.x + (area.w - (count as i32 * 6 - 3)) / 2;
                for i in 0..count {
                    span.fill(Rect::new(left + i as i32 * 6, dots, 3, 3), if i == current { c.text } else { c.border_dim });
                }
            }
        } else {
            use core::fmt::Write as _;
            let mut place = StackStr::<16>::new();
            let _ = write!(place, "{} / {}", current + 1, count);
            span.text_middle(&FONT10, area.x, area.w, dots - 3, place.as_str(), c.text_secondary, area);
        }
        widgets::pill_hints(span, c, self.screen, &[("B", "Back")], &[("A", "Games")]);
    }

    fn draw_detail<P: Copy>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let area = self.area();
        let (name, author) = self.cores.get(self.selected).map_or(("", ""), |core| (core.name.as_str(), core.author.as_str()));
        // Two lines between two equal spaces, then the two buttons.
        let space = (area.h - 4 * GAP - 2 * LINE - 2 * BUTTON) as f32 / 2.0;
        let top = (area.y as f32 + space + GAP as f32).round() as i32;
        let labels = FONT12B.text_width("Name:").max(FONT12B.text_width("Author:"));
        let values = FONT12.text_width(name).max(FONT12.text_width(author)).min(area.w - labels - 8);
        let x = (area.x as f32 + (area.w - labels - 8 - values) as f32 / 2.0).round() as i32;
        for (line, (label, value)) in [("Name:", name), ("Author:", author)].into_iter().enumerate() {
            let y = top + line as i32 * LINE;
            span.text(&FONT12B, x + labels - FONT12B.text_width(label), y, label, c.fg, area);
            span.text_fit(&FONT12, x + labels + 8, values, y, value, c.fg, area);
        }
        for (index, text) in ["Run Core", "Back"].into_iter().enumerate() {
            let rect = Rect::new(area.x, area.bottom() - (2 - index as i32) * BUTTON - (1 - index as i32) * GAP, area.w, BUTTON);
            if !rect.has_line(span.y) {
                continue;
            }
            let focused = (index == 1) == self.detail_back;
            let (fill, border, color) =
                if focused { (c.surface, c.border, c.text) } else { (c.surface_alt, c.border_dim, c.text_dim) };
            span.panel(rect, fill, border);
            span.text_middle(&FONT12, rect.x, rect.w, rect.y + (BUTTON - LINE) / 2, text, color, rect);
        }
    }

    fn draw_files<P: Copy>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let area = self.area();
        span.text(&FONT12, area.x, area.y, &self.path, c.fg, area);
        self.draw_container(span, c, &self.file_list, FILE_ROW);
        let view = self.view();
        if view.has_line(span.y) {
            let index = ((span.y - view.y + self.file_list.scroll()) / FILE_ROW) as usize;
            if index < self.files.len() {
                let top = view.y - self.file_list.scroll() + index as i32 * FILE_ROW;
                let selected = self.file_list.current() == Some(index);
                match self.files.icon(index) {
                    Some(Icon::Folder) => span.bitmap(view.x + 1, top + 4, 8, &FOLDER, c.icon, view),
                    Some(Icon::Nope) => span.bitmap(view.x + 1, top + 4, 8, &NOPE, c.icon, view),
                    _ => {}
                }
                let name = self.files.name(index);
                let (x, width) = (view.x + 12, self.name_width());
                let fg = if selected { c.fg_highlight } else { c.fg };
                if selected && self.marquee_at.0 > 0 {
                    let clip = Rect::new(x, top, width, FILE_ROW).intersect(&view);
                    span.text(&FONT12, x - self.marquee_at.0, top, name, fg, clip);
                } else {
                    span.text_fit(&FONT12, x, width, top, name, fg, view);
                }
            }
        }
        self.draw_hints(span, c, &[(&BTN_HOME, "Back"), (&BTN_B, "Up"), (&BTN_A, "Select")]);

        if let Some(focused) = self.ask.filter(|_| !self.loading) {
            let item_w = ASK.iter().map(|t| FONT12.text_width(t)).max().unwrap_or(0) + 6;
            // The Slint list had an empty first child, which takes a gap of its own.
            let rect = self.centered(item_w + 16, 8 + GAP + 2 * BUTTON + GAP + 8);
            if rect.has_line(span.y) {
                span.panel(rect, c.surface, c.border);
                for (index, text) in ASK.iter().enumerate() {
                    let item = Rect::new(rect.x + 8, rect.y + 8 + GAP + index as i32 * (BUTTON + GAP), item_w, BUTTON);
                    if index == focused {
                        span.frame(item, c.border);
                    }
                    let color = if index == focused { c.text } else { c.text_dim };
                    span.text_middle(&FONT12, item.x, item.w, item.y + (BUTTON - LINE) / 2, text, color, rect);
                }
            }
        }
        if self.loading {
            self.draw_box(span, c, "Loading...", i32::MAX);
        }
        if !self.file_error.is_empty() {
            self.draw_box(span, c, &self.file_error, area.w - 16);
        }
    }

    fn draw_error<P: Copy>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let area = self.area();
        span.text_middle(&FONT12B, area.x, area.w, area.y, "Core Error", c.fg, area);
        // The message, wrapped, in the middle of what is left above the hint.
        let space = Rect::new(area.x, area.y + LINE + GAP, area.w, area.h - LINE - HINT - 2 * GAP);
        let mut lines = 0;
        let mut rest = self.error.as_str();
        while !rest.is_empty() {
            rest = FONT12.wrap(rest, space.w).1;
            lines += 1;
        }
        let mut y = space.y + ((space.h - lines * LINE) as f32 / 2.0).round() as i32;
        let mut rest = self.error.as_str();
        while !rest.is_empty() {
            let (line, next) = FONT12.wrap(rest, space.w);
            span.text_middle(&FONT12, space.x, space.w, y, line, c.fg, space);
            rest = next;
            y += LINE;
        }
        self.draw_hints(span, c, &[(&BTN_A, "Confirm")]);
    }
}

thread_local! {
    /// The UI runs on one thread; the screen is reached from the line renderer, the buttons and the
    /// messages of the worker.
    static SCREEN: RefCell<CoresScreen> = const { RefCell::new(CoresScreen::new()) };
}

pub fn with<R>(f: impl FnOnce(&mut CoresScreen) -> R) -> R {
    SCREEN.with(|screen| f(&mut screen.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::new(0, 0, 240, 160);

    fn cores(n: usize) -> Vec<Core> {
        (0..n).map(|i| Core { id: format!("id{i}"), name: format!("Core {i}"), author: format!("Author {i}") }).collect()
    }

    fn files(n: usize) -> Vec<(String, bool)> {
        (0..n).map(|i| (format!("Game {i:02}.bin"), i < 2)).collect()
    }

    fn open(n: usize) -> CoresScreen {
        let mut s = CoresScreen::new();
        assert_eq!(s.set_active(true, SCREEN), Some(Action::FetchCores));
        s.set_cores(cores(n), 0);
        s
    }

    fn press(s: &mut CoresScreen, key: Key) -> Option<Action> {
        let action = s.button(key, true, false);
        assert_eq!(s.button(key, false, false).filter(|_| key != Key::Home), None);
        action
    }

    #[test]
    fn an_empty_list_of_cores_can_be_left() {
        // GB-366: a card without cores.
        let mut s = open(0);
        assert_eq!(press(&mut s, Key::A), None);
        assert_eq!(press(&mut s, Key::Down), None);
        assert_eq!(s.button(Key::B, true, true), None);
        assert_eq!(press(&mut s, Key::B), Some(Action::MainMenu));
    }

    #[test]
    fn the_list_opens_a_core_and_b_goes_back_step_by_step() {
        let mut s = open(5);
        press(&mut s, Key::Down);
        press(&mut s, Key::Down);
        assert_eq!(press(&mut s, Key::A), None);
        assert_eq!(s.sub(), Sub::Detail);
        assert_eq!(press(&mut s, Key::A), Some(Action::Run(2)));
        assert_eq!(press(&mut s, Key::Down), None);
        assert_eq!(press(&mut s, Key::A), None);
        assert_eq!(s.sub(), Sub::List);
        press(&mut s, Key::A);
        assert_eq!(press(&mut s, Key::B), None);
        assert_eq!(s.sub(), Sub::List);
        assert_eq!(press(&mut s, Key::B), Some(Action::MainMenu));
    }

    #[test]
    fn the_details_always_open_on_run_core() {
        let mut s = open(5);
        press(&mut s, Key::A);
        press(&mut s, Key::Down);
        press(&mut s, Key::B);
        press(&mut s, Key::A);
        assert_eq!(press(&mut s, Key::A), Some(Action::Run(0)));
    }

    #[test]
    fn only_b_works_while_the_cores_are_read() {
        let mut s = CoresScreen::new();
        s.set_active(true, SCREEN);
        for key in [Key::Up, Key::Down, Key::A, Key::L, Key::R] {
            assert_eq!(press(&mut s, key), None);
        }
        assert_eq!(s.sub(), Sub::List);
        // The list was already read: coming back does not read it again.
        s.set_cores(cores(3), 1);
        s.set_active(false, SCREEN);
        assert_eq!(s.set_active(true, SCREEN), None);
    }

    fn in_files(n: usize) -> CoresScreen {
        let mut s = open(5);
        press(&mut s, Key::A);
        assert_eq!(press(&mut s, Key::A), Some(Action::Run(0)));
        s.files_begin();
        assert_eq!(s.sub(), Sub::Files);
        // Still reading the folder: the buttons do nothing.
        assert_eq!(press(&mut s, Key::A), None);
        assert_eq!(press(&mut s, Key::B), None);
        s.set_files(files(n), 0);
        s
    }

    #[test]
    fn the_file_list_chooses_goes_up_and_leaves() {
        let mut s = in_files(40);
        press(&mut s, Key::Down);
        assert_eq!(s.file(1), Some(("Game 01.bin", Icon::Folder)));
        assert_eq!(press(&mut s, Key::A), Some(Action::FileChosen(1)));
        assert_eq!(press(&mut s, Key::B), Some(Action::FileUp));
        // A held button neither chooses nor goes up.
        assert_eq!(s.button(Key::A, true, true), None);
        assert_eq!(s.button(Key::B, true, true), None);
        assert_eq!(s.button(Key::Home, false, false), Some(Action::FileCancel));
        assert_eq!(s.sub(), Sub::Detail);
    }

    #[test]
    fn an_empty_folder_has_nothing_to_choose() {
        let mut s = in_files(0);
        press(&mut s, Key::Down);
        assert_eq!(press(&mut s, Key::A), None);
        assert_eq!(press(&mut s, Key::B), Some(Action::FileUp));
    }

    #[test]
    fn the_row_for_no_file_and_names_with_line_breaks() {
        let mut s = in_files(0);
        s.set_files(vec![(String::new(), false), ("a\nb.bin".into(), false)], 5);
        assert_eq!(s.file(0), Some(("[No Selection]", Icon::Nope)));
        assert_eq!(s.file(1), Some(("a b.bin", Icon::Blank)));
        assert_eq!(s.file(2), None);
        // The row asked for does not exist: the last one is selected.
        assert_eq!(press(&mut s, Key::A), Some(Action::FileChosen(1)));
    }

    #[test]
    fn the_link_question_takes_the_buttons() {
        let mut s = in_files(40);
        s.set_ask(true);
        assert_eq!(press(&mut s, Key::Up), None);
        assert_eq!(press(&mut s, Key::A), Some(Action::FileAnswer(0)));
        press(&mut s, Key::Down);
        press(&mut s, Key::Down);
        assert_eq!(press(&mut s, Key::A), Some(Action::FileAnswer(1)));
        assert_eq!(press(&mut s, Key::B), Some(Action::FileAnswer(-1)));
        assert_eq!(press(&mut s, Key::L), None);
        // Asked again, it starts on "Play".
        s.set_ask(false);
        s.set_ask(true);
        assert_eq!(press(&mut s, Key::A), Some(Action::FileAnswer(0)));
        assert_eq!(s.button(Key::Home, false, false), Some(Action::FileCancel));
        s.files_begin();
        s.set_files(files(3), 0);
        assert_eq!(press(&mut s, Key::A), Some(Action::FileChosen(0)));
    }

    #[test]
    fn a_large_folder_is_kept_in_small_pieces() {
        let mut s = in_files(0);
        let names: Vec<(String, bool)> = (0..1000).map(|i| (format!("A long name of a game, number {i} (Europe).bin"), i % 7 == 0)).collect();
        s.set_files(names.clone(), 999);
        assert!(s.files.pieces.len() > 8);
        assert!(s.files.pieces.iter().all(|piece| piece.capacity() <= PIECE));
        for (index, (name, folder)) in names.iter().enumerate() {
            assert_eq!(s.file(index), Some((name.as_str(), if *folder { Icon::Folder } else { Icon::Blank })));
        }
        assert_eq!(press(&mut s, Key::A), Some(Action::FileChosen(999)));
        // A name longer than a piece has a piece of its own.
        let long = "é".repeat(3000);
        s.set_files(vec![("a".into(), false), (long.clone(), false), ("b".into(), true)], 0);
        assert_eq!(s.file(1), Some((long.as_str(), Icon::Blank)));
        assert_eq!(s.file(2), Some(("b", Icon::Folder)));
    }

    #[test]
    fn a_file_error_is_closed_with_a_or_b_and_keeps_the_row() {
        let mut s = in_files(40);
        press(&mut s, Key::Down);
        press(&mut s, Key::Down);
        s.set_loading(true);
        s.set_file_error("no".into());
        assert_eq!(press(&mut s, Key::Down), None);
        assert_eq!(press(&mut s, Key::B), None);
        assert_eq!(press(&mut s, Key::A), Some(Action::FileChosen(2)));
    }

    #[test]
    fn a_core_error_opens_the_screen_on_it_and_ends_in_the_details() {
        let mut s = open(5);
        press(&mut s, Key::Down);
        press(&mut s, Key::A);
        s.set_active(false, SCREEN);
        s.set_error("failed".into());
        assert_eq!(s.set_active(true, SCREEN), None);
        assert_eq!(s.sub(), Sub::Error);
        assert_eq!(press(&mut s, Key::Down), None);
        assert_eq!(press(&mut s, Key::B), Some(Action::FileCancel));
        assert_eq!(s.sub(), Sub::Detail);
        assert_eq!(press(&mut s, Key::A), Some(Action::Run(1)));
        // The error is gone: the screen opens on the list again.
        s.set_active(false, SCREEN);
        s.set_active(true, SCREEN);
        assert_eq!(s.sub(), Sub::List);
    }

    #[test]
    fn leaving_the_screen_drops_the_folder_but_keeps_the_cores() {
        let mut s = in_files(300);
        s.set_active(false, SCREEN);
        assert_eq!(s.file(0), None);
        assert_eq!(s.set_active(true, SCREEN), None);
        assert_eq!(s.sub(), Sub::List);
        assert_eq!(s.core(4).map(|c| c.id.as_str()), Some("id4"));
        assert_eq!(press(&mut s, Key::A), None);
        assert_eq!(press(&mut s, Key::A), Some(Action::Run(0)));
    }

    #[test]
    fn a_move_redraws_two_rows_and_a_scroll_the_list() {
        let mut s = in_files(40);
        s.take_dirty();
        press(&mut s, Key::Down);
        let view = s.view();
        assert_eq!(s.take_dirty(), Some((view.y, view.y + 2 * FILE_ROW)));
        press(&mut s, Key::Up);
        press(&mut s, Key::Up);
        let container = s.container();
        assert_eq!(s.take_dirty(), Some((container.y, container.bottom())));
        assert_eq!(s.take_dirty(), None);
    }

    #[test]
    fn only_a_name_too_wide_scrolls_and_only_its_row_is_redrawn() {
        let mut s = in_files(0);
        s.set_files(vec![("short.bin".into(), false), ("long ".repeat(30), false)], 0);
        assert!(!s.animating());
        press(&mut s, Key::Down);
        assert!(s.animating());
        s.take_dirty();
        s.tick(900);
        assert_eq!(s.take_dirty(), None);
        s.tick(200);
        let view = s.view();
        assert_eq!(s.take_dirty(), Some((view.y + FILE_ROW, view.y + 2 * FILE_ROW)));
        // Nothing scrolls under an error.
        s.set_file_error("no".into());
        assert!(!s.animating());
    }

    #[test]
    fn every_line_is_drawn_inside_the_screen() {
        let colors = Colors {
            bg: 0u8, surface: 1, surface_alt: 2, highlight: 3, border: 4, border_dim: 5, text: 6, text_dim: 7,
            text_secondary: 8, icon: 9, fg: 10, fg_highlight: 11, fg_surface: 12,
            logo_face: 13, logo_shadow: 14, fg_rgba: [15, 0, 0, 255], status_bg: 20, status_fg: 21, icon_dim: 22,
            border_rgb: [23, 0, 0], surface_rgb: [24, 0, 0], track_rgb: [25, 0, 0], level_rgb: [26, 0, 0],
        };
        let mut s = in_files(300);
        s.set_ask(true);
        for step in 0..4 {
            match step {
                1 => s.set_file_error("x".repeat(400)),
                2 => s.set_error("word ".repeat(100)),
                3 => {
                    s.button(Key::A, true, false);
                }
                _ => {}
            }
            for y in 0..160 {
                let mut line = [0u8; 240];
                s.paint(y, 0, &mut line, &colors);
                // A piece of the line is the same pixels as the whole line.
                let mut piece = [0u8; 100];
                s.paint(y, 70, &mut piece, &colors);
                assert_eq!(&line[70..170], &piece[..], "line {y} at step {step}");
            }
        }
    }
}
