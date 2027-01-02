//! GB-327: the Settings screen, held and drawn by the firmware.
//!
//! In Slint it was a list with a model row and a handful of elements per setting (42 KB for a page
//! of sixteen), and a popup window for the choices of a list (16 KB more). Here the screen is this
//! struct: the rows of the page, the selected one, the date being changed, the open list of choices.
//! It takes the buttons, says what the firmware has to do (`Action`), and draws itself one screen
//! line at a time, under what lies over it (the status bar, the power menu,
//! notifications). The values and what a change does stay in `state/settings.rs`.
//!
//! It has no hardware in it, so all of it runs in the tests on the PC. It looks and
//! moves as the Slint screen did; the harness compares the two pixel by pixel.

use core::cell::RefCell;
use core::fmt::Write;
use std::borrow::Cow;

use super::draw::{Pixel, Rect, Span, StackStr, FONT12};
use super::game_screen::Key;
use super::list::{thumb, List};
use super::look;
use super::widgets::{self, Colors, BTN_A, BTN_B, GAP, HINT, STATUS};

const ROW: i32 = 20;
/// A row of the list of choices, and the widest that list is.
const CHOICE_ROW: i32 = 18;
const CHOICE_WIDTH: i32 = 112;

const ARROW: [u16; 8] = [0x00C0, 0x00F0, 0x00FC, 0xFFFF, 0xFFFF, 0x00FC, 0x00F0, 0x00C0];
const CARET: [u8; 8] = [0x80, 0xC0, 0xE0, 0xF0, 0xF0, 0xE0, 0xC0, 0x80];

/// A date and a time of day, as the "Date and time" row shows and changes them.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct DateTime {
    pub year: i32,
    pub month: i32,
    pub day: i32,
    pub hour: i32,
    pub min: i32,
}

pub fn days_in_month(year: i32, month: i32) -> i32 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        _ => 31,
    }
}

impl DateTime {
    pub fn valid(&self) -> bool {
        (-9999..=9999).contains(&self.year)
            && (1..=12).contains(&self.month)
            && (1..=days_in_month(self.year, self.month)).contains(&self.day)
            && (0..24).contains(&self.hour)
            && (0..60).contains(&self.min)
    }

    /// One part (0 year, 1 month, 2 day, 3 hour, 4 minute) moved by `delta`, the others kept: the
    /// year stays within 2000..=2100, the others go round, and the day stays inside its month.
    pub fn step(self, part: usize, delta: i32) -> DateTime {
        if !self.valid() {
            return self;
        }
        let mut d = self;
        d.year = (d.year + if part == 0 { delta } else { 0 }).clamp(2000, 2100);
        match part {
            1 => d.month = (d.month - 1 + delta).rem_euclid(12) + 1,
            3 => d.hour = (d.hour + delta).rem_euclid(24),
            4 => d.min = (d.min + delta).rem_euclid(60),
            _ => {}
        }
        let max = days_in_month(d.year, d.month);
        d.day = if part == 2 { (self.day + delta - 1).rem_euclid(max) + 1 } else { self.day.min(max) };
        d
    }
}


/// The choices of a list: those of the firmware's pages are constants, those read from the
/// console (the consoles the wireless link knows) are not.
#[derive(Clone)]
pub enum Choices {
    Fixed(&'static [&'static str]),
    Read(Vec<String>),
}

impl Choices {
    pub fn len(&self) -> usize {
        match self {
            Choices::Fixed(list) => list.len(),
            Choices::Read(list) => list.len(),
        }
    }

    pub fn get(&self, index: usize) -> Option<&str> {
        match self {
            Choices::Fixed(list) => list.get(index).copied(),
            Choices::Read(list) => list.get(index).map(String::as_str),
        }
    }
}

#[derive(Clone)]
pub enum Kind {
    /// Opens another page or another screen.
    Subpage,
    Checkbox(bool),
    /// The chosen one of the choices (a value outside them shows nothing).
    List(Choices, i32),
    Date(DateTime),
    /// A line of information: nothing to enter or change.
    Info,
}

#[derive(Clone)]
pub struct Row {
    pub name: Cow<'static, str>,
    pub kind: Kind,
}

/// What the firmware has to do after a button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// A on a subpage row.
    Open(usize),
    /// A on a checkbox: its new value.
    Check(usize, bool),
    /// A choice of a list was taken.
    Choose(usize, i32),
    /// The date of a row was changed and confirmed.
    SetDate(usize, DateTime),
    /// B: the page above, or the main menu from the first page.
    Back,
    /// Home: the main menu.
    MainMenu,
}

/// The open list of choices of the selected row.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Choice {
    current: usize,
    /// The first choice shown.
    scroll: usize,
    /// B was pressed here: its release closes the list.
    closing: bool,
}

pub struct SettingsScreen {
    active: bool,
    screen: Rect,
    rows: Vec<Row>,
    list: List,
    /// The date of the selected row while it is changed: the part that has the buttons (0 year ..
    /// 4 minute) and the date as it is now.
    editing: Option<(usize, DateTime)>,
    choice: Option<Choice>,
    time_24h: bool,
    /// Screen lines to draw again, end exclusive.
    dirty: Option<(i32, i32)>,
}

impl SettingsScreen {
    pub const fn new() -> Self {
        SettingsScreen {
            active: false,
            screen: Rect::new(0, 0, 0, 0),
            rows: Vec::new(),
            list: List::new(false),
            editing: None,
            choice: None,
            time_24h: false,
            dirty: None,
        }
    }

    // ---- what the firmware tells the screen ----

    /// The Settings screen is the one shown, or not any more. Its page is given apart
    /// (`set_rows`), also before it is shown.
    pub fn set_active(&mut self, active: bool, screen: Rect) {
        if active == self.active && (!active || screen == self.screen) {
            return;
        }
        let left = self.active && !active;
        self.active = active;
        self.screen = screen;
        if left {
            // Nothing of the page is kept while another screen is shown.
            self.rows = Vec::new();
            self.list.reset(0, None, ROW, 0);
            self.editing = None;
            self.choice = None;
            self.dirty = None;
            return;
        }
        self.list.resize(ROW, self.view().h);
        self.mark_all();
    }

    pub fn active(&self) -> bool {
        self.active
    }

    /// The rows of a page. `selected`: the row to select on a new page; None when the page is the
    /// same and only its values were read again.
    pub fn set_rows(&mut self, rows: Vec<Row>, selected: Option<usize>) {
        self.rows = rows;
        let visible = self.view().h;
        match selected {
            Some(selected) => self.list.reset(self.rows.len(), Some(selected), ROW, visible),
            None => {
                let current = self.list.current();
                let scroll = self.list.scroll();
                self.list.reset(self.rows.len(), current, ROW, visible);
                self.list.set_scroll(scroll, ROW, visible);
            }
        }
        self.editing = None;
        self.choice = None;
        self.mark_all();
    }

    pub fn row(&self, index: usize) -> Option<&Row> {
        self.rows.get(index)
    }

    pub fn current(&self) -> Option<usize> {
        self.list.current()
    }

    /// The clock shows 24 hours, or 12 with AM and PM.
    pub fn set_time_24h(&mut self, time_24h: bool) {
        if self.time_24h != time_24h {
            self.time_24h = time_24h;
            self.mark_all();
        }
    }

    /// The power menu opens: the list of choices closes without a choice.
    pub fn close_choice(&mut self) {
        if self.choice.take().is_some() {
            self.mark_all();
        }
    }

    pub fn choice_open(&self) -> bool {
        self.choice.is_some()
    }

    pub fn editing(&self) -> Option<(usize, DateTime)> {
        self.editing
    }

    // ---- buttons ----

    /// A button was pressed (`repeat`: it is held) or released.
    pub fn button(&mut self, key: Key, pressed: bool, repeat: bool) -> Option<Action> {
        if !self.active {
            return None;
        }
        if self.choice.is_some() {
            return self.choice_button(key, pressed, repeat);
        }
        if !pressed {
            return (key == Key::Home).then_some(Action::MainMenu);
        }
        let Some(current) = self.list.current() else {
            return (key == Key::B).then_some(Action::Back);
        };
        if let Some((part, date)) = self.editing {
            match key {
                Key::Left | Key::Right => {
                    let to = if key == Key::Right { (part + 1).min(4) } else { part.saturating_sub(1) };
                    self.editing = Some((to, date));
                }
                Key::Up | Key::Down => {
                    self.editing = Some((part, date.step(part, if key == Key::Up { 1 } else { -1 })));
                }
                Key::A if !repeat => {
                    self.editing = None;
                    self.mark_row(current);
                    return Some(Action::SetDate(current, date));
                }
                Key::B if !repeat => self.editing = None,
                // As the Slint screen: B still held after it left the date goes a page back.
                Key::B => return Some(Action::Back),
                _ => return None,
            }
            if self.editing != Some((part, date)) {
                self.mark_row(current);
            }
            return None;
        }
        let visible = self.view().h;
        let before = self.list;
        match key {
            Key::Up => self.list.up(ROW, visible),
            Key::Down => self.list.down(ROW, visible),
            Key::A if !repeat => return self.activate(current),
            Key::B => return Some(Action::Back),
            _ => {}
        }
        self.list_moved(before);
        None
    }

    fn activate(&mut self, current: usize) -> Option<Action> {
        match &self.rows.get(current)?.kind {
            Kind::Subpage => Some(Action::Open(current)),
            Kind::Checkbox(on) => Some(Action::Check(current, !on)),
            Kind::Date(date) => {
                self.editing = Some((0, *date));
                self.mark_row(current);
                None
            }
            Kind::List(choices, value) => {
                let count = choices.len();
                if count > 0 {
                    let at = (*value).clamp(0, count as i32 - 1) as usize;
                    let visible = self.choice_rows(count);
                    // The chosen one in the middle, as far as the ends of the list allow.
                    let scroll = at.saturating_sub(visible / 2).min(count - visible);
                    self.choice = Some(Choice { current: at, scroll, closing: false });
                    self.mark_choice();
                }
                None
            }
            Kind::Info => None,
        }
    }

    fn choice_button(&mut self, key: Key, pressed: bool, repeat: bool) -> Option<Action> {
        let row = self.list.current()?;
        let count = match self.rows.get(row).map(|r| &r.kind) {
            Some(Kind::List(choices, _)) => choices.len(),
            _ => 0,
        };
        let mut choice = self.choice?;
        if count == 0 {
            self.close_choice();
            return None;
        }
        if !pressed {
            if key == Key::B && choice.closing {
                self.close_choice();
            }
            return None;
        }
        match key {
            Key::Up | Key::Down => {
                let visible = self.choice_rows(count);
                choice.current = (choice.current + if key == Key::Down { 1 } else { count - 1 }) % count;
                if choice.current < choice.scroll {
                    choice.scroll = choice.current;
                } else if choice.current >= choice.scroll + visible {
                    choice.scroll = choice.current + 1 - visible;
                }
                self.choice = Some(choice);
                self.mark_choice();
            }
            Key::A if !repeat => {
                self.close_choice();
                return Some(Action::Choose(row, choice.current as i32));
            }
            Key::B if !repeat => {
                choice.closing = true;
                self.choice = Some(choice);
            }
            _ => {}
        }
        None
    }

    // ---- redrawing ----

    fn mark(&mut self, top: i32, bottom: i32) {
        if !self.active {
            return;
        }
        self.dirty = Some(match self.dirty {
            Some((a, b)) => (a.min(top), b.max(bottom)),
            None => (top, bottom),
        });
    }

    fn mark_all(&mut self) {
        self.mark(0, self.screen.h);
    }

    fn mark_row(&mut self, index: usize) {
        let view = self.view();
        let y = view.y - self.list.scroll() + index as i32 * ROW;
        self.mark(y.max(view.y), (y + ROW).min(view.bottom()));
    }

    fn mark_choice(&mut self) {
        if let Some(card) = self.choice_card() {
            self.mark(card.y, card.bottom());
        }
    }

    /// The list after a button: the rows that changed, or all of it when it scrolled.
    fn list_moved(&mut self, before: List) {
        if before == self.list {
            return;
        }
        if before.scroll() != self.list.scroll() {
            let container = self.container();
            self.mark(container.y, container.bottom());
            return;
        }
        for current in [before.current(), self.list.current()].into_iter().flatten() {
            self.mark_row(current);
        }
    }

    /// The lines to have drawn again, end exclusive.
    pub fn take_dirty(&mut self) -> Option<(i32, i32)> {
        self.dirty.take().filter(|_| self.active)
    }

    // ---- where things are ----

    /// The framed box of the list, above the button hints.
    fn container(&self) -> Rect {
        let area = widgets::area(self.screen);
        Rect::new(area.x, area.y, area.w, area.h - GAP - HINT)
    }

    /// The rows' window inside the box; the scrollbar is to its right.
    fn view(&self) -> Rect {
        let c = self.container();
        Rect::new(c.x + 2, c.y + 2, c.w - 8, c.h - 4)
    }

    /// How many choices are shown at once of `count`.
    fn choice_rows(&self, count: usize) -> usize {
        let most = ((self.container().h - 4) / CHOICE_ROW).max(1) as usize;
        most.min(count.max(1))
    }

    /// The box of the open list of choices and whether it has a scrollbar: at the right, beside its
    /// row, as far as the list's box allows.
    fn choice_card(&self) -> Option<Rect> {
        self.choice?;
        let row = self.list.current()?;
        let Kind::List(choices, _) = &self.rows.get(row)?.kind else { return None };
        let container = self.container();
        let w = CHOICE_WIDTH.min(container.w - 8).max(0);
        let h = self.choice_rows(choices.len()) as i32 * CHOICE_ROW + 4;
        let anchor = 2 + row as i32 * ROW - self.list.scroll();
        let y = anchor.clamp(0, (container.h - h).max(0));
        Some(Rect::new(container.right() - w - 4, container.y + y, w, h))
    }

    // ---- drawing ----

    /// Columns `x ..` of screen line `y`, as the screen has them.
    pub fn paint<P: Pixel>(&self, y: i32, x: i32, px: &mut [P], c: &Colors<P>) {
        widgets::clear(px, c);
        if !self.active || y < STATUS {
            return;
        }
        let span = &mut Span { y, x, px };
        let view = self.view();
        widgets::list_frame(span, c, self.container(), view, &self.list, ROW);
        if view.has_line(y) {
            let index = ((y - view.y + self.list.scroll()) / ROW) as usize;
            if let Some(row) = self.rows.get(index) {
                self.draw_row(span, c, index, row);
            }
        }
        widgets::hints(span, c, self.screen, &[(&BTN_B, "Back"), (&BTN_A, "Select")]);
        self.draw_choice(span, c);
    }

    fn draw_row<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>, index: usize, row: &Row) {
        let view = self.view();
        let top = view.y - self.list.scroll() + index as i32 * ROW;
        let focused = self.list.current() == Some(index);
        let editing = self.editing.filter(|_| focused);
        if editing.is_some() {
            span.frame(Rect::new(view.x, top, view.w, ROW), c.border);
        }
        let ink = c.look.style().filter(|_| focused).map(|s| &s.row_ink);
        let fg = ink.map_or(if focused { c.fg_highlight } else { c.fg }, |i| look::rgb(i.text));
        let right = view.right() - 4;
        let left = view.x + if c.look.style().is_some() { 6 } else { 2 };
        if c.look.style().is_some() {
            let end = match &row.kind {
                Kind::Checkbox(_) => right - (ROW - 4) - 4,
                Kind::Subpage => right - 20,
                Kind::List(choices, value) => {
                    let text = usize::try_from(*value).ok().and_then(|i| choices.get(i)).unwrap_or("");
                    right - FONT12.text_width(text) - 6
                }
                _ => right,
            };
            if let Some(ink) = ink {
                look::write(span, &FONT12, left, end - left, top + 2, &row.name, ink, 0, view);
            } else {
                span.text_fit(&FONT12, left, end - left, top + 2, &row.name, fg, view);
            }
        } else {
            // The name has all the row; what is at the right is drawn over it.
            span.text(&FONT12, left, top + 2, &row.name, fg, view);
        }
        match &row.kind {
            Kind::Info => {}
            Kind::Subpage => span.bitmap16(right - 16, top + 6, 16, &ARROW, if focused && c.look.style().is_some() { fg } else { c.text_secondary }, view),
            Kind::Checkbox(on) => {
                let size = ROW - 4;
                let rect = Rect::new(right - size, top + 2, size, size);
                widgets::overlay(span, c, rect);
                if *on {
                    span.fill(rect.inset(if c.look.style().is_some() { 4 } else { 2 }), c.look.style().map_or(c.text_dim, |s| look::rgb(s.thumb)));
                }
            }
            Kind::List(choices, value) => {
                let text = usize::try_from(*value).ok().and_then(|i| choices.get(i)).unwrap_or("");
                let width = FONT12.text_width(text);
                if let Some(ink) = ink {
                    look::write(span, &FONT12, right - width, width, top + 2, text, ink, 0, view);
                } else {
                    span.text(&FONT12, right - width, top + 2, text, fg, view);
                }
            }
            Kind::Date(date) => {
                let (date, part) = match editing {
                    Some((part, date)) => (date, Some(part)),
                    None => (*date, None),
                };
                self.draw_date(span, c, right, top + 2, date, part, focused);
            }
        }
    }

    /// A date and time ending at `right`. `part`: the part being changed.
    fn draw_date<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>, right: i32, top: i32, date: DateTime, part: Option<usize>, focused: bool) {
        let view = self.view();
        let hour = if self.time_24h {
            date.hour
        } else if date.hour > 12 {
            date.hour - 12
        } else if date.hour == 0 {
            12
        } else {
            date.hour
        };
        // (text, the part it belongs to, the space before it)
        let mut pieces: [(StackStr<12>, Option<usize>, i32); 10] = core::array::from_fn(|_| (StackStr::new(), None, 0));
        let number = |value: i32, pad: Option<char>| {
            let mut text = StackStr::<12>::new();
            if let (Some(pad), true) = (pad, value < 10) {
                let _ = text.write_char(pad);
            }
            let _ = write!(text, "{value}");
            text
        };
        let word = |word: &str| {
            let mut text = StackStr::<12>::new();
            let _ = text.write_str(word);
            text
        };
        pieces[0] = (number(date.year, None), Some(0), 0);
        pieces[1] = (word("-"), None, 0);
        pieces[2] = (number(date.month, Some(' ')), Some(1), 0);
        pieces[3] = (word("-"), None, 0);
        pieces[4] = (number(date.day, Some(' ')), Some(2), 0);
        pieces[5] = (number(hour, Some(if self.time_24h { '0' } else { ' ' })), Some(3), 8);
        pieces[6] = (word(":"), None, 0);
        pieces[7] = (number(date.min, Some('0')), Some(4), 0);
        let count = if self.time_24h {
            8
        } else {
            pieces[8] = (word(if date.hour >= 12 { "PM" } else { "AM" }), None, 0);
            9
        };
        let pieces = &pieces[..count];
        let width: i32 = pieces.iter().map(|(text, _, space)| space + FONT12.text_width(text.as_str())).sum();
        let mut x = right - width;
        for (text, of, space) in pieces {
            x += space;
            let bright = part.is_none() || (of.is_some() && *of == part);
            if let Some(style) = c.look.style() {
                let w = FONT12.text_width(text.as_str());
                if part.is_some() && bright {
                    let r = Rect::new(x - 1, top, w + 2, FONT12.line_height);
                    look::draw(span, r, &look::Paint { alpha: 255, shadow: None, ..style.panel });
                }
                let ink = if !focused || (part.is_some() && bright) { &style.panel_ink } else { &style.row_ink };
                look::write(span, &FONT12, x, w, top, text.as_str(), ink, 0, view);
                x += w;
            } else {
                x = span.text(&FONT12, x, top, text.as_str(), if bright { c.text } else { c.text_dim }, view);
            }
        }
    }

    fn draw_choice<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let (Some(choice), Some(card)) = (self.choice, self.choice_card()) else { return };
        if !card.has_line(span.y) {
            return;
        }
        let Some(Kind::List(choices, _)) = self.list.current().and_then(|i| self.rows.get(i)).map(|r| &r.kind) else {
            return;
        };
        let count = choices.len();
        let visible = self.choice_rows(count);
        let scrollbar = count > visible;
        widgets::overlay(span, c, card);
        let inner = Rect::new(card.x + 2, card.y + 2, card.w - if scrollbar { 8 } else { 4 }, card.h - 4);
        if scrollbar {
            let (top, bottom) =
                thumb(choice.scroll as f32 / count as f32, visible as f32 / count as f32, inner.h);
            span.fill(Rect::new(card.right() - 4, inner.y + top, 2, bottom - top), c.border);
        }
        if !inner.has_line(span.y) {
            return;
        }
        let line = ((span.y - inner.y) / CHOICE_ROW) as usize;
        let index = choice.scroll + line;
        let top = inner.y + line as i32 * CHOICE_ROW;
        if index == choice.current {
            span.bitmap(inner.x + 2, top + (CHOICE_ROW - 8) / 2, 4, &CARET, c.icon, inner);
        }
        if let Some(text) = choices.get(index) {
            span.text_fit(&FONT12, inner.x + 11, inner.w - 13, top + 1, text, c.fg_surface, inner);
        }
    }
}

thread_local! {
    /// The UI runs on one thread; the screen is reached from the line renderer and the buttons.
    static SCREEN: RefCell<SettingsScreen> = const { RefCell::new(SettingsScreen::new()) };
}

pub fn with<R>(f: impl FnOnce(&mut SettingsScreen) -> R) -> R {
    SCREEN.with(|screen| f(&mut screen.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dt(year: i32, month: i32, day: i32, hour: i32, min: i32) -> DateTime {
        DateTime { year, month, day, hour, min }
    }

    #[test]
    fn a_part_goes_round_and_the_day_stays_in_its_month() {
        assert_eq!(dt(2026, 12, 9, 17, 5).step(1, 1), dt(2026, 1, 9, 17, 5));
        assert_eq!(dt(2026, 1, 31, 0, 0).step(1, 1), dt(2026, 2, 28, 0, 0));
        assert_eq!(dt(2024, 1, 31, 0, 0).step(1, 1), dt(2024, 2, 29, 0, 0));
        assert_eq!(dt(2024, 2, 29, 0, 0).step(0, 1), dt(2025, 2, 28, 0, 0));
        assert_eq!(dt(2024, 2, 29, 0, 0).step(2, 1), dt(2024, 2, 1, 0, 0));
        assert_eq!(dt(2026, 3, 1, 0, 0).step(2, -1), dt(2026, 3, 31, 0, 0));
        assert_eq!(dt(2026, 3, 1, 0, 0).step(3, -1), dt(2026, 3, 1, 23, 0));
        assert_eq!(dt(2026, 3, 1, 23, 59).step(4, 1), dt(2026, 3, 1, 23, 0));
        assert_eq!(dt(2100, 3, 1, 0, 0).step(0, 1), dt(2100, 3, 1, 0, 0));
        assert_eq!(dt(2000, 3, 1, 0, 0).step(0, -1), dt(2000, 3, 1, 0, 0));
        // A year outside the range comes into it with any change.
        assert_eq!(dt(1999, 3, 1, 0, 0).step(4, 1), dt(2000, 3, 1, 0, 1));
        // Not a date: left as it is.
        assert_eq!(dt(0, 0, 0, 0, 0).step(2, 1), dt(0, 0, 0, 0, 0));
    }

    fn page() -> Vec<Row> {
        let row = |name: &'static str, kind: Kind| Row { name: Cow::Borrowed(name), kind };
        vec![
            row("Info", Kind::Info),
            row("Sub", Kind::Subpage),
            row("Check", Kind::Checkbox(true)),
            row("List", Kind::List(Choices::Fixed(&["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"]), 7)),
            row("Date", Kind::Date(dt(2026, 12, 9, 17, 5))),
            row("None", Kind::List(Choices::Fixed(&[]), 0)),
            row("Lost", Kind::List(Choices::Read(vec!["x".into(), "y".into()]), 9)),
        ]
    }

    fn shown() -> SettingsScreen {
        let mut s = SettingsScreen::new();
        s.set_rows(page(), Some(0));
        s.set_active(true, Rect::new(0, 0, 240, 160));
        s.take_dirty();
        s
    }

    fn press(s: &mut SettingsScreen, keys: &[Key]) -> Option<Action> {
        let mut last = None;
        for key in keys {
            last = s.button(*key, true, false);
            assert_eq!(s.button(*key, false, false), None);
        }
        last
    }

    #[test]
    fn each_kind_of_row_answers_a() {
        let mut s = shown();
        assert_eq!(press(&mut s, &[Key::A]), None);
        assert_eq!(press(&mut s, &[Key::Down, Key::A]), Some(Action::Open(1)));
        assert_eq!(press(&mut s, &[Key::Down, Key::A]), Some(Action::Check(2, false)));
        assert_eq!(press(&mut s, &[Key::Down, Key::A]), None);
        assert!(s.choice_open());
        s.close_choice();
        assert_eq!(press(&mut s, &[Key::Down, Key::A]), None);
        assert_eq!(s.editing(), Some((0, dt(2026, 12, 9, 17, 5))));
        press(&mut s, &[Key::B]);
        // A list without choices does not open.
        assert_eq!(press(&mut s, &[Key::Down, Key::A]), None);
        assert!(!s.choice_open());
        // A held A does nothing.
        assert_eq!(s.button(Key::A, true, true), None);
    }

    #[test]
    fn the_list_stops_at_its_ends() {
        let mut s = shown();
        press(&mut s, &[Key::Up]);
        assert_eq!(s.current(), Some(0));
        press(&mut s, &[Key::Down; 12]);
        assert_eq!(s.current(), Some(6));
    }

    #[test]
    fn b_goes_back_and_home_leaves_on_release() {
        let mut s = shown();
        assert_eq!(s.button(Key::B, true, false), Some(Action::Back));
        assert_eq!(s.button(Key::B, true, true), Some(Action::Back));
        assert_eq!(s.button(Key::Home, true, false), None);
        assert_eq!(s.button(Key::Home, false, false), Some(Action::MainMenu));
        // Not shown: no buttons.
        s.set_active(false, Rect::new(0, 0, 240, 160));
        assert_eq!(s.button(Key::B, true, false), None);
        assert!(s.row(0).is_none());
    }

    #[test]
    fn the_date_is_changed_part_by_part() {
        let mut s = shown();
        press(&mut s, &[Key::Down, Key::Down, Key::Down, Key::Down, Key::A]);
        // Left of the year and right of the minute there is nothing.
        press(&mut s, &[Key::Left]);
        assert_eq!(s.editing().unwrap().0, 0);
        press(&mut s, &[Key::Right, Key::Up, Key::Right, Key::Down, Key::Down]);
        assert_eq!(s.editing(), Some((2, dt(2026, 1, 7, 17, 5))));
        press(&mut s, &[Key::Right; 5]);
        assert_eq!(s.editing().unwrap().0, 4);
        // Up and down do not leave the row.
        assert_eq!(s.current(), Some(4));
        assert_eq!(press(&mut s, &[Key::A]), Some(Action::SetDate(4, dt(2026, 1, 7, 17, 5))));
        assert_eq!(s.editing(), None);
        // B leaves the date as it was.
        press(&mut s, &[Key::A, Key::Up]);
        assert_eq!(s.button(Key::B, true, false), None);
        assert_eq!(s.editing(), None);
        assert!(matches!(s.row(4).unwrap().kind, Kind::Date(d) if d == dt(2026, 12, 9, 17, 5)));
        // Home leaves the screen also from a date.
        press(&mut s, &[Key::A]);
        assert_eq!(s.button(Key::Home, false, false), Some(Action::MainMenu));
    }

    #[test]
    fn the_choices_open_on_the_value_and_go_round() {
        let mut s = shown();
        press(&mut s, &[Key::Down, Key::Down, Key::Down, Key::A]);
        // 240 x 160: six choices at once; the value in the middle as far as the end allows.
        assert_eq!(s.choice, Some(Choice { current: 7, scroll: 4, closing: false }));
        press(&mut s, &[Key::Up, Key::Up, Key::Up]);
        assert_eq!(s.choice.unwrap(), Choice { current: 4, scroll: 4, closing: false });
        press(&mut s, &[Key::Up]);
        assert_eq!(s.choice.unwrap(), Choice { current: 3, scroll: 3, closing: false });
        press(&mut s, &[Key::Up, Key::Up, Key::Up, Key::Up]);
        assert_eq!(s.choice.unwrap(), Choice { current: 9, scroll: 4, closing: false });
        press(&mut s, &[Key::Down]);
        assert_eq!(s.choice.unwrap(), Choice { current: 0, scroll: 0, closing: false });
        // The list behind does not move, and B and Home do not leave the screen.
        assert_eq!(s.current(), Some(3));
        assert_eq!(s.button(Key::Home, false, false), None);
        assert_eq!(press(&mut s, &[Key::Down, Key::A]), Some(Action::Choose(3, 1)));
        assert!(!s.choice_open());
    }

    #[test]
    fn b_closes_the_choices_on_release() {
        let mut s = shown();
        press(&mut s, &[Key::Down, Key::Down, Key::Down, Key::A]);
        assert_eq!(s.button(Key::B, true, false), None);
        assert!(s.choice_open());
        assert_eq!(s.button(Key::B, false, false), None);
        assert!(!s.choice_open());
        // A value outside the choices opens on the nearest one.
        press(&mut s, &[Key::Down, Key::Down, Key::Down, Key::A]);
        assert_eq!(s.choice.unwrap().current, 1);
        // The power menu closes the list.
        s.close_choice();
        assert!(!s.choice_open());
    }

    #[test]
    fn values_read_again_keep_the_place() {
        let mut s = shown();
        press(&mut s, &[Key::Down; 6]);
        let scroll = s.list.scroll();
        assert!(scroll > 0);
        s.set_rows(page(), None);
        assert_eq!((s.current(), s.list.scroll()), (Some(6), scroll));
        // A new page starts on the row it is given.
        s.set_rows(page(), Some(1));
        assert_eq!((s.current(), s.list.scroll()), (Some(1), 0));
        // An empty page: only B and Home.
        s.set_rows(Vec::new(), Some(0));
        assert_eq!(s.current(), None);
        assert_eq!(press(&mut s, &[Key::Down, Key::A]), None);
        assert_eq!(s.button(Key::B, true, false), Some(Action::Back));
    }

    #[test]
    fn a_button_marks_only_what_it_changes() {
        let mut s = shown();
        press(&mut s, &[Key::Down]);
        let view = s.view();
        assert_eq!(s.take_dirty(), Some((view.y, view.y + 2 * ROW)));
        press(&mut s, &[Key::Down, Key::Down, Key::Down, Key::A]);
        s.take_dirty();
        press(&mut s, &[Key::Right]);
        assert_eq!(s.take_dirty(), Some((view.y + 4 * ROW, view.y + 5 * ROW)));
        // Nothing changed: nothing to draw.
        press(&mut s, &[Key::X]);
        assert_eq!(s.take_dirty(), None);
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
            let mut s = shown();
            s.set_active(true, Rect::new(0, 0, w, h));
            for keys in [&[][..], &[Key::Down, Key::Down, Key::Down, Key::A], &[Key::B, Key::Down, Key::A]] {
                press(&mut s, keys);
                let mut line = vec![0u8; w as usize];
                for y in 0..h {
                    s.paint(y, 0, &mut line, &colors);
                }
            }
        }
    }
}
