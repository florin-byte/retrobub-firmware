//! GB-435: the lists of the Games screen as tags on a surface: they flow in rows under the names of
//! their sections, the D-pad goes from one to the next, and the surface scrolls with the selection.
//! What a tag stands for is its owner's business (`games_panels.rs`): here it is a place in a list.

use core::fmt::Write as _;

use super::look;
use super::draw::{Pixel, Rect, Span, StackStr, FONT10, FONT12, FONT12B};
use super::widgets::{Colors, LINE};

/// A side of a tag's picture.
const ICON: i32 = 9;

/// The genres of a game (docs/rev2/LISTS.md), from 1; the last is `games_genres::ARCADE`: name, picture, color.
pub static GENRES: [(&str, [u16; ICON as usize], [u8; 3]); 16] = [
    ("Platformer", [0x1C00, 0x1C00, 0x3E00, 0x5D00, 0x1C00, 0x3600, 0x0000, 0xFF80, 0xFF80], [0x2E, 0x9E, 0x4A]),
    ("Action", [0x0300, 0x0E00, 0x3C00, 0x7E00, 0x1E00, 0x3800, 0x6000, 0x0000, 0x0000], [0xE0, 0x48, 0x2E]),
    ("Adventure", [0x0000, 0xC980, 0xF780, 0xF780, 0xF780, 0xF780, 0xF780, 0x7700, 0x0800], [0xA0, 0x6A, 0x1C]),
    ("RPG", [0xFE00, 0xFE00, 0xFE00, 0xFE00, 0x7C00, 0x3800, 0x1000, 0x0000, 0x0000], [0x6A, 0x50, 0xD8]),
    ("Strategy", [0x1800, 0x3C00, 0x3C00, 0x1800, 0x3C00, 0x1800, 0x3C00, 0x7E00, 0x7E00], [0x4A, 0x6A, 0x8A]),
    ("Puzzle", [0x3C00, 0x3C00, 0x3C00, 0xFF80, 0xFF80, 0xDD80, 0x0000, 0x0000, 0x0000], [0xD0, 0x48, 0x9A]),
    ("Racing", [0xCC80, 0xCC80, 0x3300, 0x3300, 0xCC80, 0xCC80, 0x8000, 0x8000, 0x8000], [0x1E, 0x88, 0xC8]),
    ("Sports", [0x3E00, 0x6B00, 0xC980, 0x9C80, 0xF780, 0x9C80, 0xC980, 0x6B00, 0x3E00], [0x4E, 0x9A, 0x10]),
    ("Fighting", [0x0000, 0x7E00, 0xAB00, 0xFF80, 0xFF80, 0xFF80, 0x7F00, 0x7E00, 0x0000], [0xC0, 0x28, 0x48]),
    ("Beat 'em up", [0xE380, 0x6300, 0x7700, 0x1C00, 0x1C00, 0x7700, 0x6300, 0xE380, 0x0000], [0xB8, 0x50, 0x1A]),
    ("Shooter", [0x0800, 0x3E00, 0x4900, 0x4100, 0xEB80, 0x4100, 0x4900, 0x3E00, 0x0800], [0xC0, 0x78, 0x00]),
    ("Simulation", [0x0800, 0x0800, 0x1C00, 0x7F00, 0xFF80, 0x1C00, 0x0800, 0x3E00, 0x0000], [0x20, 0x90, 0xA0]),
    ("Pinball", [0x1C00, 0x3E00, 0x3E00, 0x1C00, 0x0000, 0xC180, 0x7700, 0x1400, 0x0000], [0x80, 0x58, 0xA8]),
    ("Board & cards", [0xFE00, 0x8200, 0x9380, 0xBA80, 0x9280, 0x8280, 0xFE80, 0x2080, 0x3F80], [0x40, 0x6A, 0xC8]),
    ("Music", [0x1F80, 0x1F80, 0x1080, 0x1080, 0x1080, 0x7380, 0xF780, 0x6300, 0x0000], [0xC0, 0x40, 0xB8]),
    ("Arcade Classics", [0x1C00, 0x3E00, 0x3E00, 0x1C00, 0x0800, 0x0800, 0x7F00, 0xFF80, 0xFF80], [0x7A, 0x7A, 0x10]),
];

const ALL: ([u16; ICON as usize], [u8; 3]) = ([0xF780, 0xF780, 0xF780, 0x0000, 0xF780, 0xF780, 0xF780, 0x0000, 0x0000], [0x70, 0x70, 0x70]);
const STAR: ([u16; ICON as usize], [u8; 3]) = ([0x0800, 0x0800, 0x1C00, 0xFF80, 0x7F00, 0x3E00, 0x3E00, 0x6300, 0x4100], [0xD8, 0x90, 0x00]);
const HEART: ([u16; ICON as usize], [u8; 3]) = ([0x0000, 0x6300, 0xF780, 0xFF80, 0xFF80, 0x7F00, 0x3E00, 0x1C00, 0x0800], [0xD8, 0x30, 0x60]);
const FIND: ([u16; ICON as usize], [u8; 3]) = ([0x3C00, 0x4200, 0x8100, 0x8100, 0x8100, 0x4300, 0x3D80, 0x0180, 0x0000], [0x38, 0x78, 0xC0]);
const FOLDER: ([u16; ICON as usize], [u8; 3]) = ([0x0000, 0xF000, 0xFF80, 0xFF80, 0xFF80, 0xFF80, 0xFF80, 0xFF80, 0x0000], [0xA0, 0x80, 0x40]);
const NEW: ([u16; ICON as usize], [u8; 3]) = ([0x0000, 0x1C00, 0x1C00, 0x7F00, 0x7F00, 0x7F00, 0x1C00, 0x1C00, 0x0000], [0x70, 0x70, 0x70]);
const OTHER: ([u16; ICON as usize], [u8; 3]) = ([0x3C00, 0x6600, 0x0600, 0x0C00, 0x1800, 0x1800, 0x0000, 0x1800, 0x1800], [0x80, 0x80, 0x80]);

/// How the tags look: the setting "Lists".
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Style {
    /// Pills, and under them a few pictures of the games in the selected list.
    #[default]
    Covers,
    /// Pills alone.
    Tags,
    /// Boxes of one size, each with its number of games.
    Tiles,
}

impl Style {
    /// The choices of the setting, in the order of `from_setting`.
    pub const NAMES: &'static [&'static str] = &["Covers", "Tags", "Tiles"];

    pub fn from_setting(value: i32) -> Self {
        match value {
            1 => Style::Tags,
            2 => Style::Tiles,
            _ => Style::Covers,
        }
    }

    fn height(self) -> i32 {
        if self == Style::Tiles { 26 } else { 18 }
    }
}

/// The picture of a tag.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    All,
    Star,
    Heart,
    Find,
    Folder,
    New,
    Other,
    /// 1 to 15.
    Genre(u8),
}

impl Icon {
    fn look(self) -> (&'static [u16], [u8; 3]) {
        let (rows, rgb): (&'static [u16], _) = match self {
            Icon::All => (&ALL.0, ALL.1),
            Icon::Star => (&STAR.0, STAR.1),
            Icon::Heart => (&HEART.0, HEART.1),
            Icon::Find => (&FIND.0, FIND.1),
            Icon::Folder => (&FOLDER.0, FOLDER.1),
            Icon::New => (&NEW.0, NEW.1),
            Icon::Other => (&OTHER.0, OTHER.1),
            Icon::Genre(genre) => match GENRES.get((genre as usize).wrapping_sub(1)) {
                Some((_, rows, rgb)) => (rows, *rgb),
                None => (&OTHER.0, OTHER.1),
            },
        };
        (rows, rgb)
    }

    /// The picture alone, in its color.
    pub fn paint<P: Pixel>(self, span: &mut Span<P>, x: i32, top: i32, clip: Rect) {
        let (rows, [r, g, b]) = self.look();
        span.bitmap16(x, top, ICON, rows, P::from_rgb(r, g, b), clip);
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Tag {
    pub name: String,
    pub icon: Icon,
    /// How many games it has (None: it is not a list of games).
    pub count: Option<u32>,
    /// The name over the first tag of a section.
    pub section: &'static str,
    /// The game at hand is in this list.
    pub checked: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Move {
    Up,
    Down,
    Left,
    Right,
    /// To the first tag of the section before, or after.
    Section(bool),
}

/// Between two rows of tags; a section's name and the room it takes; the room between sections.
const GAP: i32 = 3;
const HEAD: i32 = 13;
const SECTION_GAP: i32 = 3;
/// From the left end of a tag to its name.
const NAME: i32 = 19;
const TILE_W: i32 = 74;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Place {
    x: i16,
    y: i16,
    w: i16,
}

/// The tags, where they are, and which is selected.
pub struct Surface {
    tags: Vec<Tag>,
    places: Vec<Place>,
    style: Style,
    width: i32,
    height: i32,
    visible: i32,
    selected: usize,
    scroll: i32,
}

impl Surface {
    pub const fn new_empty() -> Self {
        Surface { tags: Vec::new(), places: Vec::new(), style: Style::Covers, width: 0, height: 0, visible: 0, selected: 0, scroll: 0 }
    }

    /// New tags in a window `width` x `visible`; `selected` is one of them.
    pub fn new(tags: Vec<Tag>, selected: usize, style: Style, width: i32, visible: i32) -> Self {
        let mut surface = Surface { tags, style, visible, ..Surface::new_empty() };
        surface.lay_out(width);
        surface.select(selected);
        surface
    }

    fn lay_out(&mut self, width: i32) {
        self.width = width;
        self.places = Vec::with_capacity(self.tags.len());
        let (h, tiles) = (self.style.height(), self.style == Style::Tiles);
        // The boxes fill the width, as many to a row as there is room for.
        let columns = ((width - 6 + GAP) / (TILE_W + GAP)).max(1);
        let tile = (width - 6 - (columns - 1) * GAP) / columns;
        let (mut x, mut y) = (0, 0);
        for (i, tag) in self.tags.iter().enumerate() {
            let w = if tiles { tile } else { (NAME + 7 + FONT12B.text_width(&tag.name)).min(width - 6) };
            if i == 0 || self.tags[i - 1].section != tag.section {
                if i > 0 {
                    y += h + GAP + SECTION_GAP;
                }
                (x, y) = (0, y + HEAD);
            } else if x + w > width - 6 {
                (x, y) = (0, y + h + GAP);
            }
            self.places.push(Place { x: x as i16, y: y as i16, w: w as i16 });
            x += w + if tiles { GAP } else { 4 };
        }
        self.height = if self.tags.is_empty() { 0 } else { y + h + 1 };
    }

    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    pub fn tags_mut(&mut self) -> &mut [Tag] {
        &mut self.tags
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn current(&self) -> Option<&Tag> {
        self.tags.get(self.selected)
    }

    pub fn select(&mut self, at: usize) {
        self.selected = at.min(self.tags.len().saturating_sub(1));
        let Some(place) = self.places.get(self.selected) else { return };
        let (top, h) = (place.y as i32, self.style.height());
        // The first row of a section comes with the section's name.
        let first = self.first_of_section(self.selected);
        let top = if self.places[first].y == place.y { top - HEAD } else { top - GAP };
        let bottom = place.y as i32 + h + 2;
        if bottom > self.scroll + self.visible {
            self.scroll = bottom - self.visible;
        }
        self.scroll = self.scroll.min(top).clamp(0, (self.height + 1 - self.visible).max(0));
    }

    fn first_of_section(&self, at: usize) -> usize {
        let section = self.tags[at].section;
        (0..at).rev().take_while(|&i| self.tags[i].section == section).last().unwrap_or(at)
    }

    /// True: another tag is selected.
    pub fn go(&mut self, to: Move) -> bool {
        let (count, before) = (self.tags.len(), self.selected);
        if count == 0 {
            return false;
        }
        let at = self.places[before];
        let target = match to {
            Move::Left => before.saturating_sub(1),
            Move::Right => (before + 1).min(count - 1),
            Move::Section(false) => match self.first_of_section(before) {
                0 => 0,
                first => self.first_of_section(first - 1),
            },
            Move::Section(true) => {
                (before..count).find(|&i| self.tags[i].section != self.tags[before].section).unwrap_or(before)
            }
            Move::Up | Move::Down => {
                // The row next to this one, and there the tag most nearly over or under it.
                let rows = self.places.iter().map(|p| p.y);
                let row = if to == Move::Down { rows.filter(|&y| y > at.y).min() } else { rows.filter(|&y| y < at.y).max() };
                let middle = at.x + at.w / 2;
                let away = |p: &Place| (p.x - middle).max(middle - p.x - p.w).max(0);
                (0..count).filter(|&i| Some(self.places[i].y) == row).min_by_key(|&i| away(&self.places[i])).unwrap_or(before)
            }
        };
        self.select(target);
        self.selected != before
    }

    /// Past an end, as in the other lists: up from the first row to the last tag, down from the last
    /// row to the first.
    pub fn wrap(&mut self, to: Move) -> bool {
        let before = self.selected;
        match to {
            Move::Up => self.select(self.tags.len().saturating_sub(1)),
            Move::Down => self.select(0),
            _ => {}
        }
        self.selected != before
    }

    /// This line of the surface, in the window `view`. `here`: the list the games are shown from.
    pub fn paint<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>, view: Rect, here: Option<usize>) {
        if !view.has_line(span.y) {
            return;
        }
        super::widgets::panel(span, c, view);
        if self.height > self.visible {
            let h = (self.visible * self.visible / self.height).max(10);
            let top = view.y + self.scroll * (self.visible - h) / (self.height + 1 - self.visible).max(1);
            span.fill(Rect::new(view.right() - 2, top, 2, h).intersect(&view), c.text_dim);
        }
        let (line, h) = (span.y - view.y + self.scroll, self.style.height());
        for (i, (tag, place)) in self.tags.iter().zip(&self.places).enumerate() {
            let (x, y) = (view.x + place.x as i32, place.y as i32);
            let first = i == 0 || self.tags[i - 1].section != tag.section;
            if first && (y - HEAD..y).contains(&line) {
                span.text(&FONT10, view.x + 4, span.y - (line - (y - HEAD)), tag.section, c.text_secondary, view);
            }
            // The check mark stands a little over its tag.
            if !(y - 1..y + h + 1).contains(&line) {
                continue;
            }
            let rect = Rect::new(x, span.y - (line - y), place.w as i32, h);
            self.paint_tag(span, c, view, rect, tag, i == self.selected, here == Some(i));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_tag<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>, view: Rect, rect: Rect, tag: &Tag, on: bool, here: bool) {
        let tiles = self.style == Style::Tiles;
        let (rows, [r, g, b]) = tag.icon.look();
        let hue = c.look.style().filter(|s| s.mono).map_or_else(|| P::from_rgb(r, g, b), |s| look::rgb(s.row.fill[1]));
        let (fill, mut fg) = if on { (c.logo_face, c.fg_accent) } else { (c.surface, c.fg_surface) };
        if let Some(style) = c.look.style() {
            let paint = if on { style.row } else { look::Paint { edge: None, lid: None, ..style.card } };
            look::draw(span, rect, &look::Paint { alpha: 255, shadow: None, ..paint });
            if on {
                fg = look::rgb(style.row_ink.text);
            }
        } else {
            span.pill(rect, if tiles { 6 } else { 9 }, fill);
        }
        if tiles && !on {
            span.pill(Rect::new(rect.x, rect.y, 4, rect.h), 2, hue);
        }
        let icon_top = rect.y + (rect.h - ICON) / 2;
        span.bitmap16(rect.x + 7, icon_top, ICON, rows, if on { fg } else { hue }, view);
        let room = rect.w - NAME - if tiles { 2 } else { 5 };
        let wide = if on { &FONT12B } else { &FONT12 };
        // A name too long for its box is written smaller before it is cut.
        let font = if wide.text_width(&tag.name) <= room { wide } else { &FONT10 };
        let mut top = rect.y + (rect.h - font.line_height) / 2;
        if tiles {
            if let Some(count) = tag.count {
                top = rect.y + (LINE - font.line_height) / 2 - 1;
                let mut text = StackStr::<12>::new();
                let _ = write!(text, "{count}");
                span.text(&FONT10, rect.x + NAME, rect.y + 13, text.as_str(), if on { fg } else { c.text_secondary }, view);
            }
        }
        if let Some(style) = c.look.style().filter(|_| on) {
            look::write(span, font, rect.x + NAME, room, top, &tag.name, &style.row_ink, 0, view);
        } else {
            span.text_fit(font, rect.x + NAME, room, top, &tag.name, fg, view);
        }
        if here && !on {
            span.fill(Rect::new(rect.x + 9, rect.bottom() - 1, rect.w - 18, 2), c.logo_face);
        }
        if tag.checked {
            let mark = Rect::new(rect.right() - 9, rect.y - 1, 11, 11);
            span.pill(mark, 5, P::from_rgb(0x2E, 0x9E, 0x4A));
            const CHECK: [u16; 11] = [0, 0, 0, 0x0080, 0x0180, 0x2300, 0x3600, 0x1C00, 0x0800, 0, 0];
            span.bitmap16(mark.x, mark.y, 11, &CHECK, P::from_rgb(0xFF, 0xFF, 0xFF), view);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags() -> Vec<Tag> {
        let mut tags = Vec::new();
        for (section, names) in [("My lists", &["All games", "Favorites", "Kids"][..]), ("Genres", &["Platformer", "Action", "Adventure", "RPG", "Strategy", "Puzzle", "Racing"]), ("Folders", &["Top 20"])] {
            for name in names {
                tags.push(Tag { name: name.to_string(), icon: Icon::All, count: Some(3), section, checked: false });
            }
        }
        tags
    }

    #[test]
    fn every_tag_is_reached_and_is_in_view_when_selected() {
        for style in [Style::Covers, Style::Tags, Style::Tiles] {
            for width in [232, 352] {
                for visible in [84, 106, 170] {
                    let mut s = Surface::new(tags(), 0, style, width, visible);
                    for i in 0..s.tags.len() {
                        assert_eq!(s.selected, i);
                        let p = s.places[i];
                        assert!(p.y as i32 >= s.scroll && p.y as i32 + style.height() <= s.scroll + visible, "{style:?} {i}");
                        assert!(p.x >= 0 && (p.x + p.w) as i32 <= width);
                        assert_eq!(s.go(Move::Right), i + 1 < s.tags.len());
                    }
                    // Down from the top gets to the last row, up from there to the first.
                    s.select(0);
                    while s.go(Move::Down) {}
                    assert_eq!(s.places[s.selected].y, s.places.last().unwrap().y);
                    while s.go(Move::Up) {}
                    assert_eq!(s.places[s.selected].y, s.places[0].y);
                    assert_eq!(s.scroll, 0);
                }
            }
        }
    }

    #[test]
    fn tags_do_not_overlap() {
        for style in [Style::Covers, Style::Tiles] {
            let s = Surface::new(tags(), 0, style, 232, 84);
            for (i, a) in s.places.iter().enumerate() {
                for b in &s.places[i + 1..] {
                    assert!(a.y != b.y || a.x + a.w <= b.x, "{a:?} {b:?}");
                }
            }
        }
    }

    #[test]
    fn l_and_r_go_from_section_to_section() {
        let mut s = Surface::new(tags(), 1, Style::Tags, 232, 84);
        let mut seen = Vec::new();
        while s.go(Move::Section(true)) {
            seen.push(s.selected);
        }
        assert_eq!(seen, [3, 10]);
        s.select(5);
        s.go(Move::Section(false));
        assert_eq!(s.selected, 0);
        assert!(!Surface::new(Vec::new(), 4, Style::Tags, 232, 84).go(Move::Down));
    }
}
