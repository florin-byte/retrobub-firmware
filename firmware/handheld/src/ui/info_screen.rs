//! GB-328: the About and Error screens, held and drawn by the firmware, as the Cores and Settings
//! screens: a page of text that scrolls, and a message with nothing to do but start again.

use core::cell::RefCell;

use super::draw::{Pixel, Rect, Span, FONT12, FONT12B};
use super::game_screen::Key;
use super::list::thumb;
use super::widgets::{self, Colors, Dirty, BTN_B, GAP, HINT, LINE, STATUS};

const TITLE: &str = "Retro Bub firmware";
/// The version of this firmware. The package's version stays that of the official firmware it is
/// based on: the link between consoles and the check after an update read that one.
pub const RETRO_BUB_VERSION: &str = "0.10.0";
const LEGAL: &str = "Retro Bub is an unofficial firmware for Game Bub, by florin-byte. It is not made or supported by Second Bedroom LLC.\n\nBased on the official Game Bub firmware by Eli Lipsitz.\n\nGame Bub™ is a trademark of Second Bedroom LLC.\n\nOpen source, GPL-3.0. Source, licenses and credits: retrobub-firmware at github.com/florin-byte";
/// How far a press of up or down moves the About page.
const STEP: i32 = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Which {
    None,
    About,
    Error,
}

/// What the firmware has to do after a button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Settings,
    MainMenu,
    Reboot,
}

/// What the About page says of this console, and of its dock while it sits in one.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct About {
    pub serial: String,
    pub hardware: String,
    pub firmware: String,
    pub dock: Option<(String, String)>,
}

pub struct InfoScreen {
    which: Which,
    screen: Rect,
    about: About,
    /// "Retro Bub 0.8.0" and "Game Bub 1.1.0", made when the page opens.
    ours: String,
    based: String,
    /// Pixels of the About page above the top of its window.
    scroll: i32,
    error: String,
    dirty: Dirty,
}

impl InfoScreen {
    pub const fn new() -> Self {
        InfoScreen {
            which: Which::None,
            screen: Rect::new(0, 0, 0, 0),
            about: About { serial: String::new(), hardware: String::new(), firmware: String::new(), dock: None },
            ours: String::new(),
            based: String::new(),
            scroll: 0,
            error: String::new(),
            dirty: Dirty::new(),
        }
    }

    /// One of the two screens is the one shown, or neither any more. About opens at its top.
    pub fn set_shown(&mut self, which: Which, screen: Rect) {
        if which == self.which && (which == Which::None || screen == self.screen) {
            return;
        }
        if which != self.which {
            self.scroll = 0;
        }
        self.which = which;
        self.screen = screen;
        self.dirty.take();
        if which == Which::None {
            self.about = About::default();
            return;
        }
        self.scroll = self.scroll.min(self.scroll_max());
        self.mark_all();
    }

    pub fn shown(&self) -> Which {
        self.which
    }

    pub fn active(&self) -> bool {
        self.which != Which::None
    }

    pub fn about(&self) -> &About {
        &self.about
    }

    pub fn set_about(&mut self, about: About) {
        if self.about != about || self.ours.is_empty() {
            self.ours = format!("Retro Bub {RETRO_BUB_VERSION}");
            self.based = format!("Game Bub {}", about.firmware);
            self.about = about;
            self.scroll = self.scroll.min(self.scroll_max());
            self.mark_all();
        }
    }

    /// The message of the Error screen (kept also while another screen is shown).
    pub fn set_error(&mut self, error: String) {
        self.error = error;
        self.mark_all();
    }

    /// A button was pressed or released. `start`: it is the Start button, which the other screens
    /// do not use.
    pub fn button(&mut self, key: Option<Key>, start: bool, pressed: bool) -> Option<Action> {
        match self.which {
            Which::None => None,
            Which::Error => (start && pressed).then_some(Action::Reboot),
            Which::About => match (key?, pressed) {
                (Key::Up | Key::Down, true) => {
                    let delta = if key == Some(Key::Down) { STEP } else { -STEP };
                    let to = (self.scroll + delta).clamp(0, self.scroll_max());
                    if to != self.scroll {
                        self.scroll = to;
                        let container = self.container();
                        self.mark(container.y, container.bottom());
                    }
                    None
                }
                (Key::B, true) => Some(Action::Settings),
                (Key::Home, false) => Some(Action::MainMenu),
                _ => None,
            },
        }
    }

    fn mark(&mut self, top: i32, bottom: i32) {
        if self.active() {
            self.dirty.mark(top, bottom);
        }
    }

    fn mark_all(&mut self) {
        self.mark(0, self.screen.h);
    }

    /// The lines to have drawn again, end exclusive.
    pub fn take_dirty(&mut self) -> Option<(i32, i32)> {
        self.dirty.take().filter(|_| self.active())
    }

    // ---- About: where things are ----

    fn container(&self) -> Rect {
        let area = widgets::area(self.screen);
        Rect::new(area.x, area.y, area.w, area.h - GAP - HINT)
    }

    /// The page's window inside the box; the scrollbar is to its right.
    fn view(&self) -> Rect {
        let c = self.container();
        Rect::new(c.x + 2, c.y + 2, c.w - 8, c.h - 4)
    }

    /// The lines about the console: 4, or 6 in a dock.
    fn facts(&self) -> [(&'static str, &str); 6] {
        let (dock_serial, dock_firmware) =
            self.about.dock.as_ref().map_or(("", ""), |(serial, firmware)| (serial.as_str(), firmware.as_str()));
        [
            ("Device serial:", self.about.serial.as_str()),
            ("Hardware version:", self.about.hardware.as_str()),
            ("Firmware version:", self.ours.as_str()),
            ("Based on:", self.based.as_str()),
            ("Dock serial:", dock_serial),
            ("Dock firmware version:", dock_firmware),
        ]
    }

    fn fact_count(&self) -> i32 {
        if self.about.dock.is_some() {
            6
        } else {
            4
        }
    }

    /// The legal text is wrapped to the page without its 2 px on each side.
    fn legal_width(&self) -> i32 {
        self.view().w - 4
    }

    fn legal_lines(&self) -> i32 {
        let mut lines = 0;
        let mut rest = LEGAL;
        while !rest.is_empty() {
            rest = FONT12.wrap(rest, self.legal_width()).1;
            lines += 1;
        }
        lines
    }

    /// The height of the whole page: 2 px around, 8 px between its three parts.
    fn content_height(&self) -> i32 {
        2 + LINE + 8 + self.fact_count() * LINE + 8 + self.legal_lines() * LINE + 2
    }

    fn scroll_max(&self) -> i32 {
        (self.content_height() - self.view().h).max(0)
    }

    // ---- drawing ----

    /// Columns `x ..` of screen line `y`, as the screen has them.
    pub fn paint<P: Pixel>(&self, y: i32, x: i32, px: &mut [P], c: &Colors<P>) {
        widgets::clear(px, c);
        if y < STATUS {
            return;
        }
        let span = &mut Span { y, x, px };
        match self.which {
            Which::None => {}
            Which::About => self.draw_about(span, c),
            Which::Error => self.draw_error(span, c),
        }
    }

    fn draw_about<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let area = widgets::area(self.screen);
        let container = self.container();
        let view = self.view();
        if c.look.backdrop() {
            widgets::panel(span, c, container);
        } else {
            span.frame(container, c.border);
        }
        let total = self.content_height();
        if total > view.h {
            let (top, bottom) = thumb(self.scroll as f32 / total as f32, view.h as f32 / total as f32, view.h);
            span.fill(Rect::new(container.right() - 4, view.y + top, 2, bottom - top), c.border);
        }
        let label = "Back";
        if c.look.backdrop() {
            widgets::hints(span, c, self.screen, &[(&BTN_B, label)]);
        } else {
            widgets::hint(span, c, area.right() - widgets::hint_width(label), area.bottom() - HINT, &BTN_B, label, self.screen);
        }
        if !view.has_line(span.y) {
            return;
        }
        // The page from its top: the title, the lines about the console, the legal text.
        let page = view.y - self.scroll;
        let inner = Rect::new(view.x + 2, view.y, view.w - 4, view.h);
        let title = page + 2;
        span.text_middle(&FONT12B, inner.x, inner.w, title, TITLE, c.fg, view);

        let facts = self.facts();
        let facts = &facts[..self.fact_count() as usize];
        let names = facts.iter().map(|(name, _)| FONT12.text_width(name)).max().unwrap_or(0);
        let values = facts.iter().map(|(_, value)| FONT12.text_width(value)).max().unwrap_or(0);
        let left = (inner.x as f32 + (inner.w - names - 8 - values) as f32 / 2.0 + 0.5).floor() as i32;
        let facts_top = title + LINE + 8;
        let line = (span.y - facts_top).div_euclid(LINE);
        if let Some((name, value)) = usize::try_from(line).ok().and_then(|i| facts.get(i)) {
            let at = facts_top + line * LINE;
            span.text(&FONT12, left + names - FONT12.text_width(name), at, name, c.fg, view);
            span.text(&FONT12, left + names + 8, at, value, c.fg, view);
        }

        let legal_top = facts_top + facts.len() as i32 * LINE + 8;
        let line = (span.y - legal_top).div_euclid(LINE);
        if line >= 0 {
            let mut rest = LEGAL;
            let mut index = 0;
            while !rest.is_empty() {
                let (text, next) = FONT12.wrap(rest, self.legal_width());
                if index == line {
                    span.text_middle(&FONT12, inner.x, inner.w, legal_top + line * LINE, text, c.fg, view);
                    break;
                }
                rest = next;
                index += 1;
            }
        }
    }

    fn draw_error<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let area = widgets::area(self.screen);
        widgets::panel(span, c, area);
        // The message in the middle of what is left above the last line; its lines are not wrapped.
        let lines = self.error.split('\n').count() as i32;
        let top = (area.y as f32 + (area.h - 4 - LINE - lines * LINE) as f32 / 2.0 + 0.5).floor() as i32;
        let width = self.error.split('\n').map(|l| FONT12.text_width(l)).max().unwrap_or(0);
        let x = (area.x as f32 + (area.w - width) as f32 / 2.0 + 0.5).floor() as i32;
        let line = (span.y - top).div_euclid(LINE);
        if let Some(text) = usize::try_from(line).ok().and_then(|i| self.error.split('\n').nth(i)) {
            // The text's place is 4 px in from each side. A line wider than it starts at its left
            // and is cut at its right.
            let place = Rect::new(area.x + 4, area.y, area.w - 8, area.h);
            if FONT12.text_width(text) > place.w {
                span.text(&FONT12, place.x, top + line * LINE, text, c.text, place);
            } else {
                span.text_middle(&FONT12, x.max(place.x), width.min(place.w), top + line * LINE, text, c.text, place);
            }
        }
        span.text_middle(&FONT12, area.x, area.w, area.bottom() - LINE, "Press START to reboot", c.text, self.screen);
    }
}

thread_local! {
    static SCREEN: RefCell<InfoScreen> = const { RefCell::new(InfoScreen::new()) };
}

pub fn with<R>(f: impl FnOnce(&mut InfoScreen) -> R) -> R {
    SCREEN.with(|screen| f(&mut screen.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn about() -> InfoScreen {
        let mut s = InfoScreen::new();
        s.set_about(About { serial: "0000".into(), hardware: "rev2".into(), firmware: "host".into(), dock: None });
        s.set_shown(Which::About, Rect::new(0, 0, 240, 160));
        s.take_dirty();
        s
    }

    #[test]
    fn about_scrolls_between_its_ends() {
        let mut s = about();
        assert_eq!(s.button(Some(Key::Up), false, true), None);
        assert_eq!((s.scroll, s.take_dirty()), (0, None));
        s.button(Some(Key::Down), false, true);
        assert_eq!(s.scroll, STEP);
        assert!(s.take_dirty().is_some());
        for _ in 0..200 {
            s.button(Some(Key::Down), false, true);
        }
        assert_eq!(s.scroll, s.scroll_max());
        assert!(s.scroll > 0);
        // In a dock the page is two lines longer; out of it again, it does not stay past its end.
        let max = s.scroll_max();
        let mut docked = s.about().clone();
        docked.dock = Some(("D".into(), "1".into()));
        s.set_about(docked.clone());
        assert_eq!(s.scroll_max(), max + 2 * LINE);
        for _ in 0..200 {
            s.button(Some(Key::Down), false, true);
        }
        docked.dock = None;
        s.set_about(docked);
        assert_eq!(s.scroll, max);
    }

    #[test]
    fn about_leaves_to_settings_or_to_the_menu() {
        let mut s = about();
        assert_eq!(s.button(Some(Key::B), false, true), Some(Action::Settings));
        assert_eq!(s.button(Some(Key::Home), false, true), None);
        assert_eq!(s.button(Some(Key::Home), false, false), Some(Action::MainMenu));
        assert_eq!(s.button(None, true, true), None);
        // Shown again, it is at its top.
        s.button(Some(Key::Down), false, true);
        s.set_shown(Which::None, Rect::new(0, 0, 240, 160));
        assert_eq!(s.button(Some(Key::B), false, true), None);
        s.set_shown(Which::About, Rect::new(0, 0, 240, 160));
        assert_eq!(s.scroll, 0);
    }

    #[test]
    fn the_error_screen_only_starts_again() {
        let mut s = InfoScreen::new();
        s.set_error("No card".into());
        s.set_shown(Which::Error, Rect::new(0, 0, 240, 160));
        assert_eq!(s.button(Some(Key::B), false, true), None);
        assert_eq!(s.button(Some(Key::Home), false, false), None);
        assert_eq!(s.button(None, true, false), None);
        assert_eq!(s.button(None, true, true), Some(Action::Reboot));
    }

    #[test]
    fn every_line_can_be_drawn() {
        let colors = Colors {
            look: crate::ui::look::Look::Flat,
            bg_rgb: [0; 3],
            bg: 0u8, surface: 1, surface_alt: 2, highlight: 3, border: 4, border_dim: 5, text: 6,
            text_dim: 7, text_secondary: 8, icon: 9, fg: 10, fg_highlight: 11, fg_surface: 12, fg_accent: 27,
            logo_face: 13, logo: crate::ui::logo::PLAIN, status_rgb: [0; 3], fg_rgba: [15, 0, 0, 255], status_bg: 20, status_fg: 21, icon_dim: 22,
            border_rgb: [23, 0, 0], surface_rgb: [24, 0, 0], track_rgb: [25, 0, 0], level_rgb: [26, 0, 0],
        };
        for (w, h) in [(240, 160), (360, 240), (40, 30), (0, 0)] {
            for which in [Which::About, Which::Error] {
                let mut s = about();
                s.set_error("One line\nand another that is much longer than any screen is wide, to be cut at both ends".into());
                s.set_shown(Which::None, Rect::new(0, 0, w, h));
                s.set_shown(which, Rect::new(0, 0, w, h));
                let mut line = vec![0u8; w as usize];
                for step in 0..40 {
                    for y in 0..h {
                        s.paint(y, 0, &mut line, &colors);
                    }
                    s.button(Some(Key::Down), false, step % 2 == 0);
                }
            }
        }
    }
}
