//! GB-359: which screen gets a button, and what the screens are told when the one shown changes.
//!
//! One copy, run by the console (`ui/mod.rs`) and by the host tests. The tests had their own
//! copy of this before, and a defect in the console's copy passed every one of them.

use super::draw::Rect;
use super::game_screen::{self, Key};
use super::shell::ScreenId;
use super::{
    chrome, cores_screen, frame, games_screen, info_screen, main_menu_screen, power_menu, settings_screen,
    setup_screen, tools_screen,
};

/// A button of the console as the screens know it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pad {
    Key(Key),
    /// Only the Error screen uses it.
    Start,
    /// GB-395: the search of the Games screen.
    Select,
    Power,
    VolUp,
    VolDown,
    /// A button no screen uses.
    Other,
}

/// What the screens ask of the console: the worker, the settings, the card.
pub trait Host {
    /// The volume or the brightness, one step.
    fn level(&mut self, brightness: bool, up: bool);
    fn power_menu_changed(&mut self, open: bool);
    fn game(&mut self, actions: game_screen::Actions);
    fn power(&mut self, action: Option<power_menu::Action>);
    fn info(&mut self, action: Option<info_screen::Action>);
    fn setup(&mut self, action: Option<setup_screen::Action>);
    fn main_menu(&mut self, action: Option<main_menu_screen::Action>);
    fn tools(&mut self, action: Option<tools_screen::Action>);
    fn settings(&mut self, action: Option<settings_screen::Action>);
    fn games(&mut self, action: Option<games_screen::Action>);
    /// The Games screen may miss rows or a picture of the card.
    fn games_fill(&mut self);
    fn cores(&mut self, action: Option<cores_screen::Action>);
    /// GB-349: the picture the card has for the selected console, if any.
    fn cores_picture(&mut self);
    /// GB-348: the index of the card is open only while the Games screen is shown.
    fn games_open(&mut self);
    fn games_close(&mut self);
    /// A screen whose memory is noted was entered ("tools", "about").
    fn entered(&mut self, what: &'static str);
    fn set_screen(&mut self, screen: ScreenId);
}

/// What is remembered between buttons.
pub struct Router {
    home_pressed: bool,
    /// Home was used with a volume button: its release leaves no screen.
    home_consumed: bool,
}

impl Router {
    pub const fn new() -> Self {
        Router { home_pressed: false, home_consumed: false }
    }

    /// A button was pressed (`repeat`: it is held) or released.
    pub fn button(&mut self, host: &mut impl Host, pad: Pad, pressed: bool, repeat: bool, screen: Rect, rev2: bool) {
        // The worker owns the card index while scanning. Only B can request leaving this page.
        if tools_screen::with(|s| s.scanning()) {
            if pad == Pad::Key(Key::B) {
                let action = tools_screen::with(|s| s.button(Key::B, pressed, repeat));
                host.tools(action);
            }
            return;
        }
        match (pad, pressed) {
            // Home acts on its release, so that it can be held with a volume button.
            (Pad::Key(Key::Home), true) => {
                if !repeat {
                    self.home_pressed = true;
                    self.home_consumed = false;
                }
                return;
            }
            (Pad::Key(Key::Home), false) => {
                self.home_pressed = false;
                if std::mem::take(&mut self.home_consumed) {
                    return;
                }
            }
            (Pad::VolUp | Pad::VolDown, true) => {
                self.home_consumed |= self.home_pressed;
                host.level(self.home_pressed, pad == Pad::VolUp);
                return;
            }
            (Pad::VolUp | Pad::VolDown, false) | (Pad::Power, true) => return,
            (Pad::Power, false) => {
                // GB-342: the power menu opens over whatever is shown, and closes again.
                settings_screen::with(|s| s.close_choice());
                sync(host, screen, rev2);
                let open = power_menu::with(|m| m.toggle());
                host.power_menu_changed(open);
                return;
            }
            _ => {}
        }
        let key = match pad {
            Pad::Key(key) => Some(key),
            _ => None,
        };
        // GB-324: in a game, the menu and what opens from it have the buttons first.
        let (forward, actions) = game_screen::with(|g| g.button(key, pressed, repeat));
        host.game(actions);
        if !forward {
            return;
        }
        // GB-342: the power menu has the buttons while it is open.
        if power_menu::with(|m| m.open()) {
            if let Some(key) = key {
                let action = power_menu::with(|m| m.button(key, pressed, repeat));
                host.power(action);
            }
            return;
        }
        if !sync(host, screen, rev2) {
            return;
        }
        if info_screen::with(|s| s.active()) {
            // The Error screen has only Start, which no other screen uses.
            let action = info_screen::with(|s| s.button(key, pad == Pad::Start, pressed));
            host.info(action);
        } else if pad == Pad::Start && main_menu_screen::with(|m| m.active()) {
            main_menu_screen::with(|m| m.start(pressed, repeat));
        } else if pad == Pad::Select {
            if pressed && !repeat && games_screen::with(|s| s.active()) {
                let action = games_screen::with(|s| s.search_key());
                host.games(action);
                host.games_fill();
            }
        } else if let Some(key) = key {
            if setup_screen::with(|s| s.active()) {
                let action = setup_screen::with(|s| s.button(key, pressed, repeat));
                host.setup(action);
            } else if main_menu_screen::with(|m| m.active()) {
                let action = main_menu_screen::with(|m| m.button(key, pressed, repeat));
                if action == Some(main_menu_screen::Action::Power) {
                    let open = power_menu::with(|m| m.toggle());
                    host.power_menu_changed(open);
                } else {
                    host.main_menu(action);
                }
            } else if tools_screen::with(|s| s.active()) {
                let action = tools_screen::with(|s| s.button(key, pressed, repeat));
                host.tools(action);
            } else if settings_screen::with(|s| s.active()) {
                let action = settings_screen::with(|s| s.button(key, pressed, repeat));
                host.settings(action);
            } else if games_screen::with(|s| s.active()) {
                let action = games_screen::with(|s| s.button(key, pressed, repeat));
                host.games(action);
                host.games_fill();
            } else {
                let action = cores_screen::with(|s| s.button(key, pressed, repeat));
                host.cores(action);
            }
        }
    }
}

/// Tell the screens which of them is shown (see `frame::sync`). True unless a game is shown.
pub fn sync(host: &mut impl Host, screen: Rect, rev2: bool) -> bool {
    let synced = frame::sync(screen, rev2);
    host.cores(synced.cores);
    host.cores_picture();
    if synced.entered_tools {
        host.entered("tools");
    }
    if synced.entered_games {
        host.games_open();
    } else if !games_screen::with(|s| s.active()) {
        host.games_close();
    }
    if synced.entered_about {
        host.entered("about");
    }
    synced.shown
}

/// GB-364: a core could not be started: the Cores screen says why. The game's screen may be
/// shown already ("Loading..." comes before the game's files are read): it is left first, or it
/// would stay over the error with its Home held back.
pub fn load_error(host: &mut impl Host, error: String) {
    game_screen::with(|g| g.leave());
    chrome::with(|c| c.title_cores());
    cores_screen::with(|s| s.set_error(error));
    host.set_screen(ScreenId::Cores);
}

/// A game is starting (`loading`: its files are still read) or has started.
pub fn enter_game(host: &mut impl Host, wireless_link: bool, loading: bool, screen: Rect) {
    let actions = game_screen::with(|g| g.enter(wireless_link, screen));
    host.game(actions);
    if loading {
        let actions = game_screen::with(|g| g.set_loading(true));
        host.game(actions);
    }
    host.set_screen(ScreenId::Game);
}
/// GB-387: the presses that reached the UI too late to be carried out. A press that comes late
/// is dropped with its repeats and its release, so no screen sees a half of it.
pub struct LatePresses(u32);

impl LatePresses {
    pub const fn new() -> Self {
        LatePresses(0)
    }

    /// An event of button number `button`; `late`: the UI came to it long after it was read.
    /// True: the event is to be carried out.
    pub fn keep(&mut self, button: usize, pressed: bool, repeat: bool, late: bool) -> bool {
        let bit = 1u32 << (button & 31);
        let dropped = self.0 & bit != 0;
        match (pressed, repeat) {
            (true, false) => {
                self.0 = if late { self.0 | bit } else { self.0 & !bit };
                !late
            }
            (true, true) => !dropped,
            (false, _) => {
                self.0 &= !bit;
                !dropped
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_press_is_dropped_with_its_repeats_and_its_release() {
        let mut l = LatePresses::new();
        // In time: all of it is carried out.
        assert!(l.keep(3, true, false, false) && l.keep(3, true, true, false) && l.keep(3, false, false, false));
        // Late: none of it, even if the release comes in time; another button is not touched.
        assert!(!l.keep(3, true, false, true));
        assert!(l.keep(5, true, false, false));
        assert!(!l.keep(3, true, true, false));
        assert!(!l.keep(3, false, false, false));
        assert!(l.keep(5, false, false, false));
        // The next press of it is a new one. A release that comes late is still carried out.
        assert!(l.keep(3, true, false, false));
        assert!(l.keep(3, false, false, true));
    }
}
