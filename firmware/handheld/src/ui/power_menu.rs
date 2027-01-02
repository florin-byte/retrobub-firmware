//! GB-342: the power menu, held and drawn by the firmware: the Power button opens it over whatever
//! is shown and closes it again. While it is open it has the buttons.

use core::cell::RefCell;

use super::draw::{Pixel, Rect, Span, FONT12};
use super::game_screen::Key;
use super::widgets::{self, Colors, Dirty, GAP, LINE};

pub const ITEMS: [&str; 3] = ["Power Off", "Reboot", "Close"];
/// The row chosen when the menu opens.
const CLOSE: usize = 2;

/// Around the rows, between a row's text and its frame, and the room left and right of the rows.
const PAD: i32 = 8;
const ROW: i32 = LINE + 6;
/// Above the first row: Slint's list had an element without height there, and the gap after it.
const TOP: i32 = PAD + GAP;
const SIDE: i32 = 10;
/// How much of the screen under the menu is left to see where it is dimmed: 3 parts of 4.
const DIM_ALPHA: u8 = 64;

/// What the owner has to do after a button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    PowerOff,
    Reboot,
    /// The menu was closed with its last row.
    Closed,
}

pub struct PowerMenu {
    screen: Rect,
    /// Over a game the menu lies on the game's picture, which is not dimmed.
    game: bool,
    open: bool,
    focus: usize,
    dirty: Dirty,
}

impl PowerMenu {
    pub const fn new() -> Self {
        PowerMenu { screen: Rect::new(0, 0, 0, 0), game: false, open: false, focus: CLOSE, dirty: Dirty::new() }
    }

    /// The screen's size, and whether a game is shown.
    pub fn set_screen(&mut self, screen: Rect, game: bool) {
        if (screen, game) != (self.screen, self.game) {
            self.screen = screen;
            self.game = game;
            if self.open {
                self.dirty.mark(0, screen.h);
            }
        }
    }

    pub fn open(&self) -> bool {
        self.open
    }

    pub fn focus(&self) -> usize {
        self.focus
    }

    /// Open the menu on its last row, or close it.
    pub fn set_open(&mut self, open: bool) {
        if open != self.open {
            self.open = open;
            self.focus = CLOSE;
            self.mark_all();
        }
    }

    /// The Power button: true if the menu is open now.
    pub fn toggle(&mut self) -> bool {
        self.set_open(!self.open);
        self.open
    }

    /// A button while the menu is open (it has them all).
    pub fn button(&mut self, key: Key, pressed: bool, repeat: bool) -> Option<Action> {
        if !self.open || !pressed || repeat {
            return None;
        }
        let before = self.focus;
        match key {
            Key::Up => self.focus = self.focus.saturating_sub(1),
            Key::Down => self.focus = (self.focus + 1).min(ITEMS.len() - 1),
            Key::A => {
                return Some(match self.focus {
                    0 => Action::PowerOff,
                    1 => Action::Reboot,
                    _ => {
                        self.set_open(false);
                        Action::Closed
                    }
                })
            }
            _ => {}
        }
        if self.focus != before {
            for row in [before, self.focus] {
                let rect = self.row(row);
                self.dirty.mark(rect.y, rect.bottom());
            }
        }
        None
    }

    /// The lines to have drawn again, end exclusive.
    pub fn take_dirty(&mut self) -> Option<(i32, i32)> {
        self.dirty.take().filter(|(top, bottom)| top < bottom)
    }

    /// The menu's box: as wide as its widest row asks, in the middle of the screen.
    fn rect(&self) -> Rect {
        let widest = ITEMS.iter().map(|item| FONT12.text_width(item)).max().unwrap_or(0);
        let w = PAD + widest + 6 + PAD + 2 * SIDE;
        let h = TOP + ITEMS.len() as i32 * ROW + (ITEMS.len() as i32 - 1) * GAP + PAD;
        // Half a pixel left over goes to the left and above, as Slint placed the box.
        Rect::new((self.screen.w - w + 1) / 2, (self.screen.h - h + 1) / 2, w, h)
    }

    fn row(&self, index: usize) -> Rect {
        let rect = self.rect();
        Rect::new(rect.x + PAD, rect.y + TOP + index as i32 * (ROW + GAP), rect.w - 2 * PAD, ROW)
    }

    fn mark_all(&mut self) {
        if self.game {
            let rect = self.rect();
            self.dirty.mark(rect.y.max(0), rect.bottom().min(self.screen.h));
        } else {
            self.dirty.mark(0, self.screen.h);
        }
    }

    /// Columns `x ..` of screen line `y`: the menu is put over what `px` has.
    pub fn paint<P: Pixel>(&self, y: i32, x: i32, px: &mut [P], c: &Colors<P>) {
        if !self.open {
            return;
        }
        if !self.game {
            for p in px.iter_mut() {
                *p = p.blend([0, 0, 0], DIM_ALPHA);
            }
        }
        let rect = self.rect();
        if !rect.has_line(y) {
            return;
        }
        let span = &mut Span { y, x, px };
        widgets::overlay(span, c, rect);
        for (index, item) in ITEMS.iter().enumerate() {
            let row = self.row(index);
            let chosen = index == self.focus;
            if widgets::style_button(span, c, row, row.y + (ROW - LINE) / 2, item, chosen) {
                continue;
            }
            if chosen {
                span.frame(row, c.border);
            }
            let color = if chosen { c.text } else { c.text_dim };
            // The box may lie half a pixel off the grid: the text is centered from where the
            // row really is, and only then put on a pixel.
            let twice = self.screen.w - rect.w + 2 * PAD + row.w - FONT12.text_width(item);
            span.text(&FONT12, (twice + 1).div_euclid(2), row.y + (ROW - LINE) / 2, item, color, row);
        }
    }
}

thread_local! {
    static MENU: RefCell<PowerMenu> = const { RefCell::new(PowerMenu::new()) };
}

/// The power menu of the UI thread.
pub fn with<R>(f: impl FnOnce(&mut PowerMenu) -> R) -> R {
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

    fn opened(game: bool) -> PowerMenu {
        let mut m = PowerMenu::new();
        m.set_screen(SCREEN, game);
        assert!(m.toggle());
        m.take_dirty();
        m
    }

    fn line(m: &PowerMenu, y: i32) -> [u8; 240] {
        let mut px = [99u8; 240];
        m.paint(y, 0, &mut px, &COLORS);
        px
    }

    #[test]
    fn it_opens_on_close_and_the_power_button_closes_it() {
        let mut m = PowerMenu::new();
        m.set_screen(SCREEN, false);
        assert!(!m.open());
        assert_eq!(m.button(Key::A, true, false), None);
        assert!(m.toggle());
        assert_eq!(m.focus(), 2);
        assert_eq!(m.take_dirty(), Some((0, 160)));
        m.button(Key::Up, true, false);
        assert!(!m.toggle());
        assert_eq!(m.take_dirty(), Some((0, 160)));
        // Opened again, it is on its last row again.
        assert!(m.toggle());
        assert_eq!(m.focus(), 2);
    }

    #[test]
    fn up_and_down_stop_at_the_ends_and_redraw_two_rows() {
        let mut m = opened(false);
        assert_eq!(m.button(Key::Down, true, false), None);
        assert_eq!((m.focus(), m.take_dirty()), (2, None));
        m.button(Key::Up, true, false);
        let (close, reboot) = (m.row(2), m.row(1));
        assert_eq!((m.focus(), m.take_dirty()), (1, Some((reboot.y, close.bottom()))));
        m.button(Key::Up, true, false);
        m.button(Key::Up, true, false);
        assert_eq!(m.focus(), 0);
        // Releases, repeats and the other buttons do nothing.
        m.take_dirty();
        m.button(Key::Down, false, false);
        m.button(Key::Down, true, true);
        for key in [Key::B, Key::Home, Key::Left, Key::Right, Key::X, Key::Y, Key::L, Key::R] {
            assert_eq!(m.button(key, true, false), None);
        }
        assert_eq!((m.focus(), m.open(), m.take_dirty()), (0, true, None));
    }

    #[test]
    fn a_does_what_the_row_says() {
        let mut m = opened(false);
        assert_eq!(m.button(Key::A, true, false), Some(Action::Closed));
        assert!(!m.open());
        let mut m = opened(false);
        m.button(Key::Up, true, false);
        assert_eq!(m.button(Key::A, true, false), Some(Action::Reboot));
        m.button(Key::Up, true, false);
        assert_eq!(m.button(Key::A, true, false), Some(Action::PowerOff));
        assert_eq!(m.button(Key::A, true, true), None);
        assert!(m.open());
    }

    #[test]
    fn the_box_is_in_the_middle_with_the_chosen_row_framed() {
        let m = opened(false);
        let rect = m.rect();
        assert_eq!((rect.y, rect.h), (36, 88));
        assert_eq!(rect.x + rect.right(), 240 + 1);
        let top = line(&m, rect.y);
        assert_eq!(top[rect.x as usize..rect.right() as usize], vec![5u8; rect.w as usize][..]);
        let close = m.row(2);
        let framed = line(&m, close.y);
        assert_eq!(framed[close.x as usize..close.right() as usize], vec![5u8; close.w as usize][..]);
        let plain = line(&m, m.row(0).y);
        assert_eq!(plain[close.x as usize..close.right() as usize], vec![2u8; close.w as usize][..]);
        // The chosen row's text is in the text color, the others' dimmer.
        assert!(line(&m, close.y + 10).contains(&7));
        let other = line(&m, m.row(0).y + 10);
        assert!(other.contains(&8) && !other.contains(&7));
    }

    #[test]
    fn over_a_game_only_the_box_is_drawn_and_marked() {
        let mut m = PowerMenu::new();
        m.set_screen(SCREEN, true);
        m.toggle();
        let rect = m.rect();
        assert_eq!(m.take_dirty(), Some((rect.y, rect.bottom())));
        assert_eq!(line(&m, rect.y - 1), [99; 240]);
        let row = line(&m, rect.y + 4);
        assert_eq!(row[rect.x as usize - 1], 99);
        assert_eq!(row[rect.x as usize], 5);
        m.toggle();
        assert_eq!(m.take_dirty(), Some((rect.y, rect.bottom())));
        assert_eq!(line(&m, 80), [99; 240]);
    }

    #[test]
    fn a_closed_menu_draws_nothing() {
        let mut m = PowerMenu::new();
        m.set_screen(SCREEN, false);
        assert_eq!(line(&m, 80), [99; 240]);
        assert_eq!(m.take_dirty(), None);
    }
}
