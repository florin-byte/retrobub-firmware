//! What the screens drawn by the firmware have in common: the theme's colors, the place of a
//! screen's content, the framed list with its scrollbar, the button hints along the bottom.

use super::draw::{Rect, Span, FONT10, FONT12};
use super::list::List;

/// The status bar above the screen, and the space around the screen's content.
pub const STATUS: i32 = 16;
pub const PAD: i32 = 4;
/// Between the parts of a screen that lie one under another.
pub const GAP: i32 = 2;
pub const HINT: i32 = 12;
/// A line of text.
pub const LINE: i32 = 16;

pub const BTN_A: [u16; 12] =
    [0x0600, 0x0900, 0x0900, 0x0600, 0x6060, 0x90F0, 0x90F0, 0x6060, 0x0600, 0x0900, 0x0900, 0x0600];
pub const BTN_B: [u16; 12] =
    [0x0600, 0x0900, 0x0900, 0x0600, 0x6060, 0x9090, 0x9090, 0x6060, 0x0600, 0x0F00, 0x0F00, 0x0600];
pub const BTN_HOME: [u16; 12] =
    [0x0F00, 0x30C0, 0x4020, 0x4620, 0x8F10, 0x9F90, 0x8910, 0x8910, 0x4F20, 0x4020, 0x30C0, 0x0F00];

pub const BTN_DPAD_DOWN: [u16; 12] =
    [0x0F00, 0x1080, 0x1080, 0x70E0, 0x8010, 0x8010, 0x8010, 0x8010, 0x76E0, 0x1680, 0x1080, 0x0F00];

/// The colors of the theme, as pixels. The UI's text color is slightly transparent, so it is given
/// as it comes out over each background.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Colors<P> {
    pub bg: P,
    pub surface: P,
    pub surface_alt: P,
    pub highlight: P,
    pub border: P,
    pub border_dim: P,
    pub text: P,
    pub text_dim: P,
    pub text_secondary: P,
    pub icon: P,
    pub fg: P,
    pub fg_highlight: P,
    pub fg_surface: P,
    /// The logo of the main menu: its face and its shadow.
    pub logo_face: P,
    pub logo_shadow: P,
    /// GB-435: a text over `logo_face` (a selected tag): black or white, whichever is easier to read.
    pub fg_accent: P,
    /// The UI's text color as it is, slightly transparent (red, green, blue, opacity): for text
    /// over a picture.
    pub fg_rgba: [u8; 4],
    /// The status bar, and its text as it comes out over it.
    pub status_bg: P,
    pub status_fg: P,
    /// The picture on the volume and brightness bars.
    pub icon_dim: P,
    /// Colors of things with round corners, whose edges are mixed into what is under them: the
    /// border, a surface, and the track and the level of the volume and brightness bars.
    pub border_rgb: [u8; 3],
    pub surface_rgb: [u8; 3],
    pub track_rgb: [u8; 3],
    pub level_rgb: [u8; 3],
}

/// A screen without the status bar and the space around.
pub fn area(screen: Rect) -> Rect {
    Rect::new(PAD, STATUS + PAD, screen.w - 2 * PAD, screen.h - STATUS - 2 * PAD)
}

/// The frame of a list, its scrollbar and the background of its selected row. `view` is the rows'
/// window inside `container`.
pub fn list_frame<P: Copy>(span: &mut Span<P>, c: &Colors<P>, container: Rect, view: Rect, list: &List, row: i32) {
    span.frame(container, c.border);
    if let Some((top, bottom)) = list.thumb(row, view.h, view.h) {
        span.fill(Rect::new(container.right() - 4, view.y + top, 2, bottom - top), c.border);
    }
    if let Some(current) = list.current() {
        let y = view.y - list.scroll() + current as i32 * row;
        span.fill(Rect::new(view.x, y, view.w, row).intersect(&view), c.highlight);
    }
}

/// How wide a button hint is: its picture, a space and its label.
pub fn hint_width(label: &str) -> i32 {
    12 + 6 + FONT12.text_width(label)
}

/// A button hint with its left end at `x` and the top of its picture's row at `y`.
pub fn hint<P: Copy>(span: &mut Span<P>, c: &Colors<P>, x: i32, y: i32, icon: &[u16; 12], label: &str, clip: Rect) {
    hint_in(span, x, y, icon, label, c.icon, c.text, clip);
}

/// A button hint in other colors (one that cannot be used yet).
#[allow(clippy::too_many_arguments)]
pub fn hint_in<P: Copy>(span: &mut Span<P>, x: i32, y: i32, icon: &[u16; 12], label: &str, picture: P, text: P, clip: Rect) {
    span.bitmap16(x, y + 1, 12, &icon[..], picture, clip);
    span.text(&FONT12, x + 18, y + (HINT - LINE) / 2, label, text, clip);
}

/// Button hints along the bottom of a screen: one in the middle, or spread from side to side.
pub fn hints<P: Copy>(span: &mut Span<P>, c: &Colors<P>, screen: Rect, hints: &[(&[u16; 12], &str)]) {
    let area = area(screen);
    let y = area.bottom() - HINT;
    if span.y < y - 2 {
        return;
    }
    let total: i32 = hints.iter().map(|(_, label)| hint_width(label)).sum();
    let gap = if hints.len() > 1 { (area.w - total) as f32 / (hints.len() - 1) as f32 } else { 0.0 };
    let mut x = if hints.len() > 1 { area.x as f32 } else { area.x as f32 + (area.w - total) as f32 / 2.0 };
    for (icon, label) in hints {
        hint(span, c, x.round() as i32, y, icon, label, screen);
        x += hint_width(label) as f32 + gap;
    }
}

/// The height of a button hint in a pill.
pub const PILL: i32 = 14;

fn pill_button_width(button: &str) -> i32 {
    (FONT10.text_width(button) + 7).max(12)
}

/// How wide a hint in a pill is: the button's name in a disc, and what it does.
pub fn pill_width(button: &str, label: &str) -> i32 {
    pill_button_width(button) + FONT10.text_width(label) + 10
}

/// A hint in a pill, its left end at `x` and its top at `y`.
pub fn pill_hint<P: Copy>(span: &mut Span<P>, c: &Colors<P>, x: i32, y: i32, button: &str, label: &str, clip: Rect) {
    let (bw, w) = (pill_button_width(button), pill_width(button, label));
    let top = y + (PILL - FONT10.line_height) / 2;
    span.pill(Rect::new(x, y, w, PILL), PILL / 2, c.surface);
    span.pill(Rect::new(x + 1, y + 1, bw, PILL - 2), PILL / 2 - 1, c.fg_surface);
    span.text_middle(&FONT10, x + 1, bw, top, button, c.surface, clip);
    span.text(&FONT10, x + bw + 5, top, label, c.fg_surface, clip);
}

/// Hints in pills along the bottom of a screen: `left` from the left edge, `right` up to the right
/// one.
pub fn pill_hints<P: Copy>(span: &mut Span<P>, c: &Colors<P>, screen: Rect, left: &[(&str, &str)], right: &[(&str, &str)]) {
    let area = area(screen);
    let y = area.bottom() - PILL;
    if span.y < y {
        return;
    }
    let mut x = area.x;
    for (button, label) in left {
        pill_hint(span, c, x, y, button, label, screen);
        x += pill_width(button, label) + 4;
    }
    let mut x = area.right();
    for (button, label) in right.iter().rev() {
        x -= pill_width(button, label);
        pill_hint(span, c, x, y, button, label, screen);
        x -= 4;
    }
}

/// Areas to draw again: what a screen has changed since its last frame. Up to six are kept
/// apart, so that a row at the left and a picture at the right do not cost the lines between
/// them and all of their width (GB-387); a seventh joins them into one.
#[derive(Clone, Copy)]
pub struct Areas {
    rects: [Rect; 6],
    count: usize,
}

impl Default for Areas {
    fn default() -> Self {
        Areas::new()
    }
}

impl Areas {
    pub const fn new() -> Self {
        Areas { rects: [Rect::new(0, 0, 0, 0); 6], count: 0 }
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn as_slice(&self) -> &[Rect] {
        &self.rects[..self.count]
    }

    pub fn take(&mut self) -> Areas {
        core::mem::take(self)
    }

    pub fn add(&mut self, mut area: Rect) {
        if area.is_empty() {
            return;
        }
        let join = |a: Rect, b: Rect| {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            Rect::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
        };
        // Joined with those it holds or is held by, and with those of the same columns that it
        // touches: the result is no larger than what the two cover.
        let mut i = 0;
        while i < self.count {
            let other = self.rects[i];
            let both = join(area, other);
            let stacked = other.x == area.x && other.w == area.w && other.y <= area.bottom() && area.y <= other.bottom();
            if stacked || both == area || both == other {
                area = both;
                self.count -= 1;
                self.rects[i] = self.rects[self.count];
                i = 0;
            } else {
                i += 1;
            }
        }
        if self.count == self.rects.len() {
            area = self.rects.iter().fold(area, |a, b| join(a, *b));
            self.count = 0;
        }
        self.rects[self.count] = area;
        self.count += 1;
    }
}

/// Lines to draw again, end exclusive: what a screen has changed since its last frame.
#[derive(Clone, Copy, Default)]
pub struct Dirty(Option<(i32, i32)>);

impl Dirty {
    pub const fn new() -> Self {
        Dirty(None)
    }

    pub fn mark(&mut self, top: i32, bottom: i32) {
        self.0 = Some(match self.0 {
            Some((a, b)) => (a.min(top), b.max(bottom)),
            None => (top, bottom),
        });
    }

    pub fn take(&mut self) -> Option<(i32, i32)> {
        self.0.take()
    }

    pub fn peek(&self) -> Option<(i32, i32)> {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn areas_are_joined_only_where_that_costs_nothing() {
        let mut a = Areas::new();
        a.add(Rect::new(0, 0, 0, 5));
        assert!(a.is_empty());
        // Apart: a row at the left, a picture at the right.
        a.add(Rect::new(4, 20, 150, 16));
        a.add(Rect::new(168, 20, 68, 85));
        assert_eq!(a.as_slice().len(), 2);
        // The same columns, touching: one.
        a.add(Rect::new(4, 36, 150, 16));
        assert_eq!(a.as_slice(), [Rect::new(168, 20, 68, 85), Rect::new(4, 20, 150, 32)]);
        // Inside another: nothing new. Around the others: one.
        a.add(Rect::new(170, 30, 10, 10));
        assert_eq!(a.as_slice().len(), 2);
        a.add(Rect::new(0, 0, 240, 160));
        assert_eq!(a.as_slice(), [Rect::new(0, 0, 240, 160)]);
        // A seventh: all in one.
        let mut a = Areas::new();
        for k in 0..7 {
            a.add(Rect::new(10 * k, 20 * k, 5, 5));
        }
        assert_eq!(a.as_slice(), [Rect::new(0, 0, 65, 125)]);
        assert!(!a.take().is_empty() && a.is_empty());
    }
}
