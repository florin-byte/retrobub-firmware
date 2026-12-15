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

/// GB-349: look on the card for the picture of the console the Easy menu shows: the core's own
/// (`cores/<id>/icon.rbi`), then the one of the games index (`games/consoles/<id>.rbi`). Asked once
/// per console; without one the firmware draws its own.
pub(crate) fn picture_fill() {
    let Some((index, id)) = cores_screen::with(|s| {
        let index = s.wanted_picture()?;
        let id = s.core(index)?.id.clone();
        s.picture_asked(index);
        Some((index, id))
    }) else {
        return;
    };
    // GB-355: read by the worker, not by the thread that draws.
    crate::worker::send(crate::worker::Message::ConsolePicture { index, id });
}

/// The worker's side of `picture_fill`: what the card has for the core, sent back to the screen.
pub(crate) fn picture_read(index: usize, id: &str) {
    // GB-408: a console the firmware has a picture of is not looked for on the card.
    let places = if crate::ui::console_art::known(id) {
        Vec::new()
    } else {
        vec![format!("{BASE_DIR}cores/{id}/icon.rbi"), format!("{BASE_DIR}games/consoles/{id}.rbi")]
    };
    let picture = places
        .iter()
        .find_map(|path| crate::ui::games_index::read_picture(std::fs::File::open(path).ok()?, 192, 128).ok());
    // GB-408: and how many games the index has for it.
    let games = std::fs::File::open(format!("{BASE_DIR}games/{}", crate::ui::games_index::INDEX)).ok().and_then(|file| {
        let mut index = crate::ui::games_index::Index::open(file).ok()?;
        let core = *index.cores_of(id).ok()?.first()?;
        Some(index.console(core).ok()??.count)
    });
    crate::ui::send(crate::ui::Message::ConsolePicture { index, picture, games });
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
