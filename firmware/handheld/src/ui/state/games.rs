//! GB-348: the Games screen's side of the card: the index and the pictures are opened while the
//! screen is shown, read as the screen asks, and closed before a game starts.
//!
//! GB-368: the card is read by the worker. The UI asks and goes on with the buttons; what was
//! read comes back as a message. One request is on its way at a time, and an answer to a screen
//! that was left or opened again since is dropped.

use std::{cell::Cell, cell::RefCell, fs::File, path::PathBuf, sync::Mutex};

use crate::kvs;
use crate::ui::games_index::{self, ConsoleList, Index, Thumbs};
use crate::ui::games_screen::{self, Action, Loaded, Opened, Wanted};
use crate::ui::shell::ScreenId;
use crate::worker;

use super::cores::BASE_DIR;
use super::UiState;

/// What the worker found when it opened the index.
pub enum Answer {
    Opened(Opened),
    /// The card has no index (or it cannot be read).
    Missing,
    /// GB-390: the index lists no game of the console that was asked for.
    NoGames,
}

// ---- the UI's side ----

#[derive(Clone, Copy)]
struct Asking {
    /// The screen is shown and the worker was told to open the index.
    open: bool,
    /// A request is on its way.
    asked: bool,
    /// Counts the times the screen was opened or left: an answer carries the number it was asked under.
    turn: u32,
}

thread_local! {
    static ASKING: Cell<Asking> = const { Cell::new(Asking { open: false, asked: false, turn: 0 }) };
}

/// The screen was entered: have the index of the card opened.
pub(crate) fn open() {
    let turn = ASKING.get().turn.wrapping_add(1);
    ASKING.set(Asking { open: true, asked: false, turn });
    let console = games_screen::with(|s| s.console().map(|c| c.id.clone()));
    worker::send(worker::Message::GamesOpen(turn, console));
}

/// Ask for what the screen is missing after a button, unless an answer is still to come (the
/// screen is asked again when it has come).
pub(crate) fn fill() {
    let asking = ASKING.get();
    if !asking.open || asking.asked {
        return;
    }
    let wanted = games_screen::with(|s| s.wanted());
    if wanted != Wanted::default() {
        ASKING.set(Asking { asked: true, ..asking });
        worker::send(worker::Message::GamesRead(asking.turn, wanted));
    }
}

/// The screen is not shown: its files are closed. Called on every pass of the UI.
pub(crate) fn close() {
    let asking = ASKING.get();
    if asking.open {
        ASKING.set(Asking { open: false, asked: false, turn: asking.turn.wrapping_add(1) });
        worker::send(worker::Message::GamesClose);
    }
}

/// The worker has opened the index. Returns the id of a core to run in place of the screen:
/// GB-390: the console whose games were asked for has none in the index (or the card has no
/// index), so its files are chosen from the folders, as before.
pub(crate) fn opened(turn: u32, answer: Answer) -> Option<String> {
    if ASKING.get().turn != turn {
        return None;
    }
    let console = games_screen::with(|s| s.console().map(|c| c.id.clone()));
    match (answer, console) {
        (Answer::Opened(opened), _) => {
            games_screen::with(|s| s.set_index(opened));
            set_title();
        }
        (Answer::Missing | Answer::NoGames, Some(id)) => {
            games_screen::with(|s| s.set_console(None));
            return Some(id);
        }
        (Answer::Missing | Answer::NoGames, None) => games_screen::with(|s| s.set_missing()),
    }
    fill();
    None
}

/// The title says which games are listed, and how many.
fn set_title() {
    let title = games_screen::with(|s| s.title());
    crate::ui::chrome::with(|c| c.set_title(&title));
}

/// The worker has read what was asked for.
pub(crate) fn loaded(turn: u32, loaded: Loaded) {
    let asking = ASKING.get();
    if asking.turn != turn {
        return;
    }
    ASKING.set(Asking { asked: false, ..asking });
    games_screen::with(|s| s.put(loaded));
    // GB-399: a search that has nothing more to type goes on to its list by itself.
    set_title();
    // The picture is asked for once its row is known, and the list may have moved on.
    fill();
}

/// The game that was chosen is not on the card.
pub(crate) fn run_failed() {
    games_screen::with(|s| s.set_starting(false));
    crate::ui::send(crate::ui::Message::Notification(crate::ui::Notification::new_alert(
        "Game not found: make the game list again".to_string(),
    )));
}

/// What the Games screen asks for after a button.
pub(crate) fn carry_out(state: &RefCell<UiState>, action: Option<Action>) {
    match action {
        None => {}
        Some(Action::MainMenu) => super::set_screen(ScreenId::MainMenu),
        Some(Action::Consoles) => super::set_screen(ScreenId::Cores),
        Some(Action::View) => {
            set_title();
            fill();
        }
        Some(Action::Favorite(game, on)) => {
            set_title();
            worker::send(worker::Message::GamesFavorite(game, on));
            fill();
        }
        Some(Action::Run(game)) => {
            {
                let mut state = state.borrow_mut();
                state.game_cartridge = false;
                state.game_from_games = true;
            }
            worker::send(worker::Message::GamesRun(game));
        }
    }
}

// ---- the worker's side ----

struct Open {
    index: Index<File>,
    /// GB-390: the list of the console whose games are shown.
    list: Option<ConsoleList>,
    thumbs: Option<Thumbs<File>>,
    /// The games played last: the place in the index and the path.
    recent: Vec<(u32, String)>,
    /// GB-392: the favorites, as they are written on the card.
    favorites: Vec<(u32, String)>,
}

static OPEN: Mutex<Option<Open>> = Mutex::new(None);

fn files() -> std::sync::MutexGuard<'static, Option<Open>> {
    OPEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn dir() -> PathBuf {
    PathBuf::from(BASE_DIR).join(games_index::DIR)
}

/// GB-376: through a temporary file, as the saves: a write that fails or is cut short leaves the
/// list as it was.
fn write_list(name: &str, list: &[(u32, String)]) {
    use std::io::Write as _;
    let path = dir().join(name);
    let tmp = crate::util::atomic_file::tmp_path(&path);
    let written = File::create(&tmp).and_then(|mut file| {
        file.write_all(games_index::recent_text(list).as_bytes())?;
        crate::util::atomic_file::finalize(file, &tmp, &path)
    });
    if let Err(e) = written {
        log::warn!("games: {name} not written: {e}");
        let _ = std::fs::remove_file(&tmp);
    }
}

/// GB-375: `recent.txt` or `favorites.txt`, or as much of it as it should ever hold.
fn read_list(name: &str, bytes: u64, most: usize) -> Vec<(u32, String)> {
    use std::io::Read as _;
    let mut text = Vec::new();
    match File::open(dir().join(name)) {
        Ok(file) => {
            if file.take(bytes).read_to_end(&mut text).is_err() {
                text.clear();
            }
        }
        Err(_) => return Vec::new(),
    }
    games_index::list_parse(&String::from_utf8_lossy(&text), most)
}

/// Open the index of the card and tell the screen.
pub(crate) fn worker_open(turn: u32, console: Option<String>) {
    let mut files = files();
    *files = None;
    let dir = dir();
    let index = File::open(dir.join(games_index::INDEX)).and_then(Index::open);
    let mut index = match index {
        Ok(index) => index,
        Err(e) => {
            log::info!("games: no index: {e}");
            crate::ui::send(crate::ui::Message::GamesOpened(turn, Answer::Missing));
            return;
        }
    };
    let thumbs = File::open(dir.join(games_index::THUMBS)).and_then(Thumbs::open).ok();
    let mut recent = read_list(games_index::RECENT, games_index::RECENT_BYTES, games_index::RECENT_MAX);
    let mut favorites = read_list(games_index::FAVORITES, games_index::FAVORITES_BYTES, games_index::FAVORITES_MAX);
    // After the index was written anew, the games played last and the favorites have other
    // places in it.
    if games_index::recent_resolve(&mut index, &mut recent) {
        write_list(games_index::RECENT, &recent);
    }
    if games_index::recent_resolve(&mut index, &mut favorites) {
        write_list(games_index::FAVORITES, &favorites);
    }
    let places: Vec<u32> = recent.iter().map(|r| r.0).collect();
    let starred: Vec<u32> = favorites.iter().map(|r| r.0).collect();
    let size = thumbs.as_ref().map(|t| (t.w, t.h)).unwrap_or((0, 0));
    let answer = match games_screen::open(&mut index, &places, &starred, console.as_deref(), size) {
        Ok(Some((opened, list))) => {
            *files = Some(Open { index, list, thumbs, recent, favorites });
            Answer::Opened(opened)
        }
        Ok(None) => Answer::NoGames,
        Err(e) => {
            log::warn!("games: index not read: {e}");
            Answer::Missing
        }
    };
    crate::ui::send(crate::ui::Message::GamesOpened(turn, answer));
    crate::link::log_memory_now("games");
}

/// Read what the screen is missing.
pub(crate) fn worker_read(turn: u32, wanted: Wanted) {
    if let Some(open) = files().as_mut() {
        let started = std::time::Instant::now();
        let loaded = games_screen::read(&wanted, &mut open.index, open.list.as_ref(), open.thumbs.as_mut());
        // GB-395: how long the card takes to look a text up, for the log.
        if let Some((text, found)) = &loaded.found {
            log::info!("games: search {text:?}: {} games in {} ms", found.count, started.elapsed().as_millis());
        }
        crate::ui::send(crate::ui::Message::GamesLoaded(turn, loaded));
    }
}

/// GB-392: X on a game: it is written among the favorites, or taken out.
pub(crate) fn worker_favorite(game: u32, on: bool) {
    let mut files = files();
    let Some(open) = files.as_mut() else { return };
    let Ok(path) = open.index.game(game).and_then(|record| open.index.path(&record)) else { return };
    if games_index::favorite_set(&mut open.favorites, game, &path, on) {
        write_list(games_index::FAVORITES, &open.favorites);
    }
}

pub(crate) fn worker_close() {
    *files() = None;
}

/// Start a game of the index: where it is on the card and which core runs it. None: it is not
/// there. The files are closed: the core needs the card's file slots.
pub(crate) fn worker_run(game: u32) -> Option<(String, PathBuf)> {
    let mut files = files();
    let chosen = (|| {
        let open = files.as_mut()?;
        let record = open.index.game(game).ok()?;
        let path = open.index.path(&record).ok()?;
        let core = open.index.core_id(record.core).ok()?;
        let file = PathBuf::from(BASE_DIR).join(&path);
        if !file.is_file() {
            log::warn!("games: {} is not on the card", file.display());
            return None;
        }
        games_index::recent_push(&mut open.recent, game, &path);
        write_list(games_index::RECENT, &open.recent);
        Some((core, file))
    })();
    match &chosen {
        Some((core, _)) => {
            *files = None;
            kvs::keys::LAST_CORE.set(core);
        }
        None => crate::ui::send(crate::ui::Message::GamesRunFailed),
    }
    chosen
}
