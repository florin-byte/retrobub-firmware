//! GB-319: the in-game Cheats page, drawn and driven from Rust.
//!
//! The page used to be Slint elements (`cheats.slint`, removed): a grid of nine labels with their
//! bindings over two models, 24 KB on top of the in-game menu, taken while a game is running. Here
//! the page is this struct: the cells, the selection and whether the description is open. It draws
//! its lines with `draw.rs` straight into the line buffer that goes to the FPGA, and takes the
//! buttons while it is shown. `game_screen` says where the page is and when it is open.
//!
//! Behaviour follows the page it replaces: nine cells per page in a 3x3 grid, L/R change the page,
//! Y shows the description of the selected cheat, A turns it on or off, X turns all off, B leaves
//! the description or the page. GB-322: a cell's name takes two lines when one is not enough, and
//! the top line carries the description of the selected cell, so that cheats whose names start
//! alike ("Nunchuks For Billy", "Nunchuks (Jimmy Lee)") can be told apart on the grid. GB-323: when that
//! description is longer than the top line it scrolls there, whole, from its first letter; the
//! cells themselves never move.

use core::fmt::Write;
use std::cell::RefCell;

use super::draw::{Rect, Span, StackStr, FONT10};

pub struct Cell {
    pub id: u16,
    /// As shown, without the "+" or "-" in front.
    pub text: String,
    pub on: bool,
}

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
}

/// What a button did: the core is told about `Activate` and `AllOff`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    None,
    Activate(u16),
    AllOff,
}

pub struct Colors<P> {
    pub text: P,
    /// The hint at the bottom of the grid.
    pub dim: P,
    /// The lines of the grid.
    pub line: P,
    /// The text of the selected cell, on `text`.
    pub inverse: P,
    pub transparent: P,
}

const PER_PAGE: usize = 9;
/// Time the description on the top line waits at each end, and the time it takes to move 1 px.
const SCROLL_PAUSE_MS: u32 = 1000;
const SCROLL_STEP_MS: u32 = 40;

pub struct CheatsPage {
    cells: Vec<Cell>,
    /// The description of each cheat, by cell id.
    details: Vec<String>,
    /// The cells of the running game have arrived since the page was opened.
    loaded: bool,
    /// The page, in screen pixels.
    rect: Rect,
    open: bool,
    shown: bool,
    selected: usize,
    details_open: bool,
    /// B was pressed to leave the description: its release is not for the menu.
    b_taken: bool,
    /// Time since the selected cell's description started on the top line, and the pixels it has
    /// moved left by. The position follows the clock, not the number of redraws, so the pace is the
    /// same however long a redraw takes.
    scroll_ms: u32,
    scroll: i32,
    /// Screen lines to draw again (end exclusive).
    dirty: Lines,
    /// An area the page has left, to be made transparent again.
    clear: Option<Rect>,
}

/// Space left and right of a cell's text.
const CELL_PAD: i32 = 2;

/// A cell's label on up to two lines of `width`, broken at a space. What does not fit on the second
/// line is cut with "…" when drawn.
fn cell_lines(label: &str, width: i32) -> (&str, &str) {
    FONT10.wrap(label, width)
}

/// `k` thirds of `total`, rounded as Slint's renderer rounds a position.
fn third(k: i32, total: i32) -> i32 {
    (2 * k * total + 3) / 6
}

impl CheatsPage {
    pub const fn new() -> Self {
        CheatsPage {
            cells: Vec::new(),
            details: Vec::new(),
            loaded: false,
            rect: Rect::new(0, 0, 0, 0),
            open: false,
            shown: false,
            selected: 0,
            details_open: false,
            b_taken: false,
            scroll_ms: 0,
            scroll: 0,
            dirty: Lines::new(),
            clear: None,
        }
    }

    /// Shown: the page is on screen and takes the buttons.
    pub fn shown(&self) -> bool {
        self.shown
    }

    /// The rectangle it is drawn in while shown.
    pub fn rect(&self) -> Rect {
        self.rect
    }

    /// `open`: the Cheats entry of the in-game menu is open. `shown`: it is also visible (another
    /// menu can cover it for a while; it keeps its state). `rect` must lie inside the screen.
    pub fn place(&mut self, open: bool, shown: bool, rect: Rect) {
        if !open {
            self.close();
            return;
        }
        if !self.open {
            self.open = true;
            self.selected = 0;
            self.details_open = false;
            self.b_taken = false;
            self.loaded = false;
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
            self.reset_scroll();
            self.mark_all();
        }
        if !shown {
            self.dirty = Lines::new();
        }
    }

    /// Closed: nothing is kept.
    pub fn close(&mut self) {
        if self.shown {
            self.clear = Some(self.rect);
        }
        self.open = false;
        self.shown = false;
        self.dirty = Lines::new();
        self.loaded = false;
        self.cells = Vec::new();
        self.details = Vec::new();
    }

    /// The cheats of the running game. The selection stays where it is. Ignored while closed.
    pub fn set(&mut self, cells: Vec<Cell>, details: Vec<String>) {
        if !self.open {
            return;
        }
        self.cells = cells;
        self.details = details;
        self.loaded = true;
        self.selected = self.selected.min(self.cells.len().saturating_sub(1));
        self.reset_scroll();
        self.mark_all();
    }

    /// Which cells are on, by cell id, after a change.
    pub fn set_on(&mut self, on: &[bool]) {
        // GB-385: only the rows with a cell that changed are drawn again.
        let start = self.page_start();
        let mut rows = [false; 3];
        let mut selected = false;
        for (slot, cell) in self.cells.iter_mut().enumerate() {
            if let Some(on) = on.get(cell.id as usize).filter(|on| **on != cell.on) {
                cell.on = *on;
                selected |= slot == self.selected;
                if (start..start + PER_PAGE).contains(&slot) {
                    rows[(slot - start) / 3] = true;
                }
            }
        }
        if self.details_open {
            // "Activ" / "Inactiv" is on the top line; the grid is not shown.
            if selected {
                let top = self.top_line();
                self.mark(top.y, top.bottom());
            }
            return;
        }
        for row in (0..3).filter(|r| rows[*r]) {
            self.mark_row(row);
        }
    }

    /// A button event while the page may be shown; `None` is a button the page has no use for.
    /// Returns whether the event is passed on, and what it did.
    ///
    /// While shown the page takes every press. Releases of its own buttons stop here too, except
    /// B's when the page itself is to close: the in-game menu closes it on that release.
    pub fn button(&mut self, key: Option<Key>, pressed: bool, repeat: bool) -> (bool, Event) {
        if !self.shown {
            return (true, Event::None);
        }
        if !pressed {
            return match key {
                None => (true, Event::None),
                Some(Key::B) => (!core::mem::take(&mut self.b_taken), Event::None),
                Some(_) => (false, Event::None),
            };
        }
        let Some(key) = key else { return (false, Event::None) };
        (false, self.key(key, repeat))
    }

    fn key(&mut self, key: Key, repeat: bool) -> Event {
        if key == Key::B {
            if !repeat && self.details_open {
                self.details_open = false;
                self.b_taken = true;
                self.reset_scroll();
                self.mark_all();
            }
            return Event::None;
        }
        let count = self.cells.len();
        if count == 0 {
            return Event::None;
        }
        let selected = self.selected;
        let start = self.page_start();
        let end = (start + PER_PAGE).min(count);
        let last_page = (count - 1) - (count - 1) % PER_PAGE;
        let in_page = selected % PER_PAGE;
        let to = match key {
            Key::Y => {
                if !repeat {
                    self.details_open = !self.details_open;
                    self.reset_scroll();
                    self.mark_all();
                }
                return Event::None;
            }
            Key::A if repeat => return Event::None,
            Key::A => return Event::Activate(self.cells[selected].id),
            Key::X if repeat => return Event::None,
            Key::X => return Event::AllOff,
            Key::L if start > 0 => selected - PER_PAGE,
            Key::L => (count - 1).min(last_page + in_page),
            Key::R if end < count => (count - 1).min(selected + PER_PAGE),
            Key::R => in_page,
            Key::Up if selected >= start + 3 => selected - 3,
            Key::Down if selected + 3 < end => selected + 3,
            Key::Left if selected % 3 > 0 => selected - 1,
            Key::Right if selected % 3 < 2 && selected + 1 < end => selected + 1,
            _ => selected,
        };
        if to != selected {
            self.selected = to;
            self.reset_scroll();
            if self.details_open || to / PER_PAGE != selected / PER_PAGE {
                self.mark_all();
            } else {
                // GB-385: the same page: the top line (the description) and the rows of the two
                // cells, not the whole page (it was 160 lines for every step).
                let top = self.top_line();
                self.mark(top.y, top.bottom());
                self.mark_row(selected % PER_PAGE / 3);
                self.mark_row(to % PER_PAGE / 3);
            }
        }
        Event::None
    }

    /// True while the description on the top line does not fit: `tick` is then due.
    pub fn animating(&self) -> bool {
        self.shown && self.overflow() > 0
    }

    /// `elapsed_ms` more have passed: the description waits at the start, moves 1 px per
    /// `SCROLL_STEP_MS` to its end, waits, starts again. Only the top line is drawn again.
    pub fn tick(&mut self, elapsed_ms: u32) {
        let overflow = self.overflow();
        if !self.shown || overflow <= 0 {
            return;
        }
        let cycle = 2 * SCROLL_PAUSE_MS + overflow as u32 * SCROLL_STEP_MS;
        self.scroll_ms = (self.scroll_ms + elapsed_ms) % cycle;
        let scroll = (self.scroll_ms.saturating_sub(SCROLL_PAUSE_MS) / SCROLL_STEP_MS).min(overflow as u32) as i32;
        if scroll != self.scroll {
            self.scroll = scroll;
            let top = self.top_line();
            self.mark(top.y, top.bottom());
        }
    }

    fn reset_scroll(&mut self) {
        self.scroll_ms = 0;
        self.scroll = 0;
    }

    fn mark_all(&mut self) {
        if self.shown {
            self.dirty = Lines::new();
            self.dirty.add(self.rect.y, self.rect.bottom());
        }
    }

    fn mark(&mut self, top: i32, bottom: i32) {
        if self.shown {
            self.dirty.add(top, bottom);
        }
    }

    /// Row `row` (0..3) of the grid, with the lines above and below it.
    fn mark_row(&mut self, row: usize) {
        let grid = self.grid();
        let row = row as i32;
        self.mark(grid.y + third(row, grid.h), grid.y + third(row + 1, grid.h) + 1);
    }

    /// The page without its margins.
    fn area(&self) -> Rect {
        Rect::new(self.rect.x + 6, self.rect.y + 9, self.rect.w - 12, self.rect.h - 18)
    }

    fn grid(&self) -> Rect {
        let area = self.area();
        Rect::new(area.x, area.y + 20, area.w, area.h - 38)
    }

    /// The cell at `slot` (0..9) of the grid.
    fn cell_box(&self, slot: usize) -> Rect {
        let grid = self.grid();
        let (c, r) = (slot as i32 % 3, slot as i32 / 3);
        Rect::new(grid.x + third(c, grid.w), grid.y + third(r, grid.h), third(1, grid.w), third(1, grid.h))
    }

    /// The text of a cell inside its box.
    fn cell_inner(cell_box: Rect) -> Rect {
        Rect::new(cell_box.x + CELL_PAD, cell_box.y, cell_box.w - 2 * CELL_PAD, cell_box.h)
    }

    fn label(cell: &Cell) -> StackStr<96> {
        let mut label = StackStr::new();
        let _ = write!(label, "{}{}", if cell.on { '+' } else { '-' }, cell.text);
        label
    }

    /// The top line: the page number, then the description of the selected cell.
    fn top_line(&self) -> Rect {
        let area = self.area();
        Rect::new(area.x + 5, area.y + 4, area.w - 10, FONT10.line_height)
    }

    fn head(&self) -> StackStr<16> {
        let mut head = StackStr::new();
        let count = self.cells.len();
        let _ = if count == 0 {
            head.write_str("No cheats")
        } else if self.details_open {
            head.write_str(if self.cells[self.selected].on { "Activ" } else { "Inactiv" })
        } else if count > 999 {
            head.write_str("999+")
        } else {
            write!(head, "{}/{}", self.page_start() / PER_PAGE + 1, count.div_ceil(PER_PAGE))
        };
        head
    }

    /// The description of the selected cell, on the grid's top line.
    fn top_detail(&self) -> &str {
        let Some(cell) = self.cells.get(self.selected) else { return "" };
        self.details.get(cell.id as usize).map_or("", |s| s.as_str())
    }

    /// Where the description starts on the top line, and the width it has.
    fn top_detail_box(&self) -> Rect {
        let line = self.top_line();
        let x = line.x + FONT10.text_width(self.head().as_str()) + 8;
        Rect::new(x, line.y, (line.right() - x).max(0), line.h)
    }

    /// How far the description on the top line has to move to show its end (0: it fits).
    fn overflow(&self) -> i32 {
        if !self.loaded || self.details_open || self.cells.is_empty() {
            return 0;
        }
        (FONT10.text_width(self.top_detail()) - self.top_detail_box().w).max(0)
    }

    /// A line of text in `place`: whole if it fits (centered or not); else cut with "…", or moved
    /// left by `scroll` once that is under way.
    fn line<P: Copy>(span: &mut Span<P>, place: Rect, text: &str, centered: bool, scroll: i32, color: P, clip: Rect) {
        let font = &FONT10;
        let overflow = font.text_width(text) - place.w;
        if overflow > 0 && scroll > 0 {
            span.text(font, place.x - scroll.min(overflow), place.y, text, color, place.intersect(&clip));
        } else if centered {
            span.text_centered(font, place.x, place.w, place.y, text, color, clip);
        } else {
            let (start, cut) = font.fit(text, place.w);
            let end = span.text(font, place.x, place.y, start, color, clip);
            if cut {
                span.text(font, end, place.y, "…", color, clip);
            }
        }
    }

    /// An area to make transparent before the next frame (the page was there).
    pub fn take_clear(&mut self) -> Option<Rect> {
        self.clear.take()
    }

    /// The lines to paint before the next frame, end exclusive.
    pub fn take_dirty(&mut self) -> Lines {
        core::mem::take(&mut self.dirty)
    }

    /// Something waits to be drawn.
    pub fn pending(&self) -> bool {
        self.clear.is_some() || !self.dirty.is_empty()
    }

    /// Line `y` of the page: `px` are the columns of `rect()`.
    pub fn paint<P: Copy>(&self, y: i32, px: &mut [P], colors: &Colors<P>) {
        px.fill(colors.transparent);
        self.draw(&mut Span { y, x: self.rect.x, px }, colors);
    }

    /// Put the page over a piece of a line that something else has just drawn (`px[0]` is column `x`).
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

    fn page_start(&self) -> usize {
        self.selected - self.selected % PER_PAGE
    }

    fn draw<P: Copy>(&self, span: &mut Span<P>, colors: &Colors<P>) {
        if !self.loaded {
            return;
        }
        let font = &FONT10;
        let page = self.rect;
        let area = self.area();
        let count = self.cells.len();

        let top = self.top_line();
        span.text(font, top.x, top.y, self.head().as_str(), colors.text, page);

        if !self.details_open {
            if count > 0 {
                // The whole name of the selected cheat, as far as the line goes.
                Self::line(span, self.top_detail_box(), self.top_detail(), false, self.scroll, colors.text, page);
            }
            let grid = self.grid();
            span.frame(grid, colors.line);
            for k in 1..3 {
                span.fill(Rect::new(grid.x + third(k, grid.w), grid.y, 1, grid.h), colors.line);
                span.fill(Rect::new(grid.x, grid.y + third(k, grid.h), grid.w, 1), colors.line);
            }
            let start = self.page_start();
            for (slot, cell) in self.cells.iter().enumerate().skip(start).take(PER_PAGE) {
                let (c, r) = ((slot - start) as i32 % 3, (slot - start) as i32 / 3);
                let cell_box = self.cell_box(slot - start);
                let selected = slot == self.selected;
                if selected {
                    // 1 px inside the cell's lines; both edges are rounded, not the size.
                    let (right, bottom) = (grid.x + third(c + 1, grid.w) - 1, grid.y + third(r + 1, grid.h) - 1);
                    span.fill(Rect::new(cell_box.x + 1, cell_box.y + 1, right - cell_box.x - 1, bottom - cell_box.y - 1), colors.text);
                }
                if !cell_box.has_line(span.y) {
                    continue;
                }
                let label = Self::label(cell);
                let color = if selected { colors.inverse } else { colors.text };
                let clip = cell_box.intersect(&page);
                let inner = Self::cell_inner(cell_box);
                let (first, second) = cell_lines(label.as_str(), inner.w);
                let lines = if second.is_empty() { 1 } else { 2 };
                let top = cell_box.y + (cell_box.h - lines * font.line_height) / 2;
                span.text_centered(font, inner.x, inner.w, top, first, color, clip);
                if lines == 2 {
                    span.text_centered(font, inner.x, inner.w, top + font.line_height, second, color, clip);
                }
            }
        } else if count > 0 {
            let text_box = Rect::new(area.x + 5, area.y + 24, area.w - 10, area.h - 42);
            let id = self.cells[self.selected].id as usize;
            let mut rest = self.details.get(id).map_or("", |s| s.as_str());
            let lines = (text_box.h / font.line_height).max(1);
            for i in 0..lines {
                if rest.is_empty() {
                    break;
                }
                let top = text_box.y + i * font.line_height;
                let (line, after) = font.wrap(rest, text_box.w);
                if i == lines - 1 && !after.is_empty() {
                    // More text than lines: the last one ends in "…".
                    let (start, _) = font.fit(line, text_box.w - font.advance('…'));
                    let end = span.text(font, text_box.x, top, start, colors.text, page);
                    span.text(font, end, top, "…", colors.text, page);
                } else {
                    span.text(font, text_box.x, top, line, colors.text, page);
                }
                rest = after;
            }
        }

        let (hint, color) = if self.details_open {
            ("A On/Off  X All off  B Back", colors.text)
        } else {
            ("L/R  Y Info", colors.dim)
        };
        span.text(font, area.x + 5, area.bottom() - 13, hint, color, page);
    }
}

/// Up to four runs of lines to draw again, end exclusive, in no order; they do not touch.
/// A fifth run is joined with the last one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lines {
    runs: [(i32, i32); 4],
    count: usize,
}

impl Lines {
    pub const fn new() -> Self {
        Lines { runs: [(0, 0); 4], count: 0 }
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn as_slice(&self) -> &[(i32, i32)] {
        &self.runs[..self.count]
    }

    pub fn add(&mut self, mut top: i32, mut bottom: i32) {
        if top >= bottom {
            return;
        }
        // Take out every run it touches, grown by them.
        let mut kept = 0;
        for i in 0..self.count {
            let (a, b) = self.runs[i];
            if a <= bottom && top <= b {
                (top, bottom) = (top.min(a), bottom.max(b));
            } else {
                self.runs[kept] = (a, b);
                kept += 1;
            }
        }
        if kept == self.runs.len() {
            kept -= 1;
            let (a, b) = self.runs[kept];
            (top, bottom) = (top.min(a), bottom.max(b));
        }
        self.runs[kept] = (top, bottom);
        self.count = kept + 1;
    }
}

thread_local! {
    /// The UI runs on one thread; the page is reached from the line renderer, the button handler and
    /// the callbacks of the UI state.
    static PAGE: RefCell<CheatsPage> = const { RefCell::new(CheatsPage::new()) };
}

pub fn with<R>(f: impl FnOnce(&mut CheatsPage) -> R) -> R {
    PAGE.with(|page| f(&mut page.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(count: u16) -> CheatsPage {
        let mut p = CheatsPage::new();
        p.place(true, true, Rect::new(0, 0, 240, 160));
        p.set(
            (0..count).map(|i| Cell { id: i, text: format!("Cheat {i}"), on: i % 5 == 0 }).collect(),
            (0..count).map(|i| format!("Description of cheat {i}, long enough to take two lines of the page")).collect(),
        );
        p
    }

    fn press(p: &mut CheatsPage, key: Key) -> Event {
        p.button(Some(key), true, false).1
    }

    #[test]
    fn names_that_start_alike_differ_on_two_lines() {
        // The width of a cell's text at 240x160.
        let width = 228 / 3 - 2 * CELL_PAD;
        let billy = cell_lines("+Nunchuks For Billy", width);
        let jimmy = cell_lines("-Nunchuks (Jimmy Lee)", width);
        assert_eq!(billy, ("+Nunchuks For", "Billy"));
        assert_eq!(jimmy, ("-Nunchuks", "(Jimmy Lee)"));
        for line in [billy.0, billy.1, jimmy.0, jimmy.1] {
            assert!(FONT10.text_width(line) <= width, "{line}");
        }
        assert_eq!(cell_lines("+Lives", width), ("+Lives", ""));
    }

    #[test]
    fn a_step_draws_the_top_line_and_the_rows_of_the_two_cells() {
        let mut p = CheatsPage::new();
        p.place(true, true, Rect::new(0, 0, 240, 160));
        p.set(
            (0..12).map(|i| Cell { id: i, text: "Lives".into(), on: false }).collect(),
            (0..12).map(|_| "Infinite Lives".to_string()).collect(),
        );
        assert_eq!(p.take_dirty().as_slice(), [(0, 160)]);
        let (top, grid) = (p.top_line(), p.grid());
        let row = |r: i32| (grid.y + third(r, grid.h), grid.y + third(r + 1, grid.h) + 1);

        // In a row: that row. The selected cell's box lies inside what is drawn.
        press(&mut p, Key::Right);
        assert_eq!(p.take_dirty().as_slice(), [(top.y, top.bottom()), row(0)]);
        let cell = p.cell_box(1);
        assert!(row(0).0 <= cell.y && cell.bottom() <= row(0).1);
        // To the next row: the two rows share a line, so they are one run.
        press(&mut p, Key::Down);
        assert_eq!(p.take_dirty().as_slice(), [(top.y, top.bottom()), (row(0).0, row(1).1)]);
        press(&mut p, Key::Down);
        assert_eq!(p.take_dirty().as_slice(), [(top.y, top.bottom()), (row(1).0, row(2).1)]);
        // Nowhere to go: nothing.
        press(&mut p, Key::Down);
        assert!(p.take_dirty().is_empty());

        // A cell goes on: its row.
        let mut on = [false; 12];
        on[1] = true;
        p.set_on(&on);
        assert_eq!(p.take_dirty().as_slice(), [row(0)]);
        p.set_on(&on);
        assert!(p.take_dirty().is_empty());
        // A cell of another page: nothing here.
        on[10] = true;
        p.set_on(&on);
        assert!(p.take_dirty().is_empty());

        // Another page, or the details: all of it.
        press(&mut p, Key::R);
        assert_eq!(p.take_dirty().as_slice(), [(0, 160)]);
        press(&mut p, Key::Y);
        assert_eq!(p.take_dirty().as_slice(), [(0, 160)]);
        on[10] = false;
        p.set_on(&on);
        assert!(p.take_dirty().is_empty());
        on[11] = true;
        p.set_on(&on);
        assert_eq!(p.take_dirty().as_slice(), [(top.y, top.bottom())]);
    }

    #[test]
    fn lines_join_the_runs_that_touch_and_keep_at_most_four() {
        let mut l = Lines::new();
        l.add(5, 5);
        assert!(l.is_empty());
        l.add(10, 20);
        l.add(40, 50);
        l.add(20, 30);
        assert_eq!(l.as_slice(), [(40, 50), (10, 30)]);
        l.add(25, 45);
        assert_eq!(l.as_slice(), [(10, 50)]);
        for k in 1..5 {
            l.add(100 * k, 100 * k + 1);
        }
        assert_eq!(l.as_slice(), [(10, 50), (100, 101), (200, 201), (300, 401)]);
    }

    #[test]
    fn a_description_longer_than_the_top_line_scrolls_by_the_clock() {
        let long = "Start with nine lives and all the weapons of both players";
        let cell = |id, text: &str| Cell { id, text: text.into(), on: false };
        let mut p = CheatsPage::new();
        p.place(true, true, Rect::new(0, 0, 240, 160));
        // The long one is in the first row and in the last.
        p.set(
            (0..9).map(|i| cell(i, if i == 1 || i == 7 { long } else { "Lives" })).collect(),
            (0..9).map(|i| if i == 1 || i == 7 { long.to_string() } else { "Infinite Lives".to_string() }).collect(),
        );
        // What fits does not move.
        assert!(!p.animating());
        p.take_dirty();
        p.tick(5000);
        assert_eq!((p.scroll, p.take_dirty().is_empty()), (0, true));

        press(&mut p, Key::Right);
        assert!(p.animating());
        let overflow = p.overflow();
        assert!(overflow > 0);
        p.take_dirty();
        // It waits, then moves 1 px per step; only the top line is drawn again.
        p.tick(SCROLL_PAUSE_MS - 1);
        assert_eq!((p.scroll, p.take_dirty().is_empty()), (0, true));
        p.tick(SCROLL_STEP_MS + 1);
        assert_eq!(p.scroll, 1);
        let top = p.top_line();
        assert_eq!(p.take_dirty().as_slice(), [(top.y, top.bottom())]);
        // A late step catches up: the place follows the time, not the number of steps.
        p.tick(10 * SCROLL_STEP_MS);
        assert_eq!(p.scroll, 11);
        let after = |p: &mut CheatsPage, ms: u32, steps: u32| {
            (0..steps).for_each(|_| p.tick(ms / steps));
            p.scroll
        };
        // The same time gives the same place in the last row as in the first, in few steps or many.
        press(&mut p, Key::Left);
        press(&mut p, Key::Right);
        assert_eq!((p.selected, p.scroll), (1, 0));
        assert_eq!(after(&mut p, 3000, 75), 50);
        press(&mut p, Key::Down);
        press(&mut p, Key::Down);
        assert_eq!((p.selected, p.scroll), (7, 0));
        assert_eq!(after(&mut p, 3000, 10), 50);
        // To the end, a wait there, then from the start.
        press(&mut p, Key::Left);
        press(&mut p, Key::Right);
        p.tick(SCROLL_PAUSE_MS + overflow as u32 * SCROLL_STEP_MS);
        assert_eq!(p.scroll, overflow);
        p.tick(SCROLL_PAUSE_MS - 1);
        assert_eq!(p.scroll, overflow);
        p.tick(1);
        assert_eq!(p.scroll, 0);
        // The description page has nothing that moves.
        press(&mut p, Key::Y);
        assert!(!p.animating());
    }

    #[test]
    fn moves_inside_the_page() {
        let mut p = page(24);
        press(&mut p, Key::Up);
        press(&mut p, Key::Left);
        assert_eq!(p.selected, 0);
        press(&mut p, Key::Right);
        press(&mut p, Key::Right);
        press(&mut p, Key::Right);
        assert_eq!(p.selected, 2);
        press(&mut p, Key::Down);
        press(&mut p, Key::Down);
        press(&mut p, Key::Down);
        assert_eq!(p.selected, 8);
    }

    #[test]
    fn l_and_r_change_the_page_and_wrap() {
        let mut p = page(24);
        press(&mut p, Key::Right);
        press(&mut p, Key::R);
        assert_eq!(p.selected, 10);
        press(&mut p, Key::Down);
        press(&mut p, Key::Down);
        assert_eq!(p.selected, 16);
        // The last page has six cells: the same place does not exist there.
        press(&mut p, Key::R);
        assert_eq!(p.selected, 23);
        press(&mut p, Key::R);
        assert_eq!(p.selected, 5);
        press(&mut p, Key::L);
        assert_eq!(p.selected, 23);
        press(&mut p, Key::L);
        assert_eq!(p.selected, 14);
        // On the last page Down and Right stop at the last cell.
        let mut p = page(11);
        press(&mut p, Key::R);
        press(&mut p, Key::Right);
        press(&mut p, Key::Right);
        press(&mut p, Key::Down);
        assert_eq!(p.selected, 10);
    }

    #[test]
    fn a_and_x_tell_the_core() {
        let mut p = page(24);
        press(&mut p, Key::Right);
        assert_eq!(press(&mut p, Key::A), Event::Activate(1));
        assert_eq!(p.button(Some(Key::A), true, true).1, Event::None);
        assert_eq!(press(&mut p, Key::X), Event::AllOff);
        let mut p = page(0);
        assert_eq!(press(&mut p, Key::A), Event::None);
        assert_eq!(press(&mut p, Key::X), Event::None);
    }

    #[test]
    fn b_leaves_the_description_first() {
        let mut p = page(24);
        press(&mut p, Key::Y);
        assert!(p.details_open);
        // This press and its release stay here.
        assert_eq!(p.button(Some(Key::B), true, false).0, false);
        assert!(!p.details_open);
        assert_eq!(p.button(Some(Key::B), false, false).0, false);
        // The next release is for the menu, which closes the page.
        assert_eq!(p.button(Some(Key::B), true, false).0, false);
        assert_eq!(p.button(Some(Key::B), false, false).0, true);
        // Other buttons: the press stays here, the release goes on (Home closes the menu on it).
        assert_eq!(p.button(None, true, false).0, false);
        assert_eq!(p.button(None, false, false).0, true);
        assert_eq!(p.button(Some(Key::A), false, false).0, false);
    }

    #[test]
    fn hidden_or_closed_takes_nothing() {
        let mut p = page(24);
        p.place(true, false, Rect::new(0, 0, 240, 160));
        assert_eq!(p.take_clear(), Some(Rect::new(0, 0, 240, 160)));
        assert_eq!(p.button(Some(Key::A), true, false), (true, Event::None));
        p.place(true, true, Rect::new(0, 0, 240, 160));
        press(&mut p, Key::R);
        assert_eq!(p.selected, 9);
        p.place(false, false, Rect::new(0, 0, 0, 0));
        assert!(p.cells.is_empty() && p.details.is_empty());
        // Cells that arrive after the page was closed are not kept.
        p.set(vec![Cell { id: 0, text: "Late".into(), on: false }], vec![String::new()]);
        assert!(p.cells.is_empty());
        p.place(true, true, Rect::new(0, 0, 240, 160));
        assert_eq!(p.selected, 0);
    }

    #[test]
    fn draws_only_in_its_rectangle() {
        let colors = Colors { text: 1u8, dim: 2, line: 3, inverse: 4, transparent: 0 };
        for details in [false, true] {
            let mut p = CheatsPage::new();
            p.place(true, true, Rect::new(10, 20, 240, 160));
            p.set(
                (0..24).map(|i| Cell { id: i, text: "A cheat with a name that is too long".into(), on: true }).collect(),
                (0..24).map(|_| "word ".repeat(200)).collect(),
            );
            if details {
                press(&mut p, Key::Y);
            }
            let mut drawn = 0;
            for y in 0..220 {
                let mut line = [9u8; 300];
                p.compose(y, 0, &mut line, &colors);
                for (x, v) in line.iter().enumerate() {
                    let inside = p.rect.has_line(y) && (x as i32) >= 10 && (x as i32) < 250;
                    assert_eq!(*v != 9, inside, "pixel {x},{y}");
                    drawn += (*v != 9 && *v != 0) as u32;
                }
            }
            assert!(drawn > 500);
        }
    }
}
