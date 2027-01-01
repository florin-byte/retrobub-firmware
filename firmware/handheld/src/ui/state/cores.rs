use std::{
    cell::RefCell,
    path::{Path, PathBuf},
};

use crate::{
    kvs,
    ui::cores_screen::{self, Action, Icon},
    ui::games_screen::{self, Console},
    ui::shell::ScreenId,
    worker,
};

use super::UiState;

pub const BASE_DIR: &str = "/sdcard/";

/// GB-325: carry out what the Cores screen asked for after a button. Called after leaving
/// `cores_screen::with`: most of these reach the screen again.
pub(crate) fn carry_out(state: &RefCell<UiState>, action: Option<Action>) {
    let Some(action) = action else { return };
    if action == Action::MainMenu {
        // A change of screen runs with the state free.
        super::set_screen(ScreenId::MainMenu);
        return;
    }
    let mut state = state.borrow_mut();
    match action {
        Action::FetchCores => worker::send(worker::Message::FetchCoreList),
        Action::Run(index) => {
            if let Some(id) = cores_screen::with(|s| s.core(index).map(|core| core.id.clone())) {
                state.cores_handle_run(id);
            }
        }
        Action::Games(index) => {
            // GB-390: the games of this console, in the Games screen. The console is the one
            // selected when the consoles are shown again.
            let Some(console) = cores_screen::with(|s| s.core(index).map(|c| Console { id: c.id.clone(), name: c.name.clone() }))
            else {
                return;
            };
            drop(state);
            kvs::keys::LAST_CORE.set(&console.id);
            let name = console.name.clone();
            games_screen::with(|s| s.set_console(Some(console)));
            super::set_screen(ScreenId::Games);
            crate::ui::chrome::with(|c| c.set_title(&name));
        }
        Action::FileChosen(index) => {
            let Some((name, icon)) = cores_screen::with(|s| s.file(index).map(|(name, icon)| (name.to_string(), icon)))
            else {
                return;
            };
            if icon == Icon::Nope {
                // No file
                state.cores_handle_file_select_selected(PathBuf::new(), "");
                return;
            }
            let path = state.core_file_select_directory.join(&name);
            // GB-162: a game of a system with "Dual Core Link" on is asked for first.
            let gba = match kvs::keys::LAST_CORE.get().as_deref() {
                Some("Game-Bub.GBA") => Some(true),
                Some("Game-Bub.GB") => Some(false),
                _ => None,
            };
            if gba.is_some_and(crate::link::link_play_enabled) && path.is_file() {
                state.core_file_select_pending = Some((path, name));
                cores_screen::with(|s| s.set_ask(true));
            } else {
                state.cores_handle_file_select_selected(path, &name);
            }
        }
        Action::FileUp => state.cores_handle_file_select_selected(PathBuf::new(), ".."),
        Action::FileAnswer(answer) => {
            cores_screen::with(|s| s.set_ask(false));
            let Some((path, name)) = state.core_file_select_pending.take() else { return };
            if answer < 0 {
                return;
            }
            crate::link::request_link_game(answer == 1);
            state.cores_handle_file_select_selected(path, &name);
        }
        Action::FileCancel => {
            state.core_file_select_pending = None;
            cores_screen::with(|s| s.set_ask(false));
            crate::ui::chrome::with(|c| c.title_cores());
            worker::send(worker::Message::CoreFileCancelled);
        }
        Action::MainMenu => {}
    }
}

/// GB-349, GB-434: look on the card for the pictures of the consoles the Easy menu shows (the
/// selected one and its two neighbors). GB-436: all that are missing at once, or one left behind by
/// a slow read would stay behind while a button is held. Asked once per console; without one the
/// firmware draws its general picture.
pub(crate) fn picture_fill() {
    #[cfg(feature = "scan-probe")]
    picture_probe();
    // The id goes on the stack: this runs at every step along the row of consoles. No core has one
    // that is too long for it (`core/info.rs`).
    let id = |s: &cores_screen::CoresScreen, index| s.core(index).and_then(|core| arrayvec::ArrayString::<32>::from(&core.id).ok());
    while let Some((wanted, id)) = cores_screen::with(|s| {
        let wanted = s.wanted_picture()?;
        let id = id(s, wanted.index);
        Some((wanted, id))
    }) {
        let Some(id) = id else {
            wanted.answer(None);
            cores_screen::with(|s| s.take_answer(false));
            continue;
        };
        #[cfg(feature = "scan-probe")]
        crate::scan_probe::event(b'Q', wanted.index as u32, 0);
        // GB-355: read by the worker, not by the thread that draws.
        crate::worker::send(crate::worker::Message::ConsolePicture(wanted, id));
    }
    if let Some((index, turn, id)) = cores_screen::with(|s| {
        let (index, turn) = s.wanted_games()?;
        Some((index, turn, id(s, index).unwrap_or_default()))
    }) {
        crate::worker::send(crate::worker::Message::ConsoleGames(index, turn, id));
    }
}

/// Test firmware: the memory when the places for the pictures are taken and given back, and how
/// long the reads between took.
#[cfg(feature = "scan-probe")]
fn picture_probe() {
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static HELD: AtomicU32 = AtomicU32::new(0);
    static SELECTED: AtomicU32 = AtomicU32::new(u32::MAX);
    let (held, (selected, ready)) = cores_screen::with(|s| (s.pictures_held() as u32, s.pictures_ready()));
    if held > 0 {
        crate::scan_probe::events_on(true);
        if SELECTED.swap(selected as u32, Relaxed) != selected as u32 {
            crate::scan_probe::event(b'K', selected as u32, ready);
        }
    }
    if HELD.swap(held, Relaxed) != held {
        let (reads, total, longest) = (PROBE_READS.swap(0, Relaxed), PROBE_US.swap(0, Relaxed), PROBE_MAX_US.swap(0, Relaxed));
        let mut text = arrayvec::ArrayString::<96>::new();
        use core::fmt::Write as _;
        let _ = write!(text, "console pictures: {held} places; since last: {reads} reads, {total} us, longest {longest} us");
        crate::scan_probe::mark(&text);
        if held == 0 {
            crate::scan_probe::events_on(false);
            crate::scan_probe::events_write();
            SELECTED.store(u32::MAX, Relaxed);
        }
    }
}
#[cfg(feature = "scan-probe")]
static PROBE_READS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
#[cfg(feature = "scan-probe")]
static PROBE_US: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
#[cfg(feature = "scan-probe")]
static PROBE_MAX_US: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// The worker's side of `picture_fill`: what the card has for the core, read into the place that
/// came with the request and sent back to the screen.
pub(crate) fn picture_read(mut wanted: cores_screen::WantedPicture, id: &str) {
    use core::sync::atomic::Ordering::Acquire;
    // The row of consoles was left meanwhile: the place is given back here, at once.
    if wanted.turn != cores_screen::PICTURE_TURN.load(Acquire) {
        return;
    }
    #[cfg(feature = "scan-probe")]
    let began = std::time::Instant::now();
    // The user's own picture (/games/consoles) comes before the one a core brings in its folder.
    // The paths are made on the stack. A picture larger than the place of one on this board is
    // refused.
    let (max_w, max_h) = if cfg!(feature = "rev4") { (192, 128) } else { (96, 64) };
    let size = ["games/consoles/", "cores/"].iter().zip([".rbi", "/icon.rbi"]).find_map(|(folder, end)| {
        use core::fmt::Write as _;
        let mut path = arrayvec::ArrayString::<96>::new();
        write!(path, "{BASE_DIR}{folder}{id}{end}").ok()?;
        let file = std::fs::File::open(path.as_str()).ok()?;
        crate::ui::games_index::read_picture_into(file, max_w, max_h, wanted.zoom, &mut wanted.px).ok()
    });
    #[cfg(feature = "scan-probe")]
    {
        use core::sync::atomic::Ordering::Relaxed;
        let took = began.elapsed().as_micros() as u32;
        crate::scan_probe::event(b'W', wanted.index as u32, took / 1000);
        PROBE_READS.fetch_add(1, Relaxed);
        PROBE_US.fetch_add(took, Relaxed);
        // Only the worker writes it (no `fetch_max`: the Xtensa compiler fails on it).
        if took > PROBE_MAX_US.load(Relaxed) {
            PROBE_MAX_US.store(took, Relaxed);
        }
    }
    if wanted.turn != cores_screen::PICTURE_TURN.load(Acquire) {
        return;
    }
    wanted.answer(size);
    crate::ui::send(crate::ui::Message::ConsolePicture);
}

/// GB-408: how many games the index of the card has for a console. GB-436: apart from its picture,
/// which does not wait for it: opening the index takes longer than reading the picture.
pub(crate) fn games_count(index: usize, turn: u32, id: &str) {
    if turn != cores_screen::PICTURE_TURN.load(core::sync::atomic::Ordering::Acquire) {
        return;
    }
    let games = std::fs::File::open(format!("{BASE_DIR}games/{}", crate::ui::games_index::INDEX)).ok().and_then(|file| {
        let mut index = crate::ui::games_index::Index::open(file).ok()?;
        let core = *index.cores_of(id).ok()?.first()?;
        Some(index.console(core).ok()??.count)
    });
    crate::ui::send(crate::ui::Message::ConsoleGames(index, turn, games));
}

impl UiState {
    pub fn cores_handle_run(&mut self, core_id: String) {
        self.game_cartridge = false;
        self.game_from_games = false;
        kvs::keys::LAST_CORE.set(&core_id);
        worker::send(worker::Message::RunCore(core_id));
    }

    pub fn cores_list(&mut self, list: Vec<crate::core::CoreListEntry>) {
        let last_core = kvs::keys::LAST_CORE.get();
        let selected_index = last_core
            .and_then(|last_core| list.iter().position(|x| x.id.as_str() == last_core))
            .unwrap_or(0);

        let list = list
            .into_iter()
            .map(|item| cores_screen::Core {
                id: item.id.as_str().into(),
                name: item.name.as_str().into(),
                author: item.author.as_str().into(),
            })
            .collect();
        cores_screen::with(|s| s.set_cores(list, selected_index));
        // GB-326: what the list of cores keeps, for the memory log.
        // Through the worker, as "cores-enter" just before it: written from here, the point did not
        // reach the card (gb325 on E648; why was not looked into).
        crate::link::log_memory("core-list");
    }

    pub fn cores_file_select_begin(&mut self, label: String, path: PathBuf) {
        // GB-378: the core asks for its file after the screen was left (B pressed right after
        // Run): nobody is there to choose or to cancel, so the core is told to stop waiting.
        if crate::ui::shell::with(|s| s.screen()) != ScreenId::Cores {
            log::info!("File asked for after the Cores screen was left: cancelled");
            worker::send(worker::Message::CoreFileCancelled);
            return;
        }
        // `path` may be either a specific file (in which case
        // that file should be selected), or a directory.
        if path.is_file() {
            self.core_file_select_filename =
                path.file_name().unwrap().to_str().unwrap().to_string();
            self.core_file_select_directory = {
                let mut path = path;
                path.pop();
                path
            };
        } else {
            self.core_file_select_filename.clear();
            self.core_file_select_directory = path;
        }

        crate::ui::chrome::with(|c| c.set_title(&format!("Select {label}")));
        cores_screen::with(|s| s.files_begin());
        self.cores_file_select_update_path();
    }

    pub fn cores_file_select_list(&mut self, files: Vec<(String, bool)>) {
        // TODO: add .. (or do that in worker)

        let selected = files
            .iter()
            .position(|(f, _)| *f == self.core_file_select_filename)
            .unwrap_or(0);

        cores_screen::with(|s| s.set_files(files, selected));
        // GB-309: the file list is where the UI needs the most memory.
        crate::link::log_memory_now("file-list");
    }

    pub fn cores_file_select_update_path(&self) {
        // Remove base directory from name before displaying.
        let path = &self.core_file_select_directory;
        let mut directory = path
            .strip_prefix(BASE_DIR)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned();
        if !directory.starts_with("/") {
            directory.insert(0, '/');
        }

        cores_screen::with(|s| s.set_path(&directory));
    }

    pub fn cores_handle_file_select_selected(&mut self, path: PathBuf, filename: &str) {
        if filename == ".." {
            if self.core_file_select_directory == Path::new(BASE_DIR) {
                log::warn!("No parent directory");
                return;
            }

            // Highlight the directory we're just leaving.
            self.core_file_select_filename = self
                .core_file_select_directory
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .to_string();
            self.core_file_select_directory.pop();
            worker::send(worker::Message::CoreFileSelected(
                self.core_file_select_directory.clone(),
            ));
        } else if filename.is_empty() {
            worker::send(worker::Message::CoreFileSelected(PathBuf::new()));
        } else if path.is_dir() {
            log::info!("Entering subdirectory {}", filename);
            self.core_file_select_filename.clear();
            self.core_file_select_directory.push(filename);
            worker::send(worker::Message::CoreFileSelected(
                self.core_file_select_directory.clone(),
            ));
        } else {
            worker::send(worker::Message::CoreFileSelected(path));
        }

        cores_screen::with(|s| s.set_loading(true));
        self.cores_file_select_update_path();
    }

    pub fn cores_file_select_set_error(&mut self, error: String) {
        cores_screen::with(|s| s.set_file_error(error));
        self.cores_file_select_update_path();
    }

}
