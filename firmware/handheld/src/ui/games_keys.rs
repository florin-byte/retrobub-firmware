//! GB-435: the keys a text is typed with (GB-395 had them in the Games screen): A-Z and 0-9 in a
//! grid six wide, then the space and the key that deletes. Which keys can be pressed is the
//! owner's to say.

use super::draw::{Pixel, Rect, Span, FONT10, FONT12, FONT12B};
use super::games_index::SEARCH_KEYS;
use super::widgets::{self, Colors, LINE};
use super::look;

pub const SPACE: usize = 36;
pub const DELETE: usize = 37;
const COLUMNS: usize = 6;
const KEY_W: i32 = 13;
const KEY_H: i32 = 14;
/// The plate of the keys.
pub const W: i32 = COLUMNS as i32 * KEY_W + 8;
pub const H: i32 = 7 * KEY_H + 4;
/// The longest text.
pub const TEXT: usize = 16;

/// The character of a key (not of `DELETE`).
pub fn character(key: usize) -> char {
    SEARCH_KEYS[key] as char
}

/// The row and the column of a key; the space and the delete key share the last row.
fn place(key: usize) -> (usize, usize) {
    match key {
        SPACE => (6, 1),
        DELETE => (6, 4),
        _ => (key / COLUMNS, key % COLUMNS),
    }
}

fn at(row: usize, column: usize) -> usize {
    match row {
        6 if column < COLUMNS / 2 => SPACE,
        6 => DELETE,
        _ => row * COLUMNS + column,
    }
}

/// The nearest key that can be pressed in a direction from `key`.
pub fn next(key: usize, dx: i32, dy: i32, on: impl Fn(usize) -> bool) -> Option<usize> {
    let (row, column) = place(key);
    if dx != 0 {
        let mut c = column as i32 + dx;
        while (0..COLUMNS as i32).contains(&c) {
            let target = at(row, c as usize);
            if target != key && on(target) {
                return Some(target);
            }
            c += dx;
        }
        return None;
    }
    let mut r = row as i32 + dy;
    while (0..7).contains(&r) {
        let nearest = (0..COLUMNS)
            .map(|c| at(r as usize, c))
            .filter(|&key| on(key))
            .min_by_key(|&key| (place(key).1 as i32 - column as i32).abs());
        if nearest.is_some() {
            return nearest;
        }
        r += dy;
    }
    None
}

/// `key`, or the first key that can be pressed if that one cannot any more.
pub fn still(key: usize, on: impl Fn(usize) -> bool) -> usize {
    if on(key) { key } else { (0..=DELETE).find(|&k| on(k)).unwrap_or(DELETE) }
}

/// The keys on their plate, `selected` marked.
pub fn paint<P: Pixel>(span: &mut Span<P>, c: &Colors<P>, keys: Rect, selected: Option<usize>, on: impl Fn(usize) -> bool) {
    if !keys.has_line(span.y) {
        return;
    }
    if c.look.style().is_some() {
        widgets::panel(span, c, keys);
    } else {
        span.pill(keys, 8, c.surface);
    }
    for key in 0..=DELETE {
        let (row, column) = place(key);
        let cell = match key {
            SPACE => Rect::new(keys.x + 4, keys.y + 2 + 6 * KEY_H, 3 * KEY_W, KEY_H),
            DELETE => Rect::new(keys.x + 4 + 3 * KEY_W, keys.y + 2 + 6 * KEY_H, 3 * KEY_W, KEY_H),
            _ => Rect::new(keys.x + 4 + column as i32 * KEY_W, keys.y + 2 + row as i32 * KEY_H, KEY_W, KEY_H),
        };
        if !cell.has_line(span.y) {
            continue;
        }
        let (on, selected) = (on(key), selected == Some(key));
        if selected {
            if c.look.style().is_some() {
                widgets::row(span, c, cell, 4, keys);
            } else {
                span.pill(cell, 4, c.highlight);
            }
        }
        let fg = if selected { c.fg_highlight } else if on { c.fg_surface } else { c.text_dim };
        let mut label = [0u8; 4];
        let (font, text) = match key {
            SPACE => (&FONT10, "space"),
            DELETE => (&FONT10, "del"),
            _ => (if on { &FONT12B } else { &FONT12 }, character(key).encode_utf8(&mut label) as &str),
        };
        if let Some(style) = c.look.style().filter(|_| selected) {
            look::write(span, font, cell.x, cell.w, cell.y + (KEY_H - font.line_height) / 2, text, &style.row_ink, 1, cell);
        } else {
            span.text_middle(font, cell.x, cell.w, cell.y + (KEY_H - font.line_height) / 2, text, fg, cell);
        }
    }
}

/// The text typed so far, with a note at its right end.
pub fn paint_field<P: Pixel>(span: &mut Span<P>, c: &Colors<P>, field: Rect, text: &str, note: &str) {
    if !field.has_line(span.y) {
        return;
    }
    if c.look.style().is_some() {
        widgets::panel(span, c, field);
    } else {
        span.pill(field, LINE / 2, c.surface);
    }
    let top = field.y + (LINE - FONT12B.line_height) / 2;
    let end = span.text(&FONT12B, field.x + 8, top, text, c.fg_surface, field);
    span.fill(Rect::new(end + 1, field.y + 3, 2, LINE - 6), c.look.style().map_or(c.highlight, |s| look::rgb(s.panel_ink.text)));
    let top = field.y + (LINE - FONT10.line_height) / 2;
    span.text_right(&FONT10, field.x, field.w - 8, top, note, c.text_secondary, field);
}
