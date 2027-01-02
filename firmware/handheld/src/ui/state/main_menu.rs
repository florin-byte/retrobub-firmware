use std::cell::RefCell;

use crate::ui::main_menu_screen::Action;
use crate::ui::shell::ScreenId;
use crate::worker;

use super::UiState;

/// GB-343: what the main menu (`main_menu_screen.rs`) asks for after a button.
pub(crate) fn carry_out(state: &'static RefCell<UiState>, action: Option<Action>) {
    match action {
        None | Some(Action::Power) => {} // The router handles the shared power menu.
        Some(Action::RunCartridge) => {
            state.borrow_mut().game_cartridge = true;
            state.borrow_mut().game_from_games = false;
            worker::send(worker::Message::RunCartridge)
        }
        Some(Action::Games) => {
            // All games (GB-390: not those of the console looked at last).
            crate::ui::games_screen::with(|s| s.set_console(None));
            super::set_screen(ScreenId::Games)
        }
        Some(Action::Cores) => super::set_screen(ScreenId::Cores),
        Some(Action::Settings) => super::set_screen(ScreenId::Settings),
        Some(Action::Tools) => {
            super::set_screen(ScreenId::Tools);
            #[cfg(feature = "scan-probe")]
            crate::link::log_memory("scan-probe");
        }
    }
}
