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
use super::look;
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

/// GB-434: a place for a console's picture from the card. The memory of a place is taken once, when
/// the row of consoles is shown, and given back when it is left: a step along the row reads the
/// new picture into a place that became free, and asks for no memory.
struct Slot {
    /// The console whose picture is here or is being read into here; none: the place is free.
    index: Option<usize>,
    /// The size of what is kept (0: the card has no picture for the console).
    w: i32,
    h: i32,
    /// 1, or how many pixels of the whole picture one of the kept ones stands for.
    zoom: i32,
    /// Large enough for a whole picture where one's pixel is larger than a pixel of the screen.
    big: bool,
    /// None while the worker reads into it.
    px: Option<Vec<u16>>,
}

/// What the worker is asked to read, with the memory to read it into.
#[derive(Debug)]
pub struct WantedPicture {
    pub index: usize,
    pub zoom: usize,
    pub turn: u32,
    pub px: Vec<u16>,
    /// Which of the places it is: one console may be read into two, whole and smaller.
    place: usize,
    reply: Reply,
}

/// What the worker found for a console: the place with the picture, and its size if there is one.
#[derive(Debug)]
struct Answer {
    place: usize,
    turn: u32,
    px: Vec<u16>,
    size: Option<(usize, usize)>,
}

/// Where the worker leaves its answers, one for each place. GB-436: not in the message that says
/// one came, so that a frame being drawn can still take it. Made once, with the places for the
/// pictures, and given back with them: an answer nobody waits for goes with it.
type Reply = std::sync::Arc<std::sync::Mutex<[Option<Answer>; 3]>>;

impl WantedPicture {
    /// The worker's side: `size` of what was read into the place, or none when the card has no
    /// picture for the console. The screen is told by a message afterwards.
    pub fn answer(self, size: Option<(usize, usize)>) {
        let answer = Answer { place: self.place, turn: self.turn, px: self.px, size };
        let mut answers = self.reply.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        // There is room: an answer brings a place, and there are three.
        if let Some(room) = answers.iter_mut().find(|a| a.is_none()) {
            *room = Some(answer);
        }
    }
}

/// Counts the times the pictures were given back: an answer from before is dropped, by the worker
/// already, so that its memory is free before a core or a game starts.
pub static PICTURE_TURN: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// What stays free, in all, after a place for a neighbor's picture was taken. Measured on rev2
/// (GB-434): about 135 KB are free in the menu after games, in pieces of at most 40 KB, so the
/// largest piece says nothing here; a place is 12 KB and three leave about 98 KB. The place of the
/// selected console is taken whenever there is memory for it.
const PICTURE_RESERVE: usize = 64 * 1024;

/// Whether `bytes` can be taken and leave `PICTURE_RESERVE` free.
fn room_for(bytes: usize) -> bool {
    #[cfg(target_os = "espidf")]
    {
        use esp_idf_svc::sys;
        let free = unsafe { sys::heap_caps_get_free_size(sys::MALLOC_CAP_INTERNAL | sys::MALLOC_CAP_8BIT) };
        free >= bytes + PICTURE_RESERVE
    }
    #[cfg(not(target_os = "espidf"))]
    {
        let _ = (bytes, PICTURE_RESERVE);
        true
    }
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
    boxed: bool,
    /// GB-434: the places for the pictures of the selected console and of its two neighbors.
    pictures: Vec<Slot>,
    /// There was no memory for any place: the general picture is drawn.
    no_room: bool,
    /// A was pressed on a console: no place is taken again until the row is entered anew or the
    /// selection moves. The core or the games that start need the memory.
    leaving: bool,
    /// The value of `PICTURE_TURN` the places were taken at.
    turn: u32,
    /// The selected console when a picture was last asked for, and whether the last step was to
    /// the right: the neighbor on that side is read first.
    last: Option<usize>,
    forward: bool,
    /// GB-408: how many games the index of the card has for each core, as far as it was asked
    /// (none: not known, or the card has no index).
    games: Vec<Option<u32>>,
    /// The cores whose number of games came from the card: the index is not read again for them.
    counted: Vec<bool>,
    /// The worker is looking for the number of games of a console.
    counting: bool,
    reply: Option<Reply>,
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
            boxed: false,
            pictures: Vec::new(),
            no_room: false,
            leaving: false,
            turn: 0,
            last: None,
            forward: true,
            games: Vec::new(),
            counted: Vec::new(),
            counting: false,
            reply: None,
        }
    }

    /// The Classic list of cores or the consoles of the Easy menu.
    pub fn set_easy(&mut self, easy: bool) {
        if self.easy != easy {
            self.easy = easy;
            if easy && self.sub == Sub::Detail {
                self.sub = Sub::List;
            }
            self.release_pictures();
            self.mark_all();
        }
    }

    /// The consoles the Easy menu shows: the selected one, then its neighbors, first the one on the
    /// side of the last step.
    fn shown(&self) -> [Option<usize>; 3] {
        let count = self.cores.len();
        let Some(current) = self.core_list.current().filter(|&i| i < count) else {
            return [None; 3];
        };
        let next = (count > 1).then_some((current + 1) % count);
        let previous = (count > 2).then_some((current + count - 1) % count);
        if self.forward || previous.is_none() { [Some(current), next, previous] } else { [Some(current), previous, next] }
    }

    fn pictures_shown(&self) -> bool {
        self.active && self.easy && self.sub == Sub::List
    }

    /// For the notes of a test firmware: the selected console, and which pictures are ready to be
    /// drawn (1: the selected console's, whole; 2: the next one's; 4: the previous one's).
    pub fn pictures_ready(&self) -> (usize, u32) {
        let (count, current) = (self.cores.len().max(1), self.core_list.current().unwrap_or(0));
        let ready = |index: usize, whole: bool| {
            self.pictures.iter().any(|slot| slot.index == Some(index) && slot.px.is_some() && (!whole || slot.zoom == 1)) as u32
        };
        (current, ready(current, true) | ready((current + 1) % count, false) << 1 | ready((current + count - 1) % count, false) << 2)
    }

    #[cfg(test)]
    pub fn places(&self) -> String {
        self.pictures.iter().map(|s| format!("[{:?} {}x{} zoom {} big {} {}]", s.index, s.w, s.h, s.zoom, s.big, if s.px.is_some() { "here" } else { "read" })).collect()
    }

    /// How many places for pictures are held (for the memory notes of a test firmware).
    pub fn pictures_held(&self) -> usize {
        self.pictures.len()
    }

    /// Gives the memory of the pictures back. What the worker is reading is dropped when it comes.
    pub fn release_pictures(&mut self) {
        self.counting = false;
        if !self.pictures.is_empty() || self.no_room {
            self.pictures = Vec::new();
            self.reply = None;
            self.no_room = false;
            self.last = None;
            self.turn = PICTURE_TURN.fetch_add(1, core::sync::atomic::Ordering::AcqRel) + 1;
        }
    }

    /// Takes the places, once: one for the selected console (whole), then one for each neighbor
    /// (every `scale`-th pixel) as long as memory stays free after it. Without memory for all of
    /// them fewer pictures are shown; without any, the general one.
    fn take_pictures(&mut self) {
        if !self.pictures.is_empty() || self.no_room {
            return;
        }
        let (small, scale) = ((console_art::W * console_art::H) as usize, self.scale() as usize);
        let mut places = Vec::new();
        if places.try_reserve_exact(3).is_ok() {
            for place in 0..3 {
                let mut px = Vec::new();
                // The whole picture of the selected console, where the screen shows it enlarged:
                // one large piece. Without it the selected console is read smaller, as a neighbor.
                let big = place == 0 && scale > 1 && px.try_reserve_exact(small * scale * scale).is_ok();
                if !big && (place > 0 && !room_for(small * 2) || px.try_reserve_exact(small).is_err()) {
                    break;
                }
                places.push(Slot { index: None, w: 0, h: 0, zoom: 1, big, px: Some(px) });
            }
        }
        self.no_room = places.is_empty();
        self.pictures = if places.is_empty() { Vec::new() } else { places };
        self.reply = (!self.pictures.is_empty()).then(Reply::default);
        self.turn = PICTURE_TURN.load(core::sync::atomic::Ordering::Acquire);
    }

    /// Frees the places of the consoles that left the view. Where the selected console's picture
    /// is whole and a neighbor's is not, the whole place serves only the selected one: the picture
    /// of a console that became a neighbor is copied, smaller, into a free place.
    fn tidy_pictures(&mut self) {
        let (shown, scale) = (self.shown(), self.scale());
        for slot in &mut self.pictures {
            if slot.px.is_some() && slot.index.is_some() && !shown.contains(&slot.index) {
                slot.index = None;
            }
        }
        if scale == 1 || self.pictures.is_empty() {
            return;
        }
        let (whole, rest) = self.pictures.split_at_mut(1);
        let whole = &mut whole[0];
        if !whole.big {
            return;
        }
        let (Some(from), Some(_)) = (whole.px.as_ref(), whole.index) else {
            return;
        };
        if whole.index == shown[0] {
            for slot in rest.iter_mut().filter(|slot| slot.index == whole.index && slot.px.is_some()) {
                slot.index = None;
            }
            return;
        }
        if !rest.iter().any(|slot| slot.index == whole.index) {
            if let Some(to) = rest.iter_mut().find(|slot| slot.index.is_none() && slot.px.is_some()) {
                let (w, h) = ((whole.w + scale - 1) / scale, (whole.h + scale - 1) / scale);
                let px = to.px.as_mut().unwrap();
                px.clear();
                if (w * h) as usize <= px.capacity() {
                    for y in 0..h {
                        px.extend((0..w).map(|x| from[(y * scale * whole.w + x * scale) as usize]));
                    }
                    (to.index, to.w, to.h, to.zoom) = (whole.index, w, h, scale);
                }
            }
        }
        whole.index = None;
    }

    /// The picture to be looked for on the card, with the place it is read into: of the selected
    /// console, then of its neighbors. Asked again until there is none: each has its own place.
    pub fn wanted_picture(&mut self) -> Option<WantedPicture> {
        if !self.pictures_shown() || self.leaving {
            self.release_pictures();
            return None;
        }
        if self.no_room && self.core_list.current() != self.last {
            // Another console: the memory may be there now.
            (self.no_room, self.last) = (false, self.core_list.current());
        }
        self.take_pictures();
        if self.pictures.is_empty() {
            return None;
        }
        let (current, count) = (self.core_list.current(), self.cores.len());
        if let (Some(last), Some(now)) = (self.last, current) {
            if last != now && count > 0 {
                self.forward = now == (last + 1) % count;
            }
        }
        self.last = current;
        self.tidy_pictures();
        let reply = self.reply.get_or_insert_default().clone();
        let scale = self.scale();
        // Without the large place the selected console is held as its neighbors are.
        let whole = scale == 1 || self.pictures.iter().any(|slot| slot.big);
        for (place, index) in self.shown().into_iter().enumerate() {
            let (Some(index), selected) = (index, place == 0) else {
                continue;
            };
            if self.pictures.iter().any(|slot| slot.index == Some(index) && (!selected || !whole || slot.zoom == 1)) {
                continue;
            }
            let fits = |slot: &Slot| slot.px.is_some() && (!whole || scale == 1 || slot.big == selected);
            let free = self.pictures.iter().position(|slot| slot.index.is_none() && fits(slot));
            // The selected console takes a neighbor's place when there are fewer places than three.
            let free = free.or_else(|| {
                selected.then(|| self.pictures.iter().position(|slot| slot.index != Some(index) && fits(slot))).flatten()
            });
            let Some(place) = free else {
                continue;
            };
            let slot = &mut self.pictures[place];
            let zoom = if selected && whole { 1 } else { scale };
            (slot.index, slot.w, slot.h, slot.zoom) = (Some(index), 0, 0, zoom);
            return Some(WantedPicture { index, zoom: zoom as usize, turn: self.turn, px: slot.px.take()?, place, reply });
        }
        None
    }

    /// The lines of the pictures, end exclusive.
    pub(crate) fn picture_lines(&self) -> (i32, i32) {
        let plate = self.plate();
        let top = plate.y + (plate.h - console_art::H * self.scale()) / 2;
        (top, top + console_art::H * self.scale())
    }

    /// The lines a frame draws last, end exclusive, while a picture is being read: at a step along
    /// the row that takes less than the rest of the frame, so the picture is in the same frame.
    /// With a button held there is no time for a second one before the next step.
    pub fn late_lines(&self) -> Option<(i32, i32)> {
        (self.pictures_shown() && !self.cores.is_empty() && self.pictures.iter().any(|slot| slot.px.is_none())).then(|| self.picture_lines())
    }

    /// Take the worker's answers, if any came. The lines of the pictures are to be drawn again,
    /// unless the frame being drawn has them still `ahead`.
    pub fn take_answer(&mut self, ahead: bool) {
        let Some(reply) = self.reply.clone() else { return };
        let answers = core::mem::take(&mut *reply.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
        let dirty = self.dirty;
        for Answer { place, turn, px, size } in answers.into_iter().flatten() {
            self.set_picture(place, turn, px, size);
        }
        if ahead {
            self.dirty = dirty;
        }
    }

    /// The worker's answer: the place with what was read into it, and the size of that, or none
    /// when the card has no picture for the console.
    fn set_picture(&mut self, place: usize, turn: u32, px: Vec<u16>, size: Option<(usize, usize)>) {
        // The pictures were given back meanwhile: this memory goes too.
        if turn != self.turn {
            return;
        }
        let Some(slot) = self.pictures.get_mut(place).filter(|slot| slot.px.is_none()) else {
            return;
        };
        (slot.w, slot.h) = match size {
            Some((w, h)) if px.len() == w * h => (w as i32, h as i32),
            _ => (0, 0),
        };
        slot.px = Some(px);
        self.tidy_pictures();
        // Only the lines of the pictures: a whole frame takes about 40 ms on the console, and
        // the pictures of a step would cost as much as the step itself.
        let (top, bottom) = self.picture_lines();
        self.mark(top, bottom);
    }

    /// For the tools that draw the screens: other pixels for the picture of a console that has one.
    pub fn put_picture(&mut self, index: usize, w: usize, h: usize, pixels: &[u16]) {
        if let Some(slot) = self.pictures.iter_mut().find(|slot| slot.index == Some(index) && slot.zoom == 1) {
            if let Some(px) = slot.px.as_mut().filter(|px| pixels.len() == w * h && w * h <= px.capacity()) {
                px.clear();
                px.extend_from_slice(pixels);
                (slot.w, slot.h) = (w as i32, h as i32);
                self.mark_all();
            }
        }
    }

    /// The console whose number of games is to be looked for, and the turn: one at a time, each
    /// once, and only while no picture is being read, so that no picture waits for the index.
    pub fn wanted_games(&mut self) -> Option<(usize, u32)> {
        if !self.pictures_shown() || self.leaving || self.counting || self.pictures.iter().any(|slot| slot.px.is_none()) {
            return None;
        }
        let index = self.shown().into_iter().flatten().find(|&index| self.counted.get(index) == Some(&false))?;
        self.counting = true;
        Some((index, self.turn))
    }

    /// The card index was replaced: discard cached counts and request the selected picture again.
    pub fn invalidate_index(&mut self) {
        self.games.fill(None);
        self.counted.fill(false);
        self.release_pictures();
        self.mark_all();
    }

    /// GB-408: how many games the card's index lists for the core at `index`.
    pub fn set_games(&mut self, index: usize, games: Option<u32>) {
        self.counting = false;
        if let Some(counted) = self.counted.get_mut(index) {
            *counted = true;
        }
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
            self.release_pictures();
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
        self.leaving = false;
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
        // The places and what was asked for belong to the old list.
        self.release_pictures();
        self.cores = cores;
        self.games = vec![None; self.cores.len()];
        self.counted = vec![false; self.cores.len()];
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
        self.release_pictures();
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
        self.release_pictures();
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
                Key::Left => {
                    self.leaving = false;
                    self.core_list.up(CORE_ROW, visible)
                }
                Key::Right => {
                    self.leaving = false;
                    self.core_list.down(CORE_ROW, visible)
                }
                Key::A if !repeat => {
                    if let Some(current) = self.core_list.current() {
                        self.selected = current;
                        self.leaving = true;
                        self.release_pictures();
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
                    self.release_pictures();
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
        self.release_pictures();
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
        widgets::clear(px, c);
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

    fn draw_container<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>, list: &List, row: i32) {
        widgets::list_frame(span, c, self.container(), self.view(), list, row);
    }

    #[inline(never)]
    fn draw_hints<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>, hints: &[(&[u16; 12], &str)]) {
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
    fn draw_box<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>, text: &str, max: i32) {
        let widest = text.lines().map(|line| FONT12.text_width(line)).max().unwrap_or(0);
        let lines = text.lines().count().max(1) as i32;
        let rect = self.centered((widest + 16).min(max), lines * LINE + 16);
        if !rect.has_line(span.y) {
            return;
        }
        widgets::overlay(span, c, rect);
        for (index, line) in text.lines().enumerate() {
            span.text_middle(&FONT12, rect.x + 8, rect.w - 16, rect.y + 8 + index as i32 * LINE, line, c.fg_surface, rect);
        }
    }

    #[inline(never)]
    fn draw_list<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        if self.cores.is_empty() {
            self.draw_box(span, c, "Loading...", i32::MAX);
            if c.look.backdrop() {
                return;
            }
        }
        self.draw_container(span, c, &self.core_list, CORE_ROW);
        let view = self.view();
        if view.has_line(span.y) {
            let index = ((span.y - view.y + self.core_list.scroll()) / CORE_ROW) as usize;
            if let Some(core) = self.cores.get(index) {
                let top = view.y - self.core_list.scroll() + index as i32 * CORE_ROW + 2;
                let selected = self.core_list.current() == Some(index);
                let (name, _) = self.columns_exact(core);
                let name_x = view.x + if c.look.style().is_some() { 6 } else { 2 };
                let author_x = (name_x as f32 + name + 6.0).round() as i32;
                let author_w = view.right() - 2 - author_x;
                let name_w = name as i32;
                let fg = c.look.style().filter(|_| selected).map_or(if selected { c.fg_highlight } else { c.fg }, |s| look::rgb(s.row_ink.text));
                let at = if selected { self.marquee_at } else { (0, 0) };
                for (by, shadow) in [(1, true), (0, false)] {
                    let Some(color) = (if shadow { widgets::row_shadow(c).filter(|_| selected) } else { Some(fg) }) else { continue };
                    if at.0 > 0 {
                        let clip = Rect::new(name_x, top, name_w, LINE).intersect(&view);
                        span.text(&FONT12, name_x - at.0 + by, top + by, &core.name, color, clip);
                    } else {
                        span.text_fit(&FONT12, name_x + by, name_w, top + by, &core.name, color, view);
                    }
                    let author_fg = if shadow || (selected && c.look.style().is_some()) { color } else { c.text_secondary };
                    if at.1 > 0 {
                        let clip = Rect::new(author_x, top, author_w, LINE).intersect(&view);
                        span.text(&FONT12, author_x - at.1 + by, top + by, &core.author, author_fg, clip);
                    } else {
                        span.text_right(&FONT12, author_x + by, author_w, top + by, &core.author, author_fg, view);
                    }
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
        // GB-437: with a box under the name too, both are a little smaller and higher.
        let (top, over) = if self.boxed { (0, 14) } else { (2, 18) };
        let (w, h) = (console_art::W * s + 20, console_art::H * s + over);
        Rect::new(area.x + (area.w - w) / 2, area.y + top, w, h)
    }

    /// GB-437: the background is not plain: the name of a console has a box.
    pub fn set_boxed(&mut self, boxed: bool) {
        self.boxed = boxed;
    }

    /// The picture of the console at `index`, in the middle of the place with its top left corner at
    /// (`x`, `y`): the card's, or the general one when the card has none. Nothing while the card's
    /// answer has not come, so that the general picture does not flash before the console's own.
    fn draw_console<P: Pixel>(&self, span: &mut Span<P>, index: usize, x: i32, y: i32, faded: bool, clip: Rect) {
        let s = self.scale();
        // The whole picture when there are two of a console.
        let ready = self.pictures.iter().filter(|slot| slot.index == Some(index) && slot.px.is_some());
        let Some((picture, px)) = ready.min_by_key(|slot| slot.zoom).and_then(|slot| Some((slot, slot.px.as_ref()?))) else {
            if self.no_room && !faded {
                console_art::draw(span, console_art::art(), x, y, s, faded, clip);
            }
            return;
        };
        if picture.w == 0 {
            return console_art::draw(span, console_art::art(), x, y, s, faded, clip);
        }
        let (zoom, w, h) = (picture.zoom, picture.w, picture.h);
        let (left, first) = (x + (console_art::W * s - w * zoom) / 2, y + (console_art::H * s - h * zoom) / 2);
        if span.y < first || span.y >= first + h * zoom || !clip.has_line(span.y) {
            return;
        }
        let row = ((span.y - first) / zoom * w) as usize;
        let from = left.max(clip.x).max(span.x);
        let to = (left + w * zoom).min(clip.right()).min(span.x + span.px.len() as i32);
        for at in from..to {
            if faded && (at + span.y) & 1 != 0 {
                continue;
            }
            if let Some([r, g, b]) = super::games_index::rgb(px[row + ((at - left) / zoom) as usize]) {
                span.px[(at - span.x) as usize] = P::from_rgb(r, g, b);
            }
        }
    }

    /// GB-349: the consoles of the Easy menu.
    #[inline(never)]
    fn draw_consoles<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let area = self.area();
        if self.cores.is_empty() {
            let w = FONT12.text_width("Loading...") + 24;
            let rect = self.centered(w, LINE + 12);
            if c.look.style().is_some() {
                widgets::overlay(span, c, rect);
            } else {
                span.pill(rect, 8, c.surface);
            }
            span.text_middle(&FONT12, rect.x, rect.w, rect.y + 6, "Loading...", c.fg_surface, rect);
            return;
        }
        widgets::pill_hints(span, c, self.screen, &[("B", "Back")], &[("A", "Games")]);
        let (count, s) = (self.cores.len(), self.scale());
        let current = self.core_list.current().unwrap_or(0).min(count - 1);
        let plate = self.plate();
        let top = plate.y + (plate.h - console_art::H * s) / 2;
        let core = &self.cores[current];
        let line = self.console_line(current);
        let name = plate.bottom() + 5;
        let (style, caption) = (c.look.style(), c.look.caption(c));
        // The box under the name: one of its own, or the card of the picture, which it makes larger.
        let wide = FONT12B.text_width(&core.name).max(FONT10.text_width(line.as_str())) + 16;
        let named = wide.max(plate.w + 24).min(area.w - 40);
        let named = Rect::new(area.x + (area.w - named) / 2, name - 3, named, LINE + FONT10.line_height + 3);
        let card = if style.is_some() && caption.is_none() { Rect::new(named.x, plate.y, named.w, named.bottom() - plate.y) } else { plate };
        // How far the neighbors are from it, and how far up their own cards begin.
        let away = if style.is_some() { 28 } else { 14 };
        // The neighbors, faded, as far as the screen shows them.
        if count > 1 {
            for (index, x) in [((current + count - 1) % count, card.x - away - console_art::W * s), ((current + 1) % count, card.right() + away)] {
                if count > 2 || index != current && (x > plate.x) == (index > current) {
                    if let Some(style) = style {
                        let side = Rect::new(x - 6, top + 2, console_art::W * s + 12, console_art::H * s - 4);
                        look::draw(span, side, &look::Paint { edge: None, ..style.card });
                        self.draw_console(span, index, x, top, false, side);
                    } else {
                        self.draw_console(span, index, x, top, true, self.screen);
                    }
                }
            }
            // An arrow at each side of the plate.
            let middle = plate.y + plate.h / 2;
            let d = (span.y - middle).abs();
            if let (Some(style), true) = (style, d < 5) {
                span.fill(Rect::new(card.x - 13 + d, span.y, 5 - d, 1), look::rgb(style.arrow));
                span.fill(Rect::new(card.right() + 8, span.y, 5 - d, 1), look::rgb(style.arrow));
            } else if d < 4 {
                span.fill(Rect::new(plate.x - 9 + d, span.y, 2, 1), c.text_dim);
                span.fill(Rect::new(plate.right() + 7 - d, span.y, 2, 1), c.text_dim);
            }
        }
        match style {
            Some(style) => look::draw(span, card, &style.card),
            None => span.pill(plate, 10, c.surface),
        }
        self.draw_console(span, current, plate.x + 10, top, false, plate);
        if let Some((paint, _)) = &caption {
            look::draw(span, named, paint);
        }
        let text = if style.is_some() { Rect::new(named.x + 6, area.y, named.w - 12, area.h) } else { area };
        if let Some((_, Some(ink))) = &caption {
            look::write(span, &FONT12B, text.x, text.w, name - 1, &core.name, ink, 1, area);
            look::write(span, &FONT10, text.x, text.w, name + LINE - 2, line.as_str(), ink, 1, area);
        } else {
            span.text_middle(&FONT12B, text.x, text.w, name, &core.name, c.fg, area);
            span.text_middle(&FONT10, text.x, text.w, name + LINE - 1, line.as_str(), c.text_secondary, area);
        }
        // Where the console is in the row: a dot per console, or its number when they are many.
        let dots = if self.boxed { named.bottom() + 5 } else { name + LINE + FONT10.line_height + 3 };
        if let (true, Some(paint)) = (self.boxed, style.map_or(c.look.panel(c), |s| s.dots)) {
            let w = if count <= 16 { count as i32 * 6 + 5 } else { 56 };
            look::draw(span, Rect::new(area.x + (area.w - w) / 2, dots - 3, w, 9), &paint);
        }
        if count <= 16 {
            if (dots..dots + 3).contains(&span.y) {
                let left = area.x + (area.w - (count as i32 * 6 - 3)) / 2;
                for i in 0..count {
                    span.fill(Rect::new(left + i as i32 * 6, dots, 3, 3), match (style, i == current) {
                        (Some(style), true) => look::rgb(style.dot_on),
                        (Some(style), false) => look::rgb(style.dot),
                        (None, true) => c.text,
                        (None, false) => c.border_dim,
                    });
                }
            }
        } else {
            use core::fmt::Write as _;
            let mut place = StackStr::<16>::new();
            let _ = write!(place, "{} / {}", current + 1, count);
            span.text_middle(&FONT10, area.x, area.w, dots - 3, place.as_str(), c.text_secondary, area);
        }
    }

    #[inline(never)]
    fn draw_detail<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let area = self.area();
        let (name, author) = self.cores.get(self.selected).map_or(("", ""), |core| (core.name.as_str(), core.author.as_str()));
        // Two lines between two equal spaces, then the two buttons.
        let space = (area.h - 4 * GAP - 2 * LINE - 2 * BUTTON) as f32 / 2.0;
        let top = (area.y as f32 + space + GAP as f32).round() as i32;
        let labels = FONT12B.text_width("Name:").max(FONT12B.text_width("Author:"));
        let values = FONT12.text_width(name).max(FONT12.text_width(author)).min(area.w - labels - if c.look.backdrop() { 16 } else { 8 });
        let x = (area.x as f32 + (area.w - labels - 8 - values) as f32 / 2.0).round() as i32;
        widgets::panel(span, c, Rect::new(area.x, top - 4, area.w, 2 * LINE + 8));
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
            if widgets::style_button(span, c, rect, rect.y + (BUTTON - LINE) / 2, text, focused) {
                continue;
            }
            span.panel(rect, fill, border);
            span.text_middle(&FONT12, rect.x, rect.w, rect.y + (BUTTON - LINE) / 2, text, color, rect);
        }
    }

    #[inline(never)]
    fn draw_files<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let area = self.area();
        widgets::panel(span, c, Rect::new(area.x, area.y, area.w, LINE));
        span.text(&FONT12, area.x + if c.look.backdrop() { 4 } else { 0 }, area.y, &self.path, c.fg, area);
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
                let fg = c.look.style().filter(|_| selected).map_or(if selected { c.fg_highlight } else { c.fg }, |s| look::rgb(s.row_ink.text));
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
                widgets::overlay(span, c, rect);
                for (index, text) in ASK.iter().enumerate() {
                    let item = Rect::new(rect.x + 8, rect.y + 8 + GAP + index as i32 * (BUTTON + GAP), item_w, BUTTON);
                    if widgets::style_button(span, c, item, item.y + (BUTTON - LINE) / 2, text, index == focused) {
                        continue;
                    }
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

    #[inline(never)]
    fn draw_error<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let area = self.area();
        widgets::panel(span, c, Rect::new(area.x, area.y, area.w, area.h - HINT - GAP));
        span.text_middle(&FONT12B, area.x, area.w, area.y, "Core Error", c.fg, area);
        // The message, wrapped, in the middle of what is left above the hint.
        let inset = if c.look.backdrop() { 4 } else { 0 };
        let space = Rect::new(area.x + inset, area.y + LINE + GAP, area.w - 2 * inset, area.h - LINE - HINT - 2 * GAP);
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

    /// The worker's part: a picture of 4 x 2 for every console but the seventh.
    fn answer(s: &mut CoresScreen, mut wanted: WantedPicture) {
        let size = (wanted.index != 7).then(|| {
            wanted.px.clear();
            wanted.px.extend([0x8000 | wanted.index as u16; 8]);
            (4, 2)
        });
        wanted.answer(size);
        s.take_answer(false);
    }

    #[test]
    fn three_places_are_taken_once_and_a_step_asks_for_no_memory() {
        // GB-434: all pictures are on the card; an empty answer leaves the general one.
        let mut s = open(1);
        s.set_easy(true);
        s.set_cores(cores(8), 0);
        // The selected console first, then the next and the previous, each into its own place; there
        // is no fourth. The number of games waits until all have come, in whatever order.
        let mut asked = Vec::new();
        for index in [0, 1, 7] {
            let wanted = s.wanted_picture().unwrap();
            assert_eq!((wanted.index, wanted.zoom, wanted.px.capacity()), (index, 1, 96 * 64));
            asked.push(wanted);
        }
        for at in [1, 1, 0] {
            assert!(s.wanted_picture().is_none() && s.wanted_games().is_none() && s.late_lines().is_some());
            answer(&mut s, asked.remove(at));
        }
        assert!(s.wanted_picture().is_none() && s.late_lines().is_none());
        for index in [0, 1, 7] {
            assert_eq!(s.wanted_games().map(|w| w.0), Some(index));
            assert!(s.wanted_games().is_none());
            s.set_games(index, None);
        }
        assert!(s.wanted_games().is_none());
        assert!(s.pictures.iter().any(|slot| slot.index == Some(7) && slot.w == 0));
        let places: Vec<_> = s.pictures.iter().map(|slot| slot.px.as_ref().unwrap().as_ptr()).collect();
        // Steps along the row: the new console is already here, its new neighbor is read into the
        // place that became free, and the three places are the same memory all along.
        for step in 1..20 {
            press(&mut s, if step < 12 { Key::Right } else { Key::Left });
            let current = s.core_list.current().unwrap();
            assert!(s.pictures.iter().any(|slot| slot.index == Some(current) && slot.px.is_some()));
            while let Some(wanted) = s.wanted_picture() {
                assert!(places.contains(&wanted.px.as_ptr()));
                answer(&mut s, wanted);
            }
            let mut now: Vec<_> = s.pictures.iter().map(|slot| slot.px.as_ref().unwrap().as_ptr()).collect();
            now.sort();
            let mut before = places.clone();
            before.sort();
            assert_eq!(now, before);
        }
        // After a step to the left the neighbor on the left is read first.
        press(&mut s, Key::Left);
        let current = s.core_list.current().unwrap();
        let wanted = s.wanted_picture().unwrap();
        assert_eq!(wanted.index, (current + 7) % 8);
        answer(&mut s, wanted);
        // Two steps before anything was read: the selected console comes first.
        press(&mut s, Key::Right);
        press(&mut s, Key::Right);
        press(&mut s, Key::Right);
        assert_eq!(s.wanted_picture().unwrap().index, s.core_list.current().unwrap());
    }

    #[test]
    fn the_pictures_are_given_back_before_a_core_or_the_games_and_a_late_answer_is_dropped() {
        let mut s = open(1);
        s.set_easy(true);
        s.set_cores(cores(8), 0);
        let wanted = s.wanted_picture().unwrap();
        assert_eq!(s.pictures_held(), 3);
        // A on a console: the places are free before the action is carried out.
        assert!(matches!(press(&mut s, Key::A), Some(Action::Games(_) | Action::Run(_))));
        assert_eq!(s.pictures_held(), 0);
        assert_ne!(wanted.turn, PICTURE_TURN.load(core::sync::atomic::Ordering::Acquire));
        answer(&mut s, wanted);
        assert_eq!(s.pictures_held(), 0);
        // Nothing is taken again while the games or the core start.
        assert!(s.wanted_picture().is_none());
        assert_eq!(s.pictures_held(), 0);
        // A step along the row: the screen was not left after all.
        press(&mut s, Key::Right);
        let wanted = s.wanted_picture().unwrap();
        assert_eq!(s.pictures_held(), 3);
        // A new list of cores: the places of the old one go, with what was asked for.
        s.set_cores(cores(5), 0);
        assert_eq!(s.pictures_held(), 0);
        answer(&mut s, wanted);
        assert_eq!(s.pictures_held(), 0);
        // Leaving the screen gives them back as well.
        let _ = s.wanted_picture();
        assert_eq!(s.pictures_held(), 3);
        s.set_active(false, SCREEN);
        assert_eq!(s.pictures_held(), 0);
    }

    #[test]
    fn without_the_large_place_the_selected_console_is_read_smaller() {
        // rev4: the whole picture of the selected console is 49 KB in one piece. When the heap has
        // no such piece, the three small places serve, and every console is read at half size.
        let mut s = CoresScreen::new();
        s.set_active(true, Rect::new(0, 0, 480, 320));
        s.set_easy(true);
        s.set_cores(cores(8), 0);
        let wanted = s.wanted_picture().unwrap();
        assert_eq!((wanted.zoom, wanted.px.capacity()), (1, 192 * 128));
        s.release_pictures();
        s.pictures = (0..3).map(|_| Slot { index: None, w: 0, h: 0, zoom: 1, big: false, px: Some(Vec::with_capacity(96 * 64)) }).collect();
        s.turn = PICTURE_TURN.load(core::sync::atomic::Ordering::Acquire);
        for index in [0, 1, 7] {
            let wanted = s.wanted_picture().unwrap();
            assert_eq!((wanted.index, wanted.zoom, wanted.px.capacity()), (index, 2, 96 * 64));
            answer(&mut s, wanted);
        }
        assert!(s.wanted_picture().is_none());
        for _ in 0..10 {
            press(&mut s, Key::Right);
            let current = s.core_list.current().unwrap();
            assert!(s.pictures.iter().any(|slot| slot.index == Some(current) && slot.px.is_some()));
            while let Some(wanted) = s.wanted_picture() {
                assert_eq!(wanted.zoom, 2);
                answer(&mut s, wanted);
            }
            assert_eq!(s.pictures_held(), 3);
        }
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
            look: crate::ui::look::Look::Flat,
            bg_rgb: [0; 3],
            bg: 0u8, surface: 1, surface_alt: 2, highlight: 3, border: 4, border_dim: 5, text: 6, text_dim: 7,
            text_secondary: 8, icon: 9, fg: 10, fg_highlight: 11, fg_surface: 12, fg_accent: 27,
            logo_face: 13, logo: crate::ui::logo::PLAIN, status_rgb: [0; 3], fg_rgba: [15, 0, 0, 255], status_bg: 20, status_fg: 21, icon_dim: 22,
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
