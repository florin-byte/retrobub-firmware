//! GB-340: what the game screen shows in the theme's colors, drawn by the firmware: the page of the
//! wireless link with its list of partners, the waiting room of a link game and "Loading..." with
//! its bar.
//!
//! These were the last Slint elements of the game screen. They are painted under whatever lies
//! over the screen (the status bar, the power menu, notifications), the way the firmware's other
//! screens are; the in-game menu and its panels lie over them. `game_screen` says which of them is
//! shown and gives the link's page its buttons; the owner fills in what they say.
//!
//! They look as the Slint ones did: the page fills the screen's area, its entries 22 px high and
//! 2 px apart at the bottom of it; the waiting room and "Loading..." are boxes in the middle.

use core::cell::RefCell;

use super::draw::{Pixel, Rect, Span, FONT12};
use super::game_screen::Key;
use super::widgets::{Colors, Dirty, LINE};

/// Around the page's content, and between its two lines of text and its entries.
const PAD: i32 = 4;
const GAP: i32 = 2;
/// An entry of a list, the space between two, and around the text of one.
const ROW: i32 = LINE + 6;
const ROW_GAP: i32 = 2;
const ROW_TEXT: i32 = 3;
/// Around the entries of the page's list, and of the list of partners.
const LINK_LIST_PAD: i32 = 2;
const PARTNERS_PAD: i32 = 8;
/// The waiting room: around its lines, and between them.
const ROOM_PAD: i32 = 6;
const ROOM_GAP: i32 = 2;
/// "Loading...": around the text, between the text and the bar, and the bar's height.
const LOADING_PAD: i32 = 8;
const LOADING_GAP: i32 = 4;
const LOADING_BAR: i32 = 2;
const LOADING_TEXT: &str = "Loading...";
const PARTNERS_TITLE: &str = "Choose partner · B: Back";

/// The entries of the link's page, in order.
const TOGGLE: usize = 0;
const PARTNERS: usize = 1;
const FAST_GB: usize = 2;
const BACK: usize = 3;

/// What the page of the wireless link says: read from the radio by the owner.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Link {
    pub status: String,
    pub detail: String,
    /// The radio is on: the first entry turns it off.
    pub active: bool,
    /// The radio rate of the classic GB/GBC link.
    pub fast_gb: bool,
}

/// What the waiting room says. The first line says who this console is connected to, the lines
/// below what the player can do about it.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Room {
    pub status: String,
    pub lines: Vec<String>,
    /// Empty: no line of hints.
    pub hint: &'static str,
    /// B leaves the game: only while it is not running.
    pub can_exit: bool,
    /// A: play with the partner shown.
    pub can_accept: bool,
}

/// What a button on the link's page asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LinkEvent {
    None,
    /// Turn the radio on or off.
    Toggle,
    /// Read the known partners and give them to `open_partners`.
    PartnersLoad,
    /// Switch the radio rate of the GB/GBC link.
    FastGb,
    /// The entry chosen in the list of partners (0: any).
    Partner(usize),
    /// Leave the page.
    Close,
}

pub struct GamePages {
    /// The game screen is the one shown.
    active: bool,
    area: Rect,
    screen: Rect,
    link_open: bool,
    link: Link,
    link_focus: usize,
    /// The list of partners, open over the page, and its focused entry.
    partners: Option<(Vec<String>, usize)>,
    room: Option<Room>,
    /// The in-game menu is closed: the room hides under it.
    room_allowed: bool,
    loading: bool,
    /// 0 ..= 1.
    progress: f32,
    dirty: Dirty,
}

impl GamePages {
    pub const fn new() -> Self {
        GamePages {
            active: false,
            area: Rect::new(0, 0, 0, 0),
            screen: Rect::new(0, 0, 0, 0),
            link_open: false,
            link: Link { status: String::new(), detail: String::new(), active: false, fast_gb: false },
            link_focus: 0,
            partners: None,
            room: None,
            room_allowed: false,
            loading: false,
            progress: 0.0,
            dirty: Dirty::new(),
        }
    }

    /// Something of the game screen is drawn in the theme's colors.
    pub fn shown(&self) -> bool {
        self.active && (self.link_open || self.room_shown() || self.loading)
    }

    pub fn link_open(&self) -> bool {
        self.active && self.link_open
    }

    fn room_shown(&self) -> bool {
        self.room.is_some() && self.room_allowed && !self.loading
    }

    /// Change something, and have the lines it was on and the lines it is on now drawn again.
    fn change(&mut self, f: impl FnOnce(&mut Self)) {
        let before = self.lines();
        f(self);
        for (top, bottom) in [before, self.lines()].into_iter().flatten() {
            self.dirty.mark(top, bottom);
        }
    }

    /// The screen lines with something on them, end exclusive.
    fn lines(&self) -> Option<(i32, i32)> {
        if !self.active {
            return None;
        }
        let mut lines = Dirty::new();
        if self.link_open {
            lines.mark(self.area.y, self.area.bottom());
        }
        if self.room_shown() {
            let rect = self.room_rect();
            lines.mark(rect.y, rect.bottom());
        }
        if self.loading {
            let rect = self.loading_rect();
            lines.mark(rect.y, rect.bottom());
        }
        lines.take().map(|(top, bottom)| (top.max(self.screen.y), bottom.min(self.screen.bottom())))
    }

    /// `game_screen`: where the screen's area is, and what of it is shown.
    pub fn place(&mut self, area: Rect, screen: Rect, link_open: bool, room_allowed: bool, loading: bool) {
        let same = self.active
            && (area, screen, link_open, room_allowed, loading)
                == (self.area, self.screen, self.link_open, self.room_allowed, self.loading);
        if same {
            return;
        }
        self.change(|s| {
            s.active = true;
            s.area = area;
            s.screen = screen;
            s.link_open = link_open;
            s.room_allowed = room_allowed;
            s.loading = loading;
            if !link_open {
                s.partners = None;
            }
        });
    }

    /// The game screen is gone. What the room says stays: its owner tells only changes.
    pub fn close(&mut self) {
        if self.active {
            self.change(|s| {
                s.active = false;
                s.link_open = false;
                s.partners = None;
                s.loading = false;
            });
        }
    }

    /// Another game starts: the page opens on its first entry.
    pub fn reset(&mut self) {
        self.link_focus = 0;
        self.progress = 0.0;
    }

    pub fn set_link(&mut self, link: Link) {
        if link != self.link {
            self.change(|s| s.link = link);
        }
    }

    /// The answer to `LinkEvent::PartnersLoad`: the list opens on its first entry.
    pub fn open_partners(&mut self, labels: Vec<String>) {
        if self.link_open() && !labels.is_empty() {
            self.change(|s| s.partners = Some((labels, 0)));
        }
    }

    pub fn partners_open(&self) -> bool {
        self.partners.is_some()
    }

    /// None: no waiting room.
    pub fn set_room(&mut self, room: Option<Room>) {
        if room != self.room {
            self.change(|s| s.room = room);
        }
    }

    /// The waiting room as the buttons see it: (open, B leaves the game, A accepts).
    pub fn room_keys(&self) -> (bool, bool, bool) {
        self.room.as_ref().map_or((false, false, false), |r| (true, r.can_exit, r.can_accept))
    }

    /// How far the core's loading is, 0 ..= 1.
    pub fn set_progress(&mut self, progress: f32) {
        let progress = progress.clamp(0.0, 1.0);
        if progress != self.progress {
            self.change(|s| s.progress = progress);
        }
    }

    /// A button while the link's page is open. Its lists move and choose on a press (a held button
    /// does nothing); B goes back on its release.
    pub fn link_button(&mut self, key: Option<Key>, pressed: bool, repeat: bool) -> LinkEvent {
        if !self.link_open() {
            return LinkEvent::None;
        }
        if !pressed {
            if key != Some(Key::B) {
                return LinkEvent::None;
            }
            if self.partners.is_some() {
                self.change(|s| s.partners = None);
                return LinkEvent::None;
            }
            return LinkEvent::Close;
        }
        if repeat {
            return LinkEvent::None;
        }
        let step = match key {
            Some(Key::Up) => -1,
            Some(Key::Down) => 1,
            Some(Key::A) => 0,
            _ => return LinkEvent::None,
        };
        if let Some((labels, focus)) = &self.partners {
            let (count, focus) = (labels.len() as i32, *focus as i32);
            if step == 0 {
                self.change(|s| s.partners = None);
                return LinkEvent::Partner(focus as usize);
            }
            let to = (focus + step).clamp(0, count - 1) as usize;
            self.partners.as_mut().unwrap().1 = to;
            self.mark_list(self.partners_list());
            return LinkEvent::None;
        }
        if step == 0 {
            return match self.link_focus {
                TOGGLE => LinkEvent::Toggle,
                PARTNERS => LinkEvent::PartnersLoad,
                FAST_GB => LinkEvent::FastGb,
                _ => LinkEvent::Close,
            };
        }
        let to = (self.link_focus as i32 + step).clamp(0, BACK as i32) as usize;
        self.link_focus = to;
        self.mark_list(self.link_list());
        LinkEvent::None
    }

    /// The lines to draw again before the next frame, end exclusive.
    pub fn take_dirty(&mut self) -> Option<(i32, i32)> {
        self.dirty.take()
    }

    fn link_items(&self) -> [&'static str; 4] {
        [
            if self.link.active { "Turn off" } else { "Start searching" },
            "Choose partner",
            if self.link.fast_gb { "GB/GBC radio: 12 Mbps" } else { "GB/GBC radio: 1 Mbps" },
            "Back",
        ]
    }

    /// The lines of the waiting room, the first and the hint in the text's color.
    fn room_lines(room: &Room) -> impl Iterator<Item = (&str, bool)> {
        core::iter::once((room.status.as_str(), true))
            .chain(room.lines.iter().map(|l| (l.as_str(), false)))
            .chain((!room.hint.is_empty()).then_some((room.hint, true)))
    }

    /// A box of this size in the middle of the screen's area; a pixel left over goes above and to
    /// the left of it.
    fn centered(&self, w: i32, h: i32) -> Rect {
        Rect::new(half(self.centered_x2(w)), self.area.y + half(self.area.h - h), w, h)
    }

    /// Twice the left edge of a box of this width in the middle of the area: the middle may fall on
    /// half a pixel, and what is centered inside the box is placed from there.
    fn centered_x2(&self, w: i32) -> i32 {
        2 * self.area.x + self.area.w - w
    }

    fn room_rect(&self) -> Rect {
        let Some(room) = &self.room else { return Rect::default() };
        let lines = Self::room_lines(room).count() as i32;
        let width = Self::room_lines(room).map(|(text, _)| FONT12.text_width(text)).max().unwrap_or(0);
        self.centered(width + 2 * ROOM_PAD, 2 * ROOM_PAD + lines * LINE + (lines - 1) * ROOM_GAP)
    }

    fn loading_rect(&self) -> Rect {
        self.centered(
            FONT12.text_width(LOADING_TEXT) + 2 * LOADING_PAD,
            2 * LOADING_PAD + LINE + LOADING_GAP + LOADING_BAR,
        )
    }

    /// A piece of line `y` of what is shown: `px[0]` is column `x`. Where nothing is shown the line
    /// is `transparent`.
    pub fn paint<P: Pixel>(&self, y: i32, x: i32, px: &mut [P], c: &Colors<P>, transparent: P) {
        px.fill(transparent);
        if !self.active {
            return;
        }
        let span = &mut Span { y, x, px };
        if self.link_open {
            match &self.partners {
                Some((labels, focus)) => self.draw_partners(span, c, labels, *focus),
                None => self.draw_link(span, c),
            }
        }
        if self.room_shown() {
            self.draw_room(span, c);
        }
        if self.loading {
            self.draw_loading(span, c);
        }
    }

    /// The rows of the link's page.
    fn link_list(&self) -> Rect {
        let inner = self.area.inset(PAD);
        let top = inner.y + 2 * (LINE + GAP);
        Rect::new(inner.x, top, inner.w, inner.bottom() - top).inset(LINK_LIST_PAD)
    }

    /// The rows of the list of partners.
    fn partners_list(&self) -> Rect {
        let inner = self.area.inset(PAD);
        let top = inner.y + LINE;
        Rect::new(inner.x, top, inner.w, inner.bottom() - top).inset(PARTNERS_PAD)
    }

    /// GB-371: the focus moved in a list: its rows are drawn again, not the whole page.
    fn mark_list(&mut self, list: Rect) {
        let (top, bottom) = (list.y.max(self.screen.y), list.bottom().min(self.screen.bottom()));
        if self.active && top < bottom {
            self.dirty.mark(top, bottom);
        }
    }

    fn draw_link<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let area = self.area;
        if !area.has_line(span.y) {
            return;
        }
        span.panel(area, c.surface, c.border);
        let inner = area.inset(PAD);
        span.text_middle(&FONT12, inner.x, inner.w, inner.y, &self.link.status, c.text, self.screen);
        span.text_middle(&FONT12, inner.x, inner.w, inner.y + LINE + GAP, &self.link.detail, c.text_dim, self.screen);
        rows(span, c, self.link_list(), self.link_items().iter().copied(), 4, self.link_focus, self.screen);
    }

    /// The list of partners covers the page.
    fn draw_partners<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>, labels: &[String], focus: usize) {
        let area = self.area;
        if !area.has_line(span.y) {
            return;
        }
        // No frame: the list covers the page's.
        span.fill(area, c.surface);
        let inner = area.inset(PAD);
        span.text_middle(&FONT12, inner.x, inner.w, inner.y, PARTNERS_TITLE, c.text, self.screen);
        rows(span, c, self.partners_list(), labels.iter().map(String::as_str), labels.len(), focus, self.screen);
    }

    fn draw_room<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let Some(room) = &self.room else { return };
        let rect = self.room_rect();
        if !rect.has_line(span.y) {
            return;
        }
        span.panel(rect, c.surface, c.border);
        let inner = rect.inset(ROOM_PAD);
        let left2 = self.centered_x2(rect.w) + 2 * ROOM_PAD;
        for (index, (text, strong)) in Self::room_lines(room).enumerate() {
            let top = inner.y + index as i32 * (LINE + ROOM_GAP);
            let color = if strong { c.text } else { c.text_dim };
            // Every line is at least as narrow as the box.
            let pen = half(left2 + inner.w - FONT12.text_width(text));
            span.text(&FONT12, pen, top, text, color, self.screen);
        }
    }

    fn draw_loading<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let rect = self.loading_rect();
        if !rect.has_line(span.y) {
            return;
        }
        span.panel(rect, c.surface, c.border);
        let inner = rect.inset(LOADING_PAD);
        span.text(&FONT12, inner.x, inner.y, LOADING_TEXT, c.fg_surface, self.screen);
        let bar = (self.progress * inner.w as f32 + 0.5) as i32;
        span.fill(Rect::new(inner.x, inner.y + LINE + LOADING_GAP, bar, LOADING_BAR), c.border);
    }
}

/// Half of a doubled position, a half pixel going down or to the right.
fn half(twice: i32) -> i32 {
    (twice + 1).div_euclid(2)
}

/// The entries of a list inside `list`, the last one at its bottom. A list with more entries than
/// fit shows those around the focused one, from the top.
fn rows<'a, P: Pixel>(
    span: &mut Span<P>,
    c: &Colors<P>,
    list: Rect,
    items: impl Iterator<Item = &'a str>,
    count: usize,
    focus: usize,
    clip: Rect,
) {
    // The Slint list had an empty first child (the element that took the keys), with the list's
    // spacing after it.
    let space = list.h - ROW_GAP;
    let fit = (((space + ROW_GAP) / (ROW + ROW_GAP)).max(1) as usize).min(count.max(1));
    let first = if count > fit { focus.saturating_sub(fit - 1).min(count - fit) } else { 0 };
    let shown = fit as i32;
    let height = shown * ROW + (shown - 1) * ROW_GAP;
    let top = if count > fit { list.y + ROW_GAP } else { list.bottom() - height };
    for (index, text) in items.enumerate().skip(first).take(fit) {
        let row = Rect::new(list.x, top + (index - first) as i32 * (ROW + ROW_GAP), list.w, ROW);
        if !row.has_line(span.y) {
            continue;
        }
        let focused = index == focus;
        if focused {
            span.frame(row, c.border);
        }
        let color = if focused { c.text } else { c.text_dim };
        span.text_middle(&FONT12, row.x + ROW_TEXT, row.w - 2 * ROW_TEXT, row.y + ROW_TEXT, text, color, clip);
    }
}

thread_local! {
    /// The UI runs on one thread: the line renderer, `game_screen` and the owner's link timer.
    static PAGES: RefCell<GamePages> = const { RefCell::new(GamePages::new()) };
}

pub fn with<R>(f: impl FnOnce(&mut GamePages) -> R) -> R {
    PAGES.with(|pages| f(&mut pages.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::new(0, 0, 240, 160);
    const AREA: Rect = Rect::new(0, 16, 240, 144);
    const COLORS: Colors<u8> = Colors {
        look: crate::ui::look::Look::Flat,
        bg_rgb: [0; 3],
        bg: 1,
        surface: 2,
        surface_alt: 3,
        highlight: 4,
        border: 5,
        border_dim: 6,
        text: 7,
        text_dim: 8,
        text_secondary: 9,
        icon: 10,
        fg: 11,
        fg_highlight: 12,
        fg_surface: 13, fg_accent: 27,
        logo_face: 14,
        logo: crate::ui::logo::PLAIN, status_rgb: [0; 3],
        fg_rgba: [16, 0, 0, 255],
        status_bg: 20,
        status_fg: 21,
        icon_dim: 22,
        border_rgb: [23, 0, 0],
        surface_rgb: [24, 0, 0],
        track_rgb: [25, 0, 0],
        level_rgb: [26, 0, 0],
    };

    fn line(p: &GamePages, y: i32) -> [u8; 240] {
        let mut px = [99u8; 240];
        p.paint(y, 0, &mut px, &COLORS, 0);
        px
    }

    fn press(p: &mut GamePages, key: Key) -> LinkEvent {
        let down = p.link_button(Some(key), true, false);
        let up = p.link_button(Some(key), false, false);
        if down != LinkEvent::None { down } else { up }
    }

    fn room(lines: &[&str], hint: &'static str) -> Room {
        Room {
            status: "Looking for another console".into(),
            lines: lines.iter().map(|l| l.to_string()).collect(),
            hint,
            can_exit: true,
            can_accept: false,
        }
    }

    #[test]
    fn nothing_is_drawn_until_something_is_shown() {
        let mut p = GamePages::new();
        p.set_room(Some(room(&[], "B: Exit")));
        // Not on the game screen: the room is kept, not drawn.
        assert!(!p.shown() && p.take_dirty().is_none());
        assert!((0..160).all(|y| line(&p, y).iter().all(|v| *v == 0)));
        p.place(SCREEN, SCREEN, false, true, false);
        assert!(p.shown());
        let rect = p.room_rect();
        assert_eq!(p.take_dirty(), Some((rect.y, rect.bottom())));
        // The menu opens: the room hides, and its lines are drawn again.
        p.place(AREA, SCREEN, false, false, false);
        assert!(!p.shown());
        assert_eq!(p.take_dirty(), Some((rect.y, rect.bottom())));
        // The same again changes nothing.
        p.place(AREA, SCREEN, false, false, false);
        assert!(p.take_dirty().is_none());
    }

    #[test]
    fn the_room_is_a_box_in_the_middle_as_wide_as_its_longest_line() {
        let mut p = GamePages::new();
        p.place(SCREEN, SCREEN, false, true, false);
        p.set_room(Some(room(&["On the other console start:", "Tetris"], "B: Exit")));
        let rect = p.room_rect();
        let widest = FONT12.text_width("Looking for another console").max(FONT12.text_width("On the other console start:"));
        assert_eq!((rect.w, rect.h), (widest + 12, 12 + 4 * 16 + 3 * 2));
        assert_eq!(rect.y, (160 - rect.h) / 2);
        // The frame, the surface inside, nothing outside.
        let top = line(&p, rect.y);
        assert!(top[rect.x as usize..rect.right() as usize].iter().all(|v| *v == 5));
        assert!(top[..rect.x as usize].iter().all(|v| *v == 0) && top[rect.right() as usize..].iter().all(|v| *v == 0));
        assert!(line(&p, rect.y - 1).iter().all(|v| *v == 0));
        // The first line and the hint in the text's color, the lines between dimmer.
        let colors = |y: i32| {
            let px = line(&p, y);
            (px.contains(&7), px.contains(&8))
        };
        let mid = |index: i32| rect.y + 6 + index * 18 + 8;
        assert_eq!(colors(mid(0)), (true, false));
        assert_eq!(colors(mid(1)), (false, true));
        assert_eq!(colors(mid(2)), (false, true));
        assert_eq!(colors(mid(3)), (true, false));
        // Without a hint the box is a line shorter.
        p.set_room(Some(room(&["On the other console start:", "Tetris"], "")));
        assert_eq!(p.room_rect().h, rect.h - 18);
        assert_eq!(p.room_keys(), (true, true, false));
        p.set_room(None);
        assert!(!p.shown());
        assert_eq!(p.room_keys(), (false, false, false));
    }

    #[test]
    fn loading_hides_the_room_and_its_bar_grows() {
        let mut p = GamePages::new();
        p.set_room(Some(room(&[], "B: Exit")));
        p.place(SCREEN, SCREEN, false, true, true);
        let rect = p.loading_rect();
        let text = FONT12.text_width(LOADING_TEXT);
        assert_eq!((rect.w, rect.h), (text + 16, 38));
        let bar = |p: &GamePages| line(p, rect.y + 8 + 16 + 4)[rect.x as usize + 1..rect.right() as usize - 1]
            .iter()
            .filter(|v| **v == 5)
            .count() as i32;
        assert_eq!(bar(&p), 0);
        // Only the box is on screen: not the room's wider lines.
        assert!(line(&p, rect.y + 12).iter().filter(|v| **v != 0).count() as i32 == rect.w);
        assert!(line(&p, rect.y + 12).contains(&13));
        p.take_dirty();
        p.set_progress(0.5);
        assert_eq!(p.take_dirty(), Some((rect.y, rect.bottom())));
        assert_eq!(bar(&p), text / 2);
        p.set_progress(0.5);
        assert!(p.take_dirty().is_none());
        p.set_progress(7.0);
        assert_eq!(bar(&p), text);
        // The loading ends: the room is back.
        p.place(SCREEN, SCREEN, false, true, false);
        assert!(p.shown() && line(&p, p.room_rect().y).contains(&5));
    }

    #[test]
    fn the_links_page_fills_the_area_with_its_entries_at_the_bottom() {
        let mut p = GamePages::new();
        p.place(AREA, SCREEN, true, false, false);
        assert!(p.shown() && p.link_open());
        assert_eq!(p.take_dirty(), Some((16, 160)));
        assert!(line(&p, 15).iter().all(|v| *v == 0));
        assert!(line(&p, 16).iter().all(|v| *v == 5) && line(&p, 159).iter().all(|v| *v == 5));
        // Four entries of 22 px, 2 px apart, 6 px from the bottom; the first has the frame.
        let frame = |p: &GamePages, y: i32| line(p, y)[6..234].iter().all(|v| *v == 5);
        assert!(frame(&p, 60) && frame(&p, 81) && !frame(&p, 59) && !frame(&p, 84));
        assert!(press(&mut p, Key::Down) == LinkEvent::None && frame(&p, 84) && !frame(&p, 60));
        // The focus stops at both ends; a held button does not move it.
        for _ in 0..5 {
            press(&mut p, Key::Down);
        }
        assert!(frame(&p, 132) && frame(&p, 153));
        p.link_button(Some(Key::Up), true, true);
        assert!(frame(&p, 132));
        for _ in 0..5 {
            press(&mut p, Key::Up);
        }
        assert!(frame(&p, 60));
        // What it says comes from its owner.
        p.take_dirty();
        let on = Link { status: "Searching...".into(), detail: "Channel: 1".into(), active: true, fast_gb: true };
        p.set_link(on.clone());
        assert_eq!(p.take_dirty(), Some((16, 160)));
        assert_eq!(p.link_items()[0], "Turn off");
        assert_eq!(p.link_items()[2], "GB/GBC radio: 12 Mbps");
        p.set_link(on);
        assert!(p.take_dirty().is_none());
        // The status in the text's color, the detail dimmer.
        assert!(line(&p, 28).contains(&7) && !line(&p, 28).contains(&8));
        assert!(line(&p, 46).contains(&8) && !line(&p, 46).contains(&7));
    }

    #[test]
    fn every_entry_of_the_page_asks_for_its_own_thing() {
        let mut p = GamePages::new();
        // Closed: the buttons are not its own.
        assert_eq!(press(&mut p, Key::A), LinkEvent::None);
        p.place(AREA, SCREEN, true, false, false);
        assert_eq!(press(&mut p, Key::A), LinkEvent::Toggle);
        press(&mut p, Key::Down);
        assert_eq!(press(&mut p, Key::A), LinkEvent::PartnersLoad);
        press(&mut p, Key::Down);
        assert_eq!(press(&mut p, Key::A), LinkEvent::FastGb);
        press(&mut p, Key::Down);
        // "Back" leaves on the press, B on its release.
        assert_eq!(p.link_button(Some(Key::A), true, false), LinkEvent::Close);
        assert_eq!(p.link_button(Some(Key::B), true, false), LinkEvent::None);
        assert_eq!(p.link_button(Some(Key::B), false, false), LinkEvent::Close);
        // Closed and opened again in the same game, the page is where it was; not in the next game.
        p.place(AREA, SCREEN, false, false, false);
        p.place(AREA, SCREEN, true, false, false);
        assert_eq!(p.link_focus, BACK);
        p.close();
        p.reset();
        assert_eq!(p.link_focus, 0);
    }

    #[test]
    fn the_list_of_partners_opens_on_its_first_entry_and_gives_the_page_back() {
        let labels = || vec!["Any".to_string(), "GAMEBUB 1".to_string(), "GAMEBUB 2".to_string()];
        let mut p = GamePages::new();
        p.open_partners(labels());
        assert!(!p.partners_open());
        p.place(AREA, SCREEN, true, false, false);
        press(&mut p, Key::Down);
        p.open_partners(labels());
        assert!(p.partners_open());
        // Three entries at the bottom of the area: 22 px each, 2 px apart, 12 px from the bottom.
        let frame = |p: &GamePages, y: i32| line(p, y)[12..228].iter().all(|v| *v == 5);
        assert!(frame(&p, 78) && frame(&p, 99));
        press(&mut p, Key::Down);
        assert!(frame(&p, 102));
        for _ in 0..4 {
            press(&mut p, Key::Down);
        }
        assert!(frame(&p, 126));
        assert_eq!(press(&mut p, Key::A), LinkEvent::Partner(2));
        // Back on the page, on the entry that opened the list.
        assert!(!p.partners_open() && p.link_focus == PARTNERS);
        // B closes the list, not the page; the next B closes the page.
        p.open_partners(labels());
        press(&mut p, Key::Down);
        assert_eq!(press(&mut p, Key::B), LinkEvent::None);
        assert!(!p.partners_open() && p.link_open());
        assert_eq!(press(&mut p, Key::B), LinkEvent::Close);
        // Opened again, the list starts at the top; the page closing takes it along.
        p.open_partners(labels());
        assert_eq!(press(&mut p, Key::A), LinkEvent::Partner(0));
        p.open_partners(labels());
        p.place(AREA, SCREEN, false, false, false);
        assert!(!p.partners_open());
    }

    #[test]
    fn a_long_list_of_partners_follows_the_focus() {
        let mut p = GamePages::new();
        p.place(AREA, SCREEN, true, false, false);
        p.open_partners((0..9).map(|i| format!("GAMEBUB {i}")).collect());
        // 144 - 2 * 4 - 16 - 2 * 8 = 104 px for the entries: four of them.
        let frames = |p: &GamePages| (16..160).filter(|y| line(p, *y)[12..228].iter().all(|v| *v == 5)).collect::<Vec<_>>();
        let first = frames(&p);
        assert_eq!(first.len(), 2);
        for _ in 0..3 {
            press(&mut p, Key::Down);
        }
        let last = frames(&p);
        assert_eq!(last[0], first[0] + 3 * 24);
        // Further down the list moves, the frame stays on the last row; every entry can be reached.
        for _ in 0..9 {
            press(&mut p, Key::Down);
        }
        assert_eq!(frames(&p), last);
        assert_eq!(press(&mut p, Key::A), LinkEvent::Partner(8));
    }
}
