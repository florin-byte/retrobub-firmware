//! GB-343: the main menu (the logo and its four buttons), held and drawn by the firmware, as the
//! other screens. GB-350: the "Easy" menu (a setting) has five: two large ones for what is played
//! from the card (Games, Consoles) and three small ones under them (Cartridge, Settings, Tools).
//! At boot it is transparent: the FPGA's boot design shows the logo's animation
//! there, and only the buttons are drawn over it.

use core::cell::RefCell;

use super::draw::{Rect, Span, FONT12};
use super::game_screen::Key;
use super::widgets::{Colors, Dirty, LINE, PAD, STATUS};

/// The logo: 73 x 12, leftmost pixel in bit 79 (res/logo-face.png, res/logo-shadow.png).
pub(super) const LOGO_W: i32 = 73;
pub(super) const LOGO_H: i32 = 12;
pub(super) const LOGO_FACE: [u128; 12] = [
    0xFF0000000007F8007000, 0xFF800E000007FC007000, 0xE3800E0000071C007000,
    0xE38F8FBB3F071CE77E00, 0xFF1FCFBF7F87F8E77F00, 0xFF9CEE3C7387FCE77380,
    0xE71FEE3873870EE77380, 0xE71C0E3873870EE77380, 0xE39C0E3873870EE77380,
    0xE39FCFB87F87FE7F7F80, 0xE1CFC7B83F07FC3E3F00, 0x00000000000000000000,
];
pub(super) const LOGO_SHADOW: [u128; 12] = [
    0x00000000000000000000, 0x00000000000000000000, 0x1C0000000000E0000000,
    0x00000000000000000000, 0x00800000000004000000, 0x00000183000000000C00,
    0x180000000000F0000000, 0x0003E000000000000000, 0x00000000000000000000,
    0x00000000000000800000, 0x00100800408002414080, 0xE1CFC7B83F07FC3E3F00,
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Button {
    /// Only in the Easy menu.
    Games,
    Cart,
    Cores,
    Settings,
    Tools,
}

/// What the firmware has to do after a button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Games,
    RunCartridge,
    Cores,
    Settings,
    Tools,
}

pub struct MainMenu {
    active: bool,
    screen: Rect,
    /// At boot: nothing but the buttons is drawn, and they have all of the screen under the status bar.
    transparent: bool,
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
            screen: Rect::new(0, 0, 0, 0),
            transparent: true,
            mounted: true,
            easy: false,
            focus: Button::Cart,
            covered: false,
            dirty: Dirty::new(),
        }
    }

    /// The main menu is the screen shown, or not any more. It comes back with the button that was
    /// last used.
    pub fn set_active(&mut self, active: bool, screen: Rect, transparent: bool) {
        if active == self.active && (!active || (screen == self.screen && transparent == self.transparent)) {
            return;
        }
        self.active = active;
        self.screen = screen;
        self.transparent = transparent;
        self.dirty.take();
        if active {
            self.dirty.mark(0, screen.h);
        }
    }

    pub fn active(&self) -> bool {
        self.active
    }

    pub fn transparent(&self) -> bool {
        self.transparent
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
            if self.easy && !mounted && matches!(self.focus, Button::Games | Button::Cores) {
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

    /// What the menu has of the screen: all of it under the status bar at boot, with space around after.
    fn area(&self) -> Rect {
        let pad = if self.transparent { 0 } else { PAD };
        Rect::new(pad, STATUS + pad, self.screen.w - 2 * pad, self.screen.h - STATUS - 2 * pad)
    }

    /// The first line of the buttons and the line after the last.
    fn rows(&self) -> (i32, i32) {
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

    fn draw_button<P: Copy>(&self, span: &mut Span<P>, c: &Colors<P>, rect: Rect, text_top: i32, which: Button) {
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
        };
        let off = !self.mounted && (which == Button::Cores || which == Button::Games);
        let (bg, border, text) = if off {
            (c.highlight, c.border_dim, c.text_dim)
        } else if which == self.focus && !self.covered {
            (c.surface, c.border, c.text)
        } else {
            (c.surface_alt, c.border_dim, c.text_dim)
        };
        span.fill(rect, bg);
        span.frame(rect, border);
        span.text_middle(&FONT12, rect.x, rect.w, text_top, label, text, rect);
    }

    /// Columns `x ..` of screen line `y`, as the screen has them. `transparent`: the pixel that
    /// shows what the FPGA draws.
    pub fn paint<P: Copy>(&self, y: i32, x: i32, px: &mut [P], c: &Colors<P>, transparent: P) {
        px.fill(if self.transparent { transparent } else { c.bg });
        if !self.active || y < STATUS {
            return;
        }
        let span = &mut Span { y, x, px };
        let area = self.area();
        if !self.transparent {
            self.draw_logo(span, c, area);
        }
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

    /// The logo, in the middle of the upper half, each of its pixels as large as the screen allows
    /// (2 on a 160-line screen, 3 on a 240-line one).
    fn draw_logo<P: Copy>(&self, span: &mut Span<P>, c: &Colors<P>, area: Rect) {
        let scale = self.screen.h / 80;
        if scale <= 0 {
            return;
        }
        let (w, h) = (LOGO_W * scale, LOGO_H * scale);
        // A place on half a pixel is the next pixel.
        let top = (2 * area.y + area.h / 2 - h + 1).div_euclid(2);
        let left = (2 * area.x + area.w - w + 1).div_euclid(2);
        if span.y < top || span.y >= top + h {
            return;
        }
        // Slint's renderer kept each of the two pictures without its empty lines (the face has
        // none in its last line, the shadow none in its first two) and stepped through them in
        // fixed point with 8 bits, rounded down: at a scale of 3 the step is short of a third, so
        // the first column and the first line of a picture are 4 pixels and its last ones 2. The
        // logo stays as it was.
        let step = 256 / scale;
        let source = |at: i32| (at * step) >> 8;
        let line = span.y - top;
        let face = if line < (LOGO_H - 1) * scale { LOGO_FACE[source(line) as usize] } else { 0 };
        let shadow = if line >= 2 * scale { LOGO_SHADOW[(2 + source(line - 2 * scale)).min(LOGO_H - 1) as usize] } else { 0 };
        let start = left.max(span.x);
        let end = (left + w).min(span.x + span.px.len() as i32);
        for x in start..end {
            let bit = 1u128 << (79 - source(x - left).min(LOGO_W - 1));
            // The shadow was drawn after the face: where their lines differ, it lies over it.
            if shadow & bit != 0 {
                span.px[(x - span.x) as usize] = c.logo_shadow;
            } else if face & bit != 0 {
                span.px[(x - span.x) as usize] = c.logo_face;
            }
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
        bg: 1, surface: 2, surface_alt: 3, highlight: 4, border: 5, border_dim: 6, text: 7,
        text_dim: 8, text_secondary: 9, icon: 10, fg: 11, fg_highlight: 12, fg_surface: 13, fg_accent: 27,
        logo_face: 14, logo_shadow: 15, fg_rgba: [16, 0, 0, 255], status_bg: 20, status_fg: 21, icon_dim: 22,
        border_rgb: [23, 0, 0], surface_rgb: [24, 0, 0], track_rgb: [25, 0, 0], level_rgb: [26, 0, 0],
    };

    fn shown(mounted: bool) -> MainMenu {
        let mut m = MainMenu::new();
        m.set_mounted(mounted);
        m.set_active(true, SCREEN, false);
        m.take_dirty();
        m
    }

    fn press(m: &mut MainMenu, keys: &[Key]) -> Option<Action> {
        keys.iter().fold(None, |_, &k| m.button(k, true, false))
    }

    fn line(m: &MainMenu, y: i32) -> [u8; 240] {
        let mut px = [99u8; 240];
        m.paint(y, 0, &mut px, &COLORS, 0);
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
        m.set_active(false, SCREEN, false);
        assert_eq!(m.button(Key::Left, true, false), None);
        assert_eq!(m.take_dirty(), None);
        m.set_active(true, SCREEN, false);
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
        // The logo: 146 x 24 from (47, 42).
        assert!(line(&m, 41).iter().all(|&p| p == 1));
        let logo = line(&m, 42);
        assert_eq!((logo[46], logo[47], logo[62], logo[63]), (1, 14, 14, 1));
        assert_eq!(line(&m, 46)[53], 15);
        assert!(line(&m, 66).iter().all(|&p| p == 1));
        // The buttons: 106 wide from 12 and from 122; the focused one first.
        let top = line(&m, 96);
        assert_eq!((top[11], top[12], top[117], top[118], top[122], top[227], top[228]), (1, 5, 5, 1, 6, 6, 1));
        let inside = line(&m, 100);
        assert_eq!((inside[13], inside[123]), (2, 3));
        assert!(line(&m, 130).iter().all(|&p| p == 1));
        assert_eq!((line(&m, 134)[12], line(&m, 153)[12], line(&m, 154)[12]), (6, 6, 1));
    }

    #[test]
    fn at_boot_only_the_buttons_are_drawn() {
        let mut m = MainMenu::new();
        m.set_active(true, SCREEN, true);
        assert!(line(&m, 42).iter().all(|&p| p == 0));
        let top = line(&m, 96);
        assert_eq!((top[7], top[8], top[117], top[118], top[122], top[231], top[232]), (0, 5, 5, 0, 6, 6, 0));
        assert_eq!((line(&m, 131)[8], line(&m, 132)[8], line(&m, 136)[8], line(&m, 157)[8], line(&m, 158)[8]), (5, 0, 6, 6, 0));
        // Its end draws all of the menu again.
        m.take_dirty();
        m.set_active(true, SCREEN, false);
        assert_eq!(m.take_dirty(), Some((0, 160)));
        assert_eq!(line(&m, 42)[47], 14);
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
    fn the_logo_is_three_times_larger_on_the_large_screen() {
        let mut m = MainMenu::new();
        m.set_active(true, Rect::new(0, 0, 360, 240), false);
        let row = |m: &MainMenu, y: i32| {
            let mut px = [0u8; 360];
            m.paint(y, 0, &mut px, &COLORS, 0);
            px
        };
        // 219 x 36 from (71, 56). As Slint scaled it: the first column is 4 pixels, the last 2.
        assert!(row(&m, 55).iter().all(|&p| p == 1));
        let first = row(&m, 56);
        assert_eq!((first[70], first[71], first[94], first[95], first[96]), (1, 14, 14, 14, 1));
        // The face's first line is 4 lines, its second 2: the shadow's first line lies over it.
        assert_eq!((row(&m, 59)[81], row(&m, 60)[81], row(&m, 61)[81], row(&m, 62)[81]), (14, 14, 14, 15));
        let last = row(&m, 91);
        assert_eq!((last[71], last[288], last[289], last[290]), (15, 1, 1, 1));
        assert!(row(&m, 92).iter().all(|&p| p == 1));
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
            for transparent in [false, true] {
                let mut m = MainMenu::new();
                m.set_active(true, Rect::new(0, 0, w, h), transparent);
                let mut px = vec![0u8; w as usize];
                for y in 0..h {
                    m.paint(y, 0, &mut px, &COLORS, 0);
                }
            }
        }
    }
}

#[cfg(test)]
mod easy_tests {
    use super::*;

    const SCREEN: Rect = Rect::new(0, 0, 240, 160);
    const COLORS: Colors<u8> = Colors {
        bg: 1, surface: 2, surface_alt: 3, highlight: 4, border: 5, border_dim: 6, text: 7,
        text_dim: 8, text_secondary: 9, icon: 10, fg: 11, fg_highlight: 12, fg_surface: 13, fg_accent: 27,
        logo_face: 14, logo_shadow: 15, fg_rgba: [16, 0, 0, 255], status_bg: 20, status_fg: 21, icon_dim: 22,
        border_rgb: [23, 0, 0], surface_rgb: [24, 0, 0], track_rgb: [25, 0, 0], level_rgb: [26, 0, 0],
    };

    fn shown(mounted: bool) -> MainMenu {
        let mut m = MainMenu::new();
        m.set_easy(true);
        m.set_mounted(mounted);
        m.set_active(true, SCREEN, false);
        m.take_dirty();
        m
    }

    fn press(m: &mut MainMenu, keys: &[Key]) -> Option<Action> {
        keys.iter().fold(None, |_, &k| m.button(k, true, false))
    }

    fn line(m: &MainMenu, y: i32) -> [u8; 240] {
        let mut px = [99u8; 240];
        m.paint(y, 0, &mut px, &COLORS, 0);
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
        m.set_active(false, SCREEN, false);
        assert_eq!(m.button(Key::Left, true, false), None);
        assert_eq!(m.take_dirty(), None);
        m.set_active(true, SCREEN, false);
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
        // The logo: 146 x 24 from (47, 42).
        assert!(line(&m, 41).iter().all(|&p| p == 1));
        let logo = line(&m, 42);
        assert_eq!((logo[46], logo[47], logo[62], logo[63]), (1, 14, 14, 1));
        assert_eq!(line(&m, 46)[53], 15);
        assert!(line(&m, 66).iter().all(|&p| p == 1));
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
                m.set_active(true, Rect::new(0, 0, w, h), transparent);
                let mut px = vec![0u8; w as usize];
                for y in 0..h {
                    m.paint(y, 0, &mut px, &COLORS, 0);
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
