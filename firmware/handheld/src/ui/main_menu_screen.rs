//! GB-343: the main menu (the logo and its four buttons), held and drawn by the firmware, as the
//! other screens. GB-350: the "Easy" menu (a setting) has five: two large ones for what is played
//! from the card (Games, Consoles) and three small ones under them (Cartridge, Settings, Tools).

use core::cell::RefCell;

use super::draw::{Pixel, Rect, Span, FONT12};
use super::logo;
use super::game_screen::Key;
use super::widgets::{self, Colors, Dirty, LINE, PAD, STATUS};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Button {
    /// Only in the Easy menu.
    Games,
    Cart,
    Cores,
    Settings,
    Tools,
    Power,
}

/// What the firmware has to do after a button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Games,
    RunCartridge,
    Cores,
    Settings,
    Tools,
    Power,
}

pub struct MainMenu {
    active: bool,
    desktop: bool,
    start_open: bool,
    screen: Rect,
    logo: i32,
    /// A card is in the console.
    mounted: bool,
    /// The Easy menu, with its five buttons.
    easy: bool,
    focus: Button,
    /// The power menu is open over the menu and has the buttons: no button of the menu is shown
    /// as the one in use.
    covered: bool,
    dirty: Dirty,
}

impl MainMenu {
    pub const fn new() -> Self {
        MainMenu {
            active: false,
            desktop: false,
            start_open: true,
            screen: Rect::new(0, 0, 0, 0),
            logo: logo::FULL,
            mounted: true,
            easy: false,
            focus: Button::Cart,
            covered: false,
            dirty: Dirty::new(),
        }
    }

    /// The main menu is the screen shown, or not any more. It comes back with the button that was
    /// last used.
    pub fn set_active(&mut self, active: bool, screen: Rect) {
        if active == self.active && (!active || screen == self.screen) {
            return;
        }
        if active && !self.active { self.start_open = true; }
        self.active = active;
        self.screen = screen;
        self.dirty.take();
        if active {
            self.dirty.mark(0, screen.h);
        }
    }

    pub fn set_desktop(&mut self, desktop: bool) {
        if self.desktop != desktop {
            self.desktop = desktop;
            if !desktop && self.focus == Button::Power { self.focus = Button::Cart; }
            self.start_open = true;
            self.mark(0, self.screen.h);
        }
    }

    pub fn start(&mut self, pressed: bool, repeat: bool) {
        if self.desktop && self.active && !self.covered && pressed && !repeat {
            self.start_open = !self.start_open;
            self.mark(0, self.screen.h);
        }
    }

    pub fn active(&self) -> bool {
        self.active
    }

    pub fn focus(&self) -> Button {
        self.focus
    }

    /// The Classic menu or the Easy one. Changed, it starts on its first button.
    pub fn set_easy(&mut self, easy: bool) {
        if self.easy != easy {
            self.easy = easy;
            self.focus = if easy && self.mounted { Button::Games } else { Button::Cart };
            if self.active {
                self.dirty.mark(0, self.screen.h);
            }
        }
    }

    pub fn easy(&self) -> bool {
        self.easy
    }

    pub fn set_mounted(&mut self, mounted: bool) {
        if self.mounted != mounted {
            self.mounted = mounted;
            // Easy: without a card nothing of the upper row can be used.
            if (self.easy || self.desktop) && !mounted && matches!(self.focus, Button::Games | Button::Cores) {
                self.focus = Button::Cart;
            }
            let (top, bottom) = self.rows();
            self.mark(top, bottom);
        }
    }

    pub fn set_covered(&mut self, covered: bool) {
        if self.covered != covered {
            self.covered = covered;
            let (top, bottom) = self.rows();
            self.mark(top, bottom);
        }
    }

    /// A button was pressed (`repeat`: it is held) or released.
    pub fn button(&mut self, key: Key, pressed: bool, repeat: bool) -> Option<Action> {
        if !self.active || self.covered || !pressed || repeat {
            return None;
        }
        if self.desktop {
            if key == Key::B {
                if self.start_open {
                    self.start_open = false;
                    self.mark(0, self.screen.h);
                }
                return None;
            }
            if key == Key::A {
                return match self.focus {
                    Button::Games if self.mounted && self.easy => Some(Action::Games),
                    Button::Cores if self.mounted => Some(Action::Cores),
                    Button::Cart => Some(Action::RunCartridge),
                    Button::Settings => Some(Action::Settings),
                    Button::Tools => Some(Action::Tools),
                    Button::Power => Some(Action::Power),
                    _ => None,
                };
            }
            let before = self.focus;
            self.focus = super::desktop::next(before, key, self.easy, self.mounted);
            if before != self.focus {
                for which in [before, self.focus] {
                    let r = super::desktop::focus_rect(self.screen, self.easy, which, self.start_open);
                    self.mark(r.y, r.bottom());
                }
            }
            return None;
        }
        let before = self.focus;
        if self.easy {
            match (key, self.focus) {
                (Key::A, Button::Games) => return Some(Action::Games),
                (Key::A, Button::Cores) => return Some(Action::Cores),
                (Key::A, Button::Cart) => return Some(Action::RunCartridge),
                (Key::A, Button::Settings) => return Some(Action::Settings),
                (Key::A, Button::Tools) => return Some(Action::Tools),
                // Without a card, the upper row cannot be reached.
                (Key::Up, Button::Cart | Button::Settings) | (Key::Left, Button::Cores) if self.mounted => {
                    self.focus = Button::Games
                }
                (Key::Up, Button::Tools) | (Key::Right, Button::Games) if self.mounted => self.focus = Button::Cores,
                (Key::Down, Button::Games) | (Key::Left, Button::Settings) => self.focus = Button::Cart,
                (Key::Right, Button::Cart) | (Key::Left, Button::Tools) => self.focus = Button::Settings,
                (Key::Down, Button::Cores) | (Key::Right, Button::Settings) => self.focus = Button::Tools,
                _ => {}
            }
            if before != self.focus {
                let (top, bottom) = self.rows();
                self.mark(top, bottom);
            }
            return None;
        }
        match (key, self.focus) {
            (Key::A, Button::Power) => {},
            (Key::A, Button::Games) => {}
            (Key::A, Button::Cart) => return Some(Action::RunCartridge),
            (Key::A, Button::Cores) => return Some(Action::Cores),
            (Key::A, Button::Settings) => return Some(Action::Settings),
            (Key::A, Button::Tools) => return Some(Action::Tools),
            // Without a card, "Cores" cannot be reached.
            (Key::Right, Button::Cart) | (Key::Up, Button::Tools) if self.mounted => self.focus = Button::Cores,
            (Key::Down, Button::Cart) | (Key::Left, Button::Tools) => self.focus = Button::Settings,
            (Key::Left, Button::Cores) | (Key::Up, Button::Settings) => self.focus = Button::Cart,
            (Key::Down, Button::Cores) | (Key::Right, Button::Settings) => self.focus = Button::Tools,
            _ => {}
        }
        if before != self.focus {
            let (top, bottom) = self.rows();
            self.mark(top, bottom);
        }
        None
    }

    fn mark(&mut self, top: i32, bottom: i32) {
        if self.active {
            self.dirty.mark(top.max(0), bottom.min(self.screen.h));
        }
    }

    /// The lines to have drawn again, end exclusive.
    pub fn take_dirty(&mut self) -> Option<(i32, i32)> {
        self.dirty.take().filter(|_| self.active)
    }

    /// What the menu has of the screen: all of it under the status bar, with space around.
    fn area(&self) -> Rect {
        Rect::new(PAD, STATUS + PAD, self.screen.w - 2 * PAD, self.screen.h - STATUS - 2 * PAD)
    }

    /// The first line of the buttons and the line after the last.
    fn rows(&self) -> (i32, i32) {
        if self.desktop && !self.start_open { return (4, 130); }
        if self.desktop {
            let menu = super::desktop::menu(self.screen);
            return (menu.y, menu.bottom());
        }
        let (_, small) = self.buttons();
        (self.area().y + self.area().h / 2 + 8, small.bottom())
    }

    /// The left buttons of the two rows: the tall one (a quarter of the menu's height) and the
    /// short one (15 % of it, which is not a whole number of lines).
    fn buttons(&self) -> (Rect, Rect) {
        let area = self.area();
        let width = (area.w - 16 - 4) / 2;
        let top = area.y + area.h / 2 + 8;
        let tall = Rect::new(area.x + 8, top, width, area.h / 4);
        let small_top = tall.bottom() + 4;
        let small_bottom = (small_top * 20 + area.h * 3 + 10).div_euclid(20);
        (tall, Rect::new(area.x + 8, small_top, width, small_bottom - small_top))
    }

    /// One of the three short buttons of the Easy menu: they share the width of the two tall ones.
    fn third(&self, small: Rect, tall: Rect, index: i32) -> Rect {
        let total = 2 * tall.w + 4;
        let left = small.x + index * (total + 4) / 3;
        let next = small.x + (index + 1) * (total + 4) / 3;
        Rect { x: left, w: next - 4 - left, ..small }
    }

    fn draw_button<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>, rect: Rect, text_top: i32, which: Button) {
        let label = match (which, self.easy) {
            (Button::Games, _) if self.mounted => "Games",
            (Button::Games, _) => "No microSD card",
            (Button::Cart, false) => "Run Cartridge",
            (Button::Cart, true) => "Cartridge",
            (Button::Cores, false) if self.mounted => "Cores",
            (Button::Cores, false) => "No microSD card",
            (Button::Cores, true) => "Consoles",
            (Button::Settings, _) => "Settings",
            (Button::Tools, _) => "Tools",
            (Button::Power, _) => "Power",
        };
        let off = !self.mounted && (which == Button::Cores || which == Button::Games);
        let (bg, border, text) = if off {
            (c.highlight, c.border_dim, c.text_dim)
        } else if which == self.focus && !self.covered {
            (c.surface, c.border, c.text)
        } else {
            (c.surface_alt, c.border_dim, c.text_dim)
        };
        if widgets::style_button(span, c, rect, text_top, label, !off && which == self.focus && !self.covered) {
            return;
        }
        span.fill(rect, bg);
        span.frame(rect, border);
        span.text_middle(&FONT12, rect.x, rect.w, text_top, label, text, rect);
    }

    /// Columns `x ..` of screen line `y`, as the screen has them.
    pub fn paint<P: Pixel>(&self, y: i32, x: i32, px: &mut [P], c: &Colors<P>) {
        widgets::clear(px, c);
        if self.active && self.desktop {
            super::desktop::paint(&mut Span { y, x, px }, c, self.screen, self.easy, self.mounted,
                self.focus, self.start_open, self.covered);
            return;
        }
        if !self.active || y < STATUS {
            return;
        }
        let span = &mut Span { y, x, px };
        let area = self.area();
        let logo = self.logo_rect();
        logo::draw(span, logo::center(self.screen.h), logo.x, logo.y, &c.logo, self.logo);
        let (tall, small) = self.buttons();
        let right = tall.w + 4;
        if self.easy {
            if tall.has_line(y) {
                let text_top = tall.y + (tall.h - LINE) / 2;
                self.draw_button(span, c, tall, text_top, Button::Games);
                self.draw_button(span, c, Rect { x: tall.x + right, ..tall }, text_top, Button::Cores);
            } else if small.has_line(y) {
                let text_top = (small.y * 40 + area.h * 3 - 20 * LINE + 20).div_euclid(40);
                self.draw_button(span, c, self.third(small, tall, 0), text_top, Button::Cart);
                self.draw_button(span, c, self.third(small, tall, 1), text_top, Button::Settings);
                self.draw_button(span, c, self.third(small, tall, 2), text_top, Button::Tools);
            }
            return;
        }
        if tall.has_line(y) {
            let text_top = tall.y + (tall.h - LINE) / 2;
            self.draw_button(span, c, tall, text_top, Button::Cart);
            self.draw_button(span, c, Rect { x: tall.x + right, ..tall }, text_top, Button::Cores);
        } else if small.has_line(y) {
            // In the middle of the button's own height (15 % of the menu's).
            let text_top = (small.y * 40 + area.h * 3 - 20 * LINE + 20).div_euclid(40);
            self.draw_button(span, c, small, text_top, Button::Settings);
            self.draw_button(span, c, Rect { x: small.x + right, ..small }, text_top, Button::Tools);
        }
    }

    /// Where the logo is: in the middle of the upper half.
    fn logo_rect(&self) -> Rect {
        let area = self.area();
        let art = logo::center(self.screen.h);
        Rect::new((self.screen.w - art.w) / 2, area.y + (area.h / 2 - art.h) / 2, art.w, art.h)
    }

    /// How much of the logo is shown in the middle (`logo::FULL`; less while it appears, 0: it is
    /// in the status bar).
    pub fn set_logo(&mut self, shown: i32) {
        if self.logo != shown {
            self.logo = shown;
            if self.desktop { return; }
            let rect = self.logo_rect();
            // Its shadow is one line below it.
            self.mark(rect.y, rect.bottom() + 1);
        }
    }
}

thread_local! {
    static MENU: RefCell<MainMenu> = const { RefCell::new(MainMenu::new()) };
}

/// The main menu of the UI thread.
pub fn with<R>(f: impl FnOnce(&mut MainMenu) -> R) -> R {
    MENU.with(|m| f(&mut m.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::new(0, 0, 240, 160);
    const COLORS: Colors<u8> = Colors {
        look: crate::ui::look::Look::Flat,
        bg_rgb: [0; 3],
        bg: 1, surface: 2, surface_alt: 3, highlight: 4, border: 5, border_dim: 6, text: 7,
        text_dim: 8, text_secondary: 9, icon: 10, fg: 11, fg_highlight: 12, fg_surface: 13, fg_accent: 27,
        logo_face: 14, logo: crate::ui::logo::PLAIN, status_rgb: [0; 3], fg_rgba: [16, 0, 0, 255], status_bg: 20, status_fg: 21, icon_dim: 22,
        border_rgb: [23, 0, 0], surface_rgb: [24, 0, 0], track_rgb: [25, 0, 0], level_rgb: [26, 0, 0],
    };

    fn shown(mounted: bool) -> MainMenu {
        let mut m = MainMenu::new();
        m.set_mounted(mounted);
        m.set_active(true, SCREEN);
        m.take_dirty();
        m
    }

    fn press(m: &mut MainMenu, keys: &[Key]) -> Option<Action> {
        keys.iter().fold(None, |_, &k| m.button(k, true, false))
    }

    fn line(m: &MainMenu, y: i32) -> [u8; 240] {
        let mut px = [99u8; 240];
        m.paint(y, 0, &mut px, &COLORS);
        px
    }

    #[test]
    fn the_buttons_are_reached_as_they_lie() {
        let mut m = shown(true);
        assert_eq!(m.focus(), Button::Cart);
        for (key, to) in [
            (Key::Right, Button::Cores),
            (Key::Down, Button::Tools),
            (Key::Left, Button::Settings),
            (Key::Up, Button::Cart),
            (Key::Down, Button::Settings),
            (Key::Right, Button::Tools),
            (Key::Up, Button::Cores),
            (Key::Left, Button::Cart),
        ] {
            assert_eq!(press(&mut m, &[key]), None);
            assert_eq!(m.focus(), to);
        }
        // Nothing lies further out.
        for key in [Key::Left, Key::Up, Key::B, Key::Home, Key::X] {
            press(&mut m, &[key]);
            assert_eq!(m.focus(), Button::Cart);
        }
    }

    #[test]
    fn a_runs_the_button_on_its_press_only() {
        let mut m = shown(true);
        assert_eq!(m.button(Key::A, true, true), None);
        assert_eq!(m.button(Key::A, false, false), None);
        assert_eq!(press(&mut m, &[Key::A]), Some(Action::RunCartridge));
        assert_eq!(press(&mut m, &[Key::Right, Key::A]), Some(Action::Cores));
        assert_eq!(press(&mut m, &[Key::Down, Key::A]), Some(Action::Tools));
        assert_eq!(press(&mut m, &[Key::Left, Key::A]), Some(Action::Settings));
        // A held direction does not move on.
        assert_eq!(m.button(Key::Right, true, true), None);
        assert_eq!(m.focus(), Button::Settings);
    }

    #[test]
    fn without_a_card_cores_is_not_reached() {
        let mut m = shown(false);
        press(&mut m, &[Key::Right]);
        assert_eq!(m.focus(), Button::Cart);
        press(&mut m, &[Key::Down, Key::Right, Key::Up]);
        assert_eq!(m.focus(), Button::Tools);
        m.set_mounted(true);
        assert!(m.take_dirty().is_some());
        press(&mut m, &[Key::Up]);
        assert_eq!(m.focus(), Button::Cores);
    }

    #[test]
    fn it_comes_back_on_the_button_last_used() {
        let mut m = shown(true);
        assert_eq!(press(&mut m, &[Key::Down, Key::Right, Key::A]), Some(Action::Tools));
        m.set_active(false, SCREEN);
        assert_eq!(m.button(Key::Left, true, false), None);
        assert_eq!(m.take_dirty(), None);
        m.set_active(true, SCREEN);
        assert_eq!(m.focus(), Button::Tools);
        assert_eq!(m.take_dirty(), Some((0, 160)));
    }

    #[test]
    fn a_move_draws_the_buttons_again_and_nothing_else() {
        let mut m = shown(true);
        press(&mut m, &[Key::Left]);
        assert_eq!(m.take_dirty(), None);
        press(&mut m, &[Key::Right]);
        assert_eq!(m.take_dirty(), Some((96, 154)));
    }

    #[test]
    fn where_things_are() {
        let m = shown(true);
        // The status bar's lines are not the menu's.
        assert!(line(&m, 15).iter().all(|&p| p == 1));
        // The logo: 120 x 20 from (60, 44), and the line of its shadow.
        assert!(line(&m, 43).iter().all(|&p| p == 1));
        assert!(line(&m, 54)[60..180].iter().any(|&p| p == 30));
        assert!(line(&m, 54)[..60].iter().chain(&line(&m, 54)[180..]).all(|&p| p == 1));
        assert!(line(&m, 65).iter().all(|&p| p == 1));
        // The buttons: 106 wide from 12 and from 122; the focused one first.
        let top = line(&m, 96);
        assert_eq!((top[11], top[12], top[117], top[118], top[122], top[227], top[228]), (1, 5, 5, 1, 6, 6, 1));
        let inside = line(&m, 100);
        assert_eq!((inside[13], inside[123]), (2, 3));
        assert!(line(&m, 130).iter().all(|&p| p == 1));
        assert_eq!((line(&m, 134)[12], line(&m, 153)[12], line(&m, 154)[12]), (6, 6, 1));
    }

    #[test]
    fn the_logo_in_the_status_bar_is_not_in_the_menu_too() {
        let mut m = shown(true);
        m.set_logo(0);
        // Where it was, and nothing else, is drawn again.
        assert_eq!(m.take_dirty(), Some((44, 65)));
        for y in 16..96 {
            assert!(line(&m, y).iter().all(|&p| p == 1));
        }
        m.set_logo(0);
        assert_eq!(m.take_dirty(), None);
    }

    #[test]
    fn under_the_power_menu_no_button_is_in_use() {
        let mut m = shown(true);
        m.set_covered(true);
        assert_eq!(m.take_dirty(), Some((96, 154)));
        assert_eq!((line(&m, 96)[12], line(&m, 100)[13]), (6, 3));
        assert_eq!(press(&mut m, &[Key::Down, Key::A]), None);
        m.set_covered(false);
        assert_eq!(m.focus(), Button::Cart);
        assert_eq!(line(&m, 96)[12], 5);
    }

    #[test]
    fn the_logo_is_larger_on_the_large_screen() {
        let mut m = MainMenu::new();
        m.set_active(true, Rect::new(0, 0, 360, 240));
        let logo = m.logo_rect();
        assert_eq!((logo.x, logo.w, logo.h), (90, 180, 31));
        assert!(logo.y > STATUS && logo.bottom() < m.buttons().0.y);
    }

    #[test]
    fn without_a_card_cores_says_so() {
        let m = shown(false);
        let inside = line(&m, 100);
        assert_eq!((inside[122], inside[123]), (6, 4));
    }

    #[test]
    fn every_line_can_be_drawn() {
        for (w, h) in [(240, 160), (360, 240), (40, 30), (0, 0)] {
            let mut m = MainMenu::new();
            m.set_active(true, Rect::new(0, 0, w, h));
            let mut px = vec![0u8; w as usize];
            for y in 0..h {
                m.paint(y, 0, &mut px, &COLORS);
            }
        }
    }
}

#[cfg(test)]
mod easy_tests {
    use super::*;

    const SCREEN: Rect = Rect::new(0, 0, 240, 160);
    const COLORS: Colors<u8> = Colors {
        look: crate::ui::look::Look::Flat,
        bg_rgb: [0; 3],
        bg: 1, surface: 2, surface_alt: 3, highlight: 4, border: 5, border_dim: 6, text: 7,
        text_dim: 8, text_secondary: 9, icon: 10, fg: 11, fg_highlight: 12, fg_surface: 13, fg_accent: 27,
        logo_face: 14, logo: crate::ui::logo::PLAIN, status_rgb: [0; 3], fg_rgba: [16, 0, 0, 255], status_bg: 20, status_fg: 21, icon_dim: 22,
        border_rgb: [23, 0, 0], surface_rgb: [24, 0, 0], track_rgb: [25, 0, 0], level_rgb: [26, 0, 0],
    };

    fn shown(mounted: bool) -> MainMenu {
        let mut m = MainMenu::new();
        m.set_easy(true);
        m.set_mounted(mounted);
        m.set_active(true, SCREEN);
        m.take_dirty();
        m
    }

    fn press(m: &mut MainMenu, keys: &[Key]) -> Option<Action> {
        keys.iter().fold(None, |_, &k| m.button(k, true, false))
    }

    fn line(m: &MainMenu, y: i32) -> [u8; 240] {
        let mut px = [99u8; 240];
        m.paint(y, 0, &mut px, &COLORS);
        px
    }

    #[test]
    fn the_buttons_are_reached_as_they_lie() {
        let mut m = shown(true);
        assert_eq!(m.focus(), Button::Games);
        for (key, to) in [
            (Key::Right, Button::Cores),
            (Key::Down, Button::Tools),
            (Key::Left, Button::Settings),
            (Key::Left, Button::Cart),
            (Key::Up, Button::Games),
            (Key::Down, Button::Cart),
            (Key::Right, Button::Settings),
            (Key::Up, Button::Games),
            (Key::Right, Button::Cores),
            (Key::Left, Button::Games),
        ] {
            assert_eq!(press(&mut m, &[key]), None);
            assert_eq!(m.focus(), to);
        }
        // Nothing lies further out.
        for key in [Key::Left, Key::Up, Key::B, Key::Home, Key::X] {
            press(&mut m, &[key]);
            assert_eq!(m.focus(), Button::Games);
        }
        press(&mut m, &[Key::Down, Key::Right, Key::Right, Key::Right, Key::Down]);
        assert_eq!(m.focus(), Button::Tools);
    }

    #[test]
    fn a_runs_the_button_on_its_press_only() {
        let mut m = shown(true);
        assert_eq!(m.button(Key::A, true, true), None);
        assert_eq!(m.button(Key::A, false, false), None);
        assert_eq!(press(&mut m, &[Key::A]), Some(Action::Games));
        assert_eq!(press(&mut m, &[Key::Right, Key::A]), Some(Action::Cores));
        assert_eq!(press(&mut m, &[Key::Down, Key::A]), Some(Action::Tools));
        assert_eq!(press(&mut m, &[Key::Left, Key::A]), Some(Action::Settings));
        assert_eq!(press(&mut m, &[Key::Left, Key::A]), Some(Action::RunCartridge));
        // A held direction does not move on.
        assert_eq!(m.button(Key::Right, true, true), None);
        assert_eq!(m.focus(), Button::Cart);
    }

    #[test]
    fn without_a_card_the_upper_row_is_not_reached() {
        let mut m = shown(false);
        assert_eq!(m.focus(), Button::Cart);
        press(&mut m, &[Key::Up]);
        assert_eq!(m.focus(), Button::Cart);
        press(&mut m, &[Key::Right, Key::Up, Key::Right, Key::Up]);
        assert_eq!(m.focus(), Button::Tools);
        m.set_mounted(true);
        assert!(m.take_dirty().is_some());
        press(&mut m, &[Key::Up]);
        assert_eq!(m.focus(), Button::Cores);
        // The card taken out: the button in use is one that still works.
        m.set_mounted(false);
        assert_eq!(m.focus(), Button::Cart);
    }

    #[test]
    fn it_comes_back_on_the_button_last_used() {
        let mut m = shown(true);
        assert_eq!(press(&mut m, &[Key::Right, Key::Down, Key::A]), Some(Action::Tools));
        m.set_active(false, SCREEN);
        assert_eq!(m.button(Key::Left, true, false), None);
        assert_eq!(m.take_dirty(), None);
        m.set_active(true, SCREEN);
        assert_eq!(m.focus(), Button::Tools);
        assert_eq!(m.take_dirty(), Some((0, 160)));
    }

    #[test]
    fn a_move_draws_the_buttons_again_and_nothing_else() {
        let mut m = shown(true);
        press(&mut m, &[Key::Left]);
        assert_eq!(m.take_dirty(), None);
        press(&mut m, &[Key::Right]);
        assert_eq!(m.take_dirty(), Some((96, 154)));
    }

    #[test]
    fn where_things_are() {
        let m = shown(true);
        // The status bar's lines are not the menu's.
        assert!(line(&m, 15).iter().all(|&p| p == 1));
        assert!(line(&m, 54)[60..180].iter().any(|&p| p == 30));
        // The tall buttons: 106 wide from 12 and from 122; the focused one first.
        let top = line(&m, 96);
        assert_eq!((top[11], top[12], top[117], top[118], top[122], top[227], top[228]), (1, 5, 5, 1, 6, 6, 1));
        let inside = line(&m, 100);
        assert_eq!((inside[13], inside[123]), (2, 3));
        assert!(line(&m, 130).iter().all(|&p| p == 1));
        assert_eq!((line(&m, 134)[12], line(&m, 153)[12], line(&m, 154)[12]), (6, 6, 1));
        // The short ones: three from 12, 85 and 158, ending where the tall ones end.
        let low = line(&m, 134);
        assert_eq!((low[80], low[81], low[84], low[85], low[153], low[154], low[158], low[227], low[228]), (6, 1, 1, 6, 6, 1, 6, 6, 1));
    }

    #[test]
    fn under_the_power_menu_no_button_is_in_use() {
        let mut m = shown(true);
        m.set_covered(true);
        assert_eq!(m.take_dirty(), Some((96, 154)));
        assert_eq!((line(&m, 96)[12], line(&m, 100)[13]), (6, 3));
        assert_eq!(press(&mut m, &[Key::Down, Key::A]), None);
        m.set_covered(false);
        assert_eq!(m.focus(), Button::Games);
        assert_eq!(line(&m, 96)[12], 5);
    }

    #[test]
    fn without_a_card_the_upper_row_says_so() {
        let m = shown(false);
        let inside = line(&m, 100);
        assert_eq!((inside[12], inside[13], inside[122], inside[123]), (6, 4, 6, 4));
    }

    #[test]
    fn every_line_can_be_drawn() {
        for (w, h) in [(240, 160), (360, 240), (40, 30), (0, 0)] {
            for transparent in [false, true] {
                let mut m = MainMenu::new();
                m.set_easy(true);
                m.set_active(true, Rect::new(0, 0, w, h));
                let mut px = vec![0u8; w as usize];
                for y in 0..h {
                    m.paint(y, 0, &mut px, &COLORS);
                }
            }
        }
    }

    #[test]
    fn the_setting_changes_the_menu_where_it_stands() {
        let mut m = shown(true);
        assert_eq!(press(&mut m, &[Key::Right, Key::Down]), None);
        assert_eq!(m.focus(), Button::Tools);
        m.set_easy(false);
        assert!(!m.easy());
        assert_eq!(m.focus(), Button::Cart);
        assert_eq!(m.take_dirty(), Some((0, 160)));
        assert_eq!(press(&mut m, &[Key::A]), Some(Action::RunCartridge));
        m.set_easy(true);
        assert_eq!(m.focus(), Button::Games);
    }
}
