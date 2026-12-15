//! GB-324: what the in-game screen is doing, kept by the firmware.
//!
//! The menu that Home opens over a game, its Settings panel and its Cheats page are drawn by the
//! firmware (`game_menu`, `settings_panel`, `cheats_page`). This module is what steers them: which
//! of them is open, which entry of the menu is focused, and what every button does while they are
//! on screen.
//!
//! GB-340: the page of the wireless link, the waiting room and "Loading..." are the firmware's too
//! (`game_pages`): this module says which of them is shown and gives the link's page its buttons.
//!
//! The status bar and the power menu are not this module's (`chrome`, `power_menu`). Its owner
//! tells it when the power menu opens or closes; the module answers with `Action`s for the owner
//! to carry out (the worker, the radio, the status bar). Nothing here touches the hardware, so
//! all of it runs in the host tests.

use core::cell::RefCell;

use super::cheats_page;
use super::draw::Rect;
use super::game_menu;
use super::game_pages::{self, LinkEvent};
use super::settings_panel;
use super::widgets::STATUS;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    A,
    B,
    X,
    Y,
    L,
    R,
    Home,
}

/// What the owner has to do after an event.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// Show or hide the status bar.
    StatusBar(bool),
    /// The game has the buttons (the menu is closed) or not.
    GameFocused(bool),
    /// Empty the Settings panel and ask the core for its settings.
    SettingsLoad,
    Setting { id: u16, value: u32 },
    /// The Cheats page was opened or closed.
    CheatsPageOpen(bool),
    /// Ask for the cells of the Cheats page.
    CheatsLoad,
    CheatActivate(u16),
    CheatsAllOff,
    Reset,
    Exit,
    /// The wireless link's page was opened or closed: while open, its owner keeps what it says
    /// up to date.
    LinkPage(bool),
    /// The link's page: turn the radio on or off, switch the radio rate of the GB/GBC link, read
    /// the known partners for its list, take the chosen entry of that list (0: any).
    LinkToggle,
    LinkFastGb,
    LinkPartnersLoad,
    LinkPartner(usize),
    /// The waiting room: leave the game, or accept the partner.
    RoomExit,
    RoomAccept,
}

/// The actions of one event, in order. No heap: an event gives a handful at most.
#[derive(Clone, Copy, Debug)]
pub struct Actions {
    list: [Option<Action>; 10],
    len: usize,
}

impl Actions {
    const fn new() -> Self {
        Actions { list: [None; 10], len: 0 }
    }

    fn push(&mut self, action: Action) {
        if self.len < self.list.len() {
            self.list[self.len] = Some(action);
            self.len += 1;
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = Action> + '_ {
        self.list[..self.len].iter().flatten().copied()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    None,
    Settings,
    Cheats,
}

pub struct GameScreen {
    /// The game screen is the one on screen.
    active: bool,
    menu_open: bool,
    page: Page,
    /// The focused entry of the menu.
    focused: usize,
    /// The power menu is open: it has the keys and hides the menu.
    power: bool,
    /// The page of the wireless link is open: it has the keys and covers the menu.
    link: bool,
    /// The core is loading: Home does nothing.
    loading: bool,
    cheats: bool,
    wireless: bool,
    /// The status bar is shown (with the menu, but not over the Cheats page): the screen's content
    /// is under it.
    status_bar: bool,
    screen: Rect,
}

impl GameScreen {
    pub const fn new() -> Self {
        GameScreen {
            active: false,
            menu_open: false,
            page: Page::None,
            focused: 0,
            power: false,
            link: false,
            loading: false,
            cheats: false,
            wireless: false,
            status_bar: false,
            screen: Rect::new(0, 0, 0, 0),
        }
    }

    /// A game starts: nothing is open. The same message ends a loading inside a running game (a
    /// disc change): what is open then stays as it is.
    pub fn enter(&mut self, wireless: bool, screen: Rect) -> Actions {
        if !self.active {
            let cheats = self.cheats;
            *self = GameScreen::new();
            self.active = true;
            self.cheats = cheats;
            self.screen = screen;
            game_pages::with(|p| p.reset());
        }
        self.wireless = wireless;
        self.set_loading(false)
    }

    /// The game screen goes away: nothing of it stays on screen.
    pub fn leave(&mut self) {
        self.active = false;
        self.menu_open = false;
        self.page = Page::None;
        self.link = false;
        game_menu::with(|m| m.close());
        game_pages::with(|p| p.close());
        settings_panel::with(|p| p.close());
        cheats_page::with(|p| p.close());
    }

    pub fn menu_open(&self) -> bool {
        self.menu_open
    }

    pub fn has_cheats(&self) -> bool {
        self.cheats
    }

    /// Whether the game has cheats (the menu then has the entry).
    pub fn set_cheats(&mut self, cheats: bool) -> Actions {
        let mut out = Actions::new();
        if cheats != self.cheats {
            if !cheats && self.page == Page::Cheats {
                self.set_cheats_open(false, &mut out);
            }
            // The entries after Settings move: keep the focus on the list.
            let was = game_menu::items(self.cheats, self.wireless).get(self.focused).copied();
            self.cheats = cheats;
            let list = game_menu::items(self.cheats, self.wireless);
            self.focused = was.and_then(|t| list.iter().position(|e| *e == t)).unwrap_or(self.focused.min(list.len() - 1));
            self.place();
        }
        out
    }

    /// Where the screen's content is: all of the screen, or what the status bar leaves of it.
    fn area(&self) -> Rect {
        let bar = if self.status_bar { STATUS } else { 0 };
        Rect::new(self.screen.x, self.screen.y + bar, self.screen.w, self.screen.h - bar)
    }

    /// The power menu was opened or closed. Opened over a running game, it opens the menu
    /// under it (the game stops taking the buttons).
    pub fn set_power_menu(&mut self, open: bool) -> Actions {
        let mut out = Actions::new();
        self.power = open;
        self.open_under_power_menu(&mut out);
        self.place();
        out
    }

    /// The core is loading (a disc change, a state): Home does nothing meanwhile.
    pub fn set_loading(&mut self, loading: bool) -> Actions {
        let mut out = Actions::new();
        self.loading = loading;
        self.open_under_power_menu(&mut out);
        self.place();
        out
    }

    fn open_under_power_menu(&mut self, out: &mut Actions) {
        if self.active && self.power && !self.menu_open && !self.loading {
            self.set_menu_open(true, out);
        }
    }

    /// A button. True: the event is not used up here (nothing is open, or the power menu has
    /// the keys).
    pub fn button(&mut self, key: Option<Key>, pressed: bool, repeat: bool) -> (bool, Actions) {
        let mut out = Actions::new();
        if !self.active || self.power {
            return (true, out);
        }
        let home_released = key == Some(Key::Home) && !pressed && !self.loading;
        if self.link {
            // The link's page has the keys; Home still closes everything.
            if key == Some(Key::Home) {
                if home_released {
                    self.set_menu_open(false, &mut out);
                }
            } else {
                match game_pages::with(|p| p.link_button(key, pressed, repeat)) {
                    LinkEvent::None => {}
                    LinkEvent::Toggle => out.push(Action::LinkToggle),
                    LinkEvent::FastGb => out.push(Action::LinkFastGb),
                    LinkEvent::PartnersLoad => out.push(Action::LinkPartnersLoad),
                    LinkEvent::Partner(index) => out.push(Action::LinkPartner(index)),
                    LinkEvent::Close => {
                        self.link = false;
                        out.push(Action::LinkPage(false));
                    }
                }
            }
            self.place();
            return (false, out);
        }
        if !self.menu_open {
            if home_released {
                self.set_menu_open(true, &mut out);
                self.place();
            } else if !pressed {
                // The waiting room of a link game takes A and B.
                let (open, can_exit, can_accept) = game_pages::with(|p| p.room_keys());
                match key {
                    Some(Key::B) if open && can_exit => out.push(Action::RoomExit),
                    Some(Key::A) if open && can_accept => out.push(Action::RoomAccept),
                    _ => {}
                }
            }
            return (key != Some(Key::Home), out);
        }

        // The menu is open: every button is its own.
        if key == Some(Key::Home) {
            if home_released {
                self.set_menu_open(false, &mut out);
            }
        } else {
            match self.page {
                Page::Cheats => self.cheats_button(key, pressed, repeat, &mut out),
                Page::Settings => self.settings_button(key, pressed, repeat, &mut out),
                Page::None => self.menu_button(key, pressed, repeat, &mut out),
            }
        }
        self.place();
        (false, out)
    }

    fn menu_button(&mut self, key: Option<Key>, pressed: bool, repeat: bool, out: &mut Actions) {
        let count = game_menu::items(self.cheats, self.wireless).len();
        match key {
            Some(Key::B) if !pressed => self.set_menu_open(false, out),
            Some(Key::Up) if pressed && !repeat => self.focused = self.focused.saturating_sub(1),
            Some(Key::Down) if pressed && !repeat => self.focused = (self.focused + 1).min(count - 1),
            Some(Key::A) if pressed && !repeat => self.select(self.focused, count, out),
            _ => {}
        }
    }

    /// A on an entry: Return, Settings, [Cheats], [Wireless link], Reset, Exit Core.
    fn select(&mut self, item: usize, count: usize, out: &mut Actions) {
        let link_item = if self.cheats { 3 } else { 2 };
        if item == 0 {
            self.set_menu_open(false, out);
        } else if item == 1 {
            out.push(Action::SettingsLoad);
            self.page = Page::Settings;
        } else if item == 2 && self.cheats {
            self.set_cheats_open(true, out);
        } else if self.wireless && item == link_item {
            self.link = true;
            out.push(Action::LinkPage(true));
        } else if item == count - 2 {
            out.push(Action::Reset);
            self.set_menu_open(false, out);
        } else {
            out.push(Action::Exit);
        }
    }

    fn settings_button(&mut self, key: Option<Key>, pressed: bool, repeat: bool, out: &mut Actions) {
        use settings_panel::Key as K;
        if !pressed {
            if key == Some(Key::B) {
                self.page = Page::None;
            }
            return;
        }
        let key = match key {
            Some(Key::Up) => K::Up,
            Some(Key::Down) => K::Down,
            Some(Key::Left) => K::Left,
            Some(Key::Right) => K::Right,
            Some(Key::A) => K::A,
            _ => return,
        };
        if let settings_panel::Event::Changed { id, value } = settings_panel::with(|p| p.key(key, repeat)) {
            out.push(Action::Setting { id, value });
        }
    }

    fn cheats_button(&mut self, key: Option<Key>, pressed: bool, repeat: bool, out: &mut Actions) {
        use cheats_page::Key as K;
        let page_key = match key {
            Some(Key::Up) => Some(K::Up),
            Some(Key::Down) => Some(K::Down),
            Some(Key::Left) => Some(K::Left),
            Some(Key::Right) => Some(K::Right),
            Some(Key::A) => Some(K::A),
            Some(Key::B) => Some(K::B),
            Some(Key::X) => Some(K::X),
            Some(Key::Y) => Some(K::Y),
            Some(Key::L) => Some(K::L),
            Some(Key::R) => Some(K::R),
            Some(Key::Home) | None => None,
        };
        // The page says when a release of B is not its own (it left the description on the press):
        // that one closes the page.
        let (leaves, event) = cheats_page::with(|p| p.button(page_key, pressed, repeat));
        match event {
            cheats_page::Event::Activate(id) => out.push(Action::CheatActivate(id)),
            cheats_page::Event::AllOff => out.push(Action::CheatsAllOff),
            cheats_page::Event::None => {}
        }
        if leaves && !pressed && key == Some(Key::B) {
            self.set_cheats_open(false, out);
        }
    }

    fn set_menu_open(&mut self, open: bool, out: &mut Actions) {
        self.status_bar = open;
        out.push(Action::StatusBar(open));
        out.push(Action::GameFocused(!open));
        self.menu_open = open;
        if open {
            self.focused = 0;
        } else {
            self.page = if self.page == Page::Settings { Page::None } else { self.page };
            self.set_cheats_open(false, out);
            if core::mem::take(&mut self.link) {
                out.push(Action::LinkPage(false));
            }
        }
    }

    /// The Cheats page covers the screen: no status bar while it is open.
    fn set_cheats_open(&mut self, open: bool, out: &mut Actions) {
        if open == (self.page == Page::Cheats) {
            return;
        }
        self.page = if open { Page::Cheats } else { Page::None };
        out.push(Action::CheatsPageOpen(open));
        self.status_bar = !open && self.menu_open;
        out.push(Action::StatusBar(self.status_bar));
        if open {
            out.push(Action::CheatsLoad);
        }
    }

    /// Tell the drawn parts what is shown, and where.
    fn place(&mut self) {
        if !self.active {
            return;
        }
        let (area, screen) = (self.area(), self.screen);
        // The waiting room hides under the menu.
        game_pages::with(|p| p.place(area, screen, self.link, !self.menu_open, self.loading));
        let menu = self.menu_open && self.page != Page::Cheats && !self.power && !self.link;
        game_menu::with(|m| m.place(menu, area.x, area.y, self.focused, self.cheats, self.wireless, screen));

        let width = game_menu::width(self.cheats, self.wireless);
        let settings = self.page == Page::Settings;
        let rect = Rect::new(area.x + width + 8, area.y + 32, area.w - width - 16, area.h - 64).intersect(&screen);
        settings_panel::with(|p| p.place(settings, settings && !self.power, rect));

        let cheats = self.page == Page::Cheats;
        cheats_page::with(|p| p.place(cheats, cheats && !self.power, area.intersect(&screen)));
    }
}

thread_local! {
    /// The UI runs on one thread: the button handler, the UI's messages and its timers.
    static SCREEN: RefCell<GameScreen> = const { RefCell::new(GameScreen::new()) };
}

/// The returned actions are carried out after this call, never inside it: one of them (Exit) comes
/// back here.
pub fn with<R>(f: impl FnOnce(&mut GameScreen) -> R) -> R {
    SCREEN.with(|screen| f(&mut screen.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::Action::*;
    use super::*;

    const SCREEN: Rect = Rect::new(0, 0, 240, 160);

    /// The drawn parts are one per thread, as on the console: every test starts them empty.
    fn game(cheats: bool, wireless: bool) -> GameScreen {
        let mut g = GameScreen::new();
        g.leave();
        game_pages::with(|p| p.set_room(None));
        g.cheats = cheats;
        assert_eq!(g.enter(wireless, SCREEN).iter().count(), 0);
        g
    }

    fn press(g: &mut GameScreen, key: Key) -> Vec<Action> {
        let (_, down) = g.button(Some(key), true, false);
        let (_, up) = g.button(Some(key), false, false);
        down.iter().chain(up.iter()).collect()
    }

    fn shown() -> (bool, bool, bool) {
        (game_menu::with(|m| m.shown()), settings_panel::with(|p| p.shown()), cheats_page::with(|p| p.shown()))
    }

    fn items(n: u16) -> Vec<settings_panel::Item> {
        (0..n)
            .map(|id| settings_panel::Item { id, label: format!("Setting {id}"), kind: settings_panel::Kind::Checkbox, value: 0 })
            .collect()
    }

    #[test]
    fn home_opens_and_closes_the_menu() {
        let mut g = game(true, false);
        assert_eq!(shown(), (false, false, false));
        // Closed: the buttons are the game's and are passed on; Home is taken.
        assert!(g.button(Some(Key::A), true, false).0);
        assert!(!g.button(Some(Key::Home), true, false).0);
        assert_eq!(press(&mut g, Key::Home), [StatusBar(true), GameFocused(false)]);
        assert_eq!(shown(), (true, false, false));
        // Open: nothing is passed on.
        for key in [Key::Up, Key::A, Key::B, Key::X, Key::Home] {
            assert!(!g.button(Some(key), true, true).0, "{key:?}");
        }
        assert_eq!(press(&mut g, Key::Home), [StatusBar(false), GameFocused(true)]);
        assert_eq!(shown(), (false, false, false));
        // B closes it too, and so does Return.
        press(&mut g, Key::Home);
        assert_eq!(press(&mut g, Key::B), [StatusBar(false), GameFocused(true)]);
        press(&mut g, Key::Home);
        assert_eq!(press(&mut g, Key::A), [StatusBar(false), GameFocused(true)]);
        assert!(!g.menu_open());
    }

    #[test]
    fn home_does_nothing_while_the_core_loads() {
        let mut g = game(false, false);
        g.set_loading(true);
        assert_eq!(press(&mut g, Key::Home), []);
        assert!(!g.menu_open());
        g.set_loading(false);
        press(&mut g, Key::Home);
        assert!(g.menu_open());
        // A loading inside the game ends with the message that starts a game: the menu stays open.
        press(&mut g, Key::Down);
        g.set_loading(true);
        assert_eq!(g.enter(false, SCREEN).iter().count(), 0);
        assert!(g.menu_open() && g.focused == 1 && !g.loading);
    }

    #[test]
    fn what_is_drawn_stays_under_the_status_bar() {
        let mut g = game(true, false);
        assert_eq!(g.area(), SCREEN);
        // The menu comes with the status bar: it starts under it.
        press(&mut g, Key::Home);
        assert_eq!(g.area(), Rect::new(0, 16, 240, 144));
        assert_eq!(game_menu::with(|m| m.rect().y), 16);
        // The Cheats page has all of the screen.
        press(&mut g, Key::Down);
        press(&mut g, Key::Down);
        press(&mut g, Key::A);
        assert_eq!(g.area(), SCREEN);
        press(&mut g, Key::B);
        assert_eq!(g.area(), Rect::new(0, 16, 240, 144));
        press(&mut g, Key::Home);
        assert_eq!(g.area(), SCREEN);
    }

    #[test]
    fn the_focus_moves_inside_the_list_and_starts_at_the_top() {
        let mut g = game(false, false);
        press(&mut g, Key::Home);
        press(&mut g, Key::Up);
        assert_eq!(g.focused, 0);
        for _ in 0..9 {
            press(&mut g, Key::Down);
        }
        assert_eq!(g.focused, 3);
        // A held button does not move it.
        g.button(Some(Key::Up), true, true);
        assert_eq!(g.focused, 3);
        press(&mut g, Key::Home);
        press(&mut g, Key::Home);
        assert_eq!(g.focused, 0);
    }

    #[test]
    fn every_entry_does_its_own_thing() {
        // Return, Settings, Cheats, Wireless link, Reset, Exit Core.
        let pick = |cheats, wireless, item: usize| {
            let mut g = game(cheats, wireless);
            press(&mut g, Key::Home);
            (0..item).for_each(|_| drop(press(&mut g, Key::Down)));
            let actions = press(&mut g, Key::A);
            (actions, g)
        };
        for (cheats, wireless) in [(false, false), (true, false), (false, true), (true, true)] {
            let count = 4 + cheats as usize + wireless as usize;
            assert_eq!(pick(cheats, wireless, 1).0, [SettingsLoad]);
            assert_eq!(pick(cheats, wireless, count - 2).0, [Reset, StatusBar(false), GameFocused(true)]);
            let (actions, g) = pick(cheats, wireless, count - 1);
            assert_eq!(actions, [Exit]);
            assert!(g.menu_open());
            if cheats {
                assert_eq!(pick(cheats, wireless, 2).0, [CheatsPageOpen(true), StatusBar(false), CheatsLoad]);
            }
            if wireless {
                let (actions, g) = pick(cheats, wireless, 2 + cheats as usize);
                assert_eq!(actions, [LinkPage(true)]);
                assert!(g.link);
            }
        }
    }

    #[test]
    fn settings_take_their_buttons_and_b_goes_back_to_the_menu() {
        let mut g = game(true, false);
        press(&mut g, Key::Home);
        press(&mut g, Key::Down);
        assert_eq!(press(&mut g, Key::A), [SettingsLoad]);
        settings_panel::with(|p| p.set_items(items(3)));
        // The menu stays next to the panel.
        assert_eq!(shown(), (true, true, false));
        // A changes the selected setting; the menu's focus does not move.
        press(&mut g, Key::Down);
        assert_eq!(press(&mut g, Key::A), [Setting { id: 1, value: 1 }]);
        assert_eq!(g.focused, 1);
        assert_eq!(press(&mut g, Key::B), []);
        assert_eq!(shown(), (true, false, false));
        // The menu has the buttons again, where it was.
        press(&mut g, Key::Down);
        assert_eq!(g.focused, 2);
        // Home from the panel closes everything.
        press(&mut g, Key::Up);
        press(&mut g, Key::A);
        assert_eq!(press(&mut g, Key::Home), [StatusBar(false), GameFocused(true)]);
        assert_eq!(shown(), (false, false, false));
    }

    #[test]
    fn the_cheats_page_covers_the_menu_and_gives_it_back() {
        let cells = |n: u16| (0..n).map(|id| cheats_page::Cell { id, text: format!("Cheat {id}"), on: false }).collect::<Vec<_>>();
        let mut g = game(true, false);
        press(&mut g, Key::Home);
        press(&mut g, Key::Down);
        press(&mut g, Key::Down);
        assert_eq!(press(&mut g, Key::A), [CheatsPageOpen(true), StatusBar(false), CheatsLoad]);
        cheats_page::with(|p| p.set(cells(12), (0..12).map(|i| format!("Detail {i}")).collect()));
        assert_eq!(shown(), (false, false, true));
        assert_eq!(press(&mut g, Key::A), [CheatActivate(0)]);
        assert_eq!(press(&mut g, Key::X), [CheatsAllOff]);
        // B in the description goes back to the grid; B on the grid goes back to the menu.
        press(&mut g, Key::Y);
        assert_eq!(press(&mut g, Key::B), []);
        assert_eq!(shown(), (false, false, true));
        assert_eq!(press(&mut g, Key::B), [CheatsPageOpen(false), StatusBar(true)]);
        assert_eq!(shown(), (true, false, false));
        assert_eq!(g.focused, 2);
        // Home on the page goes back to the game.
        press(&mut g, Key::A);
        assert_eq!(
            press(&mut g, Key::Home),
            [StatusBar(false), GameFocused(true), CheatsPageOpen(false), StatusBar(false)]
        );
        assert_eq!(shown(), (false, false, false));
    }

    #[test]
    fn the_power_menu_hides_what_is_open_and_takes_the_keys() {
        let mut g = game(true, false);
        // Over a running game it opens the menu under it.
        assert_eq!(g.set_power_menu(true).iter().collect::<Vec<_>>(), [StatusBar(true), GameFocused(false)]);
        assert_eq!(shown(), (false, false, false));
        assert!(g.button(Some(Key::A), true, false).0 && g.button(Some(Key::Home), false, false).0);
        assert_eq!(g.set_power_menu(false).iter().count(), 0);
        assert_eq!(shown(), (true, false, false));
        // Over the Settings panel: both come back as they were.
        press(&mut g, Key::Down);
        press(&mut g, Key::A);
        settings_panel::with(|p| p.set_items(items(3)));
        g.set_power_menu(true);
        assert_eq!(shown(), (false, false, false));
        g.set_power_menu(false);
        assert_eq!(shown(), (true, true, false));
        assert_eq!(g.focused, 1);
        // While a core loads it does not open the menu; it does when the loading ends.
        let mut g = game(false, false);
        g.set_loading(true);
        assert_eq!(g.set_power_menu(true).iter().count(), 0);
        assert_eq!(g.set_loading(false).iter().count(), 2);
        assert!(g.menu_open());
    }

    #[test]
    fn the_links_page_has_the_keys_until_it_closes() {
        let pages = || game_pages::with(|p| (p.link_open(), p.partners_open()));
        let mut g = game(true, true);
        press(&mut g, Key::Home);
        (0..3).for_each(|_| drop(press(&mut g, Key::Down)));
        // A on "Wireless link": the page covers the menu. The release of that A is the page's, and
        // does nothing there.
        assert_eq!(press(&mut g, Key::A), [LinkPage(true)]);
        assert_eq!(shown(), (false, false, false));
        assert_eq!(pages(), (true, false));
        // Nothing is passed on while it is open.
        for key in [Key::A, Key::B, Key::Up, Key::X, Key::Home] {
            assert!(!g.button(Some(key), true, true).0, "{key:?}");
        }
        // Its entries: the radio, the list of partners, the radio rate, Back.
        assert_eq!(press(&mut g, Key::A), [LinkToggle]);
        press(&mut g, Key::Down);
        assert_eq!(press(&mut g, Key::A), [LinkPartnersLoad]);
        game_pages::with(|p| p.open_partners(vec!["Any".into(), "GAMEBUB 1".into()]));
        press(&mut g, Key::Down);
        assert_eq!(press(&mut g, Key::A), [LinkPartner(1)]);
        assert_eq!(pages(), (true, false));
        press(&mut g, Key::Down);
        assert_eq!(press(&mut g, Key::A), [LinkFastGb]);
        // B in the list of partners goes back to the page; B on the page goes back to the menu, on
        // the entry that opened it.
        press(&mut g, Key::Up);
        press(&mut g, Key::A);
        game_pages::with(|p| p.open_partners(vec!["Any".into()]));
        assert_eq!(press(&mut g, Key::B), []);
        assert_eq!(pages(), (true, false));
        assert_eq!(press(&mut g, Key::B), [LinkPage(false)]);
        assert_eq!(pages(), (false, false));
        assert_eq!(shown(), (true, false, false));
        assert_eq!(g.focused, 3);
        // "Back" closes it on the press; the release of that A is the menu's, and does nothing.
        press(&mut g, Key::A);
        (0..3).for_each(|_| drop(press(&mut g, Key::Down)));
        assert_eq!(g.button(Some(Key::A), true, false).1.iter().collect::<Vec<_>>(), [LinkPage(false)]);
        assert_eq!(g.button(Some(Key::A), false, false).1.iter().count(), 0);
        assert_eq!(shown(), (true, false, false));
        // Home over the page, or over its list of partners, closes everything.
        press(&mut g, Key::A);
        press(&mut g, Key::Up);
        press(&mut g, Key::Up);
        press(&mut g, Key::A);
        game_pages::with(|p| p.open_partners(vec!["Any".into()]));
        assert_eq!(press(&mut g, Key::Home), [StatusBar(false), GameFocused(true), LinkPage(false)]);
        assert!(!g.link && !g.menu_open());
        assert_eq!(pages(), (false, false));
        assert_eq!(shown(), (false, false, false));
    }

    #[test]
    fn the_power_menu_has_the_keys_over_the_links_page() {
        let mut g = game(false, true);
        press(&mut g, Key::Home);
        press(&mut g, Key::Down);
        press(&mut g, Key::Down);
        press(&mut g, Key::A);
        g.set_power_menu(true);
        // The page stays under it, and gets no buttons.
        assert!(g.button(Some(Key::Down), true, false).0);
        assert!(game_pages::with(|p| p.link_open()));
        g.set_power_menu(false);
        assert_eq!(press(&mut g, Key::A), [LinkToggle]);
    }

    #[test]
    fn the_waiting_room_takes_a_and_b_while_the_menu_is_closed() {
        let room = |can_exit, can_accept| {
            game_pages::with(|p| {
                p.set_room(Some(game_pages::Room { status: "Found".into(), can_exit, can_accept, ..Default::default() }))
            })
        };
        let mut g = game(false, true);
        let released = |g: &mut GameScreen, key| g.button(Some(key), false, false).1.iter().collect::<Vec<_>>();
        // No room: A and B are only the game's.
        assert_eq!(released(&mut g, Key::A), []);
        room(true, true);
        assert!(game_pages::with(|p| p.shown()));
        assert_eq!(released(&mut g, Key::B), [RoomExit]);
        assert_eq!(released(&mut g, Key::A), [RoomAccept]);
        room(false, false);
        assert_eq!(released(&mut g, Key::B), []);
        assert_eq!(released(&mut g, Key::A), []);
        // With the menu open the room hides, and B is the menu's.
        room(true, true);
        press(&mut g, Key::Home);
        assert!(!game_pages::with(|p| p.shown()));
        assert_eq!(released(&mut g, Key::B), [StatusBar(false), GameFocused(true)]);
        assert!(game_pages::with(|p| p.shown()));
        // While the core loads the room hides too.
        g.set_loading(true);
        assert!(game_pages::with(|p| p.shown()));
        game_pages::with(|p| p.set_room(None));
        assert!(game_pages::with(|p| p.shown()));
        g.set_loading(false);
        assert!(!game_pages::with(|p| p.shown()));
    }

    #[test]
    fn leaving_the_game_leaves_nothing_on_screen() {
        let mut g = game(true, false);
        press(&mut g, Key::Home);
        press(&mut g, Key::Down);
        press(&mut g, Key::A);
        settings_panel::with(|p| p.set_items(items(2)));
        assert_eq!(shown(), (true, true, false));
        g.leave();
        assert_eq!(shown(), (false, false, false));
        // The areas they had are given back, and another screen's buttons are not taken.
        assert!(game_menu::with(|m| m.take_clear()).is_some() && settings_panel::with(|p| p.take_clear()).is_some());
        assert!(g.button(Some(Key::Home), false, false).0);
        assert!(!g.menu_open());
        // "Loading..." goes with it.
        let mut g = game(false, false);
        g.set_loading(true);
        assert!(game_pages::with(|p| p.shown()));
        g.leave();
        assert!(!game_pages::with(|p| p.shown()));
    }

    #[test]
    fn cheats_found_later_keep_the_focus_on_its_entry() {
        let mut g = game(false, false);
        press(&mut g, Key::Home);
        press(&mut g, Key::Down);
        press(&mut g, Key::Down);
        assert_eq!(game_menu::items(false, false)[g.focused], "Reset");
        g.set_cheats(true);
        assert_eq!(game_menu::items(true, false)[g.focused], "Reset");
        press(&mut g, Key::Up);
        g.set_cheats(false);
        assert_eq!(g.focused, 2);
    }
}
