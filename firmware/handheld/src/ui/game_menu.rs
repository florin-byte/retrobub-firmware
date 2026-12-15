//! GB-324: the in-game menu (Return, Settings, Cheats, ...), drawn straight into the lines sent to
//! the FPGA.
//!
//! In Slint it was a row of items made again at every press of Home: a rectangle, a text and a frame
//! for each entry. Here it is a few lines of text from a fixed list. `game_screen` owns what the menu
//! does: it takes the keys, keeps the focused entry and acts on A. It tells this module whether
//! the menu is shown, where, which entry is focused and which entries the game has.
//!
//! It looks as the Slint menu did: entries 20 px high, 2 px apart, 4 px from the sides, the focused
//! one in a 1 px frame, light text that the firmware outlines in black over the game.

use core::cell::RefCell;

use super::draw::{Rect, Span, FONT12};

/// Space around the entries, between them, and the height of one.
const PAD: i32 = 4;
const GAP: i32 = 2;
const ROW: i32 = 20;
/// The first entry starts a gap lower: the Slint layout had an empty first child (the element that
/// took the keys), and a layout puts its spacing after such a child too.
const TOP: i32 = PAD + GAP;
/// Space left of an entry's text (and right of the longest).
const TEXT_PAD: i32 = 4;

pub struct Colors<P> {
    /// The focused entry and its frame.
    pub text: P,
    /// The other entries.
    pub dim: P,
    pub transparent: P,
}

/// The entries of a game with or without cheats and the wireless link. The order is the one the
/// game screen acts on: Return, Settings, [Cheats], [Wireless link], Reset, Exit Core.
pub fn items(cheats: bool, wireless: bool) -> &'static [&'static str] {
    match (cheats, wireless) {
        (true, true) => &["Return", "Settings >", "Cheats", "Wireless link", "Reset", "Exit Core"],
        (true, false) => &["Return", "Settings >", "Cheats", "Reset", "Exit Core"],
        (false, true) => &["Return", "Settings >", "Wireless link", "Reset", "Exit Core"],
        (false, false) => &["Return", "Settings >", "Reset", "Exit Core"],
    }
}

/// The width of the menu: the in-game Settings panel starts to the right of it.
pub fn width(cheats: bool, wireless: bool) -> i32 {
    let text = items(cheats, wireless).iter().map(|t| FONT12.text_width(t)).max().unwrap_or(0);
    text + 2 * TEXT_PAD + 2 * PAD
}

pub struct GameMenu {
    shown: bool,
    rect: Rect,
    focused: usize,
    cheats: bool,
    wireless: bool,
    /// The lines to paint before the next frame, end exclusive.
    dirty: Option<(i32, i32)>,
    /// An area the menu has left, to be made transparent again.
    clear: Option<Rect>,
    /// The menu has just appeared: the memory is noted after the frame that shows it.
    appeared: bool,
}

impl GameMenu {
    pub const fn new() -> Self {
        GameMenu {
            shown: false,
            rect: Rect::new(0, 0, 0, 0),
            focused: 0,
            cheats: false,
            wireless: false,
            dirty: None,
            clear: None,
            appeared: false,
        }
    }

    pub fn shown(&self) -> bool {
        self.shown
    }

    /// The rectangle it is drawn in while shown.
    pub fn rect(&self) -> Rect {
        self.rect
    }

    /// What the game screen knows of the menu: whether it is on screen, its top left corner, the focused entry
    /// and which entries the game has. `screen` cuts what would fall outside.
    pub fn place(&mut self, shown: bool, x: i32, y: i32, focused: usize, cheats: bool, wireless: bool, screen: Rect) {
        let count = items(cheats, wireless).len() as i32;
        let rect = Rect::new(x, y, width(cheats, wireless), TOP + count * ROW + (count - 1) * GAP + PAD).intersect(&screen);
        let shown = shown && !rect.is_empty();
        let same = shown == self.shown
            && rect == self.rect
            && focused == self.focused
            && (cheats, wireless) == (self.cheats, self.wireless);
        if same {
            return;
        }
        if self.shown && (!shown || rect != self.rect) {
            self.clear = Some(self.rect);
        }
        // GB-357: when only the focus has moved, only the two entries are painted again.
        let moved = shown && self.shown && rect == self.rect && (cheats, wireless) == (self.cheats, self.wireless);
        let old = self.row(self.focused);
        self.appeared |= shown && !self.shown;
        self.shown = shown;
        self.rect = rect;
        self.focused = focused;
        self.cheats = cheats;
        self.wireless = wireless;
        let lines = if moved {
            let new = self.row(focused);
            (old.y.min(new.y), old.bottom().max(new.bottom()))
        } else {
            (rect.y, rect.bottom())
        };
        self.dirty = shown.then(|| match self.dirty {
            Some((a, b)) => (a.min(lines.0), b.max(lines.1)),
            None => lines,
        });
    }

    /// The game screen is gone.
    pub fn close(&mut self) {
        if self.shown {
            self.clear = Some(self.rect);
        }
        self.shown = false;
        self.dirty = None;
        self.appeared = false;
    }

    pub fn take_clear(&mut self) -> Option<Rect> {
        self.clear.take()
    }

    /// The lines to paint before the next frame, end exclusive.
    pub fn take_dirty(&mut self) -> Option<(i32, i32)> {
        self.dirty.take()
    }

    /// Something waits to be drawn.
    pub fn pending(&self) -> bool {
        self.clear.is_some() || self.dirty.is_some()
    }

    /// True once after the menu has appeared.
    pub fn take_appeared(&mut self) -> bool {
        core::mem::take(&mut self.appeared)
    }

    /// Line `y` of the menu: `px` are the columns of `rect()`.
    pub fn paint<P: Copy>(&self, y: i32, px: &mut [P], colors: &Colors<P>) {
        px.fill(colors.transparent);
        self.draw(&mut Span { y, x: self.rect.x, px }, colors);
    }

    /// Put the menu over a piece of a line that something else has just drawn (`px[0]` is column `x`).
    pub fn compose<P: Copy>(&self, y: i32, x: i32, px: &mut [P], colors: &Colors<P>) {
        if !self.shown || !self.rect.has_line(y) {
            return;
        }
        let a = self.rect.x.max(x);
        let b = self.rect.right().min(x + px.len() as i32);
        if a >= b {
            return;
        }
        let px = &mut px[(a - x) as usize..(b - x) as usize];
        px.fill(colors.transparent);
        self.draw(&mut Span { y, x: a, px }, colors);
    }

    /// Entry `index`, inside the menu's padding.
    fn row(&self, index: usize) -> Rect {
        let width = width(self.cheats, self.wireless) - 2 * PAD;
        Rect::new(self.rect.x + PAD, self.rect.y + TOP + index as i32 * (ROW + GAP), width, ROW)
    }

    fn draw<P: Copy>(&self, span: &mut Span<P>, colors: &Colors<P>) {
        for (index, text) in items(self.cheats, self.wireless).iter().enumerate() {
            let row = self.row(index);
            if !row.has_line(span.y) {
                continue;
            }
            let focused = index == self.focused;
            if focused {
                span.frame(row, colors.text);
            }
            let top = row.y + (ROW - FONT12.line_height) / 2;
            span.text(&FONT12, row.x + TEXT_PAD, top, text, if focused { colors.text } else { colors.dim }, self.rect);
        }
    }
}

thread_local! {
    /// The UI runs on one thread; the menu is reached from the line renderer and from the callbacks
    /// of the UI state.
    static MENU: RefCell<GameMenu> = const { RefCell::new(GameMenu::new()) };
}

pub fn with<R>(f: impl FnOnce(&mut GameMenu) -> R) -> R {
    MENU.with(|menu| f(&mut menu.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::new(0, 0, 240, 160);
    const COLORS: Colors<u8> = Colors { text: 3, dim: 2, transparent: 0 };

    #[test]
    fn entries_follow_what_the_game_has() {
        // The game screen acts on positions: Return and Settings first, Reset and Exit Core last, Cheats
        // before the wireless link.
        for (cheats, wireless) in [(false, false), (true, false), (false, true), (true, true)] {
            let list = items(cheats, wireless);
            assert_eq!(list.len(), 4 + cheats as usize + wireless as usize);
            assert_eq!(&list[..2], &["Return", "Settings >"]);
            assert_eq!(&list[list.len() - 2..], &["Reset", "Exit Core"]);
            assert_eq!(list.contains(&"Cheats"), cheats);
            assert_eq!(list.contains(&"Wireless link"), wireless);
            if cheats {
                assert_eq!(list[2], "Cheats");
            }
        }
        assert!(width(true, true) > width(false, false));
    }

    #[test]
    fn draws_only_in_its_rectangle_and_clears_what_it_leaves() {
        let mut m = GameMenu::new();
        m.place(true, 0, 16, 1, true, false, SCREEN);
        assert!(m.shown() && m.pending() && m.take_appeared() && !m.take_appeared());
        let rect = m.rect();
        assert_eq!((rect.x, rect.y, rect.h), (0, 16, TOP + 5 * ROW + 4 * GAP + PAD));
        assert_eq!(m.take_dirty(), Some((rect.y, rect.bottom())));
        // Over a line full of something else: only the menu's columns change.
        let mut marks = 0;
        for y in 0..160 {
            let mut px = [9u8; 240];
            m.compose(y, 0, &mut px, &COLORS);
            let inside = rect.has_line(y);
            assert!(px.iter().enumerate().all(|(x, p)| (inside && (x as i32) < rect.right()) != (*p == 9)));
            marks += px.iter().filter(|p| **p == 3 || **p == 2).count();
        }
        assert!(marks > 100);
        // The same call again changes nothing; another focused entry is drawn again.
        m.place(true, 0, 16, 1, true, false, SCREEN);
        assert!(!m.pending());
        m.place(true, 0, 16, 2, true, false, SCREEN);
        assert!(m.pending() && m.take_clear().is_none());
        m.take_dirty();
        // Hidden: its area is given back, nothing is drawn.
        m.place(false, 0, 16, 2, true, false, SCREEN);
        assert_eq!(m.take_clear(), Some(rect));
        assert!(!m.shown() && m.take_dirty().is_none());
        let mut px = [9u8; 240];
        m.compose(20, 0, &mut px, &COLORS);
        assert!(px.iter().all(|p| *p == 9));
    }

    #[test]
    fn the_focused_entry_has_the_frame_and_the_light_text() {
        let mut m = GameMenu::new();
        m.place(true, 0, 0, 0, false, false, SCREEN);
        let line = |m: &GameMenu, y| {
            let mut px = [0u8; 240];
            m.compose(y, 0, &mut px, &COLORS);
            px
        };
        // The top line of the first entry is the frame; of the second, empty.
        let w = width(false, false);
        assert!(line(&m, TOP)[PAD as usize..(w - PAD) as usize].iter().all(|p| *p == 3));
        assert!(line(&m, TOP + ROW + GAP).iter().all(|p| *p == 0));
        // Text: light in the focused entry, dim in the others.
        let mid = |row: i32| TOP + row * (ROW + GAP) + ROW / 2;
        assert!(line(&m, mid(0)).iter().all(|p| *p != 2));
        assert!(line(&m, mid(1)).iter().any(|p| *p == 2) && line(&m, mid(1)).iter().all(|p| *p != 3));
    }
}
