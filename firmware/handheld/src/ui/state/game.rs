use std::{cell::RefCell, time::Duration};

use crate::{
    device::Device,
    ui::cheats_page,
    ui::game_pages,
    ui::game_screen::{self, Action},
    ui::settings_panel,
    ui::shell::ScreenId,
    ui::timer::TimerMode,
    worker,
};

use super::UiState;

impl UiState {
    /// Set up the "Game" screen.
    pub(super) fn setup_game(&mut self, _state: &'static RefCell<UiState>, _device: &mut Device) {
        // What the waiting room shows now (it is told only when it changes), the frame count of the
        // last tick, for how many ticks it has stood still, and whether the two games had diverged.
        let room = RefCell::new((RoomView::default(), 0u32, 0u32, false));
        self.link_timer.start(TimerMode::Repeated, Duration::from_millis(500), move || {
            // GB-162: the waiting room of a two-core link game.
            {
                use crate::link::SessionPhase as Phase;
                let session = crate::link::session();
                let mut shown = room.borrow_mut();
                if session.phase == Phase::Running && session.frames == shown.1 {
                    shown.2 += 1;
                } else {
                    shown.2 = 0;
                }
                shown.1 = session.frames;
                let diverged = session.phase == Phase::Diverged;
                if diverged && !shown.3 {
                    // The game goes on, so no window over it.
                    crate::ui::send(crate::ui::Message::Notification(
                        crate::ui::Notification::new_long("Dual Core Link out of sync".to_string())));
                }
                shown.3 = diverged;
                // GB-367: nothing to work out twice a second while no link game is on and the
                // room is not shown (the main menu, a game played alone).
                let idle = session.phase == Phase::Off && shown.0 == RoomView::default();
                let partner = match session.phase {
                    Phase::Off | Phase::Diverged => String::new(),
                    _ => crate::link::status().partner,
                };
                let view = if idle {
                    RoomView::default()
                } else {
                    RoomView::new(&session, &partner, &crate::link::game_title(), shown.2 >= 2)
                };
                if view != shown.0 {
                    game_pages::with(|p| p.set_room((!view.status.is_empty()).then(|| view.room())));
                    shown.0 = view;
                }
            }
            if game_pages::with(|p| p.link_open()) {
                link_page_refresh();
            }
        });
    }

    pub fn game_cheats_available(&mut self, available: bool) {
        let actions = game_screen::with(|g| g.set_cheats(available));
        carry_out(actions);
        if !available {
            cheats_page::with(|p| p.close());
        }
    }

    pub fn game_cheats_page(&mut self, page: crate::ui::CheatsPage) {
        if !game_screen::with(|g| g.has_cheats()) {
            return;
        }

        fn display_text(mut text: String, limit: usize) -> String {
            let mut chars = text.char_indices();
            if let Some((byte, _)) = chars.nth(limit - 1) {
                if chars.next().is_some() {
                    text.truncate(byte);
                    text.push('…');
                    text.shrink_to_fit();
                }
            }
            text
        }

        let mut cells = Vec::with_capacity(page.cells.len());
        let mut details = Vec::with_capacity(page.cells.len());
        for (id, cell) in page.cells.into_iter().enumerate() {
            cells.push(cheats_page::Cell { id: id as u16, text: display_text(cell.text, 28), on: cell.on });
            details.push(display_text(cell.detail, 120));
        }
        cheats_page::with(|p| p.set(cells, details));
    }

    /// Which cells of the Cheats page are on, after a change.
    pub fn game_cheats_on(&mut self, on: Vec<bool>) {
        cheats_page::with(|p| p.set_on(&on));
    }

    pub fn game_settings_list(&mut self, list: Vec<settings_panel::Item>) {
        settings_panel::with(|panel| panel.set_items(list));
        // The in-game menu with its Settings open: the point of a game with the least memory left.
        crate::link::log_memory_now("game-settings");
    }
}

/// "Exit Core", or leaving the waiting room: the core is stopped and the screen the game was
/// started from is shown again.
fn exit() {
    let Some(state) = super::current() else { return };
    // Release the cheats before the next screen is shown.
    state.borrow_mut().game_cheats_available(false);
    // Exit Core is chosen with the menu on screen: nothing of it may stay there.
    game_screen::with(|g| g.leave());
    // GB-163: the next screen needs the memory the game and the radio hold, so wait until
    // the worker has saved and stopped the radio. GB-439: and until the boot design runs: a menu
    // drawn before that goes over the game's picture, in the game's few colors, and then the
    // screen goes black. A stuck worker must not hold the UI for ever.
    // GB-382: a signal, not a channel (see `util/signal.rs`).
    let released = crate::util::signal::Signal::new();
    worker::send(worker::Message::ExitCore(Some(released.clone())));
    if !released.wait(Duration::from_secs(30)) {
        log::error!("Exit core: not done after 30 s, going on");
    }
    // Go back to the menu
    let (cartridge, games) = {
        let state = state.borrow();
        (state.game_cartridge, state.game_from_games)
    };
    super::set_screen(if cartridge {
        ScreenId::MainMenu
    } else if games {
        ScreenId::Games
    } else {
        ScreenId::Cores
    });
}

/// Do what `game_screen` asks for after an event. Never called from inside `game_screen::with`: Exit
/// comes back to it.
pub(crate) fn carry_out(actions: game_screen::Actions) {
    for action in actions.iter() {
        match action {
            Action::StatusBar(shown) => crate::ui::chrome::with(|c| c.set_status(shown)),
            Action::GameFocused(focused) => worker::send_focus(focused),
            Action::SettingsLoad => {
                // Nothing of the last game's settings is shown while the core answers.
                settings_panel::with(|panel| panel.set_items(Vec::new()));
                worker::send(worker::Message::CoreSettingsLoad);
            }
            Action::Setting { id, value } => worker::send(worker::Message::CoreSettingChanged { id, value }),
            Action::CheatsPageOpen(open) => worker::send(worker::Message::CheatsPageOpen(open)),
            Action::CheatsLoad => worker::send(worker::Message::CheatsLoad),
            Action::CheatActivate(id) => worker::send(worker::Message::CheatActivate(id)),
            Action::CheatsAllOff => worker::send(worker::Message::CheatsAllOff),
            Action::Reset => worker::send(worker::Message::ResetCore),
            Action::Exit | Action::RoomExit => exit(),
            Action::LinkPage(open) => {
                if open {
                    link_page_refresh();
                }
            }
            Action::LinkToggle => {
                if crate::link::status().state == crate::link::State::Off {
                    crate::link::request_start();
                } else {
                    crate::link::request_stop();
                }
                link_page_refresh();
            }
            Action::LinkFastGb => {
                crate::link::set_fast_gb(!crate::link::fast_gb());
                link_page_refresh();
            }
            Action::LinkPartnersLoad => {
                let list = crate::link::partners();
                let mut labels = vec!["Any — pair automatically".to_string()];
                labels.extend(list.iter().map(|p| {
                    let suffix = if p.seen { "" } else { " — not seen" };
                    format!("{} ({:02X}{:02X}){}", p.name, p.mac[4], p.mac[5], suffix)
                }));
                PARTNERS.with(|choices| *choices.borrow_mut() = list);
                game_pages::with(|p| p.open_partners(labels));
            }
            Action::LinkPartner(index) => {
                // The first entry of the list is "Any".
                if index == 0 {
                    crate::link::set_partner(None);
                } else if let Some(peer) = PARTNERS.with(|choices| choices.borrow().get(index - 1).map(|p| p.mac)) {
                    crate::link::set_partner(Some(peer));
                }
            }
            // A in the waiting room: play together, or, when only the saves differ, play without them.
            Action::RoomAccept => {
                use crate::link::{SessionPhase, SessionWhy};
                let session = crate::link::session();
                if session.phase == SessionPhase::Refused && session.why == SessionWhy::Save {
                    worker::send(worker::Message::SyncBlankSave);
                } else {
                    crate::link::session_accept();
                }
            }
        }
    }
    // No redraw is asked for here: most buttons of a running game give no action, and the UI loop
    // draws a frame when one of the firmware's panels has something new.
}

thread_local! {
    /// The partners the open list of the link's page was made from, in its order after "Any".
    static PARTNERS: RefCell<Vec<crate::link::Partner>> = const { RefCell::new(Vec::new()) };
}

/// What the page of the wireless link says, read from the radio now.
fn link_page_refresh() {
    let status = crate::link::status();
    let (text, detail) = match status.page_state {
        1 => ("Searching...".to_string(), format!("Channel: {}", status.channel)),
        2 => (format!("Connected to \"{}\"", status.partner), format!("Channel: {}", status.channel)),
        3 => ("Partner lost".to_string(), format!("Waiting for \"{}\"...", status.partner)),
        4 => ("Not enough memory".to_string(), String::new()),
        _ => ("Off".to_string(), String::new()),
    };
    let link = game_pages::Link {
        status: text,
        detail,
        active: status.state != crate::link::State::Off,
        fast_gb: crate::link::fast_gb(),
    };
    game_pages::with(|p| p.set_link(link));
}

/// GB-162: what the waiting room of a link game shows. The first line says who this console is
/// connected to, the lines below what the player can do about it, in the player's words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RoomView {
    /// Empty: no window.
    status: String,
    lines: Vec<String>,
    hint: &'static str,
    can_exit: bool,
    can_accept: bool,
}

impl RoomView {
    fn new(session: &crate::link::Session, partner: &str, title: &str, stalled: bool) -> RoomView {
        use crate::link::{SessionPhase as Phase, SessionWhy as Why};
        // Until a console's own name arrives it is listed under a default one; a console that
        // talks about a link game is a Game Bub.
        let speaks = !matches!(session.phase, Phase::Searching | Phase::Waiting | Phase::RadioOff | Phase::NoMemory)
            && session.why != Why::Silent;
        let partner = match partner.strip_prefix("CHROMATIC ") {
            Some(id) if speaks => format!("GAMEBUB {}", id),
            _ => partner.to_string(),
        };
        let other = if partner.is_empty() { "the other console".to_string() } else { partner.clone() };
        let connected = format!("Connected to {}", other);
        let title = if title.is_empty() { "this game" } else { title };
        let started = session.player != 0;
        let lines = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        const EXIT: &str = "B: Exit";
        let (status, lines, hint, can_exit, can_accept) = match (session.phase, session.why) {
            (Phase::Off, _) | (Phase::Diverged, _) => (String::new(), vec![], "", false, false),
            (Phase::NoMemory, _) => ("Not enough memory for Wireless link".to_string(),
                lines(&["Restart the console and", "start the game again."]), EXIT, true, false),
            (Phase::RadioOff, _) => ("Starting wireless link...".to_string(), vec![], EXIT, true, false),
            (Phase::Searching, _) => ("Looking for another console".to_string(),
                lines(&["On the other console start:", title]), EXIT, true, false),
            (Phase::Waiting, _) => (connected, lines(&["Checking its game..."]), EXIT, true, false),
            (Phase::Refused, Why::Silent) => (connected,
                lines(&["It is not in Dual Core Link yet.", "Start there too:", title]), EXIT, true, false),
            // The GB/GBC mode is part of the game's identity, and the name leaves out the ROM
            // revision: the same name refused as another game is one of these two.
            (Phase::Refused, Why::Game) if session.partner_title == title => (connected,
                lines(&["Same game, but not identical.", "Check GB mode on both", "and use the same ROM file."]),
                EXIT, true, false),
            (Phase::Refused, Why::Game) | (Phase::Refused, Why::System) => (connected,
                lines(&["It is playing:",
                    if session.partner_title.is_empty() { "another game" } else { session.partner_title.as_str() },
                    "You need the same game."]), EXIT, true, false),
            // Nothing of a Dual Core Link game is written to the card, so the two can play with
            // an empty save in place of their own. Both have to choose it.
            (Phase::Refused, Why::Save) if session.blank_save => (connected,
                lines(&["Playing without saves.", "Waiting for the other", "console to choose the same."]), EXIT, true, false),
            (Phase::Refused, Why::Save) => (connected,
                lines(&["Your save files are different.", "Play without saves?", "The saves on the card stay."]),
                "A: Play · B: Exit", true, true),
            (Phase::Refused, Why::Firmware) => (connected,
                lines(&["It has another system version.", "Update both consoles."]), EXIT, true, false),
            (Phase::Refused, _) => (connected, lines(&["Dual Core Link settings differ."]), EXIT, true, false),
            (Phase::Found, _) => (format!("Found {}", other),
                if session.partner_accepted { lines(&["It wants to play:", title, "Play together?"]) }
                else { lines(&[title, "Play together?"]) },
                "A: Play together · B: Exit", true, true),
            (Phase::Accepted, _) => (connected, lines(&["Waiting for it to accept..."]), EXIT, true, false),
            (Phase::Running, _) if session.frames < 2 =>
                ("Starting the game...".to_string(), vec![], "", false, false),
            (Phase::Running, _) if stalled => (format!("Waiting for {}...", other), vec![], "Home: Menu", false, false),
            (Phase::Running, _) => (String::new(), vec![], "", false, false),
            (Phase::Lost, _) => (if partner.is_empty() { "Connection lost".to_string() }
                    else { format!("Connection to {} lost", partner) },
                lines(&["Trying to reconnect..."]), if started { "Home: Menu" } else { EXIT }, !started, false),
            (Phase::Failed, Why::Core) => ("Dual Core Link is not available".to_string(),
                lines(&["for this game system."]), EXIT, true, false),
            (Phase::Failed, Why::Internal) | (Phase::Failed, Why::Settings) => ("Dual Core Link error".to_string(),
                lines(&["Start the game again."]), EXIT, true, false),
            (Phase::Failed, _) => (format!("{} left the game", other),
                lines(&["The Dual Core Link game is over."]), EXIT, true, false),
        };
        RoomView { status, lines, hint, can_exit, can_accept }
    }

    fn room(&self) -> game_pages::Room {
        game_pages::Room {
            status: self.status.clone(),
            lines: self.lines.clone(),
            hint: self.hint,
            can_exit: self.can_exit,
            can_accept: self.can_accept,
        }
    }
}
