//! GB-317: the in-game Settings panel, drawn and driven from Rust.
//!
//! The panel used to be a Slint list (`core_settings.slint`, removed): every visible row was a component with
//! its texts, rectangles and bindings, 55 KB at the 240x160 of rev2 and 73 KB at the 360x240 of rev4,
//! taken exactly when a game is running and memory is at its lowest. Here the panel is this struct:
//! the settings themselves, the selection and the scroll position. It draws its lines with
//! `draw.rs` straight into the line buffer that goes to the FPGA, and takes the direction buttons
//! and A while it is shown. `game_screen` says where the panel is and when it is open.
//!
//! Looks and behaviour follow the list it replaces: 20 px rows, the value of a list right-aligned
//! and the label cut with "…" in the width left of it (GB-173, GB-174), a frame around the selected
//! row, whose label scrolls when it does not fit and whose list value stands between two arrows.

use std::cell::RefCell;

use super::draw::{Rect, Span, FONT12};

pub enum Kind {
    Action,
    Checkbox,
    /// The value is the index of the choice.
    List(Vec<String>),
}

pub struct Item {
    pub id: u16,
    pub label: String,
    pub kind: Kind,
    pub value: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    A,
}

/// What a key did: the core is told about a `Changed`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    None,
    Changed { id: u16, value: u32 },
}

pub struct Colors<P> {
    pub text: P,
    pub transparent: P,
}

const ROW: i32 = 20;
const BOX: i32 = ROW - 4;
/// Steps of 40 ms to wait at each end of a scrolling label.
const SCROLL_PAUSE: u32 = 25;
/// Interval of `tick`, in milliseconds.
pub const TICK_MS: u64 = 40;

const CARET_W: i32 = 4;
const CARET_LEFT: [u8; 8] = [0x10, 0x30, 0x70, 0xF0, 0xF0, 0x70, 0x30, 0x10];
const CARET_RIGHT: [u8; 8] = [0x80, 0xC0, 0xE0, 0xF0, 0xF0, 0xE0, 0xC0, 0x80];

pub struct SettingsPanel {
    items: Vec<Item>,
    /// The panel with its frame, in screen pixels.
    rect: Rect,
    open: bool,
    shown: bool,
    selected: usize,
    /// Pixels the rows are moved up by.
    scroll: i32,
    label_offset: i32,
    label_wait: u32,
    /// Screen lines to draw again (end exclusive).
    dirty: Option<(i32, i32)>,
    /// An area the panel has left, to be made transparent again.
    clear: Option<Rect>,
}

impl SettingsPanel {
    pub const fn new() -> Self {
        SettingsPanel {
            items: Vec::new(),
            rect: Rect::new(0, 0, 0, 0),
            open: false,
            shown: false,
            selected: 0,
            scroll: 0,
            label_offset: 0,
            label_wait: SCROLL_PAUSE,
            dirty: None,
            clear: None,
        }
    }

    /// Shown: the panel is on screen and takes the keys.
    pub fn shown(&self) -> bool {
        self.shown
    }

    /// The rectangle it is drawn in while shown.
    pub fn rect(&self) -> Rect {
        self.rect
    }

    /// `open`: the Settings entry of the in-game menu is open. `shown`: it is also visible (another
    /// menu can cover it for a while; it keeps its state). `rect` must lie inside the screen.
    pub fn place(&mut self, open: bool, shown: bool, rect: Rect) {
        if !open {
            self.close();
            return;
        }
        if !self.open {
            self.open = true;
            self.selected = 0;
            self.scroll = 0;
            self.reset_label();
        }
        let shown = shown && !rect.is_empty();
        let moved = rect != self.rect;
        if self.shown && (!shown || moved) {
            self.clear = Some(self.rect);
        }
        let appears = shown && (!self.shown || moved);
        self.shown = shown;
        if appears {
            self.rect = rect;
            self.keep_in_view();
            self.mark_all();
        }
        if !shown {
            self.dirty = None;
        }
    }

    /// Closed: nothing is kept.
    pub fn close(&mut self) {
        if self.shown {
            self.clear = Some(self.rect);
        }
        self.open = false;
        self.shown = false;
        self.dirty = None;
        self.items = Vec::new();
    }

    /// The settings of the running core. The selection stays where it is.
    pub fn set_items(&mut self, items: Vec<Item>) {
        // GB-377: the worker's answer may come after the panel was closed: it is not kept (the
        // game needs the memory, and the panel asks again when it opens).
        if !self.open {
            return;
        }
        self.items = items;
        self.selected = self.selected.min(self.items.len().saturating_sub(1));
        self.reset_label();
        self.keep_in_view();
        self.mark_all();
    }

    pub fn key(&mut self, key: Key, repeat: bool) -> Event {
        if !self.shown || self.items.is_empty() {
            return Event::None;
        }
        match key {
            Key::Up | Key::Down => {
                let to = if key == Key::Up {
                    self.selected.saturating_sub(1)
                } else {
                    (self.selected + 1).min(self.items.len() - 1)
                };
                if to != self.selected {
                    // GB-369: rows that did not scroll: the one left and the one reached.
                    let (from, scroll) = (self.selected, self.scroll);
                    self.selected = to;
                    self.reset_label();
                    self.keep_in_view();
                    if self.scroll != scroll {
                        self.mark_all();
                    } else {
                        self.mark_row(from);
                        self.mark_row(to);
                    }
                }
                Event::None
            }
            Key::A => {
                if repeat {
                    return Event::None;
                }
                let item = &mut self.items[self.selected];
                match item.kind {
                    Kind::Action => Event::Changed { id: item.id, value: item.value },
                    Kind::Checkbox => {
                        item.value = (item.value == 0) as u32;
                        let event = Event::Changed { id: item.id, value: item.value };
                        self.mark_row(self.selected);
                        event
                    }
                    Kind::List(_) => Event::None,
                }
            }
            Key::Left | Key::Right => {
                let item = &mut self.items[self.selected];
                let Kind::List(choices) = &item.kind else { return Event::None };
                if choices.is_empty() {
                    return Event::None;
                }
                let last = choices.len() as u32 - 1;
                let to = if key == Key::Left { item.value.min(last).saturating_sub(1) } else { (item.value.saturating_add(1)).min(last) };
                if to == item.value {
                    return Event::None;
                }
                item.value = to;
                let event = Event::Changed { id: item.id, value: to };
                // The label's width follows the value's.
                self.reset_label();
                self.mark_row(self.selected);
                event
            }
        }
    }

    /// True while the selected label does not fit: `tick` is then due every `TICK_MS`.
    pub fn animating(&self) -> bool {
        self.shown && self.label_overflow() > 0
    }

    /// One step of the selected label: wait at the start, move 1 px per step to the end, wait, jump
    /// back (as `ScrollingText` does).
    pub fn tick(&mut self) {
        let overflow = self.label_overflow();
        if !self.shown || overflow <= 0 {
            return;
        }
        if self.label_wait > 0 {
            self.label_wait -= 1;
            return;
        }
        if self.label_offset >= overflow {
            self.label_offset = 0;
            self.label_wait = SCROLL_PAUSE;
        } else {
            self.label_offset += 1;
            if self.label_offset >= overflow {
                self.label_wait = SCROLL_PAUSE;
            }
        }
        self.mark_row(self.selected);
    }

    /// An area to make transparent before the next frame (the panel was there).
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

    /// Line `y` of the panel: `px` are the columns of `rect()`.
    pub fn paint<P: Copy>(&self, y: i32, px: &mut [P], colors: &Colors<P>) {
        px.fill(colors.transparent);
        self.draw(&mut Span { y, x: self.rect.x, px }, colors);
    }

    /// Put the panel over a piece of a line that something else has just drawn (`px[0]` is column `x`).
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

    fn reset_label(&mut self) {
        self.label_offset = 0;
        self.label_wait = SCROLL_PAUSE;
    }

    fn mark_all(&mut self) {
        if self.shown {
            self.dirty = Some((self.rect.y, self.rect.bottom()));
        }
    }

    fn mark_row(&mut self, index: usize) {
        let list = self.list();
        let top = (list.y + index as i32 * ROW - self.scroll).max(list.y);
        let bottom = (list.y + (index as i32 + 1) * ROW - self.scroll).min(list.bottom());
        if self.shown && top < bottom {
            let (a, b) = self.dirty.unwrap_or((top, bottom));
            self.dirty = Some((a.min(top), b.max(bottom)));
        }
    }

    /// The rows' area: inside the frame, 1 px away from it.
    fn list(&self) -> Rect {
        self.rect.inset(2)
    }

    /// Scroll just enough for the selected row to be whole.
    fn keep_in_view(&mut self) {
        let visible = self.list().h;
        let content = self.items.len() as i32 * ROW;
        if content <= visible || visible <= 0 {
            self.scroll = 0;
            return;
        }
        let top = self.selected as i32 * ROW;
        if top < self.scroll {
            self.scroll = top;
        } else if top + ROW > self.scroll + visible {
            self.scroll = top + ROW - visible;
        }
        self.scroll = self.scroll.clamp(0, content - visible);
    }

    fn choice(item: &Item) -> &str {
        match &item.kind {
            Kind::List(choices) => choices.get(item.value as usize).map_or("", |s| s.as_str()),
            _ => "",
        }
    }

    /// Where the value of a row starts, from the row's left edge: the label ends 6 px before it.
    fn value_left(item: &Item, selected: bool, row_width: i32) -> i32 {
        match item.kind {
            Kind::Action => row_width - 4,
            Kind::Checkbox => row_width - BOX - 4,
            Kind::List(_) => {
                let text = FONT12.text_width(Self::choice(item));
                let arrows = if selected { 2 * (CARET_W + 2) } else { 0 };
                row_width - (text + arrows) - 4
            }
        }
    }

    fn label_width(item: &Item, selected: bool, row_width: i32) -> i32 {
        (Self::value_left(item, selected, row_width) - 4 - 6).max(0)
    }

    fn label_overflow(&self) -> i32 {
        let Some(item) = self.items.get(self.selected) else { return 0 };
        (FONT12.text_width(&item.label) - Self::label_width(item, true, self.list().w)).max(0)
    }

    fn draw<P: Copy>(&self, span: &mut Span<P>, colors: &Colors<P>) {
        span.frame(self.rect, colors.text);
        let list = self.list();
        if !list.has_line(span.y) || list.w <= 0 {
            return;
        }
        let index = (span.y - list.y + self.scroll) / ROW;
        let Some(item) = self.items.get(index as usize) else { return };
        let row = Rect::new(list.x, list.y + index * ROW - self.scroll, list.w, ROW);
        let selected = index as usize == self.selected;
        let white = colors.text;
        let text_top = row.y + (ROW - FONT12.line_height) / 2;

        let value_left = Self::value_left(item, selected, row.w);
        match &item.kind {
            Kind::Action => {}
            Kind::Checkbox => {
                let mark = Rect::new(row.x + value_left, row.y + (ROW - BOX) / 2, BOX, BOX);
                span.frame(mark, white);
                if item.value != 0 {
                    span.fill(mark.inset(2), white);
                }
            }
            Kind::List(_) => {
                let mut x = row.x + value_left;
                let caret_top = row.y + (ROW - CARET_LEFT.len() as i32) / 2;
                if selected {
                    span.bitmap(x, caret_top, CARET_W, &CARET_LEFT, white, list);
                    x += CARET_W + 2;
                }
                x = span.text(&FONT12, x, text_top, Self::choice(item), white, list);
                if selected {
                    span.bitmap(x + 2, caret_top, CARET_W, &CARET_RIGHT, white, list);
                }
            }
        }

        let label = Rect::new(row.x + 4, row.y, Self::label_width(item, selected, row.w), ROW).intersect(&list);
        if selected && self.label_offset > 0 {
            span.text(&FONT12, label.x - self.label_offset, text_top, &item.label, white, label);
        } else {
            let (start, cut) = FONT12.fit(&item.label, label.w);
            let end = span.text(&FONT12, label.x, text_top, start, white, label);
            if cut {
                span.text(&FONT12, end, text_top, "…", white, label);
            }
        }

        if selected {
            span.frame(Rect::new(row.x + 1, row.y + 1, row.w - 2, ROW - 2), white);
        }
    }
}

thread_local! {
    /// The UI runs on one thread; the panel is reached from the line renderer, the key handler and the
    /// callbacks of the UI state.
    static PANEL: RefCell<SettingsPanel> = const { RefCell::new(SettingsPanel::new()) };
}

pub fn with<R>(f: impl FnOnce(&mut SettingsPanel) -> R) -> R {
    PANEL.with(|panel| f(&mut panel.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel() -> SettingsPanel {
        let mut p = SettingsPanel::new();
        p.place(true, true, Rect::new(60, 32, 172, 96));
        p.set_items(vec![
            Item { id: 10, label: "Next disc".into(), kind: Kind::Action, value: 7 },
            Item { id: 0, label: "Region".into(), kind: Kind::List(vec!["A".into(), "B".into(), "C".into()]), value: 2 },
            Item { id: 2, label: "Fast".into(), kind: Kind::Checkbox, value: 1 },
            Item { id: 3, label: "A".into(), kind: Kind::Checkbox, value: 0 },
            Item { id: 4, label: "B".into(), kind: Kind::Checkbox, value: 0 },
            Item { id: 5, label: "A label that is far too long to fit in the width of this row".into(), kind: Kind::Action, value: 0 },
        ]);
        p
    }

    #[test]
    fn keys() {
        let mut p = panel();
        assert_eq!(p.key(Key::Up, false), Event::None);
        assert_eq!(p.selected, 0);
        assert_eq!(p.key(Key::A, true), Event::None);
        assert_eq!(p.key(Key::A, false), Event::Changed { id: 10, value: 7 });
        p.key(Key::Down, false);
        assert_eq!(p.key(Key::A, false), Event::None);
        assert_eq!(p.key(Key::Right, false), Event::None);
        assert_eq!(p.key(Key::Left, true), Event::Changed { id: 0, value: 1 });
        assert_eq!(p.key(Key::Left, false), Event::Changed { id: 0, value: 0 });
        assert_eq!(p.key(Key::Left, false), Event::None);
        p.key(Key::Down, false);
        assert_eq!(p.key(Key::A, false), Event::Changed { id: 2, value: 0 });
        assert_eq!(p.key(Key::A, false), Event::Changed { id: 2, value: 1 });
        for _ in 0..10 {
            p.key(Key::Down, true);
        }
        assert_eq!(p.selected, 5);
    }

    #[test]
    fn scrolls_to_the_selection() {
        let mut p = panel();
        // 92 px of rows: four whole rows and 12 px of the fifth.
        assert_eq!(p.scroll, 0);
        for _ in 0..4 {
            p.key(Key::Down, false);
        }
        assert_eq!(p.scroll, 5 * ROW - 92);
        p.key(Key::Down, false);
        assert_eq!(p.scroll, 6 * ROW - 92);
        for _ in 0..5 {
            p.key(Key::Up, false);
        }
        assert_eq!(p.scroll, 0);
    }

    #[test]
    fn long_label_moves_and_returns() {
        let mut p = panel();
        for _ in 0..5 {
            p.key(Key::Down, false);
        }
        assert!(p.animating());
        let overflow = p.label_overflow();
        for _ in 0..SCROLL_PAUSE {
            p.tick();
        }
        assert_eq!(p.label_offset, 0);
        for _ in 0..overflow {
            p.tick();
        }
        assert_eq!(p.label_offset, overflow);
        for _ in 0..=SCROLL_PAUSE {
            p.tick();
        }
        assert_eq!(p.label_offset, 0);
    }

    #[test]
    fn an_answer_that_comes_after_the_panel_was_closed_is_not_kept() {
        // GB-377: the worker's list arrives late; a closed panel holds no memory.
        let mut p = panel();
        let rect = p.rect();
        p.place(false, false, rect);
        p.set_items(vec![Item { id: 1, label: "Late".into(), kind: Kind::Checkbox, value: 0 }]);
        assert!(p.items.is_empty());
        p.place(true, true, rect);
        p.set_items(vec![Item { id: 1, label: "Asked again".into(), kind: Kind::Checkbox, value: 0 }]);
        assert_eq!(p.items.len(), 1);
    }

    #[test]
    fn hidden_keeps_state_closed_drops_it() {
        let mut p = panel();
        p.key(Key::Down, false);
        let rect = p.rect();
        p.take_dirty();
        p.place(true, false, rect);
        assert_eq!(p.take_clear(), Some(rect));
        assert_eq!(p.key(Key::Down, false), Event::None);
        p.place(true, true, rect);
        assert_eq!(p.selected, 1);
        assert_eq!(p.take_dirty(), Some((rect.y, rect.bottom())));
        p.place(false, false, rect);
        assert!(p.items.is_empty());
        assert_eq!(p.take_clear(), Some(rect));
    }

    #[test]
    fn draws_only_inside_its_rectangle() {
        let p = panel();
        let colors = Colors { text: 1u8, transparent: 0u8 };
        let mut line = [9u8; 240];
        for y in 0..160 {
            line.fill(9);
            p.compose(y, 0, &mut line, &colors);
            for (x, v) in line.iter().enumerate() {
                let inside = p.rect().has_line(y) && (x as i32) >= p.rect().x && (x as i32) < p.rect().right();
                assert_eq!(*v == 9, !inside, "x={x} y={y}");
            }
        }
        // The frame's corner, and a piece of a line that starts inside the panel.
        let mut piece = [9u8; 4];
        p.compose(32, 58, &mut piece, &colors);
        assert_eq!(piece, [9, 9, 1, 1]);
    }
}
